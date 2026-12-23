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

