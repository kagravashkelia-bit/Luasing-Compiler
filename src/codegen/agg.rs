use super::*;

impl<'a, 'b> FnCompiler<'a, 'b> {
    /// Copy `size` bytes from [src] to [dst], memmove-style: overlapping
    /// ranges copy backwards when dst > src. Uses RAX and R10 as scratch;
    /// dst and src registers are preserved.
    pub(crate) fn emit_mem_copy_regs(&mut self, dst: Reg, src: Reg, size: usize) {
        let forward = self.c.next_label("copy_fwd");
        let back = self.c.next_label("copy_back");
        let done = self.c.next_label("copy_done");
        self.c.asm.cmp_rr(dst, src);
        self.c.asm.jcc(Cond::E, &done);
        self.c.asm.jcc(Cond::B, &forward);
        self.c.asm.mov_rr(Reg::R10, src);
        self.c.asm.add_ri(Reg::R10, size as i64);
        self.c.asm.cmp_rr(dst, Reg::R10);
        self.c.asm.jcc(Cond::Ae, &forward);
        self.c.asm.jmp_label(&back);
        self.c.asm.label(&forward);
        self.c.asm.xor_eax_eax();
        let loop_l = self.c.next_label("copy_loop");
        self.c.asm.label(&loop_l);
        self.c.asm.cmp_ri(Reg::Rax, size as i64);
        self.c.asm.jcc(Cond::Ae, &done);
        self.c
            .asm
            .movzx_rm8(Reg::R10, Mem::index(src, Reg::Rax, 1, 0));
        self.c
            .asm
            .mov_mr_byte(Mem::index(dst, Reg::Rax, 1, 0), Reg::R10);
        self.c.asm.inc_r(Reg::Rax);
        self.c.asm.jmp_label(&loop_l);
        self.c.asm.label(&back);
        self.c.asm.mov_ri(Reg::Rax, size as i64);
        let back_l = self.c.next_label("copy_back_loop");
        self.c.asm.label(&back_l);
        self.c.asm.dec_r(Reg::Rax);
        self.c
            .asm
            .movzx_rm8(Reg::R10, Mem::index(src, Reg::Rax, 1, 0));
        self.c
            .asm
            .mov_mr_byte(Mem::index(dst, Reg::Rax, 1, 0), Reg::R10);
        self.c.asm.test_rr(Reg::Rax, Reg::Rax);
        self.c.asm.jcc(Cond::Ne, &back_l);
        self.c.asm.label(&done);
    }

    /// Compute an address `base + index * size` into RAX. `size` may be any
    /// record/array width (not only the x86 SIB scales 1/2/4/8).
    pub(crate) fn emit_scaled_addr(&mut self, base: Reg, index: Reg, size: usize) {
        self.c.asm.mov_rr(Reg::Rax, index);
        if size == 8 {
            self.c.asm.shl_ri(Reg::Rax, 3);
        } else if size > 1 {
            self.c.asm.mov_ri(Reg::R10, size as i64);
            self.c.asm.imul_rr(Reg::Rax, Reg::R10);
        }
        self.c.asm.add_rr(Reg::Rax, base);
    }

