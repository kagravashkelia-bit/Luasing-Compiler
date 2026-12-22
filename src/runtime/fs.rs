use super::*;

impl<'a> RuntimeGen<'a> {
    pub(crate) fn emit_list_dir(&mut self, label: &str) -> Result<(), String> {
        if self.target == Target::LinuxX64 {
            return self.emit_linux_list_dir(label);
        }
        self.emit_win_list_dir(label)
    }

    pub(crate) fn emit_mkdir(&mut self, label: &str) -> Result<(), String> {
        if self.target == Target::LinuxX64 {
            return self.emit_linux_mkdir(label);
        }
        self.asm.label(label);
        self.prologue(32);
        self.asm.xor_rr(Reg::Rdx, Reg::Rdx);
        self.call_import("kernel32.dll", "CreateDirectoryA");
        self.asm.mov_eax_eax();
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, &format!("{label}_fail"));
        self.asm.xor_eax_eax();
        self.epilogue();
        self.asm.label(&format!("{label}_fail"));
        self.asm.mov_ri(Reg::Rax, -1);
        self.epilogue();
        Ok(())
    }

    pub(crate) fn emit_remove(&mut self, label: &str) -> Result<(), String> {
        if self.target == Target::LinuxX64 {
            return self.emit_linux_remove(label);
        }
        self.asm.label(label);
        self.prologue(32);
        self.call_import("kernel32.dll", "DeleteFileA");
        self.asm.mov_eax_eax();
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, &format!("{label}_fail"));
        self.asm.xor_eax_eax();
        self.epilogue();
        self.asm.label(&format!("{label}_fail"));
        self.asm.mov_ri(Reg::Rax, -1);
        self.epilogue();
        Ok(())
    }

    pub(crate) fn emit_getenv(&mut self, label: &str) -> Result<(), String> {
        if self.target == Target::LinuxX64 {
            return self.emit_linux_getenv(label);
        }
        self.ensure("__rt_alloc")?;
        let notfound = format!("{label}_notfound");
        self.asm.label(label);
        self.prologue(64);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx); // name
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.xor_rr(Reg::Rdx, Reg::Rdx);
        self.asm.xor_rr(Reg::R8, Reg::R8);
        self.call_import("kernel32.dll", "GetEnvironmentVariableA");
        self.asm.mov_eax_eax();
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, &notfound);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rax); // size with NUL
        self.asm.call_label("__rt_alloc");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::Rax); // buffer
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -24));
        self.asm.mov_rm(Reg::R8, Mem::base(Reg::Rbp, -16));
        self.call_import("kernel32.dll", "GetEnvironmentVariableA");
        self.asm.mov_eax_eax();
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, &notfound);
        // Force a terminating NUL inside the allocated buffer in case the
        // variable grew between the two GetEnvironmentVariableA calls.
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -16));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::E, &notfound);
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -24));
        self.asm.add_rr(Reg::R10, Reg::R11);
        self.asm.mov_mem8_imm(Mem::base(Reg::R10, -1), 0);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -24));
        self.epilogue();
        self.asm.label(&notfound);
        self.asm.lea(Reg::Rax, Mem::rip("__rt_empty"));
        self.epilogue();
        Ok(())
    }

    pub(crate) fn emit_random_int(&mut self, label: &str) -> Result<(), String> {
        if self.target == Target::LinuxX64 {
            return self.emit_linux_random_int(label);
        }
        let ok = format!("{label}_ok");
        let full = format!("{label}_full");
        let sample = format!("{label}_sample");
        let accept = format!("{label}_accept");
        let fallback = format!("{label}_fallback");
        let ret = format!("{label}_ret");
        self.asm.label(label);
        // 96 bytes keeps our locals above the 32-byte Windows shadow space.
        self.prologue(96);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx); // lo
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdx); // hi
        // Swap when lo > hi.
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -8));
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -16));
        self.asm.cmp_rr(Reg::Rax, Reg::R10);
        self.asm.jcc(Cond::Le, &ok);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::R10);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rax);
        self.asm.label(&ok);
        // span = hi - lo + 1 (wrapping). diff == -1 is the full i64 range.
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -16));
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -8));
        self.asm.sub_rr(Reg::Rax, Reg::R10);
        self.asm.cmp_ri(Reg::Rax, -1);
        self.asm.jcc(Cond::E, &full);
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, &fallback); // hi == lo
        self.asm.add_ri(Reg::Rax, 1);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::Rax); // span
        // limit = 2^64 mod span; accept r < 2^64 - limit (or all if rem == 0).
        self.asm.xor_eax_eax();
        self.asm.mov_ri(Reg::Rdx, 1);
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -24));
        self.asm.div_r(Reg::R10); // RDX = 2^64 % span
        self.asm.mov_rr(Reg::R11, Reg::Rdx);
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::E, &format!("{label}_no_limit"));
        self.asm.neg_r(Reg::R11);
        self.asm.label(&format!("{label}_no_limit"));
        self.asm.mov_mr(Mem::base(Reg::Rbp, -40), Reg::R11); // limit (0 = all)
        self.asm.label(&sample);
        self.asm.xor_rr(Reg::Rcx, Reg::Rcx);
        self.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -32));
        self.asm.mov_ri(Reg::R8, 8);
        self.asm.mov_ri(Reg::R9, 2);
        self.call_import("bcrypt.dll", "BCryptGenRandom");
        self.asm.mov_eax_eax();
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::Ne, &fallback);
        self.asm.mov_rm(Reg::R9, Mem::base(Reg::Rbp, -40));
        self.asm.test_rr(Reg::R9, Reg::R9);
        self.asm.jcc(Cond::E, &accept);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -32));
        self.asm.cmp_rr(Reg::Rax, Reg::R9);
        self.asm.jcc(Cond::B, &accept);
        self.asm.jmp_label(&sample);
        self.asm.label(&accept);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -32));
        self.asm.xor_rr(Reg::Rdx, Reg::Rdx);
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -24));
        self.asm.div_r(Reg::R10);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -8));
        self.asm.add_rr(Reg::Rax, Reg::Rdx);
        self.asm.jmp_label(&ret);
        self.asm.label(&full);
        // Full i64 range: any 64-bit value added to lo is uniform.
        self.asm.xor_rr(Reg::Rcx, Reg::Rcx);
        self.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -32));
        self.asm.mov_ri(Reg::R8, 8);
        self.asm.mov_ri(Reg::R9, 2);
        self.call_import("bcrypt.dll", "BCryptGenRandom");
        self.asm.mov_eax_eax();
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::Ne, &fallback);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -8));
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -32));
        self.asm.add_rr(Reg::Rax, Reg::R10);
        self.asm.jmp_label(&ret);
        self.asm.label(&fallback);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -8));
        self.asm.label(&ret);
        self.epilogue();
        Ok(())
    }

    pub(crate) fn emit_time_ms(&mut self, label: &str) -> Result<(), String> {
        if self.target == Target::LinuxX64 {
            return self.emit_linux_time_ms(label);
        }
        self.asm.label(label);
        self.prologue(32);
        self.call_import("kernel32.dll", "GetTickCount64");
        self.epilogue();
        Ok(())
    }

    /// `list_dir(path) -> text` on Windows via FindFirstFileA/FindNextFileA.
    /// Two passes: the first sums the entry name lengths, the second copies the
    /// names (separated by '\n') into one arena allocation.
    pub(crate) fn emit_win_list_dir(&mut self, label: &str) -> Result<(), String> {
        self.ensure("__rt_strlen_bytes")?;
        self.ensure("__rt_alloc")?;
        let empty = format!("{label}_empty");
        let copy_path = format!("{label}_copypath");
        let copy_done = format!("{label}_copydone");
        let p1_loop = format!("{label}_p1loop");
        let p1_count = format!("{label}_p1count");
        let p1_len = format!("{label}_p1len");
        let p1_len_done = format!("{label}_p1lendone");
        let p1_advance = format!("{label}_p1advance");
        let p2_loop = format!("{label}_p2loop");
        let p2_copy = format!("{label}_p2copy");
        let p2_nonewline = format!("{label}_p2nonewline");
        let p2_len = format!("{label}_p2len");
        let p2_len_done = format!("{label}_p2lendone");
        let p2_advance = format!("{label}_p2advance");
        let p2_close = format!("{label}_p2close");
        let done = format!("{label}_done");
        self.asm.label(label);
        self.prologue(384);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -56), Reg::Rbx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx); // path
        // pattern = path + "\\*" in the arena
        self.asm.call_label("__rt_strlen_bytes");
        self.asm.add_ri(Reg::Rax, 3);
        self.asm.call_label("__rt_alloc");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rax); // pattern
        self.asm.mov_rm(Reg::R8, Mem::base(Reg::Rbp, -16));
        self.asm.mov_rm(Reg::R9, Mem::base(Reg::Rbp, -8));
        self.asm.xor_rr(Reg::R10, Reg::R10);
        self.asm.label(&copy_path);
        self.asm
            .movzx_rm8(Reg::R11, Mem::index(Reg::R9, Reg::R10, 1, 0));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::E, &copy_done);
        self.asm
            .mov_mr_byte(Mem::index(Reg::R8, Reg::R10, 1, 0), Reg::R11);
        self.asm.inc_r(Reg::R10);
        self.asm.jmp_label(&copy_path);
        self.asm.label(&copy_done);
        self.asm.mov_mem8_imm(Mem::index(Reg::R8, Reg::R10, 1, 0), 92); // '\\'
        self.asm.inc_r(Reg::R10);
        self.asm.mov_mem8_imm(Mem::index(Reg::R8, Reg::R10, 1, 0), 42); // '*'
        self.asm.inc_r(Reg::R10);
        self.asm.mov_mem8_imm(Mem::index(Reg::R8, Reg::R10, 1, 0), 0);
        // pass 1: total length (name + '\n' per entry)
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -16));
        self.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -384));
        self.call_import("kernel32.dll", "FindFirstFileA");
        self.asm.cmp_ri(Reg::Rax, -1);
        self.asm.jcc(Cond::E, &empty);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::Rax); // handle
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -32), 0); // total
        self.asm.label(&p1_loop);
        self.asm.lea(Reg::R10, Mem::base(Reg::Rbp, -340)); // cFileName
        self.asm.movzx_rm8(Reg::R11, Mem::base(Reg::R10, 0));
        self.asm.cmp_ri(Reg::R11, 46); // '.'
        self.asm.jcc(Cond::Ne, &p1_count);
        self.asm.movzx_rm8(Reg::R11, Mem::base(Reg::R10, 1));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::E, &p1_advance);
        self.asm.cmp_ri(Reg::R11, 46);
        self.asm.jcc(Cond::Ne, &p1_count);
        self.asm.movzx_rm8(Reg::R11, Mem::base(Reg::R10, 2));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::E, &p1_advance);
        self.asm.label(&p1_count);
        self.asm.xor_rr(Reg::R9, Reg::R9);
        self.asm.label(&p1_len);
        self.asm
            .movzx_rm8(Reg::R11, Mem::index(Reg::R10, Reg::R9, 1, 0));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::E, &p1_len_done);
        self.asm.inc_r(Reg::R9);
        self.asm.jmp_label(&p1_len);
        self.asm.label(&p1_len_done);
        self.asm.add_ri(Reg::R9, 1);
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -32));
        self.asm.add_rr(Reg::R11, Reg::R9);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::R11);
        self.asm.label(&p1_advance);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -24));
        self.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -384));
        self.call_import("kernel32.dll", "FindNextFileA");
        self.asm.mov_eax_eax();
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::Ne, &p1_loop);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -24));
        self.call_import("kernel32.dll", "FindClose");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -32));
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, &empty);
        self.asm.dec_r(Reg::Rax); // drop the last newline
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::Rax);
        // allocate total + 1
        self.asm.add_ri(Reg::Rax, 1);
        self.asm.call_label("__rt_alloc");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -40), Reg::Rax); // base
        self.asm.mov_mr(Mem::base(Reg::Rbp, -48), Reg::Rax); // out ptr
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -32));
        self.asm.add_rr(Reg::R11, Reg::Rax);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -64), Reg::R11); // limit
        // pass 2: copy names
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -16));
        self.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -384));
        self.call_import("kernel32.dll", "FindFirstFileA");
        self.asm.cmp_ri(Reg::Rax, -1);
        self.asm.jcc(Cond::E, &empty);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::Rax);
        self.asm.label(&p2_loop);
        self.asm.lea(Reg::R10, Mem::base(Reg::Rbp, -340));
        self.asm.movzx_rm8(Reg::R11, Mem::base(Reg::R10, 0));
        self.asm.cmp_ri(Reg::R11, 46);
        self.asm.jcc(Cond::Ne, &p2_copy);
        self.asm.movzx_rm8(Reg::R11, Mem::base(Reg::R10, 1));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::E, &p2_advance);
        self.asm.cmp_ri(Reg::R11, 46);
        self.asm.jcc(Cond::Ne, &p2_copy);
        self.asm.movzx_rm8(Reg::R11, Mem::base(Reg::R10, 2));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::E, &p2_advance);
        self.asm.label(&p2_copy);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -48));
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -64));
        self.asm.cmp_rr(Reg::Rax, Reg::R11);
        self.asm.jcc(Cond::Ae, &p2_close);
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -40));
        self.asm.cmp_rr(Reg::Rax, Reg::R11);
        self.asm.jcc(Cond::E, &p2_nonewline);
        self.asm.mov_mem8_imm(Mem::base(Reg::Rax, 0), 10);
        self.asm.inc_r(Reg::Rax);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -48), Reg::Rax);
        self.asm.label(&p2_nonewline);
        self.asm.lea(Reg::R10, Mem::base(Reg::Rbp, -340));
        self.asm.xor_rr(Reg::R9, Reg::R9);
        self.asm.label(&p2_len);
        self.asm
            .movzx_rm8(Reg::R11, Mem::index(Reg::R10, Reg::R9, 1, 0));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::E, &p2_len_done);
        self.asm.mov_rm(Reg::R8, Mem::base(Reg::Rbp, -48));
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -64));
        self.asm.cmp_rr(Reg::R8, Reg::Rax);
        self.asm.jcc(Cond::Ae, &p2_close);
        self.asm.mov_mr_byte(Mem::base(Reg::R8, 0), Reg::R11);
        self.asm.inc_r(Reg::R8);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -48), Reg::R8);
        self.asm.inc_r(Reg::R9);
        self.asm.jmp_label(&p2_len);
        self.asm.label(&p2_len_done);
        self.asm.label(&p2_advance);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -24));
        self.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -384));
        self.call_import("kernel32.dll", "FindNextFileA");
        self.asm.mov_eax_eax();
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::Ne, &p2_loop);
        self.asm.label(&p2_close);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -24));
        self.call_import("kernel32.dll", "FindClose");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -48));
        self.asm.mov_mem8_imm(Mem::base(Reg::Rcx, 0), 0);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -40));
        self.asm.jmp_label(&done);
        self.asm.label(&empty);
        self.asm.lea(Reg::Rax, Mem::rip("__rt_empty"));
        self.asm.label(&done);
        self.asm.mov_rm(Reg::Rbx, Mem::base(Reg::Rbp, -56));
        self.epilogue();
        Ok(())
    }
}
