use super::*;

impl<'a> RuntimeGen<'a> {
    pub(crate) fn emit_vault_wrapper(&mut self, label: &str, create: bool) -> Result<(), String> {
        let target = if create {
            "__rt_vault_create"
        } else {
            "__rt_vault_login"
        };
        self.ensure(target)?;
        self.asm.label(label);
        self.asm.jmp_label(target);
        Ok(())
    }

    pub(crate) fn emit_memeq(&mut self) -> Result<(), String> {
        self.asm.label("__rt_memeq");
        self.asm.xor_eax_eax();
        self.asm.label("__rt_memeq_loop");
        self.asm.cmp_rr(Reg::Rax, Reg::R8);
        self.asm.jcc(Cond::Ae, "__rt_memeq_yes");
        self.asm
            .movzx_rm8(Reg::R10, Mem::index(Reg::Rcx, Reg::Rax, 1, 0));
        self.asm
            .movzx_rm8(Reg::R11, Mem::index(Reg::Rdx, Reg::Rax, 1, 0));
        self.asm.cmp_rr(Reg::R10, Reg::R11);
        self.asm.jcc(Cond::Ne, "__rt_memeq_no");
        self.asm.inc_r(Reg::Rax);
        self.asm.jmp_label("__rt_memeq_loop");
        self.asm.label("__rt_memeq_no");
        self.asm.xor_eax_eax();
        self.asm.ret();
        self.asm.label("__rt_memeq_yes");
        self.asm.mov_ri(Reg::Rax, 1);
        self.asm.ret();
        Ok(())
    }

    pub(crate) fn emit_ct_eq(&mut self) -> Result<(), String> {
        self.asm.label("__rt_ct_eq");
        self.asm.xor_eax_eax();
        self.asm.xor_rr(Reg::R9, Reg::R9);
        self.asm.label("__rt_ct_eq_loop");
        self.asm.cmp_rr(Reg::Rax, Reg::R8);
        self.asm.jcc(Cond::Ae, "__rt_ct_eq_done");
        self.asm
            .movzx_rm8(Reg::R10, Mem::index(Reg::Rcx, Reg::Rax, 1, 0));
        self.asm
            .movzx_rm8(Reg::R11, Mem::index(Reg::Rdx, Reg::Rax, 1, 0));
        self.asm.xor_rr(Reg::R10, Reg::R11);
        self.asm.or_rr(Reg::R9, Reg::R10);
        self.asm.inc_r(Reg::Rax);
        self.asm.jmp_label("__rt_ct_eq_loop");
        self.asm.label("__rt_ct_eq_done");
        self.asm.xor_eax_eax();
        self.asm.test_rr(Reg::R9, Reg::R9);
        self.asm.setcc_al(Cond::E);
        self.asm.movzx_eax_al();
        self.asm.ret();
        Ok(())
    }

