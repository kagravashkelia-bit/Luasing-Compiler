use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::asm::{Asm, Cond, Mem, Reg};
use crate::ast::*;
use crate::diag::{format_error, format_message_without_source, Span};
use crate::elf;
use crate::pe::{self, DataSection};
use crate::runtime::{self, Builtin, ParamTy, TrapKind};
use crate::Target;
const MAX_FRAME: usize = 1024 * 1024;

/// Compare `reg` with a user constant, using the shortest encoding and
/// falling back to a register when the constant does not fit in imm32.
pub(crate) fn emit_cmp_imm(asm: &mut Asm, reg: Reg, k: i64) {
    if (-128..=127).contains(&k) {
        asm.cmp_ri8(reg, k);
    } else if k >= i32::MIN as i64 && k <= i32::MAX as i64 {
        asm.cmp_ri(reg, k);
    } else {
        asm.mov_ri(Reg::R9, k);
        asm.cmp_rr(reg, Reg::R9);
    }
}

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
                    let is_array = ty
                        .as_ref()
                        .is_some_and(|t| t.is_array() || matches!(t, Type::Struct(_, _)))
                        || array_shape(value).is_some();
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
                Stmt::Unsafe { body, .. } => count_block(body, n),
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
        .filter(|p| !p.ty.is_array() && !p.mutable && !matches!(p.ty, Type::Struct(_, _)))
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
/// `x / |d|` (truncating) for every i64 `x`. `None` for d = 0, +/-1 and
/// powers of two, which the shift sequence already handles exactly, and
/// when the magic multiplier does not fit in a positive i64 (the signed
/// `imul` sequence cannot use it; those divisors fall back to `idiv`).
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
            if m > i64::MAX as u128 {
                return None;
            }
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
    compile_inner(program, source, target, triton, false).map(|(image, _)| image)
}

/// Compile and also report the non-fatal diagnostics (deprecations), in
/// source order.
pub fn compile_with_warnings(
    program: Program,
    source: &str,
    target: Target,
    triton: bool,
) -> Result<(Vec<u8>, Vec<String>), String> {
    let (image, warnings) = compile_inner(program, source, target, triton, false)?;
    Ok((image, warnings.into_iter().collect()))
}

/// Compile to a relocatable object (`--emit-object`) instead of a
/// self-contained executable: no `main` is required, boundary declarations
/// are allowed and the output is an ELF64 `ET_REL` object for linux-x64.
pub fn compile_object(
    program: Program,
    source: &str,
    target: Target,
    triton: bool,
) -> Result<(Vec<u8>, Vec<String>), String> {
    if target == Target::UefiX64 {
        return Err(format_error(
            source,
            Span::new(0, 0),
            "--emit-object supports linux-x64 (ELF .o), win-x64 (COFF .obj) and baremetal-x64 (ELF .o), not uefi-x64",
        ));
    }
    compile_inner(program, source, target, triton, true)
}

