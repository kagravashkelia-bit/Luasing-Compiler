use super::*;

impl<'a, 'b> FnCompiler<'a, 'b> {
    pub(crate) fn compile_print(&mut self, name: &str, args: &[Expr], span: Span) -> Result<Type, String> {
        if self.c.target == crate::Target::BaremetalX64 {
            if let Some(why) = baremetal_builtin_reason(name) {
                return Err(self.c.err(span, &format!("`{name}` {why}")));
            }
        }
        let (newline, err) = match name {
            "print" | "show" => (false, false),
            "println" | "say" => (true, false),
            "eprint" => (false, true),
            "eprintln" => (true, true),
            _ => unreachable!(),
        };
        if args.is_empty() {
            return Err(self
                .c
                .err(span, &format!("{name} expects at least 1 argument")));
        }
        if args.len() > 4 {
            return Err(self
                .c
                .err(span, &format!("{name} accepts at most 4 arguments")));
        }
        for (i, arg) in args.iter().enumerate() {
            let t = self.compile_expr(arg)?;
            if t == Type::Void {
                return Err(self.c.err(arg.span(), "an argument cannot be 'nothing'"));
            }
            let is_last = i + 1 == args.len();
            let this_newline = newline && is_last;
            let text_builtin = if err {
                if this_newline {
                    Builtin::Eprintln
                } else {
                    Builtin::Eprint
                }
            } else if this_newline {
                Builtin::Println
            } else {
                Builtin::Print
            };
            let int_builtin = if err {
                if this_newline {
                    Builtin::EprintlnInt
                } else {
                    Builtin::EprintInt
                }
            } else if this_newline {
                Builtin::PrintlnInt
            } else {
                Builtin::PrintInt
            };
            let real_builtin = if err {
                if this_newline {
                    Builtin::EprintlnReal
                } else {
                    Builtin::EprintReal
                }
            } else if this_newline {
                Builtin::PrintlnReal
            } else {
                Builtin::PrintReal
            };
            match t {
                Type::Int
                | Type::I8
                | Type::I16
                | Type::I32
                | Type::I64
                | Type::U8
                | Type::U16
                | Type::U32
                | Type::U64 => {
                    self.c.asm.mov_rr(Reg::Rcx, Reg::Rax);
                    self.c.used.insert(int_builtin);
                    self.call_label(&int_builtin.label());
                }
                Type::Real => {
                    // The runtime formats the double; it takes the bit
                    // pattern in RCX like an integer argument.
                    self.c.asm.movq_r_xmm(Reg::Rcx, 0);
                    self.c.used.insert(real_builtin);
                    self.call_label(&real_builtin.label());
                }
                Type::Bool => {
                    let true_label = self.c.intern("true")?;
                    let false_label = self.c.intern("false")?;
                    let false_jump = self.c.next_label("boolfalse");
                    let end_jump = self.c.next_label("boolsend");
                    self.c.asm.test_rr(Reg::Rax, Reg::Rax);
                    self.c.asm.jcc(Cond::E, &false_jump);
                    self.c.asm.lea(Reg::Rax, Mem::rip(&true_label));
                    self.c.asm.mov_rr(Reg::Rcx, Reg::Rax);
                    self.c.used.insert(text_builtin);
                    self.call_label(&text_builtin.label());
                    self.c.asm.jmp_label(&end_jump);
                    self.c.asm.label(&false_jump);
                    self.c.asm.lea(Reg::Rax, Mem::rip(&false_label));
                    self.c.asm.mov_rr(Reg::Rcx, Reg::Rax);
                    self.c.used.insert(text_builtin);
                    self.call_label(&text_builtin.label());
                    self.c.asm.label(&end_jump);
                }
                Type::Str => {
                    self.c.asm.mov_rr(Reg::Rcx, Reg::Rax);
                    self.c.used.insert(text_builtin);
                    self.call_label(&text_builtin.label());
                }
                Type::Ptr(_) | Type::Fn(_, _) => {
                    // Print pointers as lowercase hexadecimal addresses
                    // without a prefix (same convention as to_hex).
                    self.c.asm.mov_rr(Reg::Rcx, Reg::Rax);
                    self.c.used.insert(Builtin::ToHex);
                    self.c.traps.insert(TrapKind::Arena);
                    self.call_label(&Builtin::ToHex.label());
                    self.c.asm.mov_rr(Reg::Rcx, Reg::Rax);
                    self.c.used.insert(text_builtin);
                    self.call_label(&text_builtin.label());
                }
                Type::Array(_) | Type::IntArray(_) => {
                    return Err(self.c.err(
                        arg.span(),
                        &format!(
                            "{name} expects integer, boolean or text; index the array or use 'len_bytes'/'to_text'"
                        ),
                    ));
                }
                Type::Struct(_, _) => {
                    return Err(self.c.err(
                        arg.span(),
                        "cannot print a whole record; print one of its fields",
                    ));
                }
                Type::Void | Type::Byte => unreachable!(),
            }
        }
        Ok(Type::Void)
    }

