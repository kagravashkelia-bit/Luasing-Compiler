use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::asm::Asm;
use crate::Target;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Rdata,
    Data,
    Bss,
}

#[derive(Default)]
pub struct DataSection {
    pub rdata: Vec<u8>,
    pub data: Vec<u8>,
    pub bss_size: usize,
    labels: HashMap<String, (Section, usize)>,
    max_align_rdata: usize,
    max_align_data: usize,
    max_align_bss: usize,
}

impl DataSection {
    pub fn new() -> Self {
        Self::default()
    }

    /// Every registered data label with its section and offset, for image
    /// builders other than the PE writer (the ELF writer).
    pub fn labels(&self) -> impl Iterator<Item = (&String, (Section, usize))> {
        self.labels.iter().map(|(k, v)| (k, *v))
    }

    fn register(&mut self, label: &str, sec: Section, off: usize) -> Result<(), String> {
        if label.is_empty() {
            return Err("empty data label".to_string());
        }
        if self.labels.insert(label.to_string(), (sec, off)).is_some() {
            return Err(format!("duplicate data label: {label}"));
        }
        Ok(())
    }

    pub fn max_align(&self, sec: Section) -> usize {
        match sec {
            Section::Rdata => self.max_align_rdata,
            Section::Data => self.max_align_data,
            Section::Bss => self.max_align_bss,
        }
    }

    pub fn add_rdata(&mut self, label: &str, bytes: &[u8], align: usize) -> Result<(), String> {
        let align = align.max(1);
        if align > self.max_align_rdata {
            self.max_align_rdata = align;
        }
        while self.rdata.len() % align != 0 {
            self.rdata.push(0);
        }
        let off = self.rdata.len();
        self.rdata.extend_from_slice(bytes);
        self.register(label, Section::Rdata, off)
    }

    pub fn add_data(&mut self, label: &str, bytes: &[u8], align: usize) -> Result<(), String> {
        let align = align.max(1);
        if align > self.max_align_data {
            self.max_align_data = align;
        }
        while self.data.len() % align != 0 {
            self.data.push(0);
        }
        let off = self.data.len();
        self.data.extend_from_slice(bytes);
        self.register(label, Section::Data, off)
    }

    pub fn add_bss(&mut self, label: &str, size: usize, align: usize) -> Result<usize, String> {
        if size == 0 {
            return Err("zero-size bss reservation".to_string());
        }
        let align = align.max(1);
        if align > self.max_align_bss {
            self.max_align_bss = align;
        }
        while (self.bss_size) % align != 0 {
            self.bss_size += 1;
        }
        let off = self.bss_size;
        self.bss_size = self
            .bss_size
            .checked_add(size)
            .ok_or_else(|| "bss demasiado grande".to_string())?;
        self.register(label, Section::Bss, off)?;
        Ok(off)
    }

    /// Reserve `label` in `.bss` unless an earlier helper already did.
    pub fn ensure_bss(&mut self, label: &str, size: usize, align: usize) -> Result<usize, String> {
        if let Some((Section::Bss, off)) = self.labels.get(label) {
            return Ok(*off);
        }
        self.add_bss(label, size, align)
    }

    pub fn ensure_reloc_token(&mut self) -> Result<(), String> {
        if self.labels.contains_key("__reloc_token") {
            return Ok(());
        }
        self.add_data("__reloc_token", &[0u8; 8], 8)
    }

    pub fn add_imports(
        &mut self,
        imports: &BTreeMap<String, BTreeSet<String>>,
    ) -> Result<(), String> {
        for (dll, funcs) in imports {
            for func in funcs {
                let label = iat_label(dll, func);
                self.add_data(&label, &[0u8; 8], 8)?;
            }
        }
        Ok(())
    }