fn compile_inner(
    program: Program,
    source: &str,
    target: Target,
    triton: bool,
    object: bool,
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
                "a function cannot return an array; return an 'integer' or use a 'mut' array parameter",
            ));
        }
        let sig = FnSig {
            name: f.name.clone(),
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
    let main_sig = if object {
        funcs.get("main").cloned()
    } else {
        Some(
            funcs
                .get("main")
                .cloned()
                .ok_or_else(|| format_message_without_source("missing 'task main'"))?,
        )
    };
    if let Some(main_sig) = &main_sig {
        if !main_sig.params.is_empty() {
            return Err(format_error(
                source,
                main_sig.span,
                "main cannot take parameters; use 'argc()' and 'arg(i)'",
            ));
        }
        if !matches!(main_sig.ret, Type::Int | Type::Void) {
            return Err(format_error(
                source,
                main_sig.span,
                "main must return 'integer' or 'nothing'",
            ));
        }
    }
    if let Some((_, hspan)) = &program.heap {
        if target != Target::BaremetalX64 {
            return Err(format_error(
                source,
                *hspan,
                "a `heap` declaration is only valid on baremetal-x64; hosted targets have a built-in heap",
            ));
        }
    }
    if target == Target::BaremetalX64 {
        if let Some(m) = funcs.get("main") {
            return Err(format_error(
                source,
                m.span,
                "'main' has no special meaning on baremetal-x64; export the kernel entry instead (for example: export task kernel_main(boot: pointer) -> nothing)",
            ));
        }
    }
    let mut records: HashMap<String, RecordDef> = HashMap::new();
    for r in program.records.iter() {
        records.insert(r.name.clone(), r.clone());
    }
    let mut foreigns: HashMap<String, ForeignItem> = HashMap::new();
    let mut foreign_imports: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut foreign_undef: Vec<String> = Vec::new();
    for f in program.foreigns.iter() {
        if target == Target::BaremetalX64 && f.dll.is_some() {
            return Err(format_error(
                source,
                f.span,
                "a foreign DLL import is not available on baremetal-x64: there is no dynamic loader; declare a plain foreign task so the linker resolves the symbol",
            ));
        }
        if object && f.dll.is_none() {
            // Object mode: an external symbol the system linker resolves.
            foreigns.insert(f.name.clone(), f.clone());
            foreign_undef.push(f.name.clone());
            continue;
        }
        if target == Target::WinX64
            && f.dll.is_some()
            && f.params.iter().any(|p| p.mutable)
        {
            return Err(format_error(
                source,
                f.span,
                "'mut' is not supported on foreign \"dll\" tasks; declare a pointer parameter instead",
            ));
        }
        if target == Target::LinuxX64 {
            if let Some(lib) = &f.dll {
                if object {
                    return Err(format_error(
                        source,
                        f.span,
                        &format!(
                            "linux-x64 object mode cannot embed the dynamic import \"{lib}\": declare a plain `foreign task` and link the object with `-l` or `-Wl` flags"
                        ),
                    ));
                }
                if !crate::parser::is_linux_shared_library(lib) {
                    return Err(format_error(
                        source,
                        f.span,
                        &format!(
                            "foreign \"{lib}\" is not a linux-x64 shared library: use a name ending in .so (for example \"libc.so.6\")"
                        ),
                    ));
                }
                // The name is copied verbatim into DT_NEEDED: a plain name
                // is searched in the loader's library paths, a name with
                // '/' is a path taken as written (relative to the working
                // directory, or $ORIGIN-relative). A backslash or control
                // character is never a path separator on Linux, so reject
                // it instead of emitting a DT_NEEDED that cannot resolve.
                if lib.contains('\\') || lib.chars().any(char::is_control) {
                    return Err(format_error(
                        source,
                        f.span,
                        &format!(
                            "foreign \"{}\" contains a backslash or control character, which is not a linux-x64 path separator: use '/' for a path (for example \"./libx.so\") or a plain library name (for example \"libc.so.6\")",
                            lib.escape_debug()
                        ),
                    ));
                }
                foreigns.insert(f.name.clone(), f.clone());
                foreign_imports
                    .entry(lib.clone())
                    .or_default()
                    .insert(f.name.clone());
                continue;
            }
            return Err(format_error(
                source,
                f.span,
                "`foreign task` without a library resolves through the system linker; it is only valid in object mode for linux-x64",
            ));
        }
        if target != Target::WinX64 {
            return Err(format_error(
                source,
                f.span,
                "foreign library imports are only available on win-x64 (DLL) and linux-x64 (.so); this target has no dynamic loader",
            ));
        }
        let Some(dll) = f.dll.as_ref() else {
            return Err(format_error(
                source,
                f.span,
                "`foreign task` without a DLL resolves through the system linker; it is only valid in object mode",
            ));
        };
        foreigns.insert(f.name.clone(), f.clone());
        foreign_imports
            .entry(dll.clone())
            .or_default()
            .insert(f.name.clone());
    }
    // Exported tasks: (public symbol name, internal label). In object mode
    // the public symbol is a SysV ABI wrapper; the internal label keeps its
    // internal calling convention.
    let mut exported: Vec<(String, String)> = Vec::new();
    for (i, f) in program.functions.iter().enumerate() {
        if f.exported {
            if object {
                exported.push((f.name.clone(), format!("__exp_{i}")));
            } else {
                exported.push((f.name.clone(), order[i].label.clone()));
            }
        }
    }
    let mut globals: HashMap<String, GlobalVar> = HashMap::new();
    let mut data = DataSection::new();
    for (i, g) in program.globals.iter().enumerate() {
        let size = g.ty.byte_size().unwrap_or(8).max(1);
        let label = format!("__g_{}_{}", i, g.name);
        data.add_bss(&label, size, 8)?;
        globals.insert(
            g.name.clone(),
            GlobalVar {
                ty: g.ty.clone(),
                label,
                init: g.init.clone(),
            },
        );
    }
    let mut line_starts = vec![0usize];
    for (i, b) in source.bytes().enumerate() {
        if b == b'\n' {
            line_starts.push(i + 1);
        }
    }
    let mut c = Compiler {
        source,
        line_starts,
        target,
        triton,
        asm: Asm::new(),
        data,
        funcs,
        consts,
        const_arrays: HashMap::new(),
        records,
        globals,
        foreigns,
        foreign_imports,
        strings: HashMap::new(),
        string_count: 0,
        label_count: 0,
        used: BTreeSet::new(),
        traps: BTreeSet::new(),
        warnings: Vec::new(),
        warnings_seen: HashSet::new(),
        extra_helpers: BTreeSet::new(),
        callback_thunks: Vec::new(),
        callback_count: 0,
        heap_enabled: program.heap.is_some(),
    };
    // Emit only the prelude helpers that are reachable from user code.
    // User functions are always compiled (and type-checked) as before.
    // Index functions by name once: scanning `program.functions` inside the
    // reachability walk made many-function inputs quadratic.
    let fn_index: HashMap<&str, usize> = program
        .functions
        .iter()
        .enumerate()
        .map(|(i, f)| (f.name.as_str(), i))
        .collect();
    let mut reachable: HashSet<String> = program
        .functions
        .iter()
        .filter(|f| !f.from_prelude)
        .map(|f| f.name.clone())
        .collect();
    let mut pending: Vec<String> = reachable.iter().cloned().collect();
    while let Some(name) = pending.pop() {
        if let Some(&idx) = fn_index.get(name.as_str()) {
            let mut calls = Vec::new();
            collect_calls_block(&program.functions[idx].body, &mut calls);
            for called in calls {
                if fn_index.contains_key(called.as_str()) && reachable.insert(called.clone()) {
                    pending.push(called);
                }
            }
        }
    }
    for (i, f) in program.functions.iter().enumerate() {
        if f.from_prelude && !reachable.contains(&f.name) {
            continue;
        }
        let sig = order[i].clone();
        let is_main = f.name == "main" && !object;
        compile_function(&mut c, f, &sig, is_main)?;
    }
    if object {
        if target == Target::BaremetalX64 {
            for (i, f) in program.functions.iter().enumerate() {
                if f.exported {
                    emit_export_wrapper(
                        &mut c,
                        &format!("__exp_{i}"),
                        &order[i].label,
                        &f.params,
                        &f.ret,
                        false,
                    )?;
                }
            }
        } else {
            emit_object_init_and_main(&mut c, &program, &order, target)?;
            exported.push(("luasing_init".to_string(), "__exp_init".to_string()));
            if let Some(m) = &main_sig {
                let _ = m;
                exported.push(("main".to_string(), "__exp_main".to_string()));
            }
        }
    }
    // In object mode a callback may be the first entry into this object, so
    // its trampoline auto-initialises like an exported wrapper. In direct
    // mode `main` has already initialised and there is no `__exp_init`.
    emit_callback_thunks(
        &mut c,
        target,
        object && matches!(target, Target::LinuxX64 | Target::WinX64),
    )?;
    if target == Target::BaremetalX64 {
        for b in &c.used {
            if c.heap_enabled
                && matches!(b.name(), "malloc" | "calloc" | "realloc" | "free")
            {
                continue;
            }
            if let Some(why) = crate::codegen::call::baremetal_builtin_reason(b.name()) {
                return Err(format_error(
                    source,
                    Span::new(0, 0),
                    &format!("the program needs `{}` {why}", b.name()),
                ));
            }
        }
    }
    let req = runtime::EmitRequest {
        target,
        used: c.used.clone(),
        traps: c.traps.clone(),
        main_label: if object {
            None
        } else {
            main_sig.as_ref().map(|m| m.label.clone())
        },
        main_void: main_sig
            .as_ref()
            .map(|m| matches!(m.ret, Type::Void))
            .unwrap_or(false),
        extra_helpers: c.extra_helpers.clone(),
        heap_size: program.heap.as_ref().map(|(sz, _)| *sz),
        trap_hook: target == Target::BaremetalX64
            && program.foreigns.iter().any(|f| f.name == "luasing_trap"),
    };
    let mut imports = runtime::emit(&mut c.asm, &mut c.data, &req)?;
    for (dll, funcs) in &c.foreign_imports {
        for func in funcs {
            imports
                .entry(dll.clone())
                .or_default()
                .insert(func.clone());
        }
    }
    if object {
        let object_bytes = if target == Target::LinuxX64 || target == Target::BaremetalX64 {
            let exported_data: Vec<(String, String, u64)> = program
                .heap
                .as_ref()
                .map(|(sz, _)| {
                    vec![(
                        "luasing_heap".to_string(),
                        "__rt_heap".to_string(),
                        *sz as u64,
                    )]
                })
                .unwrap_or_default();
            crate::elf_obj::build_object(
                c.asm,
                c.data,
                &exported,
                &foreign_undef,
                &exported_data,
            )?
        } else {
            // Map every IAT label the runtime/foreign code references to the
            // real import-library symbol (`__imp_<Func>`), which the Windows
            // linker resolves from kernel32.lib and friends.
            let mut iat_map: Vec<(String, String)> = Vec::new();
            for (dll, funcs) in &imports {
                for func in funcs {
                    iat_map.push((
                        crate::pe::iat_label(dll, func),
                        format!("__imp_{func}"),
                    ));
                }
            }
            crate::coff_obj::build_object(c.asm, c.data, &exported, &foreign_undef, &iat_map)?
        };
        return Ok((object_bytes, c.warnings));
    }
    let entry = c
        .asm
        .label_offset("__entry")
        .ok_or_else(|| "internal error: missing entry point".to_string())?;
    let image = match target {
        Target::LinuxX64 => {
            if imports.is_empty() {
                elf::build(c.asm, c.data, target.name(), entry)?
            } else {
                // Each imported function gets a GOT slot; the dynamic
                // relocations fill those slots before the entry point runs.
                let libraries: Vec<String> = imports.keys().cloned().collect();
                let mut dynamic_imports: Vec<(String, String)> = Vec::new();
                for (lib, funcs) in &imports {
                    let lib_base = lib.rsplit(['/', '\\']).next().unwrap_or(lib);
                    for func in funcs {
                        let got = crate::pe::iat_label(lib_base, func);
                        c.data.add_data(&got, &[0u8; 8], 8)?;
                        dynamic_imports.push((func.clone(), got));
                    }
                }
                elf::build_dynamic(
                    c.asm,
                    c.data,
                    target.name(),
                    entry,
                    &dynamic_imports,
                    &libraries,
                )?
            }
        }
        Target::WinX64 | Target::UefiX64 => pe::build(c.asm, c.data, imports, target, entry)?,
        Target::BaremetalX64 => unreachable!("baremetal-x64 is object mode only"),
    };
    Ok((image, c.warnings))
}

