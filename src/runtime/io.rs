use super::*;

impl<'a> RuntimeGen<'a> {
    // ---- salida de texto ----
    pub(crate) fn emit_write_all(&mut self) -> Result<(), String> {
        self.asm.label("__rt_write_all");
        self.prologue(96);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::R8);
        self.asm.label("__rt_write_all_loop");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -24));
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, "__rt_write_all_done");
        self.asm.mov_ri(Reg::R11, 0x7fff_ffff);
        self.asm.cmp_rr(Reg::Rax, Reg::R11);
        self.asm.jcc(Cond::Be, "__rt_write_all_size");
        self.asm.mov_rr(Reg::Rax, Reg::R11);
        self.asm.label("__rt_write_all_size");
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -32), 0);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -16));
        self.asm.mov_rr(Reg::R8, Reg::Rax);
        self.asm.lea(Reg::R9, Mem::base(Reg::Rbp, -32));
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 32), 0);
        self.call_import("kernel32.dll", "WriteFile");
        self.asm.test_eax();
        self.asm.jcc(Cond::E, "__rt_write_all_fail");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -32));
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, "__rt_write_all_fail");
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

    pub(crate) fn emit_write_stdout(&mut self) -> Result<(), String> {
        if self.target == Target::LinuxX64 {
            return self.emit_linux_write_stdout();
        }
        if self.target == Target::UefiX64 {
            self.ensure("__rt_uefi_write")?;
            self.asm.label("__rt_write_stdout");
            self.asm.jmp_label("__rt_uefi_write");
            return Ok(());
        }
        self.ensure("__rt_write_all")?;
        self.asm.label("__rt_write_stdout");
        self.prologue(64);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdx);
        self.asm.mov_ri(Reg::Rcx, -11);
        self.call_import("kernel32.dll", "GetStdHandle");
        self.asm.mov_rr(Reg::Rcx, Reg::Rax);
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -8));
        self.asm.mov_rm(Reg::R8, Mem::base(Reg::Rbp, -16));
        self.asm.call_label("__rt_write_all");
        self.epilogue();
        Ok(())
    }

    pub(crate) fn emit_write_stderr(&mut self) -> Result<(), String> {
        if self.target == Target::LinuxX64 {
            return self.emit_linux_write_stderr();
        }
        if self.target == Target::UefiX64 {
            self.ensure("__rt_write_stdout")?;
            self.asm.label("__rt_write_stderr");
            self.asm.jmp_label("__rt_write_stdout");
            return Ok(());
        }
        self.ensure("__rt_write_all")?;
        self.asm.label("__rt_write_stderr");
        self.prologue(64);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdx);
        self.asm.mov_ri(Reg::Rcx, -12);
        self.call_import("kernel32.dll", "GetStdHandle");
        self.asm.mov_rr(Reg::Rcx, Reg::Rax);
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -8));
        self.asm.mov_rm(Reg::R8, Mem::base(Reg::Rbp, -16));
        self.asm.call_label("__rt_write_all");
        self.epilogue();
        Ok(())
    }

    pub(crate) fn emit_print(&mut self, label: &str, newline: bool, err: bool) -> Result<(), String> {
        self.ensure("__rt_strlen_bytes")?;
        if err {
            self.ensure("__rt_write_stderr")?;
        } else {
            self.ensure("__rt_write_stdout")?;
        }
        self.asm.label(label);
        self.prologue(32);
        self.asm.call_label("__rt_strlen_bytes");
        self.asm.mov_rr(Reg::Rdx, Reg::Rax);
        self.asm.call_label(if err {
            "__rt_write_stderr"
        } else {
            "__rt_write_stdout"
        });
        if newline {
            self.asm.lea(Reg::Rcx, Mem::rip("__rt_newline"));
            self.asm.mov_ri(Reg::Rdx, 1);
            self.asm.call_label(if err {
                "__rt_write_stderr"
            } else {
                "__rt_write_stdout"
            });
        }
        self.epilogue();
        Ok(())
    }

    /// `print_real(bits: integer)`: RCX holds the IEEE-754 bit pattern of a
    /// double. Formats it as decimal text and writes it (plus an optional
    /// newline) to stdout or stderr.
    pub(crate) fn emit_print_real(&mut self, label: &str, newline: bool, err: bool) -> Result<(), String> {
        self.ensure("__rt_f64_to_str")?;
        self.ensure("__rt_strlen_bytes")?;
        if err {
            self.ensure("__rt_write_stderr")?;
        } else {
            self.ensure("__rt_write_stdout")?;
        }
        let write = if err {
            "__rt_write_stderr"
        } else {
            "__rt_write_stdout"
        };
        self.asm.label(label);
        self.prologue(32);
        self.asm.call_label("__rt_f64_to_str");
        self.asm.mov_rr(Reg::Rcx, Reg::Rax);
        self.asm.call_label("__rt_strlen_bytes");
        self.asm.mov_rr(Reg::Rdx, Reg::Rax);
        self.asm.call_label(write);
        if newline {
            self.asm.lea(Reg::Rcx, Mem::rip("__rt_newline"));
            self.asm.mov_ri(Reg::Rdx, 1);
            self.asm.call_label(write);
        }
        self.epilogue();
        Ok(())
    }

    pub(crate) fn emit_print_int(&mut self, label: &str, newline: bool, err: bool) -> Result<(), String> {
        self.ensure("__rt_i64_to_str")?;
        self.ensure("__rt_strlen_bytes")?;
        if err {
            self.ensure("__rt_write_stderr")?;
        } else {
            self.ensure("__rt_write_stdout")?;
        }
        let write = if err {
            "__rt_write_stderr"
        } else {
            "__rt_write_stdout"
        };
        self.asm.label(label);
        self.prologue(96);
        self.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -32));
        self.asm.call_label("__rt_i64_to_str");
        self.asm.mov_rr(Reg::Rcx, Reg::Rax);
        self.asm.call_label("__rt_strlen_bytes");
        self.asm.mov_rr(Reg::Rdx, Reg::Rax);
        self.asm.call_label(write);
        if newline {
            self.asm.lea(Reg::Rcx, Mem::rip("__rt_newline"));
            self.asm.mov_ri(Reg::Rdx, 1);
            self.asm.call_label(write);
        }
        self.epilogue();
        Ok(())
    }

    pub(crate) fn emit_write_text(&mut self, label: &str) -> Result<(), String> {
        if self.target == Target::LinuxX64 {
            return self.emit_linux_write_text(label);
        }
        self.ensure("__rt_strlen_bytes")?;
        self.ensure("__rt_write_all")?;
        let fail = format!("{label}_fail");
        let close_ok = format!("{label}_close_ok");
        let close_fail = format!("{label}_close_fail");
        self.asm.label(label);
        self.prologue(128);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx); // path
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdx); // content
                                                             // CreateFileA
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.mov_ri(Reg::Rdx, 0x40000000); // GENERIC_WRITE
        self.asm.xor_rr(Reg::R8, Reg::R8);
        self.asm.xor_rr(Reg::R9, Reg::R9);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 32), 2); // CREATE_ALWAYS
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 40), 0x80);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 48), 0);
        self.call_import("kernel32.dll", "CreateFileA");
        self.asm.cmp_ri(Reg::Rax, -1);
        self.asm.jcc(Cond::E, &fail);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::Rax); // handle
                                                             // length
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -16));
        self.asm.call_label("__rt_strlen_bytes");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::Rax);
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, &close_ok);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -24));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -16));
        self.asm.mov_rm(Reg::R8, Mem::base(Reg::Rbp, -32));
        self.asm.call_label("__rt_write_all");
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::Ne, &close_fail);
        self.asm.label(&close_ok);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -24));
        self.call_import("kernel32.dll", "CloseHandle");
        self.asm.xor_eax_eax();
        self.epilogue();
        self.asm.label(&close_fail);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -24));
        self.call_import("kernel32.dll", "CloseHandle");
        self.asm.label(&fail);
        self.asm.mov_ri(Reg::Rax, -1);
        self.epilogue();
        Ok(())
    }

    pub(crate) fn emit_file_exists(&mut self, label: &str) -> Result<(), String> {
        if self.target == Target::LinuxX64 {
            return self.emit_linux_file_exists(label);
        }
        self.asm.label(label);
        self.prologue(32);
        self.call_import("kernel32.dll", "GetFileAttributesA");
        self.asm.mov_eax_eax();
        self.asm.mov_ri(Reg::Rdx, 4294967295);
        self.asm.cmp_rr(Reg::Rax, Reg::Rdx);
        self.asm.setcc_al(Cond::Ne);
        self.asm.movzx_eax_al();
        self.epilogue();
        Ok(())
    }

    /// `read_text(path) -> text`: the whole file as text, or "" when the
    /// file does not exist or cannot be read (check with `file_exists`).
    /// The content is copied into the text arena, so it lives as long as
    /// any other runtime text.
    pub(crate) fn emit_read_text(&mut self, label: &str) -> Result<(), String> {
        if self.target == Target::LinuxX64 {
            return self.emit_linux_read_text(label);
        }
        self.ensure("__rt_alloc")?;
        let fail = format!("{label}_fail");
        let io_fail = format!("{label}_io_fail");
        let ok = format!("{label}_ok");
        let empty = format!("{label}_empty");
        self.asm.label(label);
        self.prologue(128);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx); // path
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.mov_ri(Reg::Rdx, 0x8000_0000); // GENERIC_READ
        self.asm.mov_ri(Reg::R8, 1); // FILE_SHARE_READ
        self.asm.xor_rr(Reg::R9, Reg::R9);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 32), 3); // OPEN_EXISTING
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 40), 0x80);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 48), 0);
        self.call_import("kernel32.dll", "CreateFileA");
        self.asm.cmp_ri(Reg::Rax, -1);
        self.asm.jcc(Cond::E, &fail);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rax); // handle
        self.asm.mov_rr(Reg::Rcx, Reg::Rax);
        self.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -24));
        self.call_import("kernel32.dll", "GetFileSizeEx");
        self.asm.test_eax();
        self.asm.jcc(Cond::E, &io_fail);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -24));
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::L, &io_fail);
        self.asm.mov_ri(Reg::R10, 1024 * 1024);
        self.asm.cmp_rr(Reg::Rax, Reg::R10);
        self.asm.jcc(Cond::A, &io_fail); // larger than 1 MiB: treat as error
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::Rax); // size
        self.asm.add_ri(Reg::Rax, 1);
        self.asm.call_label("__rt_alloc");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -40), Reg::Rax); // dst
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -56), 0); // total read
        let read_loop = format!("{label}_read_loop");
        let read_done = format!("{label}_read_done");
        self.asm.label(&read_loop);
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -56));
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -32));
        self.asm.cmp_rr(Reg::R10, Reg::Rax);
        self.asm.jcc(Cond::Ae, &read_done);
        self.asm.sub_rr(Reg::Rax, Reg::R10);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -16));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -40));
        self.asm.add_rr(Reg::Rdx, Reg::R10);
        self.asm.mov_rr(Reg::R8, Reg::Rax);
        self.asm.lea(Reg::R9, Mem::base(Reg::Rbp, -48));
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -48), 0);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 32), 0);
        self.call_import("kernel32.dll", "ReadFile");
        self.asm.test_eax();
        self.asm.jcc(Cond::E, &io_fail);
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -48));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::E, &read_done);
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -56));
        self.asm.add_rr(Reg::R10, Reg::R11);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -56), Reg::R10);
        self.asm.jmp_label(&read_loop);
        self.asm.label(&read_done);
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -56));
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::R10);
        self.asm.label(&empty);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -40));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -32));
        self.asm
            .mov_mem8_imm(Mem::index(Reg::Rcx, Reg::Rdx, 1, 0), 0);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -16));
        self.call_import("kernel32.dll", "CloseHandle");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -40));
        self.epilogue();
        self.asm.label(&io_fail);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -16));
        self.call_import("kernel32.dll", "CloseHandle");
        self.asm.label(&fail);
        self.asm.lea(Reg::Rax, Mem::rip("__rt_empty"));
        self.epilogue();
        let _ = ok;
        Ok(())
    }

    /// `write_text_file(path, content) -> boolean`: true on success.
    pub(crate) fn emit_write_text_file(&mut self, label: &str) -> Result<(), String> {
        if self.target == Target::LinuxX64 {
            return self.emit_linux_write_text_file(label);
        }
        self.ensure("__rt_strlen_bytes")?;
        self.ensure("__rt_write_all")?;
        let fail = format!("{label}_fail");
        let io_fail = format!("{label}_io_fail");
        let done = format!("{label}_done");
        self.asm.label(label);
        self.prologue(128);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx); // path
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdx); // content
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.mov_ri(Reg::Rdx, 0x40000000); // GENERIC_WRITE
        self.asm.xor_rr(Reg::R8, Reg::R8);
        self.asm.xor_rr(Reg::R9, Reg::R9);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 32), 2); // CREATE_ALWAYS
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 40), 0x80);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 48), 0);
        self.call_import("kernel32.dll", "CreateFileA");
        self.asm.cmp_ri(Reg::Rax, -1);
        self.asm.jcc(Cond::E, &fail);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::Rax); // handle
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -16));
        self.asm.call_label("__rt_strlen_bytes");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::Rax); // length
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, &done);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -24));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -16));
        self.asm.mov_rm(Reg::R8, Mem::base(Reg::Rbp, -32));
        self.asm.call_label("__rt_write_all");
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::Ne, &io_fail);
        self.asm.label(&done);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -48), 1);
        self.asm.jmp_label(&format!("{label}_close"));
        self.asm.label(&io_fail);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -48), 0);
        self.asm.label(&format!("{label}_close"));
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -24));
        self.call_import("kernel32.dll", "CloseHandle");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -48));
        self.epilogue();
        self.asm.label(&fail);
        self.asm.xor_eax_eax();
        self.epilogue();
        Ok(())
    }

    /// `append_text(path, content) -> boolean`: opens the file for appending
    /// (creating it when missing) and writes the content. true on success.
    pub(crate) fn emit_append_text(&mut self, label: &str) -> Result<(), String> {
        if self.target == Target::LinuxX64 {
            return self.emit_linux_append_text(label);
        }
        self.ensure("__rt_strlen_bytes")?;
        self.ensure("__rt_write_all")?;
        let fail = format!("{label}_fail");
        let io_fail = format!("{label}_io_fail");
        let done = format!("{label}_done");
        self.asm.label(label);
        self.prologue(128);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx); // path
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdx); // content
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        // FILE_APPEND_DATA (0x4): every write lands at the current end of
        // the file atomically, with no separate seek that could fail.
        self.asm.mov_ri(Reg::Rdx, 4);
        self.asm.xor_rr(Reg::R8, Reg::R8);
        self.asm.xor_rr(Reg::R9, Reg::R9);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 32), 4); // OPEN_ALWAYS
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 40), 0x80);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 48), 0);
        self.call_import("kernel32.dll", "CreateFileA");
        self.asm.cmp_ri(Reg::Rax, -1);
        self.asm.jcc(Cond::E, &fail);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::Rax); // handle
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -16));
        self.asm.call_label("__rt_strlen_bytes");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::Rax); // length
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, &done);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -24));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -16));
        self.asm.mov_rm(Reg::R8, Mem::base(Reg::Rbp, -32));
        self.asm.call_label("__rt_write_all");
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::Ne, &io_fail);
        self.asm.label(&done);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -48), 1);
        self.asm.jmp_label(&format!("{label}_close"));
        self.asm.label(&io_fail);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -48), 0);
        self.asm.label(&format!("{label}_close"));
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -24));
        self.call_import("kernel32.dll", "CloseHandle");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -48));
        self.epilogue();
        self.asm.label(&fail);
        self.asm.xor_eax_eax();
        self.epilogue();
        Ok(())
    }

    pub(crate) fn emit_trap(&mut self) -> Result<(), String> {
        if self.target == Target::BaremetalX64 {
            // Freestanding: a trap cannot print or exit to an OS. With the
            // external hook declared (`foreign task luasing_trap(code:
            // integer) -> nothing`) the trap calls it (SysV: code in rdi);
            // without it, or if the hook returns, the CPU stops in an
            // interrupt-disabled halt loop.
            self.asm.label("__rt_trap");
            if self.trap_hook {
                self.asm.mov_rr(Reg::Rdi, Reg::Rcx);
                self.asm.call_label("luasing_trap");
            }
            self.asm.label("__rt_trap_hang");
            self.asm.cli();
            self.asm.hlt();
            self.asm.jmp_label("__rt_trap_hang");
            return Ok(());
        }
        self.ensure("__rt_strlen_bytes")?;
        self.ensure("__rt_write_stderr")?;
        self.asm.label("__rt_trap");
        self.prologue(64);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rdx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rcx);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.call_label("__rt_strlen_bytes");
        self.asm.mov_rr(Reg::Rdx, Reg::Rax);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.call_label("__rt_write_stderr");
        if self.target == Target::UefiX64 {
            // UEFI has no process exit; print the message, then halt instead
            // of burning CPU. The exit status of main is not propagated.
            self.asm.label("__rt_trap_hang");
            self.asm.hlt();
            self.asm.jmp_label("__rt_trap_hang");
            return Ok(());
        }
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -16));
        if self.target == Target::LinuxX64 {
            self.asm.mov_rr(Reg::Rdi, Reg::Rcx);
            self.syscall(60);
        } else {
            self.call_import("kernel32.dll", "ExitProcess");
        }
        self.asm.int3();
        Ok(())
    }

    pub(crate) fn emit_read_entire_file(&mut self) -> Result<(), String> {
        self.asm.label("__rt_read_entire_file");
        self.prologue(128);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::R8);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.mov_ri(Reg::Rdx, 0x8000_0000);
        self.asm.mov_ri(Reg::R8, 1);
        self.asm.xor_rr(Reg::R9, Reg::R9);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 32), 3);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 40), 0x80);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 48), 0);
        self.call_import("kernel32.dll", "CreateFileA");
        self.asm.cmp_ri(Reg::Rax, -1);
        self.asm.jcc(Cond::E, "__rt_read_file_open_fail");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::Rax);
        self.asm.mov_rr(Reg::Rcx, Reg::Rax);
        self.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -40));
        self.call_import("kernel32.dll", "GetFileSizeEx");
        self.asm.test_eax();
        self.asm.jcc(Cond::E, "__rt_read_file_io_close");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -40));
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::L, "__rt_read_file_io_close");
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -24));
        self.asm.cmp_rr(Reg::Rax, Reg::R11);
        self.asm.jcc(Cond::A, "__rt_read_file_large_close");
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, "__rt_read_file_empty_close");
        // Read in a loop until the announced size is reached or ReadFile
        // reports end of file: a single ReadFile can return a partial chunk
        // (pipes, filters, files changing size).
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -56), 0); // total read
        self.asm.label("__rt_read_file_loop");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -56));
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -40));
        self.asm.cmp_rr(Reg::Rax, Reg::R11);
        self.asm.jcc(Cond::Ae, "__rt_read_file_loop_done");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -32));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -16));
        self.asm.add_rr(Reg::Rdx, Reg::Rax);
        self.asm.mov_rr(Reg::R8, Reg::R11);
        self.asm.sub_rr(Reg::R8, Reg::Rax);
        self.asm.lea(Reg::R9, Mem::base(Reg::Rbp, -48));
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -48), 0);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 32), 0);
        self.call_import("kernel32.dll", "ReadFile");
        self.asm.test_eax();
        self.asm.jcc(Cond::E, "__rt_read_file_io_close");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -48));
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, "__rt_read_file_loop_done");
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -56));
        self.asm.add_rr(Reg::R11, Reg::Rax);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -56), Reg::R11);
        self.asm.jmp_label("__rt_read_file_loop");
        self.asm.label("__rt_read_file_loop_done");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -32));
        self.call_import("kernel32.dll", "CloseHandle");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -56));
        self.epilogue();
        self.asm.label("__rt_read_file_empty_close");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -32));
        self.call_import("kernel32.dll", "CloseHandle");
        self.asm.xor_eax_eax();
        self.epilogue();
        self.asm.label("__rt_read_file_large_close");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -32));
        self.call_import("kernel32.dll", "CloseHandle");
        self.asm.mov_ri(Reg::Rax, -2);
        self.epilogue();
        self.asm.label("__rt_read_file_io_close");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -32));
        self.call_import("kernel32.dll", "CloseHandle");
        self.asm.mov_ri(Reg::Rax, -3);
        self.epilogue();
        self.asm.label("__rt_read_file_open_fail");
        self.asm.mov_ri(Reg::Rax, -1);
        self.epilogue();
        Ok(())
    }

    pub(crate) fn emit_write_entire_file(&mut self) -> Result<(), String> {
        self.ensure("__rt_write_all")?;
        self.asm.label("__rt_write_entire_file");
        self.prologue(128);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::R8);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.mov_ri(Reg::Rdx, 0x4000_0000);
        self.asm.xor_rr(Reg::R8, Reg::R8);
        self.asm.xor_rr(Reg::R9, Reg::R9);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 32), 2);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 40), 0x80);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 48), 0);
        self.call_import("kernel32.dll", "CreateFileA");
        self.asm.cmp_ri(Reg::Rax, -1);
        self.asm.jcc(Cond::E, "__rt_write_file_open_fail");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::Rax);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -32));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -16));
        self.asm.mov_rm(Reg::R8, Mem::base(Reg::Rbp, -24));
        self.asm.call_label("__rt_write_all");
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::Ne, "__rt_write_file_io_close");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -32));
        self.call_import("kernel32.dll", "CloseHandle");
        self.asm.xor_eax_eax();
        self.epilogue();
        self.asm.label("__rt_write_file_io_close");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -32));
        self.call_import("kernel32.dll", "CloseHandle");
        self.asm.mov_ri(Reg::Rax, -3);
        self.epilogue();
        self.asm.label("__rt_write_file_open_fail");
        self.asm.mov_ri(Reg::Rax, -2);
        self.epilogue();
        Ok(())
    }

    pub(crate) fn emit_read_file(&mut self, label: &str) -> Result<(), String> {
        if self.target == Target::LinuxX64 {
            return self.emit_linux_read_file(label);
        }
        self.ensure("__rt_read_entire_file")?;
        self.asm.label(label);
        self.asm.jmp_label("__rt_read_entire_file");
        Ok(())
    }

    pub(crate) fn emit_write_file(&mut self, label: &str) -> Result<(), String> {
        if self.target == Target::LinuxX64 {
            return self.emit_linux_write_file(label);
        }
        self.ensure("__rt_write_entire_file")?;
        self.asm.label(label);
        self.asm.test_rr(Reg::R8, Reg::R8);
        self.asm.jcc(Cond::L, "__rt_write_file_bad_len");
        self.asm.cmp_rr(Reg::R8, Reg::R9);
        self.asm.jcc(Cond::A, "__rt_write_file_bad_len");
        self.asm.jmp_label("__rt_write_entire_file");
        self.asm.label("__rt_write_file_bad_len");
        self.asm.mov_ri(Reg::Rax, -4);
        self.asm.ret();
        Ok(())
    }

    pub(crate) fn emit_console_builtin(&mut self, label: &str, password: bool) -> Result<(), String> {
        if self.target == Target::LinuxX64 {
            self.ensure("__rt_console_read")?;
            self.asm.label(label);
            if password {
                self.asm.mov_ri(Reg::R8, 1);
            } else {
                self.asm.xor_rr(Reg::R8, Reg::R8);
            }
            self.asm.jmp_label("__rt_console_read");
            return Ok(());
        }
        if self.target == Target::UefiX64 {
            self.ensure("__rt_uefi_console_read")?;
            self.asm.label(label);
            if password {
                self.asm.xor_rr(Reg::R8, Reg::R8);
            } else {
                self.asm.mov_ri(Reg::R8, 1);
            }
            self.asm.jmp_label("__rt_uefi_console_read");
            return Ok(());
        }
        self.ensure("__rt_console_read")?;
        self.asm.label(label);
        if password {
            self.asm.mov_ri(Reg::R8, 1);
        } else {
            self.asm.xor_rr(Reg::R8, Reg::R8);
        }
        self.asm.jmp_label("__rt_console_read");
        Ok(())
    }

    /// `read_line` / `read_password` on Windows: reads one byte at a time
    /// from stdin, with the same semantics as the Linux helper (documented
    /// in the README): LF terminates a line, CRLF counts as one terminator,
    /// a lone CR terminates and swallows a following LF on the next read,
    /// and a full buffer returns what fits while the rest of the line stays
    /// in the stream for the next call. Reading byte by byte fixes piped
    /// input where one ReadFile used to swallow several lines.
    pub(crate) fn emit_console_read(&mut self) -> Result<(), String> {
        self.ensure("__rt_write_stdout")?;
        self.add_bss("__rt_read_skip_lf", 8, 8)?;
        self.asm.label("__rt_console_read");
        self.prologue(128);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx); // buffer
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdx); // capacity
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::R8); // password flag
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -56), 0); // echo disabled
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -80), 0); // count
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -16));
        self.asm.cmp_ri(Reg::R11, 1);
        self.asm.jcc(Cond::Le, "__rt_console_empty");
        self.asm.mov_ri(Reg::Rcx, -10);
        self.call_import("kernel32.dll", "GetStdHandle");
        self.asm.cmp_ri(Reg::Rax, -1);
        self.asm.jcc(Cond::E, "__rt_console_fail");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::Rax);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -24));
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, "__rt_console_do_read");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -32));
        self.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -48));
        self.call_import("kernel32.dll", "GetConsoleMode");
        self.asm.test_eax();
        self.asm.jcc(Cond::E, "__rt_console_do_read");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -48));
        self.asm.mov_rr(Reg::R11, Reg::Rax);
        self.asm.and_ri(Reg::R11, -5);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -32));
        self.asm.mov_rr(Reg::Rdx, Reg::R11);
        self.call_import("kernel32.dll", "SetConsoleMode");
        self.asm.test_eax();
        self.asm.jcc(Cond::E, "__rt_console_do_read");
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -56), 1);
        self.asm.label("__rt_console_do_read");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -80));
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -16));
        self.asm.dec_r(Reg::R11);
        self.asm.cmp_rr(Reg::Rax, Reg::R11);
        self.asm.jcc(Cond::Ae, "__rt_console_read_done");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -32));
        self.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -64));
        self.asm.mov_ri(Reg::R8, 1);
        self.asm.lea(Reg::R9, Mem::base(Reg::Rbp, -40));
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -40), 0);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 32), 0);
        self.call_import("kernel32.dll", "ReadFile");
        self.asm.test_eax();
        self.asm.jcc(Cond::E, "__rt_console_read_fail");
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -40));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::E, "__rt_console_read_eof");
        self.asm.movzx_rm8(Reg::R11, Mem::base(Reg::Rbp, -64));
        // Swallow one LF after a line that ended with a lone CR.
        self.asm.mov_rm(Reg::R10, Mem::rip("__rt_read_skip_lf"));
        self.asm.test_rr(Reg::R10, Reg::R10);
        self.asm.jcc(Cond::E, "__rt_console_read_term");
        self.asm.mov_mem64_imm(Mem::rip("__rt_read_skip_lf"), 0);
        self.asm.cmp_ri(Reg::R11, 10);
        self.asm.jcc(Cond::E, "__rt_console_do_read");
        self.asm.label("__rt_console_read_term");
        self.asm.cmp_ri(Reg::R11, 10);
        self.asm.jcc(Cond::E, "__rt_console_read_done");
        self.asm.cmp_ri(Reg::R11, 13);
        self.asm.jcc(Cond::Ne, "__rt_console_read_store");
        self.asm.mov_mem64_imm(Mem::rip("__rt_read_skip_lf"), 1);
        self.asm.jmp_label("__rt_console_read_done");
        self.asm.label("__rt_console_read_store");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -80));
        self.asm
            .mov_mr_byte(Mem::index(Reg::Rcx, Reg::Rax, 1, 0), Reg::R11);
        self.asm.add_ri(Reg::Rax, 1);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -80), Reg::Rax);
        self.asm.jmp_label("__rt_console_do_read");
        self.asm.label("__rt_console_read_eof");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -80));
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, "__rt_console_read_fail");
        self.asm.label("__rt_console_read_done");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -80));
        self.asm
            .mov_mem8_imm(Mem::index(Reg::Rcx, Reg::Rax, 1, 0), 0);
        // Restore the console mode before any further output.
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -56));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::E, "__rt_console_no_restore_ok");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -32));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -48));
        self.call_import("kernel32.dll", "SetConsoleMode");
        self.asm.label("__rt_console_no_restore_ok");
        // Password: the user's Enter was not echoed, so print a newline.
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -24));
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, "__rt_console_return");
        self.asm.lea(Reg::Rcx, Mem::rip("__rt_newline"));
        self.asm.mov_ri(Reg::Rdx, 1);
        self.asm.call_label("__rt_write_stdout");
        self.asm.label("__rt_console_return");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -80));
        self.epilogue();
        self.asm.label("__rt_console_read_fail");
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -56));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::E, "__rt_console_fail");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -32));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -48));
        self.call_import("kernel32.dll", "SetConsoleMode");
        self.asm.label("__rt_console_fail");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.mov_mem8_imm(Mem::base(Reg::Rcx, 0), 0);
        self.asm.mov_ri(Reg::Rax, -1);
        self.epilogue();
        self.asm.label("__rt_console_empty");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.mov_mem8_imm(Mem::base(Reg::Rcx, 0), 0);
        self.asm.xor_eax_eax();
        self.epilogue();
        Ok(())
    }
}