    fn external_symbols(
        &self,
        data_rva: u64,
        rdata_rva: u64,
        bss_shift: usize,
    ) -> HashMap<String, u64> {
        let mut map = HashMap::new();
        for (label, (sec, off)) in &self.labels {
            let rva = match sec {
                Section::Rdata => rdata_rva + *off as u64,
                Section::Data => data_rva + *off as u64,
                Section::Bss => data_rva + (self.data.len() + bss_shift) as u64 + *off as u64,
            };
            map.insert(label.clone(), rva);
        }
        map
    }
}

pub fn iat_label(dll: &str, func: &str) -> String {
    format!("__iat_{}_{}", dll.replace('.', "_").replace('-', "_"), func)
}

pub fn build(
    mut code: Asm,
    mut data: DataSection,
    imports: BTreeMap<String, BTreeSet<String>>,
    target: Target,
    entry_offset: usize,
) -> Result<Vec<u8>, String> {
    data.ensure_reloc_token()?;
    data.add_imports(&imports)?;

    // Build import tables twice: first only to know their exact size, then with real RVAs.
    let (placeholder, _) = build_import_tables(&imports, 0, &HashMap::new())?;
    let rdata_prefix_len = {
        let mut len = data.rdata.len();
        len = align_up(len, 8);
        len
    };
    let rdata_total_len = rdata_prefix_len + placeholder.len();

    // The single DIR64 relocation block lives at the end of `.data`
    // (in the padding the section would carry anyway) instead of its own
    // `.reloc` section: one less 512-byte raw block and section header in
    // every generated program, identical load behaviour. The block is
    // 12 bytes (one page header + one entry + one terminator entry),
    // placed at an 8-aligned offset and followed by 4 pad bytes so the
    // gap between initialized data and `.bss` is 8-aligned (16 bytes).
    const RELOC_BLOCK_LEN: usize = 12;
    const RELOC_GAP: usize = 16;
    let reloc_off_in_data = align_up(data.data.len(), 8);
    let initialized_len = reloc_off_in_data + RELOC_GAP;
    let bss_align = data.max_align(Section::Bss).max(1);
    let bss_start_off = align_up(initialized_len, bss_align);

    let headers_size = 0x200usize;
    let text_rva = 0x1000u64;
    let text_raw_off = headers_size;
    let text_raw_size = align_up(code.code.len(), 0x200);
    let rdata_rva = align_up_u64(text_rva + code.code.len() as u64, 0x1000);
    let rdata_raw_off = align_up(text_raw_off + text_raw_size, 0x200);
    let rdata_raw_size = align_up(rdata_total_len, 0x200);
    let data_rva = align_up_u64(rdata_rva + rdata_total_len as u64, 0x1000);
    let data_virtual_size = bss_start_off + data.bss_size;
    let data_raw_off = align_up(rdata_raw_off + rdata_raw_size, 0x200);
    let data_raw_size = align_up(initialized_len, 0x200);
    let reloc_rva = data_rva + reloc_off_in_data as u64;

    let extra_gap = bss_start_off - data.data.len();
    let external = data.external_symbols(data_rva, rdata_rva, extra_gap);
    let mut iat_rvas: HashMap<(String, String), u64> = HashMap::new();
    for (dll, funcs) in &imports {
        for func in funcs {
            let label = iat_label(dll, func);
            let rva = *external
                .get(&label)
                .ok_or_else(|| format!("missing IAT slot {label}"))?;
            iat_rvas.insert((dll.clone(), func.clone()), rva);
        }
    }
    code.resolve(text_rva, &external)?;

    let (import_tables, hint_rvas) =
        build_import_tables(&imports, rdata_rva + rdata_prefix_len as u64, &iat_rvas)?;
    if import_tables.len() != placeholder.len() {
        return Err("internal error: unstable import table size".to_string());
    }
    if import_tables.is_empty() && !imports.is_empty() {
        return Err("error interno construyendo imports".to_string());
    }
    // The Windows loader expects the on-disk IAT to contain the hint/name RVAs.
    // It overwrites them with resolved function addresses at load time. Leaving
    // the slots zero makes the loader skip the import entirely.
    for ((dll, func), hint_rva) in &hint_rvas {
        let label = iat_label(dll, func);
        let (sec, off) = *data
            .labels
            .get(&label)
            .ok_or_else(|| format!("missing IAT label {label}"))?;
        let bytes = hint_rva.to_le_bytes();
        match sec {
            Section::Data => data.data[off..off + 8].copy_from_slice(&bytes),
            Section::Rdata => data.rdata[off..off + 8].copy_from_slice(&bytes),
            Section::Bss => return Err("the IAT cannot be in bss".to_string()),
        }
    }
    let import_dir = if imports.is_empty() {
        (0u32, 0u32)
    } else {
        (
            (rdata_rva + rdata_prefix_len as u64) as u32,
            ((imports.len() + 1) * 20) as u32,
        )
    };

    let mut rdata = data.rdata.clone();
    while rdata.len() % 8 != 0 {
        rdata.push(0);
    }
    rdata.extend_from_slice(&import_tables);
    debug_assert_eq!(rdata.len(), rdata_total_len);

    let reloc_token_off = data
        .labels
        .get("__reloc_token")
        .and_then(|(_, off)| Some(*off))
        .ok_or_else(|| "missing relocation token".to_string())?;
    let token_rva = data_rva + reloc_token_off as u64;
    let page_rva = token_rva & !0xFFFu64;
    let in_page = (token_rva & 0xFFF) as u16;
    let reloc = {
        let mut v = Vec::with_capacity(RELOC_BLOCK_LEN);
        v.extend_from_slice(&(page_rva as u32).to_le_bytes());
        v.extend_from_slice(&(RELOC_BLOCK_LEN as u32).to_le_bytes());
        v.extend_from_slice(&((10u16 << 12) | in_page).to_le_bytes());
        v.extend_from_slice(&0u16.to_le_bytes());
        v
    };
    debug_assert_eq!(reloc.len(), RELOC_BLOCK_LEN);
    // Initialized payload actually written to `.data`: user data, pad to
    // 8, the relocation block, pad to 8.
    let mut data_payload = data.data.clone();
    data_payload.resize(reloc_off_in_data, 0);
    data_payload.extend_from_slice(&reloc);
    data_payload.resize(initialized_len, 0);
    let size_of_image = align_up_u64(data_rva + data_virtual_size as u64, 0x1000);

    if code.code.len() > u32::MAX as usize
        || rdata.len() > u32::MAX as usize
        || data_virtual_size > u32::MAX as usize
    {
        return Err("imagen demasiado grande".to_string());
    }
    if entry_offset >= code.code.len() {
        return Err("entry point outside the code".to_string());
    }

    let image_base: u64 = match target {
        Target::WinX64 => 0x1_4000_0000,
        Target::UefiX64 | Target::BaremetalX64 => 0x1000_0000,
        Target::LinuxX64 => unreachable!("the ELF writer handles linux-x64"),
    };
    let subsystem: u16 = match target {
        Target::WinX64 => 3,
        Target::UefiX64 | Target::BaremetalX64 => 10,
        Target::LinuxX64 => unreachable!("the ELF writer handles linux-x64"),
    };
    let dll_chars: u16 = match target {
        // NX_COMPAT | DYNAMIC_BASE | HIGH_ENTROPY_VA
        Target::WinX64 => 0x0160,
        // NX_COMPAT | DYNAMIC_BASE: the code is position independent
        // (RIP-relative) and the image needs no executable data/stack.
        Target::UefiX64 | Target::BaremetalX64 => 0x0140,
        Target::LinuxX64 => unreachable!("the ELF writer handles linux-x64"),
    };
    let (os_major, os_minor, sub_major, sub_minor) = match target {
        Target::WinX64 => (6u16, 0u16, 6u16, 0u16),
        Target::UefiX64 | Target::BaremetalX64 => (0u16, 0u16, 0u16, 0u16),
        Target::LinuxX64 => unreachable!("the ELF writer handles linux-x64"),
    };
    let stack_reserve: u64 = match target {
        Target::WinX64 => 8 * 1024 * 1024,
        Target::UefiX64 | Target::BaremetalX64 => 1024 * 1024,
        Target::LinuxX64 => unreachable!("the ELF writer handles linux-x64"),
    };
    let stack_commit: u64 = 64 * 1024;

    let mut image = vec![0u8; headers_size];
    image[0] = b'M';
    image[1] = b'Z';
    image[0x3C..0x40].copy_from_slice(&0x40u32.to_le_bytes());
    let pe_off = 0x40usize;
    image[pe_off..pe_off + 4].copy_from_slice(b"PE\0\0");
    let coff = pe_off + 4;
    put_u16(&mut image, coff, 0x8664);
    put_u16(&mut image, coff + 2, 3);
    put_u32(&mut image, coff + 4, 0);
    put_u32(&mut image, coff + 8, 0);
    put_u32(&mut image, coff + 12, 0);
    put_u16(&mut image, coff + 16, 240);
    put_u16(&mut image, coff + 18, 0x0022);

    let opt = coff + 20;
    put_u16(&mut image, opt, 0x20B);
    image[opt + 2] = 1;
    image[opt + 3] = 0;
    put_u32(&mut image, opt + 4, text_raw_size as u32);
    put_u32(&mut image, opt + 8, (rdata_raw_size + data_raw_size) as u32); // initialized data (incl. reloc block in .data)
    put_u32(&mut image, opt + 12, data.bss_size as u32);
    put_u32(
        &mut image,
        opt + 16,
        (text_rva as usize + entry_offset) as u32,
    );
    put_u32(&mut image, opt + 20, text_rva as u32);
    put_u64(&mut image, opt + 24, image_base);
    put_u32(&mut image, opt + 32, 0x1000);
    put_u32(&mut image, opt + 36, 0x200);
    put_u16(&mut image, opt + 40, os_major);
    put_u16(&mut image, opt + 42, os_minor);
    put_u16(&mut image, opt + 44, 0);
    put_u16(&mut image, opt + 46, 0);
    put_u16(&mut image, opt + 48, sub_major);
    put_u16(&mut image, opt + 50, sub_minor);
    put_u32(&mut image, opt + 52, 0);
    put_u32(&mut image, opt + 56, size_of_image as u32);
    put_u32(&mut image, opt + 60, headers_size as u32);
    put_u32(&mut image, opt + 64, 0);
    put_u16(&mut image, opt + 68, subsystem);
    put_u16(&mut image, opt + 70, dll_chars);
    put_u64(&mut image, opt + 72, stack_reserve);
    put_u64(&mut image, opt + 80, stack_commit);
    put_u64(&mut image, opt + 88, 1024 * 1024);
    put_u64(&mut image, opt + 96, stack_commit);
    put_u32(&mut image, opt + 104, 0);
    put_u32(&mut image, opt + 108, 16);
    let dirs = opt + 112;
    if import_dir.0 != 0 {
        put_u32(&mut image, dirs + 8, import_dir.0);
        put_u32(&mut image, dirs + 12, import_dir.1);
    }
    put_u32(&mut image, dirs + 5 * 8, reloc_rva as u32);
    put_u32(&mut image, dirs + 5 * 8 + 4, reloc.len() as u32);

    let sec_table = opt + 240;
    write_section(
        &mut image,
        sec_table,
        b".text",
        code.code.len() as u32,
        text_rva as u32,
        text_raw_size as u32,
        text_raw_off as u32,
        0x60000020,
    );
    write_section(
        &mut image,
        sec_table + 40,
        b".rdata",
        rdata.len() as u32,
        rdata_rva as u32,
        rdata_raw_size as u32,
        rdata_raw_off as u32,
        0x40000040,
    );
    write_section(
        &mut image,
        sec_table + 80,
        b".data",
        data_virtual_size as u32,
        data_rva as u32,
        data_raw_size as u32,
        data_raw_off as u32,
        0xC0000040,
    );
    image.resize(text_raw_off, 0);
    image.extend_from_slice(&code.code);
    image.resize(text_raw_off + text_raw_size, 0);
    image.resize(
        text_raw_off + text_raw_size + (rdata_raw_off - (text_raw_off + text_raw_size)),
        0,
    );
    image.extend_from_slice(&rdata);
    image.resize(rdata_raw_off + rdata_raw_size, 0);
    image.resize(data_raw_off, 0);
    image.extend_from_slice(&data_payload);
    image.resize(data_raw_off + data_raw_size, 0);

    if image.len() != (data_raw_off + data_raw_size) {
        return Err("internal error: inconsistent final image size".to_string());
    }
    Ok(image)
}