#[derive(Clone)]
struct FnSig {
    name: String,
    params: Vec<Type>,
    /// Parallel to `params`: a `mut` scalar is an out-parameter, and a `mut`
    /// array is written in place.
    mut_params: Vec<bool>,
    ret: Type,
    label: String,
    span: Span,
}

impl FnSig {
    /// The task-pointer type of this task, with the `mut` flag of every
    /// parameter folded into the parameter type.
    fn fn_ty(&self) -> Type {
        Type::Fn(
            self.params
                .iter()
                .cloned()
                .zip(self.mut_params.iter().copied())
                .collect(),
            Box::new(self.ret.clone()),
        )
    }
}

#[derive(Clone)]
struct GlobalVar {
    ty: Type,
    label: String,
    init: GlobalInit,
}

struct Compiler<'a> {
    source: &'a str,
    /// Byte offset of the start of each source line, for O(log n) `line_of`.
    line_starts: Vec<usize>,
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
    records: HashMap<String, RecordDef>,
    globals: HashMap<String, GlobalVar>,
    foreigns: HashMap<String, ForeignItem>,
    foreign_imports: BTreeMap<String, BTreeSet<String>>,
    strings: HashMap<String, String>,
    string_count: usize,
    label_count: usize,
    used: BTreeSet<Builtin>,
    traps: BTreeSet<TrapKind>,
    /// Non-fatal diagnostics (deprecations), distinct, in emission order.
    warnings: Vec<String>,
    /// Set of warnings already in `warnings`, so the once-per-(line, message)
    /// dedup is O(1) instead of a linear scan over the list.
    warnings_seen: HashSet<String>,
    /// Internal runtime helpers referenced directly by generated code
    /// (for example `__rt_text_index` or `__rt_f64_to_str`).
    extra_helpers: BTreeSet<String>,
    /// Callback trampolines (Z07): C-ABI thunks that translate platform ABI
    /// arguments into the internal convention and call a Luasing task.
    callback_thunks: Vec<CallbackThunk>,
    callback_count: usize,
    /// True when the baremetal program declared `heap <bytes>`.
    heap_enabled: bool,
}

/// One pending callback trampoline, emitted after every task is compiled so
/// no thunk code lands inside a function body.
#[derive(Clone)]
struct CallbackThunk {
    label: String,
    target: String,
    params: Vec<(Type, bool)>,
    ret: Type,
}

impl<'a> Compiler<'a> {
    fn err(&self, span: Span, message: &str) -> String {
        format_error(self.source, span, message)
    }

    /// 1-based line of a span in the source, for warnings and trap text.
    /// Included headers add synthetic `#line` markers, so map the expanded
    /// line back to the line the programmer wrote.
    fn line_of(&self, span: Span) -> usize {
        let pos = span.start.min(self.source.len());
        let physical = self.line_starts.partition_point(|&start| start <= pos);
        if self.source.contains("#line ") {
            if let Some((_, logical)) = crate::diag::logical_origin(
                self.source,
                self.line_starts
                    .get(physical.saturating_sub(1))
                    .copied()
                    .unwrap_or(0),
            ) {
                return logical;
            }
        }
        physical
    }

    /// Record a deprecation warning once per (line, message).
    ///
    /// The dedup goes through `warnings_seen` so a program with thousands of
    /// deprecated comparisons stays linear; the list keeps emission order and
    /// its length is the number of distinct warnings (the CLI prints at most
    /// `MAX_WARNINGS` of them and summarises the rest).
    fn warn_deprecated(&mut self, span: Span, message: &str) {
        let w = format!("line {}: {}", self.line_of(span), message);
        if self.warnings_seen.insert(w.clone()) {
            self.warnings.push(w);
        }
    }

    fn next_label(&mut self, prefix: &str) -> String {
        let n = self.label_count;
        self.label_count += 1;
        format!("__l_{}_{}", prefix, n)
    }

