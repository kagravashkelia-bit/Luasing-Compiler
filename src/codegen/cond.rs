use super::*;

impl<'a, 'b> FnCompiler<'a, 'b> {
    /// Emit code that jumps to `target` when `cond` is false, returning true
    /// when it handled the branch (direct comparison, no boolean materialized
    /// in RAX). Returns false (having emitted nothing) when the condition is
    /// not a simple side-effect-topology comparison / `and` / `or` / `not`,
    /// in which case the caller evaluates it as a value and tests RAX.
    /// Type errors are still reported here for the handled shapes.
    pub(crate) fn compile_cond_jump_if_false(&mut self, cond: &Expr, target: &str) -> Result<bool, String> {
        match cond {
            Expr::Binary { op, lhs, rhs, span } if matches!(op, BinOp::And | BinOp::Or) => {
                // `a and b` is false when either is false; jump out on the
                // first false side (short-circuit preserved). `a or b`
                // needs both false, so evaluate with inverted targets.
                if *op == BinOp::And {
                    if self.compile_cond_jump_if_false(lhs, target)? {
                        // lhs false -> whole condition false.
                    } else {
                        let t = self.compile_expr(lhs)?;
                        if t != Type::Bool {
                            return Err(self.c.err(lhs.span(), "the condition must be 'boolean'"));
                        }
                        self.c.asm.test_rr(Reg::Rax, Reg::Rax);
                        self.c.asm.jcc(Cond::E, target);
                    }
                    if !self.compile_cond_jump_if_false(rhs, target)? {
                        let t = self.compile_expr(rhs)?;
                        if t != Type::Bool {
                            return Err(self.c.err(rhs.span(), "the condition must be 'boolean'"));
                        }
                        self.c.asm.test_rr(Reg::Rax, Reg::Rax);
                        self.c.asm.jcc(Cond::E, target);
                    }
                    let _ = span;
                    return Ok(true);
                }
                // or: false only when BOTH are false. Evaluate lhs jumping to
                // a "true path" we skip; simplest correct shape: test lhs,
                // if true fall through to rhs-test-true handling by inverting:
                // we emit: if lhs true -> skip rhs test (jump to after); else
                // test rhs and jump-if-false to target.
                let after = self.c.next_label("or_true");
                if self.compile_cond_jump_if_true(lhs, &after)? {
                    // handled
                } else {
                    let t = self.compile_expr(lhs)?;
                    if t != Type::Bool {
                        return Err(self.c.err(lhs.span(), "the condition must be 'boolean'"));
                    }
                    self.c.asm.test_rr(Reg::Rax, Reg::Rax);
                    self.c.asm.jcc(Cond::Ne, &after);
                }
                if !self.compile_cond_jump_if_false(rhs, target)? {
                    let t = self.compile_expr(rhs)?;
                    if t != Type::Bool {
                        return Err(self.c.err(rhs.span(), "the condition must be 'boolean'"));
                    }
                    self.c.asm.test_rr(Reg::Rax, Reg::Rax);
                    self.c.asm.jcc(Cond::E, target);
                }
                self.c.asm.label(&after);
                Ok(true)
            }
            Expr::Unary {
                op: UnOp::Not,
                expr,
                ..
            } => {
                // `not c` is false exactly when c is true.
                if self.compile_cond_jump_if_true(expr, target)? {
                    return Ok(true);
                }
                let t = self.compile_expr(expr)?;
                if t != Type::Bool {
                    return Err(self.c.err(expr.span(), "the condition must be 'boolean'"));
                }
                self.c.asm.test_rr(Reg::Rax, Reg::Rax);
                self.c.asm.jcc(Cond::Ne, target);
                Ok(true)
            }
            Expr::Binary { op, lhs, rhs, span }
                if matches!(
                    op,
                    BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge | BinOp::Eq | BinOp::NotEq
                ) =>
            {
                self.compile_compare_jump_if_false(*op, lhs, rhs, *span, target)
            }
            _ => Ok(false),
        }
    }