fn build_import_tables(
    imports: &BTreeMap<String, BTreeSet<String>>,
    rdata_va: u64,
    iat_rvas: &HashMap<(String, String), u64>,
) -> Result<(Vec<u8>, HashMap<(String, String), u64>), String> {
    if imports.is_empty() {
        return Ok((Vec::new(), HashMap::new()));
    }
    let mut hint_rvas: HashMap<(String, String), u64> = HashMap::new();
    let dlls: Vec<(&String, &BTreeSet<String>)> = imports.iter().collect();
    let desc_size = (dlls.len() + 1) * 20;
    let mut out = vec![0u8; desc_size];
    let mut dll_info: Vec<(usize, usize)> = Vec::new();
    for (dll, funcs) in &dlls {
        while out.len() % 8 != 0 {
            out.push(0);
        }
        let ilt_off = out.len();
        out.resize(out.len() + (funcs.len() + 1) * 8, 0);
        let mut hint_offsets = Vec::new();
        for func in funcs.iter() {
            while out.len() % 2 != 0 {
                out.push(0);
            }
            let hint_off = out.len();
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(func.as_bytes());
            out.push(0);
            hint_offsets.push(hint_off);
        }
        while out.len() % 2 != 0 {
            out.push(0);
        }
        let name_off = out.len();
        out.extend_from_slice(dll.as_bytes());
        out.push(0);
        dll_info.push((ilt_off, name_off));
        for (fi, (func, hint_off)) in funcs.iter().zip(hint_offsets.iter()).enumerate() {
            let hint_rva = rdata_va + *hint_off as u64;
            if hint_rva > u32::MAX as u64 {
                return Err("import RVA out of range".to_string());
            }
            hint_rvas.insert((dll.to_string(), func.to_string()), hint_rva);
            let off = ilt_off + fi * 8;
            out[off..off + 8].copy_from_slice(&hint_rva.to_le_bytes());
        }
    }
    for (di, (dll, funcs)) in dlls.iter().enumerate() {
        let (ilt_off, name_off) = dll_info[di];
        let dll_rva = rdata_va + name_off as u64;
        let ilt_rva = rdata_va + ilt_off as u64;
        if dll_rva > u32::MAX as u64 || ilt_rva > u32::MAX as u64 {
            return Err("import RVA out of range".to_string());
        }
        let first_func = funcs.iter().next().unwrap();
        let iat_first = *iat_rvas
            .get(&(dll.to_string(), first_func.clone()))
            .unwrap_or(&0);
        if iat_first > u32::MAX as u64 {
            return Err("IAT RVA out of range".to_string());
        }
        if !iat_rvas.is_empty() {
            let mut prev: Option<u64> = None;
            for func in funcs.iter() {
                let rva = *iat_rvas.get(&(dll.to_string(), func.clone())).unwrap_or(&0);
                if let Some(p) = prev {
                    if rva != p + 8 {
                        return Err(format!("inconsistent IAT order: {dll}/{func}"));
                    }
                }
                prev = Some(rva);
            }
        }
        let descriptor = di * 20;
        put_u32(&mut out, descriptor + 0, ilt_rva as u32);
        put_u32(&mut out, descriptor + 4, 0);
        put_u32(&mut out, descriptor + 8, 0);
        put_u32(&mut out, descriptor + 12, dll_rva as u32);
        put_u32(&mut out, descriptor + 16, iat_first as u32);
    }
    Ok((out, hint_rvas))
}