    pub(crate) fn compile_call(&mut self, name: &str, args: &[Expr], span: Span) -> Result<Type, String> {
        if name == "main" {
            return Err(self.c.err(span, "main cannot be called from the program"));
        }
        if matches!(name, "print" | "println" | "show" | "say" | "eprint" | "eprintln") {
            return self.compile_print(name, args, span);
        }
        if let Some(var) = self.lookup(name) {
            if let Type::Fn(params, ret) = var.ty.clone() {
                return self.compile_indirect_call(&var, &params, &ret, args, span);
            }
        }
        if let Some(b) = Builtin::from_name(name) {
            if let Some(why) = hardware_builtin_reason(name) {
                if self.c.target != crate::Target::BaremetalX64 {
                    return Err(self.c.err(span, &format!("`{name}` {why}")));
                }
                return self.compile_hardware_builtin(name, args, span);
            }
            let heap_allowed_here = self.c.target == crate::Target::BaremetalX64
                && self.c.heap_enabled
                && matches!(name, "malloc" | "calloc" | "realloc" | "free");
            if !b.available(self.c.target) && !heap_allowed_here {
                if self.c.target == crate::Target::BaremetalX64 {
                    let why = baremetal_builtin_reason(name)
                        .unwrap_or("is not available on the baremetal-x64 target");
                    return Err(self.c.err(span, &format!("`{name}` {why}")));
                }
                return Err(self.c.err(
                    span,
                    &format!("function {} is not available for the selected target", name),
                ));
            }
            let spec = b.spec();
            if args.len() != spec.params.len() {
                return Err(self.c.err(
                    span,
                    &format!(
                        "{} expects {} {}, got {}",
                        name,
                        spec.params.len(),
                        arguments_word(spec.params.len()),
                        args.len()
                    ),
                ));
            }
            let mut types = Vec::with_capacity(args.len());
            for (i, a) in args.iter().enumerate() {
                let t = self.compile_expr(a)?;
                if t == Type::Void {
                    return Err(self.c.err(a.span(), "an argument cannot be 'nothing'"));
                }
                if !builtin_param_ok(&t, spec.params[i]) {
                    // The buffer builtins (read_line, read_password, read_file,
                    // split_into, to_text, ...) take a bytes[N] buffer: say so
                    // instead of a generic conversion hint that never tells
                    // the user what to declare.
                    let msg = if spec.params[i] == ParamTy::Bytes {
                        format!(
                            "argument {} of {} must be a bytes[N] buffer, not {}",
                            i + 1,
                            name,
                            t.name()
                        )
                    } else {
                        format!("argument {} of {} has an incompatible type", i + 1, name)
                    };
                    return Err(self.c.err(a.span(), &msg));
                }
                if t == Type::Real {
                    // Real arguments travel as their bit pattern in the
                    // integer argument register (see bind_params).
                    self.c.asm.movq_r_xmm(Reg::Rax, 0);
                }
                types.push(t);
                self.push_rax(a.span())?;
            }
            match b {
                Builtin::ReadLine | Builtin::ReadPassword => {
                    // Both write the line into the buffer, so the buffer
                    // must be writable; the message names the builtin called.
                    self.require_mut_array(&args[0], name)?;
                    // A bytes[1] buffer cannot hold a character plus the NUL
                    // terminator, so the runtime would return 0 without
                    // reading anything and a caller looping until -1 would
                    // never terminate.
                    if let Some(Type::Array(cap)) = types.first() {
                        if *cap < 2 {
                            return Err(self.c.err(
                                args[0].span(),
                                &format!(
                                    "{name} needs a buffer of at least bytes[2]: bytes[1] cannot hold a character plus the NUL terminator"
                                ),
                            ));
                        }
                    }
                }
                // to_text only reads the buffer: a read-only parameter or a
                // `const` array is fine.
                Builtin::BytesToStr => self.require_array(&args[0], "to_text", false)?,
                Builtin::ReadFile => self.require_mut_array(&args[1], "read_file")?,
                Builtin::SplitInto => self.require_mut_array(&args[2], "split_into")?,
                _ => {}
            }
            let regs = [Reg::Rcx, Reg::Rdx, Reg::R8, Reg::R9];
            for i in (0..args.len()).rev() {
                self.pop_reg(regs[i], span)?;
            }
            let cap_idx = match b {
                Builtin::ReadLine | Builtin::ReadPassword | Builtin::BytesToStr => {
                    Some((1usize, 0usize))
                }
                Builtin::ReadFile => Some((2usize, 1usize)),
                Builtin::SplitInto => Some((3usize, 2usize)),
                Builtin::LenBytes => Some((1usize, 0usize)),
                Builtin::WriteFile | Builtin::VaultCreate | Builtin::VaultLogin => {
                    Some((3usize, 1usize))
                }
                _ => None,
            };
            if let Some((reg_i, arg_i)) = cap_idx {
                if let Some(Type::Array(cap)) = types.get(arg_i) {
                    self.c.asm.mov_ri(regs[reg_i], *cap as i64);
                }
            }
            if b != Builtin::Abs {
                // `abs` is emitted inline below so its trap carries the call
                // site; the shared __rt_abs helper is not used.
                self.c.used.insert(b);
            }
            if matches!(
                b,
                Builtin::Malloc | Builtin::Calloc | Builtin::Free | Builtin::Realloc
            ) {
                // Every heap entry point validates block headers and free-list
                // links, so the trap message is needed as soon as any of them
                // is used.
                self.c.traps.insert(TrapKind::BadFree);
            }
            if b == Builtin::Abs {
                // |x| is computed here instead of calling the shared helper so
                // the overflow trap carries this call's line and task, like
                // every other trap (the shared helper has no call site).
                let ok = self.c.next_label("abs_ok");
                let bad = self.c.next_label("abs_bad");
                self.c.asm.mov_rr(Reg::Rax, Reg::Rcx);
                self.c.asm.test_rr(Reg::Rax, Reg::Rax);
                self.c.asm.jcc(Cond::Ge, &ok);
                self.c.asm.neg_r(Reg::Rax);
                self.c.asm.jcc(Cond::O, &bad);
                self.c.asm.jmp_label(&ok);
                self.c.asm.label(&bad);
                let msg = self.c.trap_label(
                    TrapKind::Overflow,
                    self.c.line_of(span),
                    &self.sig.name,
                );
                self.c
                    .asm
                    .mov_ri(Reg::Rcx, crate::runtime::trap_code(TrapKind::Overflow));
                self.c.asm.lea(Reg::Rdx, Mem::rip(&msg));
                self.call_label("__rt_trap");
                self.c.asm.ud2();
                self.c.asm.label(&ok);
                return Ok(spec.ret.clone());
            }
            if matches!(
                b,
                Builtin::Concat
                    | Builtin::ToString
                    | Builtin::Substr
                    | Builtin::ToHex
                    | Builtin::ToBin
                    | Builtin::ListDir
                    | Builtin::GetEnv
            ) {
                self.c.traps.insert(TrapKind::Arena);
            }
            self.call_label(&b.label());
            return Ok(spec.ret.clone());
        }

        if let Some(f) = self.c.foreigns.get(name).cloned() {
            if args.len() != f.params.len() {
                return Err(self.c.err(
                    span,
                    &format!(
                        "{} expects {} {}, got {}",
                        name,
                        f.params.len(),
                        arguments_word(f.params.len()),
                        args.len()
                    ),
                ));
            }
            if self.c.target != crate::Target::WinX64 {
                return self.compile_sysv_foreign_call(&f, args, span);
            }
            // Exact Microsoft x64 ABI: 32 bytes of shadow space, arguments by
            // position: an integer/pointer in RCX/RDX/R8/R9, a `real` in
            // XMM0-XMM3, argument 5 at [rsp+32], 6 at [rsp+40], ... up to 32
            // parameters (CreateFileW with its 7 parameters is argument 7 at
            // [rsp+48]).
            let total = self.reserve_outgoing(args.len(), 0);
            for (i, a) in args.iter().enumerate() {
                let declared = &f.params[i].ty;
                if f.params[i].mutable {
                    self.compile_out_arg(a, declared, i)?;
                    self.store_arg(i);
                    continue;
                }
                let t = if matches!(declared, Type::Fn(_, _)) {
                    self.compile_boundary_callback(declared, a)?
                } else {
                    let t = self.compile_expr(a)?;
                    self.coerce_int_to_real(t, declared)
                };
                if !Self::assignable_value(&t, declared, a) {
                    return Err(self.c.err(
                        a.span(),
                        &format!(
                            "argument {}: expected {} but got {}",
                            i + 1,
                            f.params[i].ty.name(),
                            t.name()
                        ),
                    ));
                }
                if f.params[i].ty == Type::Real {
                    self.c
                        .asm
                        .movsd_mem_xmm(Mem::base(Reg::Rsp, arg_slot(i)), 0);
                } else {
                    self.store_arg(i);
                }
            }
            for (i, p) in f.params.iter().enumerate().take(4) {
                if !p.mutable && p.ty == Type::Real {
                    self.c
                        .asm
                        .movsd_xmm_mem(i as u8, Mem::base(Reg::Rsp, arg_slot(i)));
                } else {
                    self.c
                        .asm
                        .mov_rm(ARG_REGS[i], Mem::base(Reg::Rsp, arg_slot(i)));
                }
            }
            let fname = f.name.clone();
            if let Some(dll) = f.dll.as_ref() {
                let iat = crate::pe::iat_label(dll, &fname);
                self.c.asm.call_import(&iat);
            } else {
                // Object mode: the linker resolves the symbol directly.
                self.c.asm.call_label(&fname);
            }
            self.release_outgoing(total);
            for i in 0..args.len() {
                if !f.params[i].mutable {
                    continue;
                }
                if let Expr::Var(name, _) = &args[i] {
                    if let Some(var) = self.lookup(name) {
                        if let (Some(r), false) = (var.reg, var.param_out) {
                            let off = -(var.offset as i32);
                            self.c.asm.mov_rm(r, Mem::base(Reg::Rbp, off));
                        }
                    }
                }
            }
            if f.ret == Type::Bool {
                self.c.asm.movzx_eax_al();
                self.c.asm.test_rr(Reg::Rax, Reg::Rax);
                self.c.asm.setcc_al(Cond::Ne);
                self.c.asm.movzx_eax_al();
            }
            return Ok(f.ret.clone());
        }

        let sig = self.c.funcs.get(name).cloned().ok_or_else(|| {
            let hint = match name {
                "write" => Some("use 'print'"),
                "write_line" => Some("use 'println'"),
                "write_error" => Some("use 'eprint' or 'eprintln'"),
                "write_integer" => Some("use 'print' or 'println'"),
                "write_integer_line" => Some("use 'println'"),
                "length" => Some("use 'len'"),
                "texts_equal" => Some("use 'str_eq'"),
                "bytes_to_text" => Some("use 'to_text'"),
                "argument_count" => Some("use 'argc'"),
                "argument" => Some("use 'arg'"),
                "absolute" => Some("use 'abs'"),
                "minimum" => Some("use 'min'"),
                "maximum" => Some("use 'max'"),
                _ => None,
            };
            let msg = match hint {
                Some(h) => format!("unknown function: {name} ({h})"),
                None => format!("unknown function: {name}"),
            };
            self.c.err(span, &msg)
        })?;
        if args.len() != sig.params.len() {
            return Err(self.c.err(
                span,
                &format!(
                    "{} expects {} {}, got {}",
                    name,
                    sig.params.len(),
                    arguments_word(sig.params.len()),
                    args.len()
                ),
            ));
        }
        // Arguments go into the outgoing-argument area: the first four in its
        // shadow-space slots (loaded into RCX/RDX/R8/R9 after every argument
        // is evaluated), the rest already in their stack slots. Evaluation
        // stays left to right and a nested call in an argument reserves its
        // own area below this one.
        let total = self.reserve_outgoing(args.len(), 0);
        for (i, a) in args.iter().enumerate() {
            if let Type::Struct(_, _) = sig.params[i] {
                let ty = self.record_source_addr(a)?;
                if ty != sig.params[i] {
                    return Err(self.c.err(
                        a.span(),
                        &format!(
                            "argument {}: expected {} but got {}",
                            i + 1,
                            sig.params[i].name(),
                            ty.name()
                        ),
                    ));
                }
                self.store_arg(i);
                continue;
            }
            let wants_out = sig.mut_params[i] && !sig.params[i].is_array();
            if wants_out {
                self.compile_out_arg(a, &sig.params[i], i)?;
                self.store_arg(i);
                continue;
            }
            let t = self.compile_expr(a)?;
            let t = self.coerce_int_to_real(t, &sig.params[i]);
            if !Self::assignable_value(&t, &sig.params[i], a) {
                return Err(self.c.err(
                    a.span(),
                    &format!(
                        "argument {}: expected {} but got {}",
                        i + 1,
                        sig.params[i].name(),
                        t.name()
                    ),
                ));
            }
            if t.is_array() {
                // Only a `mut` array parameter writes through the pointer;
                // a read-only parameter accepts any array, so a read-only
                // parameter can be passed on to another read-only parameter.
                self.require_array(
                    a,
                    "passing an array to a function",
                    sig.mut_params[i],
                )?;
            }
            if t == Type::Real {
                self.c.asm.movq_r_xmm(Reg::Rax, 0);
            }
            self.store_arg(i);
        }
        self.load_arg_regs(args.len());
        let ret_struct = match &sig.ret {
            Type::Struct(_, size) => Some(*size),
            _ => None,
        };
        let ret_off = if let Some(size) = ret_struct {
            let off = self.alloc_array(size, span)?;
            self.c
                .asm
                .lea(Reg::R11, Mem::base(Reg::Rbp, -(off as i32)));
            Some(off)
        } else {
            None
        };
        self.c.asm.call_label(&sig.label);
        self.release_outgoing(total);
        // A `mut` scalar parameter is written through the address we passed,
        // but a pinned variable keeps its value only in its register, so the
        // register would still hold the pre-call value. Reload it from its
        // slot, which is where the callee wrote. This must run for every
        // return type, including record-returning calls.
        for i in 0..args.len() {
            if !(sig.mut_params[i] && !sig.params[i].is_array()) {
                continue;
            }
            if let Expr::Var(name, _) = &args[i] {
                if let Some(var) = self.lookup(name) {
                    if let (Some(r), false) = (var.reg, var.param_out) {
                        let off = -(var.offset as i32);
                        self.c.asm.mov_rm(r, Mem::base(Reg::Rbp, off));
                    }
                }
            }
        }
        if let Some(off) = ret_off {
            self.c
                .asm
                .lea(Reg::Rax, Mem::base(Reg::Rbp, -(off as i32)));
        }
        Ok(sig.ret.clone())
    }