    /// Return the storage type of an lvalue and leave its address in RAX.
    /// Supports variables, globals, fields, pointer/array elements and `*p`.
    pub(crate) fn lvalue_addr(&mut self, e: &Expr) -> Result<Type, String> {
        match e {
            Expr::Var(name, span) => {
                if let Some(var) = self.lookup(name) {
                    let ty = var.ty.clone();
                    if matches!(ty, Type::Struct(_, _)) {
                        self.c
                            .asm
                            .lea(Reg::Rax, Mem::base(Reg::Rbp, -(var.offset as i32)));
                        return Ok(ty);
                    }
                    if var.param_out {
                        self.load_slot(var.offset, Reg::Rax);
                        return Ok(ty);
                    }
                    self.materialize_for_out(name, &var);
                    self.demote_pinned(name);
                    self.literal_lets.remove(name);
                    self.alias_lets.remove(name);
                    self.c
                        .asm
                        .lea(Reg::Rax, Mem::base(Reg::Rbp, -(var.offset as i32)));
                    return Ok(ty);
                }
                if let Some(g) = self.c.globals.get(name).cloned() {
                    self.c.asm.lea(Reg::Rax, Mem::rip(&g.label));
                    return Ok(g.ty);
                }
                Err(self.c.err(*span, &format!("undeclared variable: {name}")))
            }
            Expr::Deref(inner, span) => {
                let t = self.compile_expr(inner)?;
                if let Type::Ptr(elem) = t {
                    self.emit_null_check(Reg::Rax);
                    Ok(*elem)
                } else {
                    let _ = span;
                    Err(self.c.err(inner.span(), "cannot dereference a non-pointer value"))
                }
            }
            Expr::Field { base, field, span } => {
                let rec = self.field_base_addr(base, field)?;
                let def = self
                    .c
                    .records
                    .get(&rec)
                    .cloned()
                    .ok_or_else(|| self.c.err(*span, "unknown record type"))?;
                let fd = def
                    .fields
                    .iter()
                    .find(|f| f.name == *field)
                    .cloned()
                    .ok_or_else(|| {
                        self.c
                            .err(*span, &format!("record {} has no field '{}'", rec, field))
                    })?;
                if fd.offset != 0 {
                    self.c.asm.add_ri(Reg::Rax, fd.offset as i64);
                }
                Ok(fd.ty)
            }
            Expr::Index { name, index, span } => {
                let var = self.lookup_index_var(name).ok_or_else(|| {
                    self.c.err(*span, &format!("undeclared variable: {name}"))
                })?;
                match var.ty.clone() {
                    Type::Ptr(elem) => {
                        self.load_var(&var, Reg::Rdx);
                        self.emit_null_check(Reg::Rdx);
                        self.push_reg(Reg::Rdx, *span)?;
                        let it = self.compile_expr(index)?;
                        if it != Type::Int {
                            return Err(self.c.err(index.span(), "the index must be 'integer'"));
                        }
                        self.c.asm.mov_rr(Reg::Rcx, Reg::Rax);
                        self.pop_reg(Reg::Rdx, *span)?;
                        self.emit_scaled_addr(Reg::Rdx, Reg::Rcx, elem.ptr_elem_size());
                        Ok(*elem)
                    }
                    Type::Array(n) => {
                        let it = self.compile_expr(index)?;
                        if it != Type::Int {
                            return Err(self.c.err(index.span(), "the index must be 'integer'"));
                        }
                        self.c.asm.mov_rr(Reg::Rcx, Reg::Rax);
                        self.array_base(&var, Reg::Rdx);
                        self.bounds_check(n);
                        self.c.asm.mov_rr(Reg::Rax, Reg::Rdx);
                        self.c.asm.add_rr(Reg::Rax, Reg::Rcx);
                        Ok(Type::Byte)
                    }
                    Type::IntArray(n) => {
                        let it = self.compile_expr(index)?;
                        if it != Type::Int {
                            return Err(self.c.err(index.span(), "the index must be 'integer'"));
                        }
                        self.c.asm.mov_rr(Reg::Rcx, Reg::Rax);
                        self.array_base(&var, Reg::Rdx);
                        self.bounds_check(n);
                        self.emit_scaled_addr(Reg::Rdx, Reg::Rcx, 8);
                        Ok(Type::Int)
                    }
                    Type::Str => {
                        let it = self.compile_expr(index)?;
                        if it != Type::Int {
                            return Err(self.c.err(index.span(), "the index must be 'integer'"));
                        }
                        self.c.asm.mov_rr(Reg::Rcx, Reg::Rax);
                        self.load_var(&var, Reg::Rdx);
                        self.text_bounds_check()?;
                        self.c.asm.lea(Reg::Rax, Mem::index(Reg::Rdx, Reg::Rcx, 1, 0));
                        Ok(Type::Byte)
                    }
                    _ => Err(self.c.err(*span, &format!("{} is not an indexable lvalue", name))),
                }
            }
            Expr::IndexPost { base, index, span } => {
                let bt = self
                    .static_ty(base)
                    .ok_or_else(|| self.c.err(*span, "unknown base type for indexing"))?;
                match bt {
                    Type::Ptr(elem) => {
                        self.compile_expr(base)?;
                        self.push_rax(*span)?;
                        let it = self.compile_expr(index)?;
                        if it != Type::Int {
                            return Err(self.c.err(index.span(), "the index must be 'integer'"));
                        }
                        self.c.asm.mov_rr(Reg::Rcx, Reg::Rax);
                        self.pop_reg(Reg::Rdx, *span)?;
                        self.emit_null_check(Reg::Rdx);
                        self.emit_scaled_addr(Reg::Rdx, Reg::Rcx, elem.ptr_elem_size());
                        Ok(*elem)
                    }
                    Type::Array(n) => {
                        self.lvalue_addr(base)?;
                        self.push_rax(*span)?;
                        let it = self.compile_expr(index)?;
                        if it != Type::Int {
                            return Err(self.c.err(index.span(), "the index must be 'integer'"));
                        }
                        self.c.asm.mov_rr(Reg::Rcx, Reg::Rax);
                        self.pop_reg(Reg::Rdx, *span)?;
                        self.bounds_check(n);
                        self.c.asm.mov_rr(Reg::Rax, Reg::Rdx);
                        self.c.asm.add_rr(Reg::Rax, Reg::Rcx);
                        Ok(Type::Byte)
                    }
                    Type::IntArray(n) => {
                        self.lvalue_addr(base)?;
                        self.push_rax(*span)?;
                        let it = self.compile_expr(index)?;
                        if it != Type::Int {
                            return Err(self.c.err(index.span(), "the index must be 'integer'"));
                        }
                        self.c.asm.mov_rr(Reg::Rcx, Reg::Rax);
                        self.pop_reg(Reg::Rdx, *span)?;
                        self.bounds_check(n);
                        self.emit_scaled_addr(Reg::Rdx, Reg::Rcx, 8);
                        Ok(Type::Int)
                    }
                    _ => Err(self.c.err(*span, "indexed lvalue must be a pointer or array")),
                }
            }
            other => Err(self
                .c
                .err(other.span(), "this expression is not an assignable location")),
        }
    }

