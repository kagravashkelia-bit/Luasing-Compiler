use std::collections::{BTreeSet, HashMap};

use crate::asm::{Asm, Cond, Mem, Reg};
use crate::ast::*;
use crate::diag::{format_error, Span};
use crate::elf;
use crate::pe::{self, DataSection};
use crate::runtime::{self, Builtin, ParamTy, TrapKind};
use crate::Target;
const MAX_FRAME: usize = 1024 * 1024;

/// Callee-saved registers a function can pin scalar variables to, in order.
/// Saved in the prologue (before `mov rbp, rsp`) only when actually used.
const PINNED_POOL: [Reg; 5] = [Reg::Rbx, Reg::R12, Reg::R13, Reg::R14, Reg::R15];

/// How many pool registers this function will pin: one per scalar variable
/// (parameters included), capped at the pool size. Counting here lets the
/// prologue save exactly the registers the epilogue restores.
fn count_pinnable_scalars(f: &Function) -> usize {
    fn count_block(b: &Block, n: &mut usize) {
        for s in &b.statements {
            match s {
                Stmt::Let { ty, value, .. } => {
                    let is_array =
                        ty.as_ref().is_some_and(|t| t.is_array()) || array_shape(value).is_some();
                    if !is_array {
                        *n += 1;
                    }
                }
                Stmt::If {
                    then_block,
                    else_block,
                    ..
                } => {
                    count_block(then_block, n);
                    if let Some(e) = else_block {
                        count_block(e, n);
                    }
                }
                Stmt::While { body, .. } | Stmt::Loop { body, .. } => count_block(body, n),
                Stmt::Match {
                    arms, else_block, ..
                } => {
                    for arm in arms {
                        count_block(&arm.body, n);
                    }
                    if let Some(e) = else_block {
                        count_block(e, n);
                    }
                }
                _ => {}
            }
        }
    }
    let mut n = f
        .params
        .iter()
        .filter(|p| !p.ty.is_array() && !p.mutable)
        .count();
    count_block(&f.body, &mut n);
    n.min(PINNED_POOL.len())
}
/// Profundidad maxima al plegar copias de variables y expresiones constantes.
const MAX_FOLD_DEPTH: usize = 16;

/// Operador equivalente con los lados intercambiados (None si no lo hay).
fn swap_operands(op: BinOp) -> Option<BinOp> {
    Some(match op {
        BinOp::Add
        | BinOp::Mul
        | BinOp::BitAnd
        | BinOp::BitOr
        | BinOp::BitXor
        | BinOp::Eq
        | BinOp::NotEq => op,
        BinOp::Lt => BinOp::Gt,
        BinOp::Gt => BinOp::Lt,
        BinOp::Le => BinOp::Ge,
        BinOp::Ge => BinOp::Le,
        _ => return None,
    })
}
const MAX_STACK_DEPTH: usize = 512;

/// Magic-number constants for signed division by the constant `d`, using
/// the high half of a 64-bit product (Granlund-Montgomery). Returns
/// `(m, s)` such that `q = ((m * x) >> 64 >> s) - (x >> 63)` equals
/// `x / d` (truncating) for every i64 `x`. `None` for d = 0, +/-1 and
/// powers of two, which the shift sequence already handles exactly.
fn magic_signed(d: i64) -> Option<(u64, u8)> {
    if d == 0 || d == 1 || d == -1 || d.unsigned_abs().is_power_of_two() {
        return None;
    }
    let ad = d.unsigned_abs() as u128;
    for s in 0..63u32 {
        let pow = 1u128 << (64 + s);
        let m = pow / ad + 1;
        // Correctness for |x| <= 2^63 needs the rounding error of the
        // multiplier to stay below 2^(s+1) (Hacker's Delight, 10-3).
        if m * ad - pow <= (1u128 << (s + 1)) {
            return Some((m as u64, s as u8));
        }
    }
    None
}

pub fn compile(
    program: Program,
    source: &str,
    target: Target,
    triton: bool,
) -> Result<Vec<u8>, String> {
    compile_inner(program, source, target, triton).map(|(image, _)| image)
}

/// Compile and also report the non-fatal diagnostics (deprecations), in
/// source order.
pub fn compile_with_warnings(
    program: Program,
    source: &str,
    target: Target,
    triton: bool,
) -> Result<(Vec<u8>, Vec<String>), String> {
    let (image, warnings) = compile_inner(program, source, target, triton)?;
    Ok((image, warnings.into_iter().collect()))
}

fn compile_inner(
    program: Program,
    source: &str,
    target: Target,
    triton: bool,
) -> Result<(Vec<u8>, Vec<String>), String> {
    let mut funcs: HashMap<String, FnSig> = HashMap::new();
    let mut order: Vec<FnSig> = Vec::new();
    for (i, f) in program.functions.iter().enumerate() {
        if Builtin::from_name(&f.name).is_some() {
            return Err(format_error(
                source,
                f.span,
                &format!("the name {} is reserved for a built-in function", f.name),
            ));
        }
        if f.ret.is_array() {
            return Err(format_error(
                source,
                f.span,
                "a function cannot return an array; return an 'integer' or use a 'mutable' buffer",
            ));
        }
        let sig = FnSig {
            params: f.params.iter().map(|p| p.ty.clone()).collect(),
            mut_params: f.params.iter().map(|p| p.mutable).collect(),
            ret: f.ret.clone(),
            label: format!("__fn_{i}"),
            span: f.span,
        };
        funcs.insert(f.name.clone(), sig.clone());
        order.push(sig);
    }
    let mut consts: HashMap<String, ConstItem> = HashMap::new();
    for k in program.consts.iter() {
        if Builtin::from_name(&k.name).is_some() {
            return Err(format_error(
                source,
                k.span,
                &format!("the name {} is reserved for a built-in function", k.name),
            ));
        }
        consts.insert(k.name.clone(), k.clone());
    }
    let main_sig = funcs
        .get("main")
        .cloned()
        .ok_or_else(|| format_error(source, Span::new(0, 0), "missing 'function main'"))?;
    if !main_sig.params.is_empty() {
        return Err(format_error(
            source,
            main_sig.span,
            "main cannot take parameters; use 'argument_count()' and 'argument(i)'",
        ));
    }
    if !matches!(main_sig.ret, Type::Int | Type::Void) {
        return Err(format_error(
            source,
            main_sig.span,
            "main must return 'integer' or 'nothing'",
        ));
    }
    let mut c = Compiler {
        source,
        target,
        triton,
        asm: Asm::new(),
        data: DataSection::new(),
        funcs,
        consts,
        const_arrays: HashMap::new(),
        strings: HashMap::new(),
        string_count: 0,
        label_count: 0,
        used: BTreeSet::new(),
        traps: BTreeSet::new(),
        has_expr_temps: false,
        warnings: Vec::new(),
    };
    c.data.add_bss("__rt_call_depth", 8, 8)?;
    for (i, f) in program.functions.iter().enumerate() {
        let sig = order[i].clone();
        let is_main = f.name == "main";
        compile_function(&mut c, f, &sig, is_main)?;
    }
    let req = runtime::EmitRequest {
        target,
        used: c.used.clone(),
        traps: c.traps.clone(),
        main_label: main_sig.label.clone(),
        main_void: matches!(main_sig.ret, Type::Void),
    };
    let temp_saves = [Reg::Rdi, Reg::Rsi, Reg::R12, Reg::R13];
    let saved_temps: Vec<Reg> = if c.has_expr_temps {
        temp_saves.to_vec()
    } else {
        Vec::new()
    };
    let imports = runtime::emit(&mut c.asm, &mut c.data, &req, &saved_temps)?;
    let entry = c
        .asm
        .label_offset("__entry")
        .ok_or_else(|| "internal error: missing entry point".to_string())?;
    let image = match target {
        Target::LinuxX64 => elf::build(c.asm, c.data, target.name(), entry)?,
        Target::WinX64 | Target::UefiX64 => pe::build(c.asm, c.data, imports, target, entry)?,
    };
    Ok((image, c.warnings))
}