    /// Inline emission of the AA03 hardware builtins (baremetal-x64 only):
    /// volatile MMIO loads/stores, barriers, I/O ports and CPU instructions.
    /// The exact instructions are emitted so nothing can remove or reorder
    /// them (the code generator adds no cache or reordering around them).
    fn compile_hardware_builtin(
        &mut self,
        name: &str,
        args: &[Expr],
        span: Span,
    ) -> Result<Type, String> {
        let expect_n = |n: usize| -> Result<(), String> {
            if args.len() != n {
                Err(self.c.err(
                    span,
                    &format!(
                        "{} expects {} {}, got {}",
                        name,
                        n,
                        if n == 1 { "argument" } else { "arguments" },
                        args.len()
                    ),
                ))
            } else {
                Ok(())
            }
        };
        match name {
            "memory_barrier" => {
                expect_n(0)?;
                self.c.asm.raw(&[0x0F, 0xAE, 0xF0]); // mfence
                Ok(Type::Void)
            }
            "cpu_hlt" => {
                expect_n(0)?;
                self.c.asm.raw(&[0xF4]); // hlt
                Ok(Type::Void)
            }
            "cpu_cli" => {
                expect_n(0)?;
                self.c.asm.raw(&[0xFA]); // cli
                Ok(Type::Void)
            }
            "cpu_sti" => {
                expect_n(0)?;
                self.c.asm.raw(&[0xFB]); // sti
                Ok(Type::Void)
            }
            "cpu_pause" => {
                expect_n(0)?;
                self.c.asm.raw(&[0xF3, 0x90]); // pause
                Ok(Type::Void)
            }
            "volatile_read8" | "volatile_read16" | "volatile_read32" | "volatile_read64" => {
                expect_n(1)?;
                let t = self.compile_expr(&args[0])?;
                if !t.is_ptr() {
                    return Err(self.c.err(
                        args[0].span(),
                        &format!("{name} needs a pointer argument"),
                    ));
                }
                let mem = Mem::base(Reg::Rax, 0);
                match name {
                    "volatile_read8" => {
                        self.c.asm.movzx_rm8(Reg::Rax, mem);
                        Ok(Type::U8)
                    }
                    "volatile_read16" => {
                        self.c.asm.movzx_rm16(Reg::Rax, mem);
                        Ok(Type::U16)
                    }
                    "volatile_read32" => {
                        self.c.asm.mov_rm32(Reg::Rax, mem);
                        Ok(Type::U32)
                    }
                    _ => {
                        self.c.asm.mov_rm(Reg::Rax, mem);
                        Ok(Type::U64)
                    }
                }
            }
            "volatile_write8" | "volatile_write16" | "volatile_write32" | "volatile_write64" => {
                expect_n(2)?;
                let pt = self.compile_expr(&args[0])?;
                if !pt.is_ptr() {
                    return Err(self.c.err(
                        args[0].span(),
                        &format!("{name} needs a pointer as its first argument"),
                    ));
                }
                self.push_rax(span)?;
                let want = match name {
                    "volatile_write8" => Type::U8,
                    "volatile_write16" => Type::U16,
                    "volatile_write32" => Type::U32,
                    _ => Type::U64,
                };
                let vt = self.compile_expr(&args[1])?;
                if !Self::assignable_value(&vt, &want, &args[1]) {
                    return Err(self.c.err(
                        args[1].span(),
                        &format!(
                            "{name}: expected {} value, got {}",
                            want.name(),
                            vt.name()
                        ),
                    ));
                }
                self.c.asm.mov_rr(Reg::R8, Reg::Rax);
                self.pop_reg(Reg::Rdx, span)?;
                self.c.asm.mov_rr(Reg::Rax, Reg::R8);
                self.store_typed(Mem::base(Reg::Rdx, 0), &want);
                Ok(Type::Void)
            }
            "port_in8" | "port_in16" | "port_in32" => {
                expect_n(1)?;
                let pt = self.compile_expr(&args[0])?;
                if !(pt == Type::Int || pt.is_fixed_int()) {
                    return Err(self.c.err(
                        args[0].span(),
                        &format!("{name} expects an integer port number"),
                    ));
                }
                self.c.asm.mov_rr(Reg::Rdx, Reg::Rax);
                match name {
                    "port_in8" => {
                        self.c.asm.raw(&[0xEC]); // in al, dx
                        self.c.asm.movzx_eax_al();
                        Ok(Type::U8)
                    }
                    "port_in16" => {
                        self.c.asm.raw(&[0x66, 0xED]); // in ax, dx
                        self.c.asm.movzx_rm16(Reg::Rax, Reg::Rax);
                        Ok(Type::U16)
                    }
                    _ => {
                        self.c.asm.raw(&[0xED]); // in eax, dx
                        Ok(Type::U32)
                    }
                }
            }
            "port_out8" | "port_out16" | "port_out32" => {
                expect_n(2)?;
                let pt = self.compile_expr(&args[0])?;
                if !(pt == Type::Int || pt.is_fixed_int()) {
                    return Err(self.c.err(
                        args[0].span(),
                        &format!("{name} expects an integer port number"),
                    ));
                }
                self.push_rax(span)?;
                let want = match name {
                    "port_out8" => Type::U8,
                    "port_out16" => Type::U16,
                    _ => Type::U32,
                };
                let vt = self.compile_expr(&args[1])?;
                if !Self::assignable_value(&vt, &want, &args[1]) {
                    return Err(self.c.err(
                        args[1].span(),
                        &format!("{name}: expected {} value, got {}", want.name(), vt.name()),
                    ));
                }
                self.c.asm.mov_rr(Reg::R8, Reg::Rax);
                self.pop_reg(Reg::Rdx, span)?;
                self.c.asm.mov_rr(Reg::Rax, Reg::R8);
                match name {
                    "port_out8" => self.c.asm.raw(&[0xEE]),          // out dx, al
                    "port_out16" => self.c.asm.raw(&[0x66, 0xEF]),   // out dx, ax
                    _ => self.c.asm.raw(&[0xEF]),                    // out dx, eax
                }
                Ok(Type::Void)
            }
            _ => unreachable!("not a hardware builtin"),
        }
    }

