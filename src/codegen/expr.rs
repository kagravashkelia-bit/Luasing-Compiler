use super::*;

impl<'a, 'b> FnCompiler<'a, 'b> {
    /// Allow `integer` where a `real` is expected: convert the value in RAX
    /// to a double in XMM0. Returns the (possibly converted) actual type.
    pub(crate) fn coerce_int_to_real(&mut self, actual: Type, expected: &Type) -> Type {
        if actual == Type::Int && *expected == Type::Real {
            self.c.asm.cvtsi2sd(0, Reg::Rax);
            Type::Real
        } else {
            actual
        }
    }

    pub(crate) fn expect_type(
        &self,
        actual: &Type,
        expected: &Type,
        span: Span,
        what: &str,
    ) -> Result<(), String> {
        if actual == expected {
            return Ok(());
        }
        Err(self.c.err(
            span,
            &format!(
                "{}: expected {} but got {}",
                what,
                expected.name(),
                actual.name()
            ),
        ))
    }

    /// Pointer types are mutually compatible (like C's `void *` conversions),
    /// so any pointer expression can initialize or be returned as any pointer
    /// type. Task pointers are not: the `mut` flags of their parameters are
    /// part of the type, because a `mut` scalar parameter receives an address
    /// and writes back through it. A task pointer only matches the exact same
    /// signature; converting to or from `pointer` needs an explicit cast. All
    /// other types must match exactly.
    pub(crate) fn assignable(actual: &Type, expected: &Type) -> bool {
        actual == expected || matches!((actual, expected), (Type::Ptr(_), Type::Ptr(_)))
    }

    /// `assignable` plus the `null` literal: it is typed as a raw `pointer`,
    /// and it initializes, returns or is passed as any task-pointer type.
    pub(crate) fn assignable_value(actual: &Type, expected: &Type, value: &Expr) -> bool {
        Self::assignable(actual, expected)
            || (matches!(value, Expr::Null(..)) && expected.is_pointer_like())
            || (expected.is_fixed_int() && Self::literal_fits_fixed(value, expected))
    }

    /// Value of a literal integer expression (a plain integer literal or its
    /// unary negation), if the expression is one.
    pub(crate) fn literal_int_value(e: &Expr) -> Option<i128> {
        match e {
            Expr::Int(v, _) => Some(*v as i128),
            Expr::Unary { op: UnOp::Neg, expr, .. } => match &**expr {
                Expr::Int(v, _) => Some(-(*v as i128)),
                _ => None,
            },
            _ => None,
        }
    }

    /// True when `value` is an integer literal inside the range of the
    /// fixed-width type `ty`. Literals adopt the target fixed type; any
    /// non-literal value of a different integer type needs an explicit cast.
    pub(crate) fn literal_fits_fixed(value: &Expr, ty: &Type) -> bool {
        let Some((lo, hi)) = ty.fixed_range() else {
            return false;
        };
        match Self::literal_int_value(value) {
            Some(v) => v >= lo && v <= hi,
            None => false,
        }
    }

    /// Canonicalize RAX to a fixed-width type: sign-extend signed, zero-extend
    /// unsigned (no-op for the 64-bit ones).
    pub(crate) fn canonicalize_fixed(&mut self, ty: &Type) {
        let (bits, signed) = match ty {
            Type::I8 => (8u8, true),
            Type::U8 => (8, false),
            Type::I16 => (16, true),
            Type::U16 => (16, false),
            Type::I32 => (32, true),
            Type::U32 => (32, false),
            _ => return,
        };
        let shift = 64 - bits;
        self.c.asm.shl_ri(Reg::Rax, shift);
        if signed {
            self.c.asm.sar_ri(Reg::Rax, shift);
        } else {
            self.c.asm.shr_ri(Reg::Rax, shift);
        }
    }

    /// Store RAX into `mem` with the exact memory width of `ty`.
    pub(crate) fn store_typed(&mut self, mem: Mem, ty: &Type) {
        match ty {
            Type::Byte | Type::Bool | Type::I8 | Type::U8 => self.c.asm.mov_mr_byte(mem, Reg::Rax),
            Type::I16 | Type::U16 => self.c.asm.mov_mem16_reg(mem, Reg::Rax),
            Type::I32 | Type::U32 => self.c.asm.mov_mr32(mem, Reg::Rax),
            _ => self.c.asm.mov_mr(mem, Reg::Rax),
        }
    }

    /// Load a value of `ty` from `mem` into RAX with the exact width.
    pub(crate) fn load_typed_rax(&mut self, mem: Mem, ty: &Type) {
        match ty {
            Type::I8 => self.c.asm.movsx_rm8(Reg::Rax, mem),
            Type::U8 => self.c.asm.movzx_rm8(Reg::Rax, mem),
            Type::I16 => self.c.asm.movsx_rm16(Reg::Rax, mem),
            Type::U16 => self.c.asm.movzx_rm16(Reg::Rax, mem),
            Type::I32 => self.c.asm.movsxd_rm32(Reg::Rax, mem),
            Type::U32 => self.c.asm.mov_rm32(Reg::Rax, mem),
            _ => self.c.asm.mov_rm(Reg::Rax, mem),
        }
    }

    pub(crate) fn expect_assignable(
        &self,
        actual: &Type,
        expected: &Type,
        span: Span,
        what: &str,
        value: &Expr,
    ) -> Result<(), String> {
        if Self::assignable_value(actual, expected, value) {
            return Ok(());
        }
        if expected.is_fixed_int() && *actual == Type::Int {
            if let Some(v) = Self::literal_int_value(value) {
                let (lo, hi) = expected.fixed_range().unwrap();
                return Err(self.c.err(
                    span,
                    &format!(
                        "the literal {v} does not fit in {} (range {lo}..={hi})",
                        expected.name()
                    ),
                ));
            }
        }
        self.expect_type(actual, expected, span, what)
    }

    /// Load one value of pointer element type `elem` from `mem` into RAX
    /// (or XMM0 for `real`) and return its language type.
    pub(crate) fn load_ptr_elem(&mut self, elem: &Type, mem: Mem) -> Type {
        match elem {
            Type::I8 | Type::U8 | Type::I16 | Type::U16 | Type::I32 | Type::U32 | Type::I64
            | Type::U64 => {
                self.load_typed_rax(mem, elem);
                elem.clone()
            }
            Type::Byte => {
                self.c.asm.movzx_rm8(Reg::Rax, mem);
                Type::Int
            }
            Type::Bool => {
                self.c.asm.movzx_rm8(Reg::Rax, mem);
                self.normalize_bool_reg(Reg::Rax);
                Type::Bool
            }
            Type::Real => {
                self.c.asm.mov_rm(Reg::Rax, mem);
                self.c.asm.movq_xmm_r(0, Reg::Rax);
                Type::Real
            }
            other => {
                self.c.asm.mov_rm(Reg::Rax, mem);
                other.clone()
            }
        }
    }

    /// Read a top-level constant as an expression. Scalars are folded to an
    /// immediate; text becomes a pointer to an interned literal; an integer
    /// array becomes the address of its read-only data.
    /// Load a top-level constant into `dst`, for the register-oriented paths
    /// that cannot simply fall through to `compile_const_value`.
    pub(crate) fn load_const_into(&mut self, name: &str, span: Span, dst: Reg) -> Result<(), String> {
        match self.c.consts.get(name).map(|k| k.value.clone()) {
            Some(ConstValue::Integer(v)) => {
                self.c.asm.mov_ri(dst, v);
                Ok(())
            }
            Some(ConstValue::Boolean(b)) => {
                self.c.asm.mov_ri(dst, if b { 1 } else { 0 });
                Ok(())
            }
            Some(ConstValue::Text(t)) => {
                let label = self.c.intern(&t)?;
                self.c.asm.lea(dst, Mem::rip(&label));
                Ok(())
            }
            Some(ConstValue::IntArray(_)) => {
                let var = self
                    .const_array_var(name)
                    .ok_or_else(|| self.c.err(span, "internal error: bad array constant"))?;
                self.array_base(&var, dst);
                Ok(())
            }
            None => Err(self.c.err(span, &format!("undeclared variable: {}", name))),
        }
    }

    pub(crate) fn compile_const_value(&mut self, name: &str, span: Span) -> Result<Type, String> {
        let Some(item) = self.c.consts.get(name).cloned() else {
            return Err(self.c.err(span, &format!("undeclared variable: {}", name)));
        };
        match item.value {
            ConstValue::Integer(v) => {
                self.c.asm.mov_ri(Reg::Rax, v);
                Ok(Type::Int)
            }
            ConstValue::Boolean(b) => {
                self.c.asm.mov_ri(Reg::Rax, if b { 1 } else { 0 });
                Ok(Type::Bool)
            }
            ConstValue::Text(t) => {
                let label = self.c.intern(&t)?;
                self.c.asm.lea(Reg::Rax, Mem::rip(&label));
                Ok(Type::Str)
            }
            ConstValue::IntArray(_) => {
                let var = self
                    .const_array_var(name)
                    .ok_or_else(|| self.c.err(span, "internal error: bad array constant"))?;
                self.array_base(&var, Reg::Rax);
                Ok(var.ty)
            }
        }
    }

