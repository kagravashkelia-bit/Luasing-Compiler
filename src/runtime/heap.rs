use super::*;

/// Static `.bss` heap sizes. The heap is demand-zero virtual memory, so the
/// executable file does not grow: 64 MiB on Windows/Linux and 8 MiB on UEFI.
const HEAP_SIZE: usize = 64 * 1024 * 1024;
const UEFI_HEAP_SIZE: usize = 8 * 1024 * 1024;
const HEAP_MAGIC: i64 = 0x4c53_4748;

/// Runtime helpers for dynamic memory: a header-prefixed bump allocator with
/// a first-fit free list. Every block has a 16-byte header:
///   [0] capacity (payload bytes, 16-byte aligned)
///   [8] next free block header (only valid while the block is on the list)
/// The visible pointer is `header + 16`.
///
/// The allocator is deliberately non-validating, like C's malloc/free:
/// freeing an unknown pointer or double-freeing corrupts the free list.
impl<'a> RuntimeGen<'a> {
    /// Emit a builtin label that jumps to a runtime helper (`rcx/rdx/r8 -> rax`).
    pub(crate) fn emit_heap_alias(&mut self, label: &str, target: &str) -> Result<(), String> {
        self.ensure(target)?;
        self.asm.label(label);
        self.asm.jmp_label(target);
        Ok(())
    }