    pub(crate) fn emit_vault_common(&mut self) -> Result<(), String> {
        self.add_utf16("__rt_alg_sha256", "SHA256")?;
        self.asm.label("__rt_derive_key");
        self.prologue(128);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rcx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::Rdx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::R8);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -40), Reg::R9);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -8), 0);
        self.asm.lea(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.lea(Reg::Rdx, Mem::rip("__rt_alg_sha256"));
        self.asm.xor_rr(Reg::R8, Reg::R8);
        self.asm.mov_ri(Reg::R9, 8);
        self.call_import("bcrypt.dll", "BCryptOpenAlgorithmProvider");
        self.asm.mov_eax_eax();
        self.asm.test_eax();
        self.asm.jcc(Cond::L, "__rt_derive_fail");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -16));
        self.asm.mov_rm(Reg::R8, Mem::base(Reg::Rbp, -24));
        self.asm.mov_rm(Reg::R9, Mem::base(Reg::Rbp, -32));
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 32), 16);
        // iterations come from the caller (header version field for login).
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, 48));
        self.asm.mov_mr(Mem::base(Reg::Rsp, 40), Reg::Rax);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -40));
        self.asm.mov_mr(Mem::base(Reg::Rsp, 48), Reg::Rax);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 56), 32);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 64), 0);
        self.call_import("bcrypt.dll", "BCryptDeriveKeyPBKDF2");
        self.asm.mov_eax_eax();
        self.asm.mov_mr(Mem::base(Reg::Rbp, -48), Reg::Rax);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.xor_rr(Reg::Rdx, Reg::Rdx);
        self.call_import("bcrypt.dll", "BCryptCloseAlgorithmProvider");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -48));
        self.asm.test_eax();
        self.asm.jcc(Cond::L, "__rt_derive_fail");
        self.asm.xor_eax_eax();
        self.epilogue();
        self.asm.label("__rt_derive_fail");
        self.asm.mov_ri(Reg::Rax, -1);
        self.epilogue();
        Ok(())
    }

    pub(crate) fn emit_gcm(&mut self) -> Result<(), String> {
        self.ensure("__rt_memzero")?;
        self.add_utf16("__rt_alg_aes", "AES")?;
        self.add_utf16("__rt_prop_chaining", "ChainingMode")?;
        self.add_utf16("__rt_chain_gcm", "ChainingModeGCM")?;
        self.asm.label("__rt_gcm");
        self.prologue(320);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::R8);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::R9);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, 48));
        self.asm.mov_mr(Mem::base(Reg::Rbp, -40), Reg::Rax);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, 56));
        self.asm.mov_mr(Mem::base(Reg::Rbp, -48), Reg::Rax);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, 64));
        self.asm.mov_mr(Mem::base(Reg::Rbp, -56), Reg::Rax);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, 72));
        self.asm.mov_mr(Mem::base(Reg::Rbp, -64), Reg::Rax);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, 80));
        self.asm.mov_mr(Mem::base(Reg::Rbp, -72), Reg::Rax);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -80), 0);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -88), 0);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -216), 0);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -224), 0);
        self.asm.lea(Reg::Rcx, Mem::base(Reg::Rbp, -208));
        self.asm.mov_ri(Reg::Rdx, 88);
        self.asm.call_label("__rt_memzero");
        self.asm.lea(Reg::Rcx, Mem::base(Reg::Rbp, -80));
        self.asm.lea(Reg::Rdx, Mem::rip("__rt_alg_aes"));
        self.asm.xor_rr(Reg::R8, Reg::R8);
        self.asm.xor_rr(Reg::R9, Reg::R9);
        self.call_import("bcrypt.dll", "BCryptOpenAlgorithmProvider");
        self.asm.mov_eax_eax();
        self.asm.test_eax();
        self.asm.jcc(Cond::L, "__rt_gcm_fail");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -80));
        self.asm.lea(Reg::Rdx, Mem::rip("__rt_prop_chaining"));
        self.asm.lea(Reg::R8, Mem::rip("__rt_chain_gcm"));
        self.asm.mov_ri(Reg::R9, 32);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 32), 0);
        self.call_import("bcrypt.dll", "BCryptSetProperty");
        self.asm.mov_eax_eax();
        self.asm.test_eax();
        self.asm.jcc(Cond::L, "__rt_gcm_fail");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -80));
        self.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -88));
        self.asm.xor_rr(Reg::R8, Reg::R8);
        self.asm.xor_rr(Reg::R9, Reg::R9);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -8));
        self.asm.mov_mr(Mem::base(Reg::Rsp, 32), Reg::Rax);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 40), 32);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 48), 0);
        self.call_import("bcrypt.dll", "BCryptGenerateSymmetricKey");
        self.asm.mov_eax_eax();
        self.asm.test_eax();
        self.asm.jcc(Cond::L, "__rt_gcm_fail");
        self.asm.mov_mem32_imm(Mem::base(Reg::Rbp, -208), 88);
        self.asm.mov_mem32_imm(Mem::base(Reg::Rbp, -204), 1);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -32));
        self.asm.mov_mr(Mem::base(Reg::Rbp, -200), Reg::Rax);
        self.asm.mov_mem32_imm(Mem::base(Reg::Rbp, -192), 12);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -48));
        self.asm.mov_mr(Mem::base(Reg::Rbp, -184), Reg::Rax);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -56));
        self.asm.mov_mem32_imm(Mem::base(Reg::Rbp, -176), 44);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -40));
        self.asm.mov_mr(Mem::base(Reg::Rbp, -168), Reg::Rax);
        self.asm.mov_mem32_imm(Mem::base(Reg::Rbp, -160), 16);
        self.asm.mov_mem32_imm(Mem::base(Reg::Rbp, -152), 0);
        self.asm.mov_mem32_imm(Mem::base(Reg::Rbp, -144), 0);
        self.asm.mov_mem32_imm(Mem::base(Reg::Rbp, -140), 0);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -136), 0);
        self.asm.mov_mem32_imm(Mem::base(Reg::Rbp, -128), 0);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -88));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -16));
        self.asm.mov_rm(Reg::R8, Mem::base(Reg::Rbp, -24));
        self.asm.lea(Reg::R9, Mem::base(Reg::Rbp, -208));
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 32), 0);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 40), 0);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -64));
        self.asm.mov_mr(Mem::base(Reg::Rsp, 48), Reg::Rax);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -24));
        self.asm.mov_mr(Mem::base(Reg::Rsp, 56), Reg::Rax);
        self.asm.lea(Reg::Rax, Mem::base(Reg::Rbp, -216));
        self.asm.mov_mr(Mem::base(Reg::Rsp, 64), Reg::Rax);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 72), 0);
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -72));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::E, "__rt_gcm_decrypt");
        self.call_import("bcrypt.dll", "BCryptEncrypt");
        self.asm.jmp_label("__rt_gcm_after");
        self.asm.label("__rt_gcm_decrypt");
        self.call_import("bcrypt.dll", "BCryptDecrypt");
        self.asm.label("__rt_gcm_after");
        self.asm.mov_eax_eax();
        self.asm.test_eax();
        self.asm.jcc(Cond::L, "__rt_gcm_fail");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -216));
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -24));
        self.asm.cmp_rr(Reg::Rax, Reg::R11);
        self.asm.jcc(Cond::Ne, "__rt_gcm_fail");
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -224), 0);
        self.asm.jmp_label("__rt_gcm_cleanup");
        self.asm.label("__rt_gcm_fail");
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -224), -1);
        self.asm.label("__rt_gcm_cleanup");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -88));
        self.asm.test_rr(Reg::Rcx, Reg::Rcx);
        self.asm.jcc(Cond::E, "__rt_gcm_no_key");
        self.call_import("bcrypt.dll", "BCryptDestroyKey");
        self.asm.label("__rt_gcm_no_key");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -80));
        self.asm.test_rr(Reg::Rcx, Reg::Rcx);
        self.asm.jcc(Cond::E, "__rt_gcm_done");
        self.asm.xor_rr(Reg::Rdx, Reg::Rdx);
        self.call_import("bcrypt.dll", "BCryptCloseAlgorithmProvider");
        self.asm.label("__rt_gcm_done");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -224));
        self.epilogue();
        Ok(())
    }

    pub(crate) fn emit_vault_create_impl(&mut self) -> Result<(), String> {
        self.ensure("__rt_memzero")?;
        self.ensure("__rt_memcpy")?;
        self.ensure("__rt_derive_key")?;
        self.ensure("__rt_gcm")?;
        self.ensure("__rt_write_entire_file")?;
        self.ensure("__rt_strlen_bytes")?;
        self.ensure("__rt_alloc")?;
        self.asm.label("__rt_vault_create");
        self.prologue(512);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::R8);
        // R9 = capacity of the caller's bytes buffer (set by codegen).
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::R9);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -24));
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::Le, "__rt_vault_create_bad_len");
        self.asm.cmp_ri(Reg::Rax, 64);
        self.asm.jcc(Cond::A, "__rt_vault_create_bad_len");
        // Reject len > capacity before copying a single byte.
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -32));
        self.asm.cmp_rr(Reg::Rax, Reg::R11);
        self.asm.jcc(Cond::A, "__rt_vault_create_bad_len");
        self.asm.lea(Reg::Rcx, Mem::base(Reg::Rbp, -232));
        self.asm.mov_ri(Reg::Rdx, 64);
        self.asm.call_label("__rt_memzero");
        self.asm.lea(Reg::Rcx, Mem::base(Reg::Rbp, -232));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -16));
        self.asm.mov_rm(Reg::R8, Mem::base(Reg::Rbp, -24));
        self.asm.call_label("__rt_memcpy");
        // Entrada del KDF: contrasena exacta + terminador 0x01. CNG recorta
        // ceros finales de la contrasena, asi que este terminador evita que
        // "abc" y "abc\0" produzcan la misma clave.
        self.asm.lea(Reg::Rcx, Mem::base(Reg::Rbp, -376));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -16));
        self.asm.mov_rm(Reg::R8, Mem::base(Reg::Rbp, -24));
        self.asm.call_label("__rt_memcpy");
        self.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -376));
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -24));
        self.asm
            .mov_mem8_imm(Mem::index(Reg::Rdx, Reg::Rcx, 1, 0), 1);
        self.asm.xor_rr(Reg::Rcx, Reg::Rcx);
        self.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -292));
        self.asm.mov_ri(Reg::R8, 28);
        self.asm.mov_ri(Reg::R9, 2);
        self.call_import("bcrypt.dll", "BCryptGenRandom");
        self.asm.mov_eax_eax();
        self.asm.test_eax();
        self.asm.jcc(Cond::L, "__rt_vault_create_rng_fail");
        self.asm.mov_ri(Reg::R11, 0x544C55415647534C);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -160), Reg::R11);
        self.asm.mov_mem32_imm(Mem::base(Reg::Rbp, -152), 2);
        self.asm.mov_mem32_imm(Mem::base(Reg::Rbp, -148), 600_000);
        self.asm.lea(Reg::Rcx, Mem::base(Reg::Rbp, -144));
        self.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -280));
        self.asm.mov_ri(Reg::R8, 16);
        self.asm.call_label("__rt_memcpy");
        self.asm.lea(Reg::Rcx, Mem::base(Reg::Rbp, -128));
        self.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -292));
        self.asm.mov_ri(Reg::R8, 12);
        self.asm.call_label("__rt_memcpy");
        self.asm.lea(Reg::Rcx, Mem::base(Reg::Rbp, -376));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -24));
        self.asm.add_ri(Reg::Rdx, 1);
        self.asm.lea(Reg::R8, Mem::base(Reg::Rbp, -280));
        self.asm.lea(Reg::R9, Mem::base(Reg::Rbp, -264));
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 32), 600_000);
        self.asm.call_label("__rt_derive_key");
        self.asm.test_eax();
        self.asm.jcc(Cond::L, "__rt_vault_create_derive_fail");
        self.asm.lea(Reg::Rcx, Mem::base(Reg::Rbp, -264));
        self.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -232));
        self.asm.mov_ri(Reg::R8, 64);
        self.asm.lea(Reg::R9, Mem::base(Reg::Rbp, -292));
        self.asm.lea(Reg::Rax, Mem::base(Reg::Rbp, -52));
        self.asm.mov_mr(Mem::base(Reg::Rsp, 32), Reg::Rax);
        self.asm.lea(Reg::Rax, Mem::base(Reg::Rbp, -160));
        self.asm.mov_mr(Mem::base(Reg::Rsp, 40), Reg::Rax);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 48), 44);
        self.asm.lea(Reg::Rax, Mem::base(Reg::Rbp, -116));
        self.asm.mov_mr(Mem::base(Reg::Rsp, 56), Reg::Rax);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 64), 1);
        self.asm.call_label("__rt_gcm");
        self.asm.test_eax();
        self.asm.jcc(Cond::L, "__rt_vault_create_gcm_fail");
        // Write to path + ".tmp", then atomically replace the target.
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.call_label("__rt_strlen_bytes");
        self.asm.add_ri(Reg::Rax, 5);
        self.asm.call_label("__rt_alloc");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -400), Reg::Rax);
        self.asm.mov_rm(Reg::R8, Mem::base(Reg::Rbp, -400));
        self.asm.mov_rm(Reg::R9, Mem::base(Reg::Rbp, -8));
        self.asm.xor_rr(Reg::R10, Reg::R10);
        self.asm.label("__rt_vault_tmp_copy");
        self.asm
            .movzx_rm8(Reg::R11, Mem::index(Reg::R9, Reg::R10, 1, 0));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::E, "__rt_vault_tmp_done");
        self.asm
            .mov_mr_byte(Mem::index(Reg::R8, Reg::R10, 1, 0), Reg::R11);
        self.asm.inc_r(Reg::R10);
        self.asm.jmp_label("__rt_vault_tmp_copy");
        self.asm.label("__rt_vault_tmp_done");
        self.asm
            .mov_mem8_imm(Mem::index(Reg::R8, Reg::R10, 1, 0), 46);
        self.asm.inc_r(Reg::R10);
        self.asm
            .mov_mem8_imm(Mem::index(Reg::R8, Reg::R10, 1, 0), 116);
        self.asm.inc_r(Reg::R10);
        self.asm
            .mov_mem8_imm(Mem::index(Reg::R8, Reg::R10, 1, 0), 109);
        self.asm.inc_r(Reg::R10);
        self.asm
            .mov_mem8_imm(Mem::index(Reg::R8, Reg::R10, 1, 0), 112);
        self.asm.inc_r(Reg::R10);
        self.asm
            .mov_mem8_imm(Mem::index(Reg::R8, Reg::R10, 1, 0), 0);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -400));
        self.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -160));
        self.asm.mov_ri(Reg::R8, 124);
        self.asm.call_label("__rt_write_entire_file");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -168), Reg::Rax);
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::Ne, "__rt_vault_create_wipe");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -400));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -8));
        self.asm.mov_ri(Reg::R8, 1); // MOVEFILE_REPLACE_EXISTING
        self.call_import("kernel32.dll", "MoveFileExA");
        self.asm.mov_eax_eax();
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, "__rt_vault_create_rename_fail");
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -168), 0);
        self.asm.jmp_label("__rt_vault_create_wipe");
        self.asm.label("__rt_vault_create_rename_fail");
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -168), -3);
        self.asm.jmp_label("__rt_vault_create_wipe");
        self.asm.label("__rt_vault_create_bad_len");
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -168), -5);
        self.asm.jmp_label("__rt_vault_create_done");
        self.asm.label("__rt_vault_create_rng_fail");
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -168), -7);
        self.asm.jmp_label("__rt_vault_create_wipe");
        self.asm.label("__rt_vault_create_derive_fail");
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -168), -7);
        self.asm.jmp_label("__rt_vault_create_wipe");
        self.asm.label("__rt_vault_create_gcm_fail");
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -168), -7);
        self.asm.label("__rt_vault_create_wipe");
        self.asm.lea(Reg::Rcx, Mem::base(Reg::Rbp, -232));
        self.asm.mov_ri(Reg::Rdx, 64);
        self.asm.call_label("__rt_memzero");
        self.asm.lea(Reg::Rcx, Mem::base(Reg::Rbp, -264));
        self.asm.mov_ri(Reg::Rdx, 32);
        self.asm.call_label("__rt_memzero");
        self.asm.lea(Reg::Rcx, Mem::base(Reg::Rbp, -116));
        self.asm.mov_ri(Reg::Rdx, 80);
        self.asm.call_label("__rt_memzero");
        self.asm.lea(Reg::Rcx, Mem::base(Reg::Rbp, -376));
        self.asm.mov_ri(Reg::Rdx, 65);
        self.asm.call_label("__rt_memzero");
        self.asm.label("__rt_vault_create_done");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -168));
        self.epilogue();
        Ok(())
    }

    pub(crate) fn emit_vault_login_impl(&mut self) -> Result<(), String> {
        self.ensure("__rt_memzero")?;
        self.ensure("__rt_memcpy")?;
        self.ensure("__rt_memeq")?;
        self.ensure("__rt_ct_eq")?;
        self.ensure("__rt_derive_key")?;
        self.ensure("__rt_gcm")?;
        self.ensure("__rt_read_entire_file")?;
        self.asm.label("__rt_vault_login");
        self.prologue(512);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::R8);
        // R9 = capacity of the caller's bytes buffer (set by codegen).
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::R9);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -24));
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::Le, "__rt_vault_login_bad_len");
        self.asm.cmp_ri(Reg::Rax, 64);
        self.asm.jcc(Cond::A, "__rt_vault_login_bad_len");
        // Reject len > capacity before copying a single byte.
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -32));
        self.asm.cmp_rr(Reg::Rax, Reg::R11);
        self.asm.jcc(Cond::A, "__rt_vault_login_bad_len");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -160));
        self.asm.mov_ri(Reg::R8, 128);
        self.asm.call_label("__rt_read_entire_file");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -168), Reg::Rax);
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::L, "__rt_vault_login_done_no_secret");
        self.asm.cmp_ri(Reg::Rax, 124);
        self.asm.jcc(Cond::Ne, "__rt_vault_login_bad_size");
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -160));
        self.asm.mov_ri(Reg::R10, 0x544C55415647534C);
        self.asm.cmp_rr(Reg::R11, Reg::R10);
        self.asm.jcc(Cond::Ne, "__rt_vault_login_bad_format");
        self.asm.mov_rm32(Reg::R11, Mem::base(Reg::Rbp, -152));
        self.asm.cmp_ri(Reg::R11, 1);
        self.asm.jcc(Cond::E, "__rt_vault_login_v1");
        self.asm.cmp_ri(Reg::R11, 2);
        self.asm.jcc(Cond::Ne, "__rt_vault_login_bad_format");
        self.asm.mov_rm32(Reg::R10, Mem::base(Reg::Rbp, -148));
        self.asm.test_rr(Reg::R10, Reg::R10);
        self.asm.jcc(Cond::Le, "__rt_vault_login_bad_format");
        self.asm.mov_ri(Reg::R11, 10_000_000);
        self.asm.cmp_rr(Reg::R10, Reg::R11);
        self.asm.jcc(Cond::A, "__rt_vault_login_bad_format");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -400), Reg::R10);
        self.asm.jmp_label("__rt_vault_login_version_ok");
        self.asm.label("__rt_vault_login_v1");
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -400), 100_000);
        self.asm.label("__rt_vault_login_version_ok");
        self.asm.lea(Reg::Rcx, Mem::base(Reg::Rbp, -232));
        self.asm.mov_ri(Reg::Rdx, 64);
        self.asm.call_label("__rt_memzero");
        self.asm.lea(Reg::Rcx, Mem::base(Reg::Rbp, -232));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -16));
        self.asm.mov_rm(Reg::R8, Mem::base(Reg::Rbp, -24));
        self.asm.call_label("__rt_memcpy");
        // Misma entrada de KDF que en create: bytes exactos + 0x01.
        self.asm.lea(Reg::Rcx, Mem::base(Reg::Rbp, -376));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -16));
        self.asm.mov_rm(Reg::R8, Mem::base(Reg::Rbp, -24));
        self.asm.call_label("__rt_memcpy");
        self.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -376));
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -24));
        self.asm
            .mov_mem8_imm(Mem::index(Reg::Rdx, Reg::Rcx, 1, 0), 1);
        self.asm.lea(Reg::Rcx, Mem::base(Reg::Rbp, -376));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -24));
        self.asm.add_ri(Reg::Rdx, 1);
        self.asm.lea(Reg::R8, Mem::base(Reg::Rbp, -144));
        self.asm.lea(Reg::R9, Mem::base(Reg::Rbp, -264));
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -400));
        self.asm.mov_mr(Mem::base(Reg::Rsp, 32), Reg::Rax);
        self.asm.call_label("__rt_derive_key");
        self.asm.test_eax();
        self.asm.jcc(Cond::L, "__rt_vault_login_derive_fail");
        self.asm.lea(Reg::Rcx, Mem::base(Reg::Rbp, -264));
        self.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -116));
        self.asm.mov_ri(Reg::R8, 64);
        self.asm.lea(Reg::R9, Mem::base(Reg::Rbp, -128));
        self.asm.lea(Reg::Rax, Mem::base(Reg::Rbp, -52));
        self.asm.mov_mr(Mem::base(Reg::Rsp, 32), Reg::Rax);
        self.asm.lea(Reg::Rax, Mem::base(Reg::Rbp, -160));
        self.asm.mov_mr(Mem::base(Reg::Rsp, 40), Reg::Rax);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 48), 44);
        self.asm.lea(Reg::Rax, Mem::base(Reg::Rbp, -116));
        self.asm.mov_mr(Mem::base(Reg::Rsp, 56), Reg::Rax);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 64), 0);
        self.asm.call_label("__rt_gcm");
        self.asm.test_eax();
        self.asm.jcc(Cond::L, "__rt_vault_login_auth_fail");
        self.asm.lea(Reg::Rcx, Mem::base(Reg::Rbp, -116));
        self.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -232));
        self.asm.mov_ri(Reg::R8, 64);
        self.asm.call_label("__rt_ct_eq");
        self.asm.test_eax();
        self.asm.jcc(Cond::E, "__rt_vault_login_auth_fail");
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -168), 0);
        self.asm.jmp_label("__rt_vault_login_wipe");
        self.asm.label("__rt_vault_login_bad_len");
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -168), -5);
        self.asm.jmp_label("__rt_vault_login_done_no_secret");
        self.asm.label("__rt_vault_login_bad_size");
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -168), -6);
        self.asm.jmp_label("__rt_vault_login_done_no_secret");
        self.asm.label("__rt_vault_login_bad_format");
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -168), -6);
        self.asm.jmp_label("__rt_vault_login_done_no_secret");
        self.asm.label("__rt_vault_login_derive_fail");
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -168), -7);
        self.asm.jmp_label("__rt_vault_login_wipe");
        self.asm.label("__rt_vault_login_auth_fail");
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -168), 1);
        self.asm.label("__rt_vault_login_wipe");
        self.asm.lea(Reg::Rcx, Mem::base(Reg::Rbp, -232));
        self.asm.mov_ri(Reg::Rdx, 64);
        self.asm.call_label("__rt_memzero");
        self.asm.lea(Reg::Rcx, Mem::base(Reg::Rbp, -264));
        self.asm.mov_ri(Reg::Rdx, 32);
        self.asm.call_label("__rt_memzero");
        self.asm.lea(Reg::Rcx, Mem::base(Reg::Rbp, -116));
        self.asm.mov_ri(Reg::Rdx, 80);
        self.asm.call_label("__rt_memzero");
        self.asm.lea(Reg::Rcx, Mem::base(Reg::Rbp, -376));
        self.asm.mov_ri(Reg::Rdx, 65);
        self.asm.call_label("__rt_memzero");
        self.asm.label("__rt_vault_login_done_no_secret");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -168));
        self.epilogue();
        Ok(())
    }
}
