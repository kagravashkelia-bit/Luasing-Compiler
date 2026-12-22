use super::*;

impl<'a, 'b> FnCompiler<'a, 'b> {
    pub(crate) fn alloc_scalar(&mut self, span: Span) -> Result<usize, String> {
        self.stack_used = self
            .stack_used
            .checked_add(8)
            .ok_or_else(|| self.c.err(span, "stack frame too large"))?;
        if self.stack_used > MAX_FRAME {
            return Err(self.c.err(span, "the function stack frame exceeds 1 MiB"));
        }
        Ok(self.stack_used)
    }

    pub(crate) fn alloc_array(&mut self, len: usize, span: Span) -> Result<usize, String> {
        let total = self
            .stack_used
            .checked_add(len)
            .ok_or_else(|| self.c.err(span, "stack frame too large"))?;
        self.stack_used = align_up(total, 16);
        if self.stack_used > MAX_FRAME {
            return Err(self.c.err(span, "the function stack frame exceeds 1 MiB"));
        }
        Ok(self.stack_used)
    }

    pub(crate) fn push_scope(&mut self) {
        self.scopes.push(HashMap::new());
        self.cache_saves.push(Vec::new());
    }

    pub(crate) fn pop_scope(&mut self) {
        self.scopes.pop();
        if let Some(saves) = self.cache_saves.pop() {
            for save in saves.into_iter().rev() {
                match save.literal {
                    Some(v) => {
                        self.literal_lets.insert(save.name.clone(), v);
                    }
                    None => {
                        self.literal_lets.remove(&save.name);
                    }
                }
                match save.alias {
                    Some(v) => {
                        self.alias_lets.insert(save.name.clone(), v);
                    }
                    None => {
                        self.alias_lets.remove(&save.name);
                    }
                }
                if save.nonneg {
                    self.nonneg_vars.insert(save.name.clone());
                } else {
                    self.nonneg_vars.remove(&save.name);
                }
            }
        }
    }

    /// Remember the current cache entries for `name` in the innermost scope
    /// before a declaration overwrites them; `pop_scope` restores them.
    pub(crate) fn save_name_cache(&mut self, name: &str) {
        let save = CacheSave {
            name: name.to_string(),
            literal: self.literal_lets.get(name).copied(),
            alias: self.alias_lets.get(name).cloned(),
            nonneg: self.nonneg_vars.contains(name),
        };
        if let Some(top) = self.cache_saves.last_mut() {
            top.push(save);
        }
    }

    pub(crate) fn declare(&mut self, name: &str, var: VarInfo, span: Span) -> Result<(), String> {
        if self
            .scopes
            .last()
            .map(|s| s.contains_key(name))
            .unwrap_or(false)
        {
            return Err(self
                .c
                .err(span, &format!("duplicate variable in this block: {}", name)));
        }
        let scope = self
            .scopes
            .last_mut()
            .ok_or_else(|| self.c.err(span, "internal scope error"))?;
        scope.insert(name.to_string(), var);
        Ok(())
    }

    pub(crate) fn lookup(&self, name: &str) -> Option<VarInfo> {
        for scope in self.scopes.iter().rev() {
            if let Some(v) = scope.get(name) {
                return Some(v.clone());
            }
        }
        None
    }

    /// The declared type of a top-level constant, if `name` is one. Locals and
    /// parameters shadow constants, so this is consulted only after `lookup`
    /// fails.
    pub(crate) fn const_ty(&self, name: &str) -> Option<Type> {
        self.c.consts.get(name).map(|k| k.ty.clone())
    }

