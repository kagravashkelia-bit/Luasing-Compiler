//! Minimal ELF64 executable writer for the linux-x64 target.
//!
//! The generated file is a static, position-fixed `ET_EXEC` image with two
//! `PT_LOAD` segments: one read/execute segment holding the ELF headers and
//! the code, and one read/write segment holding initialized data followed by
//! `.bss` (zero-filled at load time because its memory size exceeds its file
//! size). No interpreter, dynamic section or symbol table is emitted, so the
//! kernel loads the image directly.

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
    let headers_len = ELF_HEADER_SIZE + 3 * PROGRAM_HEADER_SIZE;
    let text_off = headers_len as u64;
    let text_va = BASE_ADDR + text_off;
    let text_len = code.code.len() as u64;

    // Read/write segment: rodata, then data, then bss.
    let rw_file_off = align_up_u64(text_off + text_len, PAGE);
    let rw_va = BASE_ADDR + rw_file_off;
    let mut rw_payload = Vec::new();
    rw_payload.extend_from_slice(&data.rdata);
    let data_off = rw_payload.len();
    rw_payload.extend_from_slice(&data.data);
    let rw_filesz = rw_payload.len() as u64;
    let rw_memsz = rw_filesz + data.bss_size as u64;

    let rdata_rva = rw_va;
    let data_rva = rw_va + data_off as u64;
    let bss_rva = rw_va + rw_filesz;

    let mut external: HashMap<String, u64> = HashMap::new();
    for (label, (sec, off)) in data.labels() {
        let rva = match sec {
            crate::pe::Section::Rdata => rdata_rva + off as u64,
            crate::pe::Section::Data => data_rva + off as u64,
            crate::pe::Section::Bss => bss_rva + off as u64,
        };
        external.insert(label.clone(), rva);
    }
    code.resolve(text_va, &external)?;

    if entry_offset >= code.code.len() {
        return Err("entry point outside the code".to_string());
    }
    let entry = text_va + entry_offset as u64;

    let mut image = vec![0u8; headers_len];
    // e_ident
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
    put_u16(&mut image, 56, 3); // e_phnum
    put_u16(&mut image, 58, 0);
    put_u16(&mut image, 60, 0);
    put_u16(&mut image, 62, 0);

    // PT_LOAD: headers + code, read + execute.
    let ph1 = ELF_HEADER_SIZE;
    put_u32(&mut image, ph1, 1); // PT_LOAD
    put_u32(&mut image, ph1 + 4, 5); // PF_R | PF_X
    put_u64(&mut image, ph1 + 8, 0); // p_offset
    put_u64(&mut image, ph1 + 16, BASE_ADDR); // p_vaddr
    put_u64(&mut image, ph1 + 24, BASE_ADDR); // p_paddr
    put_u64(&mut image, ph1 + 32, text_off + text_len); // p_filesz
    put_u64(&mut image, ph1 + 40, text_off + text_len); // p_memsz
    put_u64(&mut image, ph1 + 48, PAGE); // p_align

    // PT_LOAD: data + bss, read + write.
    let ph2 = ELF_HEADER_SIZE + PROGRAM_HEADER_SIZE;
    put_u32(&mut image, ph2, 1); // PT_LOAD
    put_u32(&mut image, ph2 + 4, 6); // PF_R | PF_W
    put_u64(&mut image, ph2 + 8, rw_file_off); // p_offset
    put_u64(&mut image, ph2 + 16, rw_va); // p_vaddr
    put_u64(&mut image, ph2 + 24, rw_va); // p_paddr
    put_u64(&mut image, ph2 + 32, rw_filesz); // p_filesz
    put_u64(&mut image, ph2 + 40, rw_memsz); // p_memsz
    put_u64(&mut image, ph2 + 48, PAGE); // p_align

    // GNU_STACK: RW, explicitly non-executable stack.
    let ph3 = ELF_HEADER_SIZE + 2 * PROGRAM_HEADER_SIZE;
    put_u32(&mut image, ph3, 0x6474_e551); // PT_GNU_STACK
    put_u32(&mut image, ph3 + 4, 6); // PF_R | PF_W
    put_u64(&mut image, ph3 + 8, 0);
    put_u64(&mut image, ph3 + 16, 0);
    put_u64(&mut image, ph3 + 24, 0);
    put_u64(&mut image, ph3 + 32, 0);
    put_u64(&mut image, ph3 + 40, 0);
    put_u64(&mut image, ph3 + 48, 16);

    image.extend_from_slice(&code.code);
    image.resize(rw_file_off as usize, 0);
    image.extend_from_slice(&rw_payload);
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