    pub(crate) fn compile_expr(&mut self, expr: &Expr) -> Result<Type, String> {
        match expr {
            Expr::Assign {
                name,
                op,
                value,
                span,
            } => {
                // Assignment used as an expression yields the assigned
                // value, which compile_assign leaves in RAX.
                self.compile_assign(name, *op, value, *span)?;
                Ok(Type::Int)
            }
            Expr::IndexAssign {
                name,
                index,
                op,
                value,
                span,
            } => {
                self.compile_index_assign(name, index, *op, value, *span)?;
                Ok(Type::Int)
            }
            Expr::Int(v, _) => {
                self.c.asm.mov_ri(Reg::Rax, *v);
                Ok(Type::Int)
            }
            Expr::Real(v, _) => {
                // Load the f64 bit pattern into RAX, then into XMM0.
                let bits = v.to_bits() as i64;
                self.c.asm.mov_ri(Reg::R10, bits);
                self.c.asm.movq_xmm_r(0, Reg::R10);
                Ok(Type::Real)
            }
            Expr::Bool(b, _) => {
                self.c.asm.mov_ri(Reg::Rax, if *b { 1 } else { 0 });
                Ok(Type::Bool)
            }
            Expr::Str(s, _) => {
                let label = self.c.intern(s)?;
                self.c.asm.lea(Reg::Rax, Mem::rip(&label));
                Ok(Type::Str)
            }
            Expr::Var(name, span) => {
                let Some(var) = self.lookup(name) else {
                    if let Some(g) = self.c.globals.get(name).cloned() {
                        if matches!(g.ty, Type::Struct(_, _)) {
                            return Err(self.c.err(*span, "a record value cannot be used as an expression; access its fields or take its address"));
                        }
                        return self.compile_global_read(&g);
                    }
                    if let Some(sig) = self.c.funcs.get(name).cloned() {
                        if name == "main" {
                            return Err(self.c.err(*span, "main cannot be used as a value"));
                        }
                        let label = sig.label.clone();
                        self.c.asm.lea(Reg::Rax, Mem::rip(&label));
                        return Ok(sig.fn_ty());
                    }
                    return self.compile_const_value(name, *span);
                };
                if var.ty.is_array() {
                    let ty = var.ty.clone();
                    self.array_base(&var, Reg::Rax);
                    Ok(ty)
                } else if matches!(var.ty, Type::Struct(_, _)) {
                    Err(self.c.err(
                        *span,
                        "a record value cannot be used as an expression; access its fields or take its address",
                    ))
                } else if let Some(k) = self.fold_int(name) {
                    self.c.asm.mov_ri(Reg::Rax, k);
                    Ok(var.ty.clone())
                } else if var.ty == Type::Real {
                    self.load_real_var(&var, 0);
                    Ok(var.ty.clone())
                } else {
                    self.load_var(&var, Reg::Rax);
                    Ok(var.ty.clone())
                }
            }
            Expr::Interp(parts, span) => {
                if parts.is_empty() {
                    return Err(self.c.err(*span, "internal error: empty interpolation"));
                }
                let mut it = parts.iter();
                let first = it.next().unwrap();
                self.compile_interp_part(first)?;
                for part in it {
                    self.push_rax(*span)?;
                    self.compile_interp_part(part)?;
                    self.c.asm.mov_rr(Reg::Rdx, Reg::Rax);
                    self.pop_reg(Reg::Rcx, *span)?;
                    self.c.used.insert(Builtin::Concat);
                    self.c.traps.insert(TrapKind::Arena);
                    self.call_label(&Builtin::Concat.label());
                }
                Ok(Type::Str)
            }
            Expr::Null(_) => {
                self.c.asm.xor_eax_eax();
                Ok(Type::Ptr(Box::new(Type::Byte)))
            }
            Expr::Deref(inner, span) => {
                let t = self.compile_expr(inner)?;
                let Type::Ptr(elem) = t else {
                    return Err(self.c.err(
                        inner.span(),
                        &format!("cannot dereference a value of type {}", t.name()),
                    ));
                };
                if matches!(elem.as_ref(), Type::Struct(_, _)) {
                    return Err(self.c.err(
                        *span,
                        "cannot read a whole record through a pointer; use pointer.field or pointer[i].field",
                    ));
                }
                let _ = span;
                self.emit_null_check(Reg::Rax);
                Ok(self.load_ptr_elem(&elem, Mem::base(Reg::Rax, 0)))
            }
            Expr::AddrOf(target, span) => self.compile_addr_of(target, *span),
            Expr::Cast(inner, target, span) => self.compile_cast(inner, target, *span),
            Expr::Field { base, field, span } => self.compile_field_read(base, field, *span),
            Expr::IndexPost { base, index, span } => {
                self.compile_index_post(base, index, *span)
            }
            Expr::RecordLit { span, .. } => {
                let _ = span;
                self.record_source_addr(expr)
            }
            Expr::ArrayLit(_, span) | Expr::ArrayRepeat(_, _, span) => Err(self.c.err(
                *span,
                "an array literal can only initialize a local variable",
            )),
            Expr::Unary { op, expr, span } => self.compile_unary(*op, expr, *span),
            Expr::Binary { op, lhs, rhs, span } => self.compile_binary(*op, lhs, rhs, *span),
            Expr::Call { name, args, span } => self.compile_call(name, args, *span),
            Expr::Index { name, index, span } => {
                let var = match self.lookup_index_var(name) {
                    Some(v) => v,
                    None => {
                        return Err(
                            self.c.err(*span, &format!("undeclared variable: {}", name))
                        )
                    }
                };
                if let Type::Ptr(elem) = var.ty.clone() {
                    // Pointer indexing: p[i] has no bounds check and scales
                    // the integer index by the element width. Load the
                    // pointer before evaluating the index (left to right).
                    if matches!(elem.as_ref(), Type::Struct(_, _)) {
                        return Err(self.c.err(
                            *span,
                            "cannot read a whole record from a pointer; use pointer[i].field",
                        ));
                    }
                    self.load_var(&var, Reg::Rdx);
                    self.emit_null_check(Reg::Rdx);
                    self.push_reg(Reg::Rdx, *span)?;
                    let t = self.compile_expr(index)?;
                    if t != Type::Int {
                        return Err(self.c.err(index.span(), "the index must be 'integer'"));
                    }
                    self.c.asm.mov_rr(Reg::Rcx, Reg::Rax);
                    self.pop_reg(Reg::Rdx, *span)?;
                    let scale = elem.ptr_elem_size();
                    if scale == 1 || scale == 8 {
                        let mem = Mem::index(Reg::Rdx, Reg::Rcx, scale as u8, 0);
                        return Ok(self.load_ptr_elem(&elem, mem));
                    }
                    self.emit_scaled_addr(Reg::Rdx, Reg::Rcx, scale);
                    return Ok(self.load_ptr_elem(&elem, Mem::base(Reg::Rax, 0)));
                }
                let (len, elem) = match var.ty {
                    Type::Array(n) => (n, 1),
                    Type::IntArray(n) => (n, 8),
                    Type::Str => {
                        // s[i] is the i-th byte of the text as an integer
                        // (bounds-checked at run time). Base first (left to
                        // right), then the index.
                        self.load_var(&var, Reg::Rdx);
                        self.push_reg(Reg::Rdx, *span)?;
                        let t = self.compile_expr(index)?;
                        if t != Type::Int {
                            return Err(self.c.err(index.span(), "the index must be 'integer'"));
                        }
                        self.c.asm.mov_rr(Reg::Rcx, Reg::Rax);
                        self.pop_reg(Reg::Rdx, *span)?;
                        self.text_bounds_check()?;
                        // text_bounds_check leaves index in RCX and text in
                        // RDX; the UTF-8 helper takes text in RCX, index in RDX.
                        self.c.asm.mov_rr(Reg::R11, Reg::Rcx);
                        self.c.asm.mov_rr(Reg::Rcx, Reg::Rdx);
                        self.c.asm.mov_rr(Reg::Rdx, Reg::R11);
                        self.c
                            .extra_helpers
                            .insert("__rt_text_index".to_string());
                        self.call_label("__rt_text_index");
                        return Ok(Type::Int);
                    }
                    _ => return Err(self.c.err(*span, &format!("{} is not an array", name))),
                };
                let t = self.compile_expr(index)?;
                if t != Type::Int {
                    return Err(self.c.err(index.span(), "the index must be 'integer'"));
                }
                self.c.asm.mov_rr(Reg::Rcx, Reg::Rax);
                self.array_base(&var, Reg::Rdx);
                // `x % k` with a positive literal k <= len is in [0, k) by
                // construction (truncated remainder signs follow x, but the
                // unsigned compare below would still trap a negative result;
                // only skip the check when the remainder is provably in
                // range: k divides len-range and x may be negative, so we
                // require the *literal* form and check the sign bit cheaply
                // by keeping the unsigned compare but skipping the trap block
                // when k == len and the value came from a non-negative source
                // is not provable in general -- so we keep the check unless
                // the index is a small non-negative constant or a remainder
                // by a power of two applied to a value already masked).
                // Practical fast path: constant indices in range.
                let const_idx = self.const_int_checked(index);
                let in_range = const_idx.is_some_and(|v| v >= 0 && (v as usize) < len);
                // Bounds checks are never elided by --triton: integer
                // overflow makes remainder/non-negativity proofs unsafe.
                if !in_range {
                    self.bounds_check(len);
                }
                if elem == 8 {
                    self.c
                        .asm
                        .mov_rm(Reg::Rax, Mem::index(Reg::Rdx, Reg::Rcx, 8, 0));
                } else {
                    self.c
                        .asm
                        .movzx_rm8(Reg::Rax, Mem::index(Reg::Rdx, Reg::Rcx, 1, 0));
                }
                Ok(Type::Int)
            }
        }
    }

    /// Evaluate `e` and leave a pointer to its text form in RAX. Integers,
    /// reals and booleans are converted automatically for interpolation.
    pub(crate) fn compile_interp_part(&mut self, e: &Expr) -> Result<(), String> {
        let t = self.compile_expr(e)?;
        match t {
            Type::Str => Ok(()),
            Type::Int => {
                self.c.asm.mov_rr(Reg::Rcx, Reg::Rax);
                self.c.used.insert(Builtin::ToString);
                self.c.traps.insert(TrapKind::Arena);
                self.call_label(&Builtin::ToString.label());
                Ok(())
            }
            Type::Bool => {
                let true_label = self.c.intern("true")?;
                let false_label = self.c.intern("false")?;
                let false_jump = self.c.next_label("interp_false");
                let end_jump = self.c.next_label("interp_end");
                self.c.asm.test_rr(Reg::Rax, Reg::Rax);
                self.c.asm.jcc(Cond::E, &false_jump);
                self.c.asm.lea(Reg::Rax, Mem::rip(&true_label));
                self.c.asm.jmp_label(&end_jump);
                self.c.asm.label(&false_jump);
                self.c.asm.lea(Reg::Rax, Mem::rip(&false_label));
                self.c.asm.label(&end_jump);
                Ok(())
            }
            Type::Real => {
                self.c.asm.movq_r_xmm(Reg::Rcx, 0);
                self.c
                    .extra_helpers
                    .insert("__rt_f64_to_str".to_string());
                self.c.traps.insert(TrapKind::Arena);
                self.call_label("__rt_f64_to_str");
                Ok(())
            }
            other => Err(self.c.err(
                e.span(),
                &format!(
                    "cannot interpolate a value of type {}; use integer, real, boolean or text",
                    other.name()
                ),
            )),
        }
    }

    /// Explicit `value as type` conversion. Numeric, boolean and
    /// pointer/function-pointer reinterprets are supported; unsupported
    /// pairs are rejected at compile time.
    pub(crate) fn compile_cast(&mut self, inner: &Expr, target: &Type, span: Span) -> Result<Type, String> {
        let src = self.compile_expr(inner)?;
        if src == *target || (src.is_pointer_like() && target.is_pointer_like()) {
            return Ok(target.clone());
        }
        if target.is_fixed_int() {
            if src == Type::Int || src.is_fixed_int() || src == Type::Bool {
                self.canonicalize_fixed(target);
                return Ok(target.clone());
            }
            return Err(self.c.err(
                span,
                &format!("cannot cast {} to {}", src.name(), target.name()),
            ));
        }
        if src.is_fixed_int() {
            if *target == Type::Int {
                return Ok(Type::Int);
            }
            if *target == Type::Real {
                self.c.asm.cvtsi2sd(0, Reg::Rax);
                return Ok(Type::Real);
            }
        }
        if src.is_pointer_like() && *target == Type::Bool {
            self.normalize_bool_reg(Reg::Rax);
            return Ok(Type::Bool);
        }
        if (src.is_pointer_like()
            && (*target == Type::Int || target.is_fixed_int() || *target == Type::U64))
            || ((src == Type::Int || src == Type::Bool || src.is_fixed_int())
                && target.is_pointer_like())
        {
            return Ok(target.clone());
        }
        match (&src, target) {
            (Type::Int, Type::Real) => {
                self.c.asm.cvtsi2sd(0, Reg::Rax);
                Ok(Type::Real)
            }
            (Type::Bool, Type::Real) => {
                self.c.asm.cvtsi2sd(0, Reg::Rax);
                Ok(Type::Real)
            }
            (Type::Real, Type::Int) => {
                // cvttsd2si returns INT64_MIN on NaN, infinities and
                // out-of-range values. Only an exact -2^63 input may produce
                // that result legitimately.
                self.c.asm.cvttsd2si(Reg::Rax, 0);
                let ok = self.c.next_label("real_to_int_ok");
                let bad = format!("{ok}_bad");
                self.c.asm.mov_ri(Reg::R10, i64::MIN);
                self.c.asm.cmp_rr(Reg::Rax, Reg::R10);
                self.c.asm.jcc(Cond::Ne, &ok);
                self.c.asm.mov_ri(Reg::R11, 0xC3E0_0000_0000_0000u64 as i64);
                self.c.asm.movq_xmm_r(1, Reg::R11);
                self.c.asm.ucomisd(0, 1);
                self.c.asm.jcc(Cond::P, &bad);
                self.c.asm.jcc(Cond::Ne, &bad);
                self.c.asm.jmp_label(&ok);
                self.c.asm.label(&bad);
                self.emit_trap(TrapKind::Overflow);
                self.c.asm.label(&ok);
                Ok(Type::Int)
            }
            (Type::Int, Type::Bool) => {
                self.c.asm.test_rr(Reg::Rax, Reg::Rax);
                self.c.asm.setcc_al(Cond::Ne);
                self.c.asm.movzx_eax_al();
                Ok(Type::Bool)
            }
            (Type::Bool, Type::Int) => Ok(Type::Int),
            (Type::Real, Type::Bool) => {
                // README rule: real -> boolean is `!= 0.0`. NaN compares
                // unordered (ZF=1, PF=1), so combine !equal with parity set.
                self.c.asm.xor_eax_eax();
                self.c.asm.movq_xmm_r(1, Reg::Rax);
                self.c.asm.ucomisd(0, 1);
                self.c.asm.setcc_al(Cond::P);
                self.c.asm.movzx_eax_al();
                self.c.asm.mov_rr(Reg::R11, Reg::Rax);
                self.c.asm.setcc_al(Cond::Ne);
                self.c.asm.movzx_eax_al();
                self.c.asm.or_rr(Reg::Rax, Reg::R11);
                Ok(Type::Bool)
            }
            (Type::Int, Type::Ptr(_)) | (Type::Ptr(_), Type::Int) => Ok(target.clone()),
            (Type::Bool, Type::Ptr(_)) | (Type::Ptr(_), Type::Bool) => Ok(target.clone()),
            _ => Err(self.c.err(
                span,
                &format!("cannot cast {} to {}", src.name(), target.name()),
            )),
        }
    }