    /// Compile a callback argument for a foreign task (ABI C v1, Z07).
    ///
    /// A task name becomes a generated C-ABI trampoline that translates the
    /// platform arguments into the internal convention and calls the task;
    /// `null` is a null function pointer. A task pointer held in a variable
    /// cannot cross: the trampoline is bound to one task at compile time.
    fn compile_boundary_callback(
        &mut self,
        expected: &Type,
        arg: &Expr,
    ) -> Result<Type, String> {
        match arg {
            Expr::Var(name, span) => {
                if self.lookup(name).is_none() {
                    if let Some(sig) = self.c.funcs.get(name).cloned() {
                        if name == "main" {
                            return Err(
                                self.c.err(*span, "main cannot be used as a callback value")
                            );
                        }
                        let actual = sig.fn_ty();
                        if !Self::assignable(&actual, expected) {
                            return Err(self.c.err(
                                *span,
                                &format!(
                                    "callback: expected {} but got {}",
                                    expected.name(),
                                    actual.name()
                                ),
                            ));
                        }
                        let (params, ret) = match expected {
                            Type::Fn(p, r) => (p.clone(), (**r).clone()),
                            _ => unreachable!(),
                        };
                        let label = if let Some(existing) = self
                            .c
                            .callback_thunks
                            .iter()
                            .find(|t| t.target == sig.label && t.params == params && t.ret == ret)
                        {
                            existing.label.clone()
                        } else {
                            let n = self.c.callback_count;
                            self.c.callback_count += 1;
                            let label = format!("__cb_{n}");
                            self.c.callback_thunks.push(CallbackThunk {
                                label: label.clone(),
                                target: sig.label.clone(),
                                params,
                                ret,
                            });
                            label
                        };
                        self.c.asm.lea(Reg::Rax, Mem::rip(&label));
                        return Ok(expected.clone());
                    }
                }
                if let Some(var) = self.lookup(name) {
                    if matches!(var.ty, Type::Fn(_, _)) {
                        return Err(self.c.err(
                            *span,
                            "a task pointer held in a variable cannot cross the C boundary; pass a task name directly",
                        ));
                    }
                }
                Err(self.c.err(
                    *span,
                    "a callback argument must be a task name (or null)",
                ))
            }
            Expr::Null(_) => {
                self.c.asm.xor_eax_eax();
                Ok(expected.clone())
            }
            _ => Err(self.c.err(
                arg.span(),
                "a callback argument must be a task name (or null)",
            )),
        }
    }