    /// Emit (once) and return the read-only label backing an integer-array
    /// constant.
    pub(crate) fn const_array_label(&mut self, name: &str) -> Option<String> {
        if let Some(label) = self.c.const_arrays.get(name) {
            return Some(label.clone());
        }
        let items = match self.c.consts.get(name)?.value.clone() {
            ConstValue::IntArray(items) => items,
            _ => return None,
        };
        let label = self.c.next_label("karr");
        let mut bytes = Vec::with_capacity(items.len() * 8);
        for v in items {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        self.c.data.add_rdata(&label, &bytes, 8).ok()?;
        self.c.const_arrays.insert(name.to_string(), label.clone());
        Some(label)
    }

    /// A synthetic `VarInfo` standing in for an integer-array constant, so all
    /// the indexing code paths work unchanged.
    pub(crate) fn const_array_var(&mut self, name: &str) -> Option<VarInfo> {
        let ty = self.const_ty(name)?;
        let n = match ty {
            Type::IntArray(n) => n,
            _ => return None,
        };
        let label = self.const_array_label(name)?;
        Some(VarInfo {
            ty: Type::IntArray(n),
            offset: 0,
            mutable: false,
            param_array: false,
            param_out: false,
            reg: None,
            const_label: Some(label),
        })
    }

    /// Callee-saved registers available to pin hot scalars. Caller-saved
    /// registers (rax/rcx/rdx/r8-r11) are clobbered by every expression and
    /// call; these survive, which is exactly the C -O2 register effect.
    /// The runtime only borrows R12-R14 inside one self-contained routine
    /// that saves/restores them, so pinning is safe across built-ins too.
    /// Every pool register is callee-saved on both Windows x64 and SysV
    /// (Rsi is caller-saved on Linux, so it is not pinned).
    pub(crate) fn next_pinned_reg(&mut self) -> Option<Reg> {
        for r in PINNED_POOL {
            if !self.reg_vars.contains(&r) {
                self.reg_vars.push(r);
                return Some(r);
            }
        }
        None
    }

    /// `mov [ptr], reg` for a `mut` (out) parameter: the slot holds the
    /// caller's pointer. `reg` survives, which callers rely on (it usually
    /// holds the value being assigned).
    pub(crate) fn store_through_ptr(&mut self, var: &VarInfo, reg: Reg) {
        if reg == Reg::R8 {
            // R8 is both the value and the pointer scratch: park the value
            // in R9, load the pointer, then write through it.
            self.c.asm.mov_rr(Reg::R9, Reg::R8);
            self.load_slot(var.offset, Reg::R8);
            self.c.asm.mov_mr(Mem::base(Reg::R8, 0), Reg::R9);
        } else {
            self.load_slot(var.offset, Reg::R8);
            self.c.asm.mov_mr(Mem::base(Reg::R8, 0), reg);
        }
    }

    pub(crate) fn store_slot(&mut self, offset: usize, reg: Reg) {
        self.c
            .asm
            .mov_mr(Mem::base(Reg::Rbp, -(offset as i32)), reg);
    }

    pub(crate) fn load_slot(&mut self, offset: usize, reg: Reg) {
        self.c
            .asm
            .mov_rm(reg, Mem::base(Reg::Rbp, -(offset as i32)));
    }

    /// Scratch registers for expression temporaries. Real functions use the
    /// volatile R10/R11: the fast paths only lower call-free pure integer
    /// trees, so no call happens while a temporary is live. The unit-test
    /// helper sets `pin_temps` to use other registers because its expected
    /// instruction sequences rely on R10/R11 being free as scratch.
    pub(crate) fn expr_reg(&mut self, slot: usize) -> Reg {
        if self.pin_temps {
            [Reg::Rdi, Reg::Rsi, Reg::R12, Reg::R13][slot]
        } else {
            [Reg::R10, Reg::R11, Reg::R10, Reg::R11][slot]
        }
    }

    /// Read a variable into `reg`. Pinned variables come from their register
    /// (one mov, no memory traffic); everything else from its stack slot.
    /// `folded` literal reads are handled by the caller before this.
    /// Normalize a boolean value in `reg` so any non-zero byte becomes 1.
    pub(crate) fn normalize_bool_reg(&mut self, reg: Reg) {
        let zero = self.c.next_label("bool_zero");
        let done = self.c.next_label("bool_done");
        self.c.asm.test_rr(reg, reg);
        self.c.asm.jcc(Cond::E, &zero);
        self.c.asm.mov_ri(reg, 1);
        self.c.asm.jmp_label(&done);
        self.c.asm.label(&zero);
        self.c.asm.xor_rr(reg, reg);
        self.c.asm.label(&done);
    }

    pub(crate) fn load_var(&mut self, var: &VarInfo, reg: Reg) {
        if let Some(label) = &var.const_label {
            if matches!(var.ty, Type::Ptr(_) | Type::Str) {
                self.c.asm.mov_rm(reg, Mem::rip(label));
                return;
            }
        }
        if var.param_out {
            // The slot holds the pointer the caller passed: read through it.
            // R11 is scratch here; R8 must be preserved because compound
            // assignments keep the right-hand side there.
            let scratch = if reg == Reg::R11 { Reg::R8 } else { Reg::R11 };
            self.load_slot(var.offset, scratch);
            if var.ty == Type::Bool {
                self.c.asm.movzx_rm8(reg, Mem::base(scratch, 0));
                self.normalize_bool_reg(reg);
            } else {
                self.c.asm.mov_rm(reg, Mem::base(scratch, 0));
            }
            return;
        }
        match var.reg {
            Some(r) if r != reg => self.c.asm.mov_rr(reg, r),
            Some(_) => {}
            None => {
                if var.ty == Type::Bool {
                    self.c.asm.movzx_rm8(reg, Mem::base(Reg::Rbp, -(var.offset as i32)));
                    self.normalize_bool_reg(reg);
                } else {
                    self.load_slot(var.offset, reg);
                }
            }
        }
    }

    /// Write `reg` to a variable: pinned variables live only in their
    /// register; stack variables go to their slot.
    pub(crate) fn store_var(&mut self, var: &VarInfo, reg: Reg) {
        if var.param_out {
            // Write through the caller's pointer. R13 holds the pointer so
            // that `reg` survives: callers store from Rax, which must keep
            // the assigned value.
            self.store_through_ptr(var, reg);
            return;
        }
        match var.reg {
            Some(r) if r != reg => self.c.asm.mov_rr(r, reg),
            Some(_) => {}
            None => self.store_slot(var.offset, reg),
        }
    }

    /// Read a scalar `real` variable into `xmm`, following the pointer for a
    /// `mut` (out) parameter instead of reading the slot directly.
    pub(crate) fn load_real_var(&mut self, var: &VarInfo, xmm: u8) {
        if var.param_out {
            self.load_slot(var.offset, Reg::R8);
            self.c.asm.movsd_xmm_mem(xmm, Mem::base(Reg::R8, 0));
        } else {
            match var.reg {
                Some(pr) => self.c.asm.movq_xmm_r(xmm, pr),
                None => self
                    .c
                    .asm
                    .movsd_xmm_mem(xmm, Mem::base(Reg::Rbp, -(var.offset as i32))),
            }
        }
    }

    /// Store `xmm` into a scalar `real` variable, through the pointer when it
    /// is a `mut` parameter.
    pub(crate) fn store_real_var(&mut self, var: &VarInfo, xmm: u8) {
        if var.param_out {
            self.load_slot(var.offset, Reg::R8);
            self.c.asm.movsd_mem_xmm(Mem::base(Reg::R8, 0), xmm);
        } else {
            match var.reg {
                Some(pr) => self.c.asm.movq_r_xmm(pr, xmm),
                None => self
                    .c
                    .asm
                    .movsd_mem_xmm(Mem::base(Reg::Rbp, -(var.offset as i32)), xmm),
            }
        }
    }

    pub(crate) fn array_base(&mut self, var: &VarInfo, reg: Reg) {
        if let Some(label) = &var.const_label {
            let label = label.clone();
            self.c.asm.lea(reg, Mem::rip(&label));
            return;
        }
        let mem = Mem::base(Reg::Rbp, -(var.offset as i32));
        if var.param_array {
            self.c.asm.mov_rm(reg, mem);
        } else {
            self.c.asm.lea(reg, mem);
        }
    }

    /// Force a pinned scalar back to its stack slot for the rest of the
    /// function. Called after `&name` so writes through the resulting pointer
    /// are visible to later reads. The caller spills the register first
    /// (`materialize_for_out`); the register stays reserved but unused.
    pub(crate) fn demote_pinned(&mut self, name: &str) {
        for scope in self.scopes.iter_mut().rev() {
            if let Some(v) = scope.get_mut(name) {
                v.reg = None;
                return;
            }
        }
    }

    pub(crate) fn var_ty(&self, v: &Option<VarInfo>) -> Option<Type> {
        v.as_ref().map(|x| x.ty.clone())
    }
}