    pub(crate) fn compile_cond_jump_if_true(&mut self, cond: &Expr, target: &str) -> Result<bool, String> {
        match cond {
            Expr::Binary { op, lhs, rhs, span }
                if matches!(
                    op,
                    BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge | BinOp::Eq | BinOp::NotEq
                ) =>
            {
                // Invert the comparison and reuse the false-jump: jump when NOT(cond).
                let inv = match op {
                    BinOp::Lt => BinOp::Ge,
                    BinOp::Le => BinOp::Gt,
                    BinOp::Gt => BinOp::Le,
                    BinOp::Ge => BinOp::Lt,
                    BinOp::Eq => BinOp::NotEq,
                    _ => BinOp::Eq,
                };
                self.compile_compare_jump_if_false(inv, lhs, rhs, *span, target)
            }
            Expr::Unary {
                op: UnOp::Not,
                expr,
                ..
            } => self.compile_cond_jump_if_false(expr, target),
            Expr::Binary {
                op: BinOp::Or,
                lhs,
                rhs,
                ..
            } => {
                let a = self.compile_cond_jump_if_true(lhs, target)?;
                if !a {
                    let t = self.compile_expr(lhs)?;
                    if t != Type::Bool {
                        return Err(self.c.err(lhs.span(), "the condition must be 'boolean'"));
                    }
                    self.c.asm.test_rr(Reg::Rax, Reg::Rax);
                    self.c.asm.jcc(Cond::Ne, target);
                }
                if !self.compile_cond_jump_if_true(rhs, target)? {
                    let t = self.compile_expr(rhs)?;
                    if t != Type::Bool {
                        return Err(self.c.err(rhs.span(), "the condition must be 'boolean'"));
                    }
                    self.c.asm.test_rr(Reg::Rax, Reg::Rax);
                    self.c.asm.jcc(Cond::Ne, target);
                }
                Ok(true)
            }
            Expr::Binary {
                op: BinOp::And,
                lhs,
                rhs,
                ..
            } => {
                // True only when both true: if lhs false jump over rhs test.
                let done = self.c.next_label("and_skip");
                if !self.compile_cond_jump_if_false(lhs, &done)? {
                    let t = self.compile_expr(lhs)?;
                    if t != Type::Bool {
                        return Err(self.c.err(lhs.span(), "the condition must be 'boolean'"));
                    }
                    self.c.asm.test_rr(Reg::Rax, Reg::Rax);
                    self.c.asm.jcc(Cond::E, &done);
                }
                let r = if self.compile_cond_jump_if_true(rhs, target)? {
                    true
                } else {
                    let t = self.compile_expr(rhs)?;
                    if t != Type::Bool {
                        return Err(self.c.err(rhs.span(), "the condition must be 'boolean'"));
                    }
                    self.c.asm.test_rr(Reg::Rax, Reg::Rax);
                    self.c.asm.jcc(Cond::Ne, target);
                    true
                };
                self.c.asm.label(&done);
                Ok(r)
            }
            _ => Ok(false),
        }
    }

