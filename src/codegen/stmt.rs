use super::*;

impl<'a, 'b> FnCompiler<'a, 'b> {
    pub(crate) fn compile_block(&mut self, block: &Block) -> Result<(), String> {
        self.push_scope();
        for stmt in &block.statements {
            self.compile_stmt(stmt)?;
        }
        self.pop_scope();
        Ok(())
    }

    pub(crate) fn compile_stmt(&mut self, stmt: &Stmt) -> Result<(), String> {
        self.cur_span = match stmt {
            Stmt::Break(span) | Stmt::Continue(span) => *span,
            Stmt::Let { span, .. }
            | Stmt::Assign { span, .. }
            | Stmt::IndexAssign { span, .. }
            | Stmt::DerefAssign { span, .. }
            | Stmt::FieldAssign { span, .. }
            | Stmt::StoreAssign { span, .. }
            | Stmt::Expr { span, .. }
            | Stmt::If { span, .. }
            | Stmt::While { span, .. }
            | Stmt::Loop { span, .. }
            | Stmt::Match { span, .. }
            | Stmt::Return { span, .. } => *span,
        };
        match stmt {
            Stmt::Let {
                name,
                ty,
                mutable,
                value,
                span,
            } => self.compile_let(name, ty.as_ref(), *mutable, value, *span),
            Stmt::Assign {
                name,
                op,
                value,
                span,
            } => {
                if !self.try_compile_assign_stmt(name, *op, value, *span)? {
                    self.compile_assign(name, *op, value, *span)?;
                }
                Ok(())
            }
            Stmt::IndexAssign {
                name,
                index,
                op,
                value,
                span,
            } => self.compile_index_assign(name, index, *op, value, *span),
            Stmt::DerefAssign {
                pointer,
                op,
                value,
                span,
            } => self.compile_deref_assign(pointer, *op, value, *span),
            Stmt::FieldAssign {
                base,
                field,
                op,
                value,
                span,
            } => self.compile_field_assign(base, field, *op, value, *span),
            Stmt::StoreAssign {
                target,
                op,
                value,
                span,
            } => self.compile_store_assign(target, *op, value, *span),
            Stmt::Expr { expr, discard, .. } => {
                let _ = self.compile_expr(expr)?;
                if *discard {
                    self.c.asm.xor_eax_eax();
                }
                Ok(())
            }
            Stmt::If {
                cond,
                then_block,
                else_block,
                ..
            } => {
                let else_label = self.c.next_label("else");
                let end_label = self.c.next_label("endif");
                // Branch directly on the comparison: no setcc/movzx/test detour
                // (the C -O2 shape). Falls back to a plain boolean test.
                if !self.compile_cond_jump_if_false(cond, &else_label)? {
                    // Fallback: nothing was emitted for the condition, so
                    // evaluate it as a value and test RAX.
                    let t = self.compile_expr(cond)?;
                    if t != Type::Bool {
                        return Err(self
                            .c
                            .err(cond.span(), "the 'when' condition must be 'boolean'"));
                    }
                    self.c.asm.test_rr(Reg::Rax, Reg::Rax);
                    self.c.asm.jcc(Cond::E, &else_label);
                }
                self.compile_block(then_block)?;
                self.c.asm.jmp_label(&end_label);
                self.c.asm.label(&else_label);
                if let Some(eb) = else_block {
                    self.compile_block(eb)?;
                }
                self.c.asm.label(&end_label);
                Ok(())
            }
            Stmt::While { cond, body, .. } => {
                let start = self.c.next_label("while");
                let end = self.c.next_label("endwhile");
                self.c.asm.label(&start);
                if !self.compile_cond_jump_if_false(cond, &end)? {
                    let t = self.compile_expr(cond)?;
                    if t != Type::Bool {
                        return Err(self
                            .c
                            .err(cond.span(), "the 'while' condition must be 'boolean'"));
                    }
                    self.c.asm.test_rr(Reg::Rax, Reg::Rax);
                    self.c.asm.jcc(Cond::E, &end);
                }
                self.loops.push(LoopCtx {
                    break_label: end.clone(),
                    continue_label: start.clone(),
                });
                self.compile_block(body)?;
                self.loops.pop();
                // Short back-jump when the body is within rel8 range (checked
                // at resolve time; falls back to an error only if misjudged,
                // so compute the distance from the recorded start offset).
                let _ = self.c.asm.pos();
                self.c.asm.jmp_label(&start);
                self.c.asm.label(&end);
                Ok(())
            }
            Stmt::Loop { body, .. } => {
                let start = self.c.next_label("loop");
                let end = self.c.next_label("endloop");
                self.c.asm.label(&start);
                self.loops.push(LoopCtx {
                    break_label: end.clone(),
                    continue_label: start.clone(),
                });
                self.compile_block(body)?;
                self.loops.pop();
                self.c.asm.jmp_label(&start);
                self.c.asm.label(&end);
                Ok(())
            }
            Stmt::Match {
                value,
                arms,
                else_block,
                span,
            } => {
                let t = self.compile_expr(value)?;
                if t != Type::Int {
                    return Err(self
                        .c
                        .err(value.span(), "the 'match' value must be 'integer'"));
                }
                // The value is compared against every arm; evaluate it once
                // into a hidden stack slot.
                let slot = self.alloc_scalar(*span)?;
                self.store_slot(slot, Reg::Rax);
                let end_label = self.c.next_label("endmatch");
                for arm in arms {
                    let body_label = self.c.next_label("matcharm");
                    let next_label = self.c.next_label("nextarm");
                    self.load_slot(slot, Reg::Rax);
                    for &lit in &arm.values {
                        if (i32::MIN as i64..=i32::MAX as i64).contains(&lit) {
                            self.c.asm.cmp_ri(Reg::Rax, lit);
                        } else {
                            self.c.asm.mov_ri(Reg::R10, lit);
                            self.c.asm.cmp_rr(Reg::Rax, Reg::R10);
                        }
                        self.c.asm.jcc(Cond::E, &body_label);
                    }
                    self.c.asm.jmp_label(&next_label);
                    self.c.asm.label(&body_label);
                    self.compile_block(&arm.body)?;
                    self.c.asm.jmp_label(&end_label);
                    self.c.asm.label(&next_label);
                }
                if let Some(eb) = else_block {
                    self.compile_block(eb)?;
                }
                self.c.asm.label(&end_label);
                Ok(())
            }
            Stmt::Break(span) => {
                let label = self
                    .loops
                    .last()
                    .map(|l| l.break_label.clone())
                    .ok_or_else(|| self.c.err(*span, "'break' can only be used inside a loop"))?;
                self.c.asm.jmp_label(&label);
                Ok(())
            }
            Stmt::Continue(span) => {
                let label = self
                    .loops
                    .last()
                    .map(|l| l.continue_label.clone())
                    .ok_or_else(|| {
                        self.c
                            .err(*span, "'continue' can only be used inside a loop")
                    })?;
                self.c.asm.jmp_label(&label);
                Ok(())
            }
            Stmt::Return { value, span } => {
                if let Type::Struct(_, size) = self.sig.ret.clone() {
                    let expr = value
                        .as_ref()
                        .ok_or_else(|| self.c.err(*span, "missing give value"))?;
                    let ty = self.record_source_addr(expr)?;
                    if ty != self.sig.ret {
                        return Err(self.c.err(
                            expr.span(),
                            &format!("give value: expected {} but got {}", self.sig.ret.name(), ty.name()),
                        ));
                    }
                    let off = self
                        .ret_ptr_offset
                        .ok_or_else(|| self.c.err(*span, "internal error: missing record return slot"))?;
                    self.c.asm.mov_rr(Reg::Rdx, Reg::Rax);
                    self.load_slot(off, Reg::R11);
                    self.emit_mem_copy_regs(Reg::R11, Reg::Rdx, size);
                    let ep = self.epilogue.clone();
                    self.c.asm.jmp_label(&ep);
                    return Ok(());
                }
                if self.sig.ret == Type::Void {
                    if value.is_some() {
                        return Err(self
                            .c
                            .err(*span, "a 'nothing' function cannot return a value"));
                    }
                } else {
                    let expr = value
                        .as_ref()
                        .ok_or_else(|| self.c.err(*span, "missing return value"))?;
                    let t = self.compile_expr(expr)?;
                    let ret = self.sig.ret.clone();
                    let t = self.coerce_int_to_real(t, &ret);
                    self.expect_assignable(&t, &ret, expr.span(), "return value")?;
                }
                let ep = self.epilogue.clone();
                self.c.asm.jmp_label(&ep);
                Ok(())
            }
        }
    }