    /// Intern a per-site trap message that identifies the source line and
    /// function, so a runtime abort points back at the failing statement.
    fn trap_label(&mut self, kind: TrapKind, line: usize, func: &str) -> String {
        let n = self.label_count;
        self.label_count += 1;
        let label = format!("__trap_msg_{n}");
        let base = match kind {
            TrapKind::Bounds => "index out of range",
            TrapKind::Division => "invalid division",
            TrapKind::Shift => "invalid shift",
            TrapKind::Arena => "text memory exhausted",
            TrapKind::Overflow => "integer overflow",
            TrapKind::Stack => "call stack exhausted",
            TrapKind::NullPointer => "null pointer dereference",
            TrapKind::BadFree => "invalid heap pointer",
        };
        let msg = format!("error: {base} (line {line} in task {func})\n");
        let mut bytes = msg.into_bytes();
        bytes.push(0);
        // Adding read-only data cannot fail for a unique label; ignore a
        // theoretical duplicate that the counter makes impossible.
        let _ = self.data.add_rdata(&label, &bytes, 1);
        label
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

fn emit_global_field(
    c: &mut Compiler,
    label: &str,
    off: usize,
    ty: &Type,
    init: &GlobalInit,
) -> Result<(), String> {
    match (ty, init) {
        (Type::Int, GlobalInit::Integer(v)) => {
            c.asm.mov_ri(Reg::R11, *v);
            c.asm.lea(Reg::R10, Mem::rip(label));
            c.asm.mov_mr(Mem::base(Reg::R10, off as i32), Reg::R11);
        }
        (
            Type::I8 | Type::U8 | Type::I16 | Type::U16 | Type::I32 | Type::U32 | Type::I64
            | Type::U64,
            GlobalInit::Integer(v),
        ) => {
            c.asm.mov_ri(Reg::R11, *v);
            c.asm.lea(Reg::R10, Mem::rip(label));
            let mem = Mem::base(Reg::R10, off as i32);
            match ty {
                Type::I8 | Type::U8 => c.asm.mov_mr_byte(mem, Reg::R11),
                Type::I16 | Type::U16 => c.asm.mov_mem16_reg(mem, Reg::R11),
                Type::I32 | Type::U32 => c.asm.mov_mr32(mem, Reg::R11),
                _ => c.asm.mov_mr(mem, Reg::R11),
            }
        }
        (Type::Bool, GlobalInit::Boolean(b)) => {
            c.asm.lea(Reg::R10, Mem::rip(label));
            if *b {
                c.asm.mov_mem8_imm(Mem::base(Reg::R10, off as i32), 1);
            }
        }
        (Type::Real, GlobalInit::Real(v)) => {
            c.asm.mov_ri(Reg::R11, v.to_bits() as i64);
            c.asm.lea(Reg::R10, Mem::rip(label));
            c.asm.mov_mr(Mem::base(Reg::R10, off as i32), Reg::R11);
        }
        (Type::Str, GlobalInit::Text(t)) => {
            let slabel = c.intern(t)?;
            c.asm.lea(Reg::R11, Mem::rip(&slabel));
            c.asm.lea(Reg::R10, Mem::rip(label));
            c.asm.mov_mr(Mem::base(Reg::R10, off as i32), Reg::R11);
        }
        (Type::Ptr(_) | Type::Fn(_, _), GlobalInit::Null) => {}
        (Type::IntArray(_), GlobalInit::IntArray(items)) => {
            c.asm.lea(Reg::R10, Mem::rip(label));
            for (i, v) in items.iter().enumerate() {
                if *v != 0 {
                    c.asm.mov_ri(Reg::R11, *v);
                    c.asm
                        .mov_mr(Mem::base(Reg::R10, (off + i * 8) as i32), Reg::R11);
                }
            }
        }
        (Type::Array(_), GlobalInit::ByteArray(bytes)) => {
            c.asm.lea(Reg::R10, Mem::rip(label));
            for (i, v) in bytes.iter().enumerate() {
                if *v != 0 {
                    c.asm.mov_mem8_imm(Mem::base(Reg::R10, (off + i) as i32), *v);
                }
            }
        }
        (Type::Struct(rname, _), GlobalInit::Record { args, .. }) => {
            let def = c.records.get(rname).cloned();
            if let Some(def) = def {
                emit_global_record(c, label, off, &def, args)?;
            }
        }
        (Type::Struct(_, _), GlobalInit::ByteArray(_)) => {}
        (_, GlobalInit::Zero) => {}
        _ => {}
    }
    Ok(())
}

fn emit_global_record(
    c: &mut Compiler,
    label: &str,
    off: usize,
    def: &RecordDef,
    args: &[GlobalInit],
) -> Result<(), String> {
    let count = if def.is_union { 1 } else { def.fields.len() };
    for i in 0..count.min(args.len()) {
        let fd = &def.fields[i];
        emit_global_field(c, label, off + fd.offset, &fd.ty, &args[i])?;
    }
    Ok(())
}

/// Emit the one-time initialization of top-level mutable globals at the
/// start of `main`. All globals live in `.bss` (zero-initialized); this code
/// writes the literal initial values. Zero arrays and null pointers need no
/// stores.
fn emit_global_init(c: &mut Compiler) -> Result<(), String> {
    if c.globals.is_empty() {
        return Ok(());
    }
    c.data.ensure_bss("__ls_globals_ready", 1, 1)?;
    c.asm.movzx_rm8(Reg::R11, Mem::rip("__ls_globals_ready"));
    c.asm.test_rr(Reg::R11, Reg::R11);
    c.asm.jcc(Cond::Ne, "__ls_globals_done");
    let globals: Vec<GlobalVar> = c.globals.values().cloned().collect();
    let mut label_order: Vec<(String, GlobalVar)> = c
        .globals
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    label_order.sort_by(|a, b| a.1.label.cmp(&b.1.label));
    let _ = globals;
    for (_, g) in label_order {
        let label = g.label.clone();
        match (&g.ty, &g.init) {
            (Type::Int, GlobalInit::Integer(v)) => {
                c.asm.mov_ri(Reg::R11, *v);
                c.asm.mov_mr(Mem::rip(&label), Reg::R11);
            }
            (
                Type::I8 | Type::U8 | Type::I16 | Type::U16 | Type::I32 | Type::U32 | Type::I64
                | Type::U64,
                GlobalInit::Integer(v),
            ) => {
                c.asm.mov_ri(Reg::R11, *v);
                match &g.ty {
                    Type::I8 | Type::U8 => c.asm.mov_mr_byte(Mem::rip(&label), Reg::R11),
                    Type::I16 | Type::U16 => c.asm.mov_mem16_reg(Mem::rip(&label), Reg::R11),
                    Type::I32 | Type::U32 => c.asm.mov_mr32(Mem::rip(&label), Reg::R11),
                    _ => c.asm.mov_mr(Mem::rip(&label), Reg::R11),
                }
            }
            (Type::Bool, GlobalInit::Boolean(b)) => {
                c.asm.mov_mem8_imm(Mem::rip(&label), if *b { 1 } else { 0 });
            }
            (Type::Real, GlobalInit::Real(v)) => {
                c.asm.mov_ri(Reg::R11, v.to_bits() as i64);
                c.asm.mov_mr(Mem::rip(&label), Reg::R11);
            }
            (Type::Str, GlobalInit::Text(t)) => {
                let slabel = c.intern(t)?;
                c.asm.lea(Reg::R11, Mem::rip(&slabel));
                c.asm.mov_mr(Mem::rip(&label), Reg::R11);
            }
            (Type::Ptr(_) | Type::Fn(_, _), GlobalInit::Null) => {}
            (Type::IntArray(_), GlobalInit::IntArray(items)) => {
                if items.iter().any(|v| *v != 0) {
                    c.asm.lea(Reg::R11, Mem::rip(&label));
                    for (i, v) in items.iter().enumerate() {
                        c.asm.mov_ri(Reg::R10, *v);
                        c.asm.mov_mr(Mem::base(Reg::R11, (i * 8) as i32), Reg::R10);
                    }
                }
            }
            (Type::Array(_), GlobalInit::ByteArray(bytes)) => {
                if bytes.iter().any(|v| *v != 0) {
                    c.asm.lea(Reg::R11, Mem::rip(&label));
                    for (i, v) in bytes.iter().enumerate() {
                        c.asm.mov_mem8_imm(Mem::base(Reg::R11, i as i32), *v);
                    }
                }
            }
            (Type::Struct(_, _), GlobalInit::ByteArray(_)) => {}
        (_, GlobalInit::Zero) => {}
            (Type::Struct(rname, _), GlobalInit::Record { args, .. }) => {
                let def = c.records.get(rname).cloned();
                if let Some(def) = def {
                    emit_global_record(c, &label, 0, &def, args)?;
                }
            }
            _ => {}
        }
    }
    c.asm.mov_mem8_imm(Mem::rip("__ls_globals_ready"), 1);
    c.asm.label("__ls_globals_done");
    Ok(())
}

#[derive(Clone)]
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
        depth: 0,
        is_main,
        literal_lets: HashMap::new(),
        alias_lets: HashMap::new(),
        cache_saves: Vec::new(),
        reg_vars: Vec::new(),
        pin_temps: false,
        ret_ptr_offset: None,
        outgoing: 0,
        cur_span: Span::new(0, 0),
    }
}

