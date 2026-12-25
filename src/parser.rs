use crate::ast::*;
use crate::diag::{format_error, format_message_without_source, Span};
use crate::lexer::{Token, TokenKind};
use crate::stdlib::prelude;
const MAX_DEPTH: usize = 96;
const MAX_EXPR_DEPTH: usize = 512;
const MAX_ARRAY: usize = 1024 * 1024;
/// `integer[N]` elements are 8 bytes each, so the 1 MiB frame limit allows
/// at most 131072 of them.
const MAX_INT_ARRAY: usize = (1024 * 1024) / 8;
const MAX_PARAMS: usize = 32;
const MAX_TYPE_DEPTH: usize = 64;
/// Maximum number of `Type` nodes one alias may expand to. Without this,
/// chained aliases (`alias Ai = task(Ai-1, Ai-1, Ai-1, Ai-1) -> Ai-1`)
/// grow exponentially and exhaust memory on a few hundred bytes of source.
const MAX_ALIAS_TYPE_NODES: usize = 4096;
/// Maximum size of a record or union definition (16 MiB).
const MAX_RECORD_SIZE: usize = 16 * 1024 * 1024;
/// Built-in names and standard-library helpers written in Luasing. A user
/// function cannot reuse these names.
const RESERVED_BUILTINS: &[&str] = &[
    "print",
    "println",
    "show",
    "say",
    "eprint",
    "eprintln",
    "len",
    "str_eq",
    "to_text",
    "argc",
    "arg",
    "exit",
    "read_line",
    "read_password",
    "read_file",
    "write_file",
    "file_exists",
    "create_vault",
    "enter_vault",
    "sleep",
    "abs",
    "min",
    "max",
    "concat",
    "to_string",
    "starts_with",
    "ends_with",
    "contains",
    "index_of",
    "system",
    "write_text",
    "substr",
    "slice",
    "read_text",
    "write_text_file",
    "append_text",
    "parse_int",
    "split_into",
    "len_bytes",
    "str_cmp",
    "to_hex",
    "to_bin",
    "list_dir",
    "mkdir",
    "remove",
    "getenv",
    "random_integer",
    "time_ms",
    "malloc",
    "calloc",
    "realloc",
    "free",
    "mem_copy",
    "mem_set",
    "pointer_to_integer",
    "integer_to_pointer",
    "trim",
    "trim_start",
    "trim_end",
    "chomp",
    "replace",
    "upper",
    "lower",
    "to_char",
];

/// Parse and validate a namespaced library header. Unlike an executable
/// source, every task is a bodyless declaration and a body is rejected.
pub fn parse_header(tokens: Vec<Token>, source: &str) -> Result<Program, String> {
    let mut p = Parser {
        tokens,
        source,
        pos: 0,
        depth: 0,
        unary_depth: 0,
        type_depth: 0,
        last_expr_depth: 0,
        prelude: false,
        aliases: std::rc::Rc::new(std::collections::HashMap::new()),
        records: std::rc::Rc::new(std::collections::HashMap::new()),
        enums: std::rc::Rc::new(std::collections::HashMap::new()),
        namespace_aliases: std::rc::Rc::new(std::collections::HashMap::new()),
        incomplete_records: std::collections::HashSet::new(),
        predeclared_records: std::collections::HashSet::new(),
        pointer_target: false,
        last_type_enum: None,
        header_mode: true,
        current_namespace: None,
    };
    let program = p.program()?;
    if p.current_namespace.is_none() {
        return Err(crate::diag::format_error(
            source,
            crate::diag::Span::new(0, 0),
            "a library header must begin with `namespace <name>`",
        ));
    }
    Ok(program)
}

pub fn parse(tokens: Vec<Token>, source: &str) -> Result<Program, String> {
    parse_with_aliases(tokens, source, std::collections::HashMap::new())
}

/// Parse a translation unit whose `include ... as alias` directives map an
/// alias to a header namespace. Qualified type names use those aliases.
pub fn parse_with_aliases(
    tokens: Vec<Token>,
    source: &str,
    namespace_aliases: std::collections::HashMap<String, String>,
) -> Result<Program, String> {
    let mut p = Parser {
        tokens,
        source,
        pos: 0,
        depth: 0,
        unary_depth: 0,
        type_depth: 0,
        last_expr_depth: 0,
        prelude: false,
        aliases: std::rc::Rc::new(std::collections::HashMap::new()),
        records: std::rc::Rc::new(std::collections::HashMap::new()),
        enums: std::rc::Rc::new(std::collections::HashMap::new()),
        namespace_aliases: std::rc::Rc::new(namespace_aliases),
        incomplete_records: std::collections::HashSet::new(),
        predeclared_records: std::collections::HashSet::new(),
        pointer_target: false,
        last_type_enum: None,
        header_mode: false,
        current_namespace: None,
    };
    let mut program = p.program()?;
    // Function names may not be repeated, and prelude helper names are
    // reserved in RESERVED_BUILTINS, so a helper can never be shadowed.
    let mut user_names: std::collections::HashSet<String> =
        program.functions.iter().map(|f| f.name.clone()).collect();
    user_names.extend(program.consts.iter().map(|k| k.name.clone()));
    user_names.extend(program.globals.iter().map(|g| g.name.clone()));
    user_names.extend(program.records.iter().map(|r| r.name.clone()));
    user_names.extend(program.foreigns.iter().map(|f| f.name.clone()));
    user_names.extend(p.aliases.keys().cloned());
    user_names.extend(p.enums.keys().cloned());
    if let Some(prelude) = prelude() {
        let mut ptoks = crate::lexer::lex(prelude)?;
        // Keep the spans of the prelude inside the caller's source so that a
        // diagnostic never points past its end.
        for t in &mut ptoks {
            t.span = Span::new(0, 0);
        }
        let mut pp = Parser {
            tokens: ptoks,
            source,
            pos: 0,
            depth: 0,
            unary_depth: 0,
            type_depth: 0,
            last_expr_depth: 0,
            prelude: true,
            aliases: std::rc::Rc::new(std::collections::HashMap::new()),
            records: std::rc::Rc::new(std::collections::HashMap::new()),
            enums: std::rc::Rc::new(std::collections::HashMap::new()),
            namespace_aliases: std::rc::Rc::new(std::collections::HashMap::new()),
            incomplete_records: std::collections::HashSet::new(),
            predeclared_records: std::collections::HashSet::new(),
            pointer_target: false,
            last_type_enum: None,
            header_mode: false,
            current_namespace: None,
        };
        let extra = pp.program()?;
        for f in extra.functions {
            if !user_names.contains(&f.name) {
                program.functions.push(f);
            }
        }
    }
    Ok(program)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DeclKind {
    Function,
    Exported,
    Foreign,
    Const,
    Global,
    Record,
    Union,
    Alias,
    Enum,
}

impl DeclKind {
    fn describe(self) -> &'static str {
        match self {
            DeclKind::Function => "task",
            DeclKind::Exported => "exported task",
            DeclKind::Foreign => "foreign task",
            DeclKind::Const => "constant",
            DeclKind::Global => "global",
            DeclKind::Record => "record",
            DeclKind::Union => "union",
            DeclKind::Alias => "alias",
            DeclKind::Enum => "enum",
        }
    }
}

/// Why a type cannot cross the C ABI v1 boundary in a signature, if it
/// cannot. Records and arrays are passed as `pointer` + length; callbacks
/// need a generated trampoline.
fn c_boundary_type_error(ty: &Type) -> Option<&'static str> {
    match ty {
        Type::Struct(_, _) | Type::Array(_) | Type::IntArray(_) => {
            Some("a record or array cannot cross the C ABI boundary by value (ABI C v1)")
        }
        Type::Fn(_, _) => Some(
            "a task-pointer cannot cross from C into an exported task; callbacks go from Luasing to C (foreign parameter)",
        ),
        t if t.is_fixed_int() => Some(
            "a fixed-width integer cannot cross the C ABI v1 boundary; cast it to 'integer' at the boundary",
        ),
        _ => None,
    }
}

/// A Linux dynamic import names a shared object, optionally with a version
/// suffix (`libc.so.6`) or a path to an `.so` file.
pub(crate) fn is_linux_shared_library(name: &str) -> bool {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    base.ends_with(".so") || base.contains(".so.")
}

/// Boundary declarations (`export task`, `foreign task` without a DLL) live
/// in a relocatable object where an external linker resolves symbols. The
/// direct mode writes a self-contained executable, so it rejects them with a
/// diagnostic instead of silently ignoring the boundary markers.
pub fn check_direct_mode(
    program: &Program,
    source: &str,
    target: crate::Target,
) -> Result<(), String> {
    let target = target.name();
    for f in &program.functions {
        if f.exported {
            return Err(crate::diag::format_error(
                source,
                f.span,
                &format!(
                    "`export task` is only valid in object mode; the direct {target} mode writes a self-contained executable (use `--emit-object` for an object file)"
                ),
            ));
        }
    }
    for f in &program.foreigns {
        if let Some(lib) = &f.dll {
            if target == "linux-x64" && !is_linux_shared_library(lib) {
                return Err(crate::diag::format_error(
                    source,
                    f.span,
                    &format!(
                        "foreign \"{lib}\" is not a linux-x64 shared library: use a name ending in .so (for example \"libc.so.6\")"
                    ),
                ));
            }
            continue;
        }
        if f.dll.is_none() {
            return Err(crate::diag::format_error(
                source,
                f.span,
                &format!(
                    "`foreign task` without a DLL resolves through the system linker; it is only valid in object mode for {target}"
                ),
            ));
        }
    }
    Ok(())
}

/// An `alias Name = type` definition plus the metrics of its expansion, so
/// that resolving the alias can be rejected before cloning a huge type.
#[derive(Clone)]
struct AliasInfo {
    ty: Type,
    /// Nesting depth of `ty` (a leaf type counts as 1).
    depth: usize,
    /// Number of `Type` nodes in `ty`.
    size: usize,
    /// Enum this alias names, when the alias body is (or aliases) an enum.
    /// `ty` is `Type::Int`, so this keeps `Alias.member` and
    /// `case Alias.member` working.
    enum_name: Option<String>,
}

/// Replace the size of every `Struct(name, _)` inside `t` (recursing through
/// pointers and task types) with `size`. Used to fill in the size of a
/// self-referential record after its fields are laid out.
fn patch_record_size(t: &mut Type, name: &str, size: usize) {
    match t {
        Type::Ptr(inner) => patch_record_size(inner, name, size),
        Type::Fn(params, ret) => {
            for (p, _) in params {
                patch_record_size(p, name, size);
            }
            patch_record_size(ret, name, size);
        }
        Type::Struct(n, sz) => {
            if n == name {
                *sz = size;
            }
        }
        _ => {}
    }
}

/// Fill in the final layout size of every `Struct(name, _)` once the whole
/// file is parsed. This covers pointers to records declared later (mutual
/// references), including types written in tasks, globals and aliases before
/// the record itself.
fn resolve_type_sizes(
    t: &mut Type,
    records: &std::collections::HashMap<String, RecordDef>,
) {
    match t {
        Type::Ptr(inner) => resolve_type_sizes(inner, records),
        Type::Fn(params, ret) => {
            for (p, _) in params {
                resolve_type_sizes(p, records);
            }
            resolve_type_sizes(ret, records);
        }
        Type::Struct(name, sz) => {
            if let Some(def) = records.get(name) {
                *sz = def.size;
            }
        }
        _ => {}
    }
}

fn resolve_expr_sizes(
    e: &mut Expr,
    records: &std::collections::HashMap<String, RecordDef>,
) {
    match e {
        Expr::Int(..)
        | Expr::Real(..)
        | Expr::Bool(..)
        | Expr::Str(..)
        | Expr::Var(..)
        | Expr::Null(..) => {}
        Expr::Interp(parts, _) | Expr::ArrayLit(parts, _) => {
            for p in parts {
                resolve_expr_sizes(p, records);
            }
        }
        Expr::Deref(x, _)
        | Expr::AddrOf(x, _)
        | Expr::Unary { expr: x, .. }
        | Expr::ArrayRepeat(x, _, _) => resolve_expr_sizes(x, records),
        Expr::Cast(x, ty, _) => {
            resolve_expr_sizes(x, records);
            resolve_type_sizes(ty, records);
        }
        Expr::Field { base, .. } => resolve_expr_sizes(base, records),
        Expr::IndexPost { base, index, .. } => {
            resolve_expr_sizes(base, records);
            resolve_expr_sizes(index, records);
        }
        Expr::RecordLit { args, .. } | Expr::Call { args, .. } => {
            for a in args {
                resolve_expr_sizes(a, records);
            }
        }
        Expr::Binary { lhs, rhs, .. } => {
            resolve_expr_sizes(lhs, records);
            resolve_expr_sizes(rhs, records);
        }
        Expr::Index { index, .. } => resolve_expr_sizes(index, records),
        Expr::Assign { value, .. } => resolve_expr_sizes(value, records),
        Expr::IndexAssign { index, value, .. } => {
            resolve_expr_sizes(index, records);
            resolve_expr_sizes(value, records);
        }
    }
}

fn resolve_block_sizes(
    b: &mut Block,
    records: &std::collections::HashMap<String, RecordDef>,
) {
    for s in &mut b.statements {
        match s {
            Stmt::Let { ty, value, .. } => {
                if let Some(t) = ty {
                    resolve_type_sizes(t, records);
                }
                resolve_expr_sizes(value, records);
            }
            Stmt::Assign { value, .. } => resolve_expr_sizes(value, records),
            Stmt::IndexAssign { index, value, .. } => {
                resolve_expr_sizes(index, records);
                resolve_expr_sizes(value, records);
            }
            Stmt::Expr { expr, .. } => resolve_expr_sizes(expr, records),
            Stmt::If {
                cond,
                then_block,
                else_block,
                ..
            } => {
                resolve_expr_sizes(cond, records);
                resolve_block_sizes(then_block, records);
                if let Some(b) = else_block {
                    resolve_block_sizes(b, records);
                }
            }
            Stmt::While { cond, body, .. } => {
                resolve_expr_sizes(cond, records);
                resolve_block_sizes(body, records);
            }
            Stmt::Loop { body, .. } => resolve_block_sizes(body, records),
            Stmt::Unsafe { body, .. } => resolve_block_sizes(body, records),
            Stmt::Match {
                value,
                arms,
                else_block,
                ..
            } => {
                resolve_expr_sizes(value, records);
                for a in arms {
                    resolve_block_sizes(&mut a.body, records);
                }
                if let Some(b) = else_block {
                    resolve_block_sizes(b, records);
                }
            }
            Stmt::Break(_) | Stmt::Continue(_) => {}
            Stmt::Return { value, .. } => {
                if let Some(v) = value {
                    resolve_expr_sizes(v, records);
                }
            }
            Stmt::DerefAssign {
                pointer, value, ..
            } => {
                resolve_expr_sizes(pointer, records);
                resolve_expr_sizes(value, records);
            }
            Stmt::FieldAssign { base, value, .. } => {
                resolve_expr_sizes(base, records);
                resolve_expr_sizes(value, records);
            }
            Stmt::StoreAssign {
                target, value, ..
            } => {
                resolve_expr_sizes(target, records);
                resolve_expr_sizes(value, records);
            }
        }
    }
}

/// Resolve every record size placeholder in the parsed program.
fn resolve_program_sizes(
    program: &mut Program,
    records: &std::collections::HashMap<String, RecordDef>,
) {
    for r in &mut program.records {
        for f in &mut r.fields {
            resolve_type_sizes(&mut f.ty, records);
        }
    }
    for k in &mut program.consts {
        resolve_type_sizes(&mut k.ty, records);
    }
    for g in &mut program.globals {
        resolve_type_sizes(&mut g.ty, records);
    }
    for fr in &mut program.foreigns {
        for p in &mut fr.params {
            resolve_type_sizes(&mut p.ty, records);
        }
        resolve_type_sizes(&mut fr.ret, records);
    }
    for f in &mut program.functions {
        for p in &mut f.params {
            resolve_type_sizes(&mut p.ty, records);
        }
        resolve_type_sizes(&mut f.ret, records);
        resolve_block_sizes(&mut f.body, records);
    }
}

/// Nesting depth of a type tree (a leaf counts as 1).
fn type_tree_depth(t: &Type) -> usize {
    match t {
        Type::Ptr(inner) => 1 + type_tree_depth(inner),
        Type::Fn(params, ret) => {
            let params = params
                .iter()
                .map(|(p, _)| type_tree_depth(p))
                .max()
                .unwrap_or(0);
            1 + params.max(type_tree_depth(ret))
        }
        _ => 1,
    }
}

/// Number of `Type` nodes in a type tree.
fn type_tree_size(t: &Type) -> usize {
    match t {
        Type::Ptr(inner) => 1 + type_tree_size(inner),
        Type::Fn(params, ret) => {
            1 + params
                .iter()
                .map(|(p, _)| type_tree_size(p))
                .sum::<usize>()
                + type_tree_size(ret)
        }
        _ => 1,
    }
}