    /// Call a foreign task with the System V AMD64 C ABI (linux-x64 object
    /// mode): integer class arguments in rdi/rsi/rdx/rcx/r8/r9, `real` in
    /// xmm0-7 with a separate counter, overflow arguments on the stack at
    /// [rsp], [rsp+8], ..., 16-byte aligned at the call. A `boolean` argument
    /// is 0/1 and a `boolean` result is normalized to 0/1 on return.
    fn compile_sysv_foreign_call(
        &mut self,
        f: &ForeignItem,
        args: &[Expr],
        span: Span,
    ) -> Result<Type, String> {
        const SYSV_GP: [Reg; 6] = [Reg::Rdi, Reg::Rsi, Reg::Rdx, Reg::Rcx, Reg::R8, Reg::R9];
        let mut classes: Vec<(u8, usize)> = Vec::with_capacity(args.len());
        let mut g = 0usize;
        let mut x = 0usize;
        let mut st = 0usize;
        for p in &f.params {
            if !p.mutable && p.ty == Type::Real {
                if x < 8 {
                    classes.push((1, x));
                    x += 1;
                } else {
                    classes.push((2, st));
                    st += 1;
                }
            } else if g < 6 {
                classes.push((0, g));
                g += 1;
            } else {
                classes.push((2, st));
                st += 1;
            }
        }
        let _ = span;
        let n = args.len();
        let stack_bytes = 8 * st;
        let temp_base = stack_bytes;
        let raw = temp_base + 8 * n;
        let pad = if (self.depth + self.outgoing + raw / 8) % 2 == 1 {
            8
        } else {
            0
        };
        let total = raw + pad;
        self.c.asm.sub_rsp(total as i32);
        self.outgoing += total / 8;
        for (i, a) in args.iter().enumerate() {
            let declared = &f.params[i].ty;
            if f.params[i].mutable {
                self.compile_out_arg(a, declared, i)?;
                let off = (temp_base + 8 * i) as i32;
                self.c.asm.mov_mr(Mem::base(Reg::Rsp, off), Reg::Rax);
                continue;
            }
            let t = if matches!(declared, Type::Fn(_, _)) {
                self.compile_boundary_callback(declared, a)?
            } else {
                let t = self.compile_expr(a)?;
                self.coerce_int_to_real(t, declared)
            };
            if !Self::assignable_value(&t, declared, a) {
                return Err(self.c.err(
                    a.span(),
                    &format!(
                        "argument {}: expected {} but got {}",
                        i + 1,
                        declared.name(),
                        t.name()
                    ),
                ));
            }
            let off = (temp_base + 8 * i) as i32;
            if *declared == Type::Real {
                self.c.asm.movsd_mem_xmm(Mem::base(Reg::Rsp, off), 0);
            } else {
                self.c.asm.mov_mr(Mem::base(Reg::Rsp, off), Reg::Rax);
            }
        }
        // Stack arguments go at [rsp], [rsp+8], ... in argument order.
        for (i, c) in classes.iter().enumerate() {
            if let (2, k) = *c {
                self.c
                    .asm
                    .mov_rm(Reg::Rax, Mem::base(Reg::Rsp, (temp_base + 8 * i) as i32));
                self.c.asm.mov_mr(Mem::base(Reg::Rsp, 8 * k as i32), Reg::Rax);
            }
        }
        for (i, c) in classes.iter().enumerate() {
            let off = (temp_base + 8 * i) as i32;
            match *c {
                (0, k) => self.c.asm.mov_rm(SYSV_GP[k], Mem::base(Reg::Rsp, off)),
                (1, k) => self.c.asm.movsd_xmm_mem(k as u8, Mem::base(Reg::Rsp, off)),
                _ => {}
            }
        }
        if let Some(lib) = f.dll.as_ref() {
            let lib_base = lib.rsplit(['/', '\\']).next().unwrap_or(lib);
            let got = crate::pe::iat_label(lib_base, &f.name);
            self.c.asm.call_import(&got);
        } else {
            self.c.asm.call_label(&f.name);
        }
        self.c.asm.add_rsp(total as i32);
        self.outgoing -= total / 8;
        for i in 0..args.len() {
            if !f.params[i].mutable {
                continue;
            }
            if let Expr::Var(name, _) = &args[i] {
                if let Some(var) = self.lookup(name) {
                    if let (Some(r), false) = (var.reg, var.param_out) {
                        let off = -(var.offset as i32);
                        self.c.asm.mov_rm(r, Mem::base(Reg::Rbp, off));
                    }
                }
            }
        }
        if f.ret == Type::Bool {
            self.c.asm.movzx_eax_al();
            self.c.asm.test_rr(Reg::Rax, Reg::Rax);
            self.c.asm.setcc_al(Cond::Ne);
            self.c.asm.movzx_eax_al();
        }
        Ok(f.ret.clone())
    }

