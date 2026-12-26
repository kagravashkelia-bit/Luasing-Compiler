//! Relocatable ELF64 object writer (`ET_REL`) for `--emit-object` on linux-x64.
//!
//! The object carries the code and data the compiler generated plus the
//! metadata a system linker needs: sections (`.text`, `.rodata`, `.data`,
//! `.bss`), a symbol table (exported tasks global, runtime helpers and
//! internal tasks local, foreign tasks undefined) and a relocation table for
//! every PC-relative reference (calls and RIP-relative data accesses). No
//! code byte is patched to a final address: the linker does that.

use std::collections::HashMap;

use crate::asm::Asm;
use crate::pe::DataSection;

const ELF_HEADER_SIZE: usize = 64;
const STB_LOCAL: u8 = 0;
const STB_GLOBAL: u8 = 1;
const STB_WEAK: u8 = 2;
const STT_NOTYPE: u8 = 0;
const STT_OBJECT: u8 = 1;
const STT_FUNC: u8 = 2;
const STT_SECTION: u8 = 3;
const SHN_UNDEF: u16 = 0;
const R_X86_64_PC32: u32 = 2;
const R_X86_64_PLT32: u32 = 4;

struct Sym {
    name: u32,
    info: u8,
    other: u8,
    shndx: u16,
    value: u64,
    size: u64,
}

struct StrTab {
    bytes: Vec<u8>,
    map: HashMap<String, u32>,
}

impl StrTab {
    fn new() -> Self {
        Self {
            bytes: vec![0],
            map: HashMap::new(),
        }
    }

    fn intern(&mut self, s: &str) -> u32 {
        if let Some(off) = self.map.get(s) {
            return *off;
        }
        let off = self.bytes.len() as u32;
        self.bytes.extend_from_slice(s.as_bytes());
        self.bytes.push(0);
        self.map.insert(s.to_string(), off);
        off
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

fn section_index(sec: crate::pe::Section) -> u16 {
    match sec {
        crate::pe::Section::Rdata => 2,
        crate::pe::Section::Data => 3,
        crate::pe::Section::Bss => 4,
    }
}

/// Write a relocatable ELF64 object for linux-x64.
///
/// `exported` lists `(public name, internal task label)` pairs: the public
/// name becomes a global symbol in `.text` at the label's offset. `foreigns`
/// (external symbols resolved by the linker) become undefined global
/// symbols. Every other label the compiler emitted stays local.
pub fn build_object(
    code: Asm,
    data: DataSection,
    exported: &[(String, String)],
    foreigns: &[String],
    exported_data: &[(String, String, u64)],
) -> Result<Vec<u8>, String> {
    code.check_errors()?;
    let mut text = code.code.clone();
    let text_len = text.len();

    // Internal code labels, sorted by offset, so symbol sizes are simply the
    // distance to the next label.
    let mut text_labels: Vec<(String, usize)> = code
        .labels()
        .map(|(n, o)| (n.to_string(), o))
        .collect();
    text_labels.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(&b.0)));
    let exported_labels: HashMap<&str, &str> = exported
        .iter()
        .map(|(public, label)| (label.as_str(), public.as_str()))
        .collect();
    let mut text_off: HashMap<&str, usize> = HashMap::new();
    for (n, o) in &text_labels {
        text_off.insert(n.as_str(), *o);
    }
    let size_at = |off: usize| -> u64 {
        text_labels
            .iter()
            .find(|(_, o)| *o > off)
            .map(|(_, o)| (*o - off) as u64)
            .unwrap_or((text_len - off) as u64)
    };

    let data_labels: HashMap<String, (crate::pe::Section, usize)> =
        data.labels().map(|(k, v)| (k.clone(), v)).collect();