struct Parser<'a> {
    tokens: Vec<Token>,
    source: &'a str,
    pos: usize,
    depth: usize,
    /// Recursion depth of `unary()` (parentheses, unary operators): kept
    /// separate from block nesting so 96 blocks really means 96 blocks.
    unary_depth: usize,
    /// Current recursive type nesting depth (`pointer`, `task` types).
    type_depth: usize,
    /// Effective depth of the most recently parsed expression tree.
    last_expr_depth: usize,
    /// Parsing the compiler's own standard-library prelude: its names are
    /// not reserved.
    prelude: bool,
    /// `alias Name = type` declarations seen so far. Shared by `Rc` so a
    /// template sub-parser references them without cloning the maps.
    aliases: std::rc::Rc<std::collections::HashMap<String, AliasInfo>>,
    /// `record` and `union` layouts seen so far.
    records: std::rc::Rc<std::collections::HashMap<String, RecordDef>>,
    /// `enum Name` member values seen so far.
    enums: std::rc::Rc<std::collections::HashMap<String, std::collections::HashMap<String, i64>>>,
    /// `include "x.lsgh" as alias` mappings (alias -> header namespace).
    namespace_aliases: std::rc::Rc<std::collections::HashMap<String, String>>,
    /// Records whose fields are still being parsed: a field may refer to the
    /// record only through `pointer[Name]`, and its size is patched once the
    /// layout is known.
    incomplete_records: std::collections::HashSet<String>,
    /// Names of every `record` / `union` declared anywhere in this file,
    /// collected before parsing the declarations themselves so a field can
    /// spell `pointer[Name]` for a record declared later (mutual pointer
    /// references). By-value fields still require the declaration above.
    predeclared_records: std::collections::HashSet<String>,
    /// True while parsing the element type directly inside `pointer[...]`.
    pointer_target: bool,
    /// Canonical enum name when the type just parsed by `ty()` is an enum
    /// (or an alias of one); `Type::Int` otherwise.
    last_type_enum: Option<String>,
    /// True while validating a namespaced library header: task declarations
    /// are bodyless and any executable body is rejected.
    header_mode: bool,
    /// Current `namespace` for bodyless task declarations.
    current_namespace: Option<String>,
}

/// Type-position hint for reserved words that name types in other
/// languages (or their Spanish translations).
fn reserved_type_hint(word: &str) -> Option<&'static str> {
    Some(match word {
        "i64" | "u64" | "i32" | "u32" | "u8" | "usize" | "entero" => {
            "use 'integer' as the type name"
        }
        "bool" | "booleano" => "use 'boolean' as the type name",
        "str" | "texto" => "use 'text' as the type name",
        "void" | "nada" => "use 'nothing' as the return type",
        _ => return None,
    })
}

impl<'a> Parser<'a> {
    fn peek(&self) -> &Token {
        &self.tokens[self.pos.min(self.tokens.len() - 1)]
    }

    fn peek_span(&self, ahead: usize) -> Span {
        self.tokens
            .get(self.pos + ahead)
            .unwrap_or_else(|| self.tokens.last().unwrap())
            .span
    }