    /// Leave the address of a record value/expression in RAX and return its
    /// Struct type. Lvalues use their existing storage; constructors and
    /// record-returning calls materialize a temporary stack slot.
    pub(crate) fn record_source_addr(&mut self, e: &Expr) -> Result<Type, String> {
        match e {
            Expr::RecordLit { span, .. } => {
                let ty = self
                    .static_ty(e)
                    .ok_or_else(|| self.c.err(*span, "unknown record type"))?;
                let Type::Struct(rname, size) = ty.clone() else {
                    return Err(self.c.err(*span, "expected a record constructor"));
                };
                let def = self
                    .c
                    .records
                    .get(&rname)
                    .cloned()
                    .ok_or_else(|| self.c.err(*span, "unknown record type"))?;
                let off = self.alloc_array(size, *span)?;
                self.compile_record_init(off, &def, e, *span)?;
                self.c
                    .asm
                    .lea(Reg::Rax, Mem::base(Reg::Rbp, -(off as i32)));
                Ok(ty)
            }
            Expr::Call { span, .. } => {
                let ty = self
                    .static_ty(e)
                    .ok_or_else(|| self.c.err(*span, "unknown call type"))?;
                if matches!(ty, Type::Struct(_, _)) {
                    self.compile_expr(e)?;
                    Ok(ty)
                } else {
                    self.lvalue_addr(e)
                }
            }
            _ => self.lvalue_addr(e),
        }
    }

    /// Leave the address of the record behind `base` in RAX and return the
    /// record type name. A pointer to a record is auto-dereferenced.
    ///
    /// Every failure names the base and the field: `b.x` with an array `b`
    /// says that `b` is `bytes[64]` and has no fields, and `Nope.b` says that
    /// `Nope` is unknown, instead of a bare "unknown field base type".
    pub(crate) fn field_base_addr(&mut self, base: &Expr, field: &str) -> Result<String, String> {
        let Some(bt) = self.static_ty(base) else {
            if let Expr::Var(name, _) = base {
                let known = self
                    .lookup(name)
                    .map(|v| v.ty.clone())
                    .or_else(|| self.c.globals.get(name).map(|g| g.ty.clone()))
                    .or_else(|| self.const_ty(name));
                if let Some(ty) = known {
                    return Err(self.c.err(
                        base.span(),
                        &format!(
                            "cannot access `.{field}`: `{name}` is `{}`, which has no fields",
                            ty.name()
                        ),
                    ));
                }
                if self.c.funcs.contains_key(name) {
                    return Err(self.c.err(
                        base.span(),
                        &format!("cannot access `.{field}`: `{name}` is a task, not a record"),
                    ));
                }
                return Err(self
                    .c
                    .err(base.span(), &format!("unknown name `{name}` in `{name}.{field}`")));
            }
            return Err(self.c.err(
                base.span(),
                &format!(
                    "cannot access `.{field}`: field access needs a record or a pointer to a record"
                ),
            ));
        };
        match bt {
            Type::Struct(name, _) => {
                self.record_source_addr(base)?;
                Ok(name)
            }
            Type::Ptr(inner) => {
                if let Type::Struct(name, _) = *inner {
                    self.compile_expr(base)?;
                    self.emit_null_check(Reg::Rax);
                    Ok(name)
                } else {
                    Err(self.c.err(
                        base.span(),
                        &format!(
                            "cannot access `.{field}`: `pointer[{}]` is not a pointer to a record",
                            inner.name()
                        ),
                    ))
                }
            }
            other => Err(self.c.err(
                base.span(),
                &format!(
                    "cannot access `.{field}`: `{}` has no fields (field access needs a record or a pointer to a record)",
                    other.name()
                ),
            )),
        }
    }

    pub(crate) fn field_def(&self, rec: &str, field: &str, span: Span) -> Result<FieldDef, String> {
        let def = self
            .c
            .records
            .get(rec)
            .cloned()
            .ok_or_else(|| self.c.err(span, "unknown record type"))?;
        def.fields
            .iter()
            .find(|f| f.name == field)
            .cloned()
            .ok_or_else(|| {
                self.c
                    .err(span, &format!("record {} has no field '{}'", rec, field))
            })
    }

    pub(crate) fn compile_field_read(
        &mut self,
        base: &Expr,
        field: &str,
        span: Span,
    ) -> Result<Type, String> {
        let rec = self.field_base_addr(base, field)?;
        let fd = self.field_def(&rec, field, span)?;
        if matches!(fd.ty, Type::Struct(_, _)) {
            return Err(self.c.err(
                span,
                "cannot read a whole record value; access one of its fields or take its address",
            ));
        }
        if fd.offset != 0 {
            self.c.asm.add_ri(Reg::Rax, fd.offset as i64);
        }
        Ok(self.load_ptr_elem(&fd.ty, Mem::base(Reg::Rax, 0)))
    }