    pub(crate) fn compile_indirect_call(
        &mut self,
        var: &VarInfo,
        params: &[(Type, bool)],
        ret: &Type,
        args: &[Expr],
        span: Span,
    ) -> Result<Type, String> {
        if args.len() != params.len() {
            return Err(self.c.err(
                span,
                &format!(
                    "this task pointer expects {} {}, got {}",
                    params.len(),
                    arguments_word(params.len()),
                    args.len()
                ),
            ));
        }
        // The outgoing area carries one extra 8-byte slot above the stack
        // arguments for the callee pointer, so evaluating an argument can
        // clobber every caller-saved register without losing it.
        let total = self.reserve_outgoing(args.len(), 8);
        let callee_slot = 32 + 8 * args.len().saturating_sub(4);
        // The callee is resolved before any argument is evaluated: an
        // argument that reassigns the pointer must not change who gets called.
        self.load_var(var, Reg::Rax);
        self.emit_null_check(Reg::Rax);
        self.c
            .asm
            .mov_mr(Mem::base(Reg::Rsp, callee_slot as i32), Reg::Rax);
        for (i, a) in args.iter().enumerate() {
            let (pty, pmut) = &params[i];
            if let Type::Struct(_, _) = pty {
                let ty = self.record_source_addr(a)?;
                if ty != *pty {
                    return Err(self.c.err(
                        a.span(),
                        &format!(
                            "argument {}: expected {} but got {}",
                            i + 1,
                            pty.name(),
                            ty.name()
                        ),
                    ));
                }
                self.store_arg(i);
                continue;
            }
            // The `mut` flag of the signature decides how the argument
            // travels, exactly as in a direct call: a `mut` scalar receives
            // the address of a variable (the callee writes back through it)
            // and a `mut` array must be a writable array.
            if *pmut && !pty.is_array() {
                self.compile_out_arg(a, pty, i)?;
                self.store_arg(i);
                continue;
            }
            let t = self.compile_expr(a)?;
            let t = self.coerce_int_to_real(t, pty);
            if !Self::assignable_value(&t, pty, a) {
                return Err(self.c.err(
                    a.span(),
                    &format!(
                        "argument {}: expected {} but got {}",
                        i + 1,
                        pty.name(),
                        t.name()
                    ),
                ));
            }
            if t.is_array() {
                self.require_array(a, "passing an array to a function", *pmut)?;
            }
            if t == Type::Real {
                self.c.asm.movq_r_xmm(Reg::Rax, 0);
            }
            self.store_arg(i);
        }
        self.load_arg_regs(args.len());
        let ret_off = if let Type::Struct(_, size) = ret {
            let off = self.alloc_array(*size, span)?;
            self.c
                .asm
                .lea(Reg::R11, Mem::base(Reg::Rbp, -(off as i32)));
            Some(off)
        } else {
            None
        };
        self.c
            .asm
            .mov_rm(Reg::Rax, Mem::base(Reg::Rsp, callee_slot as i32));
        self.c.asm.call_reg(Reg::Rax);
        self.release_outgoing(total);
        // Same write-back rule as a direct call: a pinned variable holds its
        // live value in a register, so reload it from the slot the callee
        // just wrote through the address we passed.
        for i in 0..args.len() {
            let (pty, pmut) = &params[i];
            if !(*pmut && !pty.is_array()) {
                continue;
            }
            if let Expr::Var(name, _) = &args[i] {
                if let Some(var) = self.lookup(name) {
                    if let (Some(r), false) = (var.reg, var.param_out) {
                        let off = -(var.offset as i32);
                        self.c.asm.mov_rm(r, Mem::base(Reg::Rbp, off));
                    }
                }
            }
        }
        if let Some(off) = ret_off {
            self.c
                .asm
                .lea(Reg::Rax, Mem::base(Reg::Rbp, -(off as i32)));
        }
        Ok(ret.clone())
    }