    /// Source text of the token `ahead` positions from the current one.
    fn token_text(&self, ahead: usize) -> &'a str {
        let sp = self.peek_span(ahead);
        let start = sp.start.min(self.source.len());
        let end = sp.end.min(self.source.len());
        &self.source[start..end]
    }

    fn advance(&mut self) -> Token {
        let t = self.tokens[self.pos.min(self.tokens.len() - 1)].clone();
        if self.pos < self.tokens.len() - 1 {
            self.pos += 1;
        }
        t
    }

    fn is(&self, kind: &TokenKind) -> bool {
        std::mem::discriminant(&self.peek().kind) == std::mem::discriminant(kind)
    }

    fn take_ident(&mut self, what: &str) -> Result<(String, Span), String> {
        if let TokenKind::Reserved(w) = self.peek().kind {
            let span = self.peek().span;
            return Err(self.err(
                span,
                &format!("'{w}' is a reserved word and cannot be used as a name"),
            ));
        }
        let t = self.advance();
        match t.kind {
            TokenKind::Ident(name) => Ok((name, t.span)),
            _ => {
                // Show the word the source actually wrote (`float`, not the
                // canonical type name `real`).
                let start = t.span.start.min(self.source.len());
                let end = t.span.end.min(self.source.len());
                let written = self.source.get(start..end).unwrap_or("");
                let is_word = !written.is_empty()
                    && written
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_');
                let found = if is_word {
                    format!("'{written}'")
                } else {
                    describe(&t.kind)
                };
                Err(self.err(
                    t.span,
                    &format!("expected {what}, found {found} (language words are reserved)"),
                ))
            }
        }
    }

    fn eat(&mut self, kind: TokenKind) -> bool {
        if self.is(&kind) {
            self.advance();
            true
        } else {
            false
        }
    }

    fn expect(&mut self, kind: TokenKind, what: &str) -> Result<Token, String> {
        if self.is(&kind) {
            Ok(self.advance())
        } else {
            let found = describe(&self.peek().kind);
            Err(self.err(self.peek().span, &format!("expected {what}, found {found}")))
        }
    }

    fn err(&self, span: Span, message: &str) -> String {
        format_error(self.source, span, message)
    }

    /// A local variable or parameter may not reuse the name of a type that
    /// is already declared. Expression parsing resolves `Name.member`
    /// (enum member) and `Name(...)` (record constructor) from the type
    /// tables, so a local with such a name would be silently ignored there.
    fn reject_type_name_conflict(&self, name: &str, span: Span) -> Result<(), String> {
        if let Some(def) = self.records.get(name) {
            let kind = if def.is_union { "union" } else { "record" };
            return Err(self.err(
                span,
                &format!(
                    "a local name cannot be the {kind} '{name}'; rename the local or parameter"
                ),
            ));
        }
        if self.enums.contains_key(name) {
            return Err(self.err(
                span,
                &format!(
                    "a local name cannot be the enum '{name}'; rename the local or parameter"
                ),
            ));
        }
        if self.aliases.contains_key(name) {
            return Err(self.err(
                span,
                &format!(
                    "a local name cannot be the alias '{name}'; rename the local or parameter"
                ),
            ));
        }
        // A local with a builtin/prelude name would make every later call
        // `name(...)` refer to the local and leave the builtin unreachable.
        if !self.prelude && RESERVED_BUILTINS.contains(&name) {
            return Err(self.err(
                span,
                &format!(
                    "a local name cannot be the builtin '{name}'; rename the local or parameter"
                ),
            ));
        }
        Ok(())
    }

    fn enter(&mut self, span: Span) -> Result<(), String> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(self.err(span, "nesting too deep (compiler limit: 96)"));
        }
        Ok(())
    }

    fn leave(&mut self) {
        self.depth = self.depth.saturating_sub(1);
    }

    fn enter_unary(&mut self, span: Span) -> Result<(), String> {
        self.unary_depth += 1;
        if self.unary_depth > MAX_DEPTH {
            return Err(self.err(span, "nesting too deep (compiler limit: 96)"));
        }
        Ok(())
    }

    fn leave_unary(&mut self) {
        self.unary_depth = self.unary_depth.saturating_sub(1);
    }

    /// Record the effective depth of a just-built expression node and reject
    /// trees deeper than the compiler limit before they can get any bigger.
    fn expr_node_depth(&mut self, depth: usize, span: Span) -> Result<usize, String> {
        if depth > MAX_EXPR_DEPTH {
            return Err(self.err(span, "expression too long (compiler limit: 512)"));
        }
        self.last_expr_depth = depth;
        Ok(depth)
    }

    /// Register a top-level declaration name, rejecting duplicates across
    /// every kind and reserved builtins regardless of declaration order.
    fn register_top_name(
        &mut self,
        names: &mut std::collections::HashMap<String, DeclKind>,
        name: &str,
        kind: DeclKind,
        span: Span,
    ) -> Result<(), String> {
        if !self.prelude && RESERVED_BUILTINS.contains(&name) {
            return Err(self.err(span, &format!("'{name}' is a reserved builtin name")));
        }
        if let Some(prev) = names.get(name) {
            return Err(self.err(
                span,
                &format!(
                    "duplicate {} '{}': already declared as a {}",
                    kind.describe(),
                    name,
                    prev.describe()
                ),
            ));
        }
        names.insert(name.to_string(), kind);
        Ok(())
    }

    fn skip_newlines(&mut self) {
        while self.eat(TokenKind::Newline) {}
    }

    /// Each simple statement occupies its own line: there is no ';'.
    fn line_end(&mut self, after: &str) -> Result<(), String> {
        if self.is(&TokenKind::Eof) {
            return Ok(());
        }
        if !self.is(&TokenKind::Newline) {
            let found = describe(&self.peek().kind);
            return Err(self.err(
                self.peek().span,
                &format!(
                    "expected a newline {after}, found {found}; each statement goes on its own line"
                ),
            ));
        }
        self.skip_newlines();
        Ok(())
    }

    fn program(&mut self) -> Result<Program, String> {
        let mut functions = Vec::new();
        let mut consts = Vec::new();
        let mut records = Vec::new();
        let mut globals = Vec::new();
        let mut foreigns = Vec::new();
        let mut heap_decl: Option<(usize, Span)> = None;
        let mut top_names: std::collections::HashMap<String, DeclKind> =
            std::collections::HashMap::new();
        // Pre-register every record/union name in the file so fields can
        // point to records declared later through `pointer[Name]`.
        let mut k = self.pos;
        while k + 1 < self.tokens.len() {
            let kw = describe(&self.tokens[k].kind);
            if kw == "'record'" || kw == "'union'" {
                let sp = self.tokens[k + 1].span;
                let start = sp.start.min(self.source.len());
                let end = sp.end.min(self.source.len());
                if let Some(text) = self.source.get(start..end) {
                    let mut chars = text.chars();
                    if chars
                        .next()
                        .map_or(false, |c| c.is_ascii_alphabetic() || c == '_')
                        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
                    {
                        self.predeclared_records.insert(text.to_string());
                    }
                }
            }
            k += 1;
        }
        loop {
            self.skip_newlines();
            if self.is(&TokenKind::Eof) {
                break;
            }
            if let TokenKind::Ident(word) = &self.peek().kind {
                if word == "__lsg_begin_header" {
                    self.advance();
                    self.header_mode = true;
                    self.current_namespace = None;
                    self.skip_newlines();
                    continue;
                }
                if word == "__lsg_end_header" {
                    self.advance();
                    self.header_mode = false;
                    self.current_namespace = None;
                    self.skip_newlines();
                    continue;
                }
                if word == "namespace" {
                    if !self.header_mode {
                        return Err(self.err(
                            self.peek().span,
                            "a namespace may only be declared in a .lsgh header",
                        ));
                    }
                    let nstart = self.advance().span;
                    let (name, nspan) = self.take_ident("a namespace name")?;
                    if self.header_mode && self.current_namespace.is_some() {
                        return Err(self.err(nspan, "a header declares only one namespace"));
                    }
                    self.register_top_name(
                        &mut top_names,
                        &name,
                        DeclKind::Function,
                        nspan,
                    )?;
                    self.current_namespace = Some(name);
                    self.line_end("after the namespace declaration")?;
                    let _ = nstart;
                    continue;
                }
                if word == "global" {
                    if !self.header_mode {
                        return Err(self.err(
                            self.peek().span,
                            "a global declaration may only appear in a .lsgh header; use 'make' for a definition",
                        ));
                    }
                    let gstart = self.advance().span;
                    let (name, nspan) = self.take_ident("a global name")?;
                    self.expect(TokenKind::Colon, "':' and a type after the global name")?;
                    let ty = self.ty()?;
                    if ty == Type::Void {
                        return Err(self.err(gstart, "a global cannot have type 'nothing'"));
                    }
                    self.line_end("after the global declaration")?;
                    let top_name = match &self.current_namespace {
                        Some(ns) => format!("{ns}.{name}"),
                        None => name.clone(),
                    };
                    self.register_top_name(&mut top_names, &top_name, DeclKind::Global, gstart)?;
                    globals.push(GlobalItem {
                        name,
                        ty,
                        init: GlobalInit::Zero,
                        span: gstart.join(nspan),
                        declared: true,
                        namespace: self.current_namespace.clone(),
                    });
                    continue;
                }
            }
            if self.is(&TokenKind::Function) {
                return Err(self.err(
                    self.peek().span,
                    "use 'task' to declare a function",
                ));
            }
            if self.is(&TokenKind::Const) {
                let k = self.const_item()?;
                let top_name = match &k.namespace {
                    Some(ns) => format!("{ns}.{}", k.name),
                    None => k.name.clone(),
                };
                self.register_top_name(&mut top_names, &top_name, DeclKind::Const, k.span)?;
                consts.push(k);
                continue;
            }
            if self.is(&TokenKind::Heap) {
                let hstart = self.advance().span;
                if heap_decl.is_some() {
                    return Err(
                        self.err(hstart, "the program already declares a heap region")
                    );
                }
                let tok = self.peek().clone();
                let size = match tok.kind {
                    TokenKind::Int(v) if v > 0 => v as usize,
                    TokenKind::Int(_) => {
                        return Err(
                            self.err(tok.span, "the heap size must be greater than zero")
                        )
                    }
                    _ => {
                        return Err(self.err(
                            tok.span,
                            "expected the heap size in bytes after 'heap'",
                        ))
                    }
                };
                const MAX_HEAP: i64 = 64 * 1024 * 1024;
                if size as i64 > MAX_HEAP {
                    return Err(
                        self.err(tok.span, "heap too large (compiler limit: 64 MiB)")
                    );
                }
                self.advance();
                self.line_end("after the heap declaration")?;
                heap_decl = Some((size, hstart));
                continue;
            }
            if self.is(&TokenKind::Packed) {
                let pstart = self.advance().span;
                if self.is(&TokenKind::Record) || self.is(&TokenKind::Union) {
                    let is_union = self.is(&TokenKind::Union);
                    self.advance();
                    let def = self.record_item(pstart, is_union, true)?;
                    let kind = if is_union { DeclKind::Union } else { DeclKind::Record };
                    self.register_top_name(&mut top_names, &def.name, kind, def.span)?;
                    std::rc::Rc::make_mut(&mut self.records).insert(def.name.clone(), def.clone());
                    records.push(def);
                    continue;
                }
                return Err(self.err(
                    self.peek().span,
                    "'packed' must be followed by 'record' or 'union'",
                ));
            }
            if self.is(&TokenKind::Record) || self.is(&TokenKind::Union) {
                let is_union = self.is(&TokenKind::Union);
                let start = self.advance().span;
                let def = self.record_item(start, is_union, false)?;
                let kind = if is_union { DeclKind::Union } else { DeclKind::Record };
                self.register_top_name(&mut top_names, &def.name, kind, def.span)?;
                std::rc::Rc::make_mut(&mut self.records).insert(def.name.clone(), def.clone());
                records.push(def);
                continue;
            }
            if self.is(&TokenKind::Alias) {
                let start = self.advance().span;
                let (name, nspan) = self.take_ident("an alias name")?;
                self.expect(TokenKind::Assign, "'=' after the alias name")?;
                let ty = self.ty()?;
                // An alias that directly names an enum (or another enum
                // alias) keeps the enum identity for `Alias.member`.
                let enum_name = self.last_type_enum.clone();
                let alias_key = self.qualify_current(&name);
                self.register_top_name(&mut top_names, &alias_key, DeclKind::Alias, nspan)?;
                let size = type_tree_size(&ty);
                if size > MAX_ALIAS_TYPE_NODES {
                    return Err(self.err(
                        nspan,
                        &format!(
                            "alias '{name}' expands to {size} type nodes (compiler limit: {MAX_ALIAS_TYPE_NODES})"
                        ),
                    ));
                }
                let depth = type_tree_depth(&ty);
                if depth > MAX_TYPE_DEPTH {
                    return Err(self.err(
                        nspan,
                        &format!(
                            "alias '{name}' expands to a type nested {depth} levels deep (compiler limit: {MAX_TYPE_DEPTH})"
                        ),
                    ));
                }
                std::rc::Rc::make_mut(&mut self.aliases).insert(
                    alias_key,
                    AliasInfo {
                        ty,
                        depth,
                        size,
                        enum_name,
                    },
                );
                self.line_end("after the alias")?;
                let _ = start;
                continue;
            }
            if self.is(&TokenKind::Enum) {
                let start = self.advance().span;
                let def = self.enum_item(start)?;
                self.register_top_name(&mut top_names, &def.0, DeclKind::Enum, start)?;
                std::rc::Rc::make_mut(&mut self.enums).insert(def.0, def.1);
                continue;
            }
            if self.is(&TokenKind::Export) {
                let estart = self.advance().span;
                if !self.is(&TokenKind::Fn) {
                    return Err(self.err(self.peek().span, "'export' must be followed by 'task'"));
                }
                let mut f = self.function()?;
                f.exported = true;
                if f.name == "luasing_init" || f.name == "main" {
                    return Err(self.err(
                        f.span,
                        &format!(
                            "export task '{}' is reserved: the object file generates '{}' for the C boundary; rename the task",
                            f.name, f.name
                        ),
                    ));
                }
                self.check_c_boundary(&f, estart)?;
                self.register_top_name(&mut top_names, &f.name, DeclKind::Exported, f.span)?;
                functions.push(f);
                continue;
            }
            if self.is(&TokenKind::Foreign) {
                let f = self.foreign_item()?;
                self.register_top_name(&mut top_names, &f.name, DeclKind::Foreign, f.span)?;
                foreigns.push(f);
                continue;
            }
            if self.is(&TokenKind::Make) {
                let g = self.global_item()?;
                self.register_top_name(&mut top_names, &g.name, DeclKind::Global, g.span)?;
                globals.push(g);
                continue;
            }
            if let TokenKind::Reserved(w) = self.peek().kind {
                let span = self.peek().span;
                let hint = crate::lexer::old_keyword_hint(w).or_else(|| reserved_type_hint(w));
                return Err(self.err(
                    span,
                    &match hint {
                        Some(h) => format!("the word '{w}' is reserved; {h}"),
                        None => format!("the word '{w}' is reserved and cannot be used here"),
                    },
                ));
            }
            if !self.is(&TokenKind::Fn) {
                let t = self.peek();
                return Err(self.err(
                    t.span,
                    "only 'task' functions, 'const'/'make' declarations and type declarations are allowed at the top level",
                ));
            }
            let f = self.function()?;
            // A definition may complete a bodyless declaration from a
            // namespaced header included earlier in this translation unit.
            let implements_header = !f.declared
                && functions
                    .iter()
                    .any(|prev| prev.declared && prev.name == f.name);
            if !implements_header {
                // Bodyless namespace declarations are keyed by their qualified
                // name so two headers may declare the same raw task name in
                // different namespaces in one translation unit.
                let top_name = if f.declared {
                    match &f.namespace {
                        Some(ns) => format!("{ns}.{}", f.name),
                        None => f.name.clone(),
                    }
                } else {
                    f.name.clone()
                };
                self.register_top_name(&mut top_names, &top_name, DeclKind::Function, f.span)?;
            }
            functions.push(f);
        }
        if functions.is_empty() {
            return Err(format_message_without_source(
                "the program has no functions (missing 'task main')",
            ));
        }
        let mut program = Program {
            functions,
            consts,
            records,
            globals,
            foreigns,
            heap: heap_decl,
        };
        resolve_program_sizes(&mut program, &self.records);
        Ok(program)
    }

    fn signed_int_literal(&mut self, what: &str) -> Result<(i64, Span), String> {
        let tok = self.peek().clone();
        if self.eat(TokenKind::Minus) {
            let num = self.peek().clone();
            let v = match num.kind {
                TokenKind::Int(v) => {
                    self.advance();
                    match v.checked_neg() {
                        Some(n) => n,
                        None => return Err(self.err(num.span, "this integer literal does not fit in 64 bits")),
                    }
                }
                TokenKind::IntMin => {
                    self.advance();
                    i64::MIN
                }
                _ => return Err(self.err(num.span, "expected an integer literal after '-'")),
            };
            return Ok((v, tok.span.join(num.span)));
        }
        match tok.kind {
            TokenKind::Int(v) => {
                self.advance();
                Ok((v, tok.span))
            }
            TokenKind::IntMin => Err(self.err(
                tok.span,
                "9223372036854775808 does not fit in 64 bits; write -9223372036854775808",
            )),
            _ => Err(self.err(tok.span, &format!("expected {what}"))),
        }
    }

    fn integer_array_literal(&mut self, count: usize, what: &str) -> Result<Vec<i64>, String> {
        let start = self.peek().span;
        if self.eat(TokenKind::Zero) {
            return Ok(vec![0; count]);
        }
        self.expect(TokenKind::LBracket, "'[' or 'zero' for the array literal")?;
        let mut items = Vec::new();
        if !self.is(&TokenKind::RBracket) {
            loop {
                let (v, _) = self.signed_int_literal("an integer literal")?;
                items.push(v);
                if !self.eat(TokenKind::Comma) {
                    break;
                }
                if self.is(&TokenKind::RBracket) {
                    break;
                }
            }
        }
        self.expect(TokenKind::RBracket, "']' after the array literal")?;
        if items.len() != count {
            return Err(self.err(
                start,
                &format!("'{}' has {} element(s) but the type says {}", what, items.len(), count),
            ));
        }
        Ok(items)
    }

    /// `record Name` / `union Name` with `field: type` lines and `end`.
    fn record_item(&mut self, start: Span, is_union: bool, packed: bool) -> Result<RecordDef, String> {
        let (name, nspan) = self.take_ident(if is_union { "a union name" } else { "a record name" })?;
        let canonical = self.qualify_current(&name);
        if self.type_key_exists(&canonical) {
            return Err(self.err(nspan, &format!("duplicate type '{name}'")));
        }
        let kind = if is_union { "union" } else { "record" };
        self.line_end("after the type name")?;
        // Register an incomplete placeholder so a field can spell
        // `pointer[Name]`; by-value self references are rejected in ty().
        std::rc::Rc::make_mut(&mut self.records).insert(
            canonical.clone(),
            RecordDef {
                name: canonical.clone(),
                packed,
                is_union,
                fields: Vec::new(),
                size: 0,
                span: start,
            },
        );
        self.incomplete_records.insert(canonical.clone());
        let mut fields: Vec<FieldDef> = Vec::new();
        let mut offset = 0usize;
        let mut max_size = 0usize;
        let mut max_align = 1usize;
        let mut seen = std::collections::HashSet::new();
        loop {
            self.skip_newlines();
            if self.is(&TokenKind::End) {
                if self.token_text(1) == ":" {
                    return Err(self.err(
                        self.peek().span,
                        "the word 'end' is reserved and cannot be a field name",
                    ));
                }
                break;
            }
            let (fname, fspan) = self.take_ident("a field name")?;
            if !seen.insert(fname.clone()) {
                return Err(self.err(fspan, &format!("duplicate field '{fname}'")));
            }
            self.expect(TokenKind::Colon, "':' and a field type")?;
            let fty = self.ty()?;
            if fty == Type::Void {
                return Err(self.err(fspan, "a field cannot have type 'nothing'"));
            }
            let fsize = fty.byte_size().ok_or_else(|| self.err(fspan, "bad field type"))?;
            let falign = if packed {
                1
            } else if matches!(fty, Type::Struct(_, _) | Type::Ptr(_) | Type::Fn(_, _) | Type::Real | Type::Str | Type::IntArray(_)) {
                8
            } else if matches!(fty, Type::I32 | Type::U32) {
                4
            } else if matches!(fty, Type::I16 | Type::U16) {
                2
            } else {
                1
            };
            let too_large = format!(
                "{kind} '{name}' is too large (compiler limit: 16 MiB)"
            );
            let foff = if is_union {
                0
            } else {
                let rem = offset % falign;
                if rem != 0 {
                    offset = offset
                        .checked_add(falign - rem)
                        .ok_or_else(|| self.err(fspan, &too_large))?;
                }
                offset
            };
            fields.push(FieldDef {
                name: fname,
                ty: fty,
                offset: foff,
                span: fspan,
            });
            if fsize > MAX_RECORD_SIZE {
                return Err(self.err(fspan, &too_large));
            }
            if is_union {
                if fsize > max_size {
                    max_size = fsize;
                }
                if max_size > MAX_RECORD_SIZE {
                    return Err(self.err(fspan, &too_large));
                }
            } else {
                offset = offset
                    .checked_add(fsize)
                    .ok_or_else(|| self.err(fspan, &too_large))?;
                if offset > MAX_RECORD_SIZE {
                    return Err(self.err(fspan, &too_large));
                }
                if fsize > max_size {
                    max_size = fsize;
                }
            }
            if falign > max_align {
                max_align = falign;
            }
            self.line_end("after the field")?;
        }
        let end = self.expect(TokenKind::End, "'end' to close the type")?.span;
        if fields.is_empty() {
            return Err(self.err(start, "a record or union needs at least one field"));
        }
        let too_large = format!("{kind} '{name}' is too large (compiler limit: 16 MiB)");
        let mut size = if is_union { max_size } else { offset };
        if !packed && max_align > 1 {
            let rem = size % max_align;
            if rem != 0 {
                size = size
                    .checked_add(max_align - rem)
                    .ok_or_else(|| self.err(start, &too_large))?;
            }
        }
        if size > MAX_RECORD_SIZE {
            return Err(self.err(start, &too_large));
        }
        if size == 0 {
            size = 1;
        }
        self.incomplete_records.remove(&canonical);
        // Fill in the record's real size inside its own `pointer[Name]`
        // field types (also inside task types that mention it).
        for f in &mut fields {
            patch_record_size(&mut f.ty, &canonical, size);
        }
        Ok(RecordDef {
            name: canonical,
            packed,
            is_union,
            fields,
            size,
            span: start.join(end),
        })
    }

    /// `enum Name` with one member per line, optional `= integer`, `end`.
    fn enum_item(&mut self, start: Span) -> Result<(String, std::collections::HashMap<String, i64>), String> {
        let (name, nspan) = self.take_ident("an enum name")?;
        let canonical = self.qualify_current(&name);
        self.line_end("after the enum name")?;
        let mut vals = std::collections::HashMap::new();
        let mut next = 0i64;
        let mut next_overflow = false;
        loop {
            self.skip_newlines();
            if self.is(&TokenKind::End) {
                if self.token_text(1) == "=" {
                    return Err(self.err(
                        self.peek().span,
                        "the word 'end' is reserved and cannot be an enum member name",
                    ));
                }
                break;
            }
            let (mname, mspan) = self.take_ident("an enum member name")?;
            if vals.contains_key(&mname) {
                return Err(self.err(mspan, &format!("duplicate enum member '{mname}'")));
            }
            if self.eat(TokenKind::Assign) {
                let (v, _) = self.signed_int_literal("an integer value for the enum member")?;
                next = v;
                next_overflow = false;
                vals.insert(mname, v);
            } else {
                if next_overflow {
                    return Err(self.err(mspan, "enum value overflow"));
                }
                vals.insert(mname, next);
            }
            match next.checked_add(1) {
                Some(n) => next = n,
                None => next_overflow = true,
            }
            self.line_end("after the enum member")?;
        }
        let end = self.expect(TokenKind::End, "'end' to close the enum")?.span;
        if vals.is_empty() {
            return Err(self.err(start, "an enum needs at least one member"));
        }
        let _ = (nspan, end);
        Ok((canonical, vals))
    }

    fn parse_global_value(
        &mut self,
        ty: &Type,
        what: &str,
        enum_ty: Option<&str>,
        depth: usize,
    ) -> Result<GlobalInit, String> {
        if depth > MAX_DEPTH {
            return Err(self.err(
                self.peek().span,
                "global initializer is nested too deeply (compiler limit: 96)",
            ));
        }
        if self.eat(TokenKind::Zero) {
            return Ok(match ty {
                Type::Int
                | Type::I8
                | Type::I16
                | Type::I32
                | Type::I64
                | Type::U8
                | Type::U16
                | Type::U32
                | Type::U64 => GlobalInit::Integer(0),
                Type::Real => GlobalInit::Real(0.0),
                Type::Bool | Type::Byte => GlobalInit::Boolean(false),
                Type::Str => GlobalInit::Text(String::new()),
                Type::Ptr(_) | Type::Fn(_, _) => GlobalInit::Null,
                Type::Array(_) | Type::IntArray(_) | Type::Struct(_, _) => GlobalInit::Zero,
                Type::Void => return Err(self.err(self.peek().span, "a global cannot have type 'nothing'")),
            });
        }
        let tok = self.peek().clone();
        match ty {
            Type::I8 | Type::I16 | Type::I32 | Type::I64 | Type::U8 | Type::U16 | Type::U32
            | Type::U64 => {
                let (v, vspan) = self.signed_int_literal("an integer literal")?;
                let (lo, hi) = ty.fixed_range().unwrap();
                if (v as i128) < lo || (v as i128) > hi {
                    return Err(self.err(
                        vspan,
                        &format!(
                            "the literal {v} does not fit in {} (range {lo}..={hi})",
                            ty.name()
                        ),
                    ));
                }
                if self.eat(TokenKind::Comma) {
                    return Err(self.err(
                        vspan,
                        &format!("a {} value does not take a comma-separated list", ty.name()),
                    ));
                }
                Ok(GlobalInit::Integer(v))
            }
            Type::Int => {
                if let Some(ename) = enum_ty {
                    return Ok(GlobalInit::Integer(self.parse_enum_member(Some(ename))?));
                }
                if self.at_enum_member() {
                    return Ok(GlobalInit::Integer(self.parse_enum_member(None)?));
                }
                let (v, _) = self.signed_int_literal("an integer literal")?;
                Ok(GlobalInit::Integer(v))
            }
            Type::Real => {
                if self.eat(TokenKind::Minus) {
                    match self.peek().kind {
                        TokenKind::RealLit(v) => {
                            self.advance();
                            Ok(GlobalInit::Real(-v))
                        }
                        TokenKind::Int(v) => {
                            self.advance();
                            Ok(GlobalInit::Real(-(v as f64)))
                        }
                        _ => Err(self.err(tok.span, "expected a real literal")),
                    }
                } else {
                    match tok.kind {
                        TokenKind::RealLit(v) => {
                            self.advance();
                            Ok(GlobalInit::Real(v))
                        }
                        TokenKind::Int(v) => {
                            self.advance();
                            Ok(GlobalInit::Real(v as f64))
                        }
                        _ => Err(self.err(tok.span, "expected a real literal")),
                    }
                }
            }
            Type::Bool => {
                if self.eat(TokenKind::True) {
                    Ok(GlobalInit::Boolean(true))
                } else if self.eat(TokenKind::False) {
                    Ok(GlobalInit::Boolean(false))
                } else {
                    Err(self.err(tok.span, "expected 'true' or 'false'"))
                }
            }
            Type::Str => match tok.kind {
                TokenKind::Str(ref text) => {
                    self.advance();
                    Ok(GlobalInit::Text(text.clone()))
                }
                TokenKind::StrTemplate(parts) => {
                    let mut out = String::new();
                    for p in &parts {
                        match p {
                            crate::lexer::TemplatePart::Text(t) => out.push_str(t),
                            crate::lexer::TemplatePart::Expr { .. } => {
                                return Err(self.err(
                                    tok.span,
                                    "a template with {interpolations} is not a compile-time text literal",
                                ))
                            }
                        }
                    }
                    self.advance();
                    Ok(GlobalInit::Text(out))
                }
                _ => Err(self.err(tok.span, "expected a text literal")),
            },
            Type::Ptr(_) | Type::Fn(_, _) => {
                if self.eat(TokenKind::Null) {
                    Ok(GlobalInit::Null)
                } else {
                    Err(self.err(tok.span, "a global pointer needs 'null' or 'zero'"))
                }
            }
            Type::IntArray(n) => Ok(GlobalInit::IntArray(self.integer_array_literal(*n, what)?)),
            Type::Array(n) => {
                let items = self.integer_array_literal(*n, what)?;
                let mut bytes = Vec::with_capacity(*n);
                for v in items {
                    if !(0..=255).contains(&v) {
                        return Err(self.err(tok.span, "bytes[N] elements must be in 0..255"));
                    }
                    bytes.push(v as u8);
                }
                Ok(GlobalInit::ByteArray(bytes))
            }
            Type::Struct(rname, _) => {
                let (lit_name, lspan) = self.take_ident("a record name")?;
                let (lit_key, lit_span) = if self.eat(TokenKind::Dot) {
                    let (member, mspan) = self.take_ident("a record name after '.'")?;
                    (
                        self.resolve_qualified_type_key(&lit_name, &member),
                        lspan.join(mspan),
                    )
                } else if let Some(key) = self.resolve_type_key(&lit_name, lspan)? {
                    (key, lspan)
                } else {
                    (lit_name.clone(), lspan)
                };
                let actual = if lit_key == *rname {
                    lit_key
                } else if let Some(Type::Struct(r, _)) = self.aliases.get(&lit_key).map(|a| &a.ty) {
                    if r != rname {
                        return Err(self.err(lit_span, &format!("expected record {rname}")));
                    }
                    r.clone()
                } else {
                    return Err(self.err(lit_span, &format!("expected record {rname}")));
                };
                self.expect(TokenKind::LParen, "'(' after the record name")?;
                let def = self.records.get(rname).cloned().ok_or_else(|| self.err(lspan, "unknown record"))?;
                let want = if def.is_union { 1 } else { def.fields.len() };
                let mut args = Vec::new();
                if !self.is(&TokenKind::RParen) {
                    loop {
                        if args.len() >= want {
                            return Err(self.err(self.peek().span, "too many record initializer values"));
                        }
                        let fty = def.fields[args.len()].ty.clone();
                        let arg_span = self.peek().span;
                        match self.parse_global_value(&fty, what, None, depth + 1) {
                            Ok(v) => args.push(v),
                            Err(e) => {
                                if def.is_union && args.is_empty() {
                                    let first = &def.fields[0];
                                    return Err(self.err(
                                        arg_span,
                                        &format!(
                                            "initialize a union through its first field '{}' ({}) and assign another field afterwards",
                                            first.name,
                                            first.ty.name()
                                        ),
                                    ));
                                }
                                return Err(e);
                            }
                        }
                        if !self.eat(TokenKind::Comma) {
                            break;
                        }
                    }
                }
                self.expect(TokenKind::RParen, "')' after record initializer")?;
                if args.len() != want {
                    return Err(self.err(lspan, &format!("{} expects {} initializer value(s)", actual, want)));
                }
                Ok(GlobalInit::Record { name: rname.clone(), args })
            }
            _ => Err(self.err(tok.span, "unsupported global initializer type")),
        }
    }

    /// Top-level mutable global: `make NAME: type = literal`.
    fn global_item(&mut self) -> Result<GlobalItem, String> {
        let start = self.expect(TokenKind::Make, "'make'")?.span;
        let (name, nspan) = self.take_ident("a global name")?;
        self.expect(TokenKind::Colon, "':' and a type after the global name")?;
        let ty = self.ty()?;
        let enum_ty = self.last_type_enum.clone();
        if ty == Type::Void {
            return Err(self.err(start, "a global cannot have type 'nothing'"));
        }
        self.expect(TokenKind::Assign, "'=' and a literal value")?;
        let init = self.parse_global_value(&ty, &name, enum_ty.as_deref(), 0)?;
        self.line_end("after the global")?;
        Ok(GlobalItem {
            name,
            ty,
            init,
            span: start.join(nspan),
            declared: false,
            namespace: None,
        })
    }

    /// Reject signature shapes the C ABI v1 boundary does not allow
    /// (`docs/abi-c-v1.md`): records and arrays by value, and callbacks
    /// (task-pointer parameters or returns), which need the trampoline of a
    /// later phase.
    fn check_c_boundary(&self, f: &Function, decl_span: Span) -> Result<(), String> {
        for p in &f.params {
            if let Some(msg) = c_boundary_type_error(&p.ty) {
                return Err(self.err(p.span, msg));
            }
            if p.mutable && p.ty == Type::Bool {
                return Err(self.err(
                    p.span,
                    "a `mut` boolean cannot cross the C ABI boundary; use a `pointer` or an `integer` out-parameter",
                ));
            }
        }
        if let Some(msg) = c_boundary_type_error(&f.ret) {
            return Err(self.err(decl_span, msg));
        }
        Ok(())
    }

    /// `foreign "dll" task name(params) -> type` (Windows DLL import) or
    /// `foreign task name(params) -> type` (external symbol resolved by the
    /// linker, object mode only): external C-ABI function.
    fn foreign_item(&mut self) -> Result<ForeignItem, String> {
        let start = self.expect(TokenKind::Foreign, "'foreign'")?.span;
        let dll_tok = self.peek().clone();
        let dll = match &dll_tok.kind {
            TokenKind::Str(s) => {
                self.advance();
                if s.is_empty() {
                    return Err(self.err(
                        dll_tok.span,
                        "the DLL name after 'foreign' cannot be empty",
                    ));
                }
                Some(s.clone())
            }
            TokenKind::Fn => None,
            _ => {
                return Err(self.err(
                    dll_tok.span,
                    "expected a quoted DLL name or 'task' after 'foreign'",
                ))
            }
        };
        if dll.is_some() {
            self.expect(TokenKind::Fn, "'task' after the DLL name")?;
        } else {
            self.advance();
        }
        let (name, nspan) = self.take_ident("a foreign task name")?;
        if RESERVED_BUILTINS.contains(&name.as_str()) {
            return Err(self.err(nspan, &format!("'{}' is a reserved builtin name", name)));
        }
        self.expect(TokenKind::LParen, "'(' after the foreign task name")?;
        let mut params = Vec::new();
        let mut seen_params = std::collections::HashSet::new();
        if !self.is(&TokenKind::RParen) {
            loop {
                let mut_span = self.peek().span;
                let mutable = self.eat(TokenKind::Mut);
                if mutable
                    && dll
                        .as_deref()
                        .is_some_and(|name| !is_linux_shared_library(name))
                {
                    return Err(self.err(
                        mut_span,
                        "'mut' is not supported on foreign \"dll\" tasks; declare a pointer parameter instead",
                    ));
                }
                let (pname, pspan) = self.take_ident("a parameter name")?;
                if !seen_params.insert(pname.clone()) {
                    return Err(self.err(pspan, &format!("duplicate parameter '{pname}'")));
                }
                self.reject_type_name_conflict(&pname, pspan)?;
                self.expect(TokenKind::Colon, "':' before the parameter type")?;
                let ty = self.ty()?;
                if matches!(ty, Type::Struct(_, _) | Type::Array(_) | Type::IntArray(_)) {
                    return Err(self.err(
                        pspan,
                        "foreign parameters support integer, real, boolean, text and pointer types",
                    ));
                }
                if ty.is_fixed_int() {
                    return Err(self.err(
                        pspan,
                        "a fixed-width integer cannot cross the C ABI v1 boundary; cast it to 'integer' at the boundary",
                    ));
                }
                if ty == Type::Void {
                    return Err(self.err(pspan, "a parameter cannot have type 'nothing'"));
                }
                if mutable && ty == Type::Bool {
                    return Err(self.err(
                        pspan,
                        "a `mut` boolean cannot cross the C ABI boundary; use a `pointer` or an `integer` out-parameter",
                    ));
                }
                if let Type::Fn(cb_params, cb_ret) = &ty {
                    for (ct, is_mut) in cb_params {
                        if matches!(
                            ct,
                            Type::Struct(_, _)
                                | Type::Array(_)
                                | Type::IntArray(_)
                                | Type::Fn(_, _)
                                | Type::Void
                        ) {
                            return Err(self.err(
                                pspan,
                                "callback parameters support integer, real, boolean, text and pointer types",
                            ));
                        }
                        if *is_mut && *ct == Type::Bool {
                            return Err(self.err(
                                pspan,
                                "a `mut` boolean cannot cross the C ABI boundary; use a `pointer` or an `integer` out-parameter",
                            ));
                        }
                    }
                    if matches!(
                        **cb_ret,
                        Type::Struct(_, _)
                            | Type::Array(_)
                            | Type::IntArray(_)
                            | Type::Fn(_, _)
                    ) {
                        return Err(self.err(
                            pspan,
                            "callback return types support integer, real, boolean, text, pointer or nothing",
                        ));
                    }
                }
                params.push(Param { name: pname, ty, mutable, span: pspan });
                if params.len() > MAX_PARAMS {
                    return Err(self.err(
                        pspan,
                        &format!("at most {MAX_PARAMS} parameters per foreign task"),
                    ));
                }
                if !self.eat(TokenKind::Comma) {
                    break;
                }
                if self.is(&TokenKind::RParen) {
                    break;
                }
            }
        }
        self.expect(TokenKind::RParen, "')'")?;
        let mut ret = Type::Void;
        if self.eat(TokenKind::Arrow) {
            ret = self.ty()?;
            if matches!(ret, Type::Struct(_, _) | Type::Array(_) | Type::IntArray(_)) {
                return Err(self.err(
                    start,
                    "foreign return types support integer, real, boolean, text, pointer or nothing",
                ));
            }
            if ret.is_fixed_int() {
                return Err(self.err(
                    start,
                    "a fixed-width integer cannot cross the C ABI v1 boundary; cast it to 'integer' at the boundary",
                ));
            }
            if matches!(ret, Type::Fn(_, _)) {
                return Err(self.err(
                    start,
                    "a foreign task cannot return a task-pointer; callbacks go from Luasing to C as foreign parameters",
                ));
            }
        }
        self.line_end("after the foreign task declaration")?;
        Ok(ForeignItem {
            dll,
            name,
            params,
            ret,
            span: start,
        })
    }

    /// `const NAME: type = literal` at the top level.
    ///
    /// The value has to be a literal: a constant is folded into every use, so
    /// it can never depend on another constant, on a function or on anything
    /// that happens at run time.
    fn const_item(&mut self) -> Result<ConstItem, String> {
        let start = self.expect(TokenKind::Const, "'const'")?.span;
        let (name, nspan) = self.take_ident("a constant name")?;
        self.expect(TokenKind::Colon, "':' and a type after the constant name")?;
        let ty = self.ty()?;
        let enum_ty = self.last_type_enum.clone();
        if ty == Type::Void {
            return Err(self.err(start, "a constant cannot have type 'nothing'"));
        }
        self.expect(TokenKind::Assign, "'=' and a literal value")?;
        let tok = self.peek().clone();
        let value = if ty.is_fixed_int() {
            let (v, vspan) = self.signed_int_literal("an integer literal")?;
            let (lo, hi) = ty.fixed_range().unwrap();
            if (v as i128) < lo || (v as i128) > hi {
                return Err(self.err(
                    vspan,
                    &format!("the literal {v} does not fit in {} (range {lo}..={hi})", ty.name()),
                ));
            }
            ConstValue::Integer(v)
        } else if ty == Type::Int && enum_ty.is_some() {
            ConstValue::Integer(self.parse_enum_member(enum_ty.as_deref())?)
        } else if ty == Type::Int && self.at_enum_member() {
            ConstValue::Integer(self.parse_enum_member(None)?)
        } else {
        match (&ty, &tok.kind) {
            (Type::Int, TokenKind::Int(v)) => {
                self.advance();
                ConstValue::Integer(*v)
            }
            (Type::Int, TokenKind::IntMin) => {
                return Err(self.err(
                    tok.span,
                    "9223372036854775808 does not fit in 64 bits; write -9223372036854775808 for the minimum integer",
                ))
            }
            (Type::Int, TokenKind::Minus) => {
                self.advance();
                let num = self.peek().clone();
                match num.kind {
                    TokenKind::Int(v) => {
                        self.advance();
                        match v.checked_neg() {
                            Some(n) => ConstValue::Integer(n),
                            None => {
                                return Err(self.err(
                                    num.span,
                                    "this integer literal does not fit in 64 bits",
                                ))
                            }
                        }
                    }
                    TokenKind::IntMin => {
                        self.advance();
                        ConstValue::Integer(i64::MIN)
                    }
                    _ => {
                        return Err(self.err(
                            num.span,
                            "expected an integer literal after '-'",
                        ))
                    }
                }
            }
            (Type::Bool, TokenKind::True) => {
                self.advance();
                ConstValue::Boolean(true)
            }
            (Type::Bool, TokenKind::False) => {
                self.advance();
                ConstValue::Boolean(false)
            }
            (Type::Str, TokenKind::StrTemplate(parts)) => {
                let mut out = String::new();
                for p in parts {
                    match p {
                        crate::lexer::TemplatePart::Text(t) => out.push_str(t),
                        crate::lexer::TemplatePart::Expr { .. } => {
                            return Err(self.err(
                                tok.span,
                                "a template with {interpolations} is not a compile-time text literal",
                            ))
                        }
                    }
                }
                self.advance();
                ConstValue::Text(out)
            }
            (Type::Str, TokenKind::Str(s)) => {
                let s = s.clone();
                self.advance();
                ConstValue::Text(s)
            }
            (Type::IntArray(n), TokenKind::Zero) => {
                self.advance();
                ConstValue::IntArray(vec![0; *n])
            }
            (Type::IntArray(n), TokenKind::LBracket) => {
                self.advance();
                let mut items = Vec::new();
                if !self.is(&TokenKind::RBracket) {
                    loop {
                        let it = self.peek().clone();
                        let neg = self.eat(TokenKind::Minus);
                        let v = match self.peek().kind {
                            TokenKind::Int(v) => v,
                            TokenKind::IntMin if neg => i64::MIN,
                            _ => {
                                return Err(self.err(
                                    self.peek().span,
                                    "expected an integer literal in the constant array",
                                ))
                            }
                        };
                        let vspan = self.peek().span;
                        self.advance();
                        let v = if neg && v != i64::MIN {
                            match v.checked_neg() {
                                Some(n) => n,
                                None => {
                                    return Err(self.err(
                                        it.span,
                                        "this integer literal does not fit in 64 bits",
                                    ))
                                }
                            }
                        } else {
                            v
                        };
                        let _ = vspan;
                        items.push(v);
                        if !self.eat(TokenKind::Comma) {
                            break;
                        }
                    }
                }
                self.expect(TokenKind::RBracket, "']' after the constant array")?;
                if items.len() != *n {
                    return Err(self.err(
                        tok.span,
                        &format!(
                            "'{}' has {} element(s) but the type says {}",
                            name,
                            items.len(),
                            n
                        ),
                    ));
                }
                ConstValue::IntArray(items)
            }
            (Type::Array(_), _) => {
                return Err(self.err(
                    tok.span,
                    "constants of type 'bytes[N]' are not supported; use an integer[N] or text constant",
                ))
            }
            (Type::Real, _) => {
                return Err(self.err(
                    tok.span,
                    "constants of type 'real' are not supported; use an integer, boolean, text or integer[N] constant",
                ))
            }
            _ => {
                let supported = matches!(
                    ty,
                    Type::Int | Type::Bool | Type::Str | Type::IntArray(_)
                );
                if !supported {
                    return Err(self.err(
                        tok.span,
                        &format!(
                            "constants of type '{}' are not supported; use an integer, boolean, text or integer[N] constant",
                            ty.name()
                        ),
                    ));
                }
                let hint = match &ty {
                    Type::Int => "an integer literal or Enum.member".to_string(),
                    Type::Bool => "'true' or 'false'".to_string(),
                    Type::Str => "a text literal".to_string(),
                    Type::IntArray(n) => format!("an integer array literal with {n} elements"),
                    _ => unreachable!(),
                };
                return Err(self.err(
                    tok.span,
                    &format!("the value of a '{}' constant must be {}", ty.name(), hint),
                ));
            }
        }
        };
        let end = self.tokens[self.pos.saturating_sub(1).min(self.tokens.len() - 1)].span;
        self.line_end("after the constant")?;
        Ok(ConstItem {
            name,
            ty,
            value,
            span: start.join(end).join(nspan),
            namespace: self.current_namespace.clone(),
        })
    }

    fn function(&mut self) -> Result<Function, String> {
        let start = self.expect(TokenKind::Fn, "'task'")?.span;
        let (name, nspan) = self.take_ident("a task name")?;
        if !self.prelude && RESERVED_BUILTINS.contains(&name.as_str()) {
            return Err(self.err(nspan, &format!("'{}' is a reserved builtin name", name)));
        }
        self.expect(TokenKind::LParen, "'(' after the function name")?;
        let mut params = Vec::new();
        if !self.is(&TokenKind::RParen) {
            loop {
                let mutable = self.eat(TokenKind::Mut);
                let (pname, pspan) = self.take_ident("a parameter name")?;
                self.reject_type_name_conflict(&pname, pspan)?;
                self.expect(TokenKind::Colon, "':' before the parameter type")?;
                let ty = self.ty()?;
                if ty == Type::Void {
                    return Err(self.err(pspan, "a parameter cannot have type 'nothing'"));
                }
                if mutable && matches!(ty, Type::Struct(_, _)) {
                    return Err(self.err(
                        pspan,
                        "'mut' records are not supported; pass a pointer[RecordName] to share a record",
                    ));
                }
                if mutable && ty == Type::Str {
                    return Err(self.err(
                        pspan,
                        "'mut' text parameters are not supported; \
                         use a 'bytes[N]' buffer to write text back",
                    ));
                }
                params.push(Param {
                    name: pname,
                    ty,
                    mutable,
                    span: pspan,
                });
                if params.len() > MAX_PARAMS {
                    return Err(self.err(
                        pspan,
                        &format!("at most {MAX_PARAMS} parameters per function (Luasing x86-64 ABI)"),
                    ));
                }
                if !self.eat(TokenKind::Comma) {
                    break;
                }
                if self.is(&TokenKind::RParen) {
                    break;
                }
            }
        }
        self.expect(TokenKind::RParen, "')'")?;
        let mut ret = Type::Void;
        if self.eat(TokenKind::Arrow) {
            ret = self.ty()?;
        }
        self.line_end("after the function header")?;
        if self.header_mode {
            let starts_next_item = matches!(
                &self.peek().kind,
                TokenKind::Fn
                    | TokenKind::Const
                    | TokenKind::Record
                    | TokenKind::Union
                    | TokenKind::Enum
                    | TokenKind::Alias
                    | TokenKind::Foreign
                    | TokenKind::Eof
            ) || matches!(
                &self.peek().kind,
                TokenKind::Ident(word)
                    if matches!(
                        word.as_str(),
                        "namespace" | "global" | "__lsg_end_header"
                    )
            );
            if !starts_next_item {
                return Err(self.err(
                    self.peek().span,
                    "a library header cannot contain a task body",
                ));
            }
            return Ok(Function {
                name,
                params,
                ret,
                body: Block {
                    statements: Vec::new(),
                    span: start,
                },
                span: start,
                from_prelude: self.prelude,
                exported: false,
                declared: true,
                namespace: self.current_namespace.clone(),
            });
        }
        let body = self.block_until(&[TokenKind::End])?;
        let end = self
            .expect(TokenKind::End, "'end' to close the task")?
            .span;
        Ok(Function {
            name,
            params,
            ret,
            body,
            span: start.join(end),
            from_prelude: self.prelude,
            exported: false,
            declared: false,
            namespace: None,
        })
    }

    /// True when the record `target` (a record name predeclared in this file
    /// that has not been parsed yet) reaches `current` through by-value
    /// fields, directly or through other not-yet-defined records. Only the
    /// tokens from the current position on are scanned: a record that is
    /// already fully parsed cannot hold a by-value field of a record that is
    /// still incomplete, because that reference was rejected when it was
    /// parsed.
    fn forward_value_cycle(&self, target: &str, current: &str) -> bool {
        let toks = &self.tokens;
        let token_text = |idx: usize| -> &'a str {
            let sp = toks[idx].span;
            let start = sp.start.min(self.source.len());
            let end = sp.end.min(self.source.len());
            &self.source[start..end]
        };
        // record name -> names it contains by value
        let mut deps: std::collections::HashMap<String, std::collections::HashSet<String>> =
            std::collections::HashMap::new();
        let mut i = self.pos;
        while i + 1 < toks.len() {
            let kw = describe(&toks[i].kind);
            if kw != "'record'" && kw != "'union'" {
                i += 1;
                continue;
            }
            let name = token_text(i + 1).to_string();
            let mut set = std::collections::HashSet::new();
            let mut depth = 0usize;
            let mut j = i + 2;
            while j < toks.len() {
                let kind = &toks[j].kind;
                if matches!(kind, TokenKind::End) && depth == 0 {
                    break;
                }
                if matches!(kind, TokenKind::LParen | TokenKind::LBracket) {
                    depth += 1;
                } else if matches!(kind, TokenKind::RParen | TokenKind::RBracket) {
                    depth = depth.saturating_sub(1);
                } else if depth == 0 {
                    // The field name is followed by ':' and is not a type.
                    let field_name = matches!(
                        toks.get(j + 1).map(|t| &t.kind),
                        Some(TokenKind::Colon)
                    );
                    if !field_name {
                        let txt = token_text(j);
                        if self.predeclared_records.contains(txt) || txt == current {
                            set.insert(txt.to_string());
                        }
                    }
                }
                j += 1;
            }
            deps.insert(name, set);
            i = j + 1;
        }
        // Walk the by-value graph from `target`.
        let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
        let mut stack: Vec<&str> = vec![target];
        while let Some(name) = stack.pop() {
            if name == current {
                return true;
            }
            if !seen.insert(name) {
                continue;
            }
            if let Some(next) = deps.get(name) {
                for dep in next {
                    stack.push(dep.as_str());
                }
            }
        }
        false
    }

    fn ty(&mut self) -> Result<Type, String> {
        if self.type_depth >= MAX_TYPE_DEPTH {
            return Err(self.err(
                self.peek().span,
                "type is nested too deeply (compiler limit: 64)",
            ));
        }
        self.type_depth += 1;
        let result = self.ty_inner();
        self.type_depth -= 1;
        result
    }

    /// Header namespace for a qualifier, following include aliases.
    fn namespace_actual(&self, name: &str) -> String {
        self.namespace_aliases
            .get(name)
            .cloned()
            .unwrap_or_else(|| name.to_string())
    }

    /// Canonical identity of a type declared in the current header namespace.
    fn qualify_current(&self, raw: &str) -> String {
        match &self.current_namespace {
            Some(ns) => format!("{ns}.{raw}"),
            None => raw.to_string(),
        }
    }

    fn type_key_exists(&self, key: &str) -> bool {
        self.records.contains_key(key)
            || self.aliases.contains_key(key)
            || self.enums.contains_key(key)
    }

    /// Canonical keys for an unqualified type name, including the global
    /// spelling and every namespace that declares it.
    fn type_name_candidates(&self, raw: &str) -> Vec<String> {
        let suffix = format!(".{raw}");
        let mut found: Vec<String> = Vec::new();
        for key in self
            .records
            .keys()
            .chain(self.aliases.keys())
            .chain(self.enums.keys())
        {
            if key == raw || key.ends_with(&suffix) {
                if !found.contains(key) {
                    found.push(key.clone());
                }
            }
        }
        found.sort();
        found
    }

    /// Resolve a type name written in source. Qualified names (`alpha.Vector`)
    /// always use that namespace; an unqualified name prefers the current
    /// header namespace, then a global declaration, then a unique included
    /// namespace, and is ambiguous when two included namespaces declare it.
    fn resolve_type_key(&self, raw: &str, span: Span) -> Result<Option<String>, String> {
        if let Some(ns) = &self.current_namespace {
            let own = format!("{ns}.{raw}");
            if self.type_key_exists(&own) {
                return Ok(Some(own));
            }
        }
        if self.type_key_exists(raw) {
            return Ok(Some(raw.to_string()));
        }
        let candidates: Vec<String> = self
            .type_name_candidates(raw)
            .into_iter()
            .filter(|k| k != raw && k.ends_with(&format!(".{raw}")))
            .collect();
        match candidates.as_slice() {
            [] => Ok(None),
            [one] => Ok(Some(one.clone())),
            many => Err(self.err(
                span,
                &format!(
                    "type '{raw}' is ambiguous because included headers declare it in: {}; qualify it with one of: {}",
                    many.join(", "),
                    many.join(", ")
                ),
            )),
        }
    }

    /// Canonical key for a qualified type name (`ns.Name` or an include alias).
    fn resolve_qualified_type_key(&self, ns: &str, name: &str) -> String {
        format!("{}.{}", self.namespace_actual(ns), name)
    }

    /// Canonical enum name for an enum or enum alias written as `name`.
    fn enum_target(&self, name: &str) -> Option<String> {
        let key = self
            .resolve_type_key(name, self.peek().span)
            .ok()
            .flatten()
            .unwrap_or_else(|| name.to_string());
        self.resolved_enum_target(&key)
    }

    /// Canonical enum name for an enum or enum alias written as `ns.Name`.
    fn qualified_enum_target(&self, ns: &str, name: &str) -> Option<String> {
        let key = self.resolve_qualified_type_key(ns, name);
        self.resolved_enum_target(&key)
    }

    fn resolved_enum_target(&self, key: &str) -> Option<String> {
        if self.enums.contains_key(key) {
            Some(key.to_string())
        } else {
            self.aliases.get(key).and_then(|a| a.enum_name.clone())
        }
    }

    /// True when the next tokens are `Enum.member` or
    /// `namespace.Enum.member` naming an enum (or an enum alias), without
    /// consuming anything.
    fn at_enum_member(&self) -> bool {
        let Some(TokenKind::Ident(n)) = self.tokens.get(self.pos).map(|t| &t.kind) else {
            return false;
        };
        if !matches!(
            self.tokens.get(self.pos + 1).map(|t| &t.kind),
            Some(TokenKind::Dot)
        ) {
            return false;
        }
        if self.enum_target(n).is_some() {
            return true;
        }
        if let Some(TokenKind::Ident(m)) = self.tokens.get(self.pos + 2).map(|t| &t.kind) {
            if matches!(
                self.tokens.get(self.pos + 3).map(|t| &t.kind),
                Some(TokenKind::Dot)
            ) {
                return self.qualified_enum_target(n, m).is_some();
            }
        }
        false
    }

    /// Parse `Enum.member` (or `Alias.member`) and return its value. When
    /// `expected_enum` is given, the written enum must be that one.
    fn parse_enum_member(&mut self, expected_enum: Option<&str>) -> Result<i64, String> {
        let (ename, espan) = match self.take_ident("an enum name") {
            Ok(v) => v,
            Err(_) => {
                let span = self.peek().span;
                let want = expected_enum.unwrap_or("Enum");
                return Err(self.err(
                    span,
                    &format!("expected a member of enum '{want}' like '{want}.<member>'"),
                ));
            }
        };
        let mut target = self.enum_target(&ename);
        let mut written = ename.clone();
        if target.is_none()
            && matches!(self.peek().kind, TokenKind::Dot)
            && matches!(
                self.tokens.get(self.pos + 1).map(|t| &t.kind),
                Some(TokenKind::Ident(_))
            )
            && matches!(
                self.tokens.get(self.pos + 2).map(|t| &t.kind),
                Some(TokenKind::Dot)
            )
        {
            self.advance();
            let (base, _) = self.take_ident("an enum name")?;
            written = format!("{ename}.{base}");
            target = self.qualified_enum_target(&ename, &base);
        }
        match (target.as_deref(), expected_enum) {
            (Some(t), Some(want)) if t != want => {
                return Err(self.err(
                    espan,
                    &format!("expected a member of enum '{want}' but got '{written}'"),
                ))
            }
            (None, Some(want)) => {
                return Err(self.err(
                    espan,
                    &format!("expected a member of enum '{want}' like '{want}.<member>'"),
                ))
            }
            (None, None) => {
                return Err(self.err(espan, &format!("unknown enum '{written}'")))
            }
            _ => {}
        }
        self.expect(TokenKind::Dot, "'.' after the enum name")?;
        let (member, mspan) = self.take_ident("an enum member")?;
        let target = target.unwrap();
        match self.enums.get(&target).and_then(|m| m.get(&member)) {
            Some(v) => Ok(*v),
            None => Err(self.err(mspan, &format!("unknown enum value {ename}.{member}"))),
        }
    }

    /// True when a top-level type with `name` appears later in the token
    /// stream (used for the forward-type diagnostic).
    fn future_type_defined(&self, name: &str) -> bool {
        let mut k = self.pos;
        while k + 1 < self.tokens.len() {
            if matches!(
                self.tokens[k].kind,
                TokenKind::Record
                    | TokenKind::Union
                    | TokenKind::Alias
                    | TokenKind::Enum
            ) {
                if let TokenKind::Ident(n) = &self.tokens[k + 1].kind {
                    if n == name {
                        return true;
                    }
                }
            }
            k += 1;
        }
        false
    }

    fn ty_inner(&mut self) -> Result<Type, String> {
        self.last_type_enum = None;
        if let TokenKind::Ident(name) = &self.peek().kind {
            if let Some(ft) = Type::fixed_from_name(name) {
                self.advance();
                return Ok(ft);
            }
        }
        if let TokenKind::Reserved(w) = self.peek().kind {
            let span = self.peek().span;
            return Err(match reserved_type_hint(w) {
                Some(h) => self.err(span, h),
                None => self.err(
                    span,
                    &format!("'{w}' is a reserved word and cannot be used as a type"),
                ),
            });
        }
        if self.eat(TokenKind::Integer) {
            // `integer[N]` is a stack array of 64-bit integers.
            if self.eat(TokenKind::LBracket) {
                let count_tok = self.advance();
                let count = match count_tok.kind {
                    TokenKind::Int(v) if v > 0 => v as usize,
                    TokenKind::Int(_) => {
                        return Err(
                            self.err(count_tok.span, "the array size must be greater than zero")
                        )
                    }
                    _ => {
                        return Err(self.err(
                            count_tok.span,
                            "expected an integer literal as the 'integer[N]' size",
                        ))
                    }
                };
                self.expect(TokenKind::RBracket, "']' after the array size")?;
                if count > MAX_INT_ARRAY {
                    return Err(self.err(
                        count_tok.span,
                        "array too large (maximum 131072 integers, 1 MiB)",
                    ));
                }
                return Ok(Type::IntArray(count));
            }
            return Ok(Type::Int);
        }
        if self.eat(TokenKind::Real) {
            return Ok(Type::Real);
        }
        if self.eat(TokenKind::Boolean) {
            return Ok(Type::Bool);
        }
        if self.eat(TokenKind::Text) {
            return Ok(Type::Str);
        }
        if self.eat(TokenKind::Nothing) {
            return Ok(Type::Void);
        }
        if self.eat(TokenKind::Pointer) {
            // `pointer` is a raw byte pointer (`pointer[bytes]`).
            if !self.eat(TokenKind::LBracket) {
                return Ok(Type::Ptr(Box::new(Type::Byte)));
            }
            if self.eat(TokenKind::Bytes) {
                self.expect(TokenKind::RBracket, "']' after the pointer element type")?;
                return Ok(Type::Ptr(Box::new(Type::Byte)));
            }
            let was_pointer_target = self.pointer_target;
            self.pointer_target = true;
            let inner_span = self.peek().span;
            let inner = self.ty();
            self.pointer_target = was_pointer_target;
            let inner = inner?;
            self.last_type_enum = None;
            self.expect(TokenKind::RBracket, "']' after the pointer element type")?;
            if inner == Type::Void {
                return Err(self.err(
                    inner_span,
                    "a pointer cannot point to 'nothing'",
                ));
            }
            if inner.is_array() {
                return Err(self.err(
                    inner_span,
                    "a pointer cannot point to a whole array; use 'pointer' for raw bytes or 'pointer[integer]'",
                ));
            }
            return Ok(Type::Ptr(Box::new(inner)));
        }
        if self.is(&TokenKind::Bytes) {
            let bytes_span = self.peek().span;
            self.advance();
            if !self.eat(TokenKind::LBracket) {
                return Err(self.err(
                    bytes_span,
                    "the 'bytes of N' syntax was removed; use 'bytes[N]'",
                ));
            }
            let count_tok = self.advance();
            let count = match count_tok.kind {
                TokenKind::Int(v) if v > 0 => v as usize,
                TokenKind::Int(_) => {
                    return Err(self.err(count_tok.span, "the array size must be greater than zero"))
                }
                _ => {
                    return Err(self.err(
                        count_tok.span,
                        "expected an integer literal as the 'bytes[N]' size",
                    ))
                }
            };
            self.expect(TokenKind::RBracket, "']' after the array size")?;
            if count > MAX_ARRAY {
                return Err(self.err(count_tok.span, "array too large (maximum 1 MiB of bytes)"));
            }
            return Ok(Type::Array(count));
        }
        if self.is(&TokenKind::Of) || self.is(&TokenKind::All) {
            return Err(self.err(
                self.peek().span,
                "the old 'bytes of N'/'all' syntax was removed; use 'bytes[N]' and 'zero'",
            ));
        }
        if self.eat(TokenKind::Fn) {
            // Function pointer type: task(integer, text) -> boolean
            let was_pointer_target = self.pointer_target;
            self.pointer_target = false;
            self.expect(TokenKind::LParen, "'(' after 'task' in a function type")?;
            // `task(mut integer)` is the type of a task whose parameter is
            // passed by address and written back to; `task(integer)` is the
            // value-passing one. The flag is part of the type.
            let mut params = Vec::new();
            if !self.is(&TokenKind::RParen) {
                loop {
                    let pspan = self.peek().span;
                    let is_mut = self.eat(TokenKind::Mut);
                    let pty = self.ty()?;
                    if pty == Type::Void {
                        return Err(self.err(pspan, "a parameter cannot have type 'nothing'"));
                    }
                    if is_mut && matches!(pty, Type::Struct(_, _)) {
                        return Err(self.err(pspan, "'mut' records are not supported"));
                    }
                    params.push((pty, is_mut));
                    if params.len() > MAX_PARAMS {
                        return Err(self.err(
                            pspan,
                            &format!("at most {MAX_PARAMS} parameters per task type"),
                        ));
                    }
                    if !self.eat(TokenKind::Comma) {
                        break;
                    }
                    if self.is(&TokenKind::RParen) {
                        break;
                    }
                }
            }
            self.expect(TokenKind::RParen, "')' after function type parameters")?;
            let mut ret = Type::Void;
            if self.eat(TokenKind::Arrow) {
                let rspan = self.peek().span;
                ret = self.ty()?;
                if ret.is_array() {
                    return Err(self.err(
                        rspan,
                        "a task type cannot return an array; return an 'integer' or use a 'mut' array parameter",
                    ));
                }
            }
            self.pointer_target = was_pointer_target;
            self.last_type_enum = None;
            return Ok(Type::Fn(params, Box::new(ret)));
        }
        if let TokenKind::Ident(name) = self.peek().kind.clone() {
            let dotted = matches!(
                (
                    self.tokens.get(self.pos + 1).map(|t| &t.kind),
                    self.tokens.get(self.pos + 2).map(|t| &t.kind),
                ),
                (Some(TokenKind::Dot), Some(TokenKind::Ident(_)))
            );
            let (key, display, qualifier) = if dotted {
                let member = match self.tokens[self.pos + 2].kind.clone() {
                    TokenKind::Ident(m) => m,
                    _ => unreachable!(),
                };
                let key = self.resolve_qualified_type_key(&name, &member);
                (
                    Some(key.clone()),
                    format!("{name}.{member}"),
                    Some((key, member)),
                )
            } else {
                let span = self.peek().span;
                match self.resolve_type_key(&name, span)? {
                    Some(key) => (Some(key), name.clone(), None),
                    None => (None, name.clone(), None),
                }
            };
            if let Some(key) = key {
                if self.type_key_exists(&key) {
                    if let Some(info) = self.aliases.get(&key) {
                        // The alias name stands in for this `ty()` level, so
                        // the expanded depth is the enclosing depth plus the
                        // alias body.
                        let expanded_depth = (self.type_depth - 1) + info.depth;
                        if expanded_depth > MAX_TYPE_DEPTH {
                            let span = self.peek().span;
                            return Err(self.err(
                                span,
                                &format!(
                                    "alias '{display}' expands to a type nested {expanded_depth} levels deep (compiler limit: {MAX_TYPE_DEPTH})"
                                ),
                            ));
                        }
                        if info.size > MAX_ALIAS_TYPE_NODES {
                            let span = self.peek().span;
                            return Err(self.err(
                                span,
                                &format!(
                                    "alias '{display}' expands to {} type nodes (compiler limit: {MAX_ALIAS_TYPE_NODES})",
                                    info.size
                                ),
                            ));
                        }
                        let ty = info.ty.clone();
                        let enum_name = info.enum_name.clone();
                        if qualifier.is_some() {
                            self.advance();
                            self.advance();
                            self.advance();
                        } else {
                            self.advance();
                        }
                        self.last_type_enum = enum_name;
                        return Ok(ty);
                    }
                    if self.incomplete_records.contains(&key) {
                        let span = self.peek().span;
                        if !self.pointer_target {
                            return Err(self.err(
                                span,
                                &format!(
                                    "a record cannot contain itself by value; use pointer[{display}]"
                                ),
                            ));
                        }
                        if qualifier.is_some() {
                            self.advance();
                            self.advance();
                            self.advance();
                        } else {
                            self.advance();
                        }
                        // The real size is patched into the field type when the
                        // record layout is finished.
                        return Ok(Type::Struct(key, 0));
                    }
                    if let Some((rname, rsize)) =
                        self.records.get(&key).map(|d| (d.name.clone(), d.size))
                    {
                        if qualifier.is_some() {
                            self.advance();
                            self.advance();
                            self.advance();
                        } else {
                            self.advance();
                        }
                        return Ok(Type::Struct(rname, rsize));
                    }
                    if self.enums.contains_key(&key) {
                        if qualifier.is_some() {
                            self.advance();
                            self.advance();
                            self.advance();
                        } else {
                            self.advance();
                        }
                        self.last_type_enum = Some(key);
                        return Ok(Type::Int);
                    }
                }
                let _ = qualifier;
            } else if !dotted && self.predeclared_records.contains(&name) {
                let span = self.peek().span;
                if self.pointer_target {
                    self.advance();
                    // The final layout size is filled in when the whole
                    // program has been parsed (resolve_program_sizes).
                    return Ok(Type::Struct(self.qualify_current(&name), 0));
                }
                // A value cycle (A holds a B, B holds an A) cannot be fixed
                // by moving a declaration: whichever record is parsed first
                // would still contain itself by value. Report it the same way
                // as a direct self reference instead of giving advice that
                // just moves the error to the other record.
                if let Some(current) = self.incomplete_records.iter().next() {
                    if *current == name || self.forward_value_cycle(&name, current) {
                        return Err(self.err(
                            span,
                            &format!(
                                "a record cannot contain itself by value; use pointer[{current}]"
                            ),
                        ));
                    }
                }
                return Err(self.err(
                    span,
                    &format!("type '{name}' is defined later; move its declaration above"),
                ));
            }
            if !dotted && self.future_type_defined(&name) {
                let span = self.peek().span;
                return Err(self.err(
                    span,
                    &format!("type '{name}' is defined later; move its declaration above"),
                ));
            }
        }
        let t = self.peek();
        Err(self.err(
            t.span,
            "expected a type: 'integer' (or 'int'), 'real', 'boolean', 'text', 'bytes[N]', 'integer[N]', 'pointer[T]', a record/union/enum/alias name, a task type or 'nothing'",
        ))
    }

    fn block_until(&mut self, stops: &[TokenKind]) -> Result<Block, String> {
        let start = self.peek().span;
        self.enter(start)?;
        let mut statements = Vec::new();
        loop {
            self.skip_newlines();
            if self.is(&TokenKind::Eof) {
                return Err(self.err(self.peek().span, "missing an 'end' to close this block"));
            }
            if stops.iter().any(|k| self.is(k)) {
                break;
            }
            statements.push(self.stmt()?);
        }
        let end = self.peek().span;
        self.leave();
        Ok(Block {
            statements,
            span: start.join(end),
        })
    }

    fn stmt(&mut self) -> Result<Stmt, String> {
        let start = self.peek().span;

        if self.is(&TokenKind::Of) || self.is(&TokenKind::All) {
            return Err(self.err(
                start,
                "the old 'of'/'all' syntax was removed; use 'bytes[N]' and 'zero'",
            ));
        }

        if self.is(&TokenKind::Unsafe) {
            self.advance();
            self.line_end("after 'unsafe'")?;
            let body = self.block_until(&[TokenKind::End])?;
            let end = self
                .expect(TokenKind::End, "'end' to close the 'unsafe' block")?
                .span;
            return Ok(Stmt::Unsafe {
                body,
                span: start.join(end),
            });
        }

        // The only declaration form is `type name = value`, optionally
        // preceded by `const`: `integer x = 0`, `bytes[16] b = zero`.
        // `var`, `let` and `name: type` are rejected with a hint.
        let declare = self.is(&TokenKind::Make) || self.is(&TokenKind::Const);
        if !declare
            && matches!(
                self.peek().kind,
                TokenKind::Integer
                    | TokenKind::Real
                    | TokenKind::Boolean
                    | TokenKind::Text
                    | TokenKind::Bytes
                    | TokenKind::Pointer
            )
        {
            return Err(self.err(
                start,
                "declare variables with 'make name: type = value'",
            ));
        }
        if declare {
            let mutable = self.is(&TokenKind::Make);
            self.advance();
            let (name, nspan) = self.take_ident("a variable name")?;
            self.reject_type_name_conflict(&name, nspan)?;
            self.expect(TokenKind::Colon, "':' and a type after the variable name")?;
            let ty = self.ty()?;
            let enum_ty = self.last_type_enum.clone();
            if ty == Type::Void {
                return Err(self.err(start, "a variable cannot have type 'nothing'"));
            }
            self.expect(
                TokenKind::Assign,
                "'=' and an initial value (variables are always initialized)",
            )?;
            // 'zero' initializes any type, matching globals.
            let value = if self.is(&TokenKind::Zero) {
                let zero_span = self.peek().span;
                self.advance();
                let zspan = start.join(zero_span);
                match &ty {
                    Type::Array(n) | Type::IntArray(n) | Type::Struct(_, n) => {
                        Expr::ArrayRepeat(Box::new(Expr::Int(0, zero_span)), *n, zspan)
                    }
                    Type::Int
                    | Type::I8
                    | Type::I16
                    | Type::I32
                    | Type::I64
                    | Type::U8
                    | Type::U16
                    | Type::U32
                    | Type::U64 => Expr::Int(0, zspan),
                    Type::Real => Expr::Real(0.0, zspan),
                    Type::Bool | Type::Byte => Expr::Bool(false, zspan),
                    Type::Str => Expr::Str(String::new(), zspan),
                    Type::Ptr(_) | Type::Fn(_, _) => Expr::Null(zspan),
                    Type::Void => unreachable!(),
                }
            } else {
                if let Some(ename) = enum_ty.as_deref() {
                    if matches!(
                        self.peek().kind,
                        TokenKind::Int(_) | TokenKind::IntMin | TokenKind::Minus
                    ) {
                        return Err(self.err(
                            self.peek().span,
                            &format!(
                                "a value of enum type '{ename}' must be a member like '{ename}.<member>'"
                            ),
                        ));
                    }
                }
                self.expr()?
            };
            let span = start.join(value.span());
            self.line_end("after the declaration")?;
            return Ok(Stmt::Let {
                name,
                ty: Some(ty),
                mutable,
                value,
                span,
            });
        }
        if self.is(&TokenKind::If) {
            self.advance();
            return self.if_chain(start);
        }
        if self.is(&TokenKind::While) {
            self.advance();
            let cond = self.expr()?;
            self.line_end("after the 'while' condition")?;
            let body = self.block_until(&[TokenKind::End])?;
            let end = self
                .expect(TokenKind::End, "'end' to close the 'while'")?
                .span;
            return Ok(Stmt::While {
                cond,
                body,
                span: start.join(end),
            });
        }
        if self.is(&TokenKind::For) {
            self.advance();
            let (var, vspan) = self.take_ident("a loop variable name")?;
            self.reject_type_name_conflict(&var, vspan)?;
            self.expect(TokenKind::In, "'in' after the loop variable")?;
            let start_expr = self.expr()?;
            self.expect(TokenKind::DotDot, "'..' between the range bounds")?;
            let end_expr = self.expr()?;
            self.line_end("after the 'for' range")?;
            let body = self.block_until(&[TokenKind::End])?;
            let end = self
                .expect(TokenKind::End, "'end' to close the 'for'")?
                .span;
            let span = start.join(end);
            let start_sp = start_expr.span();
            let end_sp = end_expr.span();
            // Desugar to existing AST nodes: an `if true` wrapper supplies a
            // lexical scope (there is no standalone block statement), two
            // `integer` lets hold the exclusive bound and the loop variable,
            // and the body runs in a `while` with the increment appended.
            // The `$` in the hidden name cannot be written in source code.
            let hidden_end = "$for_end".to_string();
            let hidden_end_let = Stmt::Let {
                name: hidden_end.clone(),
                ty: Some(Type::Int),
                mutable: true,
                value: end_expr,
                span: end_sp,
            };
            let var_let = Stmt::Let {
                name: var.clone(),
                ty: Some(Type::Int),
                mutable: true,
                value: start_expr,
                span: vspan.join(start_sp),
            };
            let cond = Expr::Binary {
                op: BinOp::Lt,
                lhs: Box::new(Expr::Var(var.clone(), vspan)),
                rhs: Box::new(Expr::Var(hidden_end, end_sp)),
                span,
            };
            let mut body = rewrite_for_continues(&body, &var);
            body.statements.push(Stmt::Assign {
                name: var.clone(),
                op: AssignOp::Add,
                value: Expr::Int(1, end_sp),
                span: end_sp,
            });
            let while_stmt = Stmt::While { cond, body, span };
            let wrapper = Block {
                statements: vec![hidden_end_let, var_let, while_stmt],
                span,
            };
            return Ok(Stmt::If {
                cond: Expr::Bool(true, start),
                then_block: wrapper,
                else_block: None,
                span,
            });
        }
        if self.is(&TokenKind::Match) {
            self.advance();
            return self.match_stmt(start);
        }
        if self.is(&TokenKind::Loop) {
            self.advance();
            self.line_end("after 'repeat'")?;
            let body = self.block_until(&[TokenKind::End])?;
            let end = self.expect(TokenKind::End, "'end' to close 'repeat'")?.span;
            return Ok(Stmt::Loop {
                body,
                span: start.join(end),
            });
        }
        if self.is(&TokenKind::Break) {
            self.advance();
            self.line_end("after 'break'")?;
            return Ok(Stmt::Break(start));
        }
        if self.is(&TokenKind::Continue) {
            self.advance();
            self.line_end("after 'continue'")?;
            return Ok(Stmt::Continue(start));
        }
        if self.is(&TokenKind::Return) {
            self.advance();
            let value = if self.starts_expr() {
                Some(self.expr()?)
            } else {
                None
            };
            let span = start.join(self.peek_span(0));
            self.line_end("after 'give'")?;
            return Ok(Stmt::Return { value, span });
        }

        let expr = self.expr()?;
        let op = if self.eat(TokenKind::Assign) {
            Some(AssignOp::Set)
        } else if self.eat(TokenKind::AssignAdd) {
            Some(AssignOp::Add)
        } else if self.eat(TokenKind::AssignSub) {
            Some(AssignOp::Sub)
        } else if self.eat(TokenKind::AssignMul) {
            Some(AssignOp::Mul)
        } else if self.eat(TokenKind::AssignDiv) {
            Some(AssignOp::Div)
        } else if self.eat(TokenKind::AssignRem) {
            Some(AssignOp::Rem)
        } else if self.eat(TokenKind::AssignBitAnd) {
            Some(AssignOp::BitAnd)
        } else if self.eat(TokenKind::AssignBitOr) {
            Some(AssignOp::BitOr)
        } else if self.eat(TokenKind::AssignBitXor) {
            Some(AssignOp::BitXor)
        } else if self.eat(TokenKind::AssignShl) {
            Some(AssignOp::Shl)
        } else if self.eat(TokenKind::AssignShr) {
            Some(AssignOp::Shr)
        } else {
            None
        };
        if let Some(op) = op {
            enum Target {
                Var(String),
                Index(String, Expr),
                Deref(Expr),
                Field(Expr, String),
                Store(Expr),
            }
            let target = match expr {
                Expr::Var(name, _) => Target::Var(name),
                Expr::Index { name, index, .. } => Target::Index(name, *index),
                Expr::Deref(inner, _) => Target::Deref(*inner),
                Expr::Field { base, field, .. } => {
                    if !Self::is_lvalue_expr(&base) {
                        return Err(self.err(
                            base.span(),
                            "cannot assign to a field of a temporary value; store it in a variable first",
                        ));
                    }
                    Target::Field(*base, field)
                }
                e @ Expr::IndexPost { .. } => {
                    if let Expr::IndexPost { base, .. } = &e {
                        if !Self::is_lvalue_expr(base) {
                            return Err(self.err(
                                base.span(),
                                "cannot assign through a temporary value; store it in a variable first",
                            ));
                        }
                    }
                    Target::Store(e)
                }
                other => {
                    return Err(self.err(
                        other.span(),
                        "only a variable, element, field or '*pointer' can be on the left of '='",
                    ));
                }
            };
            let value = self.expr()?;
            let span = start.join(value.span());
            self.line_end("after the assignment")?;
            return Ok(match target {
                Target::Index(name, index) => Stmt::IndexAssign {
                    name,
                    index,
                    op,
                    value,
                    span,
                },
                Target::Deref(pointer) => Stmt::DerefAssign {
                    pointer: Box::new(pointer),
                    op,
                    value: Box::new(value),
                    span,
                },
                Target::Field(base, field) => Stmt::FieldAssign {
                    base: Box::new(base),
                    field,
                    op,
                    value: Box::new(value),
                    span,
                },
                Target::Store(target) => Stmt::StoreAssign {
                    target,
                    op,
                    value,
                    span,
                },
                Target::Var(name) => Stmt::Assign {
                    name,
                    op,
                    value,
                    span,
                },
            });
        }
        match expr {
            Expr::Call { .. } => {
                let span = start.join(self.peek_span(0));
                self.line_end("after the call")?;
                Ok(Stmt::Expr {
                    expr,
                    discard: false,
                    span,
                })
            }
            other => Err(self.err(
                other.span(),
                "a bare expression has no effect; use an assignment or a call",
            )),
        }
    }

    fn if_chain(&mut self, start: Span) -> Result<Stmt, String> {
        let mut branches: Vec<(Expr, Block)> = Vec::new();
        let cond = self.expr()?;
        self.line_end("after the 'when' condition")?;
        let body = self.block_until(&[TokenKind::Else, TokenKind::End])?;
        branches.push((cond, body));
        let mut branch_count: usize = 1;
        let mut else_block = None;
        while self.is(&TokenKind::Else) {
            self.advance();
            if self.eat(TokenKind::If) {
                let cond = self.expr()?;
                self.line_end("after the 'otherwise when' condition")?;
                let body = self.block_until(&[TokenKind::Else, TokenKind::End])?;
                branch_count += 1;
                if branch_count > MAX_EXPR_DEPTH {
                    return Err(self.err(
                        start,
                        "expression too long (compiler limit: 512): too many otherwise-when branches",
                    ));
                }
                branches.push((cond, body));
            } else {
                self.line_end("after 'otherwise'")?;
                else_block = Some(self.block_until(&[TokenKind::End])?);
                break;
            }
        }
        self.expect(TokenKind::End, "'end' to close the 'when'")?;
        let mut acc = else_block;
        for (cond, then_block) in branches.into_iter().rev() {
            let span = cond.span().join(then_block.span);
            acc = Some(Block {
                statements: vec![Stmt::If {
                    cond,
                    then_block,
                    else_block: acc,
                    span,
                }],
                span,
            });
        }
        match acc {
            Some(mut block) if block.statements.len() == 1 => Ok(block.statements.remove(0)),
            _ => Err(self.err(start, "internal error while building 'when'")),
        }
    }

    /// `match VALUE` followed by `case LITERAL[, LITERAL...]` arms, an
    /// optional `else`, and `end`. Arms are integer literals only.
    fn match_stmt(&mut self, start: Span) -> Result<Stmt, String> {
        let value = self.expr()?;
        self.line_end("after the 'match' value")?;
        let mut arms = Vec::new();
        let mut else_block = None;
        let mut seen = std::collections::HashSet::new();
        loop {
            self.skip_newlines();
            if self.is(&TokenKind::Case) {
                let case_start = self.peek().span;
                self.advance();
                let mut values = Vec::new();
                loop {
                    let v = if self.at_enum_member() {
                        self.parse_enum_member(None)?
                    } else if matches!(self.peek().kind, TokenKind::Ident(_)) {
                        let (ename, _) = self.take_ident("an enum name")?;
                        self.expect(TokenKind::Dot, "'.' after the enum name")?;
                        let (member, mspan) = self.take_ident("an enum member")?;
                        let target = if self.enums.contains_key(&ename) {
                            Some(ename.clone())
                        } else {
                            self.aliases.get(&ename).and_then(|a| a.enum_name.clone())
                        };
                        match target
                            .as_deref()
                            .and_then(|t| self.enums.get(t))
                            .and_then(|m| m.get(&member))
                        {
                            Some(v) => *v,
                            None => {
                                return Err(self.err(
                                    mspan,
                                    &format!("unknown enum value {ename}.{member}"),
                                ))
                            }
                        }
                    } else {
                        let neg = self.eat(TokenKind::Minus);
                        let tok = self.advance();
                        let raw = match tok.kind {
                            TokenKind::Int(v) => v,
                            TokenKind::IntMin if neg => i64::MIN,
                            TokenKind::IntMin => {
                                return Err(self.err(
                                    tok.span,
                                    "9223372036854775808 does not fit in 64 bits; write -9223372036854775808 for the minimum integer",
                                ))
                            }
                            _ => {
                                return Err(self.err(
                                    tok.span,
                                    "expected an integer literal or Enum.member after 'case'",
                                ))
                            }
                        };
                        if neg && raw != i64::MIN {
                            match raw.checked_neg() {
                                Some(n) => n,
                                None => {
                                    return Err(self.err(
                                        tok.span,
                                        "this integer literal does not fit in 64 bits",
                                    ))
                                }
                            }
                        } else {
                            raw
                        }
                    };
                    if !seen.insert(v) {
                        return Err(self.err(
                            self.peek_span(0),
                            &format!("'{v}' is already handled by another 'case'"),
                        ));
                    }
                    values.push(v);
                    if !self.eat(TokenKind::Comma) {
                        break;
                    }
                    if self.is(&TokenKind::Newline) {
                        break;
                    }
                }
                self.line_end("after a 'case' label")?;
                let body = self.block_until(&[
                    TokenKind::Case,
                    TokenKind::Else,
                    TokenKind::End,
                ])?;
                let span = case_start.join(body.span);
                arms.push(MatchArm {
                    values,
                    body,
                    span,
                });
                continue;
            }
            if self.is(&TokenKind::Else) {
                self.advance();
                self.line_end("after 'otherwise'")?;
                let body = self.block_until(&[
                    TokenKind::Case,
                    TokenKind::Else,
                    TokenKind::End,
                ])?;
                if !self.is(&TokenKind::End) {
                    return Err(self
                        .err(self.peek().span, "'otherwise' must be the last arm in a 'match'"));
                }
                else_block = Some(body);
                break;
            }
            if self.is(&TokenKind::End) {
                break;
            }
            let found = describe(&self.peek().kind);
            return Err(self.err(
                self.peek().span,
                &format!("expected 'case', 'otherwise' or 'end' in a 'match', found {found}"),
            ));
        }
        if arms.is_empty() {
            return Err(self.err(start, "a 'match' needs at least one 'case' arm"));
        }
        let end = self
            .expect(TokenKind::End, "'end' to close the 'match'")?
            .span;
        Ok(Stmt::Match {
            value,
            arms,
            else_block,
            span: start.join(end),
        })
    }

    /// Expand a `"""..."""` literal: plain text becomes a text literal and
    /// each `{expr}` is parsed as an expression; the parts are joined with
    /// text concatenation (`+`).
    fn template_expr(
        &mut self,
        parts: Vec<crate::lexer::TemplatePart>,
        span: Span,
    ) -> Result<Expr, String> {
        use crate::lexer::TemplatePart;
        let mut out: Vec<Expr> = Vec::new();
        let mut max_depth = 0usize;
        for part in parts {
            match part {
                TemplatePart::Text(t) => {
                    max_depth = max_depth.max(1);
                    out.push(Expr::Str(t, span));
                }
                TemplatePart::Expr {
                    source,
                    span: espan,
                } => {
                    let tokens = crate::lexer::lex_fragment(&source, self.source, espan.start)?;
                    let mut sub = Parser {
                        tokens,
                        source: self.source,
                        pos: 0,
                        depth: self.depth,
                        unary_depth: 0,
                        type_depth: self.type_depth,
                        last_expr_depth: 0,
                        prelude: self.prelude,
                        aliases: std::rc::Rc::clone(&self.aliases),
                        records: std::rc::Rc::clone(&self.records),
                        enums: std::rc::Rc::clone(&self.enums),
                        namespace_aliases: std::rc::Rc::clone(&self.namespace_aliases),
                        incomplete_records: self.incomplete_records.clone(),
                        predeclared_records: self.predeclared_records.clone(),
                        pointer_target: false,
                        last_type_enum: None,
                        header_mode: false,
                        current_namespace: None,
                    };
                    let e = sub.expr()?;
                    max_depth = max_depth.max(sub.last_expr_depth);
                    if !sub.is(&TokenKind::Eof) {
                        return Err(self.err(
                            sub.peek().span,
                            "unexpected token in an interpolated expression",
                        ));
                    }
                    out.push(e);
                }
            }
        }
        if out.is_empty() {
            self.expr_node_depth(1, span)?;
            Ok(Expr::Str(String::new(), span))
        } else {
            self.expr_node_depth(1 + max_depth, span)?;
            Ok(Expr::Interp(out, span))
        }
    }

    fn starts_expr(&self) -> bool {
        matches!(
            self.peek().kind,
            TokenKind::Int(_)
                | TokenKind::IntMin
                | TokenKind::Str(_)
                | TokenKind::StrTemplate(_)
                | TokenKind::RealLit(_)
                | TokenKind::Ident(_)
                | TokenKind::True
                | TokenKind::False
                | TokenKind::LParen
                | TokenKind::LBracket
                | TokenKind::Minus
                | TokenKind::Not
                | TokenKind::NotWord
                | TokenKind::Star
                | TokenKind::Amp
                | TokenKind::Null
                | TokenKind::Sizeof
                | TokenKind::Zero
        )
    }

    fn expr(&mut self) -> Result<Expr, String> {
        self.or_expr()
    }

    fn or_expr(&mut self) -> Result<Expr, String> {
        let mut lhs = self.and_expr()?;
        let mut lhs_depth = self.last_expr_depth;
        while self.eat(TokenKind::OrOr) || self.eat(TokenKind::Or) {
            let rhs = self.and_expr()?;
            let rhs_depth = self.last_expr_depth;
            let span = lhs.span().join(rhs.span());
            lhs_depth = self.expr_node_depth(1 + lhs_depth.max(rhs_depth), span)?;
            lhs = Expr::Binary {
                op: BinOp::Or,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
                span,
            };
        }
        Ok(lhs)
    }

    fn and_expr(&mut self) -> Result<Expr, String> {
        let mut lhs = self.bitor_expr()?;
        let mut lhs_depth = self.last_expr_depth;
        while self.eat(TokenKind::AndAnd) || self.eat(TokenKind::And) {
            let rhs = self.bitor_expr()?;
            let rhs_depth = self.last_expr_depth;
            let span = lhs.span().join(rhs.span());
            lhs_depth = self.expr_node_depth(1 + lhs_depth.max(rhs_depth), span)?;
            lhs = Expr::Binary {
                op: BinOp::And,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
                span,
            };
        }
        Ok(lhs)
    }

    fn bitor_expr(&mut self) -> Result<Expr, String> {
        let mut lhs = self.bitxor_expr()?;
        let mut lhs_depth = self.last_expr_depth;
        while self.eat(TokenKind::Pipe) {
            let rhs = self.bitxor_expr()?;
            let rhs_depth = self.last_expr_depth;
            let span = lhs.span().join(rhs.span());
            lhs_depth = self.expr_node_depth(1 + lhs_depth.max(rhs_depth), span)?;
            lhs = Expr::Binary {
                op: BinOp::BitOr,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
                span,
            };
        }
        Ok(lhs)
    }

    fn bitxor_expr(&mut self) -> Result<Expr, String> {
        let mut lhs = self.bitand_expr()?;
        let mut lhs_depth = self.last_expr_depth;
        while self.eat(TokenKind::Caret) {
            let rhs = self.bitand_expr()?;
            let rhs_depth = self.last_expr_depth;
            let span = lhs.span().join(rhs.span());
            lhs_depth = self.expr_node_depth(1 + lhs_depth.max(rhs_depth), span)?;
            lhs = Expr::Binary {
                op: BinOp::BitXor,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
                span,
            };
        }
        Ok(lhs)
    }

    fn bitand_expr(&mut self) -> Result<Expr, String> {
        let mut lhs = self.equality_expr()?;
        let mut lhs_depth = self.last_expr_depth;
        while self.eat(TokenKind::Amp) {
            let rhs = self.equality_expr()?;
            let rhs_depth = self.last_expr_depth;
            let span = lhs.span().join(rhs.span());
            lhs_depth = self.expr_node_depth(1 + lhs_depth.max(rhs_depth), span)?;
            lhs = Expr::Binary {
                op: BinOp::BitAnd,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
                span,
            };
        }
        Ok(lhs)
    }

    fn equality_expr(&mut self) -> Result<Expr, String> {
        let lhs = self.comparison_expr()?;
        let lhs_depth = self.last_expr_depth;
        if self.eat(TokenKind::EqEq) {
            let rhs = self.comparison_expr()?;
            if self.is_comparison(&self.peek().kind) {
                return Err(self.err(
                    self.peek().span,
                    "do not chain comparisons; combine conditions with '&&'",
                ));
            }
            let rhs_depth = self.last_expr_depth;
            let span = lhs.span().join(rhs.span());
            self.expr_node_depth(1 + lhs_depth.max(rhs_depth), span)?;
            return Ok(Expr::Binary {
                op: BinOp::Eq,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
                span,
            });
        }
        if self.eat(TokenKind::NotEq) {
            let rhs = self.comparison_expr()?;
            if self.is_comparison(&self.peek().kind) {
                return Err(self.err(
                    self.peek().span,
                    "do not chain comparisons; combine conditions with '&&'",
                ));
            }
            let rhs_depth = self.last_expr_depth;
            let span = lhs.span().join(rhs.span());
            self.expr_node_depth(1 + lhs_depth.max(rhs_depth), span)?;
            return Ok(Expr::Binary {
                op: BinOp::NotEq,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
                span,
            });
        }
        Ok(lhs)
    }

    fn comparison_expr(&mut self) -> Result<Expr, String> {
        if self.is(&TokenKind::Is)
            || self.is(&TokenKind::Equal)
            || self.is(&TokenKind::Less)
            || self.is(&TokenKind::Greater)
            || self.is(&TokenKind::Than)
        {
            return Err(self.err(
                self.peek().span,
                "the English comparison syntax was removed; use '==', '!=', '<', '>', '<=' or '>='",
            ));
        }
        let lhs = self.shift_expr()?;
        let lhs_depth = self.last_expr_depth;
        let op = if self.eat(TokenKind::Lt) {
            BinOp::Lt
        } else if self.eat(TokenKind::Gt) {
            BinOp::Gt
        } else if self.eat(TokenKind::LtEq) {
            BinOp::Le
        } else if self.eat(TokenKind::GtEq) {
            BinOp::Ge
        } else {
            return Ok(lhs);
        };
        let rhs = self.shift_expr()?;
        if self.is_comparison(&self.peek().kind) {
            return Err(self.err(
                self.peek().span,
                "do not chain comparisons; combine conditions with '&&'",
            ));
        }
        let rhs_depth = self.last_expr_depth;
        let span = lhs.span().join(rhs.span());
        self.expr_node_depth(1 + lhs_depth.max(rhs_depth), span)?;
        Ok(Expr::Binary {
            op,
            lhs: Box::new(lhs),
            rhs: Box::new(rhs),
            span,
        })
    }

    fn is_comparison(&self, kind: &TokenKind) -> bool {
        matches!(
            kind,
            TokenKind::Lt
                | TokenKind::Gt
                | TokenKind::LtEq
                | TokenKind::GtEq
                | TokenKind::EqEq
                | TokenKind::NotEq
        )
    }

    fn shift_expr(&mut self) -> Result<Expr, String> {
        let mut lhs = self.add_expr()?;
        let mut lhs_depth = self.last_expr_depth;
        loop {
            let op = if self.eat(TokenKind::Shl) {
                BinOp::Shl
            } else if self.eat(TokenKind::Shr) {
                BinOp::Shr
            } else {
                break;
            };
            let rhs = self.add_expr()?;
            let rhs_depth = self.last_expr_depth;
            let span = lhs.span().join(rhs.span());
            lhs_depth = self.expr_node_depth(1 + lhs_depth.max(rhs_depth), span)?;
            lhs = Expr::Binary {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
                span,
            };
        }
        Ok(lhs)
    }

    fn add_expr(&mut self) -> Result<Expr, String> {
        let mut lhs = self.mul_expr()?;
        let mut lhs_depth = self.last_expr_depth;
        loop {
            let op = if self.eat(TokenKind::Plus) {
                BinOp::Add
            } else if self.eat(TokenKind::Minus) {
                BinOp::Sub
            } else {
                break;
            };
            let rhs = self.mul_expr()?;
            let rhs_depth = self.last_expr_depth;
            let span = lhs.span().join(rhs.span());
            lhs_depth = self.expr_node_depth(1 + lhs_depth.max(rhs_depth), span)?;
            lhs = Expr::Binary {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
                span,
            };
        }
        Ok(lhs)
    }

    fn mul_expr(&mut self) -> Result<Expr, String> {
        let mut lhs = self.cast_expr()?;
        let mut lhs_depth = self.last_expr_depth;
        loop {
            let op = if self.eat(TokenKind::Star) {
                BinOp::Mul
            } else if self.eat(TokenKind::Slash) {
                BinOp::Div
            } else if self.eat(TokenKind::Percent) {
                BinOp::Rem
            } else {
                break;
            };
            let rhs = self.cast_expr()?;
            let rhs_depth = self.last_expr_depth;
            let span = lhs.span().join(rhs.span());
            lhs_depth = self.expr_node_depth(1 + lhs_depth.max(rhs_depth), span)?;
            lhs = Expr::Binary {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
                span,
            };
        }
        Ok(lhs)
    }

    /// `value as type` binds tighter than `*`, `-`, `+` and comparisons.
    fn cast_expr(&mut self) -> Result<Expr, String> {
        let mut e = self.unary()?;
        let mut depth = self.last_expr_depth;
        while self.eat(TokenKind::As) {
            let ty = self.ty()?;
            let span = e.span().join(self.peek_span(0));
            depth += 1;
            self.expr_node_depth(depth, span)?;
            e = Expr::Cast(Box::new(e), ty, span);
        }
        Ok(e)
    }

    /// True when `e` can be the base of an assignment target.
    fn is_lvalue_expr(e: &Expr) -> bool {
        match e {
            Expr::Var(..) | Expr::Index { .. } | Expr::Deref(..) => true,
            Expr::Field { base, .. } => Self::is_lvalue_expr(base),
            Expr::IndexPost { base, .. } => Self::is_lvalue_expr(base),
            _ => false,
        }
    }

    fn unary(&mut self) -> Result<Expr, String> {
        let start = self.peek().span;
        self.enter_unary(start)?;
        if self.eat(TokenKind::Minus) {
            // `-9223372036854775808` is the one negative literal that does
            // not fit as a positive `i64`: consume it directly as INT64_MIN.
            if self.is(&TokenKind::IntMin) {
                let tok = self.advance();
                let span = start.join(tok.span);
                self.expr_node_depth(1, span)?;
                self.leave_unary();
                return Ok(Expr::Int(i64::MIN, span));
            }
            let e = self.unary()?;
            let child_depth = self.last_expr_depth;
            let span = start.join(e.span());
            self.expr_node_depth(child_depth + 1, span)?;
            self.leave_unary();
            return Ok(Expr::Unary {
                op: UnOp::Neg,
                expr: Box::new(e),
                span,
            });
        }
        if self.eat(TokenKind::Not) || self.eat(TokenKind::NotWord) {
            let e = self.unary()?;
            let child_depth = self.last_expr_depth;
            let span = start.join(e.span());
            self.expr_node_depth(child_depth + 1, span)?;
            self.leave_unary();
            return Ok(Expr::Unary {
                op: UnOp::Not,
                expr: Box::new(e),
                span,
            });
        }
        if self.eat(TokenKind::Star) {
            // Dereference: `*p`.
            let e = self.unary()?;
            let child_depth = self.last_expr_depth;
            let span = start.join(e.span());
            self.expr_node_depth(child_depth + 1, span)?;
            self.leave_unary();
            return Ok(Expr::Deref(Box::new(e), span));
        }
        if self.eat(TokenKind::Amp) {
            // Address of: `&x`, `&a[i]`, `&*p`.
            let e = self.unary()?;
            let child_depth = self.last_expr_depth;
            let span = start.join(e.span());
            self.expr_node_depth(child_depth + 1, span)?;
            self.leave_unary();
            return Ok(Expr::AddrOf(Box::new(e), span));
        }
        let e = self.primary()?;
        let e = self.postfix(e)?;
        self.leave_unary();
        Ok(e)
    }

    /// Postfix `.field` and `[index]` applied to any primary expression.
    /// `Color.red` resolves enum members to integer constants here.
    fn postfix(&mut self, mut e: Expr) -> Result<Expr, String> {
        let mut depth = self.last_expr_depth;
        loop {
            if self.eat(TokenKind::Dot) {
                let (field, fspan) = self.take_ident("a field name")?;
                if let Expr::Var(ename, espan) = &e {
                    let target = self.enum_target(ename);
                    if let Some(target) = target {
                        if let Some(v) = self.enums.get(&target).and_then(|m| m.get(&field)) {
                            e = Expr::Int(*v, espan.join(fspan));
                            depth = 1;
                            self.last_expr_depth = 1;
                            continue;
                        }
                        // The base names an enum type: an unknown member is
                        // a bad enum value, not a field on some value.
                        return Err(self.err(
                            fspan,
                            &format!("unknown enum value {target}.{field}"),
                        ));
                    }
                    if matches!(self.peek().kind, TokenKind::Dot)
                        && matches!(
                            self.tokens.get(self.pos + 1).map(|t| &t.kind),
                            Some(TokenKind::Ident(_))
                        )
                    {
                        if let Some(target) = self.qualified_enum_target(ename, &field) {
                            self.advance();
                            let (member, mspan) = self.take_ident("an enum member")?;
                            if let Some(v) =
                                self.enums.get(&target).and_then(|m| m.get(&member))
                            {
                                e = Expr::Int(*v, espan.join(mspan));
                                depth = 1;
                                self.last_expr_depth = 1;
                                continue;
                            }
                            return Err(
                                self.err(mspan, &format!("unknown enum value {target}.{member}"))
                            );
                        }
                    }
                }
                let span = e.span().join(fspan);
                depth += 1;
                self.expr_node_depth(depth, span)?;
                e = Expr::Field {
                    base: Box::new(e),
                    field,
                    span,
                };
            } else if self.eat(TokenKind::LBracket) {
                let index = self.expr()?;
                let index_depth = self.last_expr_depth;
                let end = self.expect(TokenKind::RBracket, "']'")?.span;
                let span = e.span().join(end);
                depth = 1 + depth.max(index_depth);
                self.expr_node_depth(depth, span)?;
                e = Expr::IndexPost {
                    base: Box::new(e),
                    index: Box::new(index),
                    span,
                };
            } else {
                break;
            }
        }
        Ok(e)
    }

    fn primary(&mut self) -> Result<Expr, String> {
        let tok = self.advance();
        self.last_expr_depth = 1;
        match tok.kind {
            TokenKind::Reserved(w) => {
                let hint = crate::lexer::old_keyword_hint(w).or_else(|| reserved_type_hint(w));
                Err(self.err(
                    tok.span,
                    &match hint {
                        Some(h) => format!("the word '{w}' is reserved; {h}"),
                        None => format!("the word '{w}' is reserved and cannot be used here"),
                    },
                ))
            }
            TokenKind::Int(v) => Ok(Expr::Int(v, tok.span)),
            TokenKind::IntMin => Err(self.err(
                tok.span,
                "9223372036854775808 does not fit in 64 bits; write -9223372036854775808 for the minimum integer",
            )),
            TokenKind::RealLit(v) => Ok(Expr::Real(v, tok.span)),
            TokenKind::True => Ok(Expr::Bool(true, tok.span)),
            TokenKind::False => Ok(Expr::Bool(false, tok.span)),
            TokenKind::Str(s) => Ok(Expr::Str(s, tok.span)),
            TokenKind::StrTemplate(parts) => self.template_expr(parts, tok.span),
            TokenKind::Ident(name) => {
                if self.eat(TokenKind::LParen) {
                    let type_key = self.resolve_type_key(&name, tok.span)?;
                    let record_ctor = match type_key.as_deref() {
                        Some(key) if self.records.contains_key(key) => Some(key.to_string()),
                        Some(key) => match self.aliases.get(key).map(|a| &a.ty) {
                            Some(Type::Struct(r, _)) => Some(r.clone()),
                            _ => None,
                        },
                        None => None,
                    };
                    // Print-like builtins take at most 4 arguments; a record
                    // constructor takes one per field; any other call takes up
                    // to MAX_PARAMS (32), the first four in registers and the
                    // rest on the stack.
                    let max_args = match record_ctor.as_deref().and_then(|r| self.records.get(r)) {
                        Some(def) => {
                            if def.is_union {
                                1
                            } else {
                                def.fields.len()
                            }
                        }
                        None if matches!(
                            name.as_str(),
                            "say" | "print" | "println" | "show" | "eprint" | "eprintln"
                        ) =>
                        {
                            4
                        }
                        None => MAX_PARAMS,
                    };
                    let mut args = Vec::new();
                    let mut args_depth = 0usize;
                    if !self.is(&TokenKind::RParen) {
                        loop {
                            args.push(self.expr()?);
                            args_depth = args_depth.max(self.last_expr_depth);
                            if args.len() > max_args {
                                if let Some(rname) = &record_ctor {
                                    return Err(self.err(
                                        tok.span,
                                        &format!(
                                            "{} expects {} initializer value(s), got {}",
                                            rname,
                                            max_args,
                                            args.len()
                                        ),
                                    ));
                                }
                                return Err(self.err(
                                    tok.span,
                                    &format!(
                                        "{name} accepts at most {max_args} arguments per call"
                                    ),
                                ));
                            }
                            if !self.eat(TokenKind::Comma) {
                                break;
                            }
                            if self.is(&TokenKind::RParen) {
                                break;
                            }
                        }
                    }
                    let end = self.expect(TokenKind::RParen, "')'")?.span;
                    self.expr_node_depth(1 + args_depth, tok.span.join(end))?;
                    if let Some(rname) = record_ctor {
                        Ok(Expr::RecordLit {
                            name: rname,
                            args,
                            span: tok.span.join(end),
                        })
                    } else {
                        // A call position is a value context, not a type
                        // context: a local task pointer named like a type
                        // declared further down stays a call.
                        Ok(Expr::Call {
                            name,
                            args,
                            span: tok.span.join(end),
                        })
                    }
                } else if matches!(self.peek().kind, TokenKind::Dot)
                    && matches!(
                        self.tokens.get(self.pos + 1).map(|t| &t.kind),
                        Some(TokenKind::Ident(_))
                    )
                    && matches!(
                        self.tokens.get(self.pos + 2).map(|t| &t.kind),
                        Some(TokenKind::LParen)
                    )
                {
                    self.advance();
                    let (member, _member_span) = self.take_ident("a task name after '.'")?;
                    self.expect(
                        TokenKind::LParen,
                        "'(' after a namespace-qualified task name",
                    )?;
                    let qualified_key = self.resolve_qualified_type_key(&name, &member);
                    let qualified_record = if self.records.contains_key(&qualified_key) {
                        Some(qualified_key)
                    } else {
                        match self.aliases.get(&qualified_key).map(|a| &a.ty) {
                            Some(Type::Struct(r, _)) => Some(r.clone()),
                            _ => None,
                        }
                    };
                    let max_args = match qualified_record.as_deref().and_then(|r| self.records.get(r)) {
                        Some(def) => {
                            if def.is_union {
                                1
                            } else {
                                def.fields.len()
                            }
                        }
                        None => MAX_PARAMS,
                    };
                    let mut args = Vec::new();
                    let mut args_depth = 0usize;
                    if !self.is(&TokenKind::RParen) {
                        loop {
                            args.push(self.expr()?);
                            args_depth = args_depth.max(self.last_expr_depth);
                            if args.len() > max_args {
                                return Err(self.err(
                                    tok.span,
                                    &format!("{name}.{member} accepts at most {max_args} arguments per call"),
                                ));
                            }
                            if !self.eat(TokenKind::Comma) {
                                break;
                            }
                            if self.is(&TokenKind::RParen) {
                                break;
                            }
                        }
                    }
                    let end = self.expect(TokenKind::RParen, "')'")?.span;
                    self.expr_node_depth(1 + args_depth, tok.span.join(end))?;
                    if let Some(rname) = qualified_record {
                        Ok(Expr::RecordLit {
                            name: rname,
                            args,
                            span: tok.span.join(end),
                        })
                    } else {
                        Ok(Expr::Call {
                            name: format!("{name}.{member}"),
                            args,
                            span: tok.span.join(end),
                        })
                    }
                } else if self.eat(TokenKind::LBracket) {
                    let index = self.expr()?;
                    let index_depth = self.last_expr_depth;
                    let end = self.expect(TokenKind::RBracket, "']'")?.span;
                    self.expr_node_depth(1 + index_depth, tok.span.join(end))?;
                    Ok(Expr::Index {
                        name,
                        index: Box::new(index),
                        span: tok.span.join(end),
                    })
                } else {
                    Ok(Expr::Var(name, tok.span))
                }
            }
            TokenKind::LParen => {
                let e = self.expr()?;
                self.expect(TokenKind::RParen, "')'")?;
                Ok(e)
            }
            TokenKind::LBracket => {
                let mut items = Vec::new();
                let mut max_item_depth = 0usize;
                if self.is(&TokenKind::RBracket) {
                    return Err(self.err(tok.span, "an array literal cannot be empty"));
                }
                loop {
                    items.push(self.expr()?);
                    max_item_depth = max_item_depth.max(self.last_expr_depth);
                    if !self.eat(TokenKind::Comma) {
                        break;
                    }
                    if self.is(&TokenKind::RBracket) {
                        break;
                    }
                }
                let end = self.expect(TokenKind::RBracket, "']'")?.span;
                self.expr_node_depth(1 + max_item_depth, tok.span.join(end))?;
                Ok(Expr::ArrayLit(items, tok.span.join(end)))
            }
            TokenKind::Null => Ok(Expr::Null(tok.span)),
            TokenKind::Sizeof => {
                self.expect(TokenKind::LParen, "'(' after 'sizeof'")?;
                let t = self.ty()?;
                let end = self.expect(TokenKind::RParen, "')' after the sizeof type")?.span;
                match t.byte_size() {
                    Some(n) => match i64::try_from(n) {
                        Ok(v) => Ok(Expr::Int(v, tok.span.join(end))),
                        Err(_) => Err(self.err(tok.span, "'sizeof' does not fit in 64 bits")),
                    },
                    None => Err(self.err(tok.span, "'sizeof' cannot measure 'nothing'")),
                }
            }
            TokenKind::Zero => Err(self.err(
                tok.span,
                "'zero' is not a value; it initializes a whole variable: 'make b: bytes[N] = zero' (also valid for arrays, records and scalars)",
            )),
            other => {
                let found = describe(&other);
                let hint = match other {
                    TokenKind::And | TokenKind::Or => {
                        "; 'and'/'or' are boolean operators, not values"
                    }
                    TokenKind::Is
                    | TokenKind::Equal
                    | TokenKind::Less
                    | TokenKind::Greater
                    | TokenKind::Than => {
                        " the English comparison syntax was removed; use '==', '!=', '<', '>', '<=' or '>='"
                    }
                    TokenKind::Of | TokenKind::All => {
                        " the old 'of'/'all' syntax was removed; use 'bytes[N]' and 'zero'"
                    }
                    TokenKind::Variable => " use 'make' to declare a variable",
                    TokenKind::Function => " use 'task' for functions",
                    TokenKind::Returns => {
                        " use 'give' or '->' for the return type"
                    }
                    TokenKind::Repeat => " use 'repeat' for loops",
                    TokenKind::Otherwise => " use 'otherwise' for the else branch",
                    _ => "",
                };
                Err(self.err(
                    tok.span,
                    &format!("expected an expression, found {found}{hint}"),
                ))
            }
        }
    }
}