    let mut strtab = StrTab::new();
    let mut syms: Vec<Sym> = Vec::new();
    // 0: null symbol.
    syms.push(Sym {
        name: 0,
        info: 0,
        other: 0,
        shndx: SHN_UNDEF,
        value: 0,
        size: 0,
    });
    // Section symbols for the four allocated sections.
    for shndx in [1u16, 2, 3, 4] {
        syms.push(Sym {
            name: 0,
            info: (STB_LOCAL << 4) | STT_SECTION,
            other: 0,
            shndx,
            value: 0,
            size: 0,
        });
    }
    let mut index_by_label: HashMap<String, u32> = HashMap::new();
    // Local text labels (runtime helpers, internal tasks). The generated
    // boundary labels keep a local symbol too: internal calls to
    // `__exp_init` must resolve to this object's own initialiser, not to
    // the weak public `luasing_init` the linker may take from another
    // object.
    for (n, o) in &text_labels {
        if let Some(public) = exported_labels.get(n.as_str()) {
            if *public != "luasing_init" && *public != "main" {
                continue;
            }
        }
        let idx = syms.len() as u32;
        syms.push(Sym {
            name: strtab.intern(n),
            info: (STB_LOCAL << 4) | STT_FUNC,
            other: 0,
            shndx: 1,
            value: *o as u64,
            size: size_at(*o),
        });
        index_by_label.insert((*n).clone(), idx);
    }
    // Local data labels.
    let mut data_sorted: Vec<(&String, &(crate::pe::Section, usize))> =
        data_labels.iter().collect();
    data_sorted.sort_by(|a, b| {
        section_index(a.1 .0)
            .cmp(&section_index(b.1 .0))
            .then(a.1 .1.cmp(&b.1 .1))
            .then(a.0.cmp(b.0))
    });
    for (n, (sec, off)) in data_sorted {
        let idx = syms.len() as u32;
        syms.push(Sym {
            name: strtab.intern(n),
            info: (STB_LOCAL << 4) | STT_OBJECT,
            other: 0,
            shndx: section_index(*sec),
            value: *off as u64,
            size: 0,
        });
        index_by_label.insert((*n).clone(), idx);
    }
    let first_global = syms.len() as u32;
    // Exported tasks: global FUNC symbols named after the Luasing task.
    let mut exported_sorted: Vec<&(String, String)> = exported.iter().collect();
    exported_sorted.sort_by(|a, b| a.0.cmp(&b.0));
    for (public, label) in &exported_sorted {
        let Some(off) = text_off.get(label.as_str()) else {
            return Err(format!(
                "internal error: exported task '{public}' has no code label '{label}'"
            ));
        };
        let idx = syms.len() as u32;
        // `luasing_init` is weak so every object file in a multi-object
        // link can provide it; whichever copy the linker keeps only
        // initialises its own object, and each exported wrapper
        // auto-initialises its own object, so the choice does not matter.
        // `main` is strong: two objects with `task main` (or one plus a C
        // `main`) must be a duplicate-symbol link error, never a silently
        // discarded entry point.
        let binding = if public == "luasing_init" {
            STB_WEAK
        } else {
            STB_GLOBAL
        };
        syms.push(Sym {
            name: strtab.intern(public),
            info: (binding << 4) | STT_FUNC,
            other: 0,
            shndx: 1,
            value: *off as u64,
            size: size_at(*off),
        });
        // Keep the local boundary symbol (above) as the relocation target
        // for internal references to this label.
        index_by_label.entry(label.clone()).or_insert(idx);
    }
    // Exported data symbols (for example the baremetal `luasing_heap`
    // region): global OBJECT symbols at the data label with an explicit size.
    for (public, label, size) in exported_data {
        let Some((sec, off)) = data_labels.get(label) else {
            return Err(format!(
                "internal error: exported data '{public}' has no label '{label}'"
            ));
        };
        let idx = syms.len() as u32;
        syms.push(Sym {
            name: strtab.intern(public),
            info: (STB_GLOBAL << 4) | STT_OBJECT,
            other: 0,
            shndx: section_index(*sec),
            value: *off as u64,
            size: *size,
        });
        index_by_label.insert(label.clone(), idx);
    }
    // Foreign tasks: undefined global symbols resolved by the linker.
    let mut undef_sorted: Vec<&String> = foreigns.iter().collect();
    undef_sorted.sort();
    for name in undef_sorted {
        if index_by_label.contains_key(name.as_str()) {
            continue;
        }
        let idx = syms.len() as u32;
        syms.push(Sym {
            name: strtab.intern(name),
            info: (STB_GLOBAL << 4) | STT_NOTYPE,
            other: 0,
            shndx: SHN_UNDEF,
            value: 0,
            size: 0,
        });
        index_by_label.insert(name.clone(), idx);
    }

