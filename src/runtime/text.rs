use super::*;

impl<'a> RuntimeGen<'a> {
    pub(crate) fn emit_bytes_to_str(&mut self, label: &str) -> Result<(), String> {
        self.ensure("__rt_alloc")?;
        self.asm.label(label);
        self.prologue(64);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdx);
        self.asm.mov_rr(Reg::Rax, Reg::Rdx);
        self.asm.inc_r(Reg::Rax);
        self.asm.call_label("__rt_alloc");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::Rax);
        self.asm.xor_rr(Reg::R8, Reg::R8);
        self.asm.label("__bi_bytes_to_str_scan");
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -16));
        self.asm.cmp_rr(Reg::R8, Reg::Rdx);
        self.asm.jcc(Cond::Ae, "__bi_bytes_to_str_done");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm
            .movzx_rm8(Reg::R9, Mem::index(Reg::Rcx, Reg::R8, 1, 0));
        self.asm.test_rr(Reg::R9, Reg::R9);
        self.asm.jcc(Cond::E, "__bi_bytes_to_str_done");
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -24));
        self.asm
            .mov_mr_byte(Mem::index(Reg::R10, Reg::R8, 1, 0), Reg::R9);
        self.asm.inc_r(Reg::R8);
        self.asm.jmp_label("__bi_bytes_to_str_scan");
        self.asm.label("__bi_bytes_to_str_done");
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -24));
        self.asm
            .mov_mem8_imm(Mem::index(Reg::R10, Reg::R8, 1, 0), 0);
        self.asm.mov_rr(Reg::Rax, Reg::R10);
        self.epilogue();
        Ok(())
    }

    // ---- cadenas y memoria ----
    /// `__rt_strlen_bytes(rcx = text) -> rax = byte length`.
    /// Used by I/O and low-level helpers that need the raw buffer size.
    pub(crate) fn emit_strlen_bytes(&mut self) -> Result<(), String> {
        self.asm.label("__rt_strlen_bytes");
        self.asm.xor_eax_eax();
        self.asm.label("__rt_strlen_bytes_loop");
        self.asm
            .movzx_rm8(Reg::Rdx, Mem::index(Reg::Rcx, Reg::Rax, 1, 0));
        self.asm.test_rr(Reg::Rdx, Reg::Rdx);
        self.asm.jcc(Cond::E, "__rt_strlen_bytes_done");
        self.asm.inc_r(Reg::Rax);
        self.asm.jmp_label("__rt_strlen_bytes_loop");
        self.asm.label("__rt_strlen_bytes_done");
        self.asm.ret();
        Ok(())
    }

    /// `__rt_utf8_seqlen(rax = pointer to a non-NUL byte) -> rax = 1..4`.
    /// The single UTF-8 validator shared by `strlen`, `utf8_offset`,
    /// `text_index` and `index_of`, with the same acceptance rules as the
    /// UEFI console (`src/runtime/uefi.rs`): a valid 2/3/4-byte sequence
    /// advances its full length; overlong forms (`C0/C1`, `E0 80..9F`,
    /// `F0 80..8F`), UTF-16 surrogates (`ED A0..BF`), values above U+10FFFF
    /// (`F4 90..`), stray continuation bytes, invalid lead bytes and
    /// truncated sequences all count as ONE 1-byte character holding that
    /// raw byte, so callers never look past the text and never lose data.
    /// Clobbers only RAX and RDX.
    pub(crate) fn emit_utf8_seqlen(&mut self) -> Result<(), String> {
        let one = "__rt_utf8_seqlen_one";
        let two = "__rt_utf8_seqlen_two";
        let three = "__rt_utf8_seqlen_three";
        let four = "__rt_utf8_seqlen_four";
        self.asm.label("__rt_utf8_seqlen");
        self.asm.movzx_rm8(Reg::Rdx, Mem::base(Reg::Rax, 0));
        self.asm.cmp_ri(Reg::Rdx, 0xC2);
        self.asm.jcc(Cond::B, one); // ASCII, continuation, C0/C1
        self.asm.cmp_ri(Reg::Rdx, 0xDF);
        self.asm.jcc(Cond::Be, two);
        self.asm.cmp_ri(Reg::Rdx, 0xEF);
        self.asm.jcc(Cond::Be, three);
        self.asm.cmp_ri(Reg::Rdx, 0xF4);
        self.asm.jcc(Cond::Be, four);
        // Fall through: 0xF5..0xFF is not a valid lead byte.
        self.asm.label(one);
        self.asm.mov_ri(Reg::Rax, 1);
        self.asm.ret();
        // 2-byte: 110xxxxx 10xxxxxx.
        self.asm.label(two);
        self.asm.movzx_rm8(Reg::Rdx, Mem::base(Reg::Rax, 1));
        self.asm.cmp_ri(Reg::Rdx, 0x80);
        self.asm.jcc(Cond::B, one); // includes the NUL terminator
        self.asm.cmp_ri(Reg::Rdx, 0xBF);
        self.asm.jcc(Cond::A, one);
        self.asm.mov_ri(Reg::Rax, 2);
        self.asm.ret();
        // 3-byte: 1110xxxx 10xxxxxx 10xxxxxx, rejecting overlong (E0) and
        // surrogates (ED).
        self.asm.label(three);
        self.asm.movzx_rm8(Reg::Rdx, Mem::base(Reg::Rax, 1));
        self.asm.cmp_ri(Reg::Rdx, 0x80);
        self.asm.jcc(Cond::B, one);
        self.asm.cmp_ri(Reg::Rdx, 0xBF);
        self.asm.jcc(Cond::A, one);
        self.asm.movzx_rm8(Reg::Rdx, Mem::base(Reg::Rax, 0));
        self.asm.cmp_ri(Reg::Rdx, 0xE0);
        self.asm.jcc(Cond::Ne, "__rt_utf8_seqlen_three_not_e0");
        self.asm.movzx_rm8(Reg::Rdx, Mem::base(Reg::Rax, 1));
        self.asm.cmp_ri(Reg::Rdx, 0xA0);
        self.asm.jcc(Cond::B, one);
        self.asm.jmp_label("__rt_utf8_seqlen_three_b1_ok");
        self.asm.label("__rt_utf8_seqlen_three_not_e0");
        self.asm.cmp_ri(Reg::Rdx, 0xED);
        self.asm.jcc(Cond::Ne, "__rt_utf8_seqlen_three_b1_ok");
        self.asm.movzx_rm8(Reg::Rdx, Mem::base(Reg::Rax, 1));
        self.asm.cmp_ri(Reg::Rdx, 0xA0);
        self.asm.jcc(Cond::Ae, one);
        self.asm.label("__rt_utf8_seqlen_three_b1_ok");
        self.asm.movzx_rm8(Reg::Rdx, Mem::base(Reg::Rax, 2));
        self.asm.cmp_ri(Reg::Rdx, 0x80);
        self.asm.jcc(Cond::B, one);
        self.asm.cmp_ri(Reg::Rdx, 0xBF);
        self.asm.jcc(Cond::A, one);
        self.asm.mov_ri(Reg::Rax, 3);
        self.asm.ret();
        // 4-byte: 11110xxx 10xxxxxx 10xxxxxx 10xxxxxx, rejecting overlong
        // (F0) and anything above U+10FFFF (F4).
        self.asm.label(four);
        self.asm.movzx_rm8(Reg::Rdx, Mem::base(Reg::Rax, 1));
        self.asm.cmp_ri(Reg::Rdx, 0x80);
        self.asm.jcc(Cond::B, one);
        self.asm.cmp_ri(Reg::Rdx, 0xBF);
        self.asm.jcc(Cond::A, one);
        self.asm.movzx_rm8(Reg::Rdx, Mem::base(Reg::Rax, 0));
        self.asm.cmp_ri(Reg::Rdx, 0xF0);
        self.asm.jcc(Cond::Ne, "__rt_utf8_seqlen_four_not_f0");
        self.asm.movzx_rm8(Reg::Rdx, Mem::base(Reg::Rax, 1));
        self.asm.cmp_ri(Reg::Rdx, 0x90);
        self.asm.jcc(Cond::B, one);
        self.asm.jmp_label("__rt_utf8_seqlen_four_b1_ok");
        self.asm.label("__rt_utf8_seqlen_four_not_f0");
        self.asm.cmp_ri(Reg::Rdx, 0xF4);
        self.asm.jcc(Cond::Ne, "__rt_utf8_seqlen_four_b1_ok");
        self.asm.movzx_rm8(Reg::Rdx, Mem::base(Reg::Rax, 1));
        self.asm.cmp_ri(Reg::Rdx, 0x90);
        self.asm.jcc(Cond::Ae, one);
        self.asm.label("__rt_utf8_seqlen_four_b1_ok");
        self.asm.movzx_rm8(Reg::Rdx, Mem::base(Reg::Rax, 2));
        self.asm.cmp_ri(Reg::Rdx, 0x80);
        self.asm.jcc(Cond::B, one);
        self.asm.cmp_ri(Reg::Rdx, 0xBF);
        self.asm.jcc(Cond::A, one);
        self.asm.movzx_rm8(Reg::Rdx, Mem::base(Reg::Rax, 3));
        self.asm.cmp_ri(Reg::Rdx, 0x80);
        self.asm.jcc(Cond::B, one);
        self.asm.cmp_ri(Reg::Rdx, 0xBF);
        self.asm.jcc(Cond::A, one);
        self.asm.mov_ri(Reg::Rax, 4);
        self.asm.ret();
        Ok(())
    }

    /// `__rt_strlen(rcx = text) -> rax = number of characters`.
    /// Characters are UTF-8 sequences as segmented by `__rt_utf8_seqlen`
    /// (each invalid byte counts as one character).
    /// Preserves RCX, R9, R10 and R11: callers keep live values there.
    pub(crate) fn emit_strlen(&mut self) -> Result<(), String> {
        self.ensure("__rt_utf8_seqlen")?;
        self.asm.label("__rt_strlen");
        self.asm.push_r(Reg::R9);
        self.asm.push_r(Reg::R10);
        self.asm.push_r(Reg::R11);
        self.asm.xor_rr(Reg::R10, Reg::R10); // byte index
        self.asm.xor_rr(Reg::R11, Reg::R11); // character count
        self.asm.label("__rt_strlen_loop");
        self.asm
            .movzx_rm8(Reg::Rdx, Mem::index(Reg::Rcx, Reg::R10, 1, 0));
        self.asm.test_rr(Reg::Rdx, Reg::Rdx);
        self.asm.jcc(Cond::E, "__rt_strlen_done");
        self.asm.inc_r(Reg::R11);
        self.asm.mov_rr(Reg::Rax, Reg::Rcx);
        self.asm.add_rr(Reg::Rax, Reg::R10);
        self.asm.call_label("__rt_utf8_seqlen");
        self.asm.add_rr(Reg::R10, Reg::Rax);
        self.asm.jmp_label("__rt_strlen_loop");
        self.asm.label("__rt_strlen_done");
        self.asm.mov_rr(Reg::Rax, Reg::R11);
        self.asm.pop_r(Reg::R11);
        self.asm.pop_r(Reg::R10);
        self.asm.pop_r(Reg::R9);
        self.asm.ret();
        Ok(())
    }

    /// `__rt_utf8_offset(rcx = text, rdx = char index) -> rax = byte offset`.
    /// A char index at or past the end yields the byte length of the text.
    pub(crate) fn emit_utf8_offset(&mut self) -> Result<(), String> {
        self.ensure("__rt_utf8_seqlen")?;
        self.asm.label("__rt_utf8_offset");
        self.asm.mov_rr(Reg::R10, Reg::Rdx); // target char index
        self.asm.xor_rr(Reg::R8, Reg::R8); // byte offset
        self.asm.xor_rr(Reg::R9, Reg::R9); // char index
        self.asm.label("__rt_utf8_offset_loop");
        self.asm.cmp_rr(Reg::R9, Reg::R10);
        self.asm.jcc(Cond::Ae, "__rt_utf8_offset_done");
        self.asm
            .movzx_rm8(Reg::R11, Mem::index(Reg::Rcx, Reg::R8, 1, 0));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::E, "__rt_utf8_offset_done");
        self.asm.mov_rr(Reg::Rax, Reg::Rcx);
        self.asm.add_rr(Reg::Rax, Reg::R8);
        self.asm.call_label("__rt_utf8_seqlen");
        self.asm.add_rr(Reg::R8, Reg::Rax);
        self.asm.inc_r(Reg::R9);
        self.asm.jmp_label("__rt_utf8_offset_loop");
        self.asm.label("__rt_utf8_offset_done");
        self.asm.mov_rr(Reg::Rax, Reg::R8);
        self.asm.ret();
        Ok(())
    }

    /// `__rt_text_index(rcx = text, rdx = char index) -> rax = code point`.
    /// The caller has already checked the index against `len(text)`. A
    /// character that is a single invalid byte yields that raw byte value
    /// (0..255), never U+FFFD, so `t[i]` round-trips every byte of the text.
    pub(crate) fn emit_text_index(&mut self) -> Result<(), String> {
        self.ensure("__rt_utf8_offset")?;
        self.ensure("__rt_utf8_seqlen")?;
        self.asm.label("__rt_text_index");
        self.prologue(64);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx);
        self.asm.call_label("__rt_utf8_offset");
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -8));
        self.asm.add_rr(Reg::R11, Reg::Rax); // pointer to the character
        self.asm.mov_rr(Reg::Rax, Reg::R11);
        self.asm.call_label("__rt_utf8_seqlen");
        self.asm.movzx_rm8(Reg::R10, Mem::base(Reg::R11, 0));
        self.asm.cmp_ri(Reg::Rax, 1);
        self.asm.jcc(Cond::E, "__rt_text_index_done");
        self.asm.cmp_ri(Reg::Rax, 2);
        self.asm.jcc(Cond::E, "__rt_text_index_two");
        self.asm.cmp_ri(Reg::Rax, 3);
        self.asm.jcc(Cond::E, "__rt_text_index_three");
        // 4-byte sequence: 11110xxx 10xxxxxx 10xxxxxx 10xxxxxx.
        self.asm.and_ri(Reg::R10, 0x07);
        self.asm.shl_ri(Reg::R10, 18);
        self.asm.movzx_rm8(Reg::R8, Mem::base(Reg::R11, 1));
        self.asm.and_ri(Reg::R8, 0x3F);
        self.asm.shl_ri(Reg::R8, 12);
        self.asm.or_rr(Reg::R10, Reg::R8);
        self.asm.movzx_rm8(Reg::R8, Mem::base(Reg::R11, 2));
        self.asm.and_ri(Reg::R8, 0x3F);
        self.asm.shl_ri(Reg::R8, 6);
        self.asm.or_rr(Reg::R10, Reg::R8);
        self.asm.movzx_rm8(Reg::R8, Mem::base(Reg::R11, 3));
        self.asm.and_ri(Reg::R8, 0x3F);
        self.asm.or_rr(Reg::R10, Reg::R8);
        self.asm.jmp_label("__rt_text_index_done");
        // 3-byte sequence: 1110xxxx 10xxxxxx 10xxxxxx.
        self.asm.label("__rt_text_index_three");
        self.asm.and_ri(Reg::R10, 0x0F);
        self.asm.shl_ri(Reg::R10, 12);
        self.asm.movzx_rm8(Reg::R8, Mem::base(Reg::R11, 1));
        self.asm.and_ri(Reg::R8, 0x3F);
        self.asm.shl_ri(Reg::R8, 6);
        self.asm.or_rr(Reg::R10, Reg::R8);
        self.asm.movzx_rm8(Reg::R8, Mem::base(Reg::R11, 2));
        self.asm.and_ri(Reg::R8, 0x3F);
        self.asm.or_rr(Reg::R10, Reg::R8);
        self.asm.jmp_label("__rt_text_index_done");
        // 2-byte sequence: 110xxxxx 10xxxxxx.
        self.asm.label("__rt_text_index_two");
        self.asm.and_ri(Reg::R10, 0x1F);
        self.asm.shl_ri(Reg::R10, 6);
        self.asm.movzx_rm8(Reg::R8, Mem::base(Reg::R11, 1));
        self.asm.and_ri(Reg::R8, 0x3F);
        self.asm.or_rr(Reg::R10, Reg::R8);
        self.asm.label("__rt_text_index_done");
        self.asm.mov_rr(Reg::Rax, Reg::R10);
        self.epilogue();
        Ok(())
    }

    /// `__rt_utf8_sub(rcx = text, rdx = start char, r8 = char count) -> rax`.
    /// Clamps the range to the text and returns a new UTF-8 string.
    pub(crate) fn emit_utf8_sub(&mut self) -> Result<(), String> {
        self.ensure("__rt_alloc")?;
        self.ensure("__rt_strlen")?;
        self.ensure("__rt_utf8_offset")?;
        self.asm.label("__rt_utf8_sub");
        self.prologue(128);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx); // text
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdx); // start
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::R8); // count
        self.asm.call_label("__rt_strlen"); // RAX = total chars
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::Rax);
        // Clamp start to [0, total].
        self.asm.mov_rm(Reg::R9, Mem::base(Reg::Rbp, -16));
        self.asm.test_rr(Reg::R9, Reg::R9);
        self.asm.jcc(Cond::Ge, "__rt_utf8_sub_start_ok");
        self.asm.xor_rr(Reg::R9, Reg::R9);
        self.asm.label("__rt_utf8_sub_start_ok");
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -32));
        self.asm.cmp_rr(Reg::R9, Reg::R11);
        self.asm.jcc(Cond::Be, "__rt_utf8_sub_start_clamped");
        self.asm.mov_rr(Reg::R9, Reg::R11);
        self.asm.label("__rt_utf8_sub_start_clamped");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -40), Reg::R9);
        // Clamp count to [0, total - start].
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -24));
        self.asm.test_rr(Reg::R10, Reg::R10);
        self.asm.jcc(Cond::Ge, "__rt_utf8_sub_count_ok");
        self.asm.xor_rr(Reg::R10, Reg::R10);
        self.asm.label("__rt_utf8_sub_count_ok");
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -32));
        self.asm.sub_rr(Reg::R11, Reg::R9);
        self.asm.cmp_rr(Reg::R10, Reg::R11);
        self.asm.jcc(Cond::Be, "__rt_utf8_sub_count_clamped");
        self.asm.mov_rr(Reg::R10, Reg::R11);
        self.asm.label("__rt_utf8_sub_count_clamped");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -48), Reg::R10);
        // Byte offset of start.
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -40));
        self.asm.call_label("__rt_utf8_offset");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -56), Reg::Rax);
        // Byte offset of end (start + count).
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -40));
        self.asm.mov_rm(Reg::R9, Mem::base(Reg::Rbp, -48));
        self.asm.add_rr(Reg::Rdx, Reg::R9);
        self.asm.call_label("__rt_utf8_offset");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -64), Reg::Rax);
        self.asm.mov_rm(Reg::R9, Mem::base(Reg::Rbp, -56));
        self.asm.sub_rr(Reg::Rax, Reg::R9);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -72), Reg::Rax); // byte len
        self.asm.add_ri(Reg::Rax, 1);
        self.asm.call_label("__rt_alloc");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -80), Reg::Rax); // dst
        self.asm.xor_rr(Reg::R10, Reg::R10); // i
        self.asm.label("__rt_utf8_sub_copy");
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -72));
        self.asm.cmp_rr(Reg::R10, Reg::R11);
        self.asm.jcc(Cond::Ae, "__rt_utf8_sub_copy_done");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.mov_rm(Reg::R9, Mem::base(Reg::Rbp, -56));
        self.asm.add_rr(Reg::R9, Reg::R10);
        self.asm.movzx_rm8(Reg::R8, Mem::index(Reg::Rcx, Reg::R9, 1, 0));
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -80));
        self.asm.mov_mr_byte(Mem::index(Reg::Rcx, Reg::R10, 1, 0), Reg::R8);
        self.asm.inc_r(Reg::R10);
        self.asm.jmp_label("__rt_utf8_sub_copy");
        self.asm.label("__rt_utf8_sub_copy_done");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -80));
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -72));
        self.asm.mov_mem8_imm(Mem::index(Reg::Rcx, Reg::R11, 1, 0), 0);
        self.asm.mov_rr(Reg::Rax, Reg::Rcx);
        self.epilogue();
        Ok(())
    }

    /// Bump allocator for immutable runtime texts. Input: RAX = bytes.
    /// Output: RAX = pointer. Traps with exit code 73 when the arena is full.
    /// Leaf routine: preserves every register except RAX/RCX/RDX.
    pub(crate) fn emit_alloc(&mut self) -> Result<(), String> {
        let arena_size = if self.target == Target::UefiX64 {
            UEFI_TEXT_ARENA_SIZE
        } else {
            TEXT_ARENA_SIZE
        };
        self.add_bss("__rt_arena", arena_size, 16)?;
        self.add_bss("__rt_arena_off", 8, 8)?;
        self.ensure("__rt_trap")?;
        let ok = "__rt_alloc_ok";
        self.asm.label("__rt_alloc");
        self.asm.add_ri(Reg::Rax, 7);
        self.asm.jcc(Cond::B, "__rt_alloc_overflow");
        self.asm.and_ri(Reg::Rax, -8);
        self.asm.mov_rm(Reg::Rcx, Mem::rip("__rt_arena_off"));
        self.asm.mov_rr(Reg::Rdx, Reg::Rcx);
        self.asm.add_rr(Reg::Rdx, Reg::Rax);
        self.asm.cmp_ri(Reg::Rdx, arena_size as i64);
        self.asm.jcc(Cond::Be, ok);
        self.asm.mov_ri(Reg::Rcx, trap_code(TrapKind::Arena));
        self.asm
            .lea(Reg::Rdx, Mem::rip(trap_message(TrapKind::Arena)));
        // Keep RSP 16-byte aligned at the call even though this leaf was
        // entered with an 8-mod-16 stack (return address pushed).
        self.asm.sub_rsp(8);
        self.asm.call_label("__rt_trap");
        self.asm.ud2();
        self.asm.label("__rt_alloc_overflow");
        self.asm.mov_ri(Reg::Rcx, trap_code(TrapKind::Arena));
        self.asm
            .lea(Reg::Rdx, Mem::rip(trap_message(TrapKind::Arena)));
        self.asm.sub_rsp(8);
        self.asm.call_label("__rt_trap");
        self.asm.ud2();
        self.asm.label(ok);
        self.asm.mov_mr(Mem::rip("__rt_arena_off"), Reg::Rdx);
        self.asm.lea(Reg::Rax, Mem::rip("__rt_arena"));
        self.asm.add_rr(Reg::Rax, Reg::Rcx);
        self.asm.ret();
        Ok(())
    }

    /// `concat(left: text, right: text) -> text` (also used by `left + right`).
    pub(crate) fn emit_concat(&mut self, label: &str) -> Result<(), String> {
        self.ensure("__rt_alloc")?;
        let l_len1 = format!("{label}_len1");
        let l_len1_done = format!("{label}_len1_done");
        let l_len2 = format!("{label}_len2");
        let l_len2_done = format!("{label}_len2_done");
        let l_copy1 = format!("{label}_copy1");
        let l_copy1_done = format!("{label}_copy1_done");
        let l_copy2 = format!("{label}_copy2");
        let l_copy2_done = format!("{label}_copy2_done");
        self.asm.label(label);
        self.prologue(96);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx); // left
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdx); // right
                                                             // length of left
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.xor_rr(Reg::Rax, Reg::Rax);
        self.asm.label(&l_len1);
        self.asm
            .movzx_rm8(Reg::R11, Mem::index(Reg::Rcx, Reg::Rax, 1, 0));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::E, &l_len1_done);
        self.asm.inc_r(Reg::Rax);
        self.asm.jmp_label(&l_len1);
        self.asm.label(&l_len1_done);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::Rax);
        // length of right
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -16));
        self.asm.xor_rr(Reg::Rax, Reg::Rax);
        self.asm.label(&l_len2);
        self.asm
            .movzx_rm8(Reg::R11, Mem::index(Reg::Rcx, Reg::Rax, 1, 0));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::E, &l_len2_done);
        self.asm.inc_r(Reg::Rax);
        self.asm.jmp_label(&l_len2);
        self.asm.label(&l_len2_done);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::Rax);
        // allocate len1 + len2 + 1
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -24));
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -32));
        self.asm.add_rr(Reg::Rax, Reg::R10);
        self.asm.add_ri(Reg::Rax, 1);
        self.asm.call_label("__rt_alloc");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -40), Reg::Rax); // dst
                                                             // copy left
        self.asm.mov_rr(Reg::R8, Reg::Rax);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.mov_rm(Reg::R9, Mem::base(Reg::Rbp, -24));
        self.asm.xor_rr(Reg::Rax, Reg::Rax);
        self.asm.label(&l_copy1);
        self.asm.cmp_rr(Reg::Rax, Reg::R9);
        self.asm.jcc(Cond::Ae, &l_copy1_done);
        self.asm
            .movzx_rm8(Reg::R11, Mem::index(Reg::Rcx, Reg::Rax, 1, 0));
        self.asm
            .mov_mr_byte(Mem::index(Reg::R8, Reg::Rax, 1, 0), Reg::R11);
        self.asm.inc_r(Reg::Rax);
        self.asm.jmp_label(&l_copy1);
        self.asm.label(&l_copy1_done);
        // copy right starting at dst + len1
        self.asm.mov_rm(Reg::R8, Mem::base(Reg::Rbp, -40));
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -24));
        self.asm.add_rr(Reg::R8, Reg::R10);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -16));
        self.asm.mov_rm(Reg::R9, Mem::base(Reg::Rbp, -32));
        self.asm.xor_rr(Reg::Rax, Reg::Rax);
        self.asm.label(&l_copy2);
        self.asm.cmp_rr(Reg::Rax, Reg::R9);
        self.asm.jcc(Cond::Ae, &l_copy2_done);
        self.asm
            .movzx_rm8(Reg::R11, Mem::index(Reg::Rcx, Reg::Rax, 1, 0));
        self.asm
            .mov_mr_byte(Mem::index(Reg::R8, Reg::Rax, 1, 0), Reg::R11);
        self.asm.inc_r(Reg::Rax);
        self.asm.jmp_label(&l_copy2);
        self.asm.label(&l_copy2_done);
        // NUL terminator at dst[len1 + len2]
        self.asm.mov_rm(Reg::R8, Mem::base(Reg::Rbp, -40));
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -24));
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -32));
        self.asm.add_rr(Reg::R10, Reg::R11);
        self.asm
            .mov_mem8_imm(Mem::index(Reg::R8, Reg::R10, 1, 0), 0);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -40));
        self.epilogue();
        Ok(())
    }

    /// `to_string(value: integer) -> text`.
    pub(crate) fn emit_to_string(&mut self, label: &str) -> Result<(), String> {
        self.ensure("__rt_alloc")?;
        self.ensure("__rt_i64_to_str")?;
        self.asm.label(label);
        self.prologue(64);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx);
        self.asm.mov_ri(Reg::Rax, 24);
        self.asm.call_label("__rt_alloc");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rax);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -16));
        self.asm.call_label("__rt_i64_to_str");
        self.epilogue();
        Ok(())
    }

    pub(crate) fn emit_starts_with(&mut self, label: &str) -> Result<(), String> {
        let loop_l = format!("{label}_loop");
        let yes = format!("{label}_yes");
        let no = format!("{label}_no");
        self.asm.label(label);
        self.asm.xor_rr(Reg::R8, Reg::R8);
        self.asm.label(&loop_l);
        self.asm
            .movzx_rm8(Reg::R9, Mem::index(Reg::Rdx, Reg::R8, 1, 0));
        self.asm.test_rr(Reg::R9, Reg::R9);
        self.asm.jcc(Cond::E, &yes);
        self.asm
            .movzx_rm8(Reg::R10, Mem::index(Reg::Rcx, Reg::R8, 1, 0));
        self.asm.cmp_rr(Reg::R10, Reg::R9);
        self.asm.jcc(Cond::Ne, &no);
        self.asm.inc_r(Reg::R8);
        self.asm.jmp_label(&loop_l);
        self.asm.label(&yes);
        self.asm.mov_ri(Reg::Rax, 1);
        self.asm.ret();
        self.asm.label(&no);
        self.asm.xor_eax_eax();
        self.asm.ret();
        Ok(())
    }

    pub(crate) fn emit_ends_with(&mut self, label: &str) -> Result<(), String> {
        let l1 = format!("{label}_l1");
        let l1_done = format!("{label}_l1_done");
        let l2 = format!("{label}_l2");
        let l2_done = format!("{label}_l2_done");
        let cmp_l = format!("{label}_cmp");
        let yes = format!("{label}_yes");
        let no = format!("{label}_no");
        self.asm.label(label);
        // len(text) in RAX
        self.asm.xor_rr(Reg::Rax, Reg::Rax);
        self.asm.label(&l1);
        self.asm
            .movzx_rm8(Reg::R8, Mem::index(Reg::Rcx, Reg::Rax, 1, 0));
        self.asm.test_rr(Reg::R8, Reg::R8);
        self.asm.jcc(Cond::E, &l1_done);
        self.asm.inc_r(Reg::Rax);
        self.asm.jmp_label(&l1);
        self.asm.label(&l1_done);
        // len(suffix) in R9
        self.asm.xor_rr(Reg::R9, Reg::R9);
        self.asm.label(&l2);
        self.asm
            .movzx_rm8(Reg::R8, Mem::index(Reg::Rdx, Reg::R9, 1, 0));
        self.asm.test_rr(Reg::R8, Reg::R8);
        self.asm.jcc(Cond::E, &l2_done);
        self.asm.inc_r(Reg::R9);
        self.asm.jmp_label(&l2);
        self.asm.label(&l2_done);
        self.asm.cmp_rr(Reg::Rax, Reg::R9);
        self.asm.jcc(Cond::B, &no); // len(text) < len(suffix)
        self.asm.sub_rr(Reg::Rax, Reg::R9); // start offset
        self.asm.add_rr(Reg::Rcx, Reg::Rax); // base of suffix window
        self.asm.xor_rr(Reg::R10, Reg::R10);
        self.asm.label(&cmp_l);
        self.asm.cmp_rr(Reg::R10, Reg::R9);
        self.asm.jcc(Cond::Ae, &yes);
        self.asm
            .movzx_rm8(Reg::R8, Mem::index(Reg::Rcx, Reg::R10, 1, 0));
        self.asm
            .movzx_rm8(Reg::R11, Mem::index(Reg::Rdx, Reg::R10, 1, 0));
        self.asm.cmp_rr(Reg::R8, Reg::R11);
        self.asm.jcc(Cond::Ne, &no);
        self.asm.inc_r(Reg::R10);
        self.asm.jmp_label(&cmp_l);
        self.asm.label(&yes);
        self.asm.mov_ri(Reg::Rax, 1);
        self.asm.ret();
        self.asm.label(&no);
        self.asm.xor_eax_eax();
        self.asm.ret();
        Ok(())
    }

    /// `index_of(haystack, needle) -> integer`, -1 when not found.
    pub(crate) fn emit_index_of_helper(&mut self) -> Result<(), String> {
        self.ensure("__rt_utf8_seqlen")?;
        self.asm.label("__rt_index_of");
        let empty = "__rt_index_of_zero";
        let outer = "__rt_index_of_outer";
        let inner = "__rt_index_of_inner";
        let next = "__rt_index_of_next";
        let found = "__rt_index_of_found";
        let notfound = "__rt_index_of_notfound";
        // Empty needle is always found at 0.
        self.asm.movzx_rm8(Reg::R11, Mem::base(Reg::Rdx, 0));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::E, empty);
        self.asm.xor_rr(Reg::R8, Reg::R8); // i
        self.asm.label(outer);
        self.asm
            .movzx_rm8(Reg::R10, Mem::index(Reg::Rcx, Reg::R8, 1, 0));
        self.asm.test_rr(Reg::R10, Reg::R10);
        self.asm.jcc(Cond::E, notfound);
        self.asm.xor_rr(Reg::R9, Reg::R9); // j
        self.asm.label(inner);
        self.asm
            .movzx_rm8(Reg::R11, Mem::index(Reg::Rdx, Reg::R9, 1, 0));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::E, found);
        self.asm.mov_rr(Reg::Rax, Reg::R8);
        self.asm.add_rr(Reg::Rax, Reg::R9);
        self.asm
            .movzx_rm8(Reg::R10, Mem::index(Reg::Rcx, Reg::Rax, 1, 0));
        self.asm.cmp_rr(Reg::R10, Reg::R11);
        self.asm.jcc(Cond::Ne, next);
        self.asm.inc_r(Reg::R9);
        self.asm.jmp_label(inner);
        self.asm.label(next);
        self.asm.inc_r(Reg::R8);
        self.asm.jmp_label(outer);
        self.asm.label(found);
        // Convert the found byte offset (R8) to a character index using the
        // same UTF-8 segmentation as strlen/utf8_offset.
        self.asm.xor_rr(Reg::R10, Reg::R10); // char count
        self.asm.xor_rr(Reg::R9, Reg::R9); // byte index
        let count_loop = "__rt_index_of_count";
        let count_done = "__rt_index_of_count_done";
        self.asm.label(count_loop);
        self.asm.cmp_rr(Reg::R9, Reg::R8);
        self.asm.jcc(Cond::Ae, count_done);
        self.asm.mov_rr(Reg::Rax, Reg::Rcx);
        self.asm.add_rr(Reg::Rax, Reg::R9);
        self.asm.call_label("__rt_utf8_seqlen");
        self.asm.add_rr(Reg::R9, Reg::Rax);
        self.asm.inc_r(Reg::R10);
        self.asm.jmp_label(count_loop);
        self.asm.label(count_done);
        self.asm.mov_rr(Reg::Rax, Reg::R10);
        self.asm.ret();
        self.asm.label(empty);
        self.asm.xor_eax_eax();
        self.asm.ret();
        self.asm.label(notfound);
        self.asm.mov_ri(Reg::Rax, -1);
        self.asm.ret();
        Ok(())
    }

    pub(crate) fn emit_index_of(&mut self, label: &str) -> Result<(), String> {
        self.ensure("__rt_index_of")?;
        self.asm.label(label);
        self.asm.jmp_label("__rt_index_of");
        Ok(())
    }

    pub(crate) fn emit_contains(&mut self, label: &str) -> Result<(), String> {
        self.ensure("__rt_index_of")?;
        let no = format!("{label}_no");
        let done = format!("{label}_done");
        self.asm.label(label);
        self.asm.call_label("__rt_index_of");
        self.asm.cmp_ri(Reg::Rax, 0);
        self.asm.jcc(Cond::L, &no);
        self.asm.mov_ri(Reg::Rax, 1);
        self.asm.jmp_label(&done);
        self.asm.label(&no);
        self.asm.xor_eax_eax();
        self.asm.label(&done);
        self.asm.ret();
        Ok(())
    }

    pub(crate) fn emit_streq(&mut self) -> Result<(), String> {
        self.asm.label("__rt_streq");
        self.asm.xor_eax_eax();
        self.asm.label("__rt_streq_loop");
        self.asm
            .movzx_rm8(Reg::R10, Mem::index(Reg::Rcx, Reg::Rax, 1, 0));
        self.asm
            .movzx_rm8(Reg::R11, Mem::index(Reg::Rdx, Reg::Rax, 1, 0));
        self.asm.cmp_rr(Reg::R10, Reg::R11);
        self.asm.jcc(Cond::Ne, "__rt_streq_no");
        self.asm.test_rr(Reg::R10, Reg::R10);
        self.asm.jcc(Cond::E, "__rt_streq_yes");
        self.asm.inc_r(Reg::Rax);
        self.asm.jmp_label("__rt_streq_loop");
        self.asm.label("__rt_streq_no");
        self.asm.xor_eax_eax();
        self.asm.ret();
        self.asm.label("__rt_streq_yes");
        self.asm.mov_ri(Reg::Rax, 1);
        self.asm.ret();
        Ok(())
    }

    pub(crate) fn emit_memzero(&mut self) -> Result<(), String> {
        self.asm.label("__rt_memzero");
        self.asm.test_rr(Reg::Rdx, Reg::Rdx);
        self.asm.jcc(Cond::Le, "__rt_memzero_done");
        self.asm.xor_eax_eax();
        self.asm.label("__rt_memzero_loop");
        self.asm.cmp_rr(Reg::Rax, Reg::Rdx);
        self.asm.jcc(Cond::Ae, "__rt_memzero_done");
        self.asm
            .mov_mem8_imm(Mem::index(Reg::Rcx, Reg::Rax, 1, 0), 0);
        self.asm.inc_r(Reg::Rax);
        self.asm.jmp_label("__rt_memzero_loop");
        self.asm.label("__rt_memzero_done");
        self.asm.ret();
        Ok(())
    }

    pub(crate) fn emit_memcpy(&mut self) -> Result<(), String> {
        self.asm.label("__rt_memcpy");
        self.asm.test_rr(Reg::R8, Reg::R8);
        self.asm.jcc(Cond::Le, "__rt_memcpy_done");
        self.asm.xor_eax_eax();
        self.asm.label("__rt_memcpy_loop");
        self.asm.cmp_rr(Reg::Rax, Reg::R8);
        self.asm.jcc(Cond::Ae, "__rt_memcpy_done");
        self.asm
            .movzx_rm8(Reg::R9, Mem::index(Reg::Rdx, Reg::Rax, 1, 0));
        self.asm
            .mov_mr_byte(Mem::index(Reg::Rcx, Reg::Rax, 1, 0), Reg::R9);
        self.asm.inc_r(Reg::Rax);
        self.asm.jmp_label("__rt_memcpy_loop");
        self.asm.label("__rt_memcpy_done");
        self.asm.ret();
        Ok(())
    }

    pub(crate) fn emit_i64_to_str(&mut self) -> Result<(), String> {
        self.asm.label("__rt_i64_to_str");
        self.asm.mov_rr(Reg::R11, Reg::Rdx);
        self.asm.add_ri(Reg::R11, 20);
        self.asm.mov_mem8_imm(Mem::base(Reg::R11, 0), 0);
        self.asm.xor_rr(Reg::R8, Reg::R8);
        self.asm.test_rr(Reg::Rcx, Reg::Rcx);
        self.asm.jcc(Cond::Ge, "__rt_i64_pos");
        self.asm.mov_ri(Reg::R8, 1);
        self.asm.neg_r(Reg::Rcx);
        self.asm.label("__rt_i64_pos");
        self.asm.mov_ri(Reg::R10, 10);
        self.asm.label("__rt_i64_loop");
        self.asm.mov_rr(Reg::Rax, Reg::Rcx);
        self.asm.xor_rr(Reg::Rdx, Reg::Rdx);
        self.asm.div_r(Reg::R10);
        self.asm.add_ri(Reg::Rdx, 48);
        self.asm.dec_r(Reg::R11);
        self.asm.mov_mr_byte(Mem::base(Reg::R11, 0), Reg::Rdx);
        self.asm.mov_rr(Reg::Rcx, Reg::Rax);
        self.asm.test_rr(Reg::Rcx, Reg::Rcx);
        self.asm.jcc(Cond::Ne, "__rt_i64_loop");
        self.asm.test_rr(Reg::R8, Reg::R8);
        self.asm.jcc(Cond::E, "__rt_i64_done");
        self.asm.dec_r(Reg::R11);
        self.asm.mov_mem8_imm(Mem::base(Reg::R11, 0), 45);
        self.asm.label("__rt_i64_done");
        self.asm.mov_rr(Reg::Rax, Reg::R11);
        self.asm.ret();
        Ok(())
    }


    /// Big-integer helpers for exact decimal rounding in `__rt_f64_to_str`.
    /// Buffers live in the caller's 1024-byte frame: P at rbp-408, Q at
    /// rbp-600, S at rbp-792, 24 limbs of 64 bits each (little-endian).
    /// Every helper only clobbers RAX, RCX, RDX, R8 and R9; the pointer
    /// arguments R10 (and R11 for the two-operand helpers) are preserved.
    fn emit_f64_bigint_helpers(&mut self) {
        const LIMBS: i64 = 24;
        // R10 = pointer: clear 24 limbs.
        self.asm.label("__rt_f64_big_clear");
        self.asm.xor_eax_eax();
        self.asm.xor_rr(Reg::R9, Reg::R9);
        self.asm.label("__rt_f64_big_clear_loop");
        self.asm.cmp_ri(Reg::R9, LIMBS);
        self.asm.jcc(Cond::Ae, "__rt_f64_big_clear_done");
        self.asm.mov_mr(Mem::index(Reg::R10, Reg::R9, 8, 0), Reg::Rax);
        self.asm.inc_r(Reg::R9);
        self.asm.jmp_label("__rt_f64_big_clear_loop");
        self.asm.label("__rt_f64_big_clear_done");
        self.asm.ret();

        // R10 = pointer, R11 = shift in bits (0..1535).
        self.asm.label("__rt_f64_big_shl");
        self.asm.mov_rr(Reg::R8, Reg::R11);
        self.asm.shr_ri(Reg::R8, 6); // whole limbs
        self.asm.test_rr(Reg::R8, Reg::R8);
        self.asm.jcc(Cond::E, "__rt_f64_big_shl_bits");
        self.asm.mov_ri(Reg::R9, LIMBS - 1);
        self.asm.label("__rt_f64_big_shl_wloop");
        self.asm.cmp_rr(Reg::R9, Reg::R8);
        self.asm.jcc(Cond::B, "__rt_f64_big_shl_wzero");
        self.asm.mov_rr(Reg::Rax, Reg::R9);
        self.asm.sub_rr(Reg::Rax, Reg::R8);
        self.asm.mov_rm(Reg::Rdx, Mem::index(Reg::R10, Reg::Rax, 8, 0));
        self.asm.mov_mr(Mem::index(Reg::R10, Reg::R9, 8, 0), Reg::Rdx);
        self.asm.dec_r(Reg::R9);
        self.asm.jmp_label("__rt_f64_big_shl_wloop");
        self.asm.label("__rt_f64_big_shl_wzero");
        self.asm.xor_rr(Reg::R9, Reg::R9);
        self.asm.label("__rt_f64_big_shl_zloop");
        self.asm.cmp_rr(Reg::R9, Reg::R8);
        self.asm.jcc(Cond::Ae, "__rt_f64_big_shl_bits");
        self.asm.mov_mem64_imm(Mem::index(Reg::R10, Reg::R9, 8, 0), 0);
        self.asm.inc_r(Reg::R9);
        self.asm.jmp_label("__rt_f64_big_shl_zloop");
        self.asm.label("__rt_f64_big_shl_bits");
        self.asm.mov_rr(Reg::Rcx, Reg::R11);
        self.asm.and_ri(Reg::Rcx, 63);
        self.asm.test_rr(Reg::Rcx, Reg::Rcx);
        self.asm.jcc(Cond::E, "__rt_f64_big_shl_done");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -216), Reg::Rcx);
        self.asm.xor_rr(Reg::R9, Reg::R9); // carry bits
        self.asm.xor_rr(Reg::R8, Reg::R8); // limb index
        self.asm.label("__rt_f64_big_shl_bloop");
        self.asm.mov_rm(Reg::Rax, Mem::index(Reg::R10, Reg::R8, 8, 0));
        self.asm.mov_rr(Reg::Rdx, Reg::Rax);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -216));
        self.asm.shl_cl(Reg::Rax);
        self.asm.or_rr(Reg::Rax, Reg::R9);
        self.asm.mov_mr(Mem::index(Reg::R10, Reg::R8, 8, 0), Reg::Rax);
        self.asm.mov_ri(Reg::Rcx, 64);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -216));
        self.asm.sub_rr(Reg::Rcx, Reg::Rax);
        self.asm.mov_rr(Reg::Rax, Reg::Rdx);
        self.asm.shr_cl(Reg::Rax);
        self.asm.mov_rr(Reg::R9, Reg::Rax);
        self.asm.inc_r(Reg::R8);
        self.asm.cmp_ri(Reg::R8, LIMBS);
        self.asm.jcc(Cond::B, "__rt_f64_big_shl_bloop");
        self.asm.label("__rt_f64_big_shl_done");
        self.asm.ret();

        // R10 = pointer: multiply by 5 in place.
        self.asm.label("__rt_f64_big_mul5");
        self.asm.xor_rr(Reg::R8, Reg::R8); // carry
        self.asm.xor_rr(Reg::R9, Reg::R9); // limb index
        self.asm.mov_ri(Reg::R11, 5);
        self.asm.label("__rt_f64_big_mul5_loop");
        self.asm.cmp_ri(Reg::R9, LIMBS);
        self.asm.jcc(Cond::Ae, "__rt_f64_big_mul5_done");
        self.asm.mov_rm(Reg::Rax, Mem::index(Reg::R10, Reg::R9, 8, 0));
        self.asm.mul_rdx_rax_r(Reg::R11);
        self.asm.add_rr(Reg::Rax, Reg::R8);
        self.asm.jcc(Cond::B, "__rt_f64_big_mul5_carry");
        self.asm.jmp_label("__rt_f64_big_mul5_store");
        self.asm.label("__rt_f64_big_mul5_carry");
        self.asm.inc_r(Reg::Rdx);
        self.asm.label("__rt_f64_big_mul5_store");
        self.asm.mov_mr(Mem::index(Reg::R10, Reg::R9, 8, 0), Reg::Rax);
        self.asm.mov_rr(Reg::R8, Reg::Rdx);
        self.asm.inc_r(Reg::R9);
        self.asm.jmp_label("__rt_f64_big_mul5_loop");
        self.asm.label("__rt_f64_big_mul5_done");
        self.asm.ret();

        // Compare A (R10) with B (R11): RAX = 1, 0 or -1.
        self.asm.label("__rt_f64_big_cmp");
        self.asm.mov_ri(Reg::R8, LIMBS - 1);
        self.asm.label("__rt_f64_big_cmp_loop");
        self.asm.mov_rm(Reg::Rax, Mem::index(Reg::R10, Reg::R8, 8, 0));
        self.asm.mov_rm(Reg::Rdx, Mem::index(Reg::R11, Reg::R8, 8, 0));
        self.asm.cmp_rr(Reg::Rax, Reg::Rdx);
        self.asm.jcc(Cond::A, "__rt_f64_big_cmp_gt");
        self.asm.jcc(Cond::B, "__rt_f64_big_cmp_lt");
        self.asm.test_rr(Reg::R8, Reg::R8);
        self.asm.jcc(Cond::E, "__rt_f64_big_cmp_eq");
        self.asm.dec_r(Reg::R8);
        self.asm.jmp_label("__rt_f64_big_cmp_loop");
        self.asm.label("__rt_f64_big_cmp_gt");
        self.asm.mov_ri(Reg::Rax, 1);
        self.asm.ret();
        self.asm.label("__rt_f64_big_cmp_lt");
        self.asm.mov_ri(Reg::Rax, -1);
        self.asm.ret();
        self.asm.label("__rt_f64_big_cmp_eq");
        self.asm.xor_eax_eax();
        self.asm.ret();

        // A (R10) -= B (R11), assuming A >= B.
        self.asm.label("__rt_f64_big_sub");
        self.asm.xor_rr(Reg::R9, Reg::R9); // borrow
        self.asm.xor_rr(Reg::R8, Reg::R8); // limb index
        self.asm.label("__rt_f64_big_sub_loop");
        self.asm.cmp_ri(Reg::R8, LIMBS);
        self.asm.jcc(Cond::Ae, "__rt_f64_big_sub_done");
        self.asm.mov_rm(Reg::Rax, Mem::index(Reg::R10, Reg::R8, 8, 0));
        self.asm.mov_rm(Reg::Rdx, Mem::index(Reg::R11, Reg::R8, 8, 0));
        self.asm.sub_rr(Reg::Rax, Reg::Rdx);
        self.asm.jcc(Cond::B, "__rt_f64_big_sub_b1");
        self.asm.sub_rr(Reg::Rax, Reg::R9);
        self.asm.jcc(Cond::B, "__rt_f64_big_sub_set1");
        self.asm.xor_rr(Reg::R9, Reg::R9);
        self.asm.jmp_label("__rt_f64_big_sub_store");
        self.asm.label("__rt_f64_big_sub_b1");
        self.asm.sub_rr(Reg::Rax, Reg::R9);
        self.asm.mov_ri(Reg::R9, 1);
        self.asm.jmp_label("__rt_f64_big_sub_store");
        self.asm.label("__rt_f64_big_sub_set1");
        self.asm.mov_ri(Reg::R9, 1);
        self.asm.label("__rt_f64_big_sub_store");
        self.asm.mov_mr(Mem::index(Reg::R10, Reg::R8, 8, 0), Reg::Rax);
        self.asm.inc_r(Reg::R8);
        self.asm.jmp_label("__rt_f64_big_sub_loop");
        self.asm.label("__rt_f64_big_sub_done");
        self.asm.ret();

        // R10 = pointer: shift right by one bit.
        self.asm.label("__rt_f64_big_shr1");
        self.asm.mov_ri(Reg::R8, LIMBS - 1);
        self.asm.xor_rr(Reg::R9, Reg::R9); // bit coming from the higher limb
        self.asm.label("__rt_f64_big_shr1_loop");
        self.asm.mov_rm(Reg::Rax, Mem::index(Reg::R10, Reg::R8, 8, 0));
        self.asm.mov_rr(Reg::Rdx, Reg::Rax);
        self.asm.and_ri(Reg::Rdx, 1);
        self.asm.shr_ri(Reg::Rax, 1);
        self.asm.shl_ri(Reg::R9, 63);
        self.asm.or_rr(Reg::Rax, Reg::R9);
        self.asm.mov_mr(Mem::index(Reg::R10, Reg::R8, 8, 0), Reg::Rax);
        self.asm.mov_rr(Reg::R9, Reg::Rdx);
        self.asm.test_rr(Reg::R8, Reg::R8);
        self.asm.jcc(Cond::E, "__rt_f64_big_shr1_done");
        self.asm.dec_r(Reg::R8);
        self.asm.jmp_label("__rt_f64_big_shr1_loop");
        self.asm.label("__rt_f64_big_shr1_done");
        self.asm.ret();

        // R10 = pointer: RAX = number of significant bits.
        self.asm.label("__rt_f64_big_bitlen");
        self.asm.mov_ri(Reg::R8, LIMBS - 1);
        self.asm.label("__rt_f64_big_bitlen_loop");
        self.asm.mov_rm(Reg::Rax, Mem::index(Reg::R10, Reg::R8, 8, 0));
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::Ne, "__rt_f64_big_bitlen_found");
        self.asm.test_rr(Reg::R8, Reg::R8);
        self.asm.jcc(Cond::E, "__rt_f64_big_bitlen_zero");
        self.asm.dec_r(Reg::R8);
        self.asm.jmp_label("__rt_f64_big_bitlen_loop");
        self.asm.label("__rt_f64_big_bitlen_zero");
        self.asm.xor_eax_eax();
        self.asm.ret();
        self.asm.label("__rt_f64_big_bitlen_found");
        self.asm.mov_rr(Reg::R9, Reg::R8);
        self.asm.shl_ri(Reg::R9, 6);
        self.asm.xor_rr(Reg::Rcx, Reg::Rcx);
        self.asm.label("__rt_f64_big_bitlen_bits");
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, "__rt_f64_big_bitlen_bits_done");
        self.asm.shr_ri(Reg::Rax, 1);
        self.asm.inc_r(Reg::Rcx);
        self.asm.jmp_label("__rt_f64_big_bitlen_bits");
        self.asm.label("__rt_f64_big_bitlen_bits_done");
        self.asm.mov_rr(Reg::Rax, Reg::R9);
        self.asm.add_rr(Reg::Rax, Reg::Rcx);
        self.asm.ret();
    }

    /// `__rt_f64_to_str`: RCX = IEEE-754 bits of a double, returns RAX =
    /// NUL-terminated decimal text allocated from the text arena. Formats
    /// finite values with up to six fractional digits and prints NaN and
    /// infinities explicitly.
    pub(crate) fn emit_f64_to_str(&mut self) -> Result<(), String> {
        self.ensure("__rt_alloc")?;
        self.ensure("__rt_i64_to_str")?;
        self.add_data("__rt_nan", b"NaN\0", 1)?;
        self.add_data("__rt_inf", b"inf\0", 1)?;
        self.add_data("__rt_neginf", b"-inf\0", 1)?;
        self.asm.label("__rt_f64_to_str");
        self.prologue(1024);
        // Classify NaN and infinity before converting to an integer.
        self.asm.mov_rr(Reg::R10, Reg::Rcx);
        self.asm.shr_ri(Reg::R10, 52);
        self.asm.and_ri(Reg::R10, 0x7ff);
        self.asm.cmp_ri(Reg::R10, 0x7ff);
        self.asm.jcc(Cond::Ne, "__rt_f64_finite");
        self.asm.mov_rr(Reg::R10, Reg::Rcx);
        self.asm.mov_ri(Reg::R11, 0x000f_ffff_ffff_ffff);
        self.asm.and_rr(Reg::R10, Reg::R11);
        self.asm.test_rr(Reg::R10, Reg::R10);
        self.asm.jcc(Cond::Ne, "__rt_f64_nan");
        self.asm.test_rr(Reg::Rcx, Reg::Rcx);
        self.asm.jcc(Cond::Ge, "__rt_f64_posinf");
        self.asm.lea(Reg::Rax, Mem::rip("__rt_neginf"));
        self.epilogue();
        self.asm.label("__rt_f64_posinf");
        self.asm.lea(Reg::Rax, Mem::rip("__rt_inf"));
        self.epilogue();
        self.asm.label("__rt_f64_nan");
        self.asm.lea(Reg::Rax, Mem::rip("__rt_nan"));
        self.epilogue();
        self.asm.label("__rt_f64_finite");
        // xmm0 = the double, r10 = its bits (for the sign test).
        self.asm.movq_xmm_r(0, Reg::Rcx);
        self.asm.movq_r_xmm(Reg::R10, 0);
        self.asm.xor_rr(Reg::R8, Reg::R8);
        self.asm.test_rr(Reg::R10, Reg::R10);
        self.asm.jcc(Cond::Ge, "__rt_f64_sign_done");
        self.asm.mov_ri(Reg::R8, 1);
        self.asm.mov_ri(Reg::R11, i64::MAX);
        self.asm.and_rr(Reg::R10, Reg::R11);
        self.asm.label("__rt_f64_keep_sign");
        self.asm.movq_xmm_r(0, Reg::R10);
        self.asm.label("__rt_f64_sign_done");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -40), Reg::R8);
        // Zero stays in the fixed formatter; very small/large magnitudes use
        // scientific notation.
        self.asm.xor_eax_eax();
        self.asm.movq_xmm_r(2, Reg::Rax);
        self.asm.ucomisd(0, 2);
        self.asm.jcc(Cond::E, "__rt_f64_fixed");
        self.asm.mov_ri(Reg::R10, 0x3f1a_36e2_eb1c_432du64 as i64); // 1e-4
        self.asm.movq_xmm_r(2, Reg::R10);
        self.asm.ucomisd(0, 2);
        self.asm.jcc(Cond::B, "__rt_f64_sci");
        self.asm.mov_ri(Reg::R10, 0x4341_c379_37e0_8000u64 as i64); // 1e16
        self.asm.movq_xmm_r(2, Reg::R10);
        self.asm.ucomisd(0, 2);
        self.asm.jcc(Cond::Ae, "__rt_f64_sci");
        self.asm.label("__rt_f64_fixed");
        // Values >= 2^63 cannot be converted to a signed 64-bit integer;
        // saturate them to i64::MAX instead of emitting garbage.
        self.asm.mov_ri(Reg::R10, 0x43e0_0000_0000_0000); // 2^63 as f64
        self.asm.movq_xmm_r(1, Reg::R10);
        self.asm.ucomisd(0, 1);
        self.asm.jcc(Cond::Ae, "__rt_f64_clamp");
        // Integer part (truncated toward zero) and the scaled fraction.
        self.asm.cvttsd2si(Reg::R9, 0);
        self.asm.cvtsi2sd(1, Reg::R9);
        self.asm.subsd(0, 1);
        // Round to 9 fractional digits: frac*1e9 + 0.5, then truncate.
        self.asm.mov_ri(Reg::R10, 1_000_000_000_000_000);
        self.asm.cvtsi2sd(2, Reg::R10);
        self.asm.mulsd(0, 2);
        self.asm.mov_ri(Reg::R10, 0x3fe0_0000_0000_0000); // 0.5 as f64
        self.asm.movq_xmm_r(2, Reg::R10);
        self.asm.addsd(0, 2);
        self.asm.cvttsd2si(Reg::R10, 0);
        self.asm.mov_ri(Reg::R11, 1_000_000_000_000_000);
        self.asm.cmp_rr(Reg::R10, Reg::R11);
        self.asm.jcc(Cond::L, "__rt_f64_frac_ok");
        self.asm.inc_r(Reg::R9);
        self.asm.xor_rr(Reg::R10, Reg::R10);
        self.asm.label("__rt_f64_frac_ok");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::R9);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::R10);
        self.asm.jmp_label("__rt_f64_alloc");
        self.asm.label("__rt_f64_clamp");
        self.asm.mov_ri(Reg::R9, i64::MAX);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::R9);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -32), 0);
        self.asm.label("__rt_f64_alloc");
        // 64 bytes of scratch for the final text.
        self.asm.mov_ri(Reg::Rax, 64);
        self.asm.call_label("__rt_alloc");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rax);
        self.asm.mov_rr(Reg::R11, Reg::Rax);
        // Optional minus sign.
        self.asm.mov_rm(Reg::R8, Mem::base(Reg::Rbp, -40));
        self.asm.test_rr(Reg::R8, Reg::R8);
        self.asm.jcc(Cond::E, "__rt_f64_no_sign");
        self.asm.mov_mem8_imm(Mem::base(Reg::R11, 0), 45);
        self.asm.inc_r(Reg::R11);
        self.asm.label("__rt_f64_no_sign");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -48), Reg::R11);
        // Integer digits via the shared i64 formatter, then copy them.
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -24));
        self.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -112));
        self.asm.call_label("__rt_i64_to_str");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -56), Reg::Rax);
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -48));
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -56));
        self.asm.label("__rt_f64_copy_int");
        self.asm.movzx_rm8(Reg::R9, Mem::base(Reg::R10, 0));
        self.asm.test_rr(Reg::R9, Reg::R9);
        self.asm.jcc(Cond::E, "__rt_f64_copy_int_done");
        self.asm.mov_mr_byte(Mem::base(Reg::R11, 0), Reg::R9);
        self.asm.inc_r(Reg::R10);
        self.asm.inc_r(Reg::R11);
        self.asm.jmp_label("__rt_f64_copy_int");
        self.asm.label("__rt_f64_copy_int_done");
        // Fractional digits, only when the fraction is non-zero.
        self.asm.mov_rm(Reg::R8, Mem::base(Reg::Rbp, -32));
        self.asm.test_rr(Reg::R8, Reg::R8);
        self.asm.jcc(Cond::E, "__rt_f64_done");
        self.asm.mov_mem8_imm(Mem::base(Reg::R11, 0), 46);
        self.asm.inc_r(Reg::R11);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -64), Reg::R11);
        self.asm.mov_ri(Reg::R9, 100_000_000_000_000);
        self.asm.mov_ri(Reg::R10, 10);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -72), 15);
        self.asm.label("__rt_f64_frac_loop");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -72));
        self.asm.test_rr(Reg::Rcx, Reg::Rcx);
        self.asm.jcc(Cond::E, "__rt_f64_frac_loop_done");
        self.asm.mov_rr(Reg::Rax, Reg::R8);
        self.asm.xor_rr(Reg::Rdx, Reg::Rdx);
        self.asm.div_r(Reg::R9);
        self.asm.mov_rr(Reg::R8, Reg::Rdx);
        self.asm.add_ri(Reg::Rax, 48);
        self.asm.mov_mr_byte(Mem::base(Reg::R11, 0), Reg::Rax);
        self.asm.inc_r(Reg::R11);
        self.asm.mov_rr(Reg::Rax, Reg::R9);
        self.asm.xor_rr(Reg::Rdx, Reg::Rdx);
        self.asm.div_r(Reg::R10);
        self.asm.mov_rr(Reg::R9, Reg::Rax);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -72));
        self.asm.dec_r(Reg::Rcx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -72), Reg::Rcx);
        self.asm.jmp_label("__rt_f64_frac_loop");
        self.asm.label("__rt_f64_frac_loop_done");
        // Trim trailing zeros; drop the dot when every digit was zero.
        self.asm.mov_rm(Reg::R9, Mem::base(Reg::Rbp, -64));
        self.asm.label("__rt_f64_trim");
        self.asm.cmp_rr(Reg::R11, Reg::R9);
        self.asm.jcc(Cond::Be, "__rt_f64_trim_dot");
        self.asm.movzx_rm8(Reg::R10, Mem::base(Reg::R11, -1));
        self.asm.cmp_ri(Reg::R10, 48);
        self.asm.jcc(Cond::Ne, "__rt_f64_trim_done");
        self.asm.dec_r(Reg::R11);
        self.asm.jmp_label("__rt_f64_trim");
        self.asm.label("__rt_f64_trim_dot");
        self.asm.dec_r(Reg::R11);
        self.asm.label("__rt_f64_trim_done");
        self.asm.label("__rt_f64_done");
        self.asm.mov_mem8_imm(Mem::base(Reg::R11, 0), 0);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -16));
        self.epilogue();

        // Scientific notation: d.dddddddddddddddd e+NNN with 17 significant
        // digits (trailing zeros trimmed).
        self.asm.label("__rt_f64_sci");
        // Scientific notation with 17 correctly rounded significant digits,
        // computed by exact big-integer arithmetic (see
        // emit_f64_bigint_helpers), so the printed text reparses to the same
        // double, including the extreme values (max double, 5e-324).
        // xmm0 = |v| (non-zero, finite). Decompose v = M * 2^E.
        self.asm.movq_r_xmm(Reg::Rax, 0);
        self.asm.mov_rr(Reg::Rdx, Reg::Rax);
        self.asm.shr_ri(Reg::Rdx, 52);
        self.asm.and_ri(Reg::Rdx, 0x7ff); // exponent field
        self.asm.mov_ri(Reg::R9, 0x000f_ffff_ffff_ffffu64 as i64);
        self.asm.and_rr(Reg::Rax, Reg::R9); // fraction
        self.asm.mov_rr(Reg::R8, Reg::Rax); // M
        self.asm.test_rr(Reg::Rdx, Reg::Rdx);
        self.asm.jcc(Cond::E, "__rt_f64_sci_subnormal");
        self.asm.mov_ri(Reg::R9, 1);
        self.asm.shl_ri(Reg::R9, 52);
        self.asm.or_rr(Reg::R8, Reg::R9);
        self.asm.sub_ri(Reg::Rdx, 1075); // E
        self.asm.jmp_label("__rt_f64_sci_decomp_done");
        self.asm.label("__rt_f64_sci_subnormal");
        self.asm.mov_ri(Reg::Rdx, -1074);
        self.asm.label("__rt_f64_sci_decomp_done");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -120), Reg::R8); // M
        self.asm.mov_mr(Mem::base(Reg::Rbp, -128), Reg::Rdx); // E
        // k = floor(log2(v)) = (bitlen(M) - 1) + E
        self.asm.mov_rr(Reg::Rax, Reg::R8);
        self.asm.xor_rr(Reg::Rcx, Reg::Rcx);
        self.asm.label("__rt_f64_sci_blen");
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, "__rt_f64_sci_blen_done");
        self.asm.shr_ri(Reg::Rax, 1);
        self.asm.inc_r(Reg::Rcx);
        self.asm.jmp_label("__rt_f64_sci_blen");
        self.asm.label("__rt_f64_sci_blen_done");
        self.asm.dec_r(Reg::Rcx);
        self.asm.add_rr(Reg::Rcx, Reg::Rdx);
        // e10 estimate: floor(k * 1233 / 4096) ~ floor(k * log10(2))
        self.asm.mov_rr(Reg::Rax, Reg::Rcx);
        self.asm.imul_ri(Reg::Rax, 1233);
        self.asm.sar_ri(Reg::Rax, 12);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -136), Reg::Rax); // e10

        self.asm.label("__rt_f64_sci_recompute");
        // p = e10 - 16
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -136));
        self.asm.sub_ri(Reg::Rax, 16);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -144), Reg::Rax);
        // P = M, Q = 1
        self.asm.lea(Reg::R10, Mem::base(Reg::Rbp, -408));
        self.asm.call_label("__rt_f64_big_clear");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -120));
        self.asm.mov_mr(Mem::base(Reg::Rbp, -408), Reg::Rax);
        self.asm.lea(Reg::R10, Mem::base(Reg::Rbp, -600));
        self.asm.call_label("__rt_f64_big_clear");
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -600), 1);
        // t2 = E - p: shift P left when positive, Q left when negative.
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -128));
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -144));
        self.asm.sub_rr(Reg::R11, Reg::Rax);
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::Le, "__rt_f64_sci_t2_neg");
        self.asm.lea(Reg::R10, Mem::base(Reg::Rbp, -408));
        self.asm.call_label("__rt_f64_big_shl");
        self.asm.jmp_label("__rt_f64_sci_t2_done");
        self.asm.label("__rt_f64_sci_t2_neg");
        self.asm.neg_r(Reg::R11);
        self.asm.lea(Reg::R10, Mem::base(Reg::Rbp, -600));
        self.asm.call_label("__rt_f64_big_shl");
        self.asm.label("__rt_f64_sci_t2_done");
        // t5 = -p: multiply P by 5^t5 when positive, Q by 5^(-t5) otherwise.
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -144));
        self.asm.neg_r(Reg::Rax);
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::Le, "__rt_f64_sci_q5");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -168), Reg::Rax);
        self.asm.label("__rt_f64_sci_p5_loop");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -168));
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, "__rt_f64_sci_mul_done");
        self.asm.lea(Reg::R10, Mem::base(Reg::Rbp, -408));
        self.asm.call_label("__rt_f64_big_mul5");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -168));
        self.asm.dec_r(Reg::Rax);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -168), Reg::Rax);
        self.asm.jmp_label("__rt_f64_sci_p5_loop");
        self.asm.label("__rt_f64_sci_q5");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -144));
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::Le, "__rt_f64_sci_mul_done");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -168), Reg::Rax);
        self.asm.label("__rt_f64_sci_q5_loop");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -168));
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, "__rt_f64_sci_mul_done");
        self.asm.lea(Reg::R10, Mem::base(Reg::Rbp, -600));
        self.asm.call_label("__rt_f64_big_mul5");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -168));
        self.asm.dec_r(Reg::Rax);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -168), Reg::Rax);
        self.asm.jmp_label("__rt_f64_sci_q5_loop");
        self.asm.label("__rt_f64_sci_mul_done");
        // diff = bitlen(P) - bitlen(Q)
        self.asm.lea(Reg::R10, Mem::base(Reg::Rbp, -408));
        self.asm.call_label("__rt_f64_big_bitlen");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -176), Reg::Rax);
        self.asm.lea(Reg::R10, Mem::base(Reg::Rbp, -600));
        self.asm.call_label("__rt_f64_big_bitlen");
        self.asm.mov_rm(Reg::R11, Reg::Rax);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -176));
        self.asm.sub_rr(Reg::Rax, Reg::R11);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -192), Reg::Rax);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -152), 0); // q
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::L, "__rt_f64_sci_after_div");
        // S = Q << diff
        self.asm.xor_rr(Reg::R8, Reg::R8);
        self.asm.label("__rt_f64_sci_copyq");
        self.asm.cmp_ri(Reg::R8, 24);
        self.asm.jcc(Cond::Ae, "__rt_f64_sci_copyq_done");
        self.asm.mov_rm(Reg::Rax, Mem::index(Reg::Rbp, Reg::R8, 8, -600));
        self.asm.mov_mr(Mem::index(Reg::Rbp, Reg::R8, 8, -792), Reg::Rax);
        self.asm.inc_r(Reg::R8);
        self.asm.jmp_label("__rt_f64_sci_copyq");
        self.asm.label("__rt_f64_sci_copyq_done");
        self.asm.lea(Reg::R10, Mem::base(Reg::Rbp, -792));
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -192));
        self.asm.call_label("__rt_f64_big_shl");
        // Binary long division: for i = diff..=0.
        self.asm.label("__rt_f64_sci_div_loop");
        self.asm.lea(Reg::R10, Mem::base(Reg::Rbp, -408));
        self.asm.lea(Reg::R11, Mem::base(Reg::Rbp, -792));
        self.asm.call_label("__rt_f64_big_cmp");
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::L, "__rt_f64_sci_div_skip");
        self.asm.lea(Reg::R10, Mem::base(Reg::Rbp, -408));
        self.asm.lea(Reg::R11, Mem::base(Reg::Rbp, -792));
        self.asm.call_label("__rt_f64_big_sub");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -192));
        self.asm.mov_ri(Reg::Rdx, 1);
        self.asm.shl_cl(Reg::Rdx);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -152));
        self.asm.or_rr(Reg::Rax, Reg::Rdx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -152), Reg::Rax);
        self.asm.label("__rt_f64_sci_div_skip");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -192));
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, "__rt_f64_sci_after_div");
        self.asm.lea(Reg::R10, Mem::base(Reg::Rbp, -792));
        self.asm.call_label("__rt_f64_big_shr1");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -192));
        self.asm.dec_r(Reg::Rax);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -192), Reg::Rax);
        self.asm.jmp_label("__rt_f64_sci_div_loop");
        self.asm.label("__rt_f64_sci_after_div");
        // Round to nearest: if 2*remainder >= Q then q += 1.
        self.asm.lea(Reg::R10, Mem::base(Reg::Rbp, -408));
        self.asm.mov_ri(Reg::R11, 1);
        self.asm.call_label("__rt_f64_big_shl");
        self.asm.lea(Reg::R10, Mem::base(Reg::Rbp, -408));
        self.asm.lea(Reg::R11, Mem::base(Reg::Rbp, -600));
        self.asm.call_label("__rt_f64_big_cmp");
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::L, "__rt_f64_sci_round_done");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -152));
        self.asm.inc_r(Reg::Rax);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -152), Reg::Rax);
        self.asm.label("__rt_f64_sci_round_done");
        // Keep q in [1e16, 1e17) by adjusting the decimal exponent.
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -152));
        self.asm.mov_ri(Reg::R10, 100_000_000_000_000_000);
        self.asm.cmp_rr(Reg::Rax, Reg::R10);
        self.asm.jcc(Cond::Ae, "__rt_f64_sci_e10_up");
        self.asm.mov_ri(Reg::R10, 10_000_000_000_000_000);
        self.asm.cmp_rr(Reg::Rax, Reg::R10);
        self.asm.jcc(Cond::B, "__rt_f64_sci_e10_down");
        self.asm.jmp_label("__rt_f64_sci_digits_ok");
        self.asm.label("__rt_f64_sci_e10_up");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -136));
        self.asm.inc_r(Reg::Rax);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -136), Reg::Rax);
        self.asm.jmp_label("__rt_f64_sci_recompute");
        self.asm.label("__rt_f64_sci_e10_down");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -136));
        self.asm.dec_r(Reg::Rax);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -136), Reg::Rax);
        self.asm.jmp_label("__rt_f64_sci_recompute");
        self.asm.label("__rt_f64_sci_digits_ok");
        self.asm.mov_ri(Reg::Rax, 64);
        self.asm.call_label("__rt_alloc");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rax);
        self.asm.mov_rr(Reg::R11, Reg::Rax);
        self.asm.mov_rm(Reg::R8, Mem::base(Reg::Rbp, -40));
        self.asm.test_rr(Reg::R8, Reg::R8);
        self.asm.jcc(Cond::E, "__rt_f64_sci_no_sign");
        self.asm.mov_mem8_imm(Mem::base(Reg::R11, 0), 45);
        self.asm.inc_r(Reg::R11);
        self.asm.label("__rt_f64_sci_no_sign");
        // Exponent for the trailing e+NN / e-NN writer.
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -136));
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::Rax);
        // Extract the 17 digits into the S buffer at rbp-792.
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -152));
        self.asm.lea(Reg::R10, Mem::base(Reg::Rbp, -792));
        self.asm.add_ri(Reg::R10, 17);
        self.asm.mov_ri(Reg::Rcx, 10);
        self.asm.mov_ri(Reg::R8, 17);
        self.asm.label("__rt_f64_sci_digit_loop");
        self.asm.xor_rr(Reg::Rdx, Reg::Rdx);
        self.asm.div_r(Reg::Rcx);
        self.asm.add_ri(Reg::Rdx, 48);
        self.asm.dec_r(Reg::R10);
        self.asm.mov_mr_byte(Mem::base(Reg::R10, 0), Reg::Rdx);
        self.asm.dec_r(Reg::R8);
        self.asm.jcc(Cond::Ne, "__rt_f64_sci_digit_loop");
        self.asm.movzx_rm8(Reg::R8, Mem::base(Reg::Rbp, -792));
        self.asm.mov_mr_byte(Mem::base(Reg::R11, 0), Reg::R8);
        self.asm.inc_r(Reg::R11);
        self.asm.mov_mem8_imm(Mem::base(Reg::R11, 0), 46);
        self.asm.inc_r(Reg::R11);
        self.asm.mov_rr(Reg::R10, Reg::R11);
        self.asm.sub_ri(Reg::R10, 1);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::R10); // dot position
        self.asm.mov_ri(Reg::R8, 1);
        self.asm.label("__rt_f64_sci_copy_digits");
        self.asm.cmp_ri(Reg::R8, 17);
        self.asm.jcc(Cond::Ae, "__rt_f64_sci_trim");
        self.asm.movzx_rm8(Reg::R9, Mem::index(Reg::Rbp, Reg::R8, 1, -792));
        self.asm.mov_mr_byte(Mem::base(Reg::R11, 0), Reg::R9);
        self.asm.inc_r(Reg::R11);
        self.asm.inc_r(Reg::R8);
        self.asm.jmp_label("__rt_f64_sci_copy_digits");
        self.asm.label("__rt_f64_sci_trim");
        self.asm.mov_rr(Reg::R10, Reg::R11);
        self.asm.sub_ri(Reg::R10, 1);
        self.asm.mov_rm(Reg::R9, Mem::base(Reg::Rbp, -32));
        self.asm.cmp_rr(Reg::R10, Reg::R9);
        self.asm.jcc(Cond::Be, "__rt_f64_sci_trim_dot");
        self.asm.movzx_rm8(Reg::Rax, Mem::base(Reg::R10, 0));
        self.asm.cmp_ri(Reg::Rax, 48);
        self.asm.jcc(Cond::Ne, "__rt_f64_sci_trim_done");
        self.asm.mov_rr(Reg::R11, Reg::R10);
        self.asm.jmp_label("__rt_f64_sci_trim");
        self.asm.label("__rt_f64_sci_trim_dot");
        self.asm.sub_ri(Reg::R11, 1);
        self.asm.label("__rt_f64_sci_trim_done");
        // Exponent.
        self.asm.mov_mem8_imm(Mem::base(Reg::R11, 0), 101); // 'e'
        self.asm.inc_r(Reg::R11);
        self.asm.mov_rm(Reg::R9, Mem::base(Reg::Rbp, -24));
        self.asm.test_rr(Reg::R9, Reg::R9);
        self.asm.jcc(Cond::Ge, "__rt_f64_sci_exp_pos");
        self.asm.mov_mem8_imm(Mem::base(Reg::R11, 0), 45);
        self.asm.inc_r(Reg::R11);
        self.asm.neg_r(Reg::R9);
        self.asm.jmp_label("__rt_f64_sci_exp_write");
        self.asm.label("__rt_f64_sci_exp_pos");
        self.asm.mov_mem8_imm(Mem::base(Reg::R11, 0), 43);
        self.asm.inc_r(Reg::R11);
        self.asm.label("__rt_f64_sci_exp_write");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -56), Reg::R11);
        self.asm.mov_rr(Reg::Rcx, Reg::R9);
        self.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -112));
        self.asm.call_label("__rt_i64_to_str");
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -56));
        self.asm.label("__rt_f64_sci_copy_exp");
        self.asm.movzx_rm8(Reg::R10, Mem::base(Reg::Rax, 0));
        self.asm.test_rr(Reg::R10, Reg::R10);
        self.asm.jcc(Cond::E, "__rt_f64_sci_exp_done");
        self.asm.mov_mr_byte(Mem::base(Reg::R11, 0), Reg::R10);
        self.asm.inc_r(Reg::R11);
        self.asm.inc_r(Reg::Rax);
        self.asm.jmp_label("__rt_f64_sci_copy_exp");
        self.asm.label("__rt_f64_sci_exp_done");
        self.asm.mov_mem8_imm(Mem::base(Reg::R11, 0), 0);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -16));
        self.epilogue();
        self.emit_f64_bigint_helpers();
        Ok(())
    }

    /// `substr(text, start, count)`: character (code point) based substring.
    pub(crate) fn emit_substr(&mut self, label: &str) -> Result<(), String> {
        self.ensure("__rt_utf8_sub")?;
        self.asm.label(label);
        self.asm.jmp_label("__rt_utf8_sub");
        Ok(())
    }

    /// `parse_int(text) -> integer`.
    /// Accepts optional leading/trailing ASCII whitespace and a `+`/`-` sign.
    /// Overflow saturates to `INT64_MIN`/`INT64_MAX`; any other trailing
    /// garbage (including after overflow) returns 0.
    pub(crate) fn emit_parse_int(&mut self, label: &str) -> Result<(), String> {
        let ws = format!("{label}_ws");
        let sign = format!("{label}_sign");
        let digits = format!("{label}_digits");
        let loop_l = format!("{label}_loop");
        let after = format!("{label}_after");
        let trailing = format!("{label}_trailing");
        let finish = format!("{label}_finish");
        let ov_set = format!("{label}_ov_set");
        let ov_skip = format!("{label}_ov_skip");
        let check_last = format!("{label}_check_last");
        let mul = format!("{label}_mul");
        let bad = format!("{label}_bad");
        let ret = format!("{label}_return");
        self.asm.label(label);
        self.prologue(64);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx); // text
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -16), 0); // negative flag
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -24), 0); // overflow flag
        self.asm.xor_rr(Reg::R8, Reg::R8); // index
        // Skip leading whitespace (bytes <= 32).
        self.asm.label(&ws);
        self.asm
            .movzx_rm8(Reg::R10, Mem::index(Reg::Rcx, Reg::R8, 1, 0));
        self.asm.test_rr(Reg::R10, Reg::R10);
        self.asm.jcc(Cond::E, &bad);
        // Whitespace is only space, tab, LF or CR.
        self.asm.cmp_ri(Reg::R10, 32);
        self.asm.jcc(Cond::E, &format!("{label}_ws_take"));
        self.asm.cmp_ri(Reg::R10, 9);
        self.asm.jcc(Cond::E, &format!("{label}_ws_take"));
        self.asm.cmp_ri(Reg::R10, 10);
        self.asm.jcc(Cond::E, &format!("{label}_ws_take"));
        self.asm.cmp_ri(Reg::R10, 13);
        self.asm.jcc(Cond::Ne, &sign);
        self.asm.label(&format!("{label}_ws_take"));
        self.asm.inc_r(Reg::R8);
        self.asm.jmp_label(&ws);
        // Optional sign.
        self.asm.label(&sign);
        self.asm.cmp_ri(Reg::R10, 43); // '+'
        let sign_minus = format!("{label}_sign_minus");
        self.asm.jcc(Cond::Ne, &sign_minus);
        self.asm.inc_r(Reg::R8);
        self.asm.jmp_label(&digits);
        self.asm.label(&sign_minus);
        self.asm.cmp_ri(Reg::R10, 45); // '-'
        self.asm.jcc(Cond::Ne, &digits);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -16), 1);
        self.asm.inc_r(Reg::R8);
        self.asm.label(&digits);
        self.asm.xor_eax_eax(); // magnitude
        self.asm.mov_ri(Reg::R11, 922_337_203_685_477_580); // limit / 10
        self.asm.mov_ri(Reg::R9, 7); // last safe digit for positive limit
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -16));
        self.asm.test_rr(Reg::Rdx, Reg::Rdx);
        self.asm.jcc(Cond::E, &loop_l);
        self.asm.mov_ri(Reg::R9, 8); // INT64_MIN has magnitude 2^63
        self.asm.label(&loop_l);
        self.asm
            .movzx_rm8(Reg::R10, Mem::index(Reg::Rcx, Reg::R8, 1, 0));
        self.asm.test_rr(Reg::R10, Reg::R10);
        self.asm.jcc(Cond::E, &finish);
        self.asm.cmp_ri(Reg::R10, 48); // '0'
        self.asm.jcc(Cond::B, &after);
        self.asm.cmp_ri(Reg::R10, 57); // '9'
        self.asm.jcc(Cond::A, &after);
        self.asm.sub_ri(Reg::R10, 48);
        // Already overflowed: keep validating the remaining digits.
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -24));
        self.asm.test_rr(Reg::Rdx, Reg::Rdx);
        self.asm.jcc(Cond::Ne, &ov_skip);
        // Overflow check: magnitude > limit/10, or equal and digit > last.
        self.asm.mov_rr(Reg::Rdx, Reg::Rax);
        self.asm.cmp_rr(Reg::Rdx, Reg::R11);
        self.asm.jcc(Cond::A, &ov_set);
        self.asm.jcc(Cond::E, &check_last);
        self.asm.jmp_label(&mul);
        self.asm.label(&check_last);
        self.asm.cmp_rr(Reg::R10, Reg::R9);
        self.asm.jcc(Cond::A, &ov_set);
        self.asm.label(&mul);
        self.asm.imul_ri(Reg::Rax, 10);
        self.asm.add_rr(Reg::Rax, Reg::R10);
        self.asm.jmp_label(&ov_skip);
        self.asm.label(&ov_set);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -24), 1);
        self.asm.label(&ov_skip);
        self.asm.inc_r(Reg::R8);
        self.asm.jmp_label(&loop_l);
        // Only whitespace is allowed after the digits.
        self.asm.label(&after);
        self.asm.label(&trailing);
        self.asm
            .movzx_rm8(Reg::R10, Mem::index(Reg::Rcx, Reg::R8, 1, 0));
        self.asm.test_rr(Reg::R10, Reg::R10);
        self.asm.jcc(Cond::E, &finish);
        self.asm.cmp_ri(Reg::R10, 32);
        self.asm.jcc(Cond::E, &format!("{label}_trail_take"));
        self.asm.cmp_ri(Reg::R10, 9);
        self.asm.jcc(Cond::E, &format!("{label}_trail_take"));
        self.asm.cmp_ri(Reg::R10, 10);
        self.asm.jcc(Cond::E, &format!("{label}_trail_take"));
        self.asm.cmp_ri(Reg::R10, 13);
        self.asm.jcc(Cond::Ne, &bad);
        self.asm.label(&format!("{label}_trail_take"));
        self.asm.inc_r(Reg::R8);
        self.asm.jmp_label(&trailing);
        self.asm.label(&finish);
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -24));
        self.asm.test_rr(Reg::Rdx, Reg::Rdx);
        self.asm.jcc(Cond::Ne, &format!("{label}_overflow"));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -16));
        self.asm.test_rr(Reg::Rdx, Reg::Rdx);
        self.asm.jcc(Cond::E, &ret);
        self.asm.neg_r(Reg::Rax);
        self.asm.jmp_label(&ret);
        self.asm.label(&format!("{label}_overflow"));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -16));
        self.asm.test_rr(Reg::Rdx, Reg::Rdx);
        self.asm.jcc(Cond::E, &format!("{label}_ov_pos"));
        self.asm.mov_ri(Reg::Rax, i64::MIN);
        self.asm.jmp_label(&ret);
        self.asm.label(&format!("{label}_ov_pos"));
        self.asm.mov_ri(Reg::Rax, i64::MAX);
        self.asm.jmp_label(&ret);
        self.asm.label(&bad);
        self.asm.xor_eax_eax();
        self.asm.label(&ret);
        self.epilogue();
        Ok(())
    }

    /// `str_cmp(a, b) -> integer`: byte-wise ordering of the UTF-8 texts,
    /// negative when a < b, 0 when equal and positive when a > b.
    pub(crate) fn emit_str_cmp(&mut self, label: &str) -> Result<(), String> {
        let loop_l = format!("{label}_loop");
        let diff = format!("{label}_diff");
        let equal = format!("{label}_equal");
        self.asm.label(label);
        self.asm.xor_rr(Reg::R8, Reg::R8);
        self.asm.label(&loop_l);
        self.asm
            .movzx_rm8(Reg::R9, Mem::index(Reg::Rcx, Reg::R8, 1, 0));
        self.asm
            .movzx_rm8(Reg::R10, Mem::index(Reg::Rdx, Reg::R8, 1, 0));
        self.asm.cmp_rr(Reg::R9, Reg::R10);
        self.asm.jcc(Cond::Ne, &diff);
        self.asm.test_rr(Reg::R9, Reg::R9);
        self.asm.jcc(Cond::E, &equal);
        self.asm.inc_r(Reg::R8);
        self.asm.jmp_label(&loop_l);
        self.asm.label(&diff);
        self.asm.mov_rr(Reg::Rax, Reg::R9);
        self.asm.sub_rr(Reg::Rax, Reg::R10);
        self.asm.ret();
        self.asm.label(&equal);
        self.asm.xor_eax_eax();
        self.asm.ret();
        Ok(())
    }

    /// `len_bytes(array) -> integer`: the capacity of a `bytes[N]` value.
    /// N is fixed by its type, so the value arrives in RDX (the capacity
    /// register used for array builtins).
    pub(crate) fn emit_len_bytes(&mut self, label: &str) -> Result<(), String> {
        self.asm.label(label);
        self.asm.mov_rr(Reg::Rax, Reg::Rdx);
        self.asm.ret();
        Ok(())
    }

    /// `split_into(text, separator, out) -> integer`: writes one 8-byte
    /// piece per split part into `out`: start:u32 (LE) then len:u32 (LE),
    /// both byte offsets into `text`. Returns the number of pieces written;
    /// stops when `out` is full. Consecutive separators produce empty
    /// pieces, the text after the last separator is always a piece, and an
    /// empty separator yields the whole text as a single piece.
    pub(crate) fn emit_split_into(&mut self, label: &str) -> Result<(), String> {
        let sep_len_l = format!("{label}_sep_len");
        let sep_len_done = format!("{label}_sep_len_done");
        let empty_sep = format!("{label}_empty_sep");
        let empty_len = format!("{label}_empty_len");
        let empty_len_done = format!("{label}_empty_len_done");
        let find = format!("{label}_find");
        let last = format!("{label}_last");
        let inner = format!("{label}_inner");
        let match_l = format!("{label}_match");
        let nomatch = format!("{label}_nomatch");
        let store = format!("{label}_store");
        let done = format!("{label}_done");
        self.asm.label(label);
        self.prologue(96);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx); // text
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdx); // separator
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::R8); // out
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::R9); // capacity
                                                            // Length of the separator.
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -16));
        self.asm.xor_rr(Reg::Rax, Reg::Rax);
        self.asm.label(&sep_len_l);
        self.asm
            .movzx_rm8(Reg::R10, Mem::index(Reg::Rcx, Reg::Rax, 1, 0));
        self.asm.test_rr(Reg::R10, Reg::R10);
        self.asm.jcc(Cond::E, &sep_len_done);
        self.asm.inc_r(Reg::Rax);
        self.asm.jmp_label(&sep_len_l);
        self.asm.label(&sep_len_done);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -40), Reg::Rax);
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, &empty_sep);
        // i = 0, start = 0, count = 0
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -48), 0);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -56), 0);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -64), 0);
        self.asm.label(&find);
        // Stop when the next piece does not fit (count * 8 + 8 > capacity).
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -64));
        self.asm.shl_ri(Reg::Rax, 3);
        self.asm.add_ri(Reg::Rax, 8);
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -32));
        self.asm.cmp_rr(Reg::Rax, Reg::R10);
        self.asm.jcc(Cond::A, &done);
        // The NUL at the end of the text closes the last piece.
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -48));
        self.asm
            .movzx_rm8(Reg::R10, Mem::index(Reg::Rcx, Reg::Rdx, 1, 0));
        self.asm.test_rr(Reg::R10, Reg::R10);
        self.asm.jcc(Cond::E, &last);
        // Does the separator start at i?
        self.asm.xor_rr(Reg::R11, Reg::R11);
        self.asm.label(&inner);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -48));
        self.asm.add_rr(Reg::Rdx, Reg::R11);
        self.asm
            .movzx_rm8(Reg::R10, Mem::index(Reg::Rcx, Reg::Rdx, 1, 0));
        self.asm.test_rr(Reg::R10, Reg::R10);
        self.asm.jcc(Cond::E, &nomatch);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -16));
        self.asm
            .movzx_rm8(Reg::Rax, Mem::index(Reg::Rcx, Reg::R11, 1, 0));
        self.asm.cmp_rr(Reg::R10, Reg::Rax);
        self.asm.jcc(Cond::Ne, &nomatch);
        self.asm.inc_r(Reg::R11);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -40));
        self.asm.cmp_rr(Reg::R11, Reg::Rax);
        self.asm.jcc(Cond::B, &inner);
        self.asm.jmp_label(&match_l);
        self.asm.label(&nomatch);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -48));
        self.asm.inc_r(Reg::Rax);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -48), Reg::Rax);
        self.asm.jmp_label(&find);
        self.asm.label(&match_l);
        // Write the piece, then skip the separator.
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -48));
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -56));
        self.asm.sub_rr(Reg::R11, Reg::Rax);
        self.asm.shl_ri(Reg::R11, 32);
        self.asm.or_rr(Reg::R11, Reg::Rax);
        self.asm.jmp_label(&store);
        self.asm.label(&last);
        // Last piece: from start to the NUL.
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -48));
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -56));
        self.asm.sub_rr(Reg::R11, Reg::Rax);
        self.asm.shl_ri(Reg::R11, 32);
        self.asm.or_rr(Reg::R11, Reg::Rax);
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -64));
        self.asm.shl_ri(Reg::R10, 3);
        self.asm.mov_rm(Reg::R8, Mem::base(Reg::Rbp, -24));
        self.asm
            .mov_mem16_reg(Mem::index(Reg::R8, Reg::R10, 1, 0), Reg::R11);
        self.asm.shr_ri(Reg::R11, 16);
        self.asm
            .mov_mem16_reg(Mem::index(Reg::R8, Reg::R10, 1, 2), Reg::R11);
        self.asm.shr_ri(Reg::R11, 16);
        self.asm
            .mov_mem16_reg(Mem::index(Reg::R8, Reg::R10, 1, 4), Reg::R11);
        self.asm.shr_ri(Reg::R11, 16);
        self.asm
            .mov_mem16_reg(Mem::index(Reg::R8, Reg::R10, 1, 6), Reg::R11);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -64));
        self.asm.inc_r(Reg::Rax);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -64), Reg::Rax);
        self.asm.jmp_label(&done);
        self.asm.label(&store);
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -64));
        self.asm.shl_ri(Reg::R10, 3);
        self.asm.mov_rm(Reg::R8, Mem::base(Reg::Rbp, -24));
        self.asm
            .mov_mem16_reg(Mem::index(Reg::R8, Reg::R10, 1, 0), Reg::R11);
        self.asm.shr_ri(Reg::R11, 16);
        self.asm
            .mov_mem16_reg(Mem::index(Reg::R8, Reg::R10, 1, 2), Reg::R11);
        self.asm.shr_ri(Reg::R11, 16);
        self.asm
            .mov_mem16_reg(Mem::index(Reg::R8, Reg::R10, 1, 4), Reg::R11);
        self.asm.shr_ri(Reg::R11, 16);
        self.asm
            .mov_mem16_reg(Mem::index(Reg::R8, Reg::R10, 1, 6), Reg::R11);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -64));
        self.asm.inc_r(Reg::Rax);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -64), Reg::Rax);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -48));
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -40));
        self.asm.add_rr(Reg::Rax, Reg::R10);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -48), Reg::Rax);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -56), Reg::Rax);
        self.asm.jmp_label(&find);
        self.asm.label(&empty_sep);
        // No separator: the whole text is one piece. R8 holds `out`.
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -64), 0);
        self.asm.mov_rm(Reg::R9, Mem::base(Reg::Rbp, -32));
        self.asm.cmp_ri(Reg::R9, 8);
        self.asm.jcc(Cond::B, &done);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.xor_rr(Reg::Rax, Reg::Rax);
        self.asm.label(&empty_len);
        self.asm
            .movzx_rm8(Reg::R10, Mem::index(Reg::Rcx, Reg::Rax, 1, 0));
        self.asm.test_rr(Reg::R10, Reg::R10);
        self.asm.jcc(Cond::E, &empty_len_done);
        self.asm.inc_r(Reg::Rax);
        self.asm.jmp_label(&empty_len);
        self.asm.label(&empty_len_done);
        self.asm.mov_mem32_imm(Mem::base(Reg::R8, 0), 0);
        self.asm.mov_mem16_reg(Mem::base(Reg::R8, 4), Reg::Rax);
        self.asm.shr_ri(Reg::Rax, 16);
        self.asm.mov_mem16_reg(Mem::base(Reg::R8, 6), Reg::Rax);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -64), 1);
        self.asm.jmp_label(&done);
        self.asm.label(&done);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -64));
        self.epilogue();
        Ok(())
    }

    /// `to_hex` / `to_bin`: the 64-bit two's complement pattern in base 16
    /// or 2, no prefix and no leading zeros (0 prints as "0").
    pub(crate) fn emit_to_base(&mut self, label: &str, mask: i64, shift: i64) -> Result<(), String> {
        self.ensure("__rt_to_base")?;
        self.asm.label(label);
        self.asm.mov_ri(Reg::R8, mask);
        self.asm.mov_ri(Reg::R9, shift);
        self.asm.jmp_label("__rt_to_base");
        Ok(())
    }

    /// Shared digits loop for `to_hex`/`to_bin`.
    /// Input: RCX = value, R8 = digit mask, R9 = shift amount.
    pub(crate) fn emit_to_base_helper(&mut self) -> Result<(), String> {
        self.ensure("__rt_alloc")?;
        let loop_l = "__rt_to_base_loop";
        let digit = "__rt_to_base_digit";
        let store = "__rt_to_base_store";
        let zero = "__rt_to_base_zero";
        let done = "__rt_to_base_done";
        self.asm.label("__rt_to_base");
        self.prologue(64);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx); // value
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::R8); // mask
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::R9); // shift
                                                            // 64 digits plus the NUL is the worst case (binary).
        self.asm.mov_ri(Reg::Rax, 65);
        self.asm.call_label("__rt_alloc");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::Rax); // buffer
        self.asm.mov_rr(Reg::R11, Reg::Rax);
        self.asm.add_ri(Reg::R11, 64);
        self.asm.mov_mem8_imm(Mem::base(Reg::R11, 0), 0);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.test_rr(Reg::Rcx, Reg::Rcx);
        self.asm.jcc(Cond::E, &zero);
        self.asm.label(&loop_l);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -8));
        self.asm.and_rr(Reg::Rax, Reg::R8);
        self.asm.cmp_ri(Reg::Rax, 10);
        self.asm.jcc(Cond::B, &digit);
        self.asm.add_ri(Reg::Rax, 87); // 'a' - 10
        self.asm.jmp_label(&store);
        self.asm.label(&digit);
        self.asm.add_ri(Reg::Rax, 48); // '0'
        self.asm.label(&store);
        self.asm.dec_r(Reg::R11);
        self.asm.mov_mr_byte(Mem::base(Reg::R11, 0), Reg::Rax);
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -8));
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -24));
        self.asm.shr_cl(Reg::Rdx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rdx);
        self.asm.test_rr(Reg::Rdx, Reg::Rdx);
        self.asm.jcc(Cond::Ne, &loop_l);
        self.asm.jmp_label(&done);
        self.asm.label(&zero);
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -32));
        self.asm.mov_mem8_imm(Mem::base(Reg::R11, 0), 48);
        self.asm.mov_mem8_imm(Mem::base(Reg::R11, 1), 0);
        self.asm.label(&done);
        self.asm.mov_rr(Reg::Rax, Reg::R11);
        self.epilogue();
        Ok(())
    }

    /// `slice(text, start, end)`: character (code point) based range.
    /// Both indices are clamped to [0, len] before subtracting.
    pub(crate) fn emit_slice(&mut self, label: &str) -> Result<(), String> {
        self.ensure("__rt_strlen")?;
        self.ensure("__rt_utf8_sub")?;
        self.asm.label(label);
        self.prologue(96);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx); // text
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdx); // start
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::R8); // end
        self.asm.call_label("__rt_strlen");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::Rax); // len
        // Clamp start.
        self.asm.mov_rm(Reg::R9, Mem::base(Reg::Rbp, -16));
        self.asm.test_rr(Reg::R9, Reg::R9);
        self.asm.jcc(Cond::Ge, "__rt_slice_start_nonneg");
        self.asm.xor_rr(Reg::R9, Reg::R9);
        self.asm.label("__rt_slice_start_nonneg");
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -32));
        self.asm.cmp_rr(Reg::R9, Reg::R11);
        self.asm.jcc(Cond::Be, "__rt_slice_start_ok");
        self.asm.mov_rr(Reg::R9, Reg::R11);
        self.asm.label("__rt_slice_start_ok");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -40), Reg::R9);
        // Clamp end.
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -24));
        self.asm.test_rr(Reg::R10, Reg::R10);
        self.asm.jcc(Cond::Ge, "__rt_slice_end_nonneg");
        self.asm.xor_rr(Reg::R10, Reg::R10);
        self.asm.label("__rt_slice_end_nonneg");
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -32));
        self.asm.cmp_rr(Reg::R10, Reg::R11);
        self.asm.jcc(Cond::Be, "__rt_slice_end_ok");
        self.asm.mov_rr(Reg::R10, Reg::R11);
        self.asm.label("__rt_slice_end_ok");
        // count = end - start (negative becomes 0 in utf8_sub).
        self.asm.sub_rr(Reg::R10, Reg::R9);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.mov_rr(Reg::Rdx, Reg::R9);
        self.asm.mov_rr(Reg::R8, Reg::R10);
        self.asm.call_label("__rt_utf8_sub");
        self.epilogue();
        Ok(())
    }
}