/// Rewrite `continue` statements that belong to a desugared `for` loop into
/// `var += 1` followed by `continue`, so every iteration still advances the
/// loop variable. Nested loops are left alone: their `continue` belongs to
/// the inner loop.
fn rewrite_for_continues(block: &Block, var: &str) -> Block {
    let mut statements = Vec::new();
    for stmt in &block.statements {
        match stmt {
            Stmt::Continue(span) => {
                statements.push(Stmt::Assign {
                    name: var.to_string(),
                    op: AssignOp::Add,
                    value: Expr::Int(1, *span),
                    span: *span,
                });
                statements.push(stmt.clone());
            }
            Stmt::If {
                cond,
                then_block,
                else_block,
                span,
            } => statements.push(Stmt::If {
                cond: cond.clone(),
                then_block: rewrite_for_continues(then_block, var),
                else_block: else_block.as_ref().map(|b| rewrite_for_continues(b, var)),
                span: *span,
            }),
            Stmt::Match {
                value,
                arms,
                else_block,
                span,
            } => statements.push(Stmt::Match {
                value: value.clone(),
                arms: arms
                    .iter()
                    .map(|arm| MatchArm {
                        values: arm.values.clone(),
                        body: rewrite_for_continues(&arm.body, var),
                        span: arm.span,
                    })
                    .collect(),
                else_block: else_block.as_ref().map(|b| rewrite_for_continues(b, var)),
                span: *span,
            }),
            _ => statements.push(stmt.clone()),
        }
    }
    Block {
        statements,
        span: block.span,
    }
}