#[derive(Clone)]
struct FnSig {
    params: Vec<Type>,
    /// Parallel to `params`: a `mut` scalar is an out-parameter, and a `mut`
    /// array is written in place.
    mut_params: Vec<bool>,
    ret: Type,
    label: String,
    span: Span,
}

struct Compiler<'a> {
    source: &'a str,
    target: Target,
    triton: bool,
    asm: Asm,
    data: DataSection,
    funcs: HashMap<String, FnSig>,
    /// Top-level constants, by name. Each is folded into every use, so nothing
    /// is emitted for a constant that is never read. An integer-array constant
    /// additionally gets a label in `const_arrays` the first time it is used.
    consts: HashMap<String, ConstItem>,
    const_arrays: HashMap<String, String>,
    strings: HashMap<String, String>,
    string_count: usize,
    label_count: usize,
    used: BTreeSet<Builtin>,
    traps: BTreeSet<TrapKind>,
    has_expr_temps: bool,
    /// Non-fatal diagnostics (deprecations), in emission order.
    warnings: Vec<String>,
}

impl<'a> Compiler<'a> {
    fn err(&self, span: Span, message: &str) -> String {
        format_error(self.source, span, message)
    }

    /// 1-based line of a span in the source, for warnings.
    fn line_of(&self, span: Span) -> usize {
        self.source[..span.start.min(self.source.len())]
            .matches('\n')
            .count()
            + 1
    }

    /// Record a deprecation warning once per (line, message).
    fn warn_deprecated(&mut self, span: Span, message: &str) {
        let w = format!("{}: {}", self.line_of(span), message);
        if !self.warnings.contains(&w) {
            self.warnings.push(w);
        }
    }

    fn next_label(&mut self, prefix: &str) -> String {
        let n = self.label_count;
        self.label_count += 1;
        format!("__l_{}_{}", prefix, n)
    }

    fn intern(&mut self, text: &str) -> Result<String, String> {
        if let Some(label) = self.strings.get(text) {
            return Ok(label.clone());
        }
        if text.as_bytes().contains(&0) {
            return Err("text cannot contain a NUL byte".to_string());
        }
        let mut bytes = text.as_bytes().to_vec();
        bytes.push(0);
        let label = format!("__ls_str_{}", self.string_count);
        self.string_count += 1;
        self.data.add_rdata(&label, &bytes, 1)?;
        self.strings.insert(text.to_string(), label.clone());
        Ok(label)
    }
}

struct LoopCtx {
    break_label: String,
    continue_label: String,
}

#[derive(Clone)]
struct VarInfo {
    ty: Type,
    offset: usize,
    mutable: bool,
    param_array: bool,
    /// A scalar `mut` parameter: the stack slot holds a pointer to the
    /// caller's occurrence, and every read and write goes through it. This is
    /// the same indirection the caller already does cheaply against its own
    /// frame, so it never forces the caller to allocate.
    param_out: bool,
    /// A callee-saved register holding this scalar for the whole function
    /// (None = the authoritative copy lives in the stack slot). Registers
    /// survive calls, so hot loop variables never touch memory.
    reg: Option<Reg>,
    /// Set for a top-level integer-array constant: the data lives in a
    /// read-only section under this label instead of in the frame, so
    /// `array_base` loads its address rather than taking a frame offset.
    const_label: Option<String>,
}

fn compile_function(
    c: &mut Compiler,
    f: &Function,
    sig: &FnSig,
    is_main: bool,
) -> Result<(), String> {
    // Pass 1 in a scratch buffer whose labels start empty.
    let mut scratch = Asm::new();
    std::mem::swap(&mut c.asm, &mut scratch);
    let first = compile_function_body(c, f, sig, is_main);
    let first_labels = c.asm.labels_snapshot();
    let first_fixups = c.asm.fixup_targets();
    let first_fixup_ends = c.asm.fixup_ends();
    let _first_bytes = c.asm.swap_out_code();
    c.asm = scratch;
    let _ = (first_labels, first_fixups, first_fixup_ends);
    let (pins, _temp_save_at, _body_start, _epilogue, frame_size, _stack_used) = first?;
    // The output assembler keeps the labels of previously compiled
    // functions; only the scratch pass is discarded.
    compile_function_final(c, f, sig, is_main, pins, frame_size)
}

fn make_fc<'a, 'b>(
    c: &'b mut Compiler<'a>,
    sig: &FnSig,
    epilogue: String,
    is_main: bool,
) -> FnCompiler<'a, 'b> {
    FnCompiler {
        c,
        sig: sig.clone(),
        scopes: Vec::new(),
        stack_used: 0,
        epilogue,
        loops: Vec::new(),
        nonneg_vars: std::collections::HashSet::new(),
        depth: 0,
        is_main,
        literal_lets: HashMap::new(),
        alias_lets: HashMap::new(),
        cache_saves: Vec::new(),
        reg_vars: Vec::new(),
        pin_temps: false,
    }
}

/// The frame size of a function: aligned locals plus 8 bytes of alignment
/// padding when the pinned-scalar push count is odd.
fn frame_for(pins: usize, stack_used: usize) -> usize {
    let pad = if pins % 2 == 1 { 8 } else { 0 };
    align_up(stack_used, 16) + pad
}

fn compile_function_body(
    c: &mut Compiler,
    f: &Function,
    sig: &FnSig,
    is_main: bool,
) -> Result<(usize, usize, usize, String, usize, usize), String> {
    let pins = count_pinnable_scalars(f);
    for r in PINNED_POOL.iter().take(pins) {
        c.asm.push_r(*r);
    }
    // Reserved placeholder for saving the expression temporaries (four nops;
    // overwritten by the real pushes in the final prologue). Nops keep every
    // recorded label/fixup offset stable.
    let temp_save_at = c.asm.pos();
    c.asm.raw(&[0x90, 0x90, 0x90, 0x90]);
    c.asm.mov_rr(Reg::Rbp, Reg::Rsp);
    let body_start = c.asm.pos();
    let epilogue = format!("{}_ret", sig.label);
    let mut fc = make_fc(c, sig, epilogue.clone(), is_main);
    fc.bind_params(&f.params)?;
    fc.compile_block(&f.body)?;
    fc.finish(&f.body)?;
    let frame = frame_for(pins, fc.stack_used);
    Ok((
        pins,
        temp_save_at,
        body_start,
        epilogue,
        frame,
        fc.stack_used,
    ))
}

/// Compile one function in place: final prologue (with the known frame
/// size), body, epilogue.
fn compile_function_final(
    c: &mut Compiler,
    f: &Function,
    sig: &FnSig,
    is_main: bool,
    pins: usize,
    frame_size: usize,
) -> Result<(), String> {
    c.asm.label(&sig.label);
    emit_function_prologue(c, pins, frame_size);
    let epilogue = format!("{}_ret", sig.label);
    let mut fc = make_fc(c, sig, epilogue, is_main);
    fc.bind_params(&f.params)?;
    fc.compile_block(&f.body)?;
    fc.finish(&f.body)?;
    debug_assert_eq!(frame_for(pins, fc.stack_used), frame_size);
    Ok(())
}