    /// Make a variable's stack slot the authoritative copy of its value.
    ///
    /// A local declared from a literal is folded: the value is never stored
    /// and readers substitute the constant. A pinned variable keeps its value
    /// only in a register. Either way the slot may be stale or untouched, and
    /// a `mut` argument hands that slot's address to the callee, so the live
    /// value is written back and the folding entries are dropped.
    pub(crate) fn materialize_for_out(&mut self, name: &str, var: &VarInfo) {
        self.literal_lets.remove(name);
        self.alias_lets.remove(name);
        if let Some(r) = var.reg {
            // Pinned: the register holds the live copy, so spill it.
            self.store_slot(var.offset, r);
        }
    }

    /// Load the *address* of the storage behind argument `i` for a scalar
    /// `mut` parameter, leaving it in RAX.
    ///
    /// The argument must be addressable: a variable, `a[i]`, or another `mut`
    /// parameter (whose slot already holds an address to the original). A
    /// literal or an arbitrary expression would leave nothing to write back
    /// into, so those are rejected with a message that says why.
    pub(crate) fn compile_out_arg(&mut self, a: &Expr, want: &Type, i: usize) -> Result<(), String> {
        let source = self.c.source;
        let check = |t: Type, span: Span| -> Result<(), String> {
            if !Self::assignable(&t, want) {
                return Err(crate::diag::format_error(
                    source,
                    span,
                    &format!(
                        "argument {}: expected {} but got {}",
                        i + 1,
                        want.name(),
                        t.name()
                    ),
                ));
            }
            Ok(())
        };
        match a {
            Expr::Var(name, span) => {
                let Some(var) = self.lookup(name) else {
                    if let Some(g) = self.c.globals.get(name).cloned() {
                        check(g.ty.clone(), *span)?;
                        if matches!(g.ty, Type::Struct(_, _) | Type::Array(_) | Type::IntArray(_)) {
                            return Err(self.c.err(
                                *span,
                                "this global cannot be passed as a 'mut' out-argument",
                            ));
                        }
                        let label = g.label.clone();
                        self.c.asm.lea(Reg::Rax, Mem::rip(&label));
                        return Ok(());
                    }
                    if self.const_ty(name).is_some() {
                        return Err(self.c.err(
                            *span,
                            &format!("cannot write back to the constant '{name}'"),
                        ));
                    }
                    return Err(self.c.err(*span, &format!("undeclared variable: {name}")));
                };
                let ty = var.ty.clone();
                check(ty.clone(), *span)?;
                if ty.is_array() {
                    return Err(self.c.err(
                        *span,
                        "an array is already passed by reference; write its name without 'mut'",
                    ));
                }
                if !var.mutable {
                    return Err(self.c.err(
                        *span,
                        &format!(
                            "cannot write back to '{name}': it is not a mutable variable"
                        ),
                    ));
                }
                if var.param_out {
                    // The slot holds a pointer to the caller further up the
                    // chain: forward the same pointer instead of its address.
                    self.load_slot(var.offset, Reg::Rax);
                } else {
                    // Taking the address means the caller will write to the
                    // slot, so any constant folding or register-only copy has
                    // to be undone first: the slot must hold the live value.
                    self.materialize_for_out(name, &var);
                    self.demote_pinned(name);
                    self.c
                        .asm
                        .lea(Reg::Rax, Mem::base(Reg::Rbp, -(var.offset as i32)));
                }
                Ok(())
            }
            Expr::Index {
                name,
                index,
                span,
                ..
            } => {
                let var = self
                    .lookup_index_var(name)
                    .ok_or_else(|| self.c.err(*span, &format!("undeclared variable: {name}")))?;
                if !var.ty.is_array() {
                    return Err(self.c.err(*span, &format!("{name} is not an array")));
                }
                let elem = match var.ty {
                    Type::IntArray(_) => Type::Int,
                    _ => return Err(self.c.err(*span, "only 'integer[N]' elements can be passed to a 'mut' parameter")),
                };
                check(elem, *span)?;
                if !var.mutable {
                    return Err(self.c.err(
                        *span,
                        &format!("{name} is not mutable; declare the array without 'const'"),
                    ));
                }
                self.compile_expr(index)?;
                self.c.asm.mov_rr(Reg::Rcx, Reg::Rax);
                self.bounds_check(match var.ty {
                    Type::IntArray(n) | Type::Array(n) => n,
                    Type::Void | Type::Int | Type::Real | Type::Bool | Type::Str | Type::Ptr(_) | Type::Byte | Type::Struct(_, _) | Type::Fn(_, _) | Type::I8 | Type::I16 | Type::I32 | Type::I64 | Type::U8 | Type::U16 | Type::U32 | Type::U64 => unreachable!(),
                });
                self.array_base(&var, Reg::Rax);
                self.c.asm.lea(Reg::Rax, Mem::index(Reg::Rax, Reg::Rcx, 8, 0));
                Ok(())
            }
            other => Err(self.c.err(
                other.span(),
                "a 'mut' parameter needs somewhere to write back to: pass a variable or an array element",
            )),
        }
    }

