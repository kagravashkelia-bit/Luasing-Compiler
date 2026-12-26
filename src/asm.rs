use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum Reg {
    Rax = 0,
    Rcx = 1,
    Rdx = 2,
    Rbx = 3,
    Rsp = 4,
    Rbp = 5,
    Rsi = 6,
    Rdi = 7,
    R8 = 8,
    R9 = 9,
    R10 = 10,
    R11 = 11,
    R12 = 12,
    R13 = 13,
    R14 = 14,
    R15 = 15,
}

impl Reg {
    pub fn num(self) -> u8 {
        self as u8
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cond {
    E,
    Ne,
    O,
    L,
    Ge,
    Le,
    G,
    Ae,
    B,
    Be,
    A,
    /// Parity set (unordered result of a floating-point compare).
    P,
    /// Parity clear (ordered result of a floating-point compare).
    Np,
}

#[derive(Clone, Debug)]
pub enum Rm {
    Reg(Reg),
    Mem(Mem),
}

impl From<Reg> for Rm {
    fn from(r: Reg) -> Self {
        Rm::Reg(r)
    }
}

impl From<Mem> for Rm {
    fn from(m: Mem) -> Self {
        Rm::Mem(m)
    }
}

#[derive(Clone, Debug)]
pub enum Mem {
    Base(Reg, i32),
    BaseIndex(Reg, Reg, u8, i32),
    Rip(String),
}

impl Mem {
    pub fn base(reg: Reg, disp: i32) -> Self {
        Mem::Base(reg, disp)
    }
    pub fn index(base: Reg, index: Reg, scale: u8, disp: i32) -> Self {
        Mem::BaseIndex(base, index, scale, disp)
    }
    pub fn rip(target: &str) -> Self {
        Mem::Rip(target.to_string())
    }
}

#[derive(Clone, Debug)]
pub struct Fixup {
    pub at: usize,
    pub target: String,
    pub size: u8, // displacement width in bytes (1 or 4)
    // Instruction bytes that follow the displacement (an immediate).
    pub trailing: usize,
    // True for a call/jmp/jcc displacement (R_X86_64_PLT32 in an object),
    // false for a RIP-relative data reference (R_X86_64_PC32).
    pub call: bool,
}

#[derive(Default)]
pub struct Asm {
    pub code: Vec<u8>,
    labels: HashMap<String, usize>,
    fixups: Vec<Fixup>,
    fixup_ends: Vec<usize>,
    errors: Vec<String>,
}

impl Clone for Asm {
    fn clone(&self) -> Self {
        Asm {
            code: Vec::new(),
            labels: HashMap::new(),
            fixups: self.fixups.clone(),
            fixup_ends: self.fixup_ends.clone(),
            errors: self.errors.clone(),
        }
    }
}

impl Asm {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_code(&mut self, code: Vec<u8>) {
        self.code = code;
    }

    pub fn clear_diagnostics(&mut self) {
        self.errors.clear();
    }

    pub fn diagnostics(&self) -> &[String] {
        &self.errors
    }

    pub fn pos(&self) -> usize {
        self.code.len()
    }

    pub fn label(&mut self, name: &str) {
        if self
            .labels
            .insert(name.to_string(), self.code.len())
            .is_some()
        {
            self.errors
                .push(format!("etiqueta interna duplicada: {name}"));
        }
    }

    pub fn label_offset(&self, name: &str) -> Option<usize> {
        self.labels.get(name).copied()
    }

    /// Every label defined in the code section with its byte offset.
    pub fn labels(&self) -> impl Iterator<Item = (&str, usize)> {
        self.labels.iter().map(|(k, v)| (k.as_str(), *v))
    }

    /// Unresolved references recorded while emitting, in emission order.
    pub fn fixups(&self) -> &[Fixup] {
        &self.fixups
    }

    /// Fail if an internal label was defined twice (the object writer patches
    /// displacements itself and does not run `resolve`).
    pub fn check_errors(&self) -> Result<(), String> {
        if let Some(e) = self.errors.first() {
            return Err(e.clone());
        }
        Ok(())
    }

    pub fn resolve(&mut self, text_va: u64, external: &HashMap<String, u64>) -> Result<(), String> {
        if let Some(e) = self.errors.first() {
            return Err(e.clone());
        }
        for fix in &self.fixups {
            let target = if let Some(off) = self.labels.get(&fix.target) {
                text_va
                    .checked_add(*off as u64)
                    .ok_or_else(|| "address overflow".to_string())?
            } else if let Some(addr) = external.get(&fix.target) {
                *addr
            } else {
                return Err(format!("unresolved internal reference: {}", fix.target));
            };
            let end = text_va + fix.at as u64 + fix.size as u64 + fix.trailing as u64;
            let disp = target as i128 - end as i128;
            if fix.size == 1 {
                if disp < -128 || disp > 127 {
                    return Err("short jump out of range".to_string());
                }
                if fix.at + 1 > self.code.len() {
                    return Err("code patch out of range".to_string());
                }
                self.code[fix.at] = disp as i8 as u8;
                continue;
            }
            if disp < i32::MIN as i128 || disp > i32::MAX as i128 {
                return Err("image too large: relative jump out of range".to_string());
            }
            let bytes = (disp as i32).to_le_bytes();
            if fix.at + 4 > self.code.len() {
                return Err("code patch out of range".to_string());
            }
            self.code[fix.at..fix.at + 4].copy_from_slice(&bytes);
        }
        Ok(())
    }

    pub fn raw(&mut self, bytes: &[u8]) {
        self.code.extend_from_slice(bytes);
    }

    fn rex(&mut self, w: bool, r: u8, x: u8, b: u8, force: bool) {
        let rex = 0x40
            | ((w as u8) << 3)
            | (((r >> 3) & 1) << 2)
            | (((x >> 3) & 1) << 1)
            | ((b >> 3) & 1);
        if rex != 0x40 || force {
            self.code.push(rex);
        }
    }

    fn emit_rm(&mut self, prefix: &[u8], opcode: &[u8], w: bool, reg: u8, rm: Rm, byte: bool) {
        self.code.extend_from_slice(prefix);
        let (x, b) = match &rm {
            Rm::Reg(r) => (0u8, r.num()),
            Rm::Mem(Mem::Base(b, _)) => (0u8, b.num()),
            Rm::Mem(Mem::BaseIndex(b, x, _, _)) => (x.num(), b.num()),
            Rm::Mem(Mem::Rip(_)) => (0u8, 0u8),
        };
        let force_rex = byte && (reg & 7) >= 4;
        self.rex(w, reg, x, b, force_rex);
        self.code.extend_from_slice(opcode);
        match rm {
            Rm::Reg(r) => {
                self.code.push(0xC0 | ((reg & 7) << 3) | (r.num() & 7));
            }
            Rm::Mem(Mem::Base(base, disp)) => {
                // [rbp]/[r13] with mod=00 means "no base": disp8 form is only
                // valid with a non-zero displacement for those bases.
                let disp8_ok =
                    (-128..=127).contains(&disp) && !((base.num() & 7) == 5 && disp == 0);
                if disp8_ok {
                    // mod=01, disp8: 3 bytes shorter than disp32.
                    self.code.push(0x40 | ((reg & 7) << 3) | (base.num() & 7));
                    if (base.num() & 7) == 4 {
                        self.code.push(0x24);
                    }
                    self.code.push(disp as i8 as u8);
                } else {
                    self.code.push(0x80 | ((reg & 7) << 3) | (base.num() & 7));
                    if (base.num() & 7) == 4 {
                        self.code.push(0x24);
                    }
                    self.code.extend_from_slice(&disp.to_le_bytes());
                }
            }
            Rm::Mem(Mem::BaseIndex(base, index, scale, disp)) => {
                let scale_bits = match scale {
                    1 => 0,
                    2 => 1,
                    4 => 2,
                    8 => 3,
                    _ => 0,
                };
                if (-128..=127).contains(&disp) {
                    self.code.push(0x40 | ((reg & 7) << 3) | 4);
                    self.code
                        .push((scale_bits << 6) | ((index.num() & 7) << 3) | (base.num() & 7));
                    self.code.push(disp as i8 as u8);
                } else {
                    self.code.push(0x80 | ((reg & 7) << 3) | 4);
                    self.code
                        .push((scale_bits << 6) | ((index.num() & 7) << 3) | (base.num() & 7));
                    self.code.extend_from_slice(&disp.to_le_bytes());
                }
            }
            Rm::Mem(Mem::Rip(label)) => {
                self.code.push(((reg & 7) << 3) | 5);
                let at = self.code.len();
                self.fixups.push(Fixup {
                    at,
                    target: label,
                    size: 4,
                    trailing: 0,
                    call: false,
                });
                self.code.extend_from_slice(&[0, 0, 0, 0]);
                self.fixup_ends.push(at + 4);
            }
        }
    }

    fn alu_rr(&mut self, opcode: u8, dst: Reg, src: Reg) {
        self.emit_rm(&[], &[opcode], true, src.num(), Rm::Reg(dst), false);
    }

    fn alu_ri(&mut self, ext: u8, dst: Reg, imm: i64) {
        if imm < i32::MIN as i64 || imm > i32::MAX as i64 {
            self.errors
                .push(format!("64-bit immediate not supported in ALU: {imm}"));
            return;
        }
        self.emit_rm(&[], &[0x81], true, ext, Rm::Reg(dst), false);
        self.code.extend_from_slice(&(imm as i32).to_le_bytes());
    }

    pub fn mov_rr(&mut self, dst: Reg, src: Reg) {
        // Self-moves are no-ops (and never set flags): omit them.
        if dst == src {
            return;
        }
        self.alu_rr(0x89, dst, src);
    }
    pub fn add_rr(&mut self, dst: Reg, src: Reg) {
        self.alu_rr(0x01, dst, src);
    }
    pub fn sub_rr(&mut self, dst: Reg, src: Reg) {
        self.alu_rr(0x29, dst, src);
    }
    pub fn and_rr(&mut self, dst: Reg, src: Reg) {
        self.alu_rr(0x21, dst, src);
    }
    pub fn or_rr(&mut self, dst: Reg, src: Reg) {
        self.alu_rr(0x09, dst, src);
    }
    pub fn xor_rr(&mut self, dst: Reg, src: Reg) {
        self.alu_rr(0x31, dst, src);
    }
    pub fn cmp_rr(&mut self, dst: Reg, src: Reg) {
        self.alu_rr(0x39, dst, src);
    }
    pub fn test_rr(&mut self, dst: Reg, src: Reg) {
        self.alu_rr(0x85, dst, src);
    }

    pub fn mov_ri(&mut self, dst: Reg, value: i64) {
        // `mov r32, imm32` zero-extends: identical result in 5-6 bytes
        // instead of 10 for every non-negative value that fits in u32.
        if (0..=u32::MAX as i64).contains(&value) {
            let r = dst.num();
            if r >= 8 {
                self.code.push(0x41);
            }
            self.code.push(0xB8 | (r & 7));
            self.code.extend_from_slice(&(value as u32).to_le_bytes());
            return;
        }
        // `mov r/m64, imm32` (opcode C7 /0) sign-extends: 7 bytes instead of
        // 10 for negative values that fit in a signed 32-bit integer.
        if (i32::MIN as i64..=i32::MAX as i64).contains(&value) {
            let r = dst.num();
            self.rex(true, 0, 0, r, false);
            self.code.push(0xC7);
            self.code.push(0xC0 | (r & 7));
            self.code.extend_from_slice(&(value as i32).to_le_bytes());
            return;
        }
        let r = dst.num();
        self.rex(true, 0, 0, r, false);
        self.code.push(0xB8 | (r & 7));
        self.code.extend_from_slice(&value.to_le_bytes());
    }

    pub fn xor_eax_eax(&mut self) {
        self.code.extend_from_slice(&[0x31, 0xC0]);
    }

    /// Zero-extend EAX into RAX. Useful after Win32 calls that return a
    /// 32-bit BOOL or status in EAX with unspecified upper bits.
    pub fn mov_eax_eax(&mut self) {
        self.code.extend_from_slice(&[0x89, 0xC0]);
    }

    /// 32-bit `test eax, eax`.
    pub fn test_eax(&mut self) {
        self.code.extend_from_slice(&[0x85, 0xC0]);
    }

    pub fn mov_rm(&mut self, dst: Reg, src: impl Into<Rm>) {
        self.emit_rm(&[], &[0x8B], true, dst.num(), src.into(), false);
    }

    pub fn mov_mr(&mut self, dst: Mem, src: Reg) {
        self.emit_rm(&[], &[0x89], true, src.num(), Rm::Mem(dst), false);
    }

    /// `mov dst, dword ptr [src]` zero-extending (32-bit operand): one byte
    /// shorter than the 64-bit form and what the runtime wants for counts.
    pub fn mov_rm32(&mut self, dst: Reg, src: impl Into<Rm>) {
        self.emit_rm(&[], &[0x8B], false, dst.num(), src.into(), false);
    }

    /// `mov [dst], dword ptr imm32` without REX.W (opcode C7 /0).
    pub fn mov_mem32_imm_norex(&mut self, dst: Mem, value: i32) {
        let rip = matches!(dst, Mem::Rip(_));
        self.emit_rm(&[], &[0xC7], false, 0, Rm::Mem(dst), false);
        if rip {
            self.set_last_fixup_trailing(4);
        }
        self.code.extend_from_slice(&value.to_le_bytes());
    }

    pub fn movzx_rm8(&mut self, dst: Reg, src: impl Into<Rm>) {
        self.emit_rm(&[], &[0x0F, 0xB6], true, dst.num(), src.into(), false);
    }

    /// `movsx r64, r/m8` (sign-extend a byte).
    pub fn movsx_rm8(&mut self, dst: Reg, src: impl Into<Rm>) {
        self.emit_rm(&[], &[0x0F, 0xBE], true, dst.num(), src.into(), false);
    }

    /// `movsx r64, r/m16` (sign-extend a word).
    pub fn movsx_rm16(&mut self, dst: Reg, src: impl Into<Rm>) {
        self.emit_rm(&[], &[0x0F, 0xBF], true, dst.num(), src.into(), false);
    }

    /// `movsxd r64, r/m32` (sign-extend a dword).
    pub fn movsxd_rm32(&mut self, dst: Reg, src: impl Into<Rm>) {
        self.emit_rm(&[], &[0x63], true, dst.num(), src.into(), false);
    }

    /// `mov r/m32, r32` (32-bit store: only the low dword is written).
    pub fn mov_mr32(&mut self, dst: Mem, src: Reg) {
        self.emit_rm(&[], &[0x89], false, src.num(), Rm::Mem(dst), false);
    }

    pub fn movzx_rm16(&mut self, dst: Reg, src: impl Into<Rm>) {
        self.emit_rm(&[], &[0x0F, 0xB7], true, dst.num(), src.into(), false);
    }

    pub fn mov_mr_byte(&mut self, dst: Mem, src: Reg) {
        self.emit_rm(&[], &[0x88], false, src.num(), Rm::Mem(dst), true);
    }

    pub fn mov_rm_byte(&mut self, dst: Reg, src: impl Into<Rm>) {
        self.emit_rm(&[], &[0x8A], false, dst.num(), src.into(), true);
    }

    fn set_last_fixup_trailing(&mut self, trailing: usize) {
        if let Some(f) = self.fixups.last_mut() {
            f.trailing = trailing;
        }
    }

    pub fn mov_mem8_imm(&mut self, dst: Mem, value: u8) {
        let rip = matches!(dst, Mem::Rip(_));
        self.emit_rm(&[], &[0xC6], false, 0, Rm::Mem(dst), false);
        if rip {
            self.set_last_fixup_trailing(1);
        }
        self.code.push(value);
    }

    pub fn mov_mem32_imm(&mut self, dst: Mem, value: i32) {
        let rip = matches!(dst, Mem::Rip(_));
        self.emit_rm(&[], &[0xC7], false, 0, Rm::Mem(dst), false);
        if rip {
            self.set_last_fixup_trailing(4);
        }
        self.code.extend_from_slice(&value.to_le_bytes());
    }

    pub fn mov_mem64_imm(&mut self, dst: Mem, value: i32) {
        let rip = matches!(dst, Mem::Rip(_));
        self.emit_rm(&[], &[0xC7], true, 0, Rm::Mem(dst), false);
        if rip {
            self.set_last_fixup_trailing(4);
        }
        self.code.extend_from_slice(&value.to_le_bytes());
    }

    pub fn mov_mem16_reg(&mut self, dst: Mem, src: Reg) {
        self.emit_rm(&[0x66], &[0x89], false, src.num(), Rm::Mem(dst), false);
    }

    pub fn lea(&mut self, dst: Reg, src: Mem) {
        self.emit_rm(&[], &[0x8D], true, dst.num(), Rm::Mem(src), false);
    }

    pub fn add_ri(&mut self, dst: Reg, imm: i64) {
        self.alu_ri(0, dst, imm);
    }
    pub fn or_ri(&mut self, dst: Reg, imm: i64) {
        self.alu_ri(1, dst, imm);
    }
    pub fn and_ri(&mut self, dst: Reg, imm: i64) {
        self.alu_ri(4, dst, imm);
    }
    /// `and dst, imm8` (sign-extended): used for the shift-count mask (63).
    pub fn and_ri8(&mut self, dst: Reg, imm: i64) {
        self.alu_ri8(4, dst, imm);
    }
    pub fn sub_ri(&mut self, dst: Reg, imm: i64) {
        self.alu_ri(5, dst, imm);
    }
    pub fn xor_ri(&mut self, dst: Reg, imm: i64) {
        self.alu_ri(6, dst, imm);
    }
    pub fn cmp_ri(&mut self, dst: Reg, imm: i64) {
        self.alu_ri(7, dst, imm);
    }
    /// `test dst, imm32` (sign-extended). Used to check low-bit masks
    /// without clobbering the operand (for example `x % 2 == 0`).
    pub fn test_ri(&mut self, dst: Reg, imm: i64) {
        if imm < i32::MIN as i64 || imm > i32::MAX as i64 {
            self.errors
                .push(format!("64-bit immediate not supported in TEST: {imm}"));
            return;
        }
        self.emit_rm(&[], &[0xF7], true, 0, Rm::Reg(dst), false);
        self.code.extend_from_slice(&(imm as i32).to_le_bytes());
    }

    /// `alu dst, imm8` (sign-extended to 64 bits) when it fits: 1 byte less
    /// than `alu dst, imm32` — smaller code, same load cost.
    fn alu_ri8(&mut self, ext: u8, dst: Reg, imm: i64) {
        debug_assert!((-128..=127).contains(&imm));
        self.emit_rm(&[], &[0x83], true, ext, Rm::Reg(dst), false);
        self.code.push(imm as i8 as u8);
    }
    pub fn add_ri8(&mut self, dst: Reg, imm: i64) {
        self.alu_ri8(0, dst, imm);
    }
    pub fn sub_ri8(&mut self, dst: Reg, imm: i64) {
        self.alu_ri8(5, dst, imm);
    }
    pub fn cmp_ri8(&mut self, dst: Reg, imm: i64) {
        self.alu_ri8(7, dst, imm);
    }

    /// `mov reg32, imm32` zero-extends into the 64-bit register: 5 bytes
    /// instead of the 10-byte `mov reg64, imm64` for values that fit.
    pub fn mov_ri_short(&mut self, dst: Reg, value: i64) {
        if (0..=u32::MAX as i64).contains(&value) && value > i8::MAX as i64 {
            let r = dst.num();
            if r >= 8 {
                self.code.push(0x41);
            }
            self.code.push(0xB8 | (r & 7));
            self.code.extend_from_slice(&(value as u32).to_le_bytes());
        } else {
            self.mov_ri(dst, value);
        }
    }

    /// `lea dst, [base]` / `lea dst, [base + index*scale + disp]` go through
    /// the generic emitter already; sparse-displacement memory operands emit
    /// a disp32 always (correct, slightly larger). Keep as is.

    pub fn imul_rr(&mut self, dst: Reg, src: Reg) {
        self.emit_rm(&[], &[0x0F, 0xAF], true, dst.num(), Rm::Reg(src), false);
    }

    /// `imul src` (one-operand): signed RDX:RAX = RAX * src, high half
    /// in RDX. This is the form the magic-number division sequence needs
    /// (the C -O2 shape for `x / const`); the two-operand `imul reg,rm`
    /// only produces the low half.
    pub fn imul_rdx_rax_r(&mut self, src: Reg) {
        self.emit_rm(&[], &[0xF7], true, 5, Rm::Reg(src), false);
    }

    /// `mul src`: unsigned RDX:RAX = RAX * src; high 64 bits land in RDX.
    /// Used by the magic-number division sequence on `|x|` (the high word
    /// of an unsigned multiply is exactly what `((M*|x|)>>64)>>l` needs).
    pub fn mul_rdx_rax_r(&mut self, src: Reg) {
        self.emit_rm(&[], &[0xF7], true, 4, Rm::Reg(src), false);
    }

    /// `imul dst, dst, imm32` (sign-extended to 64 bits).
    pub fn imul_ri(&mut self, dst: Reg, imm: i32) {
        self.emit_rm(&[], &[0x69], true, dst.num(), Rm::Reg(dst), false);
        self.code.extend_from_slice(&imm.to_le_bytes());
    }

    /// `inc dst` in three bytes (64-bit form needs the REX.W prefix).
    pub fn inc_r32(&mut self, dst: Reg) {
        self.rex(false, 0, 0, dst.num(), false);
        self.code.push(0xFF);
        self.code.push(0xC0 | (dst.num() & 7));
    }

    pub fn inc_r(&mut self, dst: Reg) {
        self.emit_rm(&[], &[0xFF], true, 0, Rm::Reg(dst), false);
    }

    pub fn dec_r(&mut self, dst: Reg) {
        self.emit_rm(&[], &[0xFF], true, 1, Rm::Reg(dst), false);
    }

    pub fn neg_r(&mut self, dst: Reg) {
        self.emit_rm(&[], &[0xF7], true, 3, Rm::Reg(dst), false);
    }

    pub fn not_r(&mut self, dst: Reg) {
        self.emit_rm(&[], &[0xF7], true, 2, Rm::Reg(dst), false);
    }

    pub fn cqo(&mut self) {
        self.code.extend_from_slice(&[0x48, 0x99]);
    }

    pub fn idiv_r(&mut self, src: Reg) {
        self.emit_rm(&[], &[0xF7], true, 7, Rm::Reg(src), false);
    }

    pub fn div_r(&mut self, src: Reg) {
        self.emit_rm(&[], &[0xF7], true, 6, Rm::Reg(src), false);
    }

    pub fn shl_ri(&mut self, dst: Reg, imm: u8) {
        self.emit_rm(&[], &[0xC1], true, 4, Rm::Reg(dst), false);
        self.code.push(imm);
    }

    pub fn shr_ri(&mut self, dst: Reg, imm: u8) {
        self.emit_rm(&[], &[0xC1], true, 5, Rm::Reg(dst), false);
        self.code.push(imm);
    }

    pub fn sar_ri(&mut self, dst: Reg, imm: u8) {
        self.emit_rm(&[], &[0xC1], true, 7, Rm::Reg(dst), false);
        self.code.push(imm);
    }

    pub fn shl_cl(&mut self, dst: Reg) {
        self.emit_rm(&[], &[0xD3], true, 4, Rm::Reg(dst), false);
    }
    pub fn shr_cl(&mut self, dst: Reg) {
        self.emit_rm(&[], &[0xD3], true, 5, Rm::Reg(dst), false);
    }
    pub fn sar_cl(&mut self, dst: Reg) {
        self.emit_rm(&[], &[0xD3], true, 7, Rm::Reg(dst), false);
    }

    pub fn push_r(&mut self, reg: Reg) {
        let r = reg.num();
        if r >= 8 {
            self.code.push(0x41);
        }
        self.code.push(0x50 | (r & 7));
    }

    pub fn pop_r(&mut self, reg: Reg) {
        let r = reg.num();
        if r >= 8 {
            self.code.push(0x41);
        }
        self.code.push(0x58 | (r & 7));
    }

    pub fn ret(&mut self) {
        self.code.push(0xC3);
    }
    pub fn leave(&mut self) {
        self.code.push(0xC9);
    }
    pub fn int3(&mut self) {
        self.code.push(0xCC);
    }
    /// `cli`: disable maskable interrupts (freestanding halt loops).
    pub fn cli(&mut self) {
        self.code.push(0xFA);
    }
    pub fn hlt(&mut self) {
        self.code.push(0xF4);
    }
    pub fn ud2(&mut self) {
        self.code.extend_from_slice(&[0x0F, 0x0B]);
    }

    fn rel32_fixup(&mut self, opcode: &[u8], target: &str) {
        self.code.extend_from_slice(opcode);
        let at = self.code.len();
        self.fixups.push(Fixup {
            at,
            target: target.to_string(),
            size: 4,
            trailing: 0,
            call: true,
        });
        self.code.extend_from_slice(&[0, 0, 0, 0]);
        self.fixup_ends.push(at + 4);
    }

    pub fn call_label(&mut self, target: &str) {
        self.rel32_fixup(&[0xE8], target);
    }
    pub fn jmp_label(&mut self, target: &str) {
        self.rel32_fixup(&[0xE9], target);
    }

    /// Short unconditional jump (2 bytes) — only for backwards targets that
    /// are known to be within ±127 bytes (loop heads in tight code).
    pub fn jmp_short_back(&mut self, target: &str) {
        self.code.push(0xEB);
        let at = self.code.len();
        self.fixups.push(Fixup {
            at,
            target: target.to_string(),
            size: 1,
            trailing: 0,
            call: false,
        });
        self.fixup_ends.push(at + 1);
        self.code.extend_from_slice(&[0]);
    }

    pub fn jcc(&mut self, cond: Cond, target: &str) {
        let cc = match cond {
            Cond::E => 0x84,
            Cond::Ne => 0x85,
            Cond::O => 0x80,
            Cond::L => 0x8C,
            Cond::Ge => 0x8D,
            Cond::Le => 0x8E,
            Cond::G => 0x8F,
            Cond::Ae => 0x83,
            Cond::B => 0x82,
            Cond::Be => 0x86,
            Cond::A => 0x87,
            Cond::P => 0x8A,
            Cond::Np => 0x8B,
        };
        self.rel32_fixup(&[0x0F, cc], target);
    }

    pub fn call_reg(&mut self, reg: Reg) {
        self.emit_rm(&[], &[0xFF], false, 2, Rm::Reg(reg), false);
    }

    pub fn call_import(&mut self, iat_label: &str) {
        self.emit_rm(
            &[],
            &[0xFF],
            false,
            2,
            Rm::Mem(Mem::Rip(iat_label.to_string())),
            false,
        );
    }

    pub fn setcc_al(&mut self, cond: Cond) {
        let cc = match cond {
            Cond::E => 0x94,
            Cond::Ne => 0x95,
            Cond::O => 0x90,
            Cond::L => 0x9C,
            Cond::Ge => 0x9D,
            Cond::Le => 0x9E,
            Cond::G => 0x9F,
            Cond::Ae => 0x93,
            Cond::B => 0x92,
            Cond::Be => 0x96,
            Cond::A => 0x97,
            Cond::P => 0x9A,
            Cond::Np => 0x9B,
        };
        self.code.extend_from_slice(&[0x0F, cc, 0xC0]);
    }

    pub fn movzx_eax_al(&mut self) {
        self.code.extend_from_slice(&[0x0F, 0xB6, 0xC0]);
    }

    // ---- SSE2 (scalar double) helpers, used by `real` ----

    /// `movsd xmm, m64`: load a double from memory into an XMM register.
    pub fn movsd_xmm_mem(&mut self, xmm: u8, mem: Mem) {
        self.emit_rm(&[0xF2], &[0x0F, 0x10], false, xmm, Rm::Mem(mem), false);
    }

    /// `movsd m64, xmm`: store a double.
    pub fn movsd_mem_xmm(&mut self, mem: Mem, xmm: u8) {
        self.emit_rm(&[0xF2], &[0x0F, 0x11], false, xmm, Rm::Mem(mem), false);
    }

    /// `movsd xmm, xmm`: copy.
    pub fn movsd_xmm_xmm(&mut self, dst: u8, src: u8) {
        self.code
            .extend_from_slice(&[0xF2, 0x0F, 0x10, 0xC0 | ((dst & 7) << 3) | (src & 7)]);
    }

    /// `movq xmm, r64` (zero-extends into the low lane).
    pub fn movq_xmm_r(&mut self, xmm: u8, src: Reg) {
        self.emit_rm(&[0x66], &[0x0F, 0x6E], true, xmm, Rm::Reg(src), false);
    }

    /// `movq r64, xmm`.
    pub fn movq_r_xmm(&mut self, dst: Reg, xmm: u8) {
        self.emit_rm(&[0x66], &[0x0F, 0x7E], true, xmm, Rm::Reg(dst), false);
    }

    fn sse2_arith(&mut self, opcode: u8, dst: u8, src: u8) {
        self.code
            .extend_from_slice(&[0xF2, 0x0F, opcode, 0xC0 | ((dst & 7) << 3) | (src & 7)]);
    }
    pub fn addsd(&mut self, dst: u8, src: u8) {
        self.sse2_arith(0x58, dst, src);
    }
    pub fn subsd(&mut self, dst: u8, src: u8) {
        self.sse2_arith(0x5C, dst, src);
    }
    pub fn mulsd(&mut self, dst: u8, src: u8) {
        self.sse2_arith(0x59, dst, src);
    }
    pub fn divsd(&mut self, dst: u8, src: u8) {
        self.sse2_arith(0x5E, dst, src);
    }
    pub fn ucomisd(&mut self, a: u8, b: u8) {
        self.code
            .extend_from_slice(&[0x66, 0x0F, 0x2E, 0xC0 | ((a & 7) << 3) | (b & 7)]);
    }
    /// `cvtsi2sd xmm, r64`: signed integer to double (REX.W selects the
    /// 64-bit source; without it the instruction only reads the low 32 bits).
    pub fn cvtsi2sd(&mut self, xmm: u8, src: Reg) {
        self.emit_rm(&[0xF2], &[0x0F, 0x2A], true, xmm, Rm::Reg(src), false);
    }
    /// `cvttsd2si r64, xmm`: double to signed integer, truncated.
    /// ModRM.reg is the destination GPR and r/m is the source XMM register,
    /// which `emit_rm` cannot express (it only models GPR/memory r/m).
    pub fn cvttsd2si(&mut self, dst: Reg, xmm: u8) {
        let rex = 0x48 | (((dst.num() >> 3) & 1) << 2) | ((xmm >> 3) & 1);
        self.code.extend_from_slice(&[
            0xF2,
            rex,
            0x0F,
            0x2C,
            0xC0 | ((dst.num() & 7) << 3) | (xmm & 7),
        ]);
    }
    /// `cvtsi2sd xmm, m64` from a memory operand.
    pub fn cvtsi2sd_mem(&mut self, xmm: u8, mem: Mem) {
        self.emit_rm(&[0xF2], &[0x0F, 0x2A], true, xmm, Rm::Mem(mem), false);
    }

    pub fn sub_rsp(&mut self, amount: i32) {
        self.alu_ri(5, Reg::Rsp, amount as i64);
    }
    pub fn add_rsp(&mut self, amount: i32) {
        self.alu_ri(0, Reg::Rsp, amount as i64);
    }

    /// Emit `sub rsp, imm32` and return the byte position of the immediate so
    /// the compiler can patch the final frame size after compiling the body.
    pub fn sub_rsp_placeholder(&mut self) -> usize {
        self.code.extend_from_slice(&[0x48, 0x81, 0xEC]);
        let at = self.code.len();
        self.code.extend_from_slice(&[0, 0, 0, 0]);
        self.fixup_ends.push(at + 4);
        at
    }

    pub fn patch_u32(&mut self, at: usize, value: u32) -> Result<(), String> {
        if at + 4 > self.code.len() {
            return Err("patch out of range".to_string());
        }
        self.code[at..at + 4].copy_from_slice(&value.to_le_bytes());
        Ok(())
    }

    /// Move the emitted code out and start recording in a fresh buffer.
    /// Labels and fixups stay recorded so forward references resolve later.
    pub fn swap_out_code(&mut self) -> Vec<u8> {
        std::mem::replace(&mut self.code, Vec::new())
    }

    /// Move a previously compiled body back into the buffer.
    pub fn swap_in_code(&mut self, code: Vec<u8>) {
        self.code = code;
    }

    pub fn fixup_targets(&self) -> Vec<String> {
        self.fixups.iter().map(|f| f.target.clone()).collect()
    }

    pub fn fixup_ends(&self) -> Vec<usize> {
        self.fixup_ends.clone()
    }

    pub fn labels_snapshot(&self) -> HashMap<String, usize> {
        self.labels.clone()
    }

    /// Undo the labels and fixups recorded by a compile pass (code bytes and
    /// data already emitted stay).
    pub fn drop_function_artifacts(&mut self) {
        self.labels.clear();
        self.fixups.clear();
        self.fixup_ends.clear();
    }

    pub fn store_imm64(&mut self, dst: Mem, value: i64) {
        self.mov_ri(Reg::R11, value);
        self.mov_mr(dst, Reg::R11);
    }

    /// `mov [dst], reg` with a byte operand and no REX prefix (low registers).
    pub fn mov_mr_byte_plain(&mut self, dst: Mem, src: Reg) {
        self.emit_rm(
            &[],
            &[0x88],
            false,
            src.num(),
            Rm::Mem(dst),
            src.num() >= 4 && src.num() < 8,
        );
    }

    /// `inc reg32` (FF /0 without REX.W): shorter than the 64-bit form.
    pub fn inc_r32_short(&mut self, dst: Reg) {
        self.emit_rm(&[], &[0xFF], false, 0, Rm::Reg(dst), false);
    }
    pub fn dec_r32_short(&mut self, dst: Reg) {
        self.emit_rm(&[], &[0xFF], false, 1, Rm::Reg(dst), false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn rip_mov_byte_imm_counts_trailing_immediate() {
        let mut asm = Asm::new();
        asm.label("target");
        asm.mov_mem8_imm(Mem::rip("target"), 1);
        let len = asm.pos();
        asm.resolve(0x1000, &HashMap::new()).unwrap();
        // C6 05 <disp32> 01: the displacement points at the label, measured
        // from the end of the whole instruction (7 bytes), not from at+4.
        assert_eq!(len, 7);
        assert_eq!(&asm.code[0..2], &[0xC6, 0x05]);
        assert_eq!(i32::from_le_bytes(asm.code[2..6].try_into().unwrap()), -7);
        assert_eq!(asm.code[6], 1);
    }

    #[test]
    fn rip_mov_dword_imm_counts_trailing_immediate() {
        let mut asm = Asm::new();
        asm.label("target");
        asm.mov_mem32_imm(Mem::rip("target"), 0x11223344);
        let len = asm.pos();
        asm.resolve(0x1000, &HashMap::new()).unwrap();
        // C7 05 <disp32> <imm32>
        assert_eq!(len, 10);
        assert_eq!(i32::from_le_bytes(asm.code[2..6].try_into().unwrap()), -10);
        assert_eq!(
            i32::from_le_bytes(asm.code[6..10].try_into().unwrap()),
            0x11223344
        );
    }

    #[test]
    fn rip_mov_qword_imm_counts_trailing_immediate() {
        let mut asm = Asm::new();
        asm.label("target");
        asm.mov_mem64_imm(Mem::rip("target"), 0x11223344);
        let len = asm.pos();
        asm.resolve(0x1000, &HashMap::new()).unwrap();
        // 48 C7 05 <disp32> <imm32>
        assert_eq!(len, 11);
        assert_eq!(i32::from_le_bytes(asm.code[3..7].try_into().unwrap()), -11);
        assert_eq!(
            i32::from_le_bytes(asm.code[7..11].try_into().unwrap()),
            0x11223344
        );
    }
}
