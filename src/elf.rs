//! Minimal ELF64 executable writer for the linux-x64 target.
//!
//! The generated file is a static, position-fixed `ET_EXEC` image at base
//! address 0x400000 (no PIE, so the kernel applies no ASLR to it) with three
//! `PT_LOAD` segments plus `PT_GNU_STACK`:
//!   1. read+execute: ELF headers and code,
//!   2. read-only: text constants and other `.rdata`,
//!   3. read+write: initialized data followed by `.bss` (zero-filled at load
//!      time because its memory size exceeds its file size),
//!   4. `PT_GNU_STACK` RW, so the stack is explicitly non-executable.
//! No interpreter, dynamic section or symbol table is emitted, so the kernel
//! loads the image directly.

use std::collections::HashMap;

use crate::asm::Asm;
use crate::pe::DataSection;
const ELF_HEADER_SIZE: usize = 64;
const PROGRAM_HEADER_SIZE: usize = 56;
const BASE_ADDR: u64 = 0x40_0000;
const PAGE: u64 = 0x1000;

pub fn build(
    mut code: Asm,
    data: DataSection,
    target_label: &str,
    entry_offset: usize,
) -> Result<Vec<u8>, String> {
    let _ = target_label;
    const PHDRS: usize = 4;
    let headers_len = ELF_HEADER_SIZE + PHDRS * PROGRAM_HEADER_SIZE;
    let text_off = headers_len as u64;
    let text_va = BASE_ADDR + text_off;
    let text_len = code.code.len() as u64;

    // Segment 2 (R): read-only data.
    let ro_file_off = align_up_u64(text_off + text_len, PAGE);
    let ro_va = BASE_ADDR + ro_file_off;
    let ro_len = data.rdata.len() as u64;

    // Segment 3 (RW): initialized data followed by zero-filled bss.
    let rw_file_off = align_up_u64(ro_file_off + ro_len, PAGE);
    let rw_va = BASE_ADDR + rw_file_off;
    let rw_filesz = data.data.len() as u64;
    let bss_align = data.max_align(crate::pe::Section::Bss).max(1) as u64;
    let bss_off_in_seg = align_up_u64(rw_filesz, bss_align);
    let rw_memsz = bss_off_in_seg + data.bss_size as u64;
    let bss_va = rw_va + bss_off_in_seg;

    let mut external: HashMap<String, u64> = HashMap::new();
    for (label, (sec, off)) in data.labels() {
        let rva = match sec {
            crate::pe::Section::Rdata => ro_va + off as u64,
            crate::pe::Section::Data => rw_va + off as u64,
            crate::pe::Section::Bss => bss_va + off as u64,
        };
        external.insert(label.clone(), rva);
    }
    code.resolve(text_va, &external)?;

    if entry_offset >= code.code.len() {
        return Err("entry point outside the code".to_string());
    }
    let entry = text_va + entry_offset as u64;

    let mut image = vec![0u8; headers_len];
    image[0..4].copy_from_slice(b"\x7fELF");
    image[4] = 2; // ELFCLASS64
    image[5] = 1; // ELFDATA2LSB
    image[6] = 1; // EV_CURRENT
    image[7] = 0; // ELFOSABI_SYSV
    put_u16(&mut image, 16, 2); // ET_EXEC
    put_u16(&mut image, 18, 62); // EM_X86_64
    put_u32(&mut image, 20, 1); // EV_CURRENT
    put_u64(&mut image, 24, entry);
    put_u64(&mut image, 32, ELF_HEADER_SIZE as u64); // e_phoff
    put_u64(&mut image, 40, 0); // e_shoff
    put_u32(&mut image, 48, 0); // e_flags
    put_u16(&mut image, 52, ELF_HEADER_SIZE as u16);
    put_u16(&mut image, 54, PROGRAM_HEADER_SIZE as u16);
    put_u16(&mut image, 56, PHDRS as u16); // e_phnum
    put_u16(&mut image, 58, 0);
    put_u16(&mut image, 60, 0);
    put_u16(&mut image, 62, 0);

    let mut phdr = |index: usize,
                    ptype: u32,
                    flags: u32,
                    offset: u64,
                    vaddr: u64,
                    filesz: u64,
                    memsz: u64,
                    align: u64| {
        let ph = ELF_HEADER_SIZE + index * PROGRAM_HEADER_SIZE;
        put_u32(&mut image, ph, ptype);
        put_u32(&mut image, ph + 4, flags);
        put_u64(&mut image, ph + 8, offset);
        put_u64(&mut image, ph + 16, vaddr);
        put_u64(&mut image, ph + 24, vaddr);
        put_u64(&mut image, ph + 32, filesz);
        put_u64(&mut image, ph + 40, memsz);
        put_u64(&mut image, ph + 48, align);
    };
    // PT_LOAD R+X: headers and code.
    phdr(0, 1, 5, 0, BASE_ADDR, text_off + text_len, text_off + text_len, PAGE);
    // PT_LOAD R: read-only data (text constants cannot be written).
    phdr(1, 1, 4, ro_file_off, ro_va, ro_len, ro_len, PAGE);
    // PT_LOAD RW: initialized data and bss.
    phdr(2, 1, 6, rw_file_off, rw_va, rw_filesz, rw_memsz, PAGE);
    // PT_GNU_STACK: RW, explicitly non-executable stack.
    phdr(3, 0x6474_e551, 6, 0, 0, 0, 0, 16);

    image.extend_from_slice(&code.code);
    image.resize(ro_file_off as usize, 0);
    image.extend_from_slice(&data.rdata);
    image.resize(rw_file_off as usize, 0);
    image.extend_from_slice(&data.data);
    Ok(image)
}

