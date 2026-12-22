use super::*;

impl<'a> RuntimeGen<'a> {
    pub(crate) fn emit_exit(&mut self, label: &str) -> Result<(), String> {
        if self.target == Target::LinuxX64 {
            return self.emit_linux_exit(label);
        }
        self.asm.label(label);
        self.prologue(32);
        self.call_import("kernel32.dll", "ExitProcess");
        self.asm.int3();
        Ok(())
    }

    pub(crate) fn emit_sleep(&mut self, label: &str) -> Result<(), String> {
        if self.target == Target::LinuxX64 {
            return self.emit_linux_sleep(label);
        }
        self.asm.label(label);
        self.prologue(32);
        self.asm.test_rr(Reg::Rcx, Reg::Rcx);
        self.asm.jcc(Cond::Ge, &format!("{label}_nonneg"));
        self.asm.xor_rr(Reg::Rcx, Reg::Rcx);
        self.asm.label(&format!("{label}_nonneg"));
        // Sleep takes a 32-bit DWORD: clamp to 0xFFFFFFFE ms so huge values
        // neither wrap to 0 (no sleep) nor become INFINITE (hang forever).
        self.asm.mov_ri(Reg::R11, 0xFFFF_FFFE_u32 as i64);
        self.asm.cmp_rr(Reg::Rcx, Reg::R11);
        self.asm.jcc(Cond::Le, &format!("{label}_clamped"));
        self.asm.mov_rr(Reg::Rcx, Reg::R11);
        self.asm.label(&format!("{label}_clamped"));
        self.call_import("kernel32.dll", "Sleep");
        self.epilogue();
        Ok(())
    }

    pub(crate) fn emit_system(&mut self, label: &str) -> Result<(), String> {
        if self.target == Target::LinuxX64 {
            return self.emit_linux_system(label);
        }
        self.asm.label(label);
        self.prologue(32);
        self.call_import("msvcrt.dll", "system");
        self.epilogue();
        Ok(())
    }