    /// Check that `arg` names an array (local, global or top-level `const`).
    /// With `needs_mut` the array must also be writable: a `mut` parameter
    /// or a builtin that stores into the buffer rejects a read-only
    /// parameter and a `const` array. A read-only destination accepts any
    /// array, so the read-only mode composes (a read-only parameter can be
    /// passed on to another read-only parameter).
    pub(crate) fn require_array(
        &mut self,
        arg: &Expr,
        what: &str,
        needs_mut: bool,
    ) -> Result<(), String> {
        let name = match arg {
            Expr::Var(n, _) => n,
            _ => return Err(self.c.err(arg.span(), "an array variable is required")),
        };
        // Locals, mutable array globals and top-level array constants all
        // resolve here, so a global `bytes[N]` buffer can be passed to
        // `read_line`, `read_file`, `split_into`, `to_text` and to a task the
        // same way a local one is (a global lives at a fixed address, so the
        // callee writes straight into it).
        let Some(var) = self.lookup_index_var(name) else {
            if self.lookup(name).is_some()
                || self.c.globals.contains_key(name)
                || self.const_ty(name).is_some()
                || self.c.funcs.contains_key(name)
            {
                return Err(self.c.err(arg.span(), "an array is required"));
            }
            return Err(self
                .c
                .err(arg.span(), &format!("undeclared variable: {name}")));
        };
        if !var.ty.is_array() {
            return Err(self.c.err(arg.span(), "an array is required"));
        }
        if needs_mut && !var.mutable {
            return Err(self
                .c
                .err(arg.span(), &format!("{} requires a mutable array", what)));
        }
        Ok(())
    }

    pub(crate) fn require_mut_array(&mut self, arg: &Expr, what: &str) -> Result<(), String> {
        self.require_array(arg, what, true)
    }
}

/// "argument" for one, "arguments" for any other count, so a message never
/// says "abs expects 1 arguments".
fn arguments_word(n: usize) -> &'static str {
    if n == 1 {
        "argument"
    } else {
        "arguments"
    }
}

/// Why a builtin is rejected in the baremetal-x64 freestanding profile, with
/// the real alternative in the help line. Audited allowlist: only pure
/// in-program builtins (math, text scanning, mem_copy/mem_set, pointer casts)
/// stay available; see docs/baremetal.md.
pub(crate) fn baremetal_builtin_reason(name: &str) -> Option<&'static str> {
    match name {
        "print" | "show" | "println" | "say" | "eprint" | "eprintln" | "print_int"
        | "println_int" | "print_real" | "println_real" | "eprint_int" | "eprintln_int"
        | "eprint_real" | "eprintln_real" => {
            Some("needs a console, which the baremetal-x64 target does not have")
        }
        "read_line" | "read_password" => {
            Some("needs console input, which the baremetal-x64 target does not have")
        }
        "read_file" | "write_file" | "file_exists" | "read_text" | "write_text_file"
        | "append_text" | "list_dir" | "mkdir" | "remove" => {
            Some("needs a filesystem, which the baremetal-x64 target does not have")
        }
        "getenv" => Some("needs an environment, which the baremetal-x64 target does not have"),
        "sleep" | "time_ms" => {
            Some("needs a clock/timer service, which the baremetal-x64 target does not have")
        }
        "argc" | "arg" => {
            Some("needs process arguments, which the baremetal-x64 target does not have")
        }
        "create_vault" | "enter_vault" => {
            Some("needs an OS keystore, which the baremetal-x64 target does not have")
        }
        "system" => Some("needs an OS shell, which the baremetal-x64 target does not have"),
        "exit" => Some("needs a process to exit, which the baremetal-x64 target does not have"),
        "random_integer" => {
            Some("needs OS randomness, which the baremetal-x64 target does not have")
        }
        "malloc" | "calloc" | "realloc" | "free" => {
            Some("uses the heap, which is off by default on the baremetal-x64 target")
        }
        "to_text" | "concat" | "to_string" | "substr" | "slice" | "split_into" | "to_hex"
        | "to_bin" | "write_text" => Some(
            "allocates text in the hosted arena, which the baremetal-x64 target does not provide",
        ),
        _ => None,
    }
}

/// The AA03 hardware builtins exist only on baremetal-x64: a hosted process
/// has no hardware to touch.
pub(crate) fn hardware_builtin_reason(name: &str) -> Option<&'static str> {
    match name {
        "volatile_read8" | "volatile_read16" | "volatile_read32" | "volatile_read64"
        | "volatile_write8" | "volatile_write16" | "volatile_write32" | "volatile_write64"
        | "memory_barrier" | "port_in8" | "port_in16" | "port_in32" | "port_out8"
        | "port_out16" | "port_out32" | "cpu_hlt" | "cpu_cli" | "cpu_sti" | "cpu_pause" => {
            Some("touches hardware (MMIO, I/O ports or CPU instructions), which only the baremetal-x64 target allows")
        }
        _ => None,
    }
}