/// Offset, from the base of the outgoing-argument area, of the slot holding
/// argument `i`. Arguments 0..3 are stored in the 32-byte shadow-space slots
/// and then loaded into RCX/RDX/R8/R9; arguments 4.. are stack arguments at
/// 32 + 8*(i-4), exactly where the Windows x64 ABI (and every Luasing callee)
/// reads them: the 5th argument is at [rsp+32] at the `call`.
fn arg_slot(i: usize) -> i32 {
    if i < 4 {
        8 * i as i32
    } else {
        32 + 8 * (i as i32 - 4)
    }
}

/// The four integer argument registers, in argument order.
const ARG_REGS: [Reg; 4] = [Reg::Rcx, Reg::Rdx, Reg::R8, Reg::R9];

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
    fc.bind_params(&f.params, pins)?;
    fc.compile_block(&f.body)?;
    // --triton can omit declarations in dead branches, so fewer variables may
    // claim a pinned register than the prologue reserved. Pad with the unused
    // tail of the reserved pool so the epilogue always restores the same set.
    while fc.reg_vars.len() < pins {
        fc.reg_vars.push(PINNED_POOL[fc.reg_vars.len()]);
    }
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
    emit_function_prologue(c, pins, frame_size, sig);
    if is_main {
        emit_global_init(c)?;
    }
    let epilogue = format!("{}_ret", sig.label);
    let mut fc = make_fc(c, sig, epilogue, is_main);
    fc.bind_params(&f.params, pins)?;
    fc.compile_block(&f.body)?;
    while fc.reg_vars.len() < pins {
        fc.reg_vars.push(PINNED_POOL[fc.reg_vars.len()]);
    }
    fc.finish(&f.body)?;
    debug_assert_eq!(frame_for(pins, fc.stack_used), frame_size);
    Ok(())
}