/// Emit the final prologue: saved rbp, pinned registers, expression
/// temporaries (RDI, RSI, R12, R13; callee-saved so they survive calls made
/// while an expression is in flight), frame pointer, stack probe when the
/// frame is at least one page, and the frame allocation.
///
/// `frame_size` already includes the 8-byte alignment padding for an odd
/// pinned count (see `frame_for`).
fn emit_function_prologue(c: &mut Compiler, pins: usize, frame_size: usize) {
    const TEMP_REGS: [Reg; 4] = [Reg::Rdi, Reg::Rsi, Reg::R12, Reg::R13];
    c.asm.push_r(Reg::Rbp);
    for r in PINNED_POOL.iter().take(pins) {
        c.asm.push_r(*r);
    }
    for r in TEMP_REGS {
        c.asm.push_r(r);
    }
    c.asm.mov_rr(Reg::Rbp, Reg::Rsp);
    c.asm.mov_rm(Reg::Rax, Mem::rip("__rt_call_depth"));
    c.asm.inc_r(Reg::Rax);
    c.asm.mov_mr(Mem::rip("__rt_call_depth"), Reg::Rax);
    c.asm.cmp_ri(Reg::Rax, 512);
    let depth_ok = c.next_label("call_depth_ok");
    c.asm.jcc(Cond::Be, &depth_ok);
    c.traps.insert(TrapKind::Stack);
    c.asm.mov_ri(Reg::Rcx, runtime::trap_code(TrapKind::Stack));
    c.asm
        .lea(Reg::Rdx, Mem::rip(runtime::trap_message(TrapKind::Stack)));
    // Align the stack and reserve shadow space: this trap call bypasses
    // call_label, and the runtime helpers expect the normal ABI alignment.
    c.asm.and_ri(Reg::Rsp, -16);
    c.asm.sub_rsp(32);
    c.asm.call_label("__rt_trap");
    c.asm.ud2();
    c.asm.label(&depth_ok);
    if frame_size < 4096 {
        c.asm.sub_rsp(frame_size as i32);
        return;
    }
    // Windows grows the stack one guard page at a time: a single large
    // `sub rsp, N` followed by a write below the guard page faults. Walk
    // down one page at a time, writing to each page as it is reached; every
    // write lands exactly on the current guard page, which commits it and
    // moves the guard down. All jumps are short and internal to the probe,
    // so later code does not shift them.
    let mut probe = Vec::with_capacity(48);
    probe.extend_from_slice(&[0x41, 0xBA]); // mov r10d, frame
    probe.extend_from_slice(&(frame_size as u32).to_le_bytes());
    probe.extend_from_slice(&[0x41, 0x81, 0xFA]); // cmp r10d, 4096
    probe.extend_from_slice(&4096u32.to_le_bytes());
    probe.extend_from_slice(&[0x72, 30]); // jb done
                                          // loop: (offset 15)
    probe.extend_from_slice(&[0x48, 0x81, 0xEC]); // sub rsp, 4096
    probe.extend_from_slice(&4096u32.to_le_bytes());
    probe.extend_from_slice(&[0xC7, 0x04, 0x24, 0, 0, 0, 0]); // mov dword [rsp], 0
    probe.extend_from_slice(&[0x41, 0x81, 0xEA]); // sub r10d, 4096
    probe.extend_from_slice(&4096u32.to_le_bytes());
    probe.extend_from_slice(&[0x41, 0x81, 0xFA]); // cmp r10d, 4096
    probe.extend_from_slice(&4096u32.to_le_bytes());
    probe.extend_from_slice(&[0x73, 0xE2]); // jae loop
    probe.extend_from_slice(&[0x4C, 0x29, 0xD4]); // sub rsp, r10
    c.asm.raw(&probe);
}
/// Fold/range cache entries for one name, saved when a variable of that
/// name is declared in a nested scope and restored when the scope ends.
struct CacheSave {
    name: String,
    literal: Option<i64>,
    alias: Option<String>,
    nonneg: bool,
}

struct FnCompiler<'a, 'b> {
    c: &'b mut Compiler<'a>,
    sig: FnSig,
    scopes: Vec<HashMap<String, VarInfo>>,
    /// Parallel to `scopes`: cache entries shadowed by declarations in
    /// each scope, restored by `pop_scope`.
    cache_saves: Vec<Vec<CacheSave>>,
    stack_used: usize,
    epilogue: String,
    loops: Vec<LoopCtx>,
    nonneg_vars: std::collections::HashSet<String>,
    depth: usize,
    is_main: bool,
    /// `let x = <constante>`: el compilador usa la constante en cada lectura.
    literal_lets: HashMap<String, i64>,
    /// `let b = a` (copias de escalares): origen de la copia para plegarla.
    alias_lets: HashMap<String, String>,
    /// Callee-saved registers pinned to scalar variables, in assignment order.
    reg_vars: Vec<Reg>,
    /// Use dedicated scratch registers (unit tests) instead of R10/R11.
    pin_temps: bool,
}

impl<'a, 'b> FnCompiler<'a, 'b> {
    /// Validate and emit the shared epilogue (used by both compile passes).
    fn finish(&mut self, body: &Block) -> Result<(), String> {
        let f_span = body.span;
        if self.depth != 0 {
            return Err(self
                .c
                .err(f_span, "internal error: stack imbalance in expression"));
        }
        let needs_zero = matches!(self.sig.ret, Type::Void) || self.is_main;
        if self.sig.ret != Type::Void && !self.is_main && !block_guarantees_return(body) {
            return Err(self
                .c
                .err(f_span, "the function must return a value on every path"));
        }
        if needs_zero {
            self.c.asm.xor_eax_eax();
        }
        let ep = self.epilogue.clone();
        self.c.asm.label(&ep);
        self.c.asm.mov_rr(Reg::R10, Reg::Rax);
        self.c.asm.mov_rm(Reg::Rax, Mem::rip("__rt_call_depth"));
        self.c.asm.dec_r(Reg::Rax);
        self.c.asm.mov_mr(Mem::rip("__rt_call_depth"), Reg::Rax);
        self.c.asm.mov_rr(Reg::Rax, Reg::R10);
        // rbp points at the last saved expression temporary (callee-saved):
        // pop them in reverse push order, then the pinned registers, then
        // the saved rbp.
        self.c.asm.lea(Reg::Rsp, Mem::base(Reg::Rbp, 0));
        for r in [Reg::R13, Reg::R12, Reg::Rsi, Reg::Rdi] {
            self.c.asm.pop_r(r);
        }
        for r in self.reg_vars.iter().rev() {
            self.c.asm.pop_r(*r);
        }
        self.c.asm.pop_r(Reg::Rbp);
        self.c.asm.ret();
        Ok(())
    }

    fn bind_params(&mut self, params: &[Param]) -> Result<(), String> {
        let mut scope = HashMap::new();
        for (i, p) in params.iter().enumerate() {
            if scope.contains_key(&p.name) {
                return Err(self.c.err(p.span, "duplicate parameter"));
            }
            let offset = self.alloc_scalar(p.span)?;
            let reg = [Reg::Rcx, Reg::Rdx, Reg::R8, Reg::R9][i];
            let is_array = p.ty.is_array();
            // An array parameter holds a pointer to the caller's storage, and
            // so does a scalar `mut` parameter; both must stay in the slot.
            let param_out = p.mutable && !is_array;
            let pinned = if is_array || param_out {
                None
            } else {
                self.next_pinned_reg()
            };
            match pinned {
                Some(pr) => self.c.asm.mov_rr(pr, reg),
                None => self.store_slot(offset, reg),
            }
            scope.insert(
                p.name.clone(),
                VarInfo {
                    ty: p.ty.clone(),
                    offset,
                    mutable: is_array && p.mutable || param_out,
                    param_array: is_array,
                    param_out,
                    reg: pinned,
                    const_label: None,
                },
            );
        }
        self.scopes.push(scope);
        self.cache_saves.push(Vec::new());
        Ok(())
    }

    fn alloc_scalar(&mut self, span: Span) -> Result<usize, String> {
        self.stack_used = self
            .stack_used
            .checked_add(8)
            .ok_or_else(|| self.c.err(span, "stack frame too large"))?;
        if self.stack_used > MAX_FRAME {
            return Err(self.c.err(span, "the function stack frame exceeds 1 MiB"));
        }
        Ok(self.stack_used)
    }