    /// Direct compare-and-jump for `lhs <op> rhs` being false. Handles the
    /// cheap shapes (pinned var vs pinned var / immediate) without pushing
    /// anything: the common loop head becomes `cmp + jge`.
    pub(crate) fn compile_compare_jump_if_false(
        &mut self,
        op: BinOp,
        lhs: &Expr,
        rhs: &Expr,
        span: Span,
        target: &str,
    ) -> Result<bool, String> {
        let cond_false = match op {
            BinOp::Lt => Cond::Ge,
            BinOp::Le => Cond::G,
            BinOp::Gt => Cond::Le,
            BinOp::Ge => Cond::L,
            BinOp::Eq => Cond::Ne,
            BinOp::NotEq => Cond::E,
            _ => return Ok(false),
        };
        if self.try_compile_mod_zero_jump(op, lhs, rhs, target)? {
            return Ok(true);
        }
        // Fast path: both sides are plain variables (possibly pinned) or one
        // side is an immediate and the other a plain variable. No calls, no
        // side effects, evaluation order irrelevant.
        let lhs_var = match lhs {
            Expr::Var(n, _) => self.lookup(n),
            _ => None,
        };
        let rhs_var = match rhs {
            Expr::Var(n, _) => self.lookup(n),
            _ => None,
        };
        // A variable that folds to a compile-time literal (e.g. a `constant`)
        // is an immediate here too ÃƒÆ’Ã‚Â¢ÃƒÂ¢Ã¢â‚¬Å¡Ã‚Â¬ÃƒÂ¢Ã¢â€šÂ¬Ã‚Â pinned reads of it would be wrong if the
        // literal shadowed the register, so treat folded vars as immediates.
        let lhs_imm = self
            .imm_operand(lhs)
            .or_else(|| self.const_int_checked(lhs));
        let rhs_imm = self
            .imm_operand(rhs)
            .or_else(|| self.const_int_checked(rhs));
        let (lhs_var, rhs_var) = (
            if lhs_imm.is_some() { None } else { lhs_var },
            if rhs_imm.is_some() { None } else { rhs_var },
        );
        let simple = |e: &Expr, v: &Option<VarInfo>, imm: Option<i64>| -> bool {
            // Scalar Int/Bool only: text/array operands keep the general
            // path, which handles equality via __rt_streq and reports
            // mixed-type comparisons correctly.
            (v.is_some() && matches!(v.as_ref().unwrap().ty, Type::Int | Type::Bool))
                || imm.is_some()
                || matches!(e, Expr::Int(..) | Expr::Bool(..))
        };
        if !(simple(lhs, &lhs_var, lhs_imm) && simple(rhs, &rhs_var, rhs_imm) && self.depth == 0) {
            if self.depth != 0 {
                return Ok(false);
            }
            // Direct compare-and-jump for general scalar expressions
            // (array elements, arithmetic trees, calls). Avoids the
            // setcc/movzx/test detour of materializing a boolean in RAX.
            let lt = self.static_ty(lhs);
            let rt = self.static_ty(rhs);
            let equality = matches!(op, BinOp::Eq | BinOp::NotEq);
            if equality {
                if lt != rt || !matches!(lt, Some(Type::Int) | Some(Type::Bool)) {
                    return Ok(false);
                }
            } else if lt != Some(Type::Int) || rt != Some(Type::Int) {
                return Ok(false);
            }
            let rhs_const = self.const_int_checked(rhs);
            let lhs_const = self.const_int_checked(lhs);
            let emit_cmp_imm = |asm: &mut Asm, reg: Reg, k: i64| {
                if (-128..=127).contains(&k) {
                    asm.cmp_ri8(reg, k);
                } else if k >= i32::MIN as i64 && k <= i32::MAX as i64 {
                    asm.cmp_ri(reg, k);
                } else {
                    asm.mov_ri(Reg::R8, k);
                    asm.cmp_rr(reg, Reg::R8);
                }
            };
            if let Some(k) = rhs_const {
                // Folded constant variable (e.g. `const limit = 100`): the
                // compile-time value is what the program reads, not any
                // stack slot where the variable was initialized.
                let folded_var = matches!(lhs, Expr::Var(n, _) if self.fold_int(n).is_some());
                if folded_var {
                    self.c.asm.mov_ri(Reg::Rax, k);
                    emit_cmp_imm(&mut self.c.asm, Reg::Rax, k);
                    self.c.asm.jcc(cond_false, target);
                    return Ok(true);
                }
                let _ = self.compile_expr(lhs)?;
                emit_cmp_imm(&mut self.c.asm, Reg::Rax, k);
                self.c.asm.jcc(cond_false, target);
                return Ok(true);
            }
            if let Some(k) = lhs_const {
                let _ = self.compile_expr(rhs)?;
                emit_cmp_imm(&mut self.c.asm, Reg::Rax, k);
                let jf = match op {
                    BinOp::Lt => Cond::Le,
                    BinOp::Le => Cond::L,
                    BinOp::Gt => Cond::Ge,
                    BinOp::Ge => Cond::G,
                    BinOp::Eq => Cond::Ne,
                    BinOp::NotEq => Cond::E,
                    _ => Cond::E,
                };
                self.c.asm.jcc(jf, target);
                return Ok(true);
            }
            let _ = self.compile_expr(lhs)?;
            self.push_rax(span)?;
            let _ = self.compile_expr(rhs)?;
            self.c.asm.mov_rr(Reg::R8, Reg::Rax);
            self.pop_reg(Reg::Rcx, span)?;
            self.c.asm.cmp_rr(Reg::Rcx, Reg::R8);
            self.c.asm.jcc(cond_false, target);
            return Ok(true);
        }
        let is_cmp = matches!(op, BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge);
        // Emit: load both sides into scratch registers only when needed.
        let mut lhs_reg: Option<Reg> = None;
        let mut rhs_reg: Option<Reg> = None;
        if let (Some(var), None) = (&lhs_var, lhs_imm) {
            if let Some(pr) = var.reg {
                lhs_reg = Some(pr);
            } else {
                self.load_var(var, Reg::Rcx);
                lhs_reg = Some(Reg::Rcx);
            }
        }
        if let (Some(var), None) = (&rhs_var, rhs_imm) {
            if let Some(pr) = var.reg {
                rhs_reg = Some(if Some(pr) == lhs_reg { Reg::R8 } else { pr });
                if Some(pr) == lhs_reg {
                    self.c.asm.mov_rr(Reg::R8, pr);
                }
            } else {
                self.load_var(
                    var,
                    if lhs_reg == Some(Reg::Rcx) {
                        Reg::R8
                    } else {
                        Reg::Rcx
                    },
                );
                rhs_reg = Some(if lhs_reg == Some(Reg::Rcx) {
                    Reg::R8
                } else {
                    Reg::Rcx
                });
            }
        }
        match (lhs_reg, rhs_reg, lhs_imm, rhs_imm) {
            (Some(a), Some(b), _, _) => {
                if is_cmp
                    && (self.var_ty(&lhs_var) != Some(Type::Int)
                        || self.var_ty(&rhs_var) != Some(Type::Int))
                {
                    return Err(self
                        .c
                        .err(span, "ordering comparisons only accept 'integer'"));
                }
                if !is_cmp {
                    let l = self.var_ty(&lhs_var);
                    let r = self.var_ty(&rhs_var);
                    if l != r {
                        // bool vs int is still accepted, with a warning.
                        let mixed = (l == Some(Type::Bool) && r == Some(Type::Int))
                            || (l == Some(Type::Int) && r == Some(Type::Bool));
                        if !mixed {
                            return Err(self.c.err(
                                span,
                                "both sides of the comparison must have the same type",
                            ));
                        }
                        self.c.warn_deprecated(
                            span,
                            "comparing 'boolean' with 'integer' is deprecated; use the boolean directly",
                        );
                    }
                }
                self.c.asm.cmp_rr(a, b);
                self.c.asm.jcc(cond_false, target);
            }
            (Some(a), None, _, Some(k)) => {
                if is_cmp && self.var_ty(&lhs_var) != Some(Type::Int) {
                    return Err(self
                        .c
                        .err(span, "ordering comparisons only accept 'integer'"));
                }
                if !is_cmp {
                    // Comparing a boolean with an integer is deprecated (it
                    // used to be the only way: `file_exists(p) == 1`).
                    let k_ty = self.static_ty(rhs).unwrap_or(Type::Int);
                    if matches!(
                        (self.var_ty(&lhs_var), k_ty),
                        (Some(Type::Bool), Type::Int) | (Some(Type::Int), Type::Bool)
                    ) {
                        self.c.warn_deprecated(
                            span,
                            "comparing 'boolean' with 'integer' is deprecated; use the boolean directly",
                        );
                    }
                }
                if (-128..=127).contains(&k) {
                    self.c.asm.cmp_ri8(a, k);
                } else {
                    self.c.asm.cmp_ri(a, k);
                }
                self.c.asm.jcc(cond_false, target);
            }
            (None, Some(b), Some(k), _) => {
                // k <op> rhs  ==  rhs <inv-op> k ; jump-if-false on inverted op.
                let inv_false = match op {
                    BinOp::Lt => Cond::G,
                    BinOp::Le => Cond::A,
                    BinOp::Gt => Cond::Be,
                    BinOp::Ge => Cond::B,
                    BinOp::Eq => Cond::Ne,
                    BinOp::NotEq => Cond::E,
                    _ => Cond::E,
                };
                // cmp rhs, k sets flags for rhs vs k. Original false-cond on (k op rhs):
                // k<rhs false <=> k>=rhs <=> rhs<=k <=> cmp rhs,k -> Le. Use direct:
                let jf = match op {
                    BinOp::Lt => Cond::Le,
                    BinOp::Le => Cond::L,
                    BinOp::Gt => Cond::Ge,
                    BinOp::Ge => Cond::G,
                    BinOp::Eq => Cond::Ne,
                    BinOp::NotEq => Cond::E,
                    _ => inv_false,
                };
                if is_cmp && self.var_ty(&rhs_var) != Some(Type::Int) {
                    return Err(self
                        .c
                        .err(span, "ordering comparisons only accept 'integer'"));
                }
                if !is_cmp {
                    // k <op> boolean variable: also deprecated for int/bool.
                    let k_ty = self.static_ty(lhs).unwrap_or(Type::Int);
                    if matches!(
                        (k_ty, self.var_ty(&rhs_var)),
                        (Type::Int, Some(Type::Bool)) | (Type::Bool, Some(Type::Int))
                    ) {
                        self.c.warn_deprecated(
                            span,
                            "comparing 'boolean' with 'integer' is deprecated; use the boolean directly",
                        );
                    }
                }
                if (-128..=127).contains(&k) {
                    self.c.asm.cmp_ri8(b, k);
                } else {
                    self.c.asm.cmp_ri(b, k);
                }
                self.c.asm.jcc(jf, target);
            }
            (Some(a), None, _, None) => {
                let _ = a;
                return Ok(false);
            }
            (None, Some(_), None, _) => return Ok(false),
            _ => return Ok(false),
        }
        let _ = target;
        Ok(true)
    }