/// Emit the final prologue: saved rbp, pinned registers, frame pointer, a
/// stack-budget check against `__rt_stack_limit` (set once by the entry
/// point), stack probe when the frame is at least one page, and the frame
/// allocation.
///
/// The check validates the actual number of stack bytes the function will
/// use, so large frames trap with code 75 instead of faulting the process.
/// `frame_size` already includes the 8-byte alignment padding for an odd
/// pinned count (see `frame_for`).
fn emit_function_prologue(c: &mut Compiler, pins: usize, frame_size: usize, sig: &FnSig) {
    c.asm.push_r(Reg::Rbp);
    for r in PINNED_POOL.iter().take(pins) {
        c.asm.push_r(*r);
    }
    c.asm.mov_rr(Reg::Rbp, Reg::Rsp);
    // Check the frame against the stack budget before touching the stack.
    let stack_ok = c.next_label("stack_ok");
    c.asm.mov_rr(Reg::Rax, Reg::Rsp);
    c.asm.sub_ri(Reg::Rax, frame_size as i64);
    c.asm.mov_rm(Reg::R10, Mem::rip("__rt_stack_limit"));
    c.asm.cmp_rr(Reg::Rax, Reg::R10);
    c.asm.jcc(Cond::Ae, &stack_ok);
    c.traps.insert(TrapKind::Stack);
    let msg = c.trap_label(
        TrapKind::Stack,
        c.line_of(sig.span),
        &sig.name,
    );
    c.asm.mov_ri(Reg::Rcx, runtime::trap_code(TrapKind::Stack));
    c.asm.lea(Reg::Rdx, Mem::rip(&msg));
    // This trap call bypasses call_label; keep the stack aligned for the
    // runtime helper's normal ABI expectations.
    c.asm.and_ri(Reg::Rsp, -16);
    c.asm.sub_rsp(32);
    c.asm.call_label("__rt_trap");
    c.asm.ud2();
    c.asm.label(&stack_ok);
    if frame_size < 4096 {
        if frame_size > 0 {
            c.asm.sub_rsp(frame_size as i32);
        }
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
#[derive(Clone)]
struct CacheSave {
    name: String,
    literal: Option<i64>,
    alias: Option<String>,
}

struct FnCompiler<'a, 'b> {
    c: &'b mut Compiler<'a>,
    sig: FnSig,
    /// Span of the statement currently being compiled, used to attach a
    /// source line to runtime trap messages.
    cur_span: Span,
    scopes: Vec<HashMap<String, VarInfo>>,
    /// Parallel to `scopes`: cache entries shadowed by declarations in
    /// each scope, restored by `pop_scope`.
    cache_saves: Vec<Vec<CacheSave>>,
    stack_used: usize,
    epilogue: String,
    loops: Vec<LoopCtx>,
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
    /// Stack slot holding the hidden destination pointer for record returns.
    ret_ptr_offset: Option<usize>,
    /// 8-byte units currently subtracted from RSP for a reserved
    /// outgoing-argument area. Together with `depth` (expression pushes) it
    /// keeps the invariant `rsp == -8 * (depth + outgoing) (mod 16)` true
    /// while an argument expression makes a nested call.
    outgoing: usize,
}


mod agg;
mod call;
mod cond;
mod expr;
mod ptr;
mod stmt;
mod vars;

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
        // rbp points at the saved pinned registers: restore them in reverse
        // push order, then the saved rbp. RAX (the return value) is kept.
        self.c.asm.lea(Reg::Rsp, Mem::base(Reg::Rbp, 0));
        for r in self.reg_vars.clone().iter().rev() {
            self.c.asm.pop_r(*r);
        }
        self.c.asm.pop_r(Reg::Rbp);
        self.c.asm.ret();
        Ok(())
    }

    fn bind_params(&mut self, params: &[Param], pins: usize) -> Result<(), String> {
        let mut scope = HashMap::new();
        // A task returning a record receives the hidden destination pointer
        // in R11. Save it before any parameter copy can use R11 as scratch.
        if matches!(self.sig.ret, Type::Struct(_, _)) {
            let off = self.alloc_scalar(Span::new(0, 0))?;
            self.store_slot(off, Reg::R11);
            self.ret_ptr_offset = Some(off);
        }
        for (i, p) in params.iter().enumerate() {
            if scope.contains_key(&p.name) {
                return Err(self.c.err(p.span, "duplicate parameter"));
            }
            // The first four parameters arrive in RCX/RDX/R8/R9. Parameters
            // 5..32 arrive on the stack: the caller's 5th argument sits at
            // [rsp+32] at its `call`; the call pushed the return address and
            // the prologue pushed RBP and then `pins` callee-saved registers
            // before setting RBP = RSP. So the 5th argument is at
            // [rbp + 8*pins + 48]: the pinned pushes, the saved RBP, the
            // return address and the 32-byte shadow space. R9 is free here:
            // the four register arguments were already bound (i increases)
            // and R9 is not touched by the record copy, which clobbers RAX
            // and R10. It carries a stack parameter to the same code that
            // handles a register one.
            let reg = if i < 4 {
                ARG_REGS[i]
            } else {
                let off = 48 + 8 * pins as i32 + 8 * (i as i32 - 4);
                self.c.asm.mov_rm(Reg::R9, Mem::base(Reg::Rbp, off));
                Reg::R9
            };
            if let Type::Struct(name, size) = p.ty.clone() {
                let offset = self.alloc_array(size, p.span)?;
                self.c.asm.lea(Reg::R11, Mem::base(Reg::Rbp, -(offset as i32)));
                self.emit_mem_copy_regs(Reg::R11, reg, size);
                scope.insert(
                    p.name.clone(),
                    VarInfo {
                        ty: Type::Struct(name, size),
                        offset,
                        mutable: false,
                        param_array: false,
                        param_out: false,
                        reg: None,
                        const_label: None,
                    },
                );
                continue;
            }
            let offset = self.alloc_scalar(p.span)?;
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

    /// Reserve the outgoing-argument area for a call with `n` arguments.
    ///
    /// Layout, as seen from RSP at the `call`: [rsp+0..32) is the 32-byte
    /// shadow space (Windows x64 ABI; also used here to park the four
    /// register arguments while the rest are evaluated), then the stack
    /// arguments 5..n at [rsp+32], [rsp+40], ... and `extra` bytes above
    /// them (the indirect-call callee slot). An 8-byte pad is added when
    /// needed so RSP is 16-byte aligned at the call: with `depth + outgoing`
    /// tracking every 8 bytes subtracted since the 16-aligned function body,
    /// the pad is 8 when `depth + outgoing + area/8` is odd.
    ///
    /// Arguments are evaluated after this returns and stored into their
    /// slots; nested calls made by an argument expression reserve their own
    /// area below this one and restore RSP, so the slots stay untouched.
    fn reserve_outgoing(&mut self, n: usize, extra: usize) -> usize {
        let k = n.saturating_sub(4);
        let area = 32 + 8 * k + extra;
        let pad = if (self.depth + self.outgoing + area / 8) % 2 == 1 {
            8
        } else {
            0
        };
        let total = area + pad;
        self.c.asm.sub_rsp(total as i32);
        self.outgoing += total / 8;
        total
    }

    /// Release an outgoing-argument area reserved by `reserve_outgoing`.
    fn release_outgoing(&mut self, total: usize) {
        self.c.asm.add_rsp(total as i32);
        self.outgoing -= total / 8;
    }

    /// Store the value in RAX into the outgoing slot of argument `i`.
    fn store_arg(&mut self, i: usize) {
        self.c.asm.mov_mr(Mem::base(Reg::Rsp, arg_slot(i)), Reg::Rax);
    }

    /// Load the four argument registers from the shadow-space slots. Slots
    /// of arguments the call does not have are left alone.
    fn load_arg_regs(&mut self, n: usize) {
        for (i, reg) in ARG_REGS.iter().enumerate() {
            if i < n {
                self.c.asm.mov_rm(*reg, Mem::base(Reg::Rsp, 8 * i as i32));
            }
        }
    }

    fn call_label(&mut self, label: &str) {
        debug_assert!(
            self.depth <= MAX_STACK_DEPTH,
            "expression stack depth out of range at call to {label}"
        );
        let pad = (self.depth + self.outgoing) % 2 == 1;
        if self.c.target == Target::LinuxX64 {
            // System V has no shadow space; only keep 16-byte alignment.
            if pad {
                self.c.asm.sub_rsp(8);
            }
            self.c.asm.call_label(label);
            if pad {
                self.c.asm.add_rsp(8);
            }
            return;
        }
        if pad {
            self.c.asm.sub_rsp(8);
        }
        self.c.asm.sub_rsp(32);
        self.c.asm.call_label(label);
        self.c.asm.add_rsp(if pad { 40 } else { 32 });
    }

    fn emit_trap(&mut self, kind: TrapKind) {
        self.c.traps.insert(kind);
        let line = self.c.line_of(self.cur_span);
        let func = self.sig.name.clone();
        let msg = self.c.trap_label(kind, line, &func);
        self.c.asm.mov_ri(Reg::Rcx, runtime::trap_code(kind));
        self.c.asm.lea(Reg::Rdx, Mem::rip(&msg));
        self.call_label("__rt_trap");
        self.c.asm.ud2();
    }

    /// Trap with code 76 when `reg` is zero (null pointer dereference).
    fn emit_null_check(&mut self, reg: Reg) {
        let ok = self.c.next_label("not_null");
        self.c.asm.test_rr(reg, reg);
        self.c.asm.jcc(Cond::Ne, &ok);
        self.emit_trap(TrapKind::NullPointer);
        self.c.asm.label(&ok);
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
        ParamTy::Ptr => actual.is_pointer_like(),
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

/// Collect every function name called from a block (for prelude reachability).
fn collect_calls_block(block: &Block, out: &mut Vec<String>) {
    for stmt in &block.statements {
        collect_calls_stmt(stmt, out);
    }
}

fn collect_calls_stmt(stmt: &Stmt, out: &mut Vec<String>) {
    match stmt {
        Stmt::Let { value, .. } => collect_calls_expr(value, out),
        Stmt::Assign { value, .. } => collect_calls_expr(value, out),
        Stmt::IndexAssign { index, value, .. } => {
            collect_calls_expr(index, out);
            collect_calls_expr(value, out);
        }
        Stmt::DerefAssign { pointer, value, .. } => {
            collect_calls_expr(pointer, out);
            collect_calls_expr(value, out);
        }
        Stmt::FieldAssign { base, value, .. } => {
            collect_calls_expr(base, out);
            collect_calls_expr(value, out);
        }
        Stmt::StoreAssign { target, value, .. } => {
            collect_calls_expr(target, out);
            collect_calls_expr(value, out);
        }
        Stmt::Expr { expr, .. } => collect_calls_expr(expr, out),
        Stmt::If {
            cond,
            then_block,
            else_block,
            ..
        } => {
            collect_calls_expr(cond, out);
            collect_calls_block(then_block, out);
            if let Some(eb) = else_block {
                collect_calls_block(eb, out);
            }
        }
        Stmt::While { cond, body, .. } => {
            collect_calls_expr(cond, out);
            collect_calls_block(body, out);
        }
        Stmt::Loop { body, .. } => collect_calls_block(body, out),
        Stmt::Unsafe { body, .. } => collect_calls_block(body, out),
        Stmt::Match {
            value,
            arms,
            else_block,
            ..
        } => {
            collect_calls_expr(value, out);
            for arm in arms {
                collect_calls_block(&arm.body, out);
            }
            if let Some(eb) = else_block {
                collect_calls_block(eb, out);
            }
        }
        Stmt::Return { value, .. } => {
            if let Some(v) = value {
                collect_calls_expr(v, out);
            }
        }
        Stmt::Break(_) | Stmt::Continue(_) => {}
    }
}

fn collect_calls_expr(expr: &Expr, out: &mut Vec<String>) {
    match expr {
        Expr::Call { name, args, .. } => {
            out.push(name.clone());
            for a in args {
                collect_calls_expr(a, out);
            }
        }
        Expr::Interp(parts, _) | Expr::ArrayLit(parts, _) => {
            for p in parts {
                collect_calls_expr(p, out);
            }
        }
        Expr::ArrayRepeat(e, _, _)
        | Expr::Unary { expr: e, .. }
        | Expr::Deref(e, _)
        | Expr::AddrOf(e, _)
        | Expr::Cast(e, _, _) => collect_calls_expr(e, out),
        Expr::Field { base, .. } => collect_calls_expr(base, out),
        Expr::IndexPost { base, index, .. } => {
            collect_calls_expr(base, out);
            collect_calls_expr(index, out);
        }
        Expr::RecordLit { args, .. } => {
            for a in args {
                collect_calls_expr(a, out);
            }
        }
        Expr::Binary { lhs, rhs, .. } => {
            collect_calls_expr(lhs, out);
            collect_calls_expr(rhs, out);
        }
        Expr::Index { index, .. } => collect_calls_expr(index, out),
        Expr::Assign { value, .. } => collect_calls_expr(value, out),
        Expr::IndexAssign { index, value, .. } => {
            collect_calls_expr(index, out);
            collect_calls_expr(value, out);
        }
        Expr::Int(..)
        | Expr::Real(..)
        | Expr::Bool(..)
        | Expr::Str(..)
        | Expr::Var(..)
        | Expr::Null(..) => {}
    }
}

fn block_guarantees_return(block: &Block) -> bool {
    block.statements.iter().any(stmt_guarantees_return)
}

fn stmt_guarantees_return(stmt: &Stmt) -> bool {
    match stmt {
        Stmt::Return { .. } => true,
        Stmt::Unsafe { body, .. } => block_guarantees_return(body),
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
            line_starts: vec![0],
            target: Target::WinX64,
            asm: Asm::new(),
            data: crate::pe::DataSection::new(),
            funcs: HashMap::new(),
            consts: HashMap::new(),
            const_arrays: HashMap::new(),
            records: HashMap::new(),
            globals: HashMap::new(),
            foreigns: HashMap::new(),
            foreign_imports: BTreeMap::new(),
            strings: HashMap::new(),
            string_count: 0,
            label_count: 0,
            used: BTreeSet::new(),
            traps: BTreeSet::new(),
            triton: false,
            warnings: Vec::new(),
            warnings_seen: HashSet::new(),
            extra_helpers: BTreeSet::new(),
            callback_thunks: Vec::new(),
            callback_count: 0,
            heap_enabled: false,
        };
        let f = &program.functions[0];
        let sig = FnSig {
            name: f.name.clone(),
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
                depth: 0,
            is_main: false,
            literal_lets: HashMap::new(),
            alias_lets: HashMap::new(),
            cache_saves: Vec::new(),
            reg_vars: Vec::new(),
            pin_temps: true,
            ret_ptr_offset: None,
            outgoing: 0,
            cur_span: Span::new(0, 0),
        };
        fc.bind_params(&f.params, 0).unwrap();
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
        let src = "task main()
    make i: integer = 5
    i = i % 3
end
";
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

/// Normalize the low byte of EAX to a 0/1 boolean, clearing the upper bits:
/// the C ABI only guarantees the low byte on entry and on return.
fn emit_normalize_bool_rax(c: &mut Compiler) {
    c.asm.movzx_eax_al();
    c.asm.test_rr(Reg::Rax, Reg::Rax);
    c.asm.setcc_al(Cond::Ne);
    c.asm.movzx_eax_al();
}

enum BoundarySrc {
    Gp(usize),
    Xmm(usize),
    Stack(usize),
}

/// Emit the object-mode boundary code: `luasing_init`, one System V ABI
/// wrapper per exported task, and a C-compatible `main` when the program
/// has a Luasing `main`. The wrappers read the platform C ABI arguments,
/// translate them into the internal calling convention, call the internal
/// task and translate the return value back.
fn emit_object_init_and_main(
    c: &mut Compiler,
    program: &Program,
    order: &[FnSig],
    target: Target,
) -> Result<(), String> {
    // luasing_init: idempotent globals and stack budget. The budget is set
    // only on the first entry into this object: exported wrappers and
    // callback trampolines call this on every entry (so each object in a
    // multi-object link initialises itself, whichever public `luasing_init`
    // copy the linker kept), and resetting the limit on a nested re-entry
    // through C would silently widen the budget and defeat the stack trap.
    // Global initialisers are literals, so no user code runs here and the
    // ready flag cannot be observed half-set by re-entrant Luasing code.
    c.asm.label("__exp_init");
    c.asm.push_r(Reg::Rbp);
    c.asm.mov_rr(Reg::Rbp, Reg::Rsp);
    c.asm.mov_rm(Reg::Rax, Mem::rip("__rt_stack_limit"));
    c.asm.test_rr(Reg::Rax, Reg::Rax);
    c.asm.jcc(Cond::Ne, "__exp_init_limit_done");
    c.asm.mov_rr(Reg::Rax, Reg::Rsp);
    c.asm.sub_ri(Reg::Rax, 6 * 1024 * 1024);
    c.asm.mov_mr(Mem::rip("__rt_stack_limit"), Reg::Rax);
    c.asm.label("__exp_init_limit_done");
    emit_global_init(c)?;
    c.asm.leave();
    c.asm.ret();

    for (i, f) in program.functions.iter().enumerate() {
        if f.exported {
            match target {
                Target::LinuxX64 | Target::BaremetalX64 => emit_export_wrapper(
                    c,
                    &format!("__exp_{i}"),
                    &order[i].label,
                    &f.params,
                    &f.ret,
                    true,
                )?,
                Target::WinX64 => emit_export_wrapper_win(
                    c,
                    &format!("__exp_{i}"),
                    &order[i].label,
                    &f.params,
                    &f.ret,
                    true,
                )?,
                Target::UefiX64 => {}
            }
        }
    }

    if let Some(main_idx) = program.functions.iter().position(|f| f.name == "main") {
        c.asm.label("__exp_main");
        c.asm.push_r(Reg::Rbp);
        c.asm.mov_rr(Reg::Rbp, Reg::Rsp);
        c.asm.call_label("__exp_init");
        c.asm.call_label(&order[main_idx].label);
        c.asm.leave();
        c.asm.ret();
    }
    Ok(())
}

/// System V AMD64 wrapper for one exported task.
fn emit_export_wrapper(
    c: &mut Compiler,
    wrapper_label: &str,
    target_label: &str,
    params: &[Param],
    ret: &Type,
    auto_init: bool,
) -> Result<(), String> {
    const GP: [Reg; 6] = [Reg::Rdi, Reg::Rsi, Reg::Rdx, Reg::Rcx, Reg::R8, Reg::R9];
    let mut src: Vec<BoundarySrc> = Vec::with_capacity(params.len());
    let mut g = 0usize;
    let mut f = 0usize;
    let mut st = 0usize;
    for p in params {
        if p.ty == Type::Real {
            if f < 8 {
                src.push(BoundarySrc::Xmm(f));
                f += 1;
            } else {
                src.push(BoundarySrc::Stack(st));
                st += 1;
            }
        } else if g < 6 {
            src.push(BoundarySrc::Gp(g));
            g += 1;
        } else {
            src.push(BoundarySrc::Stack(st));
            st += 1;
        }
    }
    let n = params.len();
    let slots = ((8 * n) + 15) / 16 * 16;
    let slot = |i: usize| Mem::base(Reg::Rbp, -(8 * i as i32 + 8));
    c.asm.label(wrapper_label);
    c.asm.push_r(Reg::Rbp);
    c.asm.mov_rr(Reg::Rbp, Reg::Rsp);
    if slots > 0 {
        c.asm.sub_rsp(slots as i32);
    }
    for (i, p) in params.iter().enumerate() {
        match src[i] {
            BoundarySrc::Gp(k) => c.asm.mov_mr(slot(i), GP[k]),
            BoundarySrc::Xmm(k) => c.asm.movsd_mem_xmm(slot(i), k as u8),
            BoundarySrc::Stack(k) => {
                c.asm
                    .mov_rm(Reg::Rax, Mem::base(Reg::Rbp, 16 + 8 * k as i32));
                c.asm.mov_mr(slot(i), Reg::Rax);
            }
        }
        if p.ty == Type::Bool {
            c.asm.mov_rm(Reg::Rax, slot(i));
            emit_normalize_bool_rax(c);
            c.asm.mov_mr(slot(i), Reg::Rax);
        }
    }
    if auto_init {
        // Arguments are spilled, so the init call cannot clobber them. The
        // stack is 16-byte aligned here (saved rbp plus a 16-multiple slot
        // area); `__exp_init` uses no shadow space or red zone.
        c.asm.call_label("__exp_init");
    }
    // Internal outgoing area: 32 bytes of shadow space plus stack arguments
    // 5..n, 16-byte aligned at the call.
    let area = 32 + 8 * n.saturating_sub(4);
    let total = ((area as usize) + 15) / 16 * 16;
    c.asm.sub_rsp(total as i32);
    for i in 0..n {
        c.asm.mov_rm(Reg::Rax, slot(i));
        c.asm.mov_mr(Mem::base(Reg::Rsp, arg_slot(i)), Reg::Rax);
    }
    for (i, reg) in ARG_REGS.iter().enumerate() {
        if i < n {
            c.asm.mov_rm(*reg, Mem::base(Reg::Rsp, 8 * i as i32));
        }
    }
    c.asm.call_label(target_label);
    c.asm.add_rsp(total as i32);
    match ret {
        // Internal tasks already return `real` in xmm0 and everything else
        // in rax, which is exactly the SysV ABI; only `boolean` needs the
        // low-byte normalization.
        Type::Bool => emit_normalize_bool_rax(c),
        Type::Void => c.asm.xor_eax_eax(),
        _ => {}
    }
    c.asm.leave();
    c.asm.ret();
    Ok(())
}

/// Microsoft x64 wrapper for one exported task.
///
/// Argument position decides the register: an integer/pointer in
/// rcx/rdx/r8/r9, a `real` in xmm0-xmm3, and arguments 5.. on the stack at
/// [rsp+32] at the `call` (the caller's stack arguments are at
/// [rbp+16], [rbp+24], ... after our prologue). Values are normalised (a
/// `boolean` becomes 0/1) and handed to the internal task through the
/// internal convention (which already uses rcx/rdx/r8/r9 plus [rsp+32]
/// with a 32-byte shadow space; a `real` travels as its bit pattern).
fn emit_export_wrapper_win(
    c: &mut Compiler,
    wrapper_label: &str,
    target_label: &str,
    params: &[Param],
    ret: &Type,
    auto_init: bool,
) -> Result<(), String> {
    let n = params.len();
    let slots = ((8 * n) + 15) / 16 * 16;
    let slot = |i: usize| Mem::base(Reg::Rbp, -(8 * i as i32 + 8));
    c.asm.label(wrapper_label);
    c.asm.push_r(Reg::Rbp);
    c.asm.mov_rr(Reg::Rbp, Reg::Rsp);
    if slots > 0 {
        c.asm.sub_rsp(slots as i32);
    }
    for (i, p) in params.iter().enumerate() {
        if i < 4 {
            if p.ty == Type::Real {
                c.asm.movsd_mem_xmm(slot(i), i as u8);
            } else {
                c.asm.mov_mr(slot(i), ARG_REGS[i]);
            }
        } else {
            c.asm
                .mov_rm(Reg::Rax, Mem::base(Reg::Rbp, 16 + 8 * (i as i32 - 4)));
            c.asm.mov_mr(slot(i), Reg::Rax);
        }
        if p.ty == Type::Bool {
            c.asm.mov_rm(Reg::Rax, slot(i));
            emit_normalize_bool_rax(c);
            c.asm.mov_mr(slot(i), Reg::Rax);
        }
    }
    if auto_init {
        // Arguments are spilled, so the init call cannot clobber them. The
        // stack is 16-byte aligned here (saved rbp plus a 16-multiple slot
        // area); `__exp_init` uses no shadow space or red zone.
        c.asm.call_label("__exp_init");
    }
    // Internal outgoing area: 32 bytes shadow + stack arguments, aligned.
    let area = 32 + 8 * n.saturating_sub(4);
    let total = ((area as usize) + 15) / 16 * 16;
    c.asm.sub_rsp(total as i32);
    for i in 0..n {
        c.asm.mov_rm(Reg::Rax, slot(i));
        c.asm.mov_mr(Mem::base(Reg::Rsp, arg_slot(i)), Reg::Rax);
    }
    for (i, reg) in ARG_REGS.iter().enumerate() {
        if i < n {
            c.asm.mov_rm(*reg, Mem::base(Reg::Rsp, 8 * i as i32));
        }
    }
    c.asm.call_label(target_label);
    c.asm.add_rsp(total as i32);
    match ret {
        Type::Bool => emit_normalize_bool_rax(c),
        Type::Void => c.asm.xor_eax_eax(),
        _ => {}
    }
    c.asm.leave();
    c.asm.ret();
    Ok(())
}

/// Emit every recorded C-ABI callback trampoline (`__cb_N`): it reads the
/// platform C ABI arguments, hands them to the internal task and returns.
fn emit_callback_thunks(c: &mut Compiler, target: Target, auto_init: bool) -> Result<(), String> {
    let thunks = c.callback_thunks.clone();
    for th in &thunks {
        let params: Vec<Param> = th
            .params
            .iter()
            .enumerate()
            .map(|(i, (ty, is_mut))| Param {
                name: format!("a{i}"),
                ty: ty.clone(),
                mutable: *is_mut,
                span: Span::new(0, 0),
            })
            .collect();
        match target {
            Target::LinuxX64 | Target::BaremetalX64 => {
                emit_export_wrapper(c, &th.label, &th.target, &params, &th.ret, auto_init)?
            }
            Target::WinX64 => {
                emit_export_wrapper_win(c, &th.label, &th.target, &params, &th.ret, auto_init)?
            }
            Target::UefiX64 => {
                return Err("task-pointer callbacks are not available on uefi-x64".to_string())
            }
        }
    }
    Ok(())
}