    /// `__rt_heap_alloc(rcx = size) -> rax = pointer or 0`.
    /// Rounds the request up to 16 bytes, reuses the first free block that
    /// is large enough, and otherwise bump-allocates from `__rt_heap`.
    /// Returns 0 (null) when the size is negative, overflows or the heap is
    /// exhausted.
    pub(crate) fn emit_heap_alloc(&mut self) -> Result<(), String> {
        let heap_size = if self.target == Target::UefiX64 {
            UEFI_HEAP_SIZE
        } else {
            HEAP_SIZE
        };
        self.add_bss("__rt_heap", heap_size, 16)?;
        self.add_bss("__rt_heap_off", 8, 8)?;
        self.add_bss("__rt_heap_freelist", 8, 8)?;
        self.asm.label("__rt_heap_alloc");
        self.prologue(64);
        // Align the request up to 16 bytes and enforce a 16-byte minimum.
        self.asm.mov_rr(Reg::Rax, Reg::Rcx);
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::L, "__rt_heap_alloc_fail");
        self.asm.add_ri(Reg::Rax, 15);
        self.asm.jcc(Cond::B, "__rt_heap_alloc_fail");
        self.asm.and_ri(Reg::Rax, -16);
        self.asm.cmp_ri(Reg::Rax, 16);
        self.asm.jcc(Cond::Ae, "__rt_heap_alloc_min_ok");
        self.asm.mov_ri(Reg::Rax, 16);
        self.asm.label("__rt_heap_alloc_min_ok");
        self.asm.mov_rr(Reg::R8, Reg::Rax); // needed payload size
        // First-fit search over the free list.
        self.asm.mov_rm(Reg::R9, Mem::rip("__rt_heap_freelist")); // header
        self.asm.xor_rr(Reg::R10, Reg::R10); // previous header
        self.asm.label("__rt_heap_alloc_search");
        self.asm.test_rr(Reg::R9, Reg::R9);
        self.asm.jcc(Cond::E, "__rt_heap_alloc_bump");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::R9, 0));
        self.asm.cmp_rr(Reg::Rax, Reg::R8);
        self.asm.jcc(Cond::Ae, "__rt_heap_alloc_found");
        self.asm.mov_rr(Reg::R10, Reg::R9);
        self.asm.mov_rm(Reg::R9, Mem::base(Reg::R9, 8));
        self.asm.jmp_label("__rt_heap_alloc_search");
        self.asm.label("__rt_heap_alloc_found");
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::R9, 8)); // next
        self.asm.test_rr(Reg::R10, Reg::R10);
        self.asm.jcc(Cond::E, "__rt_heap_alloc_unlink_head");
        self.asm.mov_mr(Mem::base(Reg::R10, 8), Reg::R11);
        self.asm.jmp_label("__rt_heap_alloc_return");
        self.asm.label("__rt_heap_alloc_unlink_head");
        self.asm.mov_mr(Mem::rip("__rt_heap_freelist"), Reg::R11);
        self.asm.label("__rt_heap_alloc_return");
        self.asm.mov_ri(Reg::R11, HEAP_MAGIC);
        self.asm.mov_mr(Mem::base(Reg::R9, 8), Reg::R11);
        self.asm.lea(Reg::Rax, Mem::base(Reg::R9, 16));
        self.epilogue();
        // Bump allocation: header = __rt_heap + __rt_heap_off.
        self.asm.label("__rt_heap_alloc_bump");
        self.asm.mov_rm(Reg::R9, Mem::rip("__rt_heap_off"));
        self.asm.mov_rr(Reg::Rax, Reg::R9);
        self.asm.add_ri(Reg::Rax, 16);
        self.asm.jcc(Cond::B, "__rt_heap_alloc_fail");
        self.asm.add_rr(Reg::Rax, Reg::R8);
        self.asm.jcc(Cond::B, "__rt_heap_alloc_fail");
        self.asm.mov_rr(Reg::R10, Reg::Rax); // new heap offset
        self.asm.mov_ri(Reg::R11, heap_size as i64);
        self.asm.cmp_rr(Reg::R10, Reg::R11);
        self.asm.jcc(Cond::A, "__rt_heap_alloc_fail");
        self.asm.mov_rm(Reg::R11, Mem::rip("__rt_heap_off"));
        self.asm.lea(Reg::R9, Mem::rip("__rt_heap"));
        self.asm.add_rr(Reg::R9, Reg::R11);
        self.asm.mov_mr(Mem::base(Reg::R9, 0), Reg::R8);
        self.asm.mov_ri(Reg::R11, HEAP_MAGIC);
        self.asm.mov_mr(Mem::base(Reg::R9, 8), Reg::R11);
        self.asm.mov_mr(Mem::rip("__rt_heap_off"), Reg::R10);
        self.asm.lea(Reg::Rax, Mem::base(Reg::R9, 16));
        self.epilogue();
        self.asm.label("__rt_heap_alloc_fail");
        self.asm.xor_eax_eax();
        self.epilogue();
        Ok(())
    }

    /// `__rt_heap_free(rcx = pointer)`: push the block header onto the free
    /// list. `null` is ignored. Blocks are not coalesced and pointers are not
    /// validated (same contract as C `free`).
    pub(crate) fn emit_heap_free(&mut self) -> Result<(), String> {
        self.ensure("__rt_trap")?;
        self.asm.label("__rt_heap_free");
        self.asm.test_rr(Reg::Rcx, Reg::Rcx);
        self.asm.jcc(Cond::E, "__rt_heap_free_done");
        self.asm.sub_ri(Reg::Rcx, 16);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rcx, 8));
        self.asm.mov_ri(Reg::R11, HEAP_MAGIC);
        self.asm.cmp_rr(Reg::Rax, Reg::R11);
        self.asm.jcc(Cond::Ne, "__rt_heap_free_bad");
        self.asm.mov_rm(Reg::Rax, Mem::rip("__rt_heap_freelist"));
        self.asm.mov_mr(Mem::base(Reg::Rcx, 8), Reg::Rax);
        self.asm.mov_mr(Mem::rip("__rt_heap_freelist"), Reg::Rcx);
        self.asm.label("__rt_heap_free_done");
        self.asm.ret();
        self.asm.label("__rt_heap_free_bad");
        self.asm.mov_ri(Reg::Rcx, trap_code(TrapKind::BadFree));
        self.asm.lea(Reg::Rdx, Mem::rip(trap_message(TrapKind::BadFree)));
        self.asm.sub_rsp(8);
        self.asm.call_label("__rt_trap");
        self.asm.ud2();
        Ok(())
    }

    /// `__rt_heap_calloc(rcx = count, rdx = size) -> rax = zeroed pointer or 0`.
    pub(crate) fn emit_heap_calloc(&mut self) -> Result<(), String> {
        self.ensure("__rt_heap_alloc")?;
        self.ensure("__rt_memzero")?;
        self.asm.label("__rt_heap_calloc");
        self.prologue(96);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx); // count
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdx); // size
        self.asm.mov_rr(Reg::Rax, Reg::Rcx);
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::L, "__rt_heap_calloc_fail");
        self.asm.mov_rr(Reg::Rax, Reg::Rdx);
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::L, "__rt_heap_calloc_fail");
        // total = count * size, rejecting signed overflow.
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -8));
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -16));
        self.asm.imul_rr(Reg::Rax, Reg::R11);
        self.asm.jcc(Cond::O, "__rt_heap_calloc_fail");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::Rax); // total
        self.asm.mov_rr(Reg::Rcx, Reg::Rax);
        self.asm.call_label("__rt_heap_alloc");
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, "__rt_heap_calloc_done");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::Rax); // pointer
        self.asm.mov_rr(Reg::Rcx, Reg::Rax);
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -24));
        self.asm.call_label("__rt_memzero");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -32));
        self.asm.jmp_label("__rt_heap_calloc_done");
        self.asm.label("__rt_heap_calloc_fail");
        self.asm.xor_eax_eax();
        self.asm.label("__rt_heap_calloc_done");
        self.epilogue();
        Ok(())
    }

    /// `__rt_heap_realloc(rcx = pointer, rdx = new size) -> rax = pointer or 0`.
    /// `realloc(null, n)` behaves like `malloc(n)`. A zero/negative size
    /// frees the block and returns null. On allocation failure the old block
    /// is left intact and null is returned.
    pub(crate) fn emit_heap_realloc(&mut self) -> Result<(), String> {
        self.ensure("__rt_heap_alloc")?;
        self.ensure("__rt_heap_free")?;
        self.ensure("__rt_memcpy")?;
        self.asm.label("__rt_heap_realloc");
        self.prologue(128);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx); // old pointer
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdx); // new size
        self.asm.test_rr(Reg::Rcx, Reg::Rcx);
        self.asm.jcc(Cond::Ne, "__rt_heap_realloc_has_ptr");
        self.asm.mov_rr(Reg::Rcx, Reg::Rdx);
        self.asm.call_label("__rt_heap_alloc");
        self.asm.jmp_label("__rt_heap_realloc_done");
        self.asm.label("__rt_heap_realloc_has_ptr");
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -8));
        self.asm.sub_ri(Reg::R10, 16);
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::R10, 8));
        self.asm.mov_ri(Reg::R11, HEAP_MAGIC);
        self.asm.cmp_rr(Reg::R10, Reg::R11);
        self.asm.jcc(Cond::Ne, "__rt_heap_realloc_bad");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -16));
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::G, "__rt_heap_realloc_grow");
        // size <= 0: free and return null.
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.call_label("__rt_heap_free");
        self.asm.xor_eax_eax();
        self.asm.jmp_label("__rt_heap_realloc_done");
        self.asm.label("__rt_heap_realloc_grow");
        self.asm.mov_rr(Reg::Rcx, Reg::Rax);
        self.asm.call_label("__rt_heap_alloc");
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, "__rt_heap_realloc_done");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::Rax); // new pointer
        // n = min(old capacity, new size)
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -8));
        self.asm.sub_ri(Reg::R10, 16);
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::R10, 0)); // old capacity
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -16));
        self.asm.cmp_rr(Reg::R10, Reg::R11);
        self.asm.jcc(Cond::Be, "__rt_heap_realloc_copy");
        self.asm.mov_rr(Reg::R10, Reg::R11);
        self.asm.label("__rt_heap_realloc_copy");
        self.asm.mov_rr(Reg::Rcx, Reg::Rax); // dst = new
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -8)); // src = old
        self.asm.mov_rr(Reg::R8, Reg::R10); // count
        self.asm.call_label("__rt_memcpy");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.call_label("__rt_heap_free");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -24));
        self.asm.jmp_label("__rt_heap_realloc_done");
        self.asm.label("__rt_heap_realloc_bad");
        self.asm.mov_ri(Reg::Rcx, trap_code(TrapKind::BadFree));
        self.asm.lea(Reg::Rdx, Mem::rip(trap_message(TrapKind::BadFree)));
        self.asm.sub_rsp(32);
        self.asm.call_label("__rt_trap");
        self.asm.ud2();
        self.asm.label("__rt_heap_realloc_done");
        self.epilogue();
        Ok(())
    }

    /// `__rt_mem_set(rcx = dst, rdx = byte value, r8 = count)`: fill memory.
    pub(crate) fn emit_mem_set(&mut self) -> Result<(), String> {
        self.asm.label("__rt_mem_set");
        self.asm.xor_eax_eax();
        self.asm.label("__rt_mem_set_loop");
        self.asm.cmp_rr(Reg::Rax, Reg::R8);
        self.asm.jcc(Cond::Ae, "__rt_mem_set_done");
        self.asm
            .mov_mr_byte(Mem::index(Reg::Rcx, Reg::Rax, 1, 0), Reg::Rdx);
        self.asm.inc_r(Reg::Rax);
        self.asm.jmp_label("__rt_mem_set_loop");
        self.asm.label("__rt_mem_set_done");
        self.asm.ret();
        Ok(())
    }

    /// `__rt_ptr_identity(rcx) -> rax`: used by the pointer<->integer
    /// conversion builtins (both are 64-bit values with the same ABI slot).
    pub(crate) fn emit_ptr_identity(&mut self) -> Result<(), String> {
        self.asm.label("__rt_ptr_identity");
        self.asm.mov_rr(Reg::Rax, Reg::Rcx);
        self.asm.ret();
        Ok(())
    }
}