    pub(crate) fn emit_args_init(&mut self) -> Result<(), String> {
        if self.target == Target::LinuxX64 {
            return self.emit_linux_args_init();
        }
        self.add_bss("__rt_arg_store", 4096, 8)?;
        self.add_bss("__rt_argv", 512, 8)?;
        self.add_bss("__rt_argc", 8, 8)?;
        self.add_bss("__rt_args_ready", 1, 1)?;
        self.asm.label("__rt_args_init");
        self.prologue(64);
        self.call_import("kernel32.dll", "GetCommandLineA");
        self.asm.mov_rr(Reg::R10, Reg::Rax);
        self.asm.lea(Reg::R11, Mem::rip("__rt_arg_store"));
        self.asm.lea(Reg::R9, Mem::rip("__rt_argv"));
        self.asm.xor_rr(Reg::R8, Reg::R8);
        self.asm.label("__rt_args_skip");
        self.asm.movzx_rm8(Reg::Rax, Mem::base(Reg::R10, 0));
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, "__rt_args_finish");
        self.asm.cmp_ri(Reg::Rax, 32);
        self.asm.jcc(Cond::E, "__rt_args_skip_one");
        self.asm.cmp_ri(Reg::Rax, 9);
        self.asm.jcc(Cond::E, "__rt_args_skip_one");
        self.asm.cmp_ri(Reg::R8, 64);
        self.asm.jcc(Cond::Ae, "__rt_args_finish");
        self.asm
            .mov_mr(Mem::index(Reg::R9, Reg::R8, 8, 0), Reg::R11);
        self.asm.xor_rr(Reg::Rdx, Reg::Rdx);
        self.asm.label("__rt_args_token");
        self.asm.movzx_rm8(Reg::Rax, Mem::base(Reg::R10, 0));
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, "__rt_args_token_end");
        self.asm.cmp_ri(Reg::Rax, 34);
        self.asm.jcc(Cond::Ne, "__rt_args_not_quote");
        self.asm.xor_ri(Reg::Rdx, 1);
        self.asm.inc_r(Reg::R10);
        self.asm.jmp_label("__rt_args_token");
        self.asm.label("__rt_args_not_quote");
        self.asm.test_rr(Reg::Rdx, Reg::Rdx);
        self.asm.jcc(Cond::Ne, "__rt_args_store");
        self.asm.cmp_ri(Reg::Rax, 32);
        self.asm.jcc(Cond::E, "__rt_args_token_end");
        self.asm.cmp_ri(Reg::Rax, 9);
        self.asm.jcc(Cond::E, "__rt_args_token_end");
        self.asm.label("__rt_args_store");
        self.asm.lea(Reg::Rcx, Mem::rip("__rt_arg_store"));
        self.asm.add_ri(Reg::Rcx, 4096);
        self.asm.cmp_rr(Reg::R11, Reg::Rcx);
        self.asm.jcc(Cond::Ae, "__rt_args_finish");
        self.asm.mov_mr_byte(Mem::base(Reg::R11, 0), Reg::Rax);
        self.asm.inc_r(Reg::R11);
        self.asm.inc_r(Reg::R10);
        self.asm.jmp_label("__rt_args_token");
        self.asm.label("__rt_args_token_end");
        self.asm.lea(Reg::Rcx, Mem::rip("__rt_arg_store"));
        self.asm.add_ri(Reg::Rcx, 4096);
        self.asm.cmp_rr(Reg::R11, Reg::Rcx);
        self.asm.jcc(Cond::Ae, "__rt_args_finish");
        self.asm.mov_mem8_imm(Mem::base(Reg::R11, 0), 0);
        self.asm.inc_r(Reg::R11);
        self.asm.inc_r(Reg::R8);
        self.asm.jmp_label("__rt_args_skip");
        self.asm.label("__rt_args_skip_one");
        self.asm.inc_r(Reg::R10);
        self.asm.jmp_label("__rt_args_skip");
        self.asm.label("__rt_args_finish");
        self.asm.mov_mr(Mem::rip("__rt_argc"), Reg::R8);
        self.asm.mov_mem8_imm(Mem::rip("__rt_args_ready"), 1);
        self.epilogue();
        Ok(())
    }

    pub(crate) fn emit_argc(&mut self, label: &str) -> Result<(), String> {
        self.ensure("__rt_args_init")?;
        self.asm.label(label);
        self.prologue(32);
        self.asm.movzx_rm8(Reg::R11, Mem::rip("__rt_args_ready"));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::Ne, "__rt_argc_ready");
        self.asm.call_label("__rt_args_init");
        self.asm.label("__rt_argc_ready");
        self.asm.mov_rm(Reg::Rax, Mem::rip("__rt_argc"));
        self.epilogue();
        Ok(())
    }

    pub(crate) fn emit_arg(&mut self, label: &str) -> Result<(), String> {
        if self.target == Target::LinuxX64 {
            return self.emit_linux_arg(label);
        }
        self.ensure("__rt_args_init")?;
        self.asm.label(label);
        self.prologue(64);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx);
        self.asm.movzx_rm8(Reg::R11, Mem::rip("__rt_args_ready"));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::Ne, "__rt_arg_ready");
        self.asm.call_label("__rt_args_init");
        self.asm.label("__rt_arg_ready");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -8));
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::L, "__rt_arg_empty");
        self.asm.mov_rm(Reg::R11, Mem::rip("__rt_argc"));
        self.asm.cmp_rr(Reg::Rax, Reg::R11);
        self.asm.jcc(Cond::Ae, "__rt_arg_empty");
        self.asm.lea(Reg::R10, Mem::rip("__rt_argv"));
        self.asm
            .mov_rm(Reg::Rax, Mem::index(Reg::R10, Reg::Rax, 8, 0));
        self.epilogue();
        self.asm.label("__rt_arg_empty");
        self.asm.lea(Reg::Rax, Mem::rip("__rt_empty"));
        self.epilogue();
        Ok(())
    }
}