    /// Store a value of type `elem` at the address currently in RAX.
    pub(crate) fn compile_store_at(
        &mut self,
        elem: &Type,
        op: AssignOp,
        value: &Expr,
        span: Span,
    ) -> Result<(), String> {
        if let Type::Struct(rn, sz) = elem.clone() {
            if op != AssignOp::Set {
                return Err(self.c.err(span, "a whole record only supports '=' assignment"));
            }
            self.emit_null_check(Reg::Rax);
            self.push_rax(span)?;
            let ty = self.record_source_addr(value)?;
            let Type::Struct(vn, vs) = ty else {
                return Err(self.c.err(value.span(), "a record can only be copied from another record"));
            };
            if vn != rn || vs != sz {
                return Err(self.c.err(value.span(), &format!("expected {} but got {}", rn, vn)));
            }
            self.c.asm.mov_rr(Reg::Rdx, Reg::Rax);
            self.pop_reg(Reg::R11, span)?;
            self.emit_mem_copy_regs(Reg::R11, Reg::Rdx, sz);
            return Ok(());
        }
        self.emit_null_check(Reg::Rax);
        if op == AssignOp::Set {
            self.push_rax(span)?;
            let vt = self.compile_expr(value)?;
            let vt = if *elem == Type::Real {
                self.coerce_int_to_real(vt, &Type::Real)
            } else {
                vt
            };
            let want = elem.ptr_value_type();
            self.expect_assignable(&vt, &want, value.span(), "assignment", value)?;
            match elem {
                Type::Byte | Type::Bool => {
                    self.pop_reg(Reg::Rdx, span)?;
                    self.c.asm.mov_mr_byte(Mem::base(Reg::Rdx, 0), Reg::Rax);
                }
                Type::I8 | Type::U8 | Type::I16 | Type::U16 | Type::I32 | Type::U32 | Type::I64
                | Type::U64 => {
                    self.pop_reg(Reg::Rdx, span)?;
                    self.store_typed(Mem::base(Reg::Rdx, 0), elem);
                }
                Type::Real => {
                    self.c.asm.movq_r_xmm(Reg::R11, 0);
                    self.pop_reg(Reg::Rdx, span)?;
                    self.c.asm.mov_mr(Mem::base(Reg::Rdx, 0), Reg::R11);
                }
                _ => {
                    self.pop_reg(Reg::Rdx, span)?;
                    self.c.asm.mov_mr(Mem::base(Reg::Rdx, 0), Reg::Rax);
                }
            }
            return Ok(());
        }
        if elem.is_ptr() {
            if !matches!(op, AssignOp::Add | AssignOp::Sub) {
                return Err(self
                    .c
                    .err(span, "only '+=' and '-=' accept an integer on a pointer"));
            }
            self.push_rax(span)?;
            self.c.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rax, 0));
            self.push_reg(Reg::Rcx, span)?;
            let vt = self.compile_expr(value)?;
            if vt != Type::Int {
                return Err(self
                    .c
                    .err(value.span(), "the right-hand side must be 'integer'"));
            }
            self.scale_pointer_offset(Reg::Rax, elem);
            self.c.asm.mov_rr(Reg::R8, Reg::Rax);
            self.pop_reg(Reg::Rcx, span)?;
            self.pop_reg(Reg::Rdx, span)?;
            if op == AssignOp::Add {
                self.c.asm.add_rr(Reg::Rcx, Reg::R8);
            } else {
                self.c.asm.sub_rr(Reg::Rcx, Reg::R8);
            }
            self.c.asm.mov_mr(Mem::base(Reg::Rdx, 0), Reg::Rcx);
            return Ok(());
        }
        if *elem == Type::Real {
            if !matches!(op, AssignOp::Add | AssignOp::Sub | AssignOp::Mul | AssignOp::Div) {
                return Err(self.c.err(
                    span,
                    "only '+', '-', '*', '/' support compound assignment on 'real'",
                ));
            }
            self.push_rax(span)?;
            self.c.asm.movsd_xmm_mem(1, Mem::base(Reg::Rax, 0));
            self.c.asm.movq_r_xmm(Reg::R10, 1);
            self.push_reg(Reg::R10, span)?;
            let vt = self.compile_expr(value)?;
            let vt = self.coerce_int_to_real(vt, &Type::Real);
            if vt != Type::Real {
                return Err(self
                    .c
                    .err(value.span(), "the right-hand side must be 'integer' or 'real'"));
            }
            self.pop_reg(Reg::R10, span)?;
            self.c.asm.movq_xmm_r(1, Reg::R10);
            self.pop_reg(Reg::Rdx, span)?;
            match op {
                AssignOp::Add => self.c.asm.addsd(1, 0),
                AssignOp::Sub => self.c.asm.subsd(1, 0),
                AssignOp::Mul => self.c.asm.mulsd(1, 0),
                AssignOp::Div => self.c.asm.divsd(1, 0),
                _ => unreachable!(),
            }
            self.c.asm.movsd_mem_xmm(Mem::base(Reg::Rdx, 0), 1);
            return Ok(());
        }
        if elem.is_fixed_int() {
            self.push_rax(span)?; // address
            self.load_typed_rax(Mem::base(Reg::Rax, 0), elem);
            self.c.asm.mov_rr(Reg::Rcx, Reg::Rax);
            self.push_reg(Reg::Rcx, span)?;
            let vt = self.compile_expr(value)?;
            if !(vt == *elem || (vt == Type::Int && Self::literal_fits_fixed(value, elem))) {
                return Err(self.c.err(
                    value.span(),
                    &format!("expected {} but got {}", elem.name(), vt.name()),
                ));
            }
            self.c.asm.mov_rr(Reg::R8, Reg::Rax);
            self.pop_reg(Reg::Rcx, span)?;
            let unsigned = elem.is_unsigned_fixed();
            match op {
                AssignOp::Add => self.c.asm.add_rr(Reg::Rcx, Reg::R8),
                AssignOp::Sub => self.c.asm.sub_rr(Reg::Rcx, Reg::R8),
                AssignOp::Mul => self.c.asm.imul_rr(Reg::Rcx, Reg::R8),
                AssignOp::BitAnd => self.c.asm.and_rr(Reg::Rcx, Reg::R8),
                AssignOp::BitOr => self.c.asm.or_rr(Reg::Rcx, Reg::R8),
                AssignOp::BitXor => self.c.asm.xor_rr(Reg::Rcx, Reg::R8),
                AssignOp::Shl | AssignOp::Shr => {
                    self.c.asm.mov_rr(Reg::Rax, Reg::Rcx);
                    self.c.asm.mov_rr(Reg::Rcx, Reg::R8);
                    if op == AssignOp::Shl {
                        self.c.asm.shl_cl(Reg::Rax);
                    } else if unsigned {
                        self.c.asm.shr_cl(Reg::Rax);
                    } else {
                        self.c.asm.sar_cl(Reg::Rax);
                    }
                    self.c.asm.mov_rr(Reg::Rcx, Reg::Rax);
                }
                AssignOp::Div | AssignOp::Rem => {
                    let nonzero = self.c.next_label("fdiv_nonzero");
                    self.c.asm.test_rr(Reg::R8, Reg::R8);
                    self.c.asm.jcc(Cond::Ne, &nonzero);
                    self.emit_trap(TrapKind::Division);
                    self.c.asm.label(&nonzero);
                    self.c.asm.mov_rr(Reg::Rax, Reg::Rcx);
                    if unsigned {
                        self.c.asm.xor_rr(Reg::Rdx, Reg::Rdx);
                        self.c.asm.div_r(Reg::R8);
                    } else {
                        if elem.fixed_bits() == Some(64) {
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
                    if op == AssignOp::Rem {
                        self.c.asm.mov_rr(Reg::Rcx, Reg::Rdx);
                    } else {
                        self.c.asm.mov_rr(Reg::Rcx, Reg::Rax);
                    }
                }
                AssignOp::Set => unreachable!(),
            }
            self.c.asm.mov_rr(Reg::Rax, Reg::Rcx);
            self.canonicalize_fixed(elem);
            self.pop_reg(Reg::Rdx, span)?;
            self.store_typed(Mem::base(Reg::Rdx, 0), elem);
            return Ok(());
        }
        if *elem == Type::Int || *elem == Type::Byte {
            self.push_rax(span)?; // address
            if *elem == Type::Byte {
                self.c.asm.movzx_rm8(Reg::Rcx, Mem::base(Reg::Rax, 0));
            } else {
                self.c.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rax, 0));
            }
            self.push_reg(Reg::Rcx, span)?; // old value before RHS
            let vt = self.compile_expr(value)?;
            if vt != Type::Int {
                return Err(self
                    .c
                    .err(value.span(), "the right-hand side must be 'integer'"));
            }
            self.c.asm.mov_rr(Reg::R8, Reg::Rax);
            self.pop_reg(Reg::Rcx, span)?;
            self.emit_arith(op, span)?;
            self.pop_reg(Reg::Rdx, span)?;
            if *elem == Type::Byte {
                self.c.asm.mov_mr_byte(Mem::base(Reg::Rdx, 0), Reg::Rax);
            } else {
                self.c.asm.mov_mr(Mem::base(Reg::Rdx, 0), Reg::Rax);
            }
            return Ok(());
        }
        Err(self
            .c
            .err(span, "compound assignment is not supported for this type"))
    }

    pub(crate) fn compile_field_assign(
        &mut self,
        base: &Expr,
        field: &str,
        op: AssignOp,
        value: &Expr,
        span: Span,
    ) -> Result<(), String> {
        let rec = self.field_base_addr(base, field)?;
        let fd = self.field_def(&rec, field, span)?;
        if fd.offset != 0 {
            self.c.asm.add_ri(Reg::Rax, fd.offset as i64);
        }
        if let Type::Struct(rn, sz) = fd.ty.clone() {
            if op != AssignOp::Set {
                return Err(self.c.err(span, "a whole record only supports '=' assignment"));
            }
            self.push_rax(span)?;
            let ty = self.record_source_addr(value)?;
            let Type::Struct(vn, vs) = ty else {
                return Err(self.c.err(value.span(), "a record can only be copied from another record"));
            };
            if vn != rn || vs != sz {
                return Err(self.c.err(value.span(), &format!("expected {} but got {}", rn, vn)));
            }
            self.c.asm.mov_rr(Reg::Rdx, Reg::Rax);
            self.pop_reg(Reg::R11, span)?;
            self.emit_mem_copy_regs(Reg::R11, Reg::Rdx, sz);
            return Ok(());
        }
        self.compile_store_at(&fd.ty, op, value, span)
    }

    pub(crate) fn compile_store_assign(
        &mut self,
        target: &Expr,
        op: AssignOp,
        value: &Expr,
        span: Span,
    ) -> Result<(), String> {
        let ty = self.lvalue_addr(target)?;
        self.compile_store_at(&ty, op, value, span)
    }

    pub(crate) fn compile_index_post(
        &mut self,
        base: &Expr,
        index: &Expr,
        span: Span,
    ) -> Result<Type, String> {
        let bt = self
            .static_ty(base)
            .ok_or_else(|| self.c.err(span, "unknown base type for indexing"))?;
        if matches!(bt, Type::Array(_) | Type::IntArray(_)) {
            let ty = self.lvalue_addr(&Expr::IndexPost {
                base: Box::new(base.clone()),
                index: Box::new(index.clone()),
                span,
            })?;
            return match ty {
                Type::Byte => {
                    self.c.asm.movzx_rm8(Reg::Rax, Mem::base(Reg::Rax, 0));
                    Ok(Type::Int)
                }
                other => {
                    self.c.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rax, 0));
                    Ok(other)
                }
            };
        }
        let Type::Ptr(elem) = bt else {
            return Err(self.c.err(span, "only a pointer can be indexed"));
        };
        if matches!(elem.as_ref(), Type::Struct(_, _)) {
            return Err(self.c.err(
                span,
                "cannot read a whole record from a pointer; use pointer[index].field",
            ));
        }
        self.compile_expr(base)?;
        self.push_rax(span)?;
        let it = self.compile_expr(index)?;
        if it != Type::Int {
            return Err(self.c.err(index.span(), "the index must be 'integer'"));
        }
        self.c.asm.mov_rr(Reg::Rcx, Reg::Rax);
        self.pop_reg(Reg::Rdx, span)?;
        self.emit_null_check(Reg::Rdx);
        self.emit_scaled_addr(Reg::Rdx, Reg::Rcx, elem.ptr_elem_size());
        Ok(self.load_ptr_elem(&elem, Mem::base(Reg::Rax, 0)))
    }

    pub(crate) fn emit_zero_record(&mut self, off: usize, size: usize) {
        self.c
            .asm
            .lea(Reg::R11, Mem::base(Reg::Rbp, -(off as i32)));
        self.c.asm.xor_rr(Reg::Rcx, Reg::Rcx);
        self.c.asm.xor_rr(Reg::R10, Reg::R10);
        let loop_l = self.c.next_label("rec_zero");
        let done = self.c.next_label("rec_zero_done");
        self.c.asm.label(&loop_l);
        self.c.asm.cmp_ri(Reg::Rcx, size as i64);
        self.c.asm.jcc(Cond::Ae, &done);
        self.c
            .asm
            .mov_mr_byte(Mem::index(Reg::R11, Reg::Rcx, 1, 0), Reg::R10);
        self.c.asm.inc_r(Reg::Rcx);
        self.c.asm.jmp_label(&loop_l);
        self.c.asm.label(&done);
    }

    /// Zero or construct a record/union into the stack slot at `off`.
    pub(crate) fn compile_record_init(
        &mut self,
        off: usize,
        expected: &RecordDef,
        value: &Expr,
        span: Span,
    ) -> Result<(), String> {
        match value {
            Expr::ArrayRepeat(_, _, _) => {
                self.emit_zero_record(off, expected.size);
                Ok(())
            }
            Expr::RecordLit { name, args, span: lspan } => {
                if *name != expected.name {
                    return Err(self.c.err(
                        *lspan,
                        &format!("expected a {} initializer but got {}", expected.name, name),
                    ));
                }
                let want_len = if expected.is_union { 1 } else { expected.fields.len() };
                if args.len() != want_len {
                    return Err(self.c.err(
                        *lspan,
                        &format!(
                            "{} expects {} initializer value(s), got {}",
                            expected.name,
                            want_len,
                            args.len()
                        ),
                    ));
                }
                // Clear the whole slot first: padding and the inactive bytes
                // of a union must not keep stale stack data.
                self.emit_zero_record(off, expected.size);
                for (i, arg) in args.iter().enumerate() {
                    let fd = &expected.fields[i];
                    if let Type::Struct(rn, sz) = fd.ty.clone() {
                        let at = self.record_source_addr(arg)?;
                        if at != Type::Struct(rn.clone(), sz) {
                            return Err(self.c.err(
                                arg.span(),
                                &format!("expected {} for field {}", rn, fd.name),
                            ));
                        }
                        self.c.asm.mov_rr(Reg::Rdx, Reg::Rax);
                        self.c
                            .asm
                            .lea(Reg::R11, Mem::base(Reg::Rbp, -(off as i32)));
                        if fd.offset != 0 {
                            self.c.asm.add_ri(Reg::R11, fd.offset as i64);
                        }
                        self.emit_mem_copy_regs(Reg::R11, Reg::Rdx, sz);
                        continue;
                    }
                    let vt = self.compile_expr(arg)?;
                    let vt = if fd.ty == Type::Real {
                        self.coerce_int_to_real(vt, &Type::Real)
                    } else {
                        vt
                    };
                    let want = fd.ty.ptr_value_type();
                    if expected.is_union && !Self::assignable_value(&vt, &want, arg) {
                        let first = &expected.fields[0];
                        return Err(self.c.err(
                            arg.span(),
                            &format!(
                                "initialize a union through its first field '{}' ({}) and assign another field afterwards",
                                first.name,
                                first.ty.name()
                            ),
                        ));
                    }
                    self.expect_assignable(&vt, &want, arg.span(), "record field", arg)?;
                    match fd.ty {
                        Type::Byte | Type::Bool => {
                            self.c
                                .asm
                                .lea(Reg::R11, Mem::base(Reg::Rbp, -(off as i32)));
                            self.c
                                .asm
                                .mov_mr_byte(Mem::base(Reg::R11, fd.offset as i32), Reg::Rax);
                        }
                        Type::Real => {
                            self.c.asm.movq_r_xmm(Reg::R10, 0);
                            self.c
                                .asm
                                .lea(Reg::R11, Mem::base(Reg::Rbp, -(off as i32)));
                            self.c
                                .asm
                                .mov_mr(Mem::base(Reg::R11, fd.offset as i32), Reg::R10);
                        }
                        _ => {
                            self.c
                                .asm
                                .lea(Reg::R11, Mem::base(Reg::Rbp, -(off as i32)));
                            self.c
                                .asm
                                .mov_mr(Mem::base(Reg::R11, fd.offset as i32), Reg::Rax);
                        }
                    }
                    let _ = span;
                }
                Ok(())
            }
            _ => {
                // Copy from another record expression of the same type.
                let ty = self.record_source_addr(value)?;
                let Type::Struct(rn, sz) = ty else {
                    return Err(self
                        .c
                        .err(value.span(), "a record can only be copied from another record"));
                };
                if rn != expected.name || sz != expected.size {
                    return Err(self.c.err(
                        value.span(),
                        &format!(
                            "expected a {} initializer but got {}",
                            expected.name, rn
                        ),
                    ));
                }
                self.c.asm.mov_rr(Reg::Rdx, Reg::Rax);
                self.c
                    .asm
                    .lea(Reg::R11, Mem::base(Reg::Rbp, -(off as i32)));
                self.emit_mem_copy_regs(Reg::R11, Reg::Rdx, expected.size);
                Ok(())
            }
        }
    }

    pub(crate) fn compile_global_read(&mut self, g: &GlobalVar) -> Result<Type, String> {
        match &g.ty {
            Type::Struct(_, _) => Err(self
                .c
                .err(Span::new(0, 0), "a record global must be accessed through its fields")),
            Type::Real => {
                self.c.asm.mov_rm(Reg::R10, Mem::rip(&g.label));
                self.c.asm.movq_xmm_r(0, Reg::R10);
                Ok(Type::Real)
            }
            Type::Bool => {
                self.c.asm.movzx_rm8(Reg::Rax, Mem::rip(&g.label));
                self.normalize_bool_reg(Reg::Rax);
                Ok(Type::Bool)
            }
            Type::I8 | Type::U8 | Type::I16 | Type::U16 | Type::I32 | Type::U32 | Type::I64
            | Type::U64 => {
                let ty = g.ty.clone();
                self.load_typed_rax(Mem::rip(&g.label), &ty);
                Ok(ty)
            }
            Type::Array(n) => {
                let label = g.label.clone();
                self.c.asm.lea(Reg::Rax, Mem::rip(&label));
                Ok(Type::Array(*n))
            }
            Type::IntArray(n) => {
                let label = g.label.clone();
                self.c.asm.lea(Reg::Rax, Mem::rip(&label));
                Ok(Type::IntArray(*n))
            }
            other => {
                self.c.asm.mov_rm(Reg::Rax, Mem::rip(&g.label));
                Ok(other.clone())
            }
        }
    }

    pub(crate) fn compile_global_assign(
        &mut self,
        name: &str,
        g: &GlobalVar,
        op: AssignOp,
        value: &Expr,
        span: Span,
    ) -> Result<(), String> {
        if let Type::Struct(rn, sz) = g.ty.clone() {
            if op != AssignOp::Set {
                return Err(self.c.err(span, "a whole record only supports '=' assignment"));
            }
            let ty = self.record_source_addr(value)?;
            let Type::Struct(vn, vs) = ty else {
                return Err(self.c.err(value.span(), "a record can only be copied from another record"));
            };
            if vn != rn || vs != sz {
                return Err(self.c.err(
                    value.span(),
                    &format!("expected {} but got {}", rn, vn),
                ));
            }
            self.c.asm.mov_rr(Reg::Rdx, Reg::Rax);
            let label = g.label.clone();
            self.c.asm.lea(Reg::R11, Mem::rip(&label));
            self.emit_mem_copy_regs(Reg::R11, Reg::Rdx, sz);
            return Ok(());
        }
        if matches!(g.ty, Type::Array(_) | Type::IntArray(_)) {
            return Err(self.c.err(span, "whole array globals cannot be reassigned"));
        }
        if op == AssignOp::Set {
            let t = self.compile_expr(value)?;
            let t = self.coerce_int_to_real(t, &g.ty);
            self.expect_assignable(&t, &g.ty, value.span(), "assignment", value)?;
            let label = g.label.clone();
            match g.ty {
                Type::Real => {
                    self.c.asm.movq_r_xmm(Reg::R11, 0);
                    self.c.asm.mov_mr(Mem::rip(&label), Reg::R11);
                }
                Type::Bool | Type::Byte => {
                    self.c.asm.mov_mr_byte(Mem::rip(&label), Reg::Rax);
                }
                Type::I8 | Type::U8 | Type::I16 | Type::U16 | Type::I32 | Type::U32
                | Type::I64 | Type::U64 => {
                    self.store_typed(Mem::rip(&label), &g.ty);
                }
                _ => {
                    self.c.asm.mov_mr(Mem::rip(&label), Reg::Rax);
                }
            }
            return Ok(());
        }
        if g.ty.is_fixed_int() {
            let label = g.label.clone();
            let ty = g.ty.clone();
            self.load_typed_rax(Mem::rip(&label), &ty);
            self.c.asm.mov_rr(Reg::Rcx, Reg::Rax);
            self.push_reg(Reg::Rcx, span)?;
            let vt = self.compile_expr(value)?;
            if !(vt == ty || (vt == Type::Int && Self::literal_fits_fixed(value, &ty))) {
                return Err(self.c.err(
                    value.span(),
                    &format!("expected {} but got {}", ty.name(), vt.name()),
                ));
            }
            self.c.asm.mov_rr(Reg::R8, Reg::Rax);
            self.pop_reg(Reg::Rcx, span)?;
            let unsigned = ty.is_unsigned_fixed();
            match op {
                AssignOp::Add => self.c.asm.add_rr(Reg::Rcx, Reg::R8),
                AssignOp::Sub => self.c.asm.sub_rr(Reg::Rcx, Reg::R8),
                AssignOp::Mul => self.c.asm.imul_rr(Reg::Rcx, Reg::R8),
                AssignOp::BitAnd => self.c.asm.and_rr(Reg::Rcx, Reg::R8),
                AssignOp::BitOr => self.c.asm.or_rr(Reg::Rcx, Reg::R8),
                AssignOp::BitXor => self.c.asm.xor_rr(Reg::Rcx, Reg::R8),
                _ => {
                    return Err(self.c
                        .err(span, "compound assignment is not supported for this type"))
                }
            }
            let _ = unsigned;
            self.c.asm.mov_rr(Reg::Rax, Reg::Rcx);
            self.canonicalize_fixed(&ty);
            self.store_typed(Mem::rip(&label), &ty);
            return Ok(());
        }
        if g.ty.is_ptr() {
            if !matches!(op, AssignOp::Add | AssignOp::Sub) {
                return Err(self.c.err(span, "only '+=' and '-=' accept an integer on a pointer"));
            }
            let label = g.label.clone();
            self.c.asm.mov_rm(Reg::Rcx, Mem::rip(&label));
            self.push_reg(Reg::Rcx, span)?;
            let t = self.compile_expr(value)?;
            if t != Type::Int {
                return Err(self.c.err(value.span(), "the right-hand side must be 'integer'"));
            }
            self.scale_pointer_offset(Reg::Rax, &g.ty);
            self.c.asm.mov_rr(Reg::R8, Reg::Rax);
            self.pop_reg(Reg::Rcx, span)?;
            if op == AssignOp::Add {
                self.c.asm.add_rr(Reg::Rcx, Reg::R8);
            } else {
                self.c.asm.sub_rr(Reg::Rcx, Reg::R8);
            }
            self.c.asm.mov_mr(Mem::rip(&label), Reg::Rcx);
            return Ok(());
        }
        if g.ty == Type::Real {
            if !matches!(op, AssignOp::Add | AssignOp::Sub | AssignOp::Mul | AssignOp::Div) {
                return Err(self.c.err(span, "only '+', '-', '*', '/' support compound assignment on 'real'"));
            }
            let label = g.label.clone();
            self.c.asm.movsd_xmm_mem(1, Mem::rip(&label));
            self.c.asm.movq_r_xmm(Reg::R10, 1);
            self.push_reg(Reg::R10, span)?;
            let t = self.compile_expr(value)?;
            let t = self.coerce_int_to_real(t, &Type::Real);
            if t != Type::Real {
                return Err(self.c.err(value.span(), "the right-hand side must be 'integer' or 'real'"));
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
            self.c.asm.movsd_mem_xmm(Mem::rip(&label), 1);
            let _ = name;
            return Ok(());
        }
        if g.ty != Type::Int {
            return Err(self.c.err(span, "only 'integer' values support compound assignment"));
        }
        let label = g.label.clone();
        self.c.asm.mov_rm(Reg::Rcx, Mem::rip(&label));
        self.push_reg(Reg::Rcx, span)?;
        let t = self.compile_expr(value)?;
        if t != Type::Int {
            return Err(self.c.err(value.span(), "the right-hand side must be 'integer'"));
        }
        self.c.asm.mov_rr(Reg::R8, Reg::Rax);
        self.pop_reg(Reg::Rcx, span)?;
        self.emit_arith(op, span)?;
        self.c.asm.mov_mr(Mem::rip(&label), Reg::Rax);
        let _ = name;
        Ok(())
    }
}

impl<'a, 'b> FnCompiler<'a, 'b> {
    /// Resolve a name used as an index base: local, mutable array global,
    /// or top-level constant array.
    pub(crate) fn lookup_index_var(&mut self, name: &str) -> Option<VarInfo> {
        if let Some(v) = self.lookup(name) {
            return Some(v);
        }
        if let Some(g) = self.c.globals.get(name).cloned() {
            if matches!(
                g.ty,
                Type::Array(_) | Type::IntArray(_) | Type::Str | Type::Ptr(_)
            ) {
                return Some(VarInfo {
                    ty: g.ty,
                    offset: 0,
                    mutable: true,
                    param_array: false,
                    param_out: false,
                    reg: None,
                    const_label: Some(g.label),
                });
            }
        }
        self.const_array_var(name)
    }
}