    // Relocations: one entry per 32-bit fixup. 8-bit short jumps always
    // target a label in this same section and are patched here (linkers do
    // not accept a PC8 relocation).
    let mut rela: Vec<u8> = Vec::new();
    for fix in code.fixups() {
        if fix.size == 1 {
            let Some(off) = text_off.get(fix.target.as_str()) else {
                return Err(format!("unresolved internal reference: {}", fix.target));
            };
            let disp = *off as i64 - (fix.at + 1) as i64;
            if !(-128..=127).contains(&disp) {
                return Err("short jump out of range".to_string());
            }
            if fix.at >= text.len() {
                return Err("code patch out of range".to_string());
            }
            text[fix.at] = disp as i8 as u8;
            continue;
        }
        let sym = if let Some(idx) = index_by_label.get(fix.target.as_str()) {
            *idx
        } else {
            // Unreachable for validated programs; emitting the name as an
            // undefined symbol lets the linker report it clearly.
            let idx = syms.len() as u32;
            syms.push(Sym {
                name: strtab.intern(&fix.target),
                info: (STB_GLOBAL << 4) | STT_NOTYPE,
                other: 0,
                shndx: SHN_UNDEF,
                value: 0,
                size: 0,
            });
            index_by_label.insert(fix.target.clone(), idx);
            idx
        };
        let rtype = if fix.call {
            R_X86_64_PLT32
        } else {
            R_X86_64_PC32
        };
        let addend = -((fix.size as i64) + fix.trailing as i64);
        rela.extend_from_slice(&(fix.at as u64).to_le_bytes());
        rela.extend_from_slice(&(((sym as u64) << 32) | rtype as u64).to_le_bytes());
        rela.extend_from_slice(&addend.to_le_bytes());
    }

    // Symbol table bytes.
    let mut symtab: Vec<u8> = Vec::with_capacity(syms.len() * 24);
    for s in &syms {
        symtab.extend_from_slice(&s.name.to_le_bytes());
        symtab.push(s.info);
        symtab.push(s.other);
        symtab.extend_from_slice(&s.shndx.to_le_bytes());
        symtab.extend_from_slice(&s.value.to_le_bytes());
        symtab.extend_from_slice(&s.size.to_le_bytes());
    }

    let mut shstrtab = StrTab::new();
    let names = [
        ".text",
        ".rodata",
        ".data",
        ".bss",
        ".rela.text",
        ".symtab",
        ".strtab",
        ".shstrtab",
        ".note.GNU-stack",
    ];
    let name_offs: Vec<u32> = names.iter().map(|n| shstrtab.intern(n)).collect();

    let text_align = 16u64;
    let ro_align = data.max_align(crate::pe::Section::Rdata).max(8) as u64;
    let data_align = data.max_align(crate::pe::Section::Data).max(8) as u64;
    let bss_align = data.max_align(crate::pe::Section::Bss).max(8) as u64;

    let mut out: Vec<u8> = vec![0u8; ELF_HEADER_SIZE];
    let mut sec_off = [0u64; 10];
    let mut sec_size = [0u64; 10];
    let place = |out: &mut Vec<u8>,
                     idx: usize,
                     bytes: &[u8],
                     align: u64,
                     off_arr: &mut [u64; 10],
                     size_arr: &mut [u64; 10]| {
        while out.len() as u64 % align != 0 {
            out.push(0);
        }
        off_arr[idx] = out.len() as u64;
        size_arr[idx] = bytes.len() as u64;
        out.extend_from_slice(bytes);
    };
    place(&mut out, 1, &text, text_align, &mut sec_off, &mut sec_size);
    place(&mut out, 2, &data.rdata, ro_align, &mut sec_off, &mut sec_size);
    place(&mut out, 3, &data.data, data_align, &mut sec_off, &mut sec_size);
    // .bss is NOBITS: it has no file bytes, only a size.
    sec_off[4] = out.len() as u64;
    sec_size[4] = data.bss_size as u64;
    place(&mut out, 5, &rela, 8, &mut sec_off, &mut sec_size);
    place(&mut out, 6, &symtab, 8, &mut sec_off, &mut sec_size);
    place(&mut out, 7, &strtab.bytes, 1, &mut sec_off, &mut sec_size);
    place(&mut out, 8, &shstrtab.bytes, 1, &mut sec_off, &mut sec_size);
    // An empty, non-executable stack note keeps linkers from marking the
    // whole output executable-stack because of this object.
    place(&mut out, 9, &[], 1, &mut sec_off, &mut sec_size);
    while out.len() % 8 != 0 {
        out.push(0);
    }
    let shoff = out.len() as u64;