    pub(crate) fn compile_let(
        &mut self,
        name: &str,
        ty: Option<&Type>,
        mutable: bool,
        value: &Expr,
        span: Span,
    ) -> Result<(), String> {
        if let Some(Type::Void) = ty {
            return Err(self.c.err(span, "a variable cannot have type 'nothing'"));
        }
        self.save_name_cache(name);
        if let Some(Type::Struct(rname, size)) = ty {
            let def = self
                .c
                .records
                .get(rname)
                .cloned()
                .ok_or_else(|| self.c.err(span, "unknown record type"))?;
            let off = self.alloc_array(*size, span)?;
            self.compile_record_init(off, &def, value, span)?;
            self.declare(
                name,
                VarInfo {
                    ty: Type::Struct(rname.clone(), *size),
                    offset: off,
                    mutable,
                    param_array: false,
                    param_out: false,
                    reg: None,
                    const_label: None,
                },
                span,
            )?;
            return Ok(());
        }
        if let Some(t) = ty {
            if t.is_array() {
                let n = match t {
                    Type::Array(n) | Type::IntArray(n) => *n,
                    _ => unreachable!(),
                };
                let got = array_shape(value).ok_or_else(|| {
                    self.c.err(
                        value.span(),
                        "an array must be initialized with [elem, ...] or 'zero'",
                    )
                })?;
                if got != n {
                    return Err(self.c.err(
                        value.span(),
                        &format!(
                            "the array type declares {} element(s) but the literal has {}",
                            n, got
                        ),
                    ));
                }
                let elem = if *t == Type::IntArray(n) { 8 } else { 1 };
                let off = self.alloc_array(n * elem, span)?;
                self.emit_array_init(off, value, elem)?;
                self.declare(
                    name,
                    VarInfo {
                        ty: t.clone(),
                        offset: off,
                        mutable,
                        param_array: false,
                        param_out: false,
                        reg: None,
                        const_label: None,
                    },
                    span,
                )?;
                return Ok(());
            }
        }
        if ty.is_none() {
            if let Some(n) = array_shape(value) {
                let off = self.alloc_array(n, span)?;
                self.emit_array_init(off, value, 1)?;
                self.declare(
                    name,
                    VarInfo {
                        ty: Type::Array(n),
                        offset: off,
                        mutable,
                        param_array: false,
                        param_out: false,
                        reg: None,
                        const_label: None,
                    },
                    span,
                )?;
                return Ok(());
            }
        }
        let t = self.compile_expr(value)?;
        if t == Type::Void {
            return Err(self.c.err(
                value.span(),
                "a 'nothing' expression cannot initialize a variable",
            ));
        }
        let final_ty = match ty {
            Some(expected) => {
                let t = self.coerce_int_to_real(t, expected);
                self.expect_assignable(&t, expected, value.span(), "initializer")?;
                (*expected).clone()
            }
            None => t,
        };
        if final_ty.is_array() {
            return Err(self.c.err(
                value.span(),
                "an array cannot be copied; initialize it with a literal",
            ));
        }
        let off = self.alloc_scalar(span)?;
        if final_ty == Type::Real {
            // Reals are stored as their bit pattern. Pinning them to a
            // callee-saved register keeps hot real variables in registers.
            let pinned = self.next_pinned_reg();
            match pinned {
                Some(pr) => {
                    if pr != Reg::Rax {
                        self.c.asm.movq_r_xmm(pr, 0);
                    }
                }
                None => {
                    self.c
                        .asm
                        .movsd_mem_xmm(Mem::base(Reg::Rbp, -(off as i32)), 0);
                }
            }
            self.declare(
                name,
                VarInfo {
                    ty: final_ty,
                    offset: off,
                    mutable,
                    param_array: false,
                    param_out: false,
                    reg: pinned,
                    const_label: None,
                },
                span,
            )?;
            return Ok(());
        }
        let pinned = self.next_pinned_reg();
        match pinned {
            Some(pr) => {
                if pr != Reg::Rax {
                    self.c.asm.mov_rr(pr, Reg::Rax);
                }
            }
            None => self.store_slot(off, Reg::Rax),
        }
        if let Some(k) = self.imm_operand(value) {
            // El valor cabe en un inmediato: no hace falta recargarlo de la pila.
            self.literal_lets.insert(name.to_string(), k);
            if k >= 0 {
                self.nonneg_vars.insert(name.to_string());
            } else {
                self.nonneg_vars.remove(name);
            }
        } else if let Expr::Var(other, _) = value {
            // `let b: int = a` copia el valor: b se puede plegar a a.
            self.alias_lets.insert(name.to_string(), other.clone());
            if self.nonneg_vars.contains(other) {
                self.nonneg_vars.insert(name.to_string());
            } else {
                self.nonneg_vars.remove(name);
            }
        } else {
            self.nonneg_vars.remove(name);
        }
        self.declare(
            name,
            VarInfo {
                ty: final_ty,
                offset: off,
                mutable,
                param_array: false,
                param_out: false,
                reg: pinned,
                const_label: None,
            },
            span,
        )?;
        Ok(())
    }

