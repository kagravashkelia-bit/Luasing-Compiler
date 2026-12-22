use super::*;

impl<'a, 'b> FnCompiler<'a, 'b> {
    /// Scale an integer register by the element size of a pointer type:
    /// 1 for raw bytes/booleans, 8 for 64-bit elements.
    pub(crate) fn scale_pointer_offset(&mut self, reg: Reg, ptr_ty: &Type) {
        let size = match ptr_ty {
            Type::Ptr(elem) => elem.ptr_elem_size(),
            _ => 1,
        };
        if size == 8 {
            self.c.asm.shl_ri(reg, 3);
        } else if size > 1 {
            self.c.asm.mov_ri(Reg::R10, size as i64);
            self.c.asm.imul_rr(reg, Reg::R10);
        }
    }

    /// Compile `&target`. Supported targets: a variable (scalar or array),
    /// `a[i]`, `p[i]` and `*p`. Taking the address of a scalar forces it out
    /// of its register/fold cache so later reads see pointer stores.
    pub(crate) fn compile_addr_of(&mut self, target: &Expr, span: Span) -> Result<Type, String> {
        match target {
            Expr::Var(name, vspan) => {
                let Some(var) = self.lookup(name) else {
                    if let Some(g) = self.c.globals.get(name).cloned() {
                        let label = g.label.clone();
                        self.c.asm.lea(Reg::Rax, Mem::rip(&label));
                        return Ok(Type::Ptr(Box::new(g.ty)));
                    }
                    if self.const_ty(name).is_some() {
                        return Err(self.c.err(
                            *vspan,
                            &format!("cannot take the address of the constant '{name}'"),
                        ));
                    }
                    return Err(self.c.err(*vspan, &format!("undeclared variable: {name}")));
                };
                if var.ty.is_array() {
                    let elem = match var.ty {
                        Type::Array(_) => Type::Byte,
                        Type::IntArray(_) => Type::Int,
                        _ => unreachable!(),
                    };
                    self.array_base(&var, Reg::Rax);
                    return Ok(Type::Ptr(Box::new(elem)));
                }
                if var.param_out {
                    // The slot already holds the caller's address: forward it.
                    self.load_slot(var.offset, Reg::Rax);
                    return Ok(Type::Ptr(Box::new(var.ty)));
                }
                self.materialize_for_out(name, &var);
                self.demote_pinned(name);
                self.literal_lets.remove(name);
                self.alias_lets.remove(name);
                self.nonneg_vars.remove(name);
                self.alias_lets.retain(|_, v| v != name);
                self.c
                    .asm
                    .lea(Reg::Rax, Mem::base(Reg::Rbp, -(var.offset as i32)));
                Ok(Type::Ptr(Box::new(var.ty)))
            }
            Expr::Index { name, index, span: ispan } => {
                let var = self.lookup_index_var(name).ok_or_else(|| {
                    self.c.err(*ispan, &format!("undeclared variable: {name}"))
                })?;
                match var.ty.clone() {
                    Type::Array(n) => {
                        let t = self.compile_expr(index)?;
                        if t != Type::Int {
                            return Err(self.c.err(index.span(), "the index must be 'integer'"));
                        }
                        self.c.asm.mov_rr(Reg::Rcx, Reg::Rax);
                        self.array_base(&var, Reg::Rdx);
                        self.bounds_check(n);
                        self.c.asm.lea(Reg::Rax, Mem::index(Reg::Rdx, Reg::Rcx, 1, 0));
                        Ok(Type::Ptr(Box::new(Type::Byte)))
                    }
                    Type::IntArray(n) => {
                        let t = self.compile_expr(index)?;
                        if t != Type::Int {
                            return Err(self.c.err(index.span(), "the index must be 'integer'"));
                        }
                        self.c.asm.mov_rr(Reg::Rcx, Reg::Rax);
                        self.array_base(&var, Reg::Rdx);
                        self.bounds_check(n);
                        self.c.asm.lea(Reg::Rax, Mem::index(Reg::Rdx, Reg::Rcx, 8, 0));
                        Ok(Type::Ptr(Box::new(Type::Int)))
                    }
                    Type::Ptr(elem) => {
                        self.load_var(&var, Reg::Rdx);
                        self.emit_null_check(Reg::Rdx);
                        self.push_reg(Reg::Rdx, *ispan)?;
                        let t = self.compile_expr(index)?;
                        if t != Type::Int {
                            return Err(self.c.err(index.span(), "the index must be 'integer'"));
                        }
                        self.c.asm.mov_rr(Reg::Rcx, Reg::Rax);
                        self.pop_reg(Reg::Rdx, *ispan)?;
                        let scale = elem.ptr_elem_size();
                        if scale == 1 || scale == 8 {
                            self.c
                                .asm
                                .lea(Reg::Rax, Mem::index(Reg::Rdx, Reg::Rcx, scale as u8, 0));
                        } else {
                            self.emit_scaled_addr(Reg::Rdx, Reg::Rcx, scale);
                        }
                        Ok(Type::Ptr(elem))
                    }
                    Type::Str => {
                        let t = self.compile_expr(index)?;
                        if t != Type::Int {
                            return Err(self.c.err(index.span(), "the index must be 'integer'"));
                        }
                        self.c.asm.mov_rr(Reg::Rcx, Reg::Rax);
                        self.load_var(&var, Reg::Rdx);
                        self.text_bounds_check()?;
                        self.c.asm.lea(Reg::Rax, Mem::index(Reg::Rdx, Reg::Rcx, 1, 0));
                        Ok(Type::Ptr(Box::new(Type::Byte)))
                    }
                    _ => Err(self
                        .c
                        .err(*ispan, &format!("cannot take the address of an element of {name}"))),
                }
            }
            Expr::Deref(inner, _) => {
                let t = self.compile_expr(inner)?;
                if !t.is_ptr() {
                    return Err(self.c.err(
                        inner.span(),
                        &format!("cannot take the address of a value of type {}", t.name()),
                    ));
                }
                Ok(t)
            }
            Expr::Field { .. } | Expr::IndexPost { .. } => {
                let _ = span;
                let ty = self.lvalue_addr(target)?;
                Ok(Type::Ptr(Box::new(ty)))
            }
            other => {
                let _ = span;
                Err(self
                    .c
                    .err(other.span(), "cannot take the address of this expression"))
            }
        }
    }