    pub(crate) fn compile_unary(&mut self, op: UnOp, expr: &Expr, span: Span) -> Result<Type, String> {
        if op == UnOp::Neg {
            if let Some(t) = self.static_ty(expr) {
                if t.is_fixed_int() {
                    let _ = self.compile_expr(expr)?;
                    self.c.asm.neg_r(Reg::Rax);
                    self.canonicalize_fixed(&t);
                    return Ok(t);
                }
            }
        }
        if let Some(k) = self.const_int_checked(expr) {
            let folded = match op {
                UnOp::Neg => k.checked_neg(),
                UnOp::Not => Some((k == 0) as i64),
            };
            if let Some(v) = folded {
                self.c.asm.mov_ri(Reg::Rax, v);
                return Ok(if op == UnOp::Not {
                    Type::Bool
                } else {
                    Type::Int
                });
            }
        }
        let t = self.compile_expr(expr)?;
        match op {
            UnOp::Neg => {
                if t == Type::Real {
                    // Flip the sign bit of the f64 in XMM0.
                    self.c.asm.movq_r_xmm(Reg::R10, 0);
                    self.c.asm.mov_ri(Reg::R11, i64::MIN);
                    self.c.asm.xor_rr(Reg::R10, Reg::R11);
                    self.c.asm.movq_xmm_r(0, Reg::R10);
                    return Ok(Type::Real);
                }
                if t != Type::Int {
                    return Err(self
                        .c
                        .err(span, "the '-' operator only accepts 'integer' or 'real'"));
                }
                self.c.asm.neg_r(Reg::Rax);
                self.emit_overflow_check();
                Ok(Type::Int)
            }
            UnOp::Not => {
                if t != Type::Bool {
                    return Err(self
                        .c
                        .err(span, "the 'not' operator only accepts 'boolean'"));
                }
                self.c.asm.xor_ri(Reg::Rax, 1);
                Ok(Type::Bool)
            }
        }
    }

    /// `x` si se puede sustituir por su valor sin perder semantica.
    pub(crate) fn resolve_fold<'c>(&'c self, name: &'c str, depth: usize) -> Option<&'c str> {
        if depth > MAX_FOLD_DEPTH {
            return None;
        }
        if let Some(src) = self.alias_lets.get(name) {
            // Solo se pliegan copias inmutables de variables inmutables.
            if self.lookup(name).map(|v| v.mutable).unwrap_or(true) {
                return None;
            }
            if let Some(v) = self.lookup(src) {
                if v.mutable {
                    return None;
                }
            }
            return self.resolve_fold(src, depth + 1);
        }
        if self.literal_lets.contains_key(name)
            && self.lookup(name).map(|v| v.mutable).unwrap_or(true)
        {
            return None;
        }
        Some(name)
    }

    /// Nombre de la variable que realmente hay que leer (pliegue de copias).
    pub(crate) fn fold_name<'c>(&'c self, name: &'c str) -> &'c str {
        self.resolve_fold(name, 0).unwrap_or(name)
    }

    pub(crate) fn fold_int(&self, name: &str) -> Option<i64> {
        let folded = self.resolve_fold(name, 0)?;
        self.literal_lets.get(folded).copied()
    }