/// Build a dynamically linked linux-x64 executable.
///
/// `imports` maps a C symbol name to the data label of its 8-byte GOT slot.
/// The caller must have reserved each GOT slot in `data` (the code calls it
/// through a RIP-relative memory operand). `libraries` are the shared objects
/// requested with `foreign "lib.so" task`; each becomes a `DT_NEEDED` entry.
///
/// The image uses eager `R_X86_64_GLOB_DAT` relocations: the dynamic loader
/// writes the resolved function addresses into the GOT before entry, so call
/// sites never contain a fixed address for the imported function. There is
/// no PLT and no lazy binding, so `DT_BIND_NOW`/`DT_FLAGS` only make that
/// eager resolution explicit. The GOT slots and `.dynamic` form the whole
/// file-backed part of the RW segment and are covered by `PT_GNU_RELRO`:
/// the loader makes those pages read-only after relocation (full RELRO).
/// `.bss` therefore starts on the next page boundary, never in a RELRO
/// page. That layout relies on the invariant that, on this path, the data
/// section holds GOT slots only (runtime constants live in `.rdata`,
/// globals and runtime state in `.bss`); it is checked below so a future
/// writable data item cannot silently become read-only after load.
pub fn build_dynamic(
    mut code: Asm,
    data: DataSection,
    target_label: &str,
    entry_offset: usize,
    imports: &[(String, String)],
    libraries: &[String],
) -> Result<Vec<u8>, String> {
    let _ = target_label;
    if libraries.is_empty() {
        return Err("internal error: dynamic ELF requested without libraries".to_string());
    }
    // RELRO invariant (see above): every initialized-data label must be a
    // GOT slot, because the whole file-backed RW region becomes read-only.
    for (label, (sec, _)) in data.labels() {
        if sec == crate::pe::Section::Data && !imports.iter().any(|(_, got)| got == label) {
            return Err(format!(
                "internal error: writable data '{label}' in dynamic ELF would fall inside PT_GNU_RELRO"
            ));
        }
    }

    // Dynamic string table: library names first, then imported symbol names.
    let mut dynstr: Vec<u8> = vec![0];
    let mut lib_offsets = Vec::with_capacity(libraries.len());
    for lib in libraries {
        lib_offsets.push(dynstr.len());
        dynstr.extend_from_slice(lib.as_bytes());
        dynstr.push(0);
    }
    let mut sym_offsets = Vec::with_capacity(imports.len());
    for (symbol, _) in imports {
        sym_offsets.push(dynstr.len());
        dynstr.extend_from_slice(symbol.as_bytes());
        dynstr.push(0);
    }

    // Dynamic symbol table: index 0 is the mandatory null symbol.
    let mut dynsym = Vec::with_capacity(24 * (imports.len() + 1));
    dynsym.extend_from_slice(&[0u8; 24]);
    for off in &sym_offsets {
        let mut sym = [0u8; 24];
        sym[0..4].copy_from_slice(&(*off as u32).to_le_bytes());
        sym[4] = (1 << 4) | 2; // STB_GLOBAL | STT_FUNC
        dynsym.extend_from_slice(&sym);
    }

    // Relocation table (filled with final offsets after layout is known).
    let mut rela = vec![0u8; 24 * imports.len()];

    // Layout: headers, interpreter string, code, read-only data (with dynamic
    // tables appended), initialized data (with .dynamic appended), then bss.
    const PHDRS: usize = 8;
    let interp = b"/lib64/ld-linux-x86-64.so.2\0";
    let interp_off = ELF_HEADER_SIZE + PHDRS * PROGRAM_HEADER_SIZE;
    let text_off = align_up_u64((interp_off + interp.len()) as u64, 16);
    let text_va = BASE_ADDR + text_off;
    let text_len = code.code.len() as u64;

    let dynstr_off = data.rdata.len();
    let dynsym_off = align_up_u64((dynstr_off + dynstr.len()) as u64, 8) as usize;
    let rela_off = align_up_u64((dynsym_off + dynsym.len()) as u64, 8) as usize;
    let ro_len = rela_off + rela.len();

    let ro_file_off = align_up_u64(text_off + text_len, PAGE);
    let ro_va = BASE_ADDR + ro_file_off;
    let dynstr_va = ro_va + dynstr_off as u64;
    let dynsym_va = ro_va + dynsym_off as u64;
    let rela_va = ro_va + rela_off as u64;

    // Dynamic entries. Tags are ascending; DT_NEEDED repeats once per library.
    let mut dynamic: Vec<(u64, u64)> = Vec::with_capacity(libraries.len() + 12);
    for off in &lib_offsets {
        dynamic.push((1, *off as u64)); // DT_NEEDED
    }
    dynamic.push((5, dynstr_va)); // DT_STRTAB
    dynamic.push((6, dynsym_va)); // DT_SYMTAB
    dynamic.push((7, rela_va)); // DT_RELA
    dynamic.push((8, rela.len() as u64)); // DT_RELASZ
    dynamic.push((9, 24)); // DT_RELAENT
    dynamic.push((10, dynstr.len() as u64)); // DT_STRSZ
    dynamic.push((11, 24)); // DT_SYMENT
    dynamic.push((24, 0)); // DT_BIND_NOW: resolve every symbol at load
    dynamic.push((30, 0x8)); // DT_FLAGS: DF_BIND_NOW
    dynamic.push((0x6fff_fffb, 0x1)); // DT_FLAGS_1: DF_1_NOW
    dynamic.push((0, 0)); // DT_NULL

    let rw_dyn_off = align_up_u64(data.data.len() as u64, 8) as usize;
    let rw_file_off = align_up_u64(ro_file_off + ro_len as u64, PAGE);
    let rw_va = BASE_ADDR + rw_file_off;
    let dynamic_va = rw_va + rw_dyn_off as u64;

    let mut rw_data = data.data.clone();
    rw_data.resize(rw_dyn_off, 0);
    for (tag, val) in &dynamic {
        rw_data.extend_from_slice(&tag.to_le_bytes());
        rw_data.extend_from_slice(&val.to_le_bytes());
    }
    let bss_align = data.max_align(crate::pe::Section::Bss).max(1) as u64;
    // `.bss` starts on a fresh page: the GOT/`.dynamic` pages before it are
    // made read-only by PT_GNU_RELRO, so no writable byte may share them.
    // The gap is beyond the segment file size, so it costs no file bytes.
    let bss_off_in_seg = align_up_u64(align_up_u64(rw_data.len() as u64, PAGE), bss_align);
    let rw_memsz = bss_off_in_seg + data.bss_size as u64;
    let bss_va = rw_va + bss_off_in_seg;

    // Resolve data labels after final segment placement is known.
    let mut external: HashMap<String, u64> = HashMap::new();
    for (label, (sec, off)) in data.labels() {
        let va = match sec {
            crate::pe::Section::Rdata => ro_va + off as u64,
            crate::pe::Section::Data => rw_va + off as u64,
            crate::pe::Section::Bss => bss_va + off as u64,
        };
        external.insert(label.clone(), va);
    }
    code.resolve(text_va, &external)?;
    if entry_offset >= code.code.len() {
        return Err("entry point outside the code".to_string());
    }
    let entry = text_va + entry_offset as u64;

    // Fill the relocation table now that GOT addresses are known.
    for (i, (_, got_label)) in imports.iter().enumerate() {
        let target = external.get(got_label).ok_or_else(|| {
            format!("internal error: missing GOT slot '{got_label}' for dynamic import")
        })?;
        let off = i * 24;
        rela[off..off + 8].copy_from_slice(&target.to_le_bytes());
        let info = ((i as u64 + 1) << 32) | 6; // ELF64_R_INFO(i+1, R_X86_64_GLOB_DAT)
        rela[off + 8..off + 16].copy_from_slice(&info.to_le_bytes());
        // addend remains zero
    }

    let mut image = vec![0u8; text_off as usize];
    image[0..4].copy_from_slice(b"\x7fELF");
    image[4] = 2;
    image[5] = 1;
    image[6] = 1;
    image[7] = 0;
    put_u16(&mut image, 16, 2); // ET_EXEC
    put_u16(&mut image, 18, 62); // EM_X86_64
    put_u32(&mut image, 20, 1);
    put_u64(&mut image, 24, entry);
    put_u64(&mut image, 32, ELF_HEADER_SIZE as u64);
    put_u64(&mut image, 40, 0);
    put_u32(&mut image, 48, 0);
    put_u16(&mut image, 52, ELF_HEADER_SIZE as u16);
    put_u16(&mut image, 54, PROGRAM_HEADER_SIZE as u16);
    put_u16(&mut image, 56, PHDRS as u16);
    put_u16(&mut image, 58, 0);
    put_u16(&mut image, 60, 0);
    put_u16(&mut image, 62, 0);

    let phdr = |image: &mut Vec<u8>,
                    index: usize,
                    ptype: u32,
                    flags: u32,
                    offset: u64,
                    vaddr: u64,
                    filesz: u64,
                    memsz: u64,
                    align: u64| {
        let ph = ELF_HEADER_SIZE + index * PROGRAM_HEADER_SIZE;
        put_u32(image, ph, ptype);
        put_u32(image, ph + 4, flags);
        put_u64(image, ph + 8, offset);
        put_u64(image, ph + 16, vaddr);
        put_u64(image, ph + 24, vaddr);
        put_u64(image, ph + 32, filesz);
        put_u64(image, ph + 40, memsz);
        put_u64(image, ph + 48, align);
    };
    // PT_PHDR
    phdr(
        &mut image,
        0,
        6,
        4,
        ELF_HEADER_SIZE as u64,
        BASE_ADDR + ELF_HEADER_SIZE as u64,
        (PHDRS * PROGRAM_HEADER_SIZE) as u64,
        (PHDRS * PROGRAM_HEADER_SIZE) as u64,
        8,
    );
    // PT_INTERP
    phdr(
        &mut image,
        1,
        3,
        4,
        interp_off as u64,
        BASE_ADDR + interp_off as u64,
        interp.len() as u64,
        interp.len() as u64,
        1,
    );
    // PT_LOAD R+X: headers, interpreter string and code.
    phdr(
        &mut image,
        2,
        1,
        5,
        0,
        BASE_ADDR,
        text_off + text_len,
        text_off + text_len,
        PAGE,
    );
    // PT_LOAD R: read-only data and the dynamic tables.
    phdr(
        &mut image,
        3,
        1,
        4,
        ro_file_off,
        ro_va,
        ro_len as u64,
        ro_len as u64,
        PAGE,
    );
    // PT_LOAD RW: initialized data, .dynamic and bss.
    phdr(
        &mut image,
        4,
        1,
        6,
        rw_file_off,
        rw_va,
        rw_data.len() as u64,
        rw_memsz,
        PAGE,
    );
    // PT_DYNAMIC
    phdr(
        &mut image,
        5,
        2,
        6,
        rw_file_off + rw_dyn_off as u64,
        dynamic_va,
        (dynamic.len() * 16) as u64,
        (dynamic.len() * 16) as u64,
        8,
    );
    // PT_GNU_RELRO: GOT slots and .dynamic, read-only after relocation.
    // The memory size extends to the page boundary (the tail is the
    // zero-fill gap before .bss): the loader rounds the RELRO end down to
    // a page, so a RELRO ending mid-page would protect nothing.
    phdr(
        &mut image,
        6,
        0x6474_e552,
        4,
        rw_file_off,
        rw_va,
        rw_data.len() as u64,
        align_up_u64(rw_data.len() as u64, PAGE),
        1,
    );
    // PT_GNU_STACK: RW, non-executable stack.
    phdr(&mut image, 7, 0x6474_e551, 6, 0, 0, 0, 0, 16);

    image[interp_off..interp_off + interp.len()].copy_from_slice(interp);
    image.extend_from_slice(&code.code);
    image.resize(ro_file_off as usize, 0);
    image.extend_from_slice(&data.rdata);
    let ro_base = ro_file_off as usize;
    image.resize(ro_base + dynstr_off, 0);
    image.extend_from_slice(&dynstr);
    image.resize(ro_base + dynsym_off, 0);
    image.extend_from_slice(&dynsym);
    image.resize(ro_base + rela_off, 0);
    image.extend_from_slice(&rela);
    image.resize(rw_file_off as usize, 0);
    image.extend_from_slice(&rw_data);
    Ok(image)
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