    /// Recognize `(x % power_of_two) == 0` / `!= 0` and branch directly on
    /// the low bits (`test reg, mask`), avoiding a full division sequence.
    pub(crate) fn try_compile_mod_zero_jump(
        &mut self,
        op: BinOp,
        lhs: &Expr,
        rhs: &Expr,
        target: &str,
    ) -> Result<bool, String> {
        if !matches!(op, BinOp::Eq | BinOp::NotEq) {
            return Ok(false);
        }
        let is_zero =
            |e: &Expr| self.const_int_checked(e) == Some(0) && self.static_ty(e) == Some(Type::Int);
        let mod_expr = if is_zero(rhs) {
            lhs
        } else if is_zero(lhs) {
            rhs
        } else {
            return Ok(false);
        };
        let (dividend, divisor) = match mod_expr {
            Expr::Binary {
                op: BinOp::Rem,
                lhs,
                rhs,
                ..
            } => (lhs.as_ref(), rhs.as_ref()),
            _ => return Ok(false),
        };
        if self.static_ty(dividend) != Some(Type::Int) || self.static_ty(divisor) != Some(Type::Int)
        {
            return Ok(false);
        }
        let m = match self.const_int_checked(divisor) {
            Some(m) if m > 0 && m <= (1i64 << 62) && (m as u64).is_power_of_two() => m,
            _ => return Ok(false),
        };
        let mask = m - 1;
        // Use the pinned register directly when the dividend is one.
        let mut used_reg: Option<Reg> = None;
        if let Expr::Var(name, _) = dividend {
            if self.fold_int(name).is_none() {
                if let Some(v) = self.lookup(name) {
                    if v.ty == Type::Int {
                        used_reg = v.reg;
                    }
                }
            }
        }
        let reg = match used_reg {
            Some(r) => r,
            None => {
                if self.int_expr_into_supported(dividend) {
                    // Bounded register tree: evaluate in R10 so the
                    // destination never aliases a pinned register used by
                    // the tree (which would clobber the source read).
                    self.emit_int_expr_into(dividend, Reg::R10)?;
                    Reg::R10
                } else {
                    let t = self.compile_expr(dividend)?;
                    if t != Type::Int {
                        return Err(self.c.err(
                            dividend.span(),
                            "arithmetic and bit operations only accept 'integer'",
                        ));
                    }
                    Reg::Rax
                }
            }
        };
        if mask <= i32::MAX as i64 {
            self.c.asm.test_ri(reg, mask);
        } else {
            self.c.asm.mov_ri(Reg::R11, mask);
            self.c.asm.test_rr(reg, Reg::R11);
        }
        let jump_false = if op == BinOp::Eq { Cond::Ne } else { Cond::E };
        self.c.asm.jcc(jump_false, target);
        Ok(true)
    }
}