fn describe(kind: &TokenKind) -> String {
    if let Some(name) = crate::lexer::canonical_keyword_name(kind) {
        return format!("'{name}'");
    }
    match kind {
        TokenKind::Heap => "'heap'".into(),
        TokenKind::Packed => "'packed'".into(),
        TokenKind::Export => "'export'".into(),
        TokenKind::Ident(name) => format!("'{name}'"),
        TokenKind::Int(_) | TokenKind::IntMin => "a number".into(),
        TokenKind::RealLit(_) => "a real number".into(),
        TokenKind::Real => "'real'".into(),
        TokenKind::Str(_) | TokenKind::StrTemplate(_) => "a text literal".into(),
        TokenKind::Function => "'function'".into(),
        TokenKind::Fn => "'fn'".into(),
        TokenKind::Returns => "'returns'".into(),
        TokenKind::Return => "'return'".into(),
        TokenKind::End => "'end'".into(),
        TokenKind::Variable => "'make'".into(),
        TokenKind::Var => "'make'".into(),
        TokenKind::Const => "'const'".into(),
        TokenKind::As => "'as'".into(),
        TokenKind::Mut => "'mut'".into(),
        TokenKind::If => "'when'".into(),
        TokenKind::Otherwise => "'otherwise'".into(),
        TokenKind::Else => "'otherwise'".into(),
        TokenKind::While => "'while'".into(),
        TokenKind::Repeat => "'repeat'".into(),
        TokenKind::Loop => "'repeat'".into(),
        TokenKind::Unsafe => "'unsafe'".into(),
        TokenKind::For => "'for'".into(),
        TokenKind::In => "'in'".into(),
        TokenKind::Match => "'match'".into(),
        TokenKind::Case => "'case'".into(),
        TokenKind::DotDot => "'..'".into(),
        TokenKind::Break => "'break'".into(),
        TokenKind::Continue => "'continue'".into(),
        TokenKind::Not => "'!'".into(),
        TokenKind::NotWord => "'not'".into(),
        TokenKind::True => "'true'".into(),
        TokenKind::False => "'false'".into(),
        TokenKind::Is => "'is'".into(),
        TokenKind::Equal => "'equal'".into(),
        TokenKind::Less => "'less'".into(),
        TokenKind::Greater => "'greater'".into(),
        TokenKind::Than => "'than'".into(),
        TokenKind::Of => "'of'".into(),
        TokenKind::All => "'all'".into(),
        TokenKind::Zero => "'zero'".into(),
        TokenKind::Integer => "'integer'".into(),
        TokenKind::Boolean => "'boolean'".into(),
        TokenKind::Text => "'text'".into(),
        TokenKind::Bytes => "'bytes'".into(),
        TokenKind::Make => "'make'".into(),
        TokenKind::Record => "'record'".into(),
        TokenKind::Union => "'union'".into(),
        TokenKind::Enum => "'enum'".into(),
        TokenKind::Alias => "'alias'".into(),
        TokenKind::Foreign => "'foreign'".into(),
        TokenKind::Dot => "'.'".into(),
        TokenKind::Pointer => "'pointer'".into(),
        TokenKind::Null => "'null'".into(),
        TokenKind::Sizeof => "'sizeof'".into(),
        TokenKind::Nothing => "'nothing'".into(),
        TokenKind::And => "'and'".into(),
        TokenKind::Or => "'or'".into(),
        TokenKind::AndAnd => "'&&'".into(),
        TokenKind::OrOr => "'||'".into(),
        TokenKind::LParen => "'('".into(),
        TokenKind::RParen => "')'".into(),
        TokenKind::LBracket => "'['".into(),
        TokenKind::RBracket => "']'".into(),
        TokenKind::Comma => "','".into(),
        TokenKind::Assign => "'='".into(),
        TokenKind::AssignAdd => "'+='".into(),
        TokenKind::AssignSub => "'-='".into(),
        TokenKind::AssignMul => "'*='".into(),
        TokenKind::AssignDiv => "'/='".into(),
        TokenKind::AssignRem => "'%='".into(),
        TokenKind::AssignBitAnd => "'&='".into(),
        TokenKind::AssignBitOr => "'|='".into(),
        TokenKind::AssignBitXor => "'^='".into(),
        TokenKind::AssignShl => "'<<='".into(),
        TokenKind::AssignShr => "'>>='".into(),
        TokenKind::Plus => "'+'".into(),
        TokenKind::Minus => "'-'".into(),
        TokenKind::Star => "'*'".into(),
        TokenKind::Slash => "'/'".into(),
        TokenKind::Percent => "'%'".into(),
        TokenKind::Amp => "'&'".into(),
        TokenKind::Pipe => "'|'".into(),
        TokenKind::Caret => "'^'".into(),
        TokenKind::Shl => "'<<'".into(),
        TokenKind::Shr => "'>>'".into(),
        TokenKind::Lt => "'<'".into(),
        TokenKind::Gt => "'>'".into(),
        TokenKind::EqEq => "'=='".into(),
        TokenKind::NotEq => "'!='".into(),
        TokenKind::LtEq => "'<='".into(),
        TokenKind::GtEq => "'>='".into(),
        TokenKind::Arrow => "'->'".into(),
        TokenKind::Colon => "':'".into(),
        TokenKind::Newline => "a newline".into(),
        TokenKind::Reserved(w) => format!("the reserved word '{w}'"),
        TokenKind::Eof => "end of file".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Parse `src` and return (error text, line, caret column, source line).
    fn parse_err(src: &str) -> (String, String, String) {
        let tokens = crate::lexer::lex(src).expect("source must lex");
        let err = parse(tokens, src).expect_err("source must fail to parse");
        let source_line = err
            .lines()
            .find(|l| l.contains(" | ") && !l.trim_start().starts_with('|'))
            .or_else(|| err.lines().find(|l| l.contains(" | ")))
            .unwrap_or("")
            .to_string();
        let caret_line = err
            .lines()
            .find(|l| l.contains('^'))
            .unwrap_or("")
            .to_string();
        (err, source_line, caret_line)
    }

    /// Text of `src` under the caret in a rendered diagnostic.
    fn caret_text(err: &str, src_line: &str, caret_line: &str, len: usize) -> String {
        let _ = err;
        let col = caret_line.find('^').expect("caret line");
        let start = col.min(src_line.len());
        let end = (start + len).min(src_line.len());
        src_line[start..end].to_string()
    }

    #[test]
    fn spans_point_at_the_offending_token() {
        // `bytes` without [N]: caret on `bytes`, not on `=`.
        let (e, line, caret) = parse_err("task main()\n    make b: bytes = zero\nend\n");
        assert!(e.contains("bytes[N]"), "{e}");
        assert_eq!(caret_text(&e, &line, &caret, 5), "bytes");

        // `pointer[nothing]`: caret on `nothing`, not on `=`.
        let (e, line, caret) = parse_err("task main()\n    make p: pointer[nothing] = null\nend\n");
        assert!(e.contains("cannot point to 'nothing'"), "{e}");
        assert_eq!(caret_text(&e, &line, &caret, 7), "nothing");

        // `case F.a` with an unknown member: caret on the member, not newline.
        let (e, line, caret) = parse_err(
            "enum E\n    a = 3\nend\ntask main()\n    match 1\n        case E.b\n            say(1)\n    end\nend\n",
        );
        assert!(e.contains("unknown enum value E.b"), "{e}");
        assert_eq!(caret_text(&e, &line, &caret, 1), "b");
    }

    #[test]
    fn messages_do_not_recommend_rejected_syntax() {
        let (e, _, _) = parse_err("task main()\n    say(zero)\nend\n");
        assert!(e.contains("make b: bytes[N] = zero"), "{e}");
        assert!(!e.contains("'bytes[N] b = zero'"), "{e}");

        let (e, _, _) = parse_err("task main()\n    say(and)\nend\n");
        assert!(e.contains("boolean operators, not values"), "{e}");
        assert!(!e.contains("were removed"), "{e}");

        let (e, _, _) = parse_err("task main()\n    make t: task() -> integer[2] = null\nend\n");
        assert!(e.contains("use a 'mut' array parameter"), "{e}");
        assert!(!e.contains("'mutable'"), "{e}");

        let (e, _, _) = parse_err("record R\n    end: integer\nend\n");
        assert!(e.contains("cannot be a field name"), "{e}");

        let (e, _, _) = parse_err("enum E\n    end = 1\nend\n");
        assert!(e.contains("cannot be an enum member name"), "{e}");
    }

    #[test]
    fn type_names_use_bracket_syntax() {
        assert_eq!(Type::Array(4).name(), "bytes[4]");
        assert_eq!(Type::IntArray(4).name(), "integer[4]");
    }
}