fn align_up(v: usize, a: usize) -> usize {
    if a == 0 {
        v
    } else {
        (v + a - 1) & !(a - 1)
    }
}

fn align_up_u64(v: u64, a: u64) -> u64 {
    if a == 0 {
        v
    } else {
        (v + a - 1) & !(a - 1)
    }
}

fn put_u16(buf: &mut [u8], off: usize, v: u16) {
    buf[off..off + 2].copy_from_slice(&v.to_le_bytes());
}

fn put_u32(buf: &mut [u8], off: usize, v: u32) {
    buf[off..off + 4].copy_from_slice(&v.to_le_bytes());
}

fn put_u64(buf: &mut [u8], off: usize, v: u64) {
    buf[off..off + 8].copy_from_slice(&v.to_le_bytes());
}

fn write_section(
    image: &mut [u8],
    off: usize,
    name: &[u8],
    vsize: u32,
    vaddr: u32,
    rawsize: u32,
    rawptr: u32,
    characteristics: u32,
) {
    let mut field = [0u8; 8];
    let n = name.len().min(8);
    field[..n].copy_from_slice(&name[..n]);
    image[off..off + 8].copy_from_slice(&field);
    put_u32(image, off + 8, vsize);
    put_u32(image, off + 12, vaddr);
    put_u32(image, off + 16, rawsize);
    put_u32(image, off + 20, rawptr);
    put_u32(image, off + 24, 0);
    put_u32(image, off + 28, 0);
    put_u16(image, off + 32, 0);
    put_u16(image, off + 34, 0);
    put_u32(image, off + 36, characteristics);
}