    // ELF header.
    out[0..4].copy_from_slice(b"\x7fELF");
    out[4] = 2; // ELFCLASS64
    out[5] = 1; // ELFDATA2LSB
    out[6] = 1; // EV_CURRENT
    out[7] = 0; // ELFOSABI_SYSV
    put_u16(&mut out, 16, 1); // ET_REL
    put_u16(&mut out, 18, 62); // EM_X86_64
    put_u32(&mut out, 20, 1); // EV_CURRENT
    put_u64(&mut out, 24, 0); // e_entry
    put_u64(&mut out, 32, 0); // e_phoff
    put_u64(&mut out, 40, shoff); // e_shoff
    put_u32(&mut out, 48, 0); // e_flags
    put_u16(&mut out, 52, ELF_HEADER_SIZE as u16);
    put_u16(&mut out, 54, 0); // e_phentsize
    put_u16(&mut out, 56, 0); // e_phnum
    put_u16(&mut out, 58, 64); // e_shentsize
    put_u16(&mut out, 60, 10); // e_shnum
    put_u16(&mut out, 62, 8); // e_shstrndx

    let shdr = |out: &mut Vec<u8>,
                    name: u32,
                    sh_type: u32,
                    flags: u64,
                    off: u64,
                    size: u64,
                    link: u32,
                    info: u32,
                    align: u64,
                    entsize: u64| {
        out.extend_from_slice(&name.to_le_bytes());
        out.extend_from_slice(&sh_type.to_le_bytes());
        out.extend_from_slice(&flags.to_le_bytes());
        out.extend_from_slice(&0u64.to_le_bytes()); // sh_addr
        out.extend_from_slice(&off.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&link.to_le_bytes());
        out.extend_from_slice(&info.to_le_bytes());
        out.extend_from_slice(&align.to_le_bytes());
        out.extend_from_slice(&entsize.to_le_bytes());
    };
    // 0: null section.
    shdr(&mut out, 0, 0, 0, 0, 0, 0, 0, 0, 0);
    // 1: .text (PROGBITS, ALLOC|EXECINSTR)
    shdr(&mut out, name_offs[0], 1, 0x6, sec_off[1], sec_size[1], 0, 0, text_align, 0);
    // 2: .rodata (PROGBITS, ALLOC)
    shdr(&mut out, name_offs[1], 1, 0x2, sec_off[2], sec_size[2], 0, 0, ro_align, 0);
    // 3: .data (PROGBITS, ALLOC|WRITE)
    shdr(&mut out, name_offs[2], 1, 0x3, sec_off[3], sec_size[3], 0, 0, data_align, 0);
    // 4: .bss (NOBITS, ALLOC|WRITE)
    shdr(&mut out, name_offs[3], 8, 0x3, sec_off[4], sec_size[4], 0, 0, bss_align, 0);
    // 5: .rela.text (SHT_RELA=4), link=.symtab(6), info=.text(1)
    shdr(&mut out, name_offs[4], 4, 0, sec_off[5], sec_size[5], 6, 1, 8, 24);
    // 6: .symtab (SHT_SYMTAB=2), link=.strtab(7), info=first global index
    shdr(&mut out, name_offs[5], 2, 0, sec_off[6], sec_size[6], 7, first_global, 8, 24);
    // 7: .strtab (SHT_STRTAB=3)
    shdr(&mut out, name_offs[6], 3, 0, sec_off[7], sec_size[7], 0, 0, 1, 0);
    // 8: .shstrtab
    shdr(&mut out, name_offs[7], 3, 0, sec_off[8], sec_size[8], 0, 0, 1, 0);
    // 9: .note.GNU-stack (PROGBITS, no ALLOC and no EXECINSTR, empty)
    shdr(&mut out, name_offs[8], 1, 0, sec_off[9], sec_size[9], 0, 0, 1, 0);
    Ok(out)
}
