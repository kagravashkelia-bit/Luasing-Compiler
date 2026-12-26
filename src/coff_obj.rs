//! Relocatable COFF object writer (`--emit-object`) for `win-x64`.
//!
//! Mirrors the ELF object writer: sections (`.text`, `.rdata`, `.data`,
//! `.bss`, plus a `.text$luasing_init` COMDAT holding the public
//! `luasing_init` trampoline), a COFF symbol table (exported tasks
//! external, runtime helpers, internal tasks and data labels static,
//! foreign tasks undefined) and
//! `IMAGE_REL_AMD64_REL32` relocations (plus `ADDR64` for absolute 64-bit
//! references when a caller records one). No linker is needed to emit it.

use std::collections::HashMap;

use crate::asm::Asm;
use crate::pe::DataSection;

const MACHINE_AMD64: u16 = 0x8664;
const IMAGE_REL_AMD64_ADDR64: u16 = 0x0001;
const IMAGE_REL_AMD64_REL32: u16 = 0x0004;

const IMAGE_SCN_LNK_COMDAT: u32 = 0x0000_1000;
const IMAGE_SCN_CNT_CODE: u32 = 0x0000_0020;
const IMAGE_SCN_CNT_INITIALIZED_DATA: u32 = 0x0000_0040;
const IMAGE_SCN_CNT_UNINITIALIZED_DATA: u32 = 0x0000_0080;
const IMAGE_SCN_LNK_INFO: u32 = 0; // unused
const IMAGE_SCN_MEM_EXECUTE: u32 = 0x2000_0000;
const IMAGE_SCN_MEM_READ: u32 = 0x4000_0000;
const IMAGE_SCN_MEM_WRITE: u32 = 0x8000_0000;

const SYM_CLASS_EXTERNAL: u8 = 2;
const SYM_CLASS_STATIC: u8 = 3;
const SYM_TYPE_FUNC: u16 = 0x20;

const SECT_TEXT: i16 = 1;
const SECT_RDATA: i16 = 2;
const SECT_DATA: i16 = 3;
const SECT_BSS: i16 = 4;
/// COMDAT section holding only the public `luasing_init` trampoline.
const SECT_INIT: i16 = 5;
const SECT_UNDEF: i16 = 0;
const INIT_SECTION_NAME: &str = ".text$luasing_init";
/// IMAGE_COMDAT_SELECT_ANY: the linker keeps one copy of the section.
const COMDAT_SELECT_ANY: u8 = 2;

struct Sym {
    name: String,
    value: u32,
    section: i16,
    ty: u16,
    class: u8,
    /// True only for the `luasing_init` COMDAT section symbol, which carries
    /// a section-definition auxiliary record.
    comdat: bool,
}

fn sym(name: String, value: u32, section: i16, ty: u16, class: u8) -> Sym {
    Sym {
        name,
        value,
        section,
        ty,
        class,
        comdat: false,
    }
}

/// CRC-32 (IEEE) as stored in a COMDAT section-definition auxiliary record.
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in bytes {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (0u32.wrapping_sub(crc & 1)));
        }
    }
    !crc
}

fn put_u16(buf: &mut [u8], off: usize, v: u16) {
    buf[off..off + 2].copy_from_slice(&v.to_le_bytes());
}

fn put_u32(buf: &mut [u8], off: usize, v: u32) {
    buf[off..off + 4].copy_from_slice(&v.to_le_bytes());
}

fn align_up(v: usize, a: usize) -> usize {
    if a <= 1 {
        v
    } else {
        (v + a - 1) & !(a - 1)
    }
}

/// COFF section alignment field encoded in the high nibble of characteristics.
fn align_flag(align: usize) -> u32 {
    let a = align.max(1).next_power_of_two();
    match a {
        1 => 0x0010_0000,
        2 => 0x0020_0000,
        4 => 0x0030_0000,
        8 => 0x0040_0000,
        16 => 0x0050_0000,
        32 => 0x0060_0000,
        64 => 0x0070_0000,
        128 => 0x0080_0000,
        256 => 0x0090_0000,
        512 => 0x00A0_0000,
        1024 => 0x00B0_0000,
        2048 => 0x00C0_0000,
        4096 => 0x00D0_0000,
        8192 => 0x00E0_0000,
        _ => 0x00F0_0000, // 16384 and above
    }
}

