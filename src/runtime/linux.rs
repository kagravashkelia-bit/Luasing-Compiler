use super::*;

impl<'a> RuntimeGen<'a> {
    /// `write(fd, buf, len)`: writes the whole buffer, retrying short
    /// writes. Input: RDI fd, RSI buffer, RDX length. Returns 0 on success
    /// or -1 when the kernel reports an error.
    pub(crate) fn emit_linux_write_all(&mut self) -> Result<(), String> {
        self.asm.label("__rt_write_all");
        self.prologue(64);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rdi);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rsi);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::Rdx);
        self.asm.label("__rt_write_all_loop");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -24));
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, "__rt_write_all_done");
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -8));
        self.asm.mov_rm(Reg::Rsi, Mem::base(Reg::Rbp, -16));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -24));
        self.syscall(1); // write
        self.asm.cmp_ri(Reg::Rax, -4); // EINTR: retry
        self.asm.jcc(Cond::E, "__rt_write_all_loop");
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::Le, "__rt_write_all_fail");
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -16));
        self.asm.add_rr(Reg::R11, Reg::Rax);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::R11);
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -24));
        self.asm.sub_rr(Reg::R11, Reg::Rax);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::R11);
        self.asm.jmp_label("__rt_write_all_loop");
        self.asm.label("__rt_write_all_fail");
        self.asm.mov_ri(Reg::Rax, -1);
        self.epilogue();
        self.asm.label("__rt_write_all_done");
        self.asm.xor_eax_eax();
        self.epilogue();
        Ok(())
    }

    /// `write_stdout(buf: text, len: integer)` on Linux.
    pub(crate) fn emit_linux_write_stdout(&mut self) -> Result<(), String> {
        self.ensure("__rt_write_all")?;
        self.asm.label("__rt_write_stdout");
        self.prologue(64);
        self.asm.mov_rr(Reg::Rsi, Reg::Rcx);
        self.asm.mov_ri(Reg::Rdi, 1);
        self.asm.call_label("__rt_write_all");
        self.epilogue();
        Ok(())
    }

    pub(crate) fn emit_linux_write_stderr(&mut self) -> Result<(), String> {
        self.ensure("__rt_write_all")?;
        self.asm.label("__rt_write_stderr");
        self.prologue(64);
        self.asm.mov_rr(Reg::Rsi, Reg::Rcx);
        self.asm.mov_ri(Reg::Rdi, 2);
        self.asm.call_label("__rt_write_all");
        self.epilogue();
        Ok(())
    }

    pub(crate) fn emit_linux_exit(&mut self, label: &str) -> Result<(), String> {
        self.asm.label(label);
        self.asm.mov_rr(Reg::Rdi, Reg::Rcx);
        self.syscall(60); // exit
        self.asm.int3();
        Ok(())
    }

    /// `sleep(milliseconds)` with `nanosleep`.
    pub(crate) fn emit_linux_sleep(&mut self, label: &str) -> Result<(), String> {
        self.asm.label(label);
        self.prologue(64);
        self.asm.mov_rr(Reg::Rax, Reg::Rcx);
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::Ge, &format!("{label}_nonneg"));
        self.asm.xor_eax_eax();
        self.asm.label(&format!("{label}_nonneg"));
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, &format!("{label}_done"));
        self.asm.mov_ri(Reg::R10, 1000);
        self.asm.cqo();
        self.asm.idiv_r(Reg::R10);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rax); // tv_sec
        self.asm.imul_ri(Reg::Rdx, 1_000_000);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rdx); // tv_nsec
        self.asm.label(&format!("{label}_loop"));
        self.asm.lea(Reg::Rdi, Mem::base(Reg::Rbp, -16));
        self.asm.lea(Reg::Rsi, Mem::base(Reg::Rbp, -32));
        self.syscall(35); // nanosleep
        self.asm.cmp_ri(Reg::Rax, -4); // EINTR: sleep the remaining time
        self.asm.jcc(Cond::Ne, &format!("{label}_done"));
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -32));
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::R10);
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -24));
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::R10);
        self.asm.jmp_label(&format!("{label}_loop"));
        self.asm.label(&format!("{label}_done"));
        self.epilogue();
        Ok(())
    }

    /// `system(command)` with fork + execve("/bin/sh", ["sh", "-c", cmd]) +
    /// wait4. Returns the child exit status, or 128 + signal when killed.
    pub(crate) fn emit_linux_system(&mut self, label: &str) -> Result<(), String> {
        self.ensure("__rt_args_init")?;
        self.add_data("__rt_sh_path", b"/bin/sh\0", 1)?;
        self.add_data("__rt_sh", b"sh\0", 1)?;
        self.add_data("__rt_sh_c", b"-c\0", 1)?;
        self.asm.label(label);
        self.prologue(256);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx); // command
        self.asm.call_label("__rt_args_init");
        self.syscall(57); // fork
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::L, "__rt_system_fail");
        self.asm.jcc(Cond::E, "__rt_system_child");
        // parent: wait4(pid, &status, 0, 0), retrying on EINTR and
        // propagating wait4 errors instead of returning 0 silently.
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::Rax); // pid
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -16), 0);
        self.asm.label("__rt_system_wait");
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -32));
        self.asm.lea(Reg::Rsi, Mem::base(Reg::Rbp, -16));
        self.asm.xor_rr(Reg::Rdx, Reg::Rdx);
        self.asm.xor_rr(Reg::R10, Reg::R10);
        self.syscall(61); // wait4
        self.asm.cmp_ri(Reg::Rax, -4); // EINTR
        self.asm.jcc(Cond::E, "__rt_system_wait");
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::L, "__rt_system_fail");
        self.asm.mov_rm32(Reg::Rax, Mem::base(Reg::Rbp, -16));
        self.asm.mov_rr(Reg::R11, Reg::Rax);
        self.asm.and_ri(Reg::R11, 0x7F);
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::E, "__rt_system_exited");
        self.asm.and_ri(Reg::Rax, 0x7F);
        self.asm.add_ri(Reg::Rax, 128);
        self.epilogue();
        self.asm.label("__rt_system_exited");
        self.asm.shr_ri(Reg::Rax, 8);
        self.asm.and_ri(Reg::Rax, 0xFF);
        self.epilogue();
        self.asm.label("__rt_system_child");
        // argv: ["sh", "-c", command, NULL]. The array must be at
        // increasing addresses: argv[0] at rbp-40, argv[1] at rbp-32, ...
        self.asm.lea(Reg::R11, Mem::rip("__rt_sh"));
        self.asm.mov_mr(Mem::base(Reg::Rbp, -40), Reg::R11);
        self.asm.lea(Reg::R11, Mem::rip("__rt_sh_c"));
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::R11);
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -8));
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::R11);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -16), 0);
        // envp = argv + (argc + 2) * 8: the caller's real environment.
        self.asm.mov_rm(Reg::Rax, Mem::rip("__rt_argc"));
        self.asm.add_ri(Reg::Rax, 2);
        self.asm.shl_ri(Reg::Rax, 3);
        self.asm.mov_rm(Reg::Rdx, Mem::rip("__rt_argv"));
        self.asm.add_rr(Reg::Rdx, Reg::Rax);
        self.asm.lea(Reg::Rdi, Mem::rip("__rt_sh_path"));
        self.asm.lea(Reg::Rsi, Mem::base(Reg::Rbp, -40));
        self.syscall(59); // execve
        self.asm.mov_ri(Reg::Rdi, 127);
        self.syscall(60); // exit (execve failed)
        self.asm.label("__rt_system_fail");
        self.asm.mov_ri(Reg::Rax, -1);
        self.epilogue();
        Ok(())
    }

    /// `write_text(path, content) -> integer` on Linux.
    pub(crate) fn emit_linux_write_text(&mut self, label: &str) -> Result<(), String> {
        self.ensure("__rt_strlen_bytes")?;
        self.ensure("__rt_write_all")?;
        let fail = format!("{label}_fail");
        self.asm.label(label);
        self.prologue(96);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx); // path
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdx); // content
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -8));
        self.asm.mov_ri(Reg::Rsi, 0x241); // O_WRONLY|O_CREAT|O_TRUNC
        self.asm.mov_ri(Reg::Rdx, 0x1A4); // 0644
        self.syscall(2); // open
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::L, &fail);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::Rax); // fd
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -16));
        self.asm.call_label("__rt_strlen_bytes");
        self.asm.mov_rr(Reg::Rdx, Reg::Rax);
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -24));
        self.asm.mov_rm(Reg::Rsi, Mem::base(Reg::Rbp, -16));
        self.asm.call_label("__rt_write_all");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::Rax); // result
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -24));
        self.syscall(3); // close
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -32));
        self.epilogue();
        self.asm.label(&fail);
        self.asm.mov_ri(Reg::Rax, -1);
        self.epilogue();
        Ok(())
    }

    /// `file_exists(path) -> boolean` with `stat`.
    pub(crate) fn emit_linux_file_exists(&mut self, label: &str) -> Result<(), String> {
        self.asm.label(label);
        self.prologue(160);
        self.asm.mov_rm(Reg::Rdi, Reg::Rcx);
        self.asm.lea(Reg::Rsi, Mem::base(Reg::Rbp, -144));
        self.syscall(4); // stat
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.setcc_al(Cond::E);
        self.asm.movzx_eax_al();
        self.epilogue();
        Ok(())
    }

    /// `read_file(path, buffer, capacity) -> integer` on Linux. Reads in a
    /// loop and probes one extra byte: -2 when the file is larger than the
    /// buffer, -3 on a read error, -1 when it cannot be opened.
    pub(crate) fn emit_linux_read_file(&mut self, label: &str) -> Result<(), String> {
        let read_loop = format!("{label}_read_loop");
        let done = format!("{label}_done");
        let probe = format!("{label}_probe");
        let probe_retry = format!("{label}_probe_retry");
        let too_large = format!("{label}_too_large");
        let io_fail = format!("{label}_io_fail");
        self.asm.label(label);
        self.prologue(160);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx); // path
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdx); // buffer
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::R8); // capacity
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -8));
        self.asm.xor_rr(Reg::Rsi, Reg::Rsi); // O_RDONLY
        self.asm.xor_rr(Reg::Rdx, Reg::Rdx);
        self.syscall(2); // open
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::L, &format!("{label}_open_fail"));
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::Rax); // fd
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -24));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::L, &too_large);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -40), 0); // total
        self.asm.label(&read_loop);
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -40));
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -24));
        self.asm.cmp_rr(Reg::R10, Reg::R11);
        self.asm.jcc(Cond::Ae, &probe);
        self.asm.mov_rr(Reg::Rdx, Reg::R11);
        self.asm.sub_rr(Reg::Rdx, Reg::R10);
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -32));
        self.asm.mov_rm(Reg::Rsi, Mem::base(Reg::Rbp, -16));
        self.asm.add_rr(Reg::Rsi, Reg::R10);
        self.syscall(0); // read
        self.asm.cmp_ri(Reg::Rax, -4);
        self.asm.jcc(Cond::E, &read_loop);
        self.asm.cmp_ri(Reg::Rax, -21); // EISDIR: a directory cannot be read
        self.asm.jcc(Cond::E, &format!("{label}_open_fail"));
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::L, &io_fail);
        self.asm.jcc(Cond::E, &done);
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -40));
        self.asm.add_rr(Reg::R10, Reg::Rax);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -40), Reg::R10);
        self.asm.jmp_label(&read_loop);
        self.asm.label(&probe);
        // Buffer full: one more byte means the file does not fit.
        self.asm.label(&probe_retry);
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -32));
        self.asm.lea(Reg::Rsi, Mem::base(Reg::Rbp, -48));
        self.asm.mov_ri(Reg::Rdx, 1);
        self.syscall(0);
        self.asm.cmp_ri(Reg::Rax, -4);
        self.asm.jcc(Cond::E, &probe_retry);
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::L, &io_fail);
        self.asm.jcc(Cond::Ne, &too_large);
        self.asm.label(&done);
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -32));
        self.syscall(3); // close
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -40));
        self.epilogue();
        self.asm.label(&too_large);
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -32));
        self.syscall(3);
        self.asm.mov_ri(Reg::Rax, -2);
        self.epilogue();
        self.asm.label(&io_fail);
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -32));
        self.syscall(3);
        self.asm.mov_ri(Reg::Rax, -3);
        self.epilogue();
        self.asm.label(&format!("{label}_open_fail"));
        self.asm.mov_ri(Reg::Rax, -1);
        self.epilogue();
        Ok(())
    }

    /// `write_file(path, buffer, length) -> integer` on Linux.
    pub(crate) fn emit_linux_write_file(&mut self, label: &str) -> Result<(), String> {
        self.ensure("__rt_write_all")?;
        let bad_len = format!("{label}_bad_len");
        self.asm.label(label);
        self.asm.test_rr(Reg::R8, Reg::R8);
        self.asm.jcc(Cond::L, &bad_len);
        self.asm.cmp_rr(Reg::R8, Reg::R9);
        self.asm.jcc(Cond::A, &bad_len);
        self.prologue(160);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::R8);
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -8));
        self.asm.mov_ri(Reg::Rsi, 0x241);
        self.asm.mov_ri(Reg::Rdx, 0x1A4);
        self.syscall(2); // open
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::L, "__rt_write_file_open_fail");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::Rax);
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -32));
        self.asm.mov_rm(Reg::Rsi, Mem::base(Reg::Rbp, -16));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -24));
        self.asm.call_label("__rt_write_all");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -40), Reg::Rax);
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -32));
        self.syscall(3); // close (errors ignored, like on Windows)
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -40));
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, "__rt_write_file_write_ok");
        self.asm.mov_ri(Reg::Rax, -3);
        self.asm.label("__rt_write_file_write_ok");
        self.epilogue();
        self.asm.label("__rt_write_file_open_fail");
        self.asm.mov_ri(Reg::Rax, -2);
        self.epilogue();
        self.asm.label(&bad_len);
        self.asm.mov_ri(Reg::Rax, -4);
        self.asm.ret();
        Ok(())
    }

    /// `read_text(path) -> text` on Linux. Reads in a loop until EOF (works
    /// for /proc files whose st_size is 0). Files larger than 1 MiB return
    /// "" consistently with Windows.
    pub(crate) fn emit_linux_read_text(&mut self, label: &str) -> Result<(), String> {
        self.ensure("__rt_alloc")?;
        let fail = format!("{label}_fail");
        let io_fail = format!("{label}_io_fail");
        let too_large = format!("{label}_too_large");
        let read_loop = format!("{label}_read_loop");
        let done = format!("{label}_done");
        let probe = format!("{label}_probe");
        self.asm.label(label);
        self.prologue(192);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx); // path
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -8));
        self.asm.xor_rr(Reg::Rsi, Reg::Rsi);
        self.asm.xor_rr(Reg::Rdx, Reg::Rdx);
        self.syscall(2); // open
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::L, &fail);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rax); // fd
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -16));
        self.asm.lea(Reg::Rsi, Mem::base(Reg::Rbp, -160));
        self.syscall(5); // fstat
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::L, &io_fail);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -160 + 48)); // st_size
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::L, &io_fail);
        self.asm.mov_ri(Reg::R10, 1024 * 1024);
        self.asm.cmp_rr(Reg::Rax, Reg::R10);
        self.asm.jcc(Cond::A, &too_large);
        // Cap is always 1 MiB and the file is read until EOF: st_size can be
        // stale (a file growing after fstat) or zero for /proc pseudo files.
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::R10); // max bytes
        self.asm.add_ri(Reg::Rax, 1);
        self.asm.call_label("__rt_alloc");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::Rax); // dst
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -40), 0); // total
        self.asm.label(&read_loop);
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -40));
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -24));
        self.asm.cmp_rr(Reg::R10, Reg::R11);
        self.asm.jcc(Cond::Ae, &probe);
        self.asm.mov_rr(Reg::Rdx, Reg::R11);
        self.asm.sub_rr(Reg::Rdx, Reg::R10);
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -16));
        self.asm.mov_rm(Reg::Rsi, Mem::base(Reg::Rbp, -32));
        self.asm.add_rr(Reg::Rsi, Reg::R10);
        self.syscall(0); // read
        self.asm.cmp_ri(Reg::Rax, -4);
        self.asm.jcc(Cond::E, &read_loop);
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::L, &io_fail);
        self.asm.jcc(Cond::E, &done);
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -40));
        self.asm.add_rr(Reg::R10, Reg::Rax);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -40), Reg::R10);
        self.asm.jmp_label(&read_loop);
        self.asm.label(&probe);
        // Exactly 1 MiB read: check whether there is one more byte.
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -16));
        self.asm.lea(Reg::Rsi, Mem::base(Reg::Rbp, -48));
        self.asm.mov_ri(Reg::Rdx, 1);
        self.syscall(0);
        self.asm.cmp_ri(Reg::Rax, -4);
        self.asm.jcc(Cond::E, &probe);
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::G, &too_large);
        self.asm.label(&done);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -32));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -40));
        self.asm.mov_mem8_imm(Mem::index(Reg::Rcx, Reg::Rdx, 1, 0), 0);
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -16));
        self.syscall(3); // close
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -32));
        self.epilogue();
        self.asm.label(&too_large);
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -16));
        self.syscall(3);
        self.asm.label(&fail);
        self.asm.lea(Reg::Rax, Mem::rip("__rt_empty"));
        self.epilogue();
        self.asm.label(&io_fail);
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -16));
        self.syscall(3);
        self.asm.lea(Reg::Rax, Mem::rip("__rt_empty"));
        self.epilogue();
        Ok(())
    }

    /// `write_text_file(path, content) -> boolean` on Linux.
    pub(crate) fn emit_linux_write_text_file(&mut self, label: &str) -> Result<(), String> {
        self.ensure("__rt_strlen_bytes")?;
        self.ensure("__rt_write_all")?;
        let fail = format!("{label}_fail");
        self.asm.label(label);
        self.prologue(128);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdx);
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -8));
        self.asm.mov_ri(Reg::Rsi, 0x241);
        self.asm.mov_ri(Reg::Rdx, 0x1A4);
        self.syscall(2); // open
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::L, &fail);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::Rax);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -16));
        self.asm.call_label("__rt_strlen_bytes");
        self.asm.mov_rr(Reg::Rdx, Reg::Rax);
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -24));
        self.asm.mov_rm(Reg::Rsi, Mem::base(Reg::Rbp, -16));
        self.asm.call_label("__rt_write_all");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::Rax);
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -24));
        self.syscall(3); // close
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -32));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.setcc_al(Cond::E);
        self.asm.movzx_eax_al();
        self.epilogue();
        self.asm.label(&fail);
        self.asm.xor_eax_eax();
        self.epilogue();
        Ok(())
    }

    /// `append_text(path, content) -> boolean` on Linux.
    pub(crate) fn emit_linux_append_text(&mut self, label: &str) -> Result<(), String> {
        self.ensure("__rt_strlen_bytes")?;
        self.ensure("__rt_write_all")?;
        let fail = format!("{label}_fail");
        self.asm.label(label);
        self.prologue(128);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdx);
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -8));
        self.asm.mov_ri(Reg::Rsi, 0x441); // O_WRONLY|O_CREAT|O_APPEND
        self.asm.mov_ri(Reg::Rdx, 0x1A4);
        self.syscall(2); // open
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::L, &fail);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::Rax);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -16));
        self.asm.call_label("__rt_strlen_bytes");
        self.asm.mov_rr(Reg::Rdx, Reg::Rax);
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -24));
        self.asm.mov_rm(Reg::Rsi, Mem::base(Reg::Rbp, -16));
        self.asm.call_label("__rt_write_all");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::Rax);
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -24));
        self.syscall(3); // close
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -32));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.setcc_al(Cond::E);
        self.asm.movzx_eax_al();
        self.epilogue();
        self.asm.label(&fail);
        self.asm.xor_eax_eax();
        self.epilogue();
        Ok(())
    }

    /// `read_line`/`read_password` on Linux: read byte by byte until the
    /// newline so buffered pipe input keeps the following lines. Passwords
    /// disable terminal echo with ioctl(TCGETS/TCSETS) and restore it always.
    pub(crate) fn emit_linux_console_read(&mut self) -> Result<(), String> {
        self.ensure("__rt_write_stdout")?;
        self.asm.label("__rt_console_read");
        self.prologue(224);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx); // buffer
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdx); // capacity
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::R8); // password flag
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -16));
        self.asm.cmp_ri(Reg::R11, 1);
        self.asm.jcc(Cond::Le, "__rt_console_empty");
        self.asm.dec_r(Reg::R11);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -56), Reg::R11); // max chars
        self.asm.mov_mem8_imm(Mem::base(Reg::Rbp, -48), 0); // echo disabled?
        // Password: fetch termios, save it, clear ECHO, apply.
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -24));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::E, "__rt_console_read_start");
        self.asm.xor_rr(Reg::Rdi, Reg::Rdi);
        self.asm.mov_ri(Reg::Rsi, 0x5401); // TCGETS
        self.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -128));
        self.syscall(16); // ioctl
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::L, "__rt_console_read_start");
        self.asm.xor_eax_eax();
        self.asm.label("__rt_console_copy_termios");
        self.asm
            .mov_rm(Reg::R10, Mem::index(Reg::Rbp, Reg::Rax, 8, -128));
        self.asm
            .mov_mr(Mem::index(Reg::Rbp, Reg::Rax, 8, -192), Reg::R10);
        self.asm.add_ri(Reg::Rax, 1);
        self.asm.cmp_ri(Reg::Rax, 8);
        self.asm.jcc(Cond::L, "__rt_console_copy_termios");
        // c_lflag is at termios+12; ECHO is bit 3.
        self.asm
            .movzx_rm8(Reg::R10, Mem::base(Reg::Rbp, -116));
        self.asm.and_ri(Reg::R10, -9);
        self.asm
            .mov_mr_byte(Mem::base(Reg::Rbp, -116), Reg::R10);
        self.asm.xor_rr(Reg::Rdi, Reg::Rdi);
        self.asm.mov_ri(Reg::Rsi, 0x5402); // TCSETS
        self.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -128));
        self.syscall(16);
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::L, "__rt_console_read_start");
        self.asm.mov_mem8_imm(Mem::base(Reg::Rbp, -48), 1);
        // Unified read_line semantics (shared with Windows and documented
        // in the README): '\n' terminates a line; '\r\n' counts as one
        // terminator; a lone '\r' terminates too and swallows a following
        // '\n' on the next read (__rt_read_skip_lf). A full buffer returns
        // what fits and leaves the rest of the line for the next call.
        self.add_bss("__rt_read_skip_lf", 8, 8)?;
        self.asm.label("__rt_console_read_start");
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -32), 0); // count
        self.asm.label("__rt_console_read_loop");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -32));
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -56));
        self.asm.cmp_rr(Reg::Rax, Reg::R11);
        self.asm.jcc(Cond::Ae, "__rt_console_read_done");
        self.asm.xor_rr(Reg::Rdi, Reg::Rdi);
        self.asm.lea(Reg::Rsi, Mem::base(Reg::Rbp, -40));
        self.asm.mov_ri(Reg::Rdx, 1);
        self.syscall(0); // read 1 byte
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::Le, "__rt_console_read_eof");
        self.asm
            .movzx_rm8(Reg::R11, Mem::base(Reg::Rbp, -40));
        // Swallow one '\n' after a line that ended with a lone '\r'.
        self.asm.mov_rm(Reg::R10, Mem::rip("__rt_read_skip_lf"));
        self.asm.test_rr(Reg::R10, Reg::R10);
        self.asm.jcc(Cond::E, "__rt_console_read_term");
        self.asm.mov_mem64_imm(Mem::rip("__rt_read_skip_lf"), 0);
        self.asm.cmp_ri(Reg::R11, 10);
        self.asm.jcc(Cond::E, "__rt_console_read_loop");
        self.asm.label("__rt_console_read_term");
        self.asm.cmp_ri(Reg::R11, 10);
        self.asm.jcc(Cond::E, "__rt_console_read_done");
        self.asm.cmp_ri(Reg::R11, 13);
        self.asm.jcc(Cond::Ne, "__rt_console_read_store");
        self.asm.mov_mem64_imm(Mem::rip("__rt_read_skip_lf"), 1);
        self.asm.jmp_label("__rt_console_read_done");
        self.asm.label("__rt_console_read_store");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -32));
        self.asm
            .mov_mr_byte(Mem::index(Reg::Rcx, Reg::Rax, 1, 0), Reg::R11);
        self.asm.add_ri(Reg::Rax, 1);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::Rax);
        self.asm.jmp_label("__rt_console_read_loop");
        self.asm.label("__rt_console_read_eof");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -32));
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, "__rt_console_fail");
        self.asm.label("__rt_console_read_done");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -32));
        self.asm
            .mov_mem8_imm(Mem::index(Reg::Rcx, Reg::Rax, 1, 0), 0);
        // Password: the user's Enter was not echoed, so print a newline.
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -24));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::E, "__rt_console_done_restore");
        self.asm.lea(Reg::Rcx, Mem::rip("__rt_newline"));
        self.asm.mov_ri(Reg::Rdx, 1);
        self.asm.call_label("__rt_write_stdout");
        self.asm.label("__rt_console_done_restore");
        self.asm.movzx_rm8(Reg::R11, Mem::base(Reg::Rbp, -48));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::E, "__rt_console_done_return");
        self.asm.xor_rr(Reg::Rdi, Reg::Rdi);
        self.asm.mov_ri(Reg::Rsi, 0x5402);
        self.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -192));
        self.syscall(16);
        self.asm.label("__rt_console_done_return");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -32));
        self.epilogue();
        self.asm.label("__rt_console_fail");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.mov_mem8_imm(Mem::base(Reg::Rcx, 0), 0);
        self.asm.movzx_rm8(Reg::R11, Mem::base(Reg::Rbp, -48));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::E, "__rt_console_fail_ret");
        self.asm.xor_rr(Reg::Rdi, Reg::Rdi);
        self.asm.mov_ri(Reg::Rsi, 0x5402);
        self.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -192));
        self.syscall(16);
        self.asm.label("__rt_console_fail_ret");
        self.asm.mov_ri(Reg::Rax, -1);
        self.epilogue();
        self.asm.label("__rt_console_empty");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.mov_mem8_imm(Mem::base(Reg::Rcx, 0), 0);
        self.asm.xor_eax_eax();
        self.epilogue();
        Ok(())
    }

    /// Linux argument initialization: argc/argv come from the initial stack,
    /// saved by the entry point in `__rt_initial_sp` (argc at [sp], argv at
    /// sp+8).
    pub(crate) fn emit_linux_args_init(&mut self) -> Result<(), String> {
        self.add_bss("__rt_argv", 8, 8)?;
        self.add_bss("__rt_argc", 8, 8)?;
        self.add_bss("__rt_args_ready", 1, 1)?;
        self.asm.label("__rt_args_init");
        self.asm.mov_rm(Reg::R11, Mem::rip("__rt_initial_sp"));
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::R11, 0));
        self.asm.mov_mr(Mem::rip("__rt_argc"), Reg::Rax);
        self.asm.add_ri(Reg::R11, 8);
        self.asm.mov_mr(Mem::rip("__rt_argv"), Reg::R11);
        self.asm.mov_mem8_imm(Mem::rip("__rt_args_ready"), 1);
        self.asm.ret();
        Ok(())
    }

    /// `arg(index)` on Linux: argv is a pointer array at `__rt_argv`.
    pub(crate) fn emit_linux_arg(&mut self, label: &str) -> Result<(), String> {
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
        self.asm.mov_rm(Reg::R10, Mem::rip("__rt_argv"));
        self.asm
            .mov_rm(Reg::Rax, Mem::index(Reg::R10, Reg::Rax, 8, 0));
        self.epilogue();
        self.asm.label("__rt_arg_empty");
        self.asm.lea(Reg::Rax, Mem::rip("__rt_empty"));
        self.epilogue();
        Ok(())
    }

    pub(crate) fn emit_linux_mkdir(&mut self, label: &str) -> Result<(), String> {
        let fail = format!("{label}_fail");
        let ret = format!("{label}_ret");
        self.asm.label(label);
        self.prologue(32);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rsi);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdi);
        self.asm.mov_rr(Reg::Rdi, Reg::Rcx);
        self.asm.mov_ri(Reg::Rsi, 0x1ED); // 0755
        self.asm.xor_rr(Reg::Rdx, Reg::Rdx);
        self.syscall(83); // mkdir
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::L, &fail);
        self.asm.xor_eax_eax();
        self.asm.jmp_label(&ret);
        self.asm.label(&fail);
        self.asm.mov_ri(Reg::Rax, -1);
        self.asm.label(&ret);
        self.asm.mov_rm(Reg::Rsi, Mem::base(Reg::Rbp, -8));
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -16));
        self.epilogue();
        Ok(())
    }

    pub(crate) fn emit_linux_remove(&mut self, label: &str) -> Result<(), String> {
        let fail = format!("{label}_fail");
        let ret = format!("{label}_ret");
        self.asm.label(label);
        self.prologue(32);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rsi);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdi);
        self.asm.mov_rr(Reg::Rdi, Reg::Rcx);
        self.syscall(87); // unlink
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::L, &fail);
        self.asm.xor_eax_eax();
        self.asm.jmp_label(&ret);
        self.asm.label(&fail);
        self.asm.mov_ri(Reg::Rax, -1);
        self.asm.label(&ret);
        self.asm.mov_rm(Reg::Rsi, Mem::base(Reg::Rbp, -8));
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -16));
        self.epilogue();
        Ok(())
    }

    pub(crate) fn emit_linux_getenv(&mut self, label: &str) -> Result<(), String> {
        self.ensure("__rt_args_init")?;
        let next = format!("{label}_next");
        let cmp = format!("{label}_cmp");
        let name_end = format!("{label}_name_end");
        let advance = format!("{label}_advance");
        let notfound = format!("{label}_notfound");
        let ret = format!("{label}_ret");
        self.asm.label(label);
        self.prologue(64);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rsi);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::Rdi);
        self.asm.call_label("__rt_args_init");
        self.asm.mov_rm(Reg::R11, Mem::rip("__rt_argc"));
        self.asm.inc_r(Reg::R11);
        self.asm.shl_ri(Reg::R11, 3);
        self.asm.mov_rm(Reg::R10, Mem::rip("__rt_argv"));
        self.asm.add_rr(Reg::R11, Reg::R10);
        self.asm.label(&next);
        self.asm.mov_rm(Reg::R9, Mem::base(Reg::R11, 0));
        self.asm.test_rr(Reg::R9, Reg::R9);
        self.asm.jcc(Cond::E, &notfound);
        self.asm.mov_rm(Reg::R8, Mem::base(Reg::Rbp, -8));
        self.asm.xor_rr(Reg::Rcx, Reg::Rcx);
        self.asm.label(&cmp);
        self.asm
            .movzx_rm8(Reg::R10, Mem::index(Reg::R8, Reg::Rcx, 1, 0));
        self.asm.test_rr(Reg::R10, Reg::R10);
        self.asm.jcc(Cond::E, &name_end);
        self.asm
            .movzx_rm8(Reg::Rdx, Mem::index(Reg::R9, Reg::Rcx, 1, 0));
        self.asm.cmp_rr(Reg::R10, Reg::Rdx);
        self.asm.jcc(Cond::Ne, &advance);
        self.asm.inc_r(Reg::Rcx);
        self.asm.jmp_label(&cmp);
        self.asm.label(&name_end);
        self.asm
            .movzx_rm8(Reg::R10, Mem::index(Reg::R9, Reg::Rcx, 1, 0));
        self.asm.cmp_ri(Reg::R10, 61); // '='
        self.asm.jcc(Cond::Ne, &advance);
        self.asm.mov_rr(Reg::Rax, Reg::R9);
        self.asm.add_rr(Reg::Rax, Reg::Rcx);
        self.asm.add_ri(Reg::Rax, 1);
        self.asm.jmp_label(&ret);
        self.asm.label(&advance);
        self.asm.add_ri(Reg::R11, 8);
        self.asm.jmp_label(&next);
        self.asm.label(&notfound);
        self.asm.lea(Reg::Rax, Mem::rip("__rt_empty"));
        self.asm.label(&ret);
        self.asm.mov_rm(Reg::Rsi, Mem::base(Reg::Rbp, -16));
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -24));
        self.epilogue();
        Ok(())
    }

    pub(crate) fn emit_linux_random_int(&mut self, label: &str) -> Result<(), String> {
        let ok = format!("{label}_ok");
        let full = format!("{label}_full");
        let sample = format!("{label}_sample");
        let fill = format!("{label}_fill");
        let accept = format!("{label}_accept");
        let fallback = format!("{label}_fallback");
        let ret = format!("{label}_ret");
        self.asm.label(label);
        self.prologue(64);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx); // lo
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rsi);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::Rdi);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::Rdx); // hi
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -8));
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -32));
        self.asm.cmp_rr(Reg::Rax, Reg::R10);
        self.asm.jcc(Cond::Le, &ok);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::R10);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::Rax);
        self.asm.label(&ok);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -32));
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -8));
        self.asm.sub_rr(Reg::Rax, Reg::R10);
        self.asm.cmp_ri(Reg::Rax, -1);
        self.asm.jcc(Cond::E, &full);
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, &fallback);
        self.asm.add_ri(Reg::Rax, 1);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -48), Reg::Rax); // span
        self.asm.xor_eax_eax();
        self.asm.mov_ri(Reg::Rdx, 1);
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -48));
        self.asm.div_r(Reg::R10);
        self.asm.mov_rr(Reg::R11, Reg::Rdx);
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::E, &format!("{label}_no_limit"));
        self.asm.neg_r(Reg::R11);
        self.asm.label(&format!("{label}_no_limit"));
        self.asm.mov_mr(Mem::base(Reg::Rbp, -40), Reg::R11); // limit
        self.asm.label(&sample);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -56), 0); // bytes filled
        self.asm.label(&fill);
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -56));
        self.asm.cmp_ri(Reg::R10, 8);
        self.asm.jcc(Cond::Ae, &format!("{label}_sampled"));
        self.asm
            .lea(Reg::Rdi, Mem::index(Reg::Rbp, Reg::R10, 1, -32));
        self.asm.mov_ri(Reg::Rsi, 8);
        self.asm.sub_rr(Reg::Rsi, Reg::R10);
        self.asm.xor_rr(Reg::Rdx, Reg::Rdx);
        self.syscall(318); // getrandom
        self.asm.cmp_ri(Reg::Rax, -4);
        self.asm.jcc(Cond::E, &fill);
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::Le, &fallback);
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -56));
        self.asm.add_rr(Reg::R10, Reg::Rax);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -56), Reg::R10);
        self.asm.jmp_label(&fill);
        self.asm.label(&format!("{label}_sampled"));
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
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -48));
        self.asm.div_r(Reg::R10);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -8));
        self.asm.add_rr(Reg::Rax, Reg::Rdx);
        self.asm.jmp_label(&ret);
        self.asm.label(&full);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -56), 0);
        self.asm.label(&format!("{label}_fill_full"));
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -56));
        self.asm.cmp_ri(Reg::R10, 8);
        self.asm.jcc(Cond::Ae, &format!("{label}_full_ready"));
        self.asm
            .lea(Reg::Rdi, Mem::index(Reg::Rbp, Reg::R10, 1, -32));
        self.asm.mov_ri(Reg::Rsi, 8);
        self.asm.sub_rr(Reg::Rsi, Reg::R10);
        self.asm.xor_rr(Reg::Rdx, Reg::Rdx);
        self.syscall(318);
        self.asm.cmp_ri(Reg::Rax, -4);
        self.asm.jcc(Cond::E, &format!("{label}_fill_full"));
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::Le, &fallback);
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -56));
        self.asm.add_rr(Reg::R10, Reg::Rax);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -56), Reg::R10);
        self.asm.jmp_label(&format!("{label}_fill_full"));
        self.asm.label(&format!("{label}_full_ready"));
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -8));
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -32));
        self.asm.add_rr(Reg::Rax, Reg::R10);
        self.asm.jmp_label(&ret);
        self.asm.label(&fallback);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -8));
        self.asm.label(&ret);
        self.asm.mov_rm(Reg::Rsi, Mem::base(Reg::Rbp, -16));
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -24));
        self.epilogue();
        Ok(())
    }

    pub(crate) fn emit_linux_time_ms(&mut self, label: &str) -> Result<(), String> {
        self.asm.label(label);
        self.prologue(64);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rsi);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::Rdi);
        self.asm.mov_ri(Reg::Rdi, 1); // CLOCK_MONOTONIC
        self.asm.lea(Reg::Rsi, Mem::base(Reg::Rbp, -48));
        self.syscall(228); // clock_gettime
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -48));
        self.asm.imul_ri(Reg::Rax, 1000);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::Rax);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -40));
        self.asm.xor_rr(Reg::Rdx, Reg::Rdx);
        self.asm.mov_ri(Reg::R11, 1_000_000);
        self.asm.div_r(Reg::R11);
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -32));
        self.asm.add_rr(Reg::Rax, Reg::R10);
        self.asm.mov_rm(Reg::Rsi, Mem::base(Reg::Rbp, -16));
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -24));
        self.epilogue();
        Ok(())
    }

    /// `list_dir(path) -> text` on Linux via open(O_DIRECTORY) + getdents64.
    /// Two passes rewind the directory: the first sums the entry name lengths,
    /// the second copies the non-dot names separated by '\n' into the arena.
    pub(crate) fn emit_linux_list_dir(&mut self, label: &str) -> Result<(), String> {
        self.ensure("__rt_alloc")?;
        let empty = format!("{label}_empty");
        let ret = format!("{label}_ret");
        let close_empty = format!("{label}_closeempty");
        let p1_read = format!("{label}_p1read");
        let p1_read_end = format!("{label}_p1readend");
        let p1_loop = format!("{label}_p1loop");
        let p1_count = format!("{label}_p1count");
        let p1_len = format!("{label}_p1len");
        let p1_len_done = format!("{label}_p1lendone");
        let p1_skip = format!("{label}_p1skip");
        let p2_read = format!("{label}_p2read");
        let p2_read_end = format!("{label}_p2readend");
        let p2_loop = format!("{label}_p2loop");
        let p2_copy = format!("{label}_p2copy");
        let p2_nonewline = format!("{label}_p2nonewline");
        let p2_len = format!("{label}_p2len");
        let p2_len_done = format!("{label}_p2lendone");
        let p2_skip = format!("{label}_p2skip");
        self.asm.label(label);
        self.prologue(4208);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx); // path
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rsi);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::Rdi);
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -8));
        self.asm.mov_ri(Reg::Rsi, 0x10000); // O_DIRECTORY
        self.asm.xor_rr(Reg::Rdx, Reg::Rdx);
        self.syscall(2); // open
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::L, &empty);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::Rax); // fd
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -40), 0); // total
        self.asm.label(&p1_read);
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -32));
        self.asm.lea(Reg::Rsi, Mem::base(Reg::Rbp, -4208));
        self.asm.mov_ri(Reg::Rdx, 4096);
        self.syscall(217); // getdents64
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::Le, &p1_read_end);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -48), Reg::Rax); // n
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -56), 0); // pos
        self.asm.label(&p1_loop);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -56));
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -48));
        self.asm.cmp_rr(Reg::Rax, Reg::R10);
        self.asm.jcc(Cond::Ge, &p1_read);
        self.asm.lea(Reg::R11, Mem::base(Reg::Rbp, -4208));
        self.asm.add_rr(Reg::R11, Reg::Rax);
        self.asm.movzx_rm16(Reg::R10, Mem::base(Reg::R11, 16));
        self.asm.mov_mr(Mem::base(Reg::Rbp, -64), Reg::R10); // d_reclen
        self.asm.lea(Reg::R8, Mem::base(Reg::R11, 19)); // d_name
        self.asm.movzx_rm8(Reg::R9, Mem::base(Reg::R8, 0));
        self.asm.cmp_ri(Reg::R9, 46);
        self.asm.jcc(Cond::Ne, &p1_count);
        self.asm.movzx_rm8(Reg::R9, Mem::base(Reg::R8, 1));
        self.asm.test_rr(Reg::R9, Reg::R9);
        self.asm.jcc(Cond::E, &p1_skip);
        self.asm.cmp_ri(Reg::R9, 46);
        self.asm.jcc(Cond::Ne, &p1_count);
        self.asm.movzx_rm8(Reg::R9, Mem::base(Reg::R8, 2));
        self.asm.test_rr(Reg::R9, Reg::R9);
        self.asm.jcc(Cond::E, &p1_skip);
        self.asm.label(&p1_count);
        self.asm.xor_rr(Reg::R9, Reg::R9);
        self.asm.label(&p1_len);
        self.asm
            .movzx_rm8(Reg::R10, Mem::index(Reg::R8, Reg::R9, 1, 0));
        self.asm.test_rr(Reg::R10, Reg::R10);
        self.asm.jcc(Cond::E, &p1_len_done);
        self.asm.inc_r(Reg::R9);
        self.asm.jmp_label(&p1_len);
        self.asm.label(&p1_len_done);
        self.asm.add_ri(Reg::R9, 1);
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -40));
        self.asm.add_rr(Reg::R10, Reg::R9);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -40), Reg::R10);
        self.asm.label(&p1_skip);
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -64));
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -56));
        self.asm.add_rr(Reg::Rax, Reg::R10);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -56), Reg::Rax);
        self.asm.jmp_label(&p1_loop);
        self.asm.label(&p1_read_end);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -40));
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, &close_empty);
        self.asm.dec_r(Reg::Rax);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -40), Reg::Rax);
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -32));
        self.asm.xor_rr(Reg::Rsi, Reg::Rsi);
        self.asm.xor_rr(Reg::Rdx, Reg::Rdx);
        self.syscall(8); // lseek to start
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::L, &close_empty);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -40));
        self.asm.add_ri(Reg::Rax, 1);
        self.asm.call_label("__rt_alloc");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -72), Reg::Rax); // base
        self.asm.mov_mr(Mem::base(Reg::Rbp, -80), Reg::Rax); // out ptr
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -40));
        self.asm.add_rr(Reg::R11, Reg::Rax);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -88), Reg::R11); // limit
        self.asm.label(&p2_read);
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -32));
        self.asm.lea(Reg::Rsi, Mem::base(Reg::Rbp, -4208));
        self.asm.mov_ri(Reg::Rdx, 4096);
        self.syscall(217);
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::Le, &p2_read_end);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -48), Reg::Rax);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -56), 0);
        self.asm.label(&p2_loop);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -56));
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -48));
        self.asm.cmp_rr(Reg::Rax, Reg::R10);
        self.asm.jcc(Cond::Ge, &p2_read);
        self.asm.lea(Reg::R11, Mem::base(Reg::Rbp, -4208));
        self.asm.add_rr(Reg::R11, Reg::Rax);
        self.asm.movzx_rm16(Reg::R10, Mem::base(Reg::R11, 16));
        self.asm.mov_mr(Mem::base(Reg::Rbp, -64), Reg::R10);
        self.asm.lea(Reg::R8, Mem::base(Reg::R11, 19));
        self.asm.movzx_rm8(Reg::R9, Mem::base(Reg::R8, 0));
        self.asm.cmp_ri(Reg::R9, 46);
        self.asm.jcc(Cond::Ne, &p2_copy);
        self.asm.movzx_rm8(Reg::R9, Mem::base(Reg::R8, 1));
        self.asm.test_rr(Reg::R9, Reg::R9);
        self.asm.jcc(Cond::E, &p2_skip);
        self.asm.cmp_ri(Reg::R9, 46);
        self.asm.jcc(Cond::Ne, &p2_copy);
        self.asm.movzx_rm8(Reg::R9, Mem::base(Reg::R8, 2));
        self.asm.test_rr(Reg::R9, Reg::R9);
        self.asm.jcc(Cond::E, &p2_skip);
        self.asm.label(&p2_copy);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -80));
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -88));
        self.asm.cmp_rr(Reg::Rax, Reg::R10);
        self.asm.jcc(Cond::Ae, &p2_read_end);
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -72));
        self.asm.cmp_rr(Reg::Rax, Reg::R10);
        self.asm.jcc(Cond::E, &p2_nonewline);
        self.asm.mov_mem8_imm(Mem::base(Reg::Rax, 0), 10);
        self.asm.inc_r(Reg::Rax);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -80), Reg::Rax);
        self.asm.label(&p2_nonewline);
        self.asm.xor_rr(Reg::R9, Reg::R9);
        self.asm.label(&p2_len);
        self.asm
            .movzx_rm8(Reg::R10, Mem::index(Reg::R8, Reg::R9, 1, 0));
        self.asm.test_rr(Reg::R10, Reg::R10);
        self.asm.jcc(Cond::E, &p2_len_done);
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -80));
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -88));
        self.asm.cmp_rr(Reg::R11, Reg::Rax);
        self.asm.jcc(Cond::Ae, &p2_read_end);
        self.asm.mov_mr_byte(Mem::base(Reg::R11, 0), Reg::R10);
        self.asm.inc_r(Reg::R11);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -80), Reg::R11);
        self.asm.inc_r(Reg::R9);
        self.asm.jmp_label(&p2_len);
        self.asm.label(&p2_len_done);
        self.asm.label(&p2_skip);
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -64));
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -56));
        self.asm.add_rr(Reg::Rax, Reg::R10);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -56), Reg::Rax);
        self.asm.jmp_label(&p2_loop);
        self.asm.label(&p2_read_end);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -80));
        self.asm.mov_mem8_imm(Mem::base(Reg::Rcx, 0), 0);
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -32));
        self.syscall(3); // close
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -72));
        self.asm.jmp_label(&ret);
        self.asm.label(&close_empty);
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -32));
        self.syscall(3);
        self.asm.label(&empty);
        self.asm.lea(Reg::Rax, Mem::rip("__rt_empty"));
        self.asm.label(&ret);
        self.asm.mov_rm(Reg::Rsi, Mem::base(Reg::Rbp, -16));
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -24));
        self.epilogue();
        Ok(())
    }
}