    /// `*p = value` and compound stores through a pointer. The pointer
    /// expression is evaluated once; the element type comes from its static
    /// pointer type.
    pub(crate) fn compile_deref_assign(
        &mut self,
        pointer: &Expr,
        op: AssignOp,
        value: &Expr,
        span: Span,
    ) -> Result<(), String> {
        let pt = self.compile_expr(pointer)?;
        let Type::Ptr(elem) = pt.clone() else {
            return Err(self.c.err(
                pointer.span(),
                &format!("cannot assign through a value of type {}", pt.name()),
            ));
        };
        self.compile_store_at(&elem, op, value, span)
    }

    /// `p[i] = value` / `p[i] += value` for a pointer variable.
    pub(crate) fn compile_ptr_index_assign(
        &mut self,
        var: &VarInfo,
        index: &Expr,
        op: AssignOp,
        value: &Expr,
        span: Span,
    ) -> Result<(), String> {
        let Type::Ptr(elem) = var.ty.clone() else {
            return Err(self.c.err(span, "not a pointer"));
        };
        let elem = *elem;
        let scale = elem.ptr_elem_size();
        // Left-to-right: load the pointer first, then evaluate the index.
        self.load_var(var, Reg::Rdx);
        self.emit_null_check(Reg::Rdx);
        self.push_reg(Reg::Rdx, span)?;
        let it = self.compile_expr(index)?;
        if it != Type::Int {
            return Err(self.c.err(index.span(), "the index must be 'integer'"));
        }
        self.c.asm.mov_rr(Reg::Rcx, Reg::Rax);
        self.pop_reg(Reg::Rdx, span)?;
        if scale == 1 || scale == 8 {
            self.c
                .asm
                .lea(Reg::Rax, Mem::index(Reg::Rdx, Reg::Rcx, scale as u8, 0));
        } else {
            self.emit_scaled_addr(Reg::Rdx, Reg::Rcx, scale);
        }
        if let Type::Struct(rn, sz) = elem {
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
        if op == AssignOp::Set {
            self.push_rax(span)?; // address
            let vt = self.compile_expr(value)?;
            let vt = if elem == Type::Real {
                self.coerce_int_to_real(vt, &Type::Real)
            } else {
                vt
            };
            let want = elem.ptr_value_type();
            self.expect_assignable(&vt, &want, value.span(), "assignment")?;
            match elem {
                Type::Byte | Type::Bool => {
                    self.pop_reg(Reg::Rdx, span)?;
                    self.c.asm.mov_mr_byte(Mem::base(Reg::Rdx, 0), Reg::Rax);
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
        if elem == Type::Int || elem == Type::Byte {
            self.push_rax(span)?; // address
            let vt = self.compile_expr(value)?;
            if vt != Type::Int {
                return Err(self
                    .c
                    .err(value.span(), "the right-hand side must be 'integer'"));
            }
            self.push_rax(span)?; // rhs
            self.pop_reg(Reg::R8, span)?;
            self.pop_reg(Reg::Rdx, span)?;
            self.push_reg(Reg::Rdx, span)?;
            if elem == Type::Byte {
                self.c.asm.movzx_rm8(Reg::Rcx, Mem::base(Reg::Rdx, 0));
            } else {
                self.c.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rdx, 0));
            }
            self.emit_arith(op, span)?;
            self.pop_reg(Reg::Rdx, span)?;
            if elem == Type::Byte {
                self.c.asm.mov_mr_byte(Mem::base(Reg::Rdx, 0), Reg::Rax);
            } else {
                self.c.asm.mov_mr(Mem::base(Reg::Rdx, 0), Reg::Rax);
            }
            return Ok(());
        }
        Err(self.c.err(
            span,
            "compound assignment through this pointer type is not supported; use '='",
        ))
    }
}