#[cfg(test)]
mod tests {
    use crate::Target;

    /// Scan the generated `.text` for `mov r64, imm64` instructions whose
    /// immediate looks like an absolute image virtual address. The image is
    /// relocatable, so every internal address must be RIP-relative.
    #[test]
    fn generated_code_has_no_absolute_image_va_immediates() {
        let source = "task main()\n    make s: text = \"hello\"\n    say(s)\nend\n";
        for target in [Target::WinX64, Target::UefiX64] {
            let image = crate::compile_source(source, target, false).unwrap();
            let pe_off = u32::from_le_bytes(image[0x3c..0x40].try_into().unwrap()) as usize;
            let opt = pe_off + 4 + 20;
            let image_base = u64::from_le_bytes(image[opt + 24..opt + 32].try_into().unwrap());
            let size_of_image =
                u32::from_le_bytes(image[opt + 56..opt + 60].try_into().unwrap()) as u64;
            let text_raw = 0x200usize;
            let text_len = u32::from_le_bytes(image[opt + 4..opt + 8].try_into().unwrap()) as usize;
            let code = &image[text_raw..text_raw + text_len.min(image.len() - text_raw)];
            let mut i = 0usize;
            while i + 10 <= code.len() {
                let rex = code[i];
                let op = code[i + 1];
                if (rex & 0xf8) == 0x48 && (0xb8..=0xbf).contains(&op) {
                    let imm = u64::from_le_bytes(code[i + 2..i + 10].try_into().unwrap());
                    if imm >= image_base && imm < image_base + size_of_image {
                        panic!(
                            "absolute image VA {imm:#x} in a mov immediate for {:?}",
                            target
                        );
                    }
                    i += 10;
                } else {
                    i += 1;
                }
            }
        }
    }
}