    fn alloc_array(&mut self, len: usize, span: Span) -> Result<usize, String> {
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

    fn push_scope(&mut self) {
        self.scopes.push(HashMap::new());
        self.cache_saves.push(Vec::new());
    }
    fn pop_scope(&mut self) {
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
    fn save_name_cache(&mut self, name: &str) {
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

    fn declare(&mut self, name: &str, var: VarInfo, span: Span) -> Result<(), String> {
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

    fn lookup(&self, name: &str) -> Option<VarInfo> {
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
    fn const_ty(&self, name: &str) -> Option<Type> {
        self.c.consts.get(name).map(|k| k.ty.clone())
    }

    /// Emit (once) and return the read-only label backing an integer-array
    /// constant.
    fn const_array_label(&mut self, name: &str) -> Option<String> {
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
    fn const_array_var(&mut self, name: &str) -> Option<VarInfo> {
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
    fn next_pinned_reg(&mut self) -> Option<Reg> {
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
    fn store_through_ptr(&mut self, var: &VarInfo, reg: Reg) {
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

    fn store_slot(&mut self, offset: usize, reg: Reg) {
        self.c
            .asm
            .mov_mr(Mem::base(Reg::Rbp, -(offset as i32)), reg);
    }

    fn load_slot(&mut self, offset: usize, reg: Reg) {
        self.c
            .asm
            .mov_rm(reg, Mem::base(Reg::Rbp, -(offset as i32)));
    }

    /// Scratch registers for expression temporaries. In real functions they
    /// are callee-saved and saved once in the prologue (so they survive
    /// calls made while an expression is in flight); in the unit test they
    /// are used directly without a prologue.
    fn expr_reg(&mut self, slot: usize) -> Reg {
        if self.pin_temps {
            [Reg::Rdi, Reg::Rsi, Reg::R12, Reg::R13][slot]
        } else {
            [Reg::R10, Reg::R11, Reg::R10, Reg::R11][slot]
        }
    }

    /// Read a variable into `reg`. Pinned variables come from their register
    /// (one mov, no memory traffic); everything else from its stack slot.
    /// `folded` literal reads are handled by the caller before this.
    fn load_var(&mut self, var: &VarInfo, reg: Reg) {
        if var.param_out {
            // The slot holds the pointer the caller passed: read through it.
            // R8 holds the pointer: it is scratch here and, unlike the
            // expression temporaries, never carries a value in flight.
            self.load_slot(var.offset, Reg::R8);
            self.c.asm.mov_rm(reg, Mem::base(Reg::R8, 0));
            return;
        }
        match var.reg {
            Some(r) if r != reg => self.c.asm.mov_rr(reg, r),
            Some(_) => {}
            None => self.load_slot(var.offset, reg),
        }
    }

    /// Write `reg` to a variable: pinned variables live only in their
    /// register; stack variables go to their slot.
    fn store_var(&mut self, var: &VarInfo, reg: Reg) {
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
    fn load_real_var(&mut self, var: &VarInfo, xmm: u8) {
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
    fn store_real_var(&mut self, var: &VarInfo, xmm: u8) {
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

    fn array_base(&mut self, var: &VarInfo, reg: Reg) {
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

    fn push_reg(&mut self, reg: Reg, span: Span) -> Result<(), String> {
        self.c.asm.push_r(reg);
        self.depth += 1;
        if self.depth > MAX_STACK_DEPTH {
            return Err(self.c.err(span, "expression too deep for the stack"));
        }
        Ok(())
    }

    fn push_rax(&mut self, span: Span) -> Result<(), String> {
        self.push_reg(Reg::Rax, span)
    }

    fn pop_reg(&mut self, reg: Reg, span: Span) -> Result<(), String> {
        if self.depth == 0 {
            return Err(self.c.err(span, "internal error: empty expression stack"));
        }
        self.c.asm.pop_r(reg);
        self.depth -= 1;
        Ok(())
    }

    fn call_label(&mut self, label: &str) {
        let pad = self.depth % 2 == 1;
        if pad {
            self.c.asm.sub_rsp(8);
        }
        self.c.asm.sub_rsp(32);
        self.c.asm.call_label(label);
        self.c.asm.add_rsp(if pad { 40 } else { 32 });
    }

    fn emit_trap(&mut self, kind: TrapKind) {
        self.c.traps.insert(kind);
        self.c.asm.mov_ri(Reg::Rcx, runtime::trap_code(kind));
        self.c
            .asm
            .lea(Reg::Rdx, Mem::rip(runtime::trap_message(kind)));
        self.call_label("__rt_trap");
        self.c.asm.ud2();
    }

    fn emit_overflow_check(&mut self) {
        let overflow = self.c.next_label("overflow");
        let done = self.c.next_label("overflow_done");
        self.c.asm.jcc(Cond::O, &overflow);
        self.c.asm.jmp_label(&done);
        self.c.asm.label(&overflow);
        self.emit_trap(TrapKind::Overflow);
        self.c.asm.label(&done);
    }

    /// Emit code that jumps to `target` when `cond` is false, returning true
    /// when it handled the branch (direct comparison, no boolean materialized
    /// in RAX). Returns false (having emitted nothing) when the condition is
    /// not a simple side-effect-topology comparison / `and` / `or` / `not`,
    /// in which case the caller evaluates it as a value and tests RAX.
    /// Type errors are still reported here for the handled shapes.
    fn compile_cond_jump_if_false(&mut self, cond: &Expr, target: &str) -> Result<bool, String> {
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

    fn compile_cond_jump_if_true(&mut self, cond: &Expr, target: &str) -> Result<bool, String> {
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
    fn compile_compare_jump_if_false(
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
    fn try_compile_mod_zero_jump(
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

    fn var_ty(&self, v: &Option<VarInfo>) -> Option<Type> {
        v.as_ref().map(|x| x.ty.clone())
    }

    fn compile_block(&mut self, block: &Block) -> Result<(), String> {
        self.push_scope();
        for stmt in &block.statements {
            self.compile_stmt(stmt)?;
        }
        self.pop_scope();
        Ok(())
    }

    fn compile_stmt(&mut self, stmt: &Stmt) -> Result<(), String> {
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
                            .err(cond.span(), "the 'if' condition must be 'boolean'"));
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
                    self.expect_type(&t, &ret, expr.span(), "return value")?;
                }
                let ep = self.epilogue.clone();
                self.c.asm.jmp_label(&ep);
                Ok(())
            }
        }
    }

    fn compile_let(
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
                            "the array has size {} but {} elements were declared",
                            got, n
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
                self.expect_type(&t, expected, value.span(), "initializer")?;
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
    fn emit_array_init(&mut self, off: usize, value: &Expr, elem: usize) -> Result<(), String> {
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
    fn try_compile_assign_stmt(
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

    fn is_commutative_bin(op: BinOp) -> bool {
        matches!(
            op,
            BinOp::Add | BinOp::Mul | BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor
        )
    }

    fn imm_op_supported(op: BinOp, k: i64) -> bool {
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
    fn int_expr_into_supported(&self, e: &Expr) -> bool {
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

    fn emit_int_expr_into(&mut self, e: &Expr, dst: Reg) -> Result<(), String> {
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

    /// Apply `dst = dst <op> k` in place. Constants that fit in an immediate
    /// use one instruction; signed division/remainder use the shorter
    /// power-of-two sequence with truncation toward zero.
    fn apply_int_imm_into(&mut self, dst: Reg, op: BinOp, k: i64) {
        let fits32 = k >= i32::MIN as i64 && k <= i32::MAX as i64;
        match op {
            BinOp::Add => {
                if fits32 {
                    self.c.asm.add_ri(dst, k);
                } else {
                    self.c.asm.mov_ri(Reg::R10, k);
                    self.c.asm.add_rr(dst, Reg::R10);
                }
                self.emit_overflow_check();
            }
            BinOp::Sub => {
                if fits32 {
                    self.c.asm.sub_ri(dst, k);
                } else {
                    self.c.asm.mov_ri(Reg::R10, k);
                    self.c.asm.sub_rr(dst, Reg::R10);
                }
                self.emit_overflow_check();
            }
            BinOp::Mul => {
                if fits32 {
                    self.c.asm.imul_ri(dst, k as i32);
                } else {
                    self.c.asm.mov_ri(Reg::R10, k);
                    self.c.asm.imul_rr(dst, Reg::R10);
                }
                self.emit_overflow_check();
            }
            BinOp::BitAnd => {
                if fits32 {
                    self.c.asm.and_ri(dst, k);
                } else {
                    self.c.asm.mov_ri(Reg::R10, k);
                    self.c.asm.and_rr(dst, Reg::R10);
                }
            }
            BinOp::BitOr => {
                if fits32 {
                    self.c.asm.or_ri(dst, k);
                } else {
                    self.c.asm.mov_ri(Reg::R10, k);
                    self.c.asm.or_rr(dst, Reg::R10);
                }
            }
            BinOp::BitXor => {
                if fits32 {
                    self.c.asm.xor_ri(dst, k);
                } else {
                    self.c.asm.mov_ri(Reg::R10, k);
                    self.c.asm.xor_rr(dst, Reg::R10);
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
                        if op == BinOp::Div {
                            // q = (x + ((unsigned)x >> 63)) >> s
                            self.c.asm.mov_rr(Reg::R11, dst);
                            self.c.asm.shr_ri(Reg::R11, 63);
                            self.c.asm.add_rr(dst, Reg::R11);
                            self.c.asm.sar_ri(dst, s);
                        } else {
                            // r = x - (((x + sign) >> s) << s)
                            self.c.asm.mov_rr(Reg::Rax, dst);
                            self.c.asm.mov_rr(Reg::R11, dst);
                            self.c.asm.shr_ri(Reg::R11, 63);
                            self.c.asm.add_rr(Reg::R11, Reg::Rax);
                            self.c.asm.sar_ri(Reg::R11, s);
                            self.c.asm.shl_ri(Reg::R11, s);
                            self.c.asm.sub_rr(Reg::Rax, Reg::R11);
                            self.c.asm.mov_rr(dst, Reg::Rax);
                        }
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
                    self.c.asm.sub_rr(Reg::Rdx, Reg::R11); // q = high - sign
                    if op == BinOp::Div {
                        self.c.asm.mov_rr(dst, Reg::Rdx);
                    } else {
                        // r = x - q * k
                        self.c.asm.mov_rr(Reg::Rax, Reg::Rdx);
                        self.c.asm.imul_ri(Reg::Rax, k as i32);
                        self.c.asm.sub_rr(Reg::R10, Reg::Rax);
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

    fn compile_assign(
        &mut self,
        name: &str,
        op: AssignOp,
        value: &Expr,
        span: Span,
    ) -> Result<(), String> {
        let var = self.lookup(name).ok_or_else(|| {
            self.c.err(span, &format!("cannot assign to a constant: {}", name))
        })?;
        if var.ty.is_array() {
            return Err(self
                .c
                .err(span, "a whole array cannot be reassigned; assign an index"));
        }
        if !var.mutable {
            return Err(self.c.err(
                span,
                &format!(
                    "variable {} is 'constant'; declare it with 'variable' to change it",
                    name
                ),
            ));
        }
        if op == AssignOp::Set {
            let t = self.compile_expr(value)?;
            let t = self.coerce_int_to_real(t, &var.ty);
            self.expect_type(&t, &var.ty, value.span(), "assignment")?;
            if var.ty == Type::Real {
                self.store_real_var(&var, 0);
                return Ok(());
            }
            self.store_var(&var, Reg::Rax);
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
            let t = self.compile_expr(value)?;
            if t == Type::Int {
                self.c.asm.cvtsi2sd(0, Reg::Rax);
            } else if t != Type::Real {
                return Err(self.c.err(
                    value.span(),
                    "the right-hand side must be 'integer' or 'real'",
                ));
            }
            // lhs into xmm1
            self.load_real_var(&var, 1);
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
        let t = self.compile_expr(value)?;
        if t != Type::Int {
            return Err(self
                .c
                .err(value.span(), "the right-hand side must be 'integer'"));
        }
        self.c.asm.mov_rr(Reg::R8, Reg::Rax);
        self.load_var(&var, Reg::Rcx);
        self.emit_arith(op, span)?;
        self.store_var(&var, Reg::Rax);
        Ok(())
    }

    fn compile_index_assign(
        &mut self,
        name: &str,
        index: &Expr,
        op: AssignOp,
        value: &Expr,
        span: Span,
    ) -> Result<(), String> {
        let var = self.lookup(name).ok_or_else(|| {
            self.c.err(
                span,
                &format!("cannot assign to a constant: {} is read-only", name),
            )
        })?;
        let (len, elem) = match var.ty {
            Type::Array(n) => (n, 1),
            Type::IntArray(n) => (n, 8),
            _ => return Err(self.c.err(span, &format!("{} is not an array", name))),
        };
        if !var.mutable {
            return Err(self.c.err(
                span,
                &format!(
                    "array {} is not mutable; declare the variable with 'variable'",
                    name
                ),
            ));
        }
        // Indexing a [u8; N] yields a byte, so an element assignment also has
        // to leave the "bytes written" count in RAX when used as an expression.
        self.normalize_assigned(op)?;
        if op == AssignOp::Set {
            let t = self.compile_expr(value)?;
            if t != Type::Int {
                return Err(self
                    .c
                    .err(value.span(), "the assigned value must be 'integer'"));
            }
            self.push_rax(span)?;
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
            self.pop_reg(Reg::R8, span)?;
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
    fn normalize_assigned(&mut self, op: AssignOp) -> Result<(), String> {
        self.c
            .asm
            .mov_ri(Reg::Rax, if op == AssignOp::Set { 0 } else { 1 });
        Ok(())
    }

    fn bounds_check(&mut self, len: usize) {
        let ok = self.c.next_label("bounds_ok");
        self.c.asm.cmp_ri(Reg::Rcx, len as i64);
        self.c.asm.jcc(Cond::B, &ok);
        self.emit_trap(TrapKind::Bounds);
        self.c.asm.label(&ok);
    }

    /// Bounds check for `text[i]`: RCX holds the index and RDX the text
    /// pointer (both preserved). Indexes are unsigned-compared against the
    /// text length, so a negative index also traps (exit code 70).
    fn text_bounds_check(&mut self) {
        self.c.used.insert(Builtin::StrLen);
        let ok = self.c.next_label("tbounds_ok");
        self.c.asm.mov_rr(Reg::R11, Reg::Rcx); // index
        self.c.asm.mov_rr(Reg::R10, Reg::Rdx); // text
        self.c.asm.mov_rr(Reg::Rcx, Reg::Rdx);
        self.call_label(&Builtin::StrLen.label());
        self.c.asm.cmp_rr(Reg::R11, Reg::Rax);
        self.c.asm.jcc(Cond::B, &ok);
        self.emit_trap(TrapKind::Bounds);
        self.c.asm.label(&ok);
        self.c.asm.mov_rr(Reg::Rcx, Reg::R11);
        self.c.asm.mov_rr(Reg::Rdx, Reg::R10);
    }

    /// Allow `integer` where a `real` is expected: convert the value in RAX
    /// to a double in XMM0. Returns the (possibly converted) actual type.
    fn coerce_int_to_real(&mut self, actual: Type, expected: &Type) -> Type {
        if actual == Type::Int && *expected == Type::Real {
            self.c.asm.cvtsi2sd(0, Reg::Rax);
            Type::Real
        } else {
            actual
        }
    }

    fn expect_type(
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
    /// Read a top-level constant as an expression. Scalars are folded to an
    /// immediate; text becomes a pointer to an interned literal; an integer
    /// array becomes the address of its read-only data.
    /// Load a top-level constant into `dst`, for the register-oriented paths
    /// that cannot simply fall through to `compile_const_value`.
    fn load_const_into(&mut self, name: &str, span: Span, dst: Reg) -> Result<(), String> {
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

    fn compile_const_value(&mut self, name: &str, span: Span) -> Result<Type, String> {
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

    fn compile_expr(&mut self, expr: &Expr) -> Result<Type, String> {
        match expr {
            Expr::Assign {
                name,
                op,
                value,
                span,
            } => {
                self.compile_assign(name, *op, value, *span)?;
                self.normalize_assigned(*op)?;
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
                    return self.compile_const_value(name, *span);
                };
                if var.ty.is_array() {
                    let ty = var.ty.clone();
                    self.array_base(&var, Reg::Rax);
                    Ok(ty)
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
                let mut acc = self.compile_expr(first)?;
                for part in it {
                    if acc != Type::Str {
                        return Err(self.c.err(
                            first.span(),
                            "only 'text' can be interpolated in a multiline string",
                        ));
                    }
                    self.push_rax(*span)?;
                    let t = self.compile_expr(part)?;
                    if t != Type::Str {
                        return Err(self.c.err(
                            part.span(),
                            "only 'text' can be interpolated in a multiline string",
                        ));
                    }
                    self.c.asm.mov_rr(Reg::Rdx, Reg::Rax);
                    self.pop_reg(Reg::Rcx, *span)?;
                    self.c.used.insert(Builtin::Concat);
                    self.c.traps.insert(TrapKind::Arena);
                    self.call_label(&Builtin::Concat.label());
                    acc = Type::Str;
                }
                Ok(acc)
            }
            Expr::ArrayLit(_, span) | Expr::ArrayRepeat(_, _, span) => Err(self.c.err(
                *span,
                "an array literal can only initialize a local variable",
            )),
            Expr::Unary { op, expr, span } => self.compile_unary(*op, expr, *span),
            Expr::Binary { op, lhs, rhs, span } => self.compile_binary(*op, lhs, rhs, *span),
            Expr::Call { name, args, span } => self.compile_call(name, args, *span),
            Expr::Index { name, index, span } => {
                let var = match self.lookup(name) {
                    Some(v) => v,
                    None => match self.const_array_var(name) {
                        Some(v) => v,
                        None => {
                            return Err(
                                self.c.err(*span, &format!("undeclared variable: {}", name))
                            )
                        }
                    },
                };
                let (len, elem) = match var.ty {
                    Type::Array(n) => (n, 1),
                    Type::IntArray(n) => (n, 8),
                    Type::Str => {
                        // s[i] is the i-th byte of the text as an integer
                        // (bounds-checked at run time).
                        let t = self.compile_expr(index)?;
                        if t != Type::Int {
                            return Err(self.c.err(index.span(), "the index must be 'integer'"));
                        }
                        self.c.asm.mov_rr(Reg::Rcx, Reg::Rax);
                        self.load_var(&var, Reg::Rdx);
                        self.text_bounds_check();
                        self.c
                            .asm
                            .movzx_rm8(Reg::Rax, Mem::index(Reg::Rdx, Reg::Rcx, 1, 0));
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
                // --triton: when the index is `loop_counter % k` with k == len
                // and the counter is provably non-negative, the remainder is in
                // [0, len) by construction, so the bounds check is redundant.
                // Keep bounds checks even under --triton; overflow makes
                // remainder/non-negativity proofs unsafe.
                let triton_skip = false;
                if !in_range && !triton_skip {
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

    fn compile_unary(&mut self, op: UnOp, expr: &Expr, span: Span) -> Result<Type, String> {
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
    fn resolve_fold<'c>(&'c self, name: &'c str, depth: usize) -> Option<&'c str> {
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
    fn fold_name<'c>(&'c self, name: &'c str) -> &'c str {
        self.resolve_fold(name, 0).unwrap_or(name)
    }

    fn fold_int(&self, name: &str) -> Option<i64> {
        let folded = self.resolve_fold(name, 0)?;
        self.literal_lets.get(folded).copied()
    }

    /// Tipo estatico de una expresion sin efectos; None si no es plegable.
    fn static_ty(&self, e: &Expr) -> Option<Type> {
        match e {
            Expr::Int(..) => Some(Type::Int),
            Expr::Real(..) => Some(Type::Real),
            Expr::Bool(..) => Some(Type::Bool),
            Expr::Str(..) => Some(Type::Str),
            Expr::Interp(..) => Some(Type::Str),
            Expr::Var(name, _) => self
                .lookup(self.fold_name(name))
                .map(|v| v.ty.clone())
                .filter(|t| !t.is_array()),
            Expr::Unary {
                op: UnOp::Neg,
                expr,
                ..
            } => {
                if self.static_ty(expr) == Some(Type::Real) {
                    Some(Type::Real)
                } else if self.static_ty(expr) == Some(Type::Int) {
                    Some(Type::Int)
                } else {
                    None
                }
            }
            Expr::Unary {
                op: UnOp::Not,
                expr,
                ..
            } => (self.static_ty(expr) == Some(Type::Bool)).then_some(Type::Bool),
            Expr::Index { name, .. } => self.lookup(name).and_then(|v| {
                if v.ty.is_array() {
                    Some(Type::Int)
                } else {
                    None
                }
            }),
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
                        } else {
                            None
                        }
                    }
                    BinOp::Rem
                    | BinOp::BitAnd
                    | BinOp::BitOr
                    | BinOp::BitXor
                    | BinOp::Shl
                    | BinOp::Shr => (a == Type::Int && b == Type::Int).then_some(Type::Int),
                    BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                        if (a == Type::Real && b == Type::Real)
                            || (a == Type::Int && b == Type::Int)
                        {
                            Some(Type::Bool)
                        } else {
                            None
                        }
                    }
                    BinOp::Eq | BinOp::NotEq => (a == b
                        && matches!(a, Type::Int | Type::Bool | Type::Real))
                    .then_some(Type::Bool),
                    BinOp::And | BinOp::Or => {
                        (a == Type::Bool && b == Type::Bool).then_some(Type::Bool)
                    }
                }
            }
            _ => None,
        }
    }

    /// Coste de evaluar una expresion sin efectos: 0 = constante, 1 = una
    /// instruccion (literal, variable o comparacion de un literal), 2 = resto.
    fn expr_cost(&self, e: &Expr) -> u8 {
        match e {
            Expr::Int(..) | Expr::Real(..) | Expr::Bool(..) => 0,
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
            | Expr::Unary { .. } => 2,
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
    fn const_int_checked(&self, e: &Expr) -> Option<i64> {
        self.const_int(e, 0)
    }

    fn const_int(&self, e: &Expr, depth: usize) -> Option<i64> {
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
            | Expr::IndexAssign { .. } => None,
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
    fn imm_operand(&self, e: &Expr) -> Option<i64> {
        match e {
            Expr::Int(v, _) if *v >= i32::MIN as i64 && *v <= i32::MAX as i64 => Some(*v),
            Expr::Bool(b, _) => Some(*b as i64),
            _ => None,
        }
    }

    /// Compile `e` into XMM0 as an f64, converting integers automatically.
    fn compile_real_operand(&mut self, e: &Expr) -> Result<(), String> {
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

    fn compile_real_binary(
        &mut self,
        op: BinOp,
        lhs: &Expr,
        rhs: &Expr,
        span: Span,
    ) -> Result<Type, String> {
        self.compile_real_operand(lhs)?;
        // Save the lhs across the rhs evaluation.
        self.c.asm.sub_rsp(8);
        self.c.asm.movsd_mem_xmm(Mem::base(Reg::Rsp, 0), 0);
        self.compile_real_operand(rhs)?;
        self.c.asm.movsd_xmm_xmm(1, 0); // xmm1 = rhs
        self.c.asm.movsd_xmm_mem(0, Mem::base(Reg::Rsp, 0)); // xmm0 = lhs
        self.c.asm.add_rsp(8);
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

    fn compile_binary(
        &mut self,
        op: BinOp,
        lhs: &Expr,
        rhs: &Expr,
        span: Span,
    ) -> Result<Type, String> {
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
            // general path uses ÃƒÆ’Ã‚Â¢ÃƒÂ¢Ã¢â‚¬Å¡Ã‚Â¬ÃƒÂ¢Ã¢â€šÂ¬Ã‚Â but with zero stack traffic. Types are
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
                            self.c.asm.cmp_ri(Reg::Rcx, k);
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
            Some(inv) if !text_add && self.expr_cost(rhs) < self.expr_cost(lhs) => (inv, rhs, lhs),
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
                    self.c.asm.cmp_ri(Reg::Rcx, k);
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
                    self.c.asm.cmp_ri(Reg::Rcx, k);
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
    fn expr_pure_regs(&self, e: &Expr) -> bool {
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

    fn try_compile_binary_regs(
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
        let emit_cmp_ri = |asm: &mut Asm, reg: Reg, k: i64| {
            if (-128..=127).contains(&k) {
                asm.cmp_ri8(reg, k);
            } else if k >= i32::MIN as i64 && k <= i32::MAX as i64 {
                asm.cmp_ri(reg, k);
            } else {
                asm.mov_ri(Reg::R9, k);
                asm.cmp_rr(reg, Reg::R9);
            }
        };
        if is_cmp || is_eq {
            match (&lhs_o, &rhs_o) {
                (Opnd::Imm(k), Opnd::Var(r)) => {
                    // k op r  <=>  r inv-op k
                    emit_cmp_ri(&mut self.c.asm, *r, *k);
                    self.c.asm.setcc_al(inv);
                }
                (Opnd::Var(r), Opnd::Imm(k)) => {
                    emit_cmp_ri(&mut self.c.asm, *r, *k);
                    self.c.asm.setcc_al(cond);
                }
                (Opnd::Var(a), Opnd::Var(b)) => {
                    self.c.asm.cmp_rr(*a, *b);
                    self.c.asm.setcc_al(cond);
                }
                (Opnd::Imm(k1), Opnd::Imm(k2)) => {
                    self.c.asm.mov_ri(Reg::Rax, *k1);
                    emit_cmp_ri(&mut self.c.asm, Reg::Rax, *k2);
                    self.c.asm.setcc_al(cond);
                }
                (Opnd::Expr(e), Opnd::Imm(k)) => {
                    let screen = self.eval_tree_reg(e, 0)?;
                    emit_cmp_ri(&mut self.c.asm, screen, *k);
                    self.c.asm.setcc_al(cond);
                }
                (Opnd::Imm(k), Opnd::Expr(e)) => {
                    let screen = self.eval_tree_reg(e, 0)?;
                    emit_cmp_ri(&mut self.c.asm, screen, *k);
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
                    // Evaluate the second side into a fresh scratch register
                    // so the first result is not clobbered by its arithmetic.
                    let ra = self.eval_tree_reg(a, 0)?;
                    let rb = self.eval_tree_reg(b, 1)?;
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
                let ra = self.eval_tree_reg(a, 0)?;
                let rb = self.eval_tree_reg(b, 1)?;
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
    fn eval_tree_reg(&mut self, e: &Expr, slot: usize) -> Result<Reg, String> {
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
                    UnOp::Neg => self.c.asm.neg_r(r),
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
    fn apply_int_reg_into(&mut self, dst: Reg, op: BinOp, src: Reg) {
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
    fn emit_arith_imm(&mut self, op: AssignOp, k: i64, span: Span) -> Result<(), String> {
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
                                                        // q = (x + ((x >> 63) >>> (64 - s))) >> s  (redondeo hacia cero)
                    self.c.asm.mov_rr(Reg::Rax, Reg::Rcx);
                    self.c.asm.mov_rr(Reg::R11, Reg::Rcx);
                    self.c.asm.sar_ri(Reg::R11, 63);
                    self.c.asm.shr_ri(Reg::R11, 64 - s);
                    self.c.asm.add_rr(Reg::Rax, Reg::R11);
                    self.c.asm.sar_ri(Reg::Rax, s);
                    if op == AssignOp::Rem {
                        // x - q * 2^s
                        self.c.asm.mov_rr(Reg::R11, Reg::Rax);
                        self.c.asm.shl_ri(Reg::R11, s);
                        self.c.asm.sub_rr(Reg::Rcx, Reg::R11);
                        self.c.asm.mov_rr(Reg::Rax, Reg::Rcx);
                    }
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
                    self.c.asm.sub_rr(Reg::Rdx, Reg::R11); // q = high - sign
                    if op == AssignOp::Div {
                        self.c.asm.mov_rr(Reg::Rax, Reg::Rdx);
                    } else {
                        // r = x - q * k
                        self.c.asm.mov_rr(Reg::R10, Reg::Rdx);
                        self.c.asm.imul_ri(Reg::R10, k as i32);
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

    fn emit_arith(&mut self, op: AssignOp, span: Span) -> Result<(), String> {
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

    fn compile_print(&mut self, name: &str, args: &[Expr], span: Span) -> Result<Type, String> {
        let (newline, err) = match name {
            "print" => (false, false),
            "println" => (true, false),
            "eprint" => (false, true),
            "eprintln" => (true, true),
            _ => unreachable!(),
        };
        if args.is_empty() {
            return Err(self
                .c
                .err(span, "print/println expects at least 1 argument"));
        }
        if args.len() > 4 {
            return Err(self
                .c
                .err(span, "print/println accepts at most 4 arguments"));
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
                Type::Int => {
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
                Type::Array(_) | Type::IntArray(_) => {
                    return Err(self.c.err(
                        arg.span(),
                        "print/println expects integer, boolean or text; index the array or use 'len'/'to_text'",
                    ));
                }
                Type::Void => unreachable!(),
            }
        }
        Ok(Type::Void)
    }

    fn compile_call(&mut self, name: &str, args: &[Expr], span: Span) -> Result<Type, String> {
        if matches!(name, "print" | "println" | "eprint" | "eprintln") {
            return self.compile_print(name, args, span);
        }
        if let Some(b) = Builtin::from_name(name) {
            if !b.available(self.c.target) {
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
                        "{} expects {} arguments, got {}",
                        name,
                        spec.params.len(),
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
                    return Err(self.c.err(
                        a.span(),
                        &format!("argument {} of {} has an incompatible type", i + 1, name),
                    ));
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
                    self.require_mut_array(&args[0], "read_line/read_password")?
                }
                Builtin::BytesToStr => self.require_mut_array(&args[0], "bytes_to_text")?,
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
            self.c.used.insert(b);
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
                    "{} expects {} arguments, got {}",
                    name,
                    sig.params.len(),
                    args.len()
                ),
            ));
        }
        for (i, a) in args.iter().enumerate() {
            let wants_out = sig.mut_params[i] && !sig.params[i].is_array();
            if wants_out {
                self.compile_out_arg(a, &sig.params[i], i)?;
                self.push_rax(a.span())?;
                continue;
            }
            let t = self.compile_expr(a)?;
            let t = self.coerce_int_to_real(t, &sig.params[i]);
            if t != sig.params[i] {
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
                self.require_mut_array(a, "passing an array to a function")?;
            }
            if t == Type::Real {
                self.c.asm.movq_r_xmm(Reg::Rax, 0);
            }
            self.push_rax(a.span())?;
        }
        let regs = [Reg::Rcx, Reg::Rdx, Reg::R8, Reg::R9];
        for i in (0..args.len()).rev() {
            self.pop_reg(regs[i], span)?;
        }
        self.call_label(&sig.label);
        // A `mut` scalar parameter is written through the address we passed,
        // but a pinned variable keeps its value only in its register, so the
        // register would still hold the pre-call value. Reload it from its
        // slot, which is where the callee wrote.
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
        Ok(sig.ret.clone())
    }

    /// Make a variable's stack slot the authoritative copy of its value.
    ///
    /// A local declared from a literal is folded: the value is never stored
    /// and readers substitute the constant. A pinned variable keeps its value
    /// only in a register. Either way the slot may be stale or untouched, and
    /// a `mut` argument hands that slot's address to the callee, so the live
    /// value is written back and the folding entries are dropped.
    fn materialize_for_out(&mut self, name: &str, var: &VarInfo) {
        self.literal_lets.remove(name);
        self.alias_lets.remove(name);
        self.nonneg_vars.remove(name);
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
    fn compile_out_arg(&mut self, a: &Expr, want: &Type, i: usize) -> Result<(), String> {
        let check = |t: Type, span: Span| -> Result<(), String> {
            if t != *want {
                return Err(self.c.err(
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
                let var = self.lookup(name).ok_or_else(|| {
                    if self.const_ty(name).is_some() {
                        self.c.err(
                            *span,
                            &format!("cannot write back to the constant '{name}'"),
                        )
                    } else {
                        self.c.err(*span, &format!("undeclared variable: {name}"))
                    }
                })?;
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
                    .lookup(name)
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
                        &format!("{name} is not mutable; declare the array with a variable type"),
                    ));
                }
                self.compile_expr(index)?;
                self.bounds_check(match var.ty {
                    Type::IntArray(n) | Type::Array(n) => n,
                    Type::Void | Type::Int | Type::Real | Type::Bool | Type::Str => unreachable!(),
                });
                self.c.asm.mov_rr(Reg::Rcx, Reg::Rax);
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

    fn require_mut_array(&self, arg: &Expr, what: &str) -> Result<(), String> {
        let name = match arg {
            Expr::Var(n, _) => n,
            _ => return Err(self.c.err(arg.span(), "an array variable is required")),
        };
        let var = self
            .lookup(name)
            .ok_or_else(|| self.c.err(arg.span(), "undeclared variable"))?;
        if !var.ty.is_array() {
            return Err(self.c.err(arg.span(), "an array is required"));
        }
        if !var.mutable {
            return Err(self
                .c
                .err(arg.span(), &format!("{} requires a mutable array", what)));
        }
        Ok(())
    }
}

fn assign_to_bin(op: AssignOp) -> Option<BinOp> {
    Some(match op {
        AssignOp::Set => return None,
        AssignOp::Add => BinOp::Add,
        AssignOp::Sub => BinOp::Sub,
        AssignOp::Mul => BinOp::Mul,
        AssignOp::Div => BinOp::Div,
        AssignOp::Rem => BinOp::Rem,
        AssignOp::BitAnd => BinOp::BitAnd,
        AssignOp::BitOr => BinOp::BitOr,
        AssignOp::BitXor => BinOp::BitXor,
        AssignOp::Shl => BinOp::Shl,
        AssignOp::Shr => BinOp::Shr,
    })
}

fn bin_to_assign(op: BinOp) -> Option<AssignOp> {
    Some(match op {
        BinOp::Add => AssignOp::Add,
        BinOp::Sub => AssignOp::Sub,
        BinOp::Mul => AssignOp::Mul,
        BinOp::Div => AssignOp::Div,
        BinOp::Rem => AssignOp::Rem,
        BinOp::BitAnd => AssignOp::BitAnd,
        BinOp::BitOr => AssignOp::BitOr,
        BinOp::BitXor => AssignOp::BitXor,
        BinOp::Shl => AssignOp::Shl,
        BinOp::Shr => AssignOp::Shr,
        _ => return None,
    })
}

fn builtin_param_ok(actual: &Type, expected: ParamTy) -> bool {
    match expected {
        ParamTy::Int => *actual == Type::Int,
        ParamTy::Bool => *actual == Type::Bool,
        ParamTy::Str => *actual == Type::Str,
        ParamTy::Bytes => matches!(actual, Type::Array(_)),
    }
}

fn array_shape(expr: &Expr) -> Option<usize> {
    match expr {
        Expr::ArrayLit(elems, _) => Some(elems.len()),
        Expr::ArrayRepeat(_, n, _) => Some(*n),
        _ => None,
    }
}

fn align_up(v: usize, a: usize) -> usize {
    if a == 0 {
        v
    } else {
        (v + a - 1) & !(a - 1)
    }
}

fn block_guarantees_return(block: &Block) -> bool {
    block.statements.iter().any(stmt_guarantees_return)
}

fn stmt_guarantees_return(stmt: &Stmt) -> bool {
    match stmt {
        Stmt::Return { .. } => true,
        Stmt::If {
            then_block,
            else_block: Some(eb),
            ..
        } => block_guarantees_return(then_block) && block_guarantees_return(eb),
        Stmt::Match {
            arms,
            else_block: Some(eb),
            ..
        } => {
            !arms.is_empty()
                && arms.iter().all(|a| block_guarantees_return(&a.body))
                && block_guarantees_return(eb)
        }
        _ => false,
    }
}
#[cfg(test)]
mod codegen_unit_tests {
    use super::*;
    use crate::asm::Reg;

    fn dump(src: &str, reg: Reg) -> Vec<u8> {
        let tokens = crate::lexer::lex(src).unwrap();
        let program = crate::parser::parse(tokens, src).unwrap();
        let mut c = Compiler {
            source: src,
            target: Target::WinX64,
            asm: Asm::new(),
            data: crate::pe::DataSection::new(),
            funcs: HashMap::new(),
            consts: HashMap::new(),
            const_arrays: HashMap::new(),
            strings: HashMap::new(),
            string_count: 0,
            label_count: 0,
            used: BTreeSet::new(),
            traps: BTreeSet::new(),
            has_expr_temps: false,
            triton: false,
            warnings: Vec::new(),
        };
        let f = &program.functions[0];
        let sig = FnSig {
            params: vec![],
            mut_params: vec![],
            ret: Type::Void,
            label: "__fn_0".to_string(),
            span: f.span,
        };
        let mut fc = FnCompiler {
            c: &mut c,
            sig,
            scopes: Vec::new(),
            stack_used: 0,
            epilogue: "ret".to_string(),
            loops: Vec::new(),
            nonneg_vars: std::collections::HashSet::new(),
            depth: 0,
            is_main: false,
            literal_lets: HashMap::new(),
            alias_lets: HashMap::new(),
            cache_saves: Vec::new(),
            reg_vars: Vec::new(),
            pin_temps: true,
        };
        fc.bind_params(&f.params).unwrap();
        fc.push_scope();
        fc.compile_stmt(&f.body.statements[0]).unwrap();
        fc.c.asm.code.clear();
        let body = match &f.body.statements[1] {
            Stmt::Assign { value, .. } => value.clone(),
            _ => panic!("not an assign"),
        };
        let _ = &body;
        fc.emit_int_expr_into(&body, reg).unwrap();
        fc.c.asm.code.clone()
    }

    #[test]
    fn emit_arith_seq() {
        let src = "fn main()\n    integer i = 5\n    i = i % 3\nend\n";
        let bytes = dump(src, Reg::Rbx);
        // Expected: mov rax, rbx; mov r10d, 3; cqo; idiv r10; mov rbx, rdx
        let expected: Vec<u8> = vec![
            0x48, 0x89, 0xD8, // mov rax, rbx
            0x41, 0xBA, 0x03, 0x00, 0x00, 0x00, // mov r10d, 3
            0x48, 0x99, // cqo
            0x49, 0xF7, 0xFA, // idiv r10
            0x48, 0x89, 0xD3, // mov rbx, rdx
        ];
        assert_eq!(bytes, expected);
    }
}