    /// Tipo estatico de una expresion sin efectos; None si no es plegable.
    pub(crate) fn static_ty(&self, e: &Expr) -> Option<Type> {
        match e {
            Expr::Int(..) => Some(Type::Int),
            Expr::Real(..) => Some(Type::Real),
            Expr::Bool(..) => Some(Type::Bool),
            Expr::Str(..) => Some(Type::Str),
            Expr::Interp(..) => Some(Type::Str),
            Expr::Null(..) => Some(Type::Ptr(Box::new(Type::Byte))),
            Expr::Deref(inner, _) => match self.static_ty(inner) {
                Some(Type::Ptr(elem)) => Some(elem.ptr_value_type()),
                _ => None,
            },
            Expr::Cast(_, target, _) => Some(target.clone()),
            Expr::Var(name, _) => {
                if let Some(v) = self.lookup(self.fold_name(name)) {
                    if v.ty.is_array() {
                        None
                    } else {
                        Some(v.ty.clone())
                    }
                } else if let Some(g) = self.c.globals.get(name) {
                    if g.ty.is_array() {
                        None
                    } else {
                        Some(g.ty.clone())
                    }
                } else if let Some(sig) = self.c.funcs.get(name) {
                    Some(sig.fn_ty())
                } else {
                    self.c.consts.get(name).and_then(|c| match c.ty {
                        Type::IntArray(_) => None,
                        _ => Some(c.ty.clone()),
                    })
                }
            }
            Expr::Unary {
                op: UnOp::Neg,
                expr,
                ..
            } => {
                if self.static_ty(expr) == Some(Type::Real) {
                    Some(Type::Real)
                } else if let Some(t) = self.static_ty(expr) {
                    if t == Type::Int || t.is_fixed_int() {
                        Some(t)
                    } else {
                        None
                    }
                } else {
                    None
                }
            }
            Expr::Unary {
                op: UnOp::Not,
                expr,
                ..
            } => (self.static_ty(expr) == Some(Type::Bool)).then_some(Type::Bool),
            Expr::Index { name, .. } => {
                if let Some(v) = self.lookup(name) {
                    match v.ty {
                        Type::Array(_) | Type::IntArray(_) | Type::Str => Some(Type::Int),
                        Type::Ptr(elem) => Some(elem.ptr_value_type()),
                        _ => None,
                    }
                } else if let Some(g) = self.c.globals.get(name) {
                    match &g.ty {
                        Type::Array(_) | Type::IntArray(_) | Type::Str => Some(Type::Int),
                        Type::Ptr(elem) => Some(elem.ptr_value_type()),
                        _ => None,
                    }
                } else if let Some(k) = self.c.consts.get(name) {
                    if matches!(k.ty, Type::IntArray(_)) {
                        Some(Type::Int)
                    } else {
                        None
                    }
                } else {
                    None
                }
            }
            Expr::Field { base, field, .. } => {
                let bt = self.static_ty(base)?;
                let rec = match bt {
                    Type::Struct(name, _) => name,
                    Type::Ptr(inner) => match *inner {
                        Type::Struct(name, _) => name,
                        _ => return None,
                    },
                    _ => return None,
                };
                let def = self.c.records.get(&rec)?;
                def.fields
                    .iter()
                    .find(|f| f.name == *field)
                    .map(|f| f.ty.ptr_value_type())
            }
            Expr::IndexPost { base, index: _, .. } => {
                let bt = self.static_ty(base)?;
                match bt {
                    Type::Ptr(elem) => {
                        if matches!(*elem, Type::Struct(_, _)) {
                            Some(*elem)
                        } else {
                            Some(elem.ptr_value_type())
                        }
                    }
                    _ => None,
                }
            }
            Expr::RecordLit { name, .. } => self
                .c
                .records
                .get(name)
                .map(|r| Type::Struct(r.name.clone(), r.size)),
            Expr::Call { name, .. } => {
                if let Some(b) = Builtin::from_name(name) {
                    Some(b.spec().ret)
                } else {
                    self.c.funcs.get(name).map(|s| s.ret.clone())
                }
            }
            Expr::Binary { op, lhs, rhs, .. } => {
                let a = self.static_ty(lhs)?;
                let b = self.static_ty(rhs)?;
                match op {
                    BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div => {
                        if a == Type::Real && b == Type::Real {
                            Some(Type::Real)
                        } else if a == Type::Int && b == Type::Int {
                            Some(Type::Int)
                        } else if a.is_fixed_int() && a == b {
                            Some(a)
                        } else if a.is_fixed_int()
                            && b == Type::Int
                            && Self::literal_fits_fixed(rhs, &a)
                        {
                            Some(a)
                        } else if b.is_fixed_int()
                            && a == Type::Int
                            && Self::literal_fits_fixed(lhs, &b)
                        {
                            Some(b)
                        } else {
                            None
                        }
                    }
                    BinOp::Rem | BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor => {
                        if a == Type::Int && b == Type::Int {
                            Some(Type::Int)
                        } else if a.is_fixed_int() && a == b {
                            Some(a)
                        } else if a.is_fixed_int()
                            && b == Type::Int
                            && Self::literal_fits_fixed(rhs, &a)
                        {
                            Some(a)
                        } else if b.is_fixed_int()
                            && a == Type::Int
                            && Self::literal_fits_fixed(lhs, &b)
                        {
                            Some(b)
                        } else {
                            None
                        }
                    }
                    BinOp::Shl | BinOp::Shr => {
                        if a == Type::Int && b == Type::Int {
                            Some(Type::Int)
                        } else if a.is_fixed_int() && (b == Type::Int || b == a) {
                            Some(a)
                        } else {
                            None
                        }
                    }
                    BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                        if (a == Type::Real && b == Type::Real)
                            || (a == Type::Int && b == Type::Int)
                            || (a == Type::Str && b == Type::Str)
                            || (a.is_fixed_int() && (b == a || b == Type::Int))
                            || (b.is_fixed_int() && a == Type::Int)
                        {
                            Some(Type::Bool)
                        } else {
                            None
                        }
                    }
                    BinOp::Eq | BinOp::NotEq => ((a == b
                        && matches!(a, Type::Int | Type::Bool | Type::Real))
                        || (a.is_fixed_int() && (b == a || b == Type::Int))
                        || (b.is_fixed_int() && a == Type::Int))
                    .then_some(Type::Bool),
                    BinOp::And | BinOp::Or => {
                        (a == Type::Bool && b == Type::Bool).then_some(Type::Bool)
                    }
                }
            }
            _ => None,
        }
    }

    /// True when evaluating `e` has no side effects and cannot trap; only
    /// such operands may be swapped while keeping left-to-right semantics.
    pub(crate) fn expr_is_side_effect_free(&self, e: &Expr) -> bool {
        match e {
            Expr::Int(..) | Expr::Real(..) | Expr::Bool(..) | Expr::Null(..) | Expr::Str(..) => true,
            Expr::Var(n, _) => self.lookup(n).is_none() || self.fold_int(n).is_some() || {
                matches!(self.lookup(n).map(|v| v.ty), Some(Type::Int | Type::Bool | Type::Real))
            },
            Expr::Unary { expr, .. } => self.expr_is_side_effect_free(expr),
            Expr::Binary { op, lhs, rhs, .. } => {
                !matches!(op, BinOp::And | BinOp::Or)
                    && self.expr_is_side_effect_free(lhs)
                    && self.expr_is_side_effect_free(rhs)
            }
            Expr::Cast(inner, _, _) => self.expr_is_side_effect_free(inner),
            _ => false,
        }
    }

    /// Coste de evaluar una expresion sin efectos: 0 = constante, 1 = una
    /// instruccion (literal, variable o comparacion de un literal), 2 = resto.
    pub(crate) fn expr_cost(&self, e: &Expr) -> u8 {
        match e {
            Expr::Int(..) | Expr::Real(..) | Expr::Bool(..) | Expr::Null(..) => 0,
            Expr::Var(name, _) => {
                if self.fold_int(name).is_some() {
                    0
                } else {
                    1
                }
            }
            Expr::Index { .. }
            | Expr::Call { .. }
            | Expr::Str(..)
            | Expr::Interp(..)
            | Expr::ArrayLit(..)
            | Expr::ArrayRepeat(..)
            | Expr::Assign { .. }
            | Expr::IndexAssign { .. }
            | Expr::Unary { .. }
            | Expr::Deref(..)
            | Expr::AddrOf(..)
            | Expr::Cast(..)
            | Expr::Field { .. }
            | Expr::IndexPost { .. }
            | Expr::RecordLit { .. } => 2,
            Expr::Binary { op, lhs, rhs, .. } => {
                if self.const_int_checked(e).is_some() {
                    return 0;
                }
                if matches!(op, BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge)
                    && matches!(lhs.as_ref(), Expr::Var(..))
                    && matches!(rhs.as_ref(), Expr::Int(..))
                {
                    return 1;
                }
                2
            }
        }
    }

    /// Plegado completo en tiempo de compilacion (mismo calculo y mismas
    /// trampas que el codigo generado).
    pub(crate) fn const_int_checked(&self, e: &Expr) -> Option<i64> {
        self.const_int(e, 0)
    }

    pub(crate) fn const_int(&self, e: &Expr, depth: usize) -> Option<i64> {
        if depth > MAX_FOLD_DEPTH {
            return None;
        }
        match e {
            Expr::Int(v, _) => Some(*v),
            Expr::Bool(b, _) => Some(*b as i64),
            Expr::Var(name, _) => self.fold_int(name),
            Expr::Unary {
                op: UnOp::Neg,
                expr,
                ..
            } => self.const_int(expr, depth + 1)?.checked_neg(),
            Expr::Unary { .. }
            | Expr::Real(..)
            | Expr::Str(..)
            | Expr::Interp(..)
            | Expr::Call { .. }
            | Expr::Index { .. }
            | Expr::ArrayLit(..)
            | Expr::ArrayRepeat(..)
            | Expr::Assign { .. }
            | Expr::IndexAssign { .. }
            | Expr::Null(..)
            | Expr::Deref(..)
            | Expr::AddrOf(..)
            | Expr::Cast(..)
            | Expr::Field { .. }
            | Expr::IndexPost { .. }
            | Expr::RecordLit { .. } => None,
            Expr::Binary { op, lhs, rhs, .. } => {
                let a = self.const_int(lhs, depth + 1)?;
                let b = self.const_int(rhs, depth + 1)?;
                Some(match op {
                    BinOp::Add => a.checked_add(b)?,
                    BinOp::Sub => a.checked_sub(b)?,
                    BinOp::Mul => a.checked_mul(b)?,
                    BinOp::Div => {
                        if b == 0 || (a == i64::MIN && b == -1) {
                            return None;
                        }
                        a.wrapping_div(b)
                    }
                    BinOp::Rem => {
                        if b == 0 || (a == i64::MIN && b == -1) {
                            return None;
                        }
                        a.wrapping_rem(b)
                    }
                    BinOp::BitAnd => a & b,
                    BinOp::BitOr => a | b,
                    BinOp::BitXor => a ^ b,
                    BinOp::Shl => {
                        if b < 0 || b > 63 {
                            return None;
                        }
                        a.wrapping_shl(b as u32)
                    }
                    BinOp::Shr => {
                        if b < 0 || b > 63 {
                            return None;
                        }
                        a.wrapping_shr(b as u32)
                    }
                    BinOp::Eq => (a == b) as i64,
                    BinOp::NotEq => (a != b) as i64,
                    BinOp::Lt => (a < b) as i64,
                    BinOp::Le => (a <= b) as i64,
                    BinOp::Gt => (a > b) as i64,
                    BinOp::Ge => (a >= b) as i64,
                    BinOp::And => ((a != 0) && (b != 0)) as i64,
                    BinOp::Or => ((a != 0) || (b != 0)) as i64,
                })
            }
        }
    }

    /// Immediate constant usable as an ALU source (fits in an imm32 sign-extended value).
    pub(crate) fn imm_operand(&self, e: &Expr) -> Option<i64> {
        match e {
            Expr::Int(v, _) if *v >= i32::MIN as i64 && *v <= i32::MAX as i64 => Some(*v),
            Expr::Bool(b, _) => Some(*b as i64),
            _ => None,
        }
    }

    /// Compile `e` into XMM0 as an f64, converting integers automatically.
    pub(crate) fn compile_real_operand(&mut self, e: &Expr) -> Result<(), String> {
        let t = self.compile_expr(e)?;
        match t {
            Type::Real => Ok(()),
            Type::Int => {
                self.c.asm.cvtsi2sd(0, Reg::Rax);
                Ok(())
            }
            other => Err(self.c.err(
                e.span(),
                &format!("expected 'real', found {}", other.name()),
            )),
        }
    }

    pub(crate) fn compile_real_binary(
        &mut self,
        op: BinOp,
        lhs: &Expr,
        rhs: &Expr,
        span: Span,
    ) -> Result<Type, String> {
        self.compile_real_operand(lhs)?;
        // Save the lhs across the rhs evaluation through the tracked
        // expression stack so call alignment stays correct.
        self.c.asm.movq_r_xmm(Reg::Rax, 0);
        self.push_rax(span)?;
        self.compile_real_operand(rhs)?;
        self.c.asm.movsd_xmm_xmm(1, 0); // xmm1 = rhs
        self.pop_reg(Reg::Rax, span)?;
        self.c.asm.movq_xmm_r(0, Reg::Rax); // xmm0 = lhs
        match op {
            BinOp::Add => {
                self.c.asm.addsd(0, 1);
                Ok(Type::Real)
            }
            BinOp::Sub => {
                self.c.asm.subsd(0, 1);
                Ok(Type::Real)
            }
            BinOp::Mul => {
                self.c.asm.mulsd(0, 1);
                Ok(Type::Real)
            }
            BinOp::Div => {
                self.c.asm.divsd(0, 1);
                Ok(Type::Real)
            }
            BinOp::Eq | BinOp::NotEq | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                self.c.asm.ucomisd(0, 1);
                // ucomisd sets CF/ZF/PF like an unsigned compare: below ->
                // CF=1, equal -> ZF=1, greater -> CF=0 && ZF=0. PF=1 means
                // unordered (a NaN operand): every ordered comparison is
                // false there, and only != is true.
                let nan = self.c.next_label("real_nan");
                let done = self.c.next_label("real_cmp_done");
                self.c.asm.jcc(Cond::P, &nan);
                let cond = match op {
                    BinOp::Eq => Cond::E,
                    BinOp::NotEq => Cond::Ne,
                    BinOp::Lt => Cond::B,
                    BinOp::Le => Cond::Be,
                    BinOp::Gt => Cond::A,
                    _ => Cond::Ae,
                };
                self.c.asm.setcc_al(cond);
                self.c.asm.jmp_label(&done);
                self.c.asm.label(&nan);
                if op == BinOp::NotEq {
                    self.c.asm.mov_ri(Reg::Rax, 1);
                } else {
                    self.c.asm.xor_eax_eax();
                }
                self.c.asm.label(&done);
                self.c.asm.movzx_eax_al();
                Ok(Type::Bool)
            }
            _ => Err(self.c.err(span, "this operator does not accept 'real'")),
        }
    }

    /// Binary operations on the fixed-width integer types (AA02): wrapping
    /// arithmetic (no overflow traps), width-correct division and comparisons.
    /// Both operands must have the same fixed type, or one of them can be an
    /// integer literal inside the range of the other side's type.
    pub(crate) fn compile_fixed_binary(
        &mut self,
        op: BinOp,
        lhs: &Expr,
        rhs: &Expr,
        span: Span,
    ) -> Result<Type, String> {
        let lt = self.static_ty(lhs);
        let rt = self.static_ty(rhs);
        let is_shift = matches!(op, BinOp::Shl | BinOp::Shr);
        let ty = match (&lt, &rt) {
            (Some(a), Some(b)) if a.is_fixed_int() && b.is_fixed_int() => {
                if a != b {
                    return Err(self.c.err(
                        span,
                        &format!("mixing {} and {} needs an explicit cast", a.name(), b.name()),
                    ));
                }
                a.clone()
            }
            (Some(a), Some(b))
                if a.is_fixed_int() && *b == Type::Int && Self::literal_fits_fixed(rhs, a) =>
            {
                a.clone()
            }
            (Some(a), Some(b))
                if b.is_fixed_int() && *a == Type::Int && Self::literal_fits_fixed(lhs, b) =>
            {
                b.clone()
            }
            (Some(a), _) if a.is_fixed_int() && is_shift => a.clone(),
            (Some(a), Some(b)) if a.is_fixed_int() || b.is_fixed_int() => {
                let (f, o) = if a.is_fixed_int() { (a, b) } else { (b, a) };
                return Err(self.c.err(
                    span,
                    &format!(
                        "expected {} but got {}; cast explicitly (as {})",
                        f.name(),
                        o.name(),
                        f.name()
                    ),
                ));
            }
            _ => return Err(self.c.err(span, "fixed-width arithmetic needs same-type operands")),
        };
        if matches!(op, BinOp::And | BinOp::Or) {
            return Err(self.c.err(span, "use 'and'/'or' only on boolean values"));
        }
        if is_shift {
            let _ = self.compile_expr(lhs)?;
            self.push_rax(span)?;
            let r = self.compile_expr(rhs)?;
            if !(r == Type::Int || r.is_fixed_int()) {
                return Err(self.c.err(rhs.span(), "the shift count must be an integer"));
            }
            self.c.asm.mov_rr(Reg::Rcx, Reg::Rax);
            self.pop_reg(Reg::Rax, span)?;
            if op == BinOp::Shl {
                self.c.asm.shl_cl(Reg::Rax);
            } else if ty.is_unsigned_fixed() {
                self.c.asm.shr_cl(Reg::Rax);
            } else {
                self.c.asm.sar_cl(Reg::Rax);
            }
            self.canonicalize_fixed(&ty);
            return Ok(ty);
        }
        // --triton: power-of-two division/remainder on fixed-width types.
        // Unsigned values simply shift/mask; signed values use the same
        // truncating-toward-zero sequence as `idiv` (the canonicalization
        // after every operation keeps the sign bit usable for the bias).
        if self.c.triton && matches!(op, BinOp::Div | BinOp::Rem) {
            if let Some(k) = self.const_int_checked(rhs) {
                if k > 0 && (k as u64).is_power_of_two() {
                    let bits = ty.fixed_bits().unwrap_or(64);
                    let shift = k.trailing_zeros();
                    if shift < bits {
                        let _ = self.compile_expr(lhs)?;
                        if shift == 0 {
                            // `x / 1` is x and `x % 1` is zero. The signed
                            // power-of-two sequence requires shift >= 1.
                            if op == BinOp::Rem {
                                self.c.asm.xor_eax_eax();
                            }
                        } else if ty.is_unsigned_fixed() {
                            if op == BinOp::Div {
                                self.c.asm.shr_ri(Reg::Rax, shift as u8);
                            } else {
                                let mask = k - 1;
                                if mask <= i32::MAX as i64 {
                                    self.c.asm.and_ri(Reg::Rax, mask);
                                } else {
                                    self.c.asm.mov_ri(Reg::R9, mask);
                                    self.c.asm.and_rr(Reg::Rax, Reg::R9);
                                }
                            }
                        } else {
                            self.emit_div_rem_pow2(Reg::Rax, op, shift as u8);
                        }
                        self.canonicalize_fixed(&ty);
                        return Ok(ty);
                    }
                }
            }
        }
        let _ = self.compile_expr(lhs)?;
        self.push_rax(span)?;
        let _ = self.compile_expr(rhs)?;
        self.c.asm.mov_rr(Reg::R8, Reg::Rax);
        self.pop_reg(Reg::Rcx, span)?;
        match op {
            BinOp::Add => {
                self.c.asm.add_rr(Reg::Rcx, Reg::R8);
                self.c.asm.mov_rr(Reg::Rax, Reg::Rcx);
                self.canonicalize_fixed(&ty);
                Ok(ty)
            }
            BinOp::Sub => {
                self.c.asm.sub_rr(Reg::Rcx, Reg::R8);
                self.c.asm.mov_rr(Reg::Rax, Reg::Rcx);
                self.canonicalize_fixed(&ty);
                Ok(ty)
            }
            BinOp::Mul => {
                self.c.asm.imul_rr(Reg::Rcx, Reg::R8);
                self.c.asm.mov_rr(Reg::Rax, Reg::Rcx);
                self.canonicalize_fixed(&ty);
                Ok(ty)
            }
            BinOp::BitAnd => {
                self.c.asm.and_rr(Reg::Rcx, Reg::R8);
                self.c.asm.mov_rr(Reg::Rax, Reg::Rcx);
                self.canonicalize_fixed(&ty);
                Ok(ty)
            }
            BinOp::BitOr => {
                self.c.asm.or_rr(Reg::Rcx, Reg::R8);
                self.c.asm.mov_rr(Reg::Rax, Reg::Rcx);
                self.canonicalize_fixed(&ty);
                Ok(ty)
            }
            BinOp::BitXor => {
                self.c.asm.xor_rr(Reg::Rcx, Reg::R8);
                self.c.asm.mov_rr(Reg::Rax, Reg::Rcx);
                self.canonicalize_fixed(&ty);
                Ok(ty)
            }
            BinOp::Div | BinOp::Rem => {
                let nonzero = self.c.next_label("fdiv_nonzero");
                self.c.asm.test_rr(Reg::R8, Reg::R8);
                self.c.asm.jcc(Cond::Ne, &nonzero);
                self.emit_trap(TrapKind::Division);
                self.c.asm.label(&nonzero);
                self.c.asm.mov_rr(Reg::Rax, Reg::Rcx);
                if ty.is_unsigned_fixed() {
                    self.c.asm.xor_rr(Reg::Rdx, Reg::Rdx);
                    self.c.asm.div_r(Reg::R8);
                } else {
                    if ty.fixed_bits() == Some(64) {
                        let normal = self.c.next_label("fdiv_normal");
                        self.c.asm.cmp_ri(Reg::R8, -1);
                        self.c.asm.jcc(Cond::Ne, &normal);
                        self.c.asm.mov_ri(Reg::R11, i64::MIN);
                        self.c.asm.cmp_rr(Reg::Rcx, Reg::R11);
                        self.c.asm.jcc(Cond::Ne, &normal);
                        self.emit_trap(TrapKind::Division);
                        self.c.asm.label(&normal);
                    }
                    self.c.asm.cqo();
                    self.c.asm.idiv_r(Reg::R8);
                }
                if op == BinOp::Rem {
                    self.c.asm.mov_rr(Reg::Rax, Reg::Rdx);
                }
                self.canonicalize_fixed(&ty);
                Ok(ty)
            }
            BinOp::Eq | BinOp::NotEq | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                self.c.asm.cmp_rr(Reg::Rcx, Reg::R8);
                let unsigned = ty.is_unsigned_fixed();
                let cond = match op {
                    BinOp::Eq => Cond::E,
                    BinOp::NotEq => Cond::Ne,
                    BinOp::Lt => {
                        if unsigned {
                            Cond::B
                        } else {
                            Cond::L
                        }
                    }
                    BinOp::Le => {
                        if unsigned {
                            Cond::Be
                        } else {
                            Cond::Le
                        }
                    }
                    BinOp::Gt => {
                        if unsigned {
                            Cond::A
                        } else {
                            Cond::G
                        }
                    }
                    _ => {
                        if unsigned {
                            Cond::Ae
                        } else {
                            Cond::Ge
                        }
                    }
                };
                self.c.asm.setcc_al(cond);
                self.c.asm.movzx_eax_al();
                Ok(Type::Bool)
            }
            BinOp::And | BinOp::Or | BinOp::Shl | BinOp::Shr => unreachable!(),
        }
    }

    pub(crate) fn compile_binary(
        &mut self,
        op: BinOp,
        lhs: &Expr,
        rhs: &Expr,
        span: Span,
    ) -> Result<Type, String> {
        // Text ordering compares byte-wise (UTF-8 preserves code point order)
        // through `str_cmp`.
        if matches!(op, BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge)
            && self.static_ty(lhs) == Some(Type::Str)
            && self.static_ty(rhs) == Some(Type::Str)
        {
            let lt = self.compile_expr(lhs)?;
            if lt != Type::Str {
                return Err(self.c.err(lhs.span(), "ordering comparisons need two 'text' values"));
            }
            self.push_rax(span)?;
            let rt = self.compile_expr(rhs)?;
            if rt != Type::Str {
                return Err(self.c.err(rhs.span(), "ordering comparisons need two 'text' values"));
            }
            self.c.asm.mov_rr(Reg::Rdx, Reg::Rax);
            self.pop_reg(Reg::Rcx, span)?;
            self.c.used.insert(Builtin::StrCmp);
            self.call_label(&Builtin::StrCmp.label());
            self.c.asm.cmp_ri(Reg::Rax, 0);
            let cond = match op {
                BinOp::Lt => Cond::L,
                BinOp::Le => Cond::Le,
                BinOp::Gt => Cond::G,
                _ => Cond::Ge,
            };
            self.c.asm.setcc_al(cond);
            self.c.asm.movzx_eax_al();
            return Ok(Type::Bool);
        }
        // Real arithmetic and comparisons use SSE2 with XMM0 as the
        // accumulator: evaluate lhs into XMM0, save it, evaluate rhs into
        // XMM0, restore lhs into XMM1 and operate.
        if (self.static_ty(lhs) == Some(Type::Real) || self.static_ty(rhs) == Some(Type::Real))
            && !matches!(
                op,
                BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Shl | BinOp::Shr | BinOp::Rem
            )
        {
            return self.compile_real_binary(op, lhs, rhs, span);
        }
        let fixed_l = self.static_ty(lhs).map_or(false, |t| t.is_fixed_int());
        let fixed_r = self.static_ty(rhs).map_or(false, |t| t.is_fixed_int());
        if fixed_l || fixed_r {
            return self.compile_fixed_binary(op, lhs, rhs, span);
        }
        if self.static_ty(lhs).is_some() && self.static_ty(rhs).is_some() {
            if let Some(k) = self.const_int_checked(&Expr::Binary {
                op,
                lhs: Box::new(lhs.clone()),
                rhs: Box::new(rhs.clone()),
                span,
            }) {
                let ty = match op {
                    BinOp::Add
                    | BinOp::Sub
                    | BinOp::Mul
                    | BinOp::Div
                    | BinOp::Rem
                    | BinOp::BitAnd
                    | BinOp::BitOr
                    | BinOp::BitXor
                    | BinOp::Shl
                    | BinOp::Shr => Type::Int,
                    _ => Type::Bool,
                };
                self.c.asm.mov_ri(Reg::Rax, k);
                return Ok(ty);
            }
        }
        // --triton: arithmetic identities for `integer`. Both operands are
        // still evaluated (left to right) so side effects and traps survive;
        // only the identity operation and its overflow check disappear.
        // `x / 1`, `x % 1` and `x * 0` never overflow, unlike `x / -1`.
        if self.c.triton
            && self.static_ty(lhs) == Some(Type::Int)
            && self.static_ty(rhs) == Some(Type::Int)
        {
            let lk = self.const_int_checked(lhs);
            let rk = self.const_int_checked(rhs);
            #[derive(Clone, Copy)]
            enum TritonIdent {
                Left,
                Right,
                Zero,
            }
            let ident = match op {
                BinOp::Add if rk == Some(0) => Some(TritonIdent::Left),
                BinOp::Add if lk == Some(0) => Some(TritonIdent::Right),
                BinOp::Sub if rk == Some(0) => Some(TritonIdent::Left),
                BinOp::Mul if rk == Some(1) => Some(TritonIdent::Left),
                BinOp::Mul if lk == Some(1) => Some(TritonIdent::Right),
                BinOp::Mul if rk == Some(0) || lk == Some(0) => Some(TritonIdent::Zero),
                // `x / 1` and `x / k` with a known nonzero k and zero
                // dividend cannot trap; `x % 1` is always zero.
                BinOp::Div if rk == Some(1) => Some(TritonIdent::Left),
                BinOp::Div if lk == Some(0) && matches!(rk, Some(k) if k != 0) => {
                    Some(TritonIdent::Zero)
                }
                BinOp::Rem if rk == Some(1) => Some(TritonIdent::Zero),
                BinOp::Rem if lk == Some(0) && matches!(rk, Some(k) if k != 0) => {
                    Some(TritonIdent::Zero)
                }
                BinOp::BitAnd if rk == Some(-1) => Some(TritonIdent::Left),
                BinOp::BitAnd if lk == Some(-1) => Some(TritonIdent::Right),
                BinOp::BitOr | BinOp::BitXor if rk == Some(0) => Some(TritonIdent::Left),
                BinOp::BitOr | BinOp::BitXor if lk == Some(0) => Some(TritonIdent::Right),
                BinOp::Shl | BinOp::Shr if rk == Some(0) => Some(TritonIdent::Left),
                _ => None,
            };
            if let Some(ident) = ident {
                let _ = self.compile_expr(lhs)?;
                self.push_rax(span)?;
                let _ = self.compile_expr(rhs)?;
                self.pop_reg(Reg::Rcx, span)?; // lhs; RAX holds rhs
                match ident {
                    TritonIdent::Left => self.c.asm.mov_rr(Reg::Rax, Reg::Rcx),
                    TritonIdent::Right => {}
                    TritonIdent::Zero => self.c.asm.xor_eax_eax(),
                }
                return Ok(Type::Int);
            }
        }
        // Register fast path (no push/pop): `pinned_var <arith> imm`,
        // `imm <arith> pinned_var`, `pinned_var <cmp> imm`, and comparison
        // or commutative arithmetic between two pinned variables. The
        // general path below pushes RAX to the stack for every operation,
        // which dominates tight loops (each `i * 31 % 251` cost several
        // push/pop pairs; the C -O2 shape is a single imul + magic-free
        // rem by constant division). Only entered at depth 0 with pure
        // operands, so evaluation order is irrelevant.
        if self.depth == 0 {
            if let Some(ty) = self.try_compile_binary_regs(op, lhs, rhs, span)? {
                return Ok(ty);
            }
            // Pure arithmetic trees on either side: `(i * 3) % 7`,
            // `acc + (i * 3 % 7)`, `(h * 131 + buf[i]) % 1000003` is NOT
            // pure (index), so it falls through. Both operands must be
            // pure register trees (vars/immediates/arith only): compile
            // lhs to Rcx, rhs to R8, then the same emit_arith* helpers the
            // general path uses — but with zero stack traffic. Types are
            // checked via static_ty first so no invalid tree gets through.
            if matches!(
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
                    | BinOp::Eq
                    | BinOp::NotEq
                    | BinOp::Lt
                    | BinOp::Le
                    | BinOp::Gt
                    | BinOp::Ge
            ) && self.expr_pure_regs(lhs)
                && self.expr_pure_regs(rhs)
                && self.static_ty(lhs) == Some(Type::Int)
                && self.static_ty(rhs) == Some(Type::Int)
            {
                // rhs immediate? Use the imm helper (cheaper). lhs must
                // end up in Rcx, rhs result in Rax -> R8.
                if let Some(k) = self
                    .imm_operand(rhs)
                    .or_else(|| self.const_int_checked(rhs))
                {
                    let _ = self.compile_expr(lhs)?;
                    self.c.asm.mov_rr(Reg::Rcx, Reg::Rax);
                    let aop = bin_to_assign(op);
                    match aop {
                        Some(a) => {
                            self.emit_arith_imm(a, k, span)?;
                            return Ok(Type::Int);
                        }
                        None => {
                            // comparison with immediate rhs
                            super::emit_cmp_imm(&mut self.c.asm, Reg::Rcx, k);
                            let cond = match op {
                                BinOp::Lt => Cond::L,
                                BinOp::Le => Cond::Le,
                                BinOp::Gt => Cond::G,
                                BinOp::Ge => Cond::Ge,
                                BinOp::Eq => Cond::E,
                                _ => Cond::Ne,
                            };
                            self.c.asm.setcc_al(cond);
                            self.c.asm.movzx_eax_al();
                            return Ok(Type::Bool);
                        }
                    }
                }
                // General pure tree: lhs -> Rcx, rhs -> R8.
                let _ = self.compile_expr(lhs)?;
                // Save the left value on the stack: compiling the right
                // operand can itself use R10/R11 (register fast path,
                // eval_tree_reg), so a scratch register here would be
                // clobbered by nested expressions.
                self.push_rax(span)?;
                let _ = self.compile_expr(rhs)?;
                self.c.asm.mov_rr(Reg::R8, Reg::Rax);
                self.pop_reg(Reg::Rcx, span)?;
                if matches!(
                    op,
                    BinOp::Eq | BinOp::NotEq | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge
                ) {
                    self.c.asm.cmp_rr(Reg::Rcx, Reg::R8);
                    let cond = match op {
                        BinOp::Lt => Cond::L,
                        BinOp::Le => Cond::Le,
                        BinOp::Gt => Cond::G,
                        BinOp::Ge => Cond::Ge,
                        BinOp::Eq => Cond::E,
                        _ => Cond::Ne,
                    };
                    self.c.asm.setcc_al(cond);
                    self.c.asm.movzx_eax_al();
                    return Ok(Type::Bool);
                }
                let aop = bin_to_assign(op).unwrap();
                self.emit_arith(aop, span)?;
                return Ok(Type::Int);
            }
        }
        // Para operadores conmutativos o comparaciones, evalua primero el lado
        // mas caro y deja el literal a la derecha (menos instrucciones).
        let text_add = op == BinOp::Add
            && (self.static_ty(lhs) == Some(Type::Str) || self.static_ty(rhs) == Some(Type::Str));
        let (op, lhs, rhs) = match swap_operands(op) {
            Some(inv)
                if !text_add
                    && self.expr_is_side_effect_free(lhs)
                    && self.expr_is_side_effect_free(rhs)
                    && self.expr_cost(rhs) < self.expr_cost(lhs) =>
            {
                (inv, rhs, lhs)
            }
            _ => (op, lhs, rhs),
        };
        if op == BinOp::And || op == BinOp::Or {
            let lt = self.compile_expr(lhs)?;
            if lt != Type::Bool {
                return Err(self
                    .c
                    .err(lhs.span(), "'and' and 'or' only accept 'boolean'"));
            }
            let end = self.c.next_label("logic_end");
            let short = self.c.next_label("logic_short");
            self.c.asm.test_rr(Reg::Rax, Reg::Rax);
            if op == BinOp::And {
                self.c.asm.jcc(Cond::E, &short);
            } else {
                self.c.asm.jcc(Cond::Ne, &short);
            }
            let rt = self.compile_expr(rhs)?;
            if rt != Type::Bool {
                return Err(self
                    .c
                    .err(rhs.span(), "'and' and 'or' only accept 'boolean'"));
            }
            self.c.asm.test_rr(Reg::Rax, Reg::Rax);
            if op == BinOp::And {
                self.c.asm.jcc(Cond::E, &short);
                self.c.asm.mov_ri(Reg::Rax, 1);
                self.c.asm.jmp_label(&end);
                self.c.asm.label(&short);
                self.c.asm.xor_eax_eax();
            } else {
                self.c.asm.jcc(Cond::Ne, &short);
                self.c.asm.xor_eax_eax();
                self.c.asm.jmp_label(&end);
                self.c.asm.label(&short);
                self.c.asm.mov_ri(Reg::Rax, 1);
            }
            self.c.asm.label(&end);
            return Ok(Type::Bool);
        }

        let lt = self.compile_expr(lhs)?;
        if lt == Type::Void || lt.is_array() {
            return Err(self.c.err(lhs.span(), "invalid type in a binary operation"));
        }
        self.push_rax(span)?;
        let rt = self.compile_expr(rhs)?;
        if rt == Type::Void || rt.is_array() {
            return Err(self.c.err(rhs.span(), "invalid type in a binary operation"));
        }
        // Pointer arithmetic and comparisons. Both operands are already
        // evaluated: the left one sits on the expression stack and the
        // right one is in RAX.
        if lt.is_pointer_like() || rt.is_pointer_like() {
            match op {
                BinOp::Add | BinOp::Sub => {
                    if !(lt.is_ptr() || rt.is_ptr()) {
                        return Err(self.c.err(span, "function pointers do not support arithmetic"));
                    }
                    if op == BinOp::Add && lt.is_ptr() && rt == Type::Int {
                        self.scale_pointer_offset(Reg::Rax, &lt);
                        self.c.asm.mov_rr(Reg::R8, Reg::Rax);
                        self.pop_reg(Reg::Rcx, span)?;
                        self.c.asm.add_rr(Reg::Rcx, Reg::R8);
                        self.c.asm.mov_rr(Reg::Rax, Reg::Rcx);
                        return Ok(lt);
                    }
                    if op == BinOp::Add && rt.is_ptr() && lt == Type::Int {
                        self.c.asm.mov_rr(Reg::R8, Reg::Rax);
                        self.pop_reg(Reg::Rcx, span)?;
                        self.scale_pointer_offset(Reg::Rcx, &rt);
                        self.c.asm.add_rr(Reg::Rcx, Reg::R8);
                        self.c.asm.mov_rr(Reg::Rax, Reg::Rcx);
                        return Ok(rt);
                    }
                    if op == BinOp::Sub && lt.is_ptr() && rt == Type::Int {
                        self.scale_pointer_offset(Reg::Rax, &lt);
                        self.c.asm.mov_rr(Reg::R8, Reg::Rax);
                        self.pop_reg(Reg::Rcx, span)?;
                        self.c.asm.sub_rr(Reg::Rcx, Reg::R8);
                        self.c.asm.mov_rr(Reg::Rax, Reg::Rcx);
                        return Ok(lt);
                    }
                    if op == BinOp::Sub && lt.is_ptr() && rt.is_ptr() {
                        self.c.asm.mov_rr(Reg::R8, Reg::Rax);
                        self.pop_reg(Reg::Rcx, span)?;
                        self.c.asm.sub_rr(Reg::Rcx, Reg::R8);
                        self.c.asm.mov_rr(Reg::Rax, Reg::Rcx);
                        let size = match &lt {
                            Type::Ptr(elem) => elem.ptr_elem_size(),
                            _ => 1,
                        };
                        if size == 8 {
                            self.c.asm.sar_ri(Reg::Rax, 3);
                        } else if size > 1 {
                            self.c.asm.mov_ri(Reg::R10, size as i64);
                            self.c.asm.cqo();
                            self.c.asm.idiv_r(Reg::R10);
                        }
                        return Ok(Type::Int);
                    }
                    return Err(self.c.err(
                        span,
                        "pointer arithmetic needs a pointer and an integer, or two pointers of the same element type",
                    ));
                }
                BinOp::Eq | BinOp::NotEq | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                    if !(lt.is_pointer_like() && rt.is_pointer_like()) {
                        return Err(self.c.err(
                            span,
                            "a pointer can only be compared with another pointer (use 'null' for the null pointer)",
                        ));
                    }
                    if matches!(op, BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge)
                        && (matches!(lt, Type::Fn(_, _)) || matches!(rt, Type::Fn(_, _)))
                    {
                        return Err(self.c.err(span, "function pointers only support '==' and '!='"));
                    }
                    let cond = match op {
                        BinOp::Eq => Cond::E,
                        BinOp::NotEq => Cond::Ne,
                        BinOp::Lt => Cond::B,
                        BinOp::Le => Cond::Be,
                        BinOp::Gt => Cond::A,
                        _ => Cond::Ae,
                    };
                    self.c.asm.mov_rr(Reg::R8, Reg::Rax);
                    self.pop_reg(Reg::Rcx, span)?;
                    self.c.asm.cmp_rr(Reg::Rcx, Reg::R8);
                    self.c.asm.setcc_al(cond);
                    self.c.asm.movzx_eax_al();
                    return Ok(Type::Bool);
                }
                _ => {
                    return Err(self.c.err(
                        span,
                        "this operator does not accept pointer operands",
                    ));
                }
            }
        }
        match op {
            BinOp::Eq | BinOp::NotEq => {
                if lt != rt {
                    return Err(self
                        .c
                        .err(span, "both sides of the comparison must have the same type"));
                }
                if lt == Type::Str {
                    self.c.asm.mov_rr(Reg::Rdx, Reg::Rax);
                    self.pop_reg(Reg::Rcx, span)?;
                    self.c.used.insert(Builtin::StrEq);
                    self.call_label(&Builtin::StrEq.label());
                    if op == BinOp::NotEq {
                        self.c.asm.xor_ri(Reg::Rax, 1);
                    }
                    return Ok(Type::Bool);
                }
                if !matches!(lt, Type::Int | Type::Bool) {
                    return Err(self.c.err(span, "use 'str_eq' to compare text"));
                }
                if let Some(k) = self.imm_operand(rhs) {
                    self.pop_reg(Reg::Rcx, span)?;
                    super::emit_cmp_imm(&mut self.c.asm, Reg::Rcx, k);
                } else {
                    self.c.asm.mov_rr(Reg::R8, Reg::Rax);
                    self.pop_reg(Reg::Rcx, span)?;
                    self.c.asm.cmp_rr(Reg::Rcx, Reg::R8);
                }
                self.c
                    .asm
                    .setcc_al(if op == BinOp::Eq { Cond::E } else { Cond::Ne });
                self.c.asm.movzx_eax_al();
                Ok(Type::Bool)
            }
            BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                if lt != Type::Int || rt != Type::Int {
                    return Err(self
                        .c
                        .err(span, "ordering comparisons only accept 'integer'"));
                }
                if let Some(k) = self.imm_operand(rhs) {
                    self.pop_reg(Reg::Rcx, span)?;
                    super::emit_cmp_imm(&mut self.c.asm, Reg::Rcx, k);
                } else {
                    self.c.asm.mov_rr(Reg::R8, Reg::Rax);
                    self.pop_reg(Reg::Rcx, span)?;
                    self.c.asm.cmp_rr(Reg::Rcx, Reg::R8);
                }
                let cond = match op {
                    BinOp::Lt => Cond::L,
                    BinOp::Le => Cond::Le,
                    BinOp::Gt => Cond::G,
                    _ => Cond::Ge,
                };
                self.c.asm.setcc_al(cond);
                self.c.asm.movzx_eax_al();
                Ok(Type::Bool)
            }
            BinOp::Add if lt == Type::Str && rt == Type::Str => {
                self.c.asm.mov_rr(Reg::Rdx, Reg::Rax);
                self.pop_reg(Reg::Rcx, span)?;
                self.c.used.insert(Builtin::Concat);
                self.c.traps.insert(TrapKind::Arena);
                self.call_label(&Builtin::Concat.label());
                Ok(Type::Str)
            }
            _ => {
                if lt != Type::Int || rt != Type::Int {
                    return Err(self
                        .c
                        .err(span, "arithmetic and bit operations only accept 'integer'"));
                }
                let aop =
                    bin_to_assign(op).ok_or_else(|| self.c.err(span, "unsupported operator"))?;
                if let Some(k) = self.imm_operand(rhs) {
                    self.pop_reg(Reg::Rcx, span)?;
                    self.emit_arith_imm(aop, k, span)?;
                } else {
                    self.c.asm.mov_rr(Reg::R8, Reg::Rax);
                    self.pop_reg(Reg::Rcx, span)?;
                    self.emit_arith(aop, span)?;
                }
                Ok(Type::Int)
            }
        }
    }

    /// Fast path for `compile_binary`: both operands are pinned variables,
    /// immediates, or pinned-vs-immediate. Emits straight into RAX / R8
    /// without the push/pop of the general path. Returns `Ok(None)`
    /// (having emitted nothing) when the shape does not apply, so the
    /// caller falls back to the general path which also reports the
    /// type errors for these operators. Only pure variable/immediate
    /// operands qualify, so no side effect can be reordered or dropped,
    /// and `depth` must be 0 so no stack slot is being balanced.
    /// True when `e` is built only from integer variables, immediates, and
    /// arithmetic/bit operators over them: it can be compiled by the
    /// register fast path without any stack traffic or side effects.
    /// Name shadowing matters: a folded (constant) variable must resolve
    /// as an immediate, which `const_int_checked` handles via `fold_int`
    /// on the innermost binding.
    pub(crate) fn expr_pure_regs(&self, e: &Expr) -> bool {
        match e {
            Expr::Int(..) | Expr::Bool(..) => true,
            Expr::Var(n, _) => match self.lookup(n) {
                Some(v) => matches!(v.ty, Type::Int | Type::Bool),
                None => self.fold_int(n).is_some(),
            },
            Expr::Unary { op, expr, .. } => {
                (*op == UnOp::Neg || *op == UnOp::Not) && self.expr_pure_regs(expr)
            }
            Expr::Binary { op, lhs, rhs, .. } => {
                !matches!(op, BinOp::And | BinOp::Or)
                    && self.expr_pure_regs(lhs)
                    && self.expr_pure_regs(rhs)
            }
            _ => false,
        }
    }

    pub(crate) fn try_compile_binary_regs(
        &mut self,
        op: BinOp,
        lhs: &Expr,
        rhs: &Expr,
        span: Span,
    ) -> Result<Option<Type>, String> {
        if matches!(op, BinOp::And | BinOp::Or) {
            return Ok(None);
        }
        enum Opnd<'e> {
            Imm(i64),
            Var(Reg),
            Expr(&'e Expr),
        }
        fn classify<'e>(fc: &FnCompiler, e: &'e Expr) -> Opnd<'e> {
            let imm = fc.imm_operand(e).or_else(|| fc.const_int_checked(e));
            if let Some(k) = imm {
                return Opnd::Imm(k);
            }
            if let Expr::Var(n, _) = e {
                if let Some(v) = fc.lookup(n) {
                    if matches!(v.ty, Type::Int | Type::Bool) {
                        if let Some(r) = v.reg {
                            return Opnd::Var(r);
                        }
                    }
                }
            }
            Opnd::Expr(e)
        }
        let lhs_o = classify(self, lhs);
        let rhs_o = classify(self, rhs);
        // Only enter the fast path when every Expr operand is something
        // eval_tree_reg can actually lower. Otherwise fall back to the
        // general path instead of emitting an internal error.
        if let Opnd::Expr(e) = &lhs_o {
            if !self.expr_pure_regs(e) {
                return Ok(None);
            }
        }
        if let Opnd::Expr(e) = &rhs_o {
            if !self.expr_pure_regs(e) {
                return Ok(None);
            }
        }
        let aop = bin_to_assign(op);
        let is_cmp = matches!(op, BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge);
        let is_eq = matches!(op, BinOp::Eq | BinOp::NotEq);
        let arg_ty = |e: &Expr| -> Option<Type> {
            match e {
                Expr::Var(n, _) => self.lookup(n).map(|v| v.ty).filter(|t| !t.is_array()),
                _ => self.static_ty(e),
            }
        };
        let ret_ty = if is_cmp || is_eq {
            Type::Bool
        } else {
            Type::Int
        };
        let new_ret = ret_ty;
        let ok_operand = |o: &Opnd| -> bool {
            match o {
                Opnd::Imm(_) | Opnd::Var(_) => true,
                Opnd::Expr(e) => {
                    if aop.is_some() {
                        self.int_expr_into_supported(e)
                    } else {
                        // Comparisons evaluate both sides with
                        // eval_tree_reg, which only handles variables,
                        // immediates and arithmetic chains. Anything else
                        // must fall back to the general path instead of
                        // failing with an internal error.
                        is_eq && self.int_expr_into_supported(e)
                    }
                }
            }
        };
        if !ok_operand(&lhs_o) || !ok_operand(&rhs_o) {
            return Ok(None);
        }
        // Plain non-negated integer arithmetic can use the estimate-aware
        // pure-tree path below, which needs only two scratch registers.
        if !is_cmp && !is_eq {
            let plain = matches!(
                op,
                BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor
            ) && !matches!(lhs, Expr::Unary { op: UnOp::Neg, .. })
                && !matches!(rhs, Expr::Unary { op: UnOp::Neg, .. });
            if !plain {
                return Ok(None);
            }
        }
        if !is_cmp && !is_eq && aop.is_none() {
            return Ok(None);
        }
        if is_cmp || is_eq {
            let lt = arg_ty(lhs);
            let rt = arg_ty(rhs);
            if is_cmp && (lt == Some(Type::Bool) || rt == Some(Type::Bool)) {
                return Err(self
                    .c
                    .err(span, "ordering comparisons only accept 'integer'"));
            }
            if is_eq {
                if let (Opnd::Var(_), Opnd::Var(_)) = (&lhs_o, &rhs_o) {
                    if lt != rt {
                        return Err(self
                            .c
                            .err(span, "both sides of the comparison must have the same type"));
                    }
                }
            }
        } else if arg_ty(lhs) == Some(Type::Bool) || arg_ty(rhs) == Some(Type::Bool) {
            return Err(self
                .c
                .err(span, "arithmetic and bit operations only accept 'integer'"));
        }
        let cond = match op {
            BinOp::Lt => Cond::L,
            BinOp::Le => Cond::Le,
            BinOp::Gt => Cond::G,
            BinOp::Ge => Cond::Ge,
            BinOp::Eq => Cond::E,
            _ => Cond::Ne,
        };
        let inv = match op {
            BinOp::Lt => Cond::G,
            BinOp::Le => Cond::Ge,
            BinOp::Gt => Cond::L,
            BinOp::Ge => Cond::Le,
            BinOp::Eq => Cond::E,
            _ => Cond::Ne,
        };
        if is_cmp || is_eq {
            match (&lhs_o, &rhs_o) {
                (Opnd::Imm(k), Opnd::Var(r)) => {
                    // k op r  <=>  r inv-op k
                    super::emit_cmp_imm(&mut self.c.asm, *r, *k);
                    self.c.asm.setcc_al(inv);
                }
                (Opnd::Var(r), Opnd::Imm(k)) => {
                    super::emit_cmp_imm(&mut self.c.asm, *r, *k);
                    self.c.asm.setcc_al(cond);
                }
                (Opnd::Var(a), Opnd::Var(b)) => {
                    self.c.asm.cmp_rr(*a, *b);
                    self.c.asm.setcc_al(cond);
                }
                (Opnd::Imm(k1), Opnd::Imm(k2)) => {
                    self.c.asm.mov_ri(Reg::Rax, *k1);
                    super::emit_cmp_imm(&mut self.c.asm, Reg::Rax, *k2);
                    self.c.asm.setcc_al(cond);
                }
                (Opnd::Expr(e), Opnd::Imm(k)) => {
                    let screen = self.eval_tree_reg(e, 0)?;
                    super::emit_cmp_imm(&mut self.c.asm, screen, *k);
                    self.c.asm.setcc_al(cond);
                }
                (Opnd::Imm(k), Opnd::Expr(e)) => {
                    let screen = self.eval_tree_reg(e, 0)?;
                    super::emit_cmp_imm(&mut self.c.asm, screen, *k);
                    self.c.asm.setcc_al(inv);
                }
                (Opnd::Var(r), Opnd::Expr(e)) => {
                    let screen = self.eval_tree_reg(e, 0)?;
                    self.c.asm.cmp_rr(*r, screen);
                    self.c.asm.setcc_al(cond);
                }
                (Opnd::Expr(e), Opnd::Var(r)) => {
                    let screen = self.eval_tree_reg(e, 0)?;
                    self.c.asm.cmp_rr(screen, *r);
                    self.c.asm.setcc_al(cond);
                }
                (Opnd::Expr(a), Opnd::Expr(b)) => {
                    // Save the first side on the stack: evaluating the second
                    // side may use R10/R11 as scratch (division, large
                    // immediates) and must not clobber the first result.
                    let ra = self.eval_tree_reg(a, 0)?;
                    self.push_reg(ra, span)?;
                    let rb = self.eval_tree_reg(b, 1)?;
                    self.pop_reg(ra, span)?;
                    self.c.asm.cmp_rr(ra, rb);
                    self.c.asm.setcc_al(cond);
                }
            }
            self.c.asm.movzx_eax_al();
            return Ok(Some(new_ret));
        }
        // Arithmetic / bit operations: both sides must be integers.
        match (&lhs_o, &rhs_o) {
            (Opnd::Var(dst), Opnd::Imm(k)) if Self::imm_op_supported(op, *k) => {
                // Never mutate the variable's pinned register: evaluate into
                // a scratch copy (the result goes to RAX anyway).
                let d = *dst;
                if d != Reg::Rax {
                    self.c.asm.mov_rr(Reg::Rax, d);
                }
                self.apply_int_imm_into(Reg::Rax, op, *k);
                Ok(Some(Type::Int))
            }
            (Opnd::Imm(k), Opnd::Var(dst)) if Self::is_commutative_bin(op) => {
                let d = *dst;
                if d != Reg::Rax {
                    self.c.asm.mov_rr(Reg::Rax, d);
                }
                self.apply_int_imm_into(Reg::Rax, op, *k);
                Ok(Some(Type::Int))
            }
            (Opnd::Var(dst), Opnd::Var(src)) if *dst != *src => {
                let d = *dst;
                let s = *src;
                if d != Reg::Rax {
                    self.c.asm.mov_rr(Reg::Rax, d);
                }
                self.apply_int_reg_into(Reg::Rax, op, s);
                Ok(Some(Type::Int))
            }
            (Opnd::Expr(e), Opnd::Imm(k)) if Self::imm_op_supported(op, *k) => {
                let r = self.eval_tree_reg(e, 0)?;
                self.apply_int_imm_into(r, op, *k);
                self.c.asm.mov_rr(Reg::Rax, r);
                Ok(Some(Type::Int))
            }
            (Opnd::Imm(k), Opnd::Expr(e)) if Self::is_commutative_bin(op) => {
                let r = self.eval_tree_reg(e, 0)?;
                self.apply_int_imm_into(r, op, *k);
                self.c.asm.mov_rr(Reg::Rax, r);
                Ok(Some(Type::Int))
            }
            (Opnd::Expr(a), Opnd::Expr(b)) => {
                // Keep the first side on the stack while the second is
                // evaluated: its scratch use of R10/R11 would otherwise
                // overwrite the left operand.
                let ra = self.eval_tree_reg(a, 0)?;
                self.push_reg(ra, span)?;
                let rb = self.eval_tree_reg(b, 1)?;
                self.pop_reg(ra, span)?;
                self.apply_int_reg_into(ra, op, rb);
                self.c.asm.mov_rr(Reg::Rax, ra);
                Ok(Some(Type::Int))
            }
            (Opnd::Var(d), Opnd::Expr(e)) => {
                let d = *d;
                let r = self.eval_tree_reg(e, 0)?;
                if d != Reg::Rax {
                    self.c.asm.mov_rr(Reg::Rax, d);
                }
                self.apply_int_reg_into(Reg::Rax, op, r);
                Ok(Some(Type::Int))
            }
            (Opnd::Expr(e), Opnd::Var(s)) => {
                let s = *s;
                let r = self.eval_tree_reg(e, 0)?;
                self.apply_int_reg_into(r, op, s);
                self.c.asm.mov_rr(Reg::Rax, r);
                Ok(Some(Type::Int))
            }
            _ => Ok(None),
        }
    }

    /// Evaluate a pure integer expression tree of the form
    /// `leaf (<op> const)*` directly into the scratch register `slot`,
    /// returning that register. `slot` must differ from any variable
    /// register the tree reads or writes.
    pub(crate) fn eval_tree_reg(&mut self, e: &Expr, slot: usize) -> Result<Reg, String> {
        if self.static_ty(e) == Some(Type::Int) {
            if let Some(k) = self.const_int_checked(e) {
                let r = self.expr_reg(slot);
                self.c.asm.mov_ri(r, k);
                return Ok(r);
            }
        }
        match e {
            Expr::Var(name, span) => {
                if let Some(k) = self.fold_int(name) {
                    let r = self.expr_reg(slot);
                    self.c.asm.mov_ri(r, k);
                    return Ok(r);
                }
                if self.lookup(name).is_none() {
                    let r = self.expr_reg(slot);
                    self.load_const_into(name, *span, r)?;
                    return Ok(r);
                }
                let var = self.lookup(name).unwrap();
                let r = self.expr_reg(slot);
                self.load_var(&var, r);
                Ok(r)
            }
            Expr::Int(k, _) => {
                let r = self.expr_reg(slot);
                self.c.asm.mov_ri(r, *k);
                Ok(r)
            }
            Expr::Unary { op, expr, .. } => {
                let r = self.eval_tree_reg(expr, slot)?;
                match op {
                    UnOp::Neg => {
                        self.c.asm.neg_r(r);
                        self.emit_overflow_check();
                    }
                    UnOp::Not => self.c.asm.xor_ri(r, 1),
                }
                Ok(r)
            }
            Expr::Binary { op, lhs, rhs, .. } => {
                let (chain, k) = if let Some(k) = self.const_int_checked(rhs) {
                    (lhs.as_ref(), k)
                } else if let Some(k) = self.const_int_checked(lhs) {
                    if !Self::is_commutative_bin(*op) {
                        return Err(self
                            .c
                            .err(e.span(), "internal error: unsupported register expression"));
                    }
                    (rhs.as_ref(), k)
                } else {
                    return Err(self
                        .c
                        .err(e.span(), "internal error: unsupported register expression"));
                };
                let r = self.eval_tree_reg(chain, slot)?;
                self.apply_int_imm_into(r, *op, k);
                Ok(r)
            }
            _ => Err(self
                .c
                .err(e.span(), "internal error: unsupported register expression")),
        }
    }

    /// `dst = dst <op> src` for unchecked integer operations (add, sub, mul
    /// and bitwise). `dst` and `src` must differ.
    pub(crate) fn apply_int_reg_into(&mut self, dst: Reg, op: BinOp, src: Reg) {
        match op {
            BinOp::Add => {
                self.c.asm.add_rr(dst, src);
                self.emit_overflow_check();
            }
            BinOp::Sub => {
                self.c.asm.sub_rr(dst, src);
                self.emit_overflow_check();
            }
            BinOp::Mul => {
                self.c.asm.imul_rr(dst, src);
                self.emit_overflow_check();
            }
            BinOp::BitAnd => self.c.asm.and_rr(dst, src),
            BinOp::BitOr => self.c.asm.or_rr(dst, src),
            BinOp::BitXor => self.c.asm.xor_rr(dst, src),
            BinOp::Div | BinOp::Rem => {
                // `idiv` always divides RDX:RAX: keep src in R10 when `src`
                // is the accumulator or the high half.
                let divisor = if src == Reg::Rax || src == Reg::Rdx {
                    self.c.asm.mov_rr(Reg::R10, src);
                    Reg::R10
                } else {
                    src
                };
                if dst != Reg::Rax {
                    self.c.asm.mov_rr(Reg::Rax, dst);
                }
                self.c.asm.cqo();
                self.c.asm.idiv_r(divisor);
                let result = if op == BinOp::Div { Reg::Rax } else { Reg::Rdx };
                if dst != result {
                    self.c.asm.mov_rr(dst, result);
                }
            }
            BinOp::Shl | BinOp::Shr => {
                // Variable shifts need the count in CL; keep it alive when
                // `src` is the destination register itself.
                if src == Reg::Rcx {
                    self.c.asm.mov_rr(Reg::R10, src);
                    self.c.asm.mov_rr(Reg::Rcx, Reg::R10);
                } else {
                    self.c.asm.mov_rr(Reg::Rcx, src);
                }
                if op == BinOp::Shl {
                    self.c.asm.shl_cl(dst);
                } else {
                    self.c.asm.sar_cl(dst);
                }
            }
            _ => {}
        }
    }

    /// `Rcx = Rcx <op> k`, where `k` is a compile-time constant that may not
    /// fit in an imm32 (for example 1000003). Constants become immediates
    /// where the ISA allows it, which keeps the generated code compact.
    pub(crate) fn emit_arith_imm(&mut self, op: AssignOp, k: i64, span: Span) -> Result<(), String> {
        let small = k >= i32::MIN as i64 && k <= i32::MAX as i64;
        match op {
            AssignOp::Add => {
                if small {
                    self.c.asm.add_ri(Reg::Rcx, k);
                } else {
                    self.c.asm.mov_ri(Reg::R8, k);
                    self.c.asm.add_rr(Reg::Rcx, Reg::R8);
                }
                self.emit_overflow_check();
                self.c.asm.mov_rr(Reg::Rax, Reg::Rcx);
            }
            AssignOp::Sub => {
                if small {
                    self.c.asm.sub_ri(Reg::Rcx, k);
                } else {
                    self.c.asm.mov_ri(Reg::R8, k);
                    self.c.asm.sub_rr(Reg::Rcx, Reg::R8);
                }
                self.emit_overflow_check();
                self.c.asm.mov_rr(Reg::Rax, Reg::Rcx);
            }
            AssignOp::Mul => {
                if small {
                    self.c.asm.imul_ri(Reg::Rcx, k as i32);
                } else {
                    self.c.asm.mov_ri(Reg::R8, k);
                    self.c.asm.imul_rr(Reg::Rcx, Reg::R8);
                }
                self.emit_overflow_check();
                self.c.asm.mov_rr(Reg::Rax, Reg::Rcx);
            }
            AssignOp::BitAnd => {
                if small {
                    self.c.asm.and_ri(Reg::Rcx, k);
                } else {
                    self.c.asm.mov_ri(Reg::R8, k);
                    self.c.asm.and_rr(Reg::Rcx, Reg::R8);
                }
                self.c.asm.mov_rr(Reg::Rax, Reg::Rcx);
            }
            AssignOp::BitOr => {
                if small {
                    self.c.asm.or_ri(Reg::Rcx, k);
                } else {
                    self.c.asm.mov_ri(Reg::R8, k);
                    self.c.asm.or_rr(Reg::Rcx, Reg::R8);
                }
                self.c.asm.mov_rr(Reg::Rax, Reg::Rcx);
            }
            AssignOp::BitXor => {
                if small {
                    self.c.asm.xor_ri(Reg::Rcx, k);
                } else {
                    self.c.asm.mov_ri(Reg::R8, k);
                    self.c.asm.xor_rr(Reg::Rcx, Reg::R8);
                }
                self.c.asm.mov_rr(Reg::Rax, Reg::Rcx);
            }
            AssignOp::Shl | AssignOp::Shr if (0..64).contains(&k) => {
                self.c.asm.mov_rr(Reg::Rax, Reg::Rcx);
                if op == AssignOp::Shl {
                    self.c.asm.shl_ri(Reg::Rax, k as u8);
                } else {
                    self.c.asm.sar_ri(Reg::Rax, k as u8);
                }
            }
            AssignOp::Div | AssignOp::Rem if k != 0 && k != -1 => {
                let mag = k as u64;
                let pow2 = mag.is_power_of_two() && mag <= (1u64 << 62);
                if pow2 && mag == 1 {
                    if op == AssignOp::Div {
                        self.c.asm.mov_rr(Reg::Rax, Reg::Rcx);
                    } else {
                        self.c.asm.xor_eax_eax();
                    }
                } else if pow2 {
                    let s = mag.trailing_zeros() as u8; // 1..=62
                    self.c.asm.mov_rr(Reg::Rax, Reg::Rcx);
                    let bop = if op == AssignOp::Rem {
                        BinOp::Rem
                    } else {
                        BinOp::Div
                    };
                    self.emit_div_rem_pow2(Reg::Rax, bop, s);
                } else if self.c.triton && k != 0 && k != -1 && magic_signed(k).is_some() {
                    // --triton: magic-number division instead of `idiv`
                    // (Granlund-Montgomery): q = ((x * M) >> 64 >> s) - (x >> 63).
                    let (magic, shift) = magic_signed(k).unwrap();
                    self.c.asm.mov_ri(Reg::Rax, magic as i64);
                    self.c.asm.imul_rdx_rax_r(Reg::Rcx); // RDX:RAX = M * x
                    if shift > 0 {
                        self.c.asm.sar_ri(Reg::Rdx, shift);
                    }
                    self.c.asm.mov_rr(Reg::R11, Reg::Rcx);
                    self.c.asm.sar_ri(Reg::R11, 63); // x >> 63
                    self.c.asm.sub_rr(Reg::Rdx, Reg::R11); // q = x / |k|
                    if k < 0 {
                        self.c.asm.neg_r(Reg::Rdx);
                    }
                    if op == AssignOp::Div {
                        self.c.asm.mov_rr(Reg::Rax, Reg::Rdx);
                    } else {
                        // r = x - q * k, with the full 64-bit divisor
                        self.c.asm.mov_rr(Reg::R10, Reg::Rdx);
                        self.c.asm.mov_ri(Reg::R11, k);
                        self.c.asm.imul_rr(Reg::R10, Reg::R11);
                        self.c.asm.mov_rr(Reg::Rax, Reg::Rcx);
                        self.c.asm.sub_rr(Reg::Rax, Reg::R10);
                    }
                } else {
                    // Non-power-of-two constant divisor: a real `idiv`.
                    self.c.asm.mov_ri(Reg::R8, k);
                    self.c.asm.mov_rr(Reg::Rax, Reg::Rcx);
                    self.c.asm.cqo();
                    self.c.asm.idiv_r(Reg::R8);
                    if op == AssignOp::Rem {
                        self.c.asm.mov_rr(Reg::Rax, Reg::Rdx);
                    }
                }
            }
            _ => {
                self.c.asm.mov_ri(Reg::R8, k);
                self.emit_arith(op, span)?;
            }
        }
        Ok(())
    }

    pub(crate) fn emit_arith(&mut self, op: AssignOp, span: Span) -> Result<(), String> {
        match op {
            AssignOp::Add => {
                self.c.asm.add_rr(Reg::Rcx, Reg::R8);
                self.emit_overflow_check();
                self.c.asm.mov_rr(Reg::Rax, Reg::Rcx);
            }
            AssignOp::Sub => {
                self.c.asm.sub_rr(Reg::Rcx, Reg::R8);
                self.emit_overflow_check();
                self.c.asm.mov_rr(Reg::Rax, Reg::Rcx);
            }
            AssignOp::Mul => {
                self.c.asm.imul_rr(Reg::Rcx, Reg::R8);
                self.emit_overflow_check();
                self.c.asm.mov_rr(Reg::Rax, Reg::Rcx);
            }
            AssignOp::BitAnd => {
                self.c.asm.and_rr(Reg::Rcx, Reg::R8);
                self.c.asm.mov_rr(Reg::Rax, Reg::Rcx);
            }
            AssignOp::BitOr => {
                self.c.asm.or_rr(Reg::Rcx, Reg::R8);
                self.c.asm.mov_rr(Reg::Rax, Reg::Rcx);
            }
            AssignOp::BitXor => {
                self.c.asm.xor_rr(Reg::Rcx, Reg::R8);
                self.c.asm.mov_rr(Reg::Rax, Reg::Rcx);
            }
            AssignOp::Shl | AssignOp::Shr => {
                let ok = self.c.next_label("shift_ok");
                self.c.asm.cmp_ri(Reg::R8, 64);
                self.c.asm.jcc(Cond::B, &ok);
                self.emit_trap(TrapKind::Shift);
                self.c.asm.label(&ok);
                self.c.asm.mov_rr(Reg::Rax, Reg::Rcx);
                self.c.asm.mov_rr(Reg::Rcx, Reg::R8);
                if op == AssignOp::Shl {
                    self.c.asm.shl_cl(Reg::Rax);
                } else {
                    self.c.asm.sar_cl(Reg::Rax);
                }
            }
            AssignOp::Div | AssignOp::Rem => {
                let nonzero = self.c.next_label("div_nonzero");
                let normal = self.c.next_label("div_normal");
                self.c.asm.test_rr(Reg::R8, Reg::R8);
                self.c.asm.jcc(Cond::Ne, &nonzero);
                self.emit_trap(TrapKind::Division);
                self.c.asm.label(&nonzero);
                self.c.asm.cmp_ri(Reg::R8, -1);
                self.c.asm.jcc(Cond::Ne, &normal);
                self.c.asm.mov_ri(Reg::R11, i64::MIN);
                self.c.asm.cmp_rr(Reg::Rcx, Reg::R11);
                self.c.asm.jcc(Cond::Ne, &normal);
                self.emit_trap(TrapKind::Division);
                self.c.asm.label(&normal);
                self.c.asm.mov_rr(Reg::Rax, Reg::Rcx);
                self.c.asm.cqo();
                self.c.asm.idiv_r(Reg::R8);
                if op == AssignOp::Rem {
                    self.c.asm.mov_rr(Reg::Rax, Reg::Rdx);
                }
            }
            AssignOp::Set => return Err(self.c.err(span, "invalid assignment operator")),
        }
        Ok(())
    }
}