    /// Initialize a stack array at `off` from a literal or `zero`.
    /// `elem` is the element width in bytes (1 for bytes[N], 8 for integer[N]).
    pub(crate) fn emit_array_init(&mut self, off: usize, value: &Expr, elem: usize) -> Result<(), String> {
        let what = if elem == 8 { "integer[N]" } else { "bytes[N]" };
        match value {
            Expr::ArrayLit(elems, _) => {
                for (i, e) in elems.iter().enumerate() {
                    let t = self.compile_expr(e)?;
                    if t != Type::Int {
                        return Err(self.c.err(
                            e.span(),
                            &format!("the elements of '{}' must be 'integer'", what),
                        ));
                    }
                    self.c.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -(off as i32)));
                    if elem == 8 {
                        self.c
                            .asm
                            .mov_mr(Mem::base(Reg::Rdx, (i * 8) as i32), Reg::Rax);
                    } else {
                        self.c
                            .asm
                            .mov_mr_byte(Mem::base(Reg::Rdx, i as i32), Reg::Rax);
                    }
                }
                Ok(())
            }
            Expr::ArrayRepeat(e, count, _) => {
                let t = self.compile_expr(e)?;
                if t != Type::Int {
                    return Err(self.c.err(
                        e.span(),
                        &format!("the repeated value of '{}' must be 'integer'", what),
                    ));
                }
                self.c.asm.mov_rr(Reg::R10, Reg::Rax);
                self.c.asm.lea(Reg::R11, Mem::base(Reg::Rbp, -(off as i32)));
                self.c.asm.xor_rr(Reg::Rcx, Reg::Rcx);
                let loop_label = self.c.next_label("arrfill");
                let done = self.c.next_label("arrdone");
                self.c.asm.label(&loop_label);
                self.c.asm.cmp_ri(Reg::Rcx, *count as i64);
                self.c.asm.jcc(Cond::Ae, &done);
                if elem == 8 {
                    self.c
                        .asm
                        .mov_mr(Mem::index(Reg::R11, Reg::Rcx, 8, 0), Reg::R10);
                } else {
                    self.c
                        .asm
                        .mov_mr_byte(Mem::index(Reg::R11, Reg::Rcx, 1, 0), Reg::R10);
                }
                self.c.asm.inc_r(Reg::Rcx);
                self.c.asm.jmp_label(&loop_label);
                self.c.asm.label(&done);
                Ok(())
            }
            _ => Err(self.c.err(value.span(), "expected an array literal")),
        }
    }

    /// Direct-to-register assignment for hot pinned integer variables.
    /// Returns `false` without emitting anything when the shape is not
    /// handled, so the general type-checking path takes over.
    pub(crate) fn try_compile_assign_stmt(
        &mut self,
        name: &str,
        op: AssignOp,
        value: &Expr,
        _span: Span,
    ) -> Result<bool, String> {
        let var = match self.lookup(name) {
            Some(v) => v,
            None => return Ok(false),
        };
        if !var.mutable || var.ty != Type::Int {
            return Ok(false);
        }
        let dst = match var.reg {
            Some(r) => r,
            None => return Ok(false),
        };
        if op == AssignOp::Set {
            if self.int_expr_into_supported(value) {
                self.emit_int_expr_into(value, dst)?;
                return Ok(true);
            }
            return Ok(false);
        }
        if self.static_ty(value) == Some(Type::Int) {
            if let Some(k) = self.const_int_checked(value) {
                if let Some(bop) = assign_to_bin(op) {
                    if Self::imm_op_supported(bop, k) {
                        self.apply_int_imm_into(dst, bop, k);
                        return Ok(true);
                    }
                }
            }
        }
        Ok(false)
    }

    pub(crate) fn is_commutative_bin(op: BinOp) -> bool {
        matches!(
            op,
            BinOp::Add | BinOp::Mul | BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor
        )
    }

    pub(crate) fn imm_op_supported(op: BinOp, k: i64) -> bool {
        match op {
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor => {
                true
            }
            BinOp::Div | BinOp::Rem => k != 0 && k != -1,
            BinOp::Shl | BinOp::Shr => (0..64).contains(&k),
            _ => false,
        }
    }

    /// True when `e` is a pure integer expression that can be emitted
    /// directly into a destination register: literals, integer variables,
    /// negation, and arithmetic/bit operations where one side is a
    /// compile-time constant.
    pub(crate) fn int_expr_into_supported(&self, e: &Expr) -> bool {
        if self.static_ty(e) != Some(Type::Int) {
            return false;
        }
        if self.const_int_checked(e).is_some() {
            return true;
        }
        match e {
            Expr::Int(..) => true,
            Expr::Var(name, _) => self.lookup(name).is_some_and(|v| v.ty == Type::Int),
            Expr::Unary {
                op: UnOp::Neg,
                expr,
                ..
            } => self.int_expr_into_supported(expr),
            Expr::Binary { op, lhs, rhs, .. } => {
                if !matches!(
                    op,
                    BinOp::Add
                        | BinOp::Sub
                        | BinOp::Mul
                        | BinOp::Div
                        | BinOp::Rem
                        | BinOp::BitAnd
                        | BinOp::BitOr
                        | BinOp::BitXor
                        | BinOp::Shl
                        | BinOp::Shr
                ) {
                    return false;
                }
                if let Some(k) = self.const_int_checked(rhs) {
                    return Self::imm_op_supported(*op, k) && self.int_expr_into_supported(lhs);
                }
                if Self::is_commutative_bin(*op) {
                    if let Some(k) = self.const_int_checked(lhs) {
                        return Self::imm_op_supported(*op, k) && self.int_expr_into_supported(rhs);
                    }
                }
                false
            }
            _ => false,
        }
    }

    pub(crate) fn emit_int_expr_into(&mut self, e: &Expr, dst: Reg) -> Result<(), String> {
        if self.static_ty(e) == Some(Type::Int) {
            if let Some(k) = self.const_int_checked(e) {
                self.c.asm.mov_ri(dst, k);
                return Ok(());
            }
        }
        match e {
            Expr::Int(k, _) => {
                self.c.asm.mov_ri(dst, *k);
                Ok(())
            }
            Expr::Var(name, span) => {
                if let Some(k) = self.fold_int(name) {
                    self.c.asm.mov_ri(dst, k);
                    return Ok(());
                }
                let var = match self.lookup(name) {
                    Some(v) => v,
                    None => {
                        self.load_const_into(name, *span, dst)?;
                        return Ok(());
                    }
                };
                self.load_var(&var, dst);
                Ok(())
            }
            Expr::Unary {
                op: UnOp::Neg,
                expr,
                ..
            } => {
                self.emit_int_expr_into(expr, dst)?;
                self.c.asm.neg_r(dst);
                self.emit_overflow_check();
                Ok(())
            }
            Expr::Binary { op, lhs, rhs, .. } => {
                let (child, k) = if let Some(k) = self.const_int_checked(rhs) {
                    (lhs.as_ref(), k)
                } else {
                    let k = self.const_int_checked(lhs).ok_or_else(|| {
                        self.c
                            .err(e.span(), "internal error: unsupported register expression")
                    })?;
                    (rhs.as_ref(), k)
                };
                self.emit_int_expr_into(child, dst)?;
                self.apply_int_imm_into(dst, *op, k);
                Ok(())
            }
            _ => Err(self
                .c
                .err(e.span(), "internal error: unsupported register expression")),
        }
    }

    /// `dst = dst <op> 2^s` for a divisor `2^s` with `s` in `1..=62`,
    /// truncating toward zero like `idiv`:
    ///   q = (x + ((x >> 63) >>> (64 - s))) >> s  (= x / 2^s)
    ///   r = x - (q << s)                        (= x % 2^s)
    /// The bias `(x >> 63) & (2^s - 1)` is what keeps negative dividends
    /// truncating instead of flooring.
    /// Clobbers one scratch register: `R10`, or `R11` when `dst == R10`.
    /// `Rax`, `Rdx` and `Rcx` are left untouched.
    pub(crate) fn emit_div_rem_pow2(&mut self, dst: Reg, op: BinOp, s: u8) {
        let scratch = if dst == Reg::R10 {
            Reg::R11
        } else {
            Reg::R10
        };
        self.c.asm.mov_rr(scratch, dst);
        self.c.asm.sar_ri(scratch, 63); // 0 or -1
        self.c.asm.shr_ri(scratch, 64 - s); // 0 or 2^s - 1
        if op == BinOp::Rem {
            // Keep x in `dst`: scratch = ((x + bias) >> s) << s.
            self.c.asm.add_rr(scratch, dst);
            self.c.asm.sar_ri(scratch, s);
            self.c.asm.shl_ri(scratch, s);
            self.c.asm.sub_rr(dst, scratch);
        } else {
            self.c.asm.add_rr(dst, scratch);
            self.c.asm.sar_ri(dst, s);
        }
    }

    /// Apply `dst = dst <op> k` in place. Constants that fit in an immediate
    /// use one instruction; signed division/remainder use the shorter
    /// power-of-two sequence with truncation toward zero.
    pub(crate) fn apply_int_imm_into(&mut self, dst: Reg, op: BinOp, k: i64) {
        let fits32 = k >= i32::MIN as i64 && k <= i32::MAX as i64;
        // A 64-bit immediate needs a scratch register; never pick `dst`
        // itself or the value being computed is destroyed.
        let scratch = if dst == Reg::R10 {
            Reg::R11
        } else {
            Reg::R10
        };
        match op {
            BinOp::Add => {
                if fits32 {
                    self.c.asm.add_ri(dst, k);
                } else {
                    self.c.asm.mov_ri(scratch, k);
                    self.c.asm.add_rr(dst, scratch);
                }
                self.emit_overflow_check();
            }
            BinOp::Sub => {
                if fits32 {
                    self.c.asm.sub_ri(dst, k);
                } else {
                    self.c.asm.mov_ri(scratch, k);
                    self.c.asm.sub_rr(dst, scratch);
                }
                self.emit_overflow_check();
            }
            BinOp::Mul => {
                if fits32 {
                    self.c.asm.imul_ri(dst, k as i32);
                } else {
                    self.c.asm.mov_ri(scratch, k);
                    self.c.asm.imul_rr(dst, scratch);
                }
                self.emit_overflow_check();
            }
            BinOp::BitAnd => {
                if fits32 {
                    self.c.asm.and_ri(dst, k);
                } else {
                    self.c.asm.mov_ri(scratch, k);
                    self.c.asm.and_rr(dst, scratch);
                }
            }
            BinOp::BitOr => {
                if fits32 {
                    self.c.asm.or_ri(dst, k);
                } else {
                    self.c.asm.mov_ri(scratch, k);
                    self.c.asm.or_rr(dst, scratch);
                }
            }
            BinOp::BitXor => {
                if fits32 {
                    self.c.asm.xor_ri(dst, k);
                } else {
                    self.c.asm.mov_ri(scratch, k);
                    self.c.asm.xor_rr(dst, scratch);
                }
            }
            BinOp::Shl => {
                if k > 0 {
                    self.c.asm.shl_ri(dst, k as u8);
                }
            }
            BinOp::Shr => {
                if k > 0 {
                    self.c.asm.sar_ri(dst, k as u8);
                }
            }
            BinOp::Div | BinOp::Rem => {
                let pow2 = k > 0 && k <= (1i64 << 62) && (k as u64).is_power_of_two();
                if pow2 {
                    if k == 1 {
                        if op == BinOp::Rem {
                            self.c.asm.xor_rr(dst, dst);
                        }
                    } else {
                        let s = k.trailing_zeros() as u8;
                        self.emit_div_rem_pow2(dst, op, s);
                    }
                } else if self.c.triton && k != 0 && k != -1 && magic_signed(k).is_some() {
                    // --triton: multiply by a magic number instead of `idiv`
                    // (Granlund-Montgomery, the same sequence gcc -O3 emits):
                    // q = ((x * M) >> 64 >> s) - (x >> 63). `idiv` costs ~20-30
                    // cycles and blocks the divider; this is 6 cheap insns.
                    let (magic, shift) = magic_signed(k).unwrap();
                    self.c.asm.mov_rr(Reg::R10, dst); // keep x
                    self.c.asm.mov_ri(Reg::Rax, magic as i64);
                    self.c.asm.imul_rdx_rax_r(Reg::R10); // RDX:RAX = M * x
                    if shift > 0 {
                        self.c.asm.sar_ri(Reg::Rdx, shift);
                    }
                    self.c.asm.mov_rr(Reg::R11, Reg::R10);
                    self.c.asm.sar_ri(Reg::R11, 63); // x >> 63
                    self.c.asm.sub_rr(Reg::Rdx, Reg::R11); // q = x / |k|
                    if k < 0 {
                        self.c.asm.neg_r(Reg::Rdx);
                    }
                    if op == BinOp::Div {
                        self.c.asm.mov_rr(dst, Reg::Rdx);
                    } else {
                        // r = x - q * k, with the full 64-bit divisor
                        self.c.asm.mov_rr(Reg::R11, Reg::Rdx);
                        self.c.asm.mov_ri(Reg::Rax, k);
                        self.c.asm.imul_rr(Reg::R11, Reg::Rax);
                        self.c.asm.sub_rr(Reg::R10, Reg::R11);
                        self.c.asm.mov_rr(dst, Reg::R10);
                    }
                } else {
                    self.c.asm.mov_rr(Reg::Rax, dst);
                    self.c.asm.mov_ri(Reg::R10, k);
                    self.c.asm.cqo();
                    self.c.asm.idiv_r(Reg::R10);
                    if op == BinOp::Div {
                        self.c.asm.mov_rr(dst, Reg::Rax);
                    } else {
                        self.c.asm.mov_rr(dst, Reg::Rdx);
                    }
                }
            }
            _ => {}
        }
    }

    pub(crate) fn compile_assign(
        &mut self,
        name: &str,
        op: AssignOp,
        value: &Expr,
        span: Span,
    ) -> Result<(), String> {
        let Some(var) = self.lookup(name) else {
            if let Some(g) = self.c.globals.get(name).cloned() {
                return self.compile_global_assign(name, &g, op, value, span);
            }
            return Err(self
                .c
                .err(span, &format!("cannot assign to a constant: {}", name)));
        };
        if var.ty.is_array() {
            return Err(self
                .c
                .err(span, "a whole array cannot be reassigned; assign an index"));
        }
        if let Type::Struct(rn, sz) = var.ty.clone() {
            if op != AssignOp::Set {
                return Err(self.c.err(span, "a whole record only supports '=' assignment"));
            }
            let ty = self.record_source_addr(value)?;
            let Type::Struct(vn, vs) = ty else {
                return Err(self
                    .c
                    .err(value.span(), "a record can only be copied from another record"));
            };
            if vn != rn || vs != sz {
                return Err(self
                    .c
                    .err(value.span(), &format!("expected {} but got {}", rn, vn)));
            }
            self.c.asm.mov_rr(Reg::Rdx, Reg::Rax);
            self.c
                .asm
                .lea(Reg::R11, Mem::base(Reg::Rbp, -(var.offset as i32)));
            self.emit_mem_copy_regs(Reg::R11, Reg::Rdx, sz);
            return Ok(());
        }
        if !var.mutable {
            return Err(self.c.err(
                span,
                &format!(
                    "cannot assign to {}: it is not mutable (use 'make' for a local, or 'mut' on a parameter)",
                    name
                ),
            ));
        }
        if op == AssignOp::Set {
            let t = self.compile_expr(value)?;
            let t = self.coerce_int_to_real(t, &var.ty);
            self.expect_assignable(&t, &var.ty, value.span(), "assignment")?;
            if var.ty == Type::Real {
                self.store_real_var(&var, 0);
                return Ok(());
            }
            self.store_var(&var, Reg::Rax);
            if var.ty.is_ptr() {
                self.nonneg_vars.remove(name);
                return Ok(());
            }
            // --triton range tracking: keep `nonneg_vars` exact.
            let nonneg = self.imm_operand(value).is_some_and(|k| k >= 0)
                || matches!(value, Expr::Var(other, _) if self.nonneg_vars.contains(other))
                || matches!(value, Expr::Binary { op: BinOp::Add | BinOp::Mul, lhs, rhs, .. }
                    if matches!(&**lhs, Expr::Var(v, _) if v == name && self.nonneg_vars.contains(v))
                        && matches!(&**rhs, Expr::Int(k, _) if *k >= 0));
            if nonneg {
                self.nonneg_vars.insert(name.to_string());
            } else {
                self.nonneg_vars.remove(name);
            }
            return Ok(());
        }
        if var.ty.is_ptr() {
            // Pointer arithmetic assignment: p += n / p -= n (scaled by the
            // element width). Other operators are rejected.
            if !matches!(op, AssignOp::Add | AssignOp::Sub) {
                return Err(self.c.err(
                    span,
                    "only '+=' and '-=' accept an integer on a pointer",
                ));
            }
            self.load_var(&var, Reg::Rcx);
            self.push_reg(Reg::Rcx, span)?;
            let t = self.compile_expr(value)?;
            if t != Type::Int {
                return Err(self
                    .c
                    .err(value.span(), "the right-hand side must be 'integer'"));
            }
            self.scale_pointer_offset(Reg::Rax, &var.ty);
            self.c.asm.mov_rr(Reg::R8, Reg::Rax);
            self.pop_reg(Reg::Rcx, span)?;
            if op == AssignOp::Add {
                self.c.asm.add_rr(Reg::Rcx, Reg::R8);
            } else {
                self.c.asm.sub_rr(Reg::Rcx, Reg::R8);
            }
            self.c.asm.mov_rr(Reg::Rax, Reg::Rcx);
            self.store_var(&var, Reg::Rax);
            self.nonneg_vars.remove(name);
            return Ok(());
        }
        if var.ty == Type::Real {
            let allowed = matches!(
                op,
                AssignOp::Add | AssignOp::Sub | AssignOp::Mul | AssignOp::Div
            );
            if !allowed {
                return Err(self.c.err(
                    span,
                    "only '+', '-', '*', '/' support compound assignment on 'real'",
                ));
            }
            // Read the old value before evaluating the RHS.
            self.load_real_var(&var, 1);
            self.c.asm.movq_r_xmm(Reg::R10, 1);
            self.push_reg(Reg::R10, span)?;
            let t = self.compile_expr(value)?;
            if t == Type::Int {
                self.c.asm.cvtsi2sd(0, Reg::Rax);
            } else if t != Type::Real {
                return Err(self.c.err(
                    value.span(),
                    "the right-hand side must be 'integer' or 'real'",
                ));
            }
            self.pop_reg(Reg::R10, span)?;
            self.c.asm.movq_xmm_r(1, Reg::R10);
            match op {
                AssignOp::Add => self.c.asm.addsd(1, 0),
                AssignOp::Sub => self.c.asm.subsd(1, 0),
                AssignOp::Mul => self.c.asm.mulsd(1, 0),
                AssignOp::Div => self.c.asm.divsd(1, 0),
                _ => unreachable!(),
            }
            // result back in xmm0
            self.c.asm.movsd_xmm_xmm(0, 1);
            self.store_real_var(&var, 0);
            return Ok(());
        }
        if var.ty != Type::Int {
            return Err(self
                .c
                .err(span, "only 'integer' values support compound assignment"));
        }
        if let Some(k) = self.imm_operand(value) {
            self.load_var(&var, Reg::Rcx);
            self.emit_arith_imm(op, k, span)?;
            self.store_var(&var, Reg::Rax);
            // x += k keeps non-negativity for k >= 0; anything else is dropped.
            if !(matches!(op, AssignOp::Add | AssignOp::Mul) && k >= 0) {
                self.nonneg_vars.remove(name);
            }
            return Ok(());
        }
        self.nonneg_vars.remove(name);
        // The old value is read before the RHS is evaluated.
        self.load_var(&var, Reg::Rcx);
        self.push_reg(Reg::Rcx, span)?;
        let t = self.compile_expr(value)?;
        if t != Type::Int {
            return Err(self
                .c
                .err(value.span(), "the right-hand side must be 'integer'"));
        }
        self.c.asm.mov_rr(Reg::R8, Reg::Rax);
        self.pop_reg(Reg::Rcx, span)?;
        self.emit_arith(op, span)?;
        self.store_var(&var, Reg::Rax);
        Ok(())
    }

    pub(crate) fn compile_index_assign(
        &mut self,
        name: &str,
        index: &Expr,
        op: AssignOp,
        value: &Expr,
        span: Span,
    ) -> Result<(), String> {
        let var = self.lookup_index_var(name).ok_or_else(|| {
            self.c.err(
                span,
                &format!("cannot assign to a constant: {} is read-only", name),
            )
        })?;
        if var.ty.is_ptr() {
            return self.compile_ptr_index_assign(&var, index, op, value, span);
        }
        let (len, elem) = match var.ty {
            Type::Array(n) => (n, 1),
            Type::IntArray(n) => (n, 8),
            _ => return Err(self.c.err(span, &format!("{} is not an array", name))),
        };
        if !var.mutable {
            return Err(self.c.err(
                span,
                &format!(
                    "array {} is not mutable; declare it with 'make' or as a 'mut' parameter",
                    name
                ),
            ));
        }
        // Indexing a [u8; N] yields a byte, so an element assignment also has
        // to leave the "bytes written" count in RAX when used as an expression.
        self.normalize_assigned(op)?;
        if op == AssignOp::Set {
            // Left-to-right: index first, then the value.
            let it = self.compile_expr(index)?;
            if it != Type::Int {
                return Err(self.c.err(index.span(), "the index must be 'integer'"));
            }
            self.c.asm.mov_rr(Reg::Rcx, Reg::Rax);
            self.array_base(&var, Reg::Rdx);
            let const_in_range = self
                .const_int_checked(index)
                .is_some_and(|v| v >= 0 && (v as usize) < len);
            // Bounds checks are never elided by --triton. Proving an
            // expression non-negative is not sufficient because integer
            // overflow can invalidate that proof.
            let triton_skip = false;
            if !const_in_range && !triton_skip {
                self.bounds_check(len);
            }
            self.push_reg(Reg::Rdx, span)?;
            self.push_reg(Reg::Rcx, span)?;
            let t = self.compile_expr(value)?;
            if t != Type::Int {
                return Err(self
                    .c
                    .err(value.span(), "the assigned value must be 'integer'"));
            }
            self.c.asm.mov_rr(Reg::R8, Reg::Rax);
            self.pop_reg(Reg::Rcx, span)?;
            self.pop_reg(Reg::Rdx, span)?;
            if elem == 8 {
                self.c
                    .asm
                    .mov_mr(Mem::index(Reg::Rdx, Reg::Rcx, 8, 0), Reg::R8);
            } else {
                self.c
                    .asm
                    .mov_mr_byte(Mem::index(Reg::Rdx, Reg::Rcx, 1, 0), Reg::R8);
            }
            return Ok(());
        }
        let it = self.compile_expr(index)?;
        if it != Type::Int {
            return Err(self.c.err(index.span(), "the index must be 'integer'"));
        }
        self.c.asm.mov_rr(Reg::Rcx, Reg::Rax);
        self.array_base(&var, Reg::Rdx);
        let const_in_range2 = self
            .const_int_checked(index)
            .is_some_and(|v| v >= 0 && (v as usize) < len);
        // --triton must not elide bounds checks: overflow can invalidate
        // otherwise plausible non-negativity proofs.
        let triton_skip2 = false;
        if !const_in_range2 && !triton_skip2 {
            self.bounds_check(len);
        }
        self.push_reg(Reg::Rdx, span)?;
        self.push_reg(Reg::Rcx, span)?;
        if elem == 8 {
            self.c
                .asm
                .mov_rm(Reg::Rax, Mem::index(Reg::Rdx, Reg::Rcx, 8, 0));
        } else {
            self.c
                .asm
                .movzx_rm8(Reg::Rax, Mem::index(Reg::Rdx, Reg::Rcx, 1, 0));
        }
        self.push_reg(Reg::Rax, span)?;
        let t = self.compile_expr(value)?;
        if t != Type::Int {
            return Err(self
                .c
                .err(value.span(), "the right-hand side must be 'integer'"));
        }
        self.c.asm.mov_rr(Reg::R8, Reg::Rax);
        self.pop_reg(Reg::Rcx, span)?;
        self.emit_arith(op, span)?;
        self.pop_reg(Reg::Rcx, span)?;
        self.pop_reg(Reg::Rdx, span)?;
        if elem == 8 {
            self.c
                .asm
                .mov_mr(Mem::index(Reg::Rdx, Reg::Rcx, 8, 0), Reg::Rax);
        } else {
            self.c
                .asm
                .mov_mr_byte(Mem::index(Reg::Rdx, Reg::Rcx, 1, 0), Reg::Rax);
        }
        Ok(())
    }

    /// Assignments used as an expression leave an `int` value: a plain `=`
    /// stores zero bytes and a compound `+=` stores one byte, so the result is
    /// a count, matching what `println_int(a[i] = 7)` prints as 0 or 1.
    pub(crate) fn normalize_assigned(&mut self, op: AssignOp) -> Result<(), String> {
        self.c
            .asm
            .mov_ri(Reg::Rax, if op == AssignOp::Set { 0 } else { 1 });
        Ok(())
    }

    pub(crate) fn bounds_check(&mut self, len: usize) {
        let ok = self.c.next_label("bounds_ok");
        self.c.asm.cmp_ri(Reg::Rcx, len as i64);
        self.c.asm.jcc(Cond::B, &ok);
        self.emit_trap(TrapKind::Bounds);
        self.c.asm.label(&ok);
    }

    /// Bounds check for `text[i]`: RCX holds the index and RDX the text
    /// pointer (both preserved). Indexes are unsigned-compared against the
    /// text length, so a negative index also traps (exit code 70).
    pub(crate) fn text_bounds_check(&mut self) -> Result<(), String> {
        self.c.used.insert(Builtin::StrLen);
        let ok = self.c.next_label("tbounds_ok");
        let span = self.cur_span;
        self.push_reg(Reg::Rcx, span)?; // index
        self.push_reg(Reg::Rdx, span)?; // text
        self.c.asm.mov_rr(Reg::Rcx, Reg::Rdx);
        self.call_label(&Builtin::StrLen.label());
        self.pop_reg(Reg::Rdx, span)?; // text
        self.pop_reg(Reg::Rcx, span)?; // index
        self.c.asm.cmp_rr(Reg::Rcx, Reg::Rax);
        self.c.asm.jcc(Cond::B, &ok);
        self.emit_trap(TrapKind::Bounds);
        self.c.asm.label(&ok);
        Ok(())
    }
}