fn data_section_number(sec: crate::pe::Section) -> i16 {
    match sec {
        crate::pe::Section::Rdata => SECT_RDATA,
        crate::pe::Section::Data => SECT_DATA,
        crate::pe::Section::Bss => SECT_BSS,
    }
}

/// Intern a long name in the string table, returning its offset. The table
/// starts with its own 4-byte size, so offsets count from the table start.
fn intern_string(name: &str, strings: &mut Vec<u8>, cache: &mut HashMap<String, u32>) -> u32 {
    if let Some(off) = cache.get(name) {
        return *off;
    }
    let off = strings.len() as u32;
    strings.extend_from_slice(name.as_bytes());
    strings.push(0);
    cache.insert(name.to_string(), off);
    off
}

fn encode_name(name: &str, strings: &mut Vec<u8>, cache: &mut HashMap<String, u32>) -> [u8; 8] {
    let mut out = [0u8; 8];
    if name.len() <= 8 {
        out[..name.len()].copy_from_slice(name.as_bytes());
    } else {
        let off = intern_string(name, strings, cache);
        out[4..8].copy_from_slice(&off.to_le_bytes());
    }
    out
}

/// Write a relocatable COFF object (`win-x64`).
///
/// `exported` lists `(public name, label)` pairs (external symbols),
/// `foreigns` names are undefined external symbols, and `iat_map` maps
/// compiler-internal IAT labels to the import-library symbol names
/// (`__imp_<Func>`) the Windows linker resolves.
pub fn build_object(
    code: Asm,
    data: DataSection,
    exported: &[(String, String)],
    foreigns: &[String],
    iat_map: &[(String, String)],
) -> Result<Vec<u8>, String> {
    code.check_errors()?;
    let mut text = code.code.clone();
    let text_len = text.len();

    // Every object exports `luasing_init`, but as a COMDAT (below) so
    // several Luasing objects link together and the linker keeps one copy;
    // that copy only initialises its own object, and each exported wrapper
    // auto-initialises its own object, so which copy survives does not
    // matter. `main`, when present, is a strong external: two objects with
    // `task main` are a duplicate-symbol link error, never a silently
    // discarded entry point.
    let has_luasing_init = exported.iter().any(|(public, _)| public == "luasing_init");

    let mut text_labels: Vec<(String, usize)> = code
        .labels()
        .map(|(n, o)| (n.to_string(), o))
        .collect();
    text_labels.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(&b.0)));
    let exported_labels: HashMap<&str, &str> = exported
        .iter()
        .map(|(public, label)| (label.as_str(), public.as_str()))
        .collect();
    let mut text_off: HashMap<String, usize> = HashMap::new();
    for (n, o) in &text_labels {
        text_off.insert(n.clone(), *o);
    }

    let data_labels: HashMap<String, (i16, usize)> = data
        .labels()
        .map(|(k, (sec, off))| (k.clone(), (data_section_number(sec), off)))
        .collect();

    // Symbols: section symbols and static labels first, externals after.
    let mut syms: Vec<Sym> = Vec::new();
    let mut index_by_name: HashMap<String, u32> = HashMap::new();
    for (name, num) in [
        (".text", SECT_TEXT),
        (".rdata", SECT_RDATA),
        (".data", SECT_DATA),
        (".bss", SECT_BSS),
    ] {
        index_by_name.insert(name.to_string(), syms.len() as u32);
        syms.push(sym(name.to_string(), 0, num, 0, SYM_CLASS_STATIC));
    }
    if has_luasing_init {
        index_by_name.insert(INIT_SECTION_NAME.to_string(), syms.len() as u32);
        let mut section_sym = sym(
            INIT_SECTION_NAME.to_string(),
            0,
            SECT_INIT,
            0,
            SYM_CLASS_STATIC,
        );
        section_sym.comdat = true;
        syms.push(section_sym);
    }
    for (n, o) in &text_labels {
        if exported_labels.contains_key(n.as_str()) {
            continue;
        }
        index_by_name.insert(n.clone(), syms.len() as u32);
        syms.push(sym(
            n.clone(),
            *o as u32,
            SECT_TEXT,
            SYM_TYPE_FUNC,
            SYM_CLASS_STATIC,
        ));
    }
    let mut data_sorted: Vec<(&String, &(i16, usize))> = data_labels.iter().collect();
    data_sorted.sort_by(|a, b| a.1 .0.cmp(&b.1 .0).then(a.1 .1.cmp(&b.1 .1)).then(a.0.cmp(b.0)));
    for (n, (sec, off)) in data_sorted {
        index_by_name.insert(n.clone(), syms.len() as u32);
        syms.push(sym(n.clone(), *off as u32, *sec, 0, SYM_CLASS_STATIC));
    }
    let mut exported_sorted: Vec<&(String, String)> = exported.iter().collect();
    exported_sorted.sort_by(|a, b| a.0.cmp(&b.0));
    for (public, label) in &exported_sorted {
        let Some(off) = text_off.get(label.as_str()) else {
            return Err(format!(
                "internal error: exported task '{public}' has no code label '{label}'"
            ));
        };
        if public == "luasing_init" || public == "main" {
            // Internal fixups call this local code label directly. Keep it
            // local even though the public entry point is also exported.
            if !index_by_name.contains_key(label.as_str()) {
                index_by_name.insert(label.clone(), syms.len() as u32);
                syms.push(sym(
                    label.clone(),
                    *off as u32,
                    SECT_TEXT,
                    SYM_TYPE_FUNC,
                    SYM_CLASS_STATIC,
                ));
            }
        }
        if public == "luasing_init" {
            // The public symbol lives in its own COMDAT section as a jump
            // trampoline to this object's `__exp_init`, so several objects
            // can each provide it and the linker keeps exactly one.
            index_by_name.insert(public.clone(), syms.len() as u32);
            syms.push(sym(
                public.clone(),
                0,
                SECT_INIT,
                SYM_TYPE_FUNC,
                SYM_CLASS_EXTERNAL,
            ));
            continue;
        }
        if let Some(existing) = index_by_name.get(public.as_str()) {
            // The public name is already a symbol (rare, e.g. a label with
            // the same spelling): make it external in place.
            let idx = *existing as usize;
            syms[idx].section = SECT_TEXT;
            syms[idx].value = *off as u32;
            syms[idx].ty = SYM_TYPE_FUNC;
            syms[idx].class = SYM_CLASS_EXTERNAL;
            continue;
        }
        index_by_name.insert(public.clone(), syms.len() as u32);
        syms.push(sym(
            public.clone(),
            *off as u32,
            SECT_TEXT,
            SYM_TYPE_FUNC,
            SYM_CLASS_EXTERNAL,
        ));
    }
    let iat_names: HashMap<&str, &str> = iat_map
        .iter()
        .map(|(local, imported)| (local.as_str(), imported.as_str()))
        .collect();
    let mut undef: Vec<String> = foreigns.to_vec();
    undef.sort();
    for name in undef {
        if index_by_name.contains_key(&name) {
            continue;
        }
        index_by_name.insert(name.clone(), syms.len() as u32);
        syms.push(sym(name, 0, SECT_UNDEF, 0, SYM_CLASS_EXTERNAL));
    }

    // Relocations for .text. Logical symbol indices are converted after all
    // symbols exist because the COMDAT section symbol occupies two records.
    let mut relocs: Vec<u8> = Vec::new();
    let mut reloc_entries: Vec<(u32, u32)> = Vec::new();
    let mut reloc_count: u16 = 0;
    for fix in code.fixups() {
        if fix.size == 1 {
            let Some(off) = text_off.get(&fix.target) else {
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
        let wanted = iat_names
            .get(fix.target.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| fix.target.clone());
        let sym_idx = if let Some(idx) = index_by_name.get(&wanted) {
            *idx
        } else {
            let idx = syms.len() as u32;
            index_by_name.insert(wanted.clone(), idx);
            syms.push(sym(wanted, 0, SECT_UNDEF, 0, SYM_CLASS_EXTERNAL));
            idx
        };
        // COFF has no addend field: trailing instruction bytes after the
        // displacement become a negative addend stored in the field itself.
        if fix.trailing > 0 {
            let addend = -(fix.trailing as i32);
            if fix.at + 4 > text.len() {
                return Err("code patch out of range".to_string());
            }
            text[fix.at..fix.at + 4].copy_from_slice(&addend.to_le_bytes());
        }
        if reloc_count == u16::MAX {
            return Err("too many relocations in .text for a COFF object".to_string());
        }
        reloc_count += 1;
        reloc_entries.push((fix.at as u32, sym_idx));
    }
    let _ = IMAGE_REL_AMD64_ADDR64;
    let _ = IMAGE_SCN_LNK_INFO;

    // Physical symbol indices: the COMDAT section symbol occupies two
    // records (itself plus its section-definition auxiliary record).
    let mut slots: Vec<u32> = Vec::with_capacity(syms.len());
    let mut physical = 0u32;
    for s in &syms {
        slots.push(physical);
        physical += if s.comdat { 2 } else { 1 };
    }
    let num_symbols = physical;
    for (at, logical) in &reloc_entries {
        relocs.extend_from_slice(&at.to_le_bytes());
        relocs.extend_from_slice(&slots[*logical as usize].to_le_bytes());
        relocs.extend_from_slice(&IMAGE_REL_AMD64_REL32.to_le_bytes());
    }

    // The COMDAT section holds only `jmp __exp_init` (E9 rel32). COFF
    // REL32 computes S + A - P with A stored in the field, so A = -4 makes
    // the displacement relative to the end of the jump instruction.
    let mut init_bytes: Vec<u8> = Vec::new();
    let mut init_relocs: Vec<u8> = Vec::new();
    if has_luasing_init {
        let label = exported
            .iter()
            .find(|(public, _)| public == "luasing_init")
            .map(|(_, label)| label.clone())
            .expect("has_luasing_init checked above");
        let logical = index_by_name[label.as_str()];
        init_bytes.push(0xE9);
        init_bytes.extend_from_slice(&(-4i32).to_le_bytes());
        init_relocs.extend_from_slice(&1u32.to_le_bytes());
        init_relocs.extend_from_slice(&slots[logical as usize].to_le_bytes());
        init_relocs.extend_from_slice(&IMAGE_REL_AMD64_REL32.to_le_bytes());
    }

    // String table: 4-byte total size followed by NUL-terminated names.
    let mut strings: Vec<u8> = vec![0, 0, 0, 0];
    let mut string_cache: HashMap<String, u32> = HashMap::new();
    // The COMDAT section name is longer than 8 bytes, so its section header
    // references it as `/<offset>` into this table.
    let init_name_off = if has_luasing_init {
        intern_string(INIT_SECTION_NAME, &mut strings, &mut string_cache)
    } else {
        0
    };
    let mut symtab: Vec<u8> = Vec::with_capacity(syms.len() * 18);
    for s in &syms {
        let name = encode_name(&s.name, &mut strings, &mut string_cache);
        symtab.extend_from_slice(&name);
        symtab.extend_from_slice(&s.value.to_le_bytes());
        symtab.extend_from_slice(&s.section.to_le_bytes());
        symtab.extend_from_slice(&s.ty.to_le_bytes());
        symtab.push(s.class);
        symtab.push(if s.comdat { 1 } else { 0 }); // NumberOfAuxSymbols
        if s.comdat {
            // Section-definition auxiliary record: Length,
            // NumberOfRelocations, NumberOfLinenumbers, CheckSum, Number
            // (section index), Selection, then three unused bytes.
            symtab.extend_from_slice(&(init_bytes.len() as u32).to_le_bytes());
            symtab.extend_from_slice(&1u16.to_le_bytes());
            symtab.extend_from_slice(&0u16.to_le_bytes());
            symtab.extend_from_slice(&crc32(&init_bytes).to_le_bytes());
            symtab.extend_from_slice(&(SECT_INIT as u16).to_le_bytes());
            symtab.push(COMDAT_SELECT_ANY);
            symtab.extend_from_slice(&[0, 0, 0]);
        }
    }
    let strtab_size = strings.len() as u32;
    strings[0..4].copy_from_slice(&strtab_size.to_le_bytes());

    // Section data alignment and characteristics.
    let text_align = 16usize;
    let rdata_align = data.max_align(crate::pe::Section::Rdata).max(4);
    let data_align = data.max_align(crate::pe::Section::Data).max(4);
    let bss_align = data.max_align(crate::pe::Section::Bss).max(4);

    // Layout: 20-byte header, section headers (40 bytes each), then the
    // raw data, relocations, symbol table and string table.
    let n_sections: usize = if has_luasing_init { 5 } else { 4 };
    let headers_end = 20 + n_sections * 40;
    let mut file: Vec<u8> = vec![0u8; headers_end];

    let place = |file: &mut Vec<u8>, bytes: &[u8], align: usize| -> (u32, u32) {
        while file.len() % align != 0 {
            file.push(0);
        }
        let ptr = file.len() as u32;
        file.extend_from_slice(bytes);
        (ptr, bytes.len() as u32)
    };
    let (text_ptr, text_size) = place(&mut file, &text, text_align);
    let (text_reloc_ptr, _) = place(&mut file, &relocs, 4);
    let (init_ptr, init_size) = place(&mut file, &init_bytes, text_align);
    let (init_reloc_ptr, _) = place(&mut file, &init_relocs, 4);
    let (rdata_ptr, rdata_size) = place(&mut file, &data.rdata, rdata_align);
    let (data_ptr, data_size) = place(&mut file, &data.data, data_align);
    // .bss has no raw data.
    let bss_ptr = 0u32;
    let bss_size = data.bss_size as u32;
    let (symtab_ptr, symtab_size) = place(&mut file, &symtab, 4);
    let _ = symtab_size;
    let strtab_ptr = file.len() as u32;
    file.extend_from_slice(&strings);

    // COFF file header.
    put_u16(&mut file, 0, MACHINE_AMD64);
    put_u16(&mut file, 2, n_sections as u16);
    put_u32(&mut file, 4, 0); // TimeDateStamp
    put_u32(&mut file, 8, symtab_ptr);
    put_u32(&mut file, 12, num_symbols);
    put_u16(&mut file, 16, 0); // SizeOfOptionalHeader
    put_u16(&mut file, 18, 0); // Characteristics

    let section_header = |file: &mut Vec<u8>,
                              index: usize,
                              name: &str,
                              size: u32,
                              raw_ptr: u32,
                              reloc_ptr: u32,
                              nreloc: u16,
                              characteristics: u32| {
        let off = 20 + index * 40;
        let mut field = [0u8; 8];
        field[..name.len().min(8)].copy_from_slice(&name.as_bytes()[..name.len().min(8)]);
        file[off..off + 8].copy_from_slice(&field);
        put_u32(file, off + 8, 0); // VirtualSize
        put_u32(file, off + 12, 0); // VirtualAddress
        put_u32(file, off + 16, size); // SizeOfRawData
        put_u32(file, off + 20, raw_ptr);
        put_u32(file, off + 24, reloc_ptr);
        put_u32(file, off + 28, 0); // PointerToLinenumbers
        put_u16(file, off + 32, nreloc);
        put_u16(file, off + 34, 0); // NumberOfLinenumbers
        put_u32(file, off + 36, characteristics);
    };
    section_header(
        &mut file,
        0,
        ".text",
        text_size,
        text_ptr,
        text_reloc_ptr,
        reloc_count,
        IMAGE_SCN_CNT_CODE | IMAGE_SCN_MEM_EXECUTE | IMAGE_SCN_MEM_READ | align_flag(text_align),
    );
    section_header(
        &mut file,
        1,
        ".rdata",
        rdata_size,
        if rdata_size == 0 { 0 } else { rdata_ptr },
        0,
        0,
        IMAGE_SCN_CNT_INITIALIZED_DATA | IMAGE_SCN_MEM_READ | align_flag(rdata_align),
    );
    section_header(
        &mut file,
        2,
        ".data",
        data_size,
        if data_size == 0 { 0 } else { data_ptr },
        0,
        0,
        IMAGE_SCN_CNT_INITIALIZED_DATA
            | IMAGE_SCN_MEM_READ
            | IMAGE_SCN_MEM_WRITE
            | align_flag(data_align),
    );
    section_header(
        &mut file,
        3,
        ".bss",
        bss_size,
        bss_ptr,
        0,
        0,
        IMAGE_SCN_CNT_UNINITIALIZED_DATA
            | IMAGE_SCN_MEM_READ
            | IMAGE_SCN_MEM_WRITE
            | align_flag(bss_align),
    );
    if has_luasing_init {
        section_header(
            &mut file,
            4,
            &format!("/{init_name_off}"),
            init_size,
            init_ptr,
            init_reloc_ptr,
            1,
            IMAGE_SCN_LNK_COMDAT
                | IMAGE_SCN_CNT_CODE
                | IMAGE_SCN_MEM_EXECUTE
                | IMAGE_SCN_MEM_READ
                | align_flag(text_align),
        );
    }
    // Silence unused warnings for fields kept for documentation/reference.
    let _ = (strtab_ptr, align_up(0, 1), text_len);
    Ok(file)
}
