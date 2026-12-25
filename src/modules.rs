//! AC01: namespaced library headers and multiple `.lsg` inputs.
//!
//! Each input is expanded and parsed independently, its calls are resolved and
//! its private symbols are mangled, and the resulting programs are merged into
//! one [`Program`] for the existing code generator. Diagnostics use a
//! concatenation of the expanded sources, whose `#line` markers preserve the
//! original file and line of every span.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::ast::*;
use crate::diag::{describe_location, format_error, Span};
use crate::include;
use crate::lexer::{self, TokenKind};
use crate::parser;

struct Unit {
    source: String,
    program: Program,
    aliases: Vec<include::IncludeAlias>,
    index: usize,
    offset: usize,
    private_names: std::collections::HashSet<String>,
}

/// Expand, parse and link all inputs. A single input without any namespaced
/// header follows the old path untouched.
pub fn prepare(paths: &[PathBuf]) -> Result<(Program, String), String> {
    prepare_with_include_paths(paths, &[])
}

/// Like [`prepare`], with ordered fallback directories for `include` lookup.
pub fn prepare_with_include_paths(
    paths: &[PathBuf],
    include_paths: &[PathBuf],
) -> Result<(Program, String), String> {
    if paths.is_empty() {
        return Err("no input files".to_string());
    }
    let mut units = Vec::with_capacity(paths.len());
    for (index, path) in paths.iter().enumerate() {
        let (source, aliases) =
            include::expand_file_with_aliases_and_paths(path, include_paths)?;
        let tokens = lexer::lex(&source)?;
        let alias_map: HashMap<String, String> = aliases
            .iter()
            .map(|a| (a.name.clone(), a.namespace.clone()))
            .collect();
        let program = parser::parse_with_aliases(tokens, &source, alias_map)?;
        units.push(Unit {
            source,
            program,
            aliases,
            index,
            offset: 0,
            private_names: std::collections::HashSet::new(),
        });
    }
    let has_namespaces = units.iter().any(|u| {
        !u.aliases.is_empty()
            || u.program.functions.iter().any(|f| f.namespace.is_some())
            || u.program.consts.iter().any(|c| c.namespace.is_some())
            || u.program
                .globals
                .iter()
                .any(|g| g.declared || g.namespace.is_some())
    });
    if units.len() == 1 && !has_namespaces {
        let unit = units.pop().unwrap();
        return Ok((unit.program, unit.source));
    }

    let mut declarations: HashMap<(String, String), (Function, usize)> = HashMap::new();
    let mut definitions: HashMap<(String, String), (Function, usize)> = HashMap::new();
    let mut public_names: HashMap<(String, String), String> = HashMap::new();
    let mut global_declarations: HashMap<(String, String), (GlobalItem, usize)> =
        HashMap::new();
    let mut global_definitions: HashMap<(String, String), (GlobalItem, usize)> =
        HashMap::new();

    for unit in &mut units {
        resolve_unit(
            unit,
            &mut declarations,
            &mut definitions,
            &mut public_names,
            &mut global_declarations,
            &mut global_definitions,
        )?;
    }

    // A private task has no public symbol, so a qualified use as a value
    // cannot resolve. Report why it is unavailable instead of letting codegen
    // call it an unknown name.
    let mut private_tasks: std::collections::HashSet<(String, String)> =
        std::collections::HashSet::new();
    for unit in &units {
        let mut namespaces: std::collections::HashSet<String> =
            std::collections::HashSet::new();
        for f in &unit.program.functions {
            if let Some(ns) = &f.namespace {
                namespaces.insert(ns.clone());
            }
        }
        for c in &unit.program.consts {
            if let Some(ns) = &c.namespace {
                namespaces.insert(ns.clone());
            }
        }
        for g in &unit.program.globals {
            if let Some(ns) = &g.namespace {
                namespaces.insert(ns.clone());
            }
        }
        for alias in &unit.aliases {
            namespaces.insert(alias.namespace.clone());
        }
        for raw in &unit.private_names {
            for ns in &namespaces {
                private_tasks.insert((ns.clone(), raw.clone()));
            }
        }
    }
    for unit in &units {
        check_private_value_uses(unit, &private_tasks)?;
    }

    for (key, (decl, decl_unit)) in &global_declarations {
        let Some((def, def_unit)) = global_definitions.get(key) else {
            let label = symbol_label(&key.0, &key.1);
            return Err(format_error(
                &units[*decl_unit].source,
                decl.span,
                &format!(
                    "global '{label}' is declared in the header but has no definition in the supplied .lsg files"
                ),
            ));
        };
        if decl.ty != def.ty {
            let label = symbol_label(&key.0, &key.1);
            return Err(format_error(
                &units[*def_unit].source,
                def.span,
                &format!(
                    "global '{label}' does not match its header declaration (header declares '{}', implementation uses '{}')",
                    decl.ty.name(),
                    def.ty.name()
                ),
            ));
        }
    }

    // Every declaration needs exactly one matching implementation. This loop
    // also reports a definition without a declaration through the missing
    // check below only when the declaration was actually present.
    for (key, (decl, decl_unit)) in &declarations {
        let Some((def, def_unit)) = definitions.get(key) else {
            let label = symbol_label(&key.0, &key.1);
            return Err(format_error(
                &units[*decl_unit].source,
                decl.span,
                &format!(
                    "task '{label}' is declared in the header but has no implementation in the supplied .lsg files"
                ),
            ));
        };
        if !same_signature(decl, def) {
            let label = symbol_label(&key.0, &key.1);
            return Err(format_error(
                &units[*def_unit].source,
                def.span,
                &format!(
                    "task '{label}' does not match its header declaration (check parameters, mut, types and return type)"
                ),
            ));
        }
    }

    // A second definition is rejected at insertion time; this count covers a
    // program that is compiled as an object without any consumer.
    let mut mains: Vec<(usize, Span)> = Vec::new();
    for (unit_index, unit) in units.iter().enumerate() {
        for f in &unit.program.functions {
            if !f.declared && f.name == "main" {
                mains.push((unit_index, f.span));
            }
        }
    }
    if mains.len() > 1 {
        let (first_unit, first_span) = mains[0];
        let (second_unit, second_span) = mains[1];
        let first = describe_location(&units[first_unit].source, first_span);
        let second = describe_location(&units[second_unit].source, second_span);
        return Err(format_error(
            &units[second_unit].source,
            second_span,
            &format!(
                "the program declares more than one 'main' task (first at {first}, second at {second})"
            ),
        ));
    }

    let mut merged = Program {
        functions: Vec::new(),
        consts: Vec::new(),
        records: Vec::new(),
        globals: Vec::new(),
        foreigns: Vec::new(),
        heap: None,
    };
    let mut function_names = std::collections::HashSet::new();
    let mut const_names = std::collections::HashSet::new();
    let mut record_names = std::collections::HashSet::new();
    let mut global_names = std::collections::HashSet::new();
    let mut foreign_names = std::collections::HashSet::new();
    let mut source = String::new();

    for unit in &mut units {
        unit.offset = source.len();
        source.push_str(&unit.source);
        if !source.ends_with('\n') {
            source.push('\n');
        }
        let off = unit.offset;
        for mut f in std::mem::take(&mut unit.program.functions) {
            if f.declared {
                continue;
            }
            if !function_names.insert(f.name.clone()) {
                continue;
            }
            shift_function(&mut f, off);
            merged.functions.push(f);
        }
        for mut c in std::mem::take(&mut unit.program.consts) {
            if const_names.insert(c.name.clone()) {
                shift_span(&mut c.span, off);
                merged.consts.push(c);
            }
        }
        for mut r in std::mem::take(&mut unit.program.records) {
            if record_names.insert(r.name.clone()) {
                shift_span(&mut r.span, off);
                for field in &mut r.fields {
                    shift_span(&mut field.span, off);
                }
                merged.records.push(r);
            }
        }
        for mut g in std::mem::take(&mut unit.program.globals) {
            if g.declared {
                continue;
            }
            if global_names.insert(g.name.clone()) {
                shift_span(&mut g.span, off);
                merged.globals.push(g);
            }
        }
        for mut f in std::mem::take(&mut unit.program.foreigns) {
            if foreign_names.insert(f.name.clone()) {
                shift_span(&mut f.span, off);
                merged.foreigns.push(f);
            }
        }
        if let Some((size, mut span)) = unit.program.heap {
            if merged.heap.is_none() {
                shift_span(&mut span, off);
                merged.heap = Some((size, span));
            }
        }
    }

    if source.len() > 8 * 1024 * 1024 {
        return Err("the combined source exceeds the 8 MiB limit".to_string());
    }
    Ok((merged, source))
}

fn resolve_unit(
    unit: &mut Unit,
    declarations: &mut HashMap<(String, String), (Function, usize)>,
    definitions: &mut HashMap<(String, String), (Function, usize)>,
    public_names: &mut HashMap<(String, String), String>,
    global_declarations: &mut HashMap<(String, String), (GlobalItem, usize)>,
    global_definitions: &mut HashMap<(String, String), (GlobalItem, usize)>,
) -> Result<(), String> {
    let mut decls: Vec<(String, String, Function)> = Vec::new();
    for f in &unit.program.functions {
        if !f.declared || f.from_prelude {
            continue;
        }
        let ns = f.namespace.clone().unwrap_or_default();
        let key = (ns.clone(), f.name.clone());
        if let Some((prev, _)) = declarations.get(&key) {
            if !same_signature(prev, f) {
                return Err(format_error(
                    &unit.source,
                    f.span,
                    &format!(
                        "task '{}' has a different signature than the declaration already seen",
                        symbol_label(&ns, &f.name)
                    ),
                ));
            }
        } else {
            declarations.insert(key.clone(), (f.clone(), unit.index));
            public_names.insert(key.clone(), public_symbol(&ns, &f.name));
        }
        decls.push((ns, f.name.clone(), f.clone()));
    }

    // Header globals are declarations without initializers. Record them so
    // their `make` definition can be matched by unqualified name, just like a
    // task implementation is matched to its declaration.
    let mut global_decls: Vec<(String, String, GlobalItem)> = Vec::new();
    for g in &unit.program.globals {
        if !g.declared {
            continue;
        }
        let ns = g.namespace.clone().unwrap_or_default();
        let key = (ns.clone(), g.name.clone());
        if let Some((prev, _)) = global_declarations.get(&key) {
            if prev.ty != g.ty {
                return Err(format_error(
                    &unit.source,
                    g.span,
                    &format!(
                        "global '{}' has a different type than the declaration already seen",
                        symbol_label(&ns, &g.name)
                    ),
                ));
            }
        } else {
            global_declarations.insert(key, (g.clone(), unit.index));
        }
        global_decls.push((ns, g.name.clone(), g.clone()));
    }

    // A namespaced constant is defined by its header, so it is renamed
    // directly. The unqualified name is resolved later only if one included
    // header declares it (a consumer's own constant wins).
    let mut const_namespaces: HashMap<String, Vec<String>> = HashMap::new();
    let mut local_const_names = std::collections::HashSet::new();
    for c in &unit.program.consts {
        if let Some(ns) = &c.namespace {
            const_namespaces
                .entry(c.name.clone())
                .or_default()
                .push(ns.clone());
        } else {
            local_const_names.insert(c.name.clone());
        }
    }
    for c in &mut unit.program.consts {
        if let Some(ns) = &c.namespace {
            c.name = format!("{ns}__{}", c.name);
        }
    }

    // Match an implementation by its unqualified name against this unit's
    // included declarations. More than one included namespace makes the
    // definition ambiguous; include order must never choose one for the user.
    let mut public_for: HashMap<String, Vec<String>> = HashMap::new();
    for (ns, name, _) in &decls {
        public_for.entry(name.clone()).or_default().push(ns.clone());
    }
    let mut local_names: HashMap<String, String> = HashMap::new();
    let mut mangled_publics: HashMap<String, (String, String)> = HashMap::new();
    let mut private_names: std::collections::HashSet<String> =
        std::collections::HashSet::new();
    // A definition in the program's own unit wins over an imported name. The
    // separate library implementation still supplies the declared symbol, so
    // the local task is left private instead of being treated as its body.
    let unit_has_main = unit
        .program
        .functions
        .iter()
        .any(|f| !f.declared && !f.from_prelude && f.name == "main");
    for f in &mut unit.program.functions {
        if f.from_prelude || f.declared {
            continue;
        }
        let consumer_local = unit_has_main
            && f.name != "main"
            && has_unqualified_call(&unit.source, &f.name);
        if !consumer_local {
            if let Some(namespaces) = public_for.get(&f.name) {
                if namespaces.len() > 1 {
                    return Err(format_error(
                        &unit.source,
                        f.span,
                        &format!(
                            "task '{}' is ambiguous because included headers declare it in: {}",
                            f.name,
                            namespaces
                                .iter()
                                .map(|ns| symbol_label(ns, &f.name))
                                .collect::<Vec<_>>()
                                .join(", ")
                        ),
                    ));
                }
            }
            if let Some(namespaces) = public_for.get(&f.name) {
                if let [ns] = namespaces.as_slice() {
                    let name = f.name.clone();
                    let key = (ns.clone(), name.clone());
                    let mangled = public_names
                        .get(&key)
                        .cloned()
                        .unwrap_or_else(|| public_symbol(ns, &name));
                    f.name = mangled.clone();
                    f.namespace = if ns.is_empty() {
                        None
                    } else {
                        Some(ns.clone())
                    };
                    local_names.insert(name.clone(), mangled.clone());
                    mangled_publics.insert(mangled, key);
                    continue;
                }
            }
        }
        {
            let raw = f.name.clone();
            if f.exported || raw == "main" {
                local_names.insert(raw.clone(), raw);
            } else {
                let mangled = format!("__lsg_{}_{}", unit.index, raw);
                local_names.insert(raw.clone(), mangled.clone());
                private_names.insert(raw.clone());
                f.name = mangled;
            }
        }
    }

    // Match global definitions to included header declarations. A definition
    // without a declaration stays private to its translation unit.
    let mut global_for: HashMap<String, Vec<String>> = HashMap::new();
    for (ns, name, _) in &global_decls {
        global_for.entry(name.clone()).or_default().push(ns.clone());
    }
    let mut defined_globals: HashMap<String, String> = HashMap::new();
    for g in &mut unit.program.globals {
        if g.declared {
            continue;
        }
        let raw = g.name.clone();
        match global_for.get(&raw).map(Vec::as_slice) {
            Some([]) | None => {
                let mangled = format!("__lsg_{}_{}", unit.index, raw);
                g.name = mangled.clone();
                defined_globals.insert(raw, mangled);
            }
            Some([ns]) => {
                let mangled = public_symbol(ns, &raw);
                g.name = mangled.clone();
                g.namespace = if ns.is_empty() {
                    None
                } else {
                    Some(ns.clone())
                };
                defined_globals.insert(raw.clone(), mangled);
                let key = (ns.clone(), raw.clone());
                if global_definitions.contains_key(&key) {
                    return Err(format_error(
                        &unit.source,
                        g.span,
                        &format!(
                            "global '{}' is defined more than once",
                            symbol_label(ns, &raw)
                        ),
                    ));
                }
                global_definitions.insert(key, (g.clone(), unit.index));
            }
            Some(namespaces) => {
                return Err(format_error(
                    &unit.source,
                    g.span,
                    &format!(
                        "global '{}' is ambiguous because included headers declare it in: {}",
                        raw,
                        namespaces
                            .iter()
                            .map(|ns| symbol_label(ns, &raw))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                ));
            }
        }
    }

    // Calls in a header implementation must reach the local implementation;
    // a qualified call always uses the namespace and never depends on include
    // order.
    let mut qualified: HashMap<String, String> = HashMap::new();
    for (ns, name, _) in &decls {
        if !ns.is_empty() {
            qualified.insert(format!("{ns}.{name}"), format!("{ns}__{name}"));
        }
    }
    for alias in &unit.aliases {
        for (ns, name, _) in &decls {
            if ns == &alias.namespace {
                qualified.insert(
                    format!("{}.{}", alias.name, name),
                    public_symbol(ns, name),
                );
            }
        }
    }
    let unique_decl: HashMap<String, Vec<String>> = {
        let mut map: HashMap<String, Vec<String>> = HashMap::new();
        for (ns, name, _) in &decls {
            map.entry(name.clone()).or_default().push(ns.clone());
        }
        map
    };

    for f in &mut unit.program.functions {
        if f.declared || f.from_prelude {
            continue;
        }
        let unit_source = unit.source.clone();
        rename_block(
            &mut f.body,
            &local_names,
            &qualified,
            &unique_decl,
            &unit_source,
        )?;
    }

    // Resolve namespaced constants and globals. Qualified names always use
    // the namespace; an unqualified name is accepted only when it is unique
    // among the included headers and the consumer's own declarations.
    let mut value_qualified: HashMap<String, String> = HashMap::new();
    let mut candidates: HashMap<String, Vec<(String, String)>> = HashMap::new();
    let add_candidate = |raw: &str,
                             label: String,
                             target: String,
                             map: &mut HashMap<String, Vec<(String, String)>>| {
        map.entry(raw.to_string()).or_default().push((label, target));
    };

    // AD03: a namespaced task is also a value. Its value name resolves to the
    // same symbol as a call, using the same qualified/unqualified precedence:
    // a local implementation wins, then a unique header declaration, and two
    // headers declaring the same name stay ambiguous.
    for (raw, target) in &local_names {
        add_candidate(raw, raw.clone(), target.clone(), &mut candidates);
    }
    for (ns, name, _) in &decls {
        if local_names.contains_key(name) {
            continue;
        }
        add_candidate(
            name,
            symbol_label(ns, name),
            public_symbol(ns, name),
            &mut candidates,
        );
    }
    value_qualified.extend(qualified.iter().map(|(k, v)| (k.clone(), v.clone())));

    for (raw, namespaces) in &const_namespaces {
        if !local_const_names.contains(raw) {
            for ns in namespaces {
                add_candidate(
                    raw,
                    format!("{ns}.{raw}"),
                    format!("{ns}__{raw}"),
                    &mut candidates,
                );
            }
        }
        for ns in namespaces {
            value_qualified.insert(format!("{ns}.{raw}"), format!("{ns}__{raw}"));
        }
        for alias in &unit.aliases {
            if namespaces.iter().any(|ns| ns == &alias.namespace) {
                value_qualified.insert(
                    format!("{}.{}", alias.name, raw),
                    format!("{}__{}", alias.namespace, raw),
                );
            }
        }
    }
    for (raw, namespaces) in &global_for {
        for ns in namespaces {
            if !ns.is_empty() {
                value_qualified.insert(format!("{ns}.{raw}"), format!("{ns}__{raw}"));
            }
        }
        for alias in &unit.aliases {
            if namespaces.iter().any(|ns| ns == &alias.namespace) {
                value_qualified.insert(
                    format!("{}.{}", alias.name, raw),
                    public_symbol(&alias.namespace, raw),
                );
            }
        }
        if let Some(target) = defined_globals.get(raw) {
            add_candidate(raw, raw.clone(), target.clone(), &mut candidates);
        } else {
            for ns in namespaces {
                add_candidate(
                    raw,
                    symbol_label(ns, raw),
                    public_symbol(ns, raw),
                    &mut candidates,
                );
            }
        }
    }
    for (raw, target) in &defined_globals {
        if !global_for.contains_key(raw) {
            add_candidate(raw, raw.clone(), target.clone(), &mut candidates);
        }
    }
    let value_unqualified: HashMap<String, ValueTarget> = candidates
        .into_iter()
        .map(|(raw, list)| {
            let targets: Vec<String> = list.iter().map(|(_, t)| t.clone()).collect();
            if targets.len() == 1 {
                (raw, ValueTarget::One(targets[0].clone()))
            } else {
                let labels = list.into_iter().map(|(label, _)| label).collect();
                (raw, ValueTarget::Many(labels))
            }
        })
        .collect();
    let value_pass = ValuePass {
        unqualified: &value_unqualified,
        qualified: &value_qualified,
        source: &unit.source,
    };
    for f in &mut unit.program.functions {
        if f.declared || f.from_prelude {
            continue;
        }
        rename_value_block(&mut f.body, &value_pass)?;
    }

    // Definitions complete declarations. Duplicate definitions for the same
    // namespace task are an error, even when they live in different files.
    for f in &unit.program.functions {
        if f.declared || f.from_prelude {
            continue;
        }
        let Some(key) = mangled_publics.get(&f.name).cloned() else {
            continue;
        };
        if let Some((_, _)) = definitions.get(&key) {
            let label = format!("{}.{}", key.0, key.1);
            return Err(format_error(
                &unit.source,
                f.span,
                &format!("task '{label}' is defined more than once"),
            ));
        }
        definitions.insert(key, (f.clone(), unit.index));
    }
    unit.private_names = private_names;
    Ok(())
}

fn check_private_value_uses(
    unit: &Unit,
    private_tasks: &std::collections::HashSet<(String, String)>,
) -> Result<(), String> {
    if private_tasks.is_empty() {
        return Ok(());
    }
    let aliases: HashMap<String, String> = unit
        .aliases
        .iter()
        .map(|a| (a.name.clone(), a.namespace.clone()))
        .collect();
    let mut namespaces: std::collections::HashSet<String> =
        std::collections::HashSet::new();
    for f in &unit.program.functions {
        if let Some(ns) = &f.namespace {
            namespaces.insert(ns.clone());
        }
    }
    for c in &unit.program.consts {
        if let Some(ns) = &c.namespace {
            namespaces.insert(ns.clone());
        }
    }
    for g in &unit.program.globals {
        if let Some(ns) = &g.namespace {
            namespaces.insert(ns.clone());
        }
    }
    for alias in &unit.aliases {
        namespaces.insert(alias.namespace.clone());
    }
    for f in &unit.program.functions {
        if f.declared || f.from_prelude {
            continue;
        }
        check_private_block(
            unit,
            &f.body,
            &aliases,
            &namespaces,
            private_tasks,
        )?;
    }
    Ok(())
}

fn check_private_block(
    unit: &Unit,
    block: &Block,
    aliases: &HashMap<String, String>,
    namespaces: &std::collections::HashSet<String>,
    private_tasks: &std::collections::HashSet<(String, String)>,
) -> Result<(), String> {
    for stmt in &block.statements {
        match stmt {
            Stmt::Let { value, .. } => {
                check_private_expr(unit, value, aliases, namespaces, private_tasks)?
            }
            Stmt::Assign { value, .. } => {
                check_private_expr(unit, value, aliases, namespaces, private_tasks)?
            }
            Stmt::IndexAssign { index, value, .. } => {
                check_private_expr(unit, index, aliases, namespaces, private_tasks)?;
                check_private_expr(unit, value, aliases, namespaces, private_tasks)?;
            }
            Stmt::Expr { expr, .. } => {
                check_private_expr(unit, expr, aliases, namespaces, private_tasks)?
            }
            Stmt::If {
                cond,
                then_block,
                else_block,
                ..
            } => {
                check_private_expr(unit, cond, aliases, namespaces, private_tasks)?;
                check_private_block(unit, then_block, aliases, namespaces, private_tasks)?;
                if let Some(b) = else_block {
                    check_private_block(unit, b, aliases, namespaces, private_tasks)?;
                }
            }
            Stmt::While { cond, body, .. } => {
                check_private_expr(unit, cond, aliases, namespaces, private_tasks)?;
                check_private_block(unit, body, aliases, namespaces, private_tasks)?;
            }
            Stmt::Loop { body, .. } => {
                check_private_block(unit, body, aliases, namespaces, private_tasks)?
            }
            Stmt::Unsafe { body, .. } => {
                check_private_block(unit, body, aliases, namespaces, private_tasks)?
            }
            Stmt::Match {
                value,
                arms,
                else_block,
                ..
            } => {
                check_private_expr(unit, value, aliases, namespaces, private_tasks)?;
                for arm in arms {
                    check_private_block(unit, &arm.body, aliases, namespaces, private_tasks)?;
                }
                if let Some(b) = else_block {
                    check_private_block(unit, b, aliases, namespaces, private_tasks)?;
                }
            }
            Stmt::Return { value, .. } => {
                if let Some(v) = value {
                    check_private_expr(unit, v, aliases, namespaces, private_tasks)?;
                }
            }
            Stmt::DerefAssign { pointer, value, .. } => {
                check_private_expr(unit, pointer, aliases, namespaces, private_tasks)?;
                check_private_expr(unit, value, aliases, namespaces, private_tasks)?;
            }
            Stmt::FieldAssign { base, value, .. } => {
                check_private_expr(unit, base, aliases, namespaces, private_tasks)?;
                check_private_expr(unit, value, aliases, namespaces, private_tasks)?;
            }
            Stmt::StoreAssign { target, value, .. } => {
                check_private_expr(unit, target, aliases, namespaces, private_tasks)?;
                check_private_expr(unit, value, aliases, namespaces, private_tasks)?;
            }
            Stmt::Break(_) | Stmt::Continue(_) => {}
        }
    }
    Ok(())
}

fn check_private_expr(
    unit: &Unit,
    expr: &Expr,
    aliases: &HashMap<String, String>,
    namespaces: &std::collections::HashSet<String>,
    private_tasks: &std::collections::HashSet<(String, String)>,
) -> Result<(), String> {
    if let Expr::Field { base, field, span } = expr {
        if let Expr::Var(base_name, _) = &**base {
            let ns = aliases.get(base_name).unwrap_or(base_name);
            if namespaces.contains(ns) && private_tasks.contains(&(ns.clone(), field.clone())) {
                return Err(format_error(
                    &unit.source,
                    *span,
                    &format!(
                        "task '{field}' is private to namespace '{ns}'; declare it in a namespace header to make it public"
                    ),
                ));
            }
        }
    }
    match expr {
        Expr::Interp(parts, _) | Expr::ArrayLit(parts, _) => {
            for part in parts {
                check_private_expr(unit, part, aliases, namespaces, private_tasks)?;
            }
        }
        Expr::Deref(e, _) | Expr::AddrOf(e, _) | Expr::Cast(e, _, _) => {
            check_private_expr(unit, e, aliases, namespaces, private_tasks)?
        }
        Expr::Field { base, .. } => {
            check_private_expr(unit, base, aliases, namespaces, private_tasks)?
        }
        Expr::IndexPost { base, index, .. } => {
            check_private_expr(unit, base, aliases, namespaces, private_tasks)?;
            check_private_expr(unit, index, aliases, namespaces, private_tasks)?;
        }
        Expr::RecordLit { args, .. } => {
            for arg in args {
                check_private_expr(unit, arg, aliases, namespaces, private_tasks)?;
            }
        }
        Expr::ArrayRepeat(e, _, _) => {
            check_private_expr(unit, e, aliases, namespaces, private_tasks)?
        }
        Expr::Binary { lhs, rhs, .. } => {
            check_private_expr(unit, lhs, aliases, namespaces, private_tasks)?;
            check_private_expr(unit, rhs, aliases, namespaces, private_tasks)?;
        }
        Expr::Unary { expr, .. } => {
            check_private_expr(unit, expr, aliases, namespaces, private_tasks)?
        }
        Expr::Call { args, .. } => {
            for arg in args {
                check_private_expr(unit, arg, aliases, namespaces, private_tasks)?;
            }
        }
        Expr::Index { index, .. } => {
            check_private_expr(unit, index, aliases, namespaces, private_tasks)?
        }
        Expr::Assign { value, .. } => {
            check_private_expr(unit, value, aliases, namespaces, private_tasks)?
        }
        Expr::IndexAssign { index, value, .. } => {
            check_private_expr(unit, index, aliases, namespaces, private_tasks)?;
            check_private_expr(unit, value, aliases, namespaces, private_tasks)?;
        }
        _ => {}
    }
    Ok(())
}

/// True when the source calls `name(...)` without a namespace qualifier.
/// A declaration or definition header (`task name(`) is not a call.
fn has_unqualified_call(source: &str, name: &str) -> bool {
    let Ok(tokens) = lexer::lex(source) else {
        return false;
    };
    for (index, token) in tokens.iter().enumerate() {
        let TokenKind::Ident(word) = &token.kind else {
            continue;
        };
        if word != name {
            continue;
        }
        if !matches!(
            tokens.get(index + 1).map(|t| &t.kind),
            Some(TokenKind::LParen)
        ) {
            continue;
        }
        let previous = index
            .checked_sub(1)
            .and_then(|before| tokens.get(before))
            .map(|t| &t.kind);
        if matches!(previous, Some(TokenKind::Dot)) {
            continue;
        }
        if matches!(previous, Some(TokenKind::Fn)) {
            continue;
        }
        return true;
    }
    false
}

fn symbol_label(namespace: &str, name: &str) -> String {
    if namespace.is_empty() {
        name.to_string()
    } else {
        format!("{namespace}.{name}")
    }
}

fn public_symbol(namespace: &str, name: &str) -> String {
    if namespace.is_empty() {
        name.to_string()
    } else {
        format!("{namespace}__{name}")
    }
}

fn same_signature(a: &Function, b: &Function) -> bool {
    a.ret == b.ret
        && a.params.len() == b.params.len()
        && a.params.iter().zip(&b.params).all(|(x, y)| {
            x.name == y.name && x.ty == y.ty && x.mutable == y.mutable
        })
}

fn rename_block(
    block: &mut Block,
    local: &HashMap<String, String>,
    qualified: &HashMap<String, String>,
    unique: &HashMap<String, Vec<String>>,
    source: &str,
) -> Result<(), String> {
    for stmt in &mut block.statements {
        rename_stmt(stmt, local, qualified, unique, source)?;
    }
    Ok(())
}

fn rename_stmt(
    stmt: &mut Stmt,
    local: &HashMap<String, String>,
    qualified: &HashMap<String, String>,
    unique: &HashMap<String, Vec<String>>,
    source: &str,
) -> Result<(), String> {
    match stmt {
        Stmt::Let { value, .. } | Stmt::Assign { value, .. } => {
            rename_expr(value, local, qualified, unique, source)?
        }
        Stmt::IndexAssign {
            index, value, ..
        } => {
            rename_expr(index, local, qualified, unique, source)?;
            rename_expr(value, local, qualified, unique, source)?;
        }
        Stmt::Expr { expr, .. } => rename_expr(expr, local, qualified, unique, source)?,
        Stmt::If {
            cond,
            then_block,
            else_block,
            ..
        } => {
            rename_expr(cond, local, qualified, unique, source)?;
            rename_block(then_block, local, qualified, unique, source)?;
            if let Some(b) = else_block {
                rename_block(b, local, qualified, unique, source)?;
            }
        }
        Stmt::While { cond, body, .. } => {
            rename_expr(cond, local, qualified, unique, source)?;
            rename_block(body, local, qualified, unique, source)?;
        }
        Stmt::Loop { body, .. } => {
            rename_block(body, local, qualified, unique, source)?
        }
        Stmt::Unsafe { body, .. } => {
            rename_block(body, local, qualified, unique, source)?
        }
        Stmt::Match {
            value,
            arms,
            else_block,
            ..
        } => {
            rename_expr(value, local, qualified, unique, source)?;
            for arm in arms {
                rename_block(&mut arm.body, local, qualified, unique, source)?;
            }
            if let Some(b) = else_block {
                rename_block(b, local, qualified, unique, source)?;
            }
        }
        Stmt::Return { value, .. } => {
            if let Some(v) = value {
                rename_expr(v, local, qualified, unique, source)?;
            }
        }
        Stmt::DerefAssign {
            pointer, value, ..
        } => {
            rename_expr(pointer, local, qualified, unique, source)?;
            rename_expr(value, local, qualified, unique, source)?;
        }
        Stmt::FieldAssign {
            base, value, ..
        } => {
            rename_expr(base, local, qualified, unique, source)?;
            rename_expr(value, local, qualified, unique, source)?;
        }
        Stmt::StoreAssign { target, value, .. } => {
            rename_expr(target, local, qualified, unique, source)?;
            rename_expr(value, local, qualified, unique, source)?;
        }
        Stmt::Break(_) | Stmt::Continue(_) => {}
    }
    Ok(())
}

fn rename_expr(
    expr: &mut Expr,
    local: &HashMap<String, String>,
    qualified: &HashMap<String, String>,
    unique: &HashMap<String, Vec<String>>,
    source: &str,
) -> Result<(), String> {
    match expr {
        Expr::Call { name, args, span } => {
            for arg in args.iter_mut() {
                rename_expr(arg, local, qualified, unique, source)?;
            }
            if let Some(dot) = name.find('.') {
                let ns = &name[..dot];
                if let Some(mangled) = qualified.get(name) {
                    *name = mangled.clone();
                } else {
                    return Err(format_error(
                        source,
                        *span,
                        &format!(
                            "task '{}' is not declared in namespace '{ns}' by an included header",
                            &name[dot + 1..]
                        ),
                    ));
                }
            } else if let Some(mangled) = local.get(name) {
                *name = mangled.clone();
            } else if let Some(ns) = unique.get(name) {
                match ns.as_slice() {
                    [only] => {
                        if !only.is_empty() {
                            *name = format!("{only}__{name}");
                        }
                    }
                    many => {
                        return Err(format_error(
                            source,
                            *span,
                            &format!(
                                "unqualified call '{}' is ambiguous; qualify it with one of: {}",
                                name,
                                many.iter()
                                    .map(|n| symbol_label(n, name))
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            ),
                        ));
                    }
                }
            }
        }
        Expr::Interp(parts, _) | Expr::ArrayLit(parts, _) => {
            for part in parts {
                rename_expr(part, local, qualified, unique, source)?;
            }
        }
        Expr::Deref(e, _) | Expr::AddrOf(e, _) | Expr::Cast(e, _, _) => {
            rename_expr(e, local, qualified, unique, source)?
        }
        Expr::Field { base, .. } => rename_expr(base, local, qualified, unique, source)?,
        Expr::IndexPost { base, index, .. } => {
            rename_expr(base, local, qualified, unique, source)?;
            rename_expr(index, local, qualified, unique, source)?;
        }
        Expr::RecordLit { args, .. } => {
            for arg in args {
                rename_expr(arg, local, qualified, unique, source)?;
            }
        }
        Expr::ArrayRepeat(e, _, _) => rename_expr(e, local, qualified, unique, source)?,
        Expr::Binary { lhs, rhs, .. } => {
            rename_expr(lhs, local, qualified, unique, source)?;
            rename_expr(rhs, local, qualified, unique, source)?;
        }
        Expr::Unary { expr, .. } => rename_expr(expr, local, qualified, unique, source)?,
        Expr::Index { index, .. } => rename_expr(index, local, qualified, unique, source)?,
        Expr::Assign { value, .. } => rename_expr(value, local, qualified, unique, source)?,
        Expr::IndexAssign { index, value, .. } => {
            rename_expr(index, local, qualified, unique, source)?;
            rename_expr(value, local, qualified, unique, source)?;
        }
        _ => {}
    }
    Ok(())
}

enum ValueTarget {
    One(String),
    Many(Vec<String>),
}

struct ValuePass<'a> {
    unqualified: &'a HashMap<String, ValueTarget>,
    qualified: &'a HashMap<String, String>,
    source: &'a str,
}

fn value_target(
    pass: &ValuePass,
    name: &str,
    span: Span,
) -> Result<Option<String>, String> {
    match pass.unqualified.get(name) {
        Some(ValueTarget::One(target)) => Ok(Some(target.clone())),
        Some(ValueTarget::Many(candidates)) => Err(format_error(
            pass.source,
            span,
            &format!(
                "name '{}' is ambiguous; qualify it with one of: {}",
                name,
                candidates.join(", ")
            ),
        )),
        None => Ok(None),
    }
}

fn rename_value_block(block: &mut Block, pass: &ValuePass) -> Result<(), String> {
    for stmt in &mut block.statements {
        rename_value_stmt(stmt, pass)?;
    }
    Ok(())
}

fn rename_value_stmt(stmt: &mut Stmt, pass: &ValuePass) -> Result<(), String> {
    match stmt {
        Stmt::Let { value, .. } => rename_value_expr(value, pass)?,
        Stmt::Assign { name, value, span, .. } => {
            if let Some(target) = value_target(pass, name, *span)? {
                *name = target;
            }
            rename_value_expr(value, pass)?;
        }
        Stmt::IndexAssign {
            name,
            index,
            value,
            span,
            ..
        } => {
            if let Some(target) = value_target(pass, name, *span)? {
                *name = target;
            }
            rename_value_expr(index, pass)?;
            rename_value_expr(value, pass)?;
        }
        Stmt::Expr { expr, .. } => rename_value_expr(expr, pass)?,
        Stmt::If {
            cond,
            then_block,
            else_block,
            ..
        } => {
            rename_value_expr(cond, pass)?;
            rename_value_block(then_block, pass)?;
            if let Some(b) = else_block {
                rename_value_block(b, pass)?;
            }
        }
        Stmt::While { cond, body, .. } => {
            rename_value_expr(cond, pass)?;
            rename_value_block(body, pass)?;
        }
        Stmt::Loop { body, .. } => rename_value_block(body, pass)?,
        Stmt::Unsafe { body, .. } => rename_value_block(body, pass)?,
        Stmt::Match {
            value,
            arms,
            else_block,
            ..
        } => {
            rename_value_expr(value, pass)?;
            for arm in arms {
                rename_value_block(&mut arm.body, pass)?;
            }
            if let Some(b) = else_block {
                rename_value_block(b, pass)?;
            }
        }
        Stmt::Return { value, .. } => {
            if let Some(v) = value {
                rename_value_expr(v, pass)?;
            }
        }
        Stmt::DerefAssign {
            pointer, value, ..
        } => {
            rename_value_expr(pointer, pass)?;
            rename_value_expr(value, pass)?;
        }
        Stmt::FieldAssign {
            base, value, ..
        } => {
            rename_value_expr(base, pass)?;
            rename_value_expr(value, pass)?;
        }
        Stmt::StoreAssign { target, value, .. } => {
            rename_value_expr(target, pass)?;
            rename_value_expr(value, pass)?;
        }
        Stmt::Break(_) | Stmt::Continue(_) => {}
    }
    Ok(())
}

fn rename_value_expr(expr: &mut Expr, pass: &ValuePass) -> Result<(), String> {
    if let Expr::Field { base, field, span } = expr {
        if let Expr::Var(ns, _) = &**base {
            if let Some(target) = pass
                .qualified
                .get(&format!("{ns}.{field}"))
                .cloned()
            {
                *expr = Expr::Var(target, *span);
                return Ok(());
            }
        }
    }
    match expr {
        Expr::Var(name, span) => {
            if let Some(target) = value_target(pass, name, *span)? {
                *name = target;
            }
        }
        Expr::Assign { name, value, span, .. } => {
            if let Some(target) = value_target(pass, name, *span)? {
                *name = target;
            }
            rename_value_expr(value, pass)?;
        }
        Expr::Index { name, index, span } => {
            if let Some(target) = value_target(pass, name, *span)? {
                *name = target;
            }
            rename_value_expr(index, pass)?;
        }
        Expr::IndexAssign {
            name,
            index,
            value,
            span,
            ..
        } => {
            if let Some(target) = value_target(pass, name, *span)? {
                *name = target;
            }
            rename_value_expr(index, pass)?;
            rename_value_expr(value, pass)?;
        }
        Expr::Interp(parts, _) | Expr::ArrayLit(parts, _) => {
            for part in parts {
                rename_value_expr(part, pass)?;
            }
        }
        Expr::Deref(e, _) | Expr::AddrOf(e, _) | Expr::Cast(e, _, _) => {
            rename_value_expr(e, pass)?
        }
        Expr::Field { base, .. } => rename_value_expr(base, pass)?,
        Expr::IndexPost { base, index, .. } => {
            rename_value_expr(base, pass)?;
            rename_value_expr(index, pass)?;
        }
        Expr::RecordLit { args, .. } => {
            for arg in args {
                rename_value_expr(arg, pass)?;
            }
        }
        Expr::ArrayRepeat(e, _, _) => rename_value_expr(e, pass)?,
        Expr::Binary { lhs, rhs, .. } => {
            rename_value_expr(lhs, pass)?;
            rename_value_expr(rhs, pass)?;
        }
        Expr::Unary { expr, .. } => rename_value_expr(expr, pass)?,
        Expr::Call { args, .. } => {
            for arg in args {
                rename_value_expr(arg, pass)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn shift_span(span: &mut Span, offset: usize) {
    span.start += offset;
    span.end += offset;
}

fn shift_block(block: &mut Block, offset: usize) {
    shift_span(&mut block.span, offset);
    for stmt in &mut block.statements {
        shift_stmt(stmt, offset);
    }
}

fn shift_function(f: &mut Function, offset: usize) {
    shift_span(&mut f.span, offset);
    for p in &mut f.params {
        shift_span(&mut p.span, offset);
    }
    shift_block(&mut f.body, offset);
}

fn shift_stmt(stmt: &mut Stmt, offset: usize) {
    match stmt {
        Stmt::Let { value, span, .. } | Stmt::Assign { value, span, .. } => {
            shift_expr(value, offset);
            shift_span(span, offset);
        }
        Stmt::IndexAssign {
            index, value, span, ..
        } => {
            shift_expr(index, offset);
            shift_expr(value, offset);
            shift_span(span, offset);
        }
        Stmt::Expr { expr, span, .. } => {
            shift_expr(expr, offset);
            shift_span(span, offset);
        }
        Stmt::If {
            cond,
            then_block,
            else_block,
            span,
        } => {
            shift_expr(cond, offset);
            shift_block(then_block, offset);
            if let Some(b) = else_block {
                shift_block(b, offset);
            }
            shift_span(span, offset);
        }
        Stmt::While { cond, body, span } => {
            shift_expr(cond, offset);
            shift_block(body, offset);
            shift_span(span, offset);
        }
        Stmt::Loop { body, span } => {
            shift_block(body, offset);
            shift_span(span, offset);
        }
        Stmt::Unsafe { body, span } => {
            shift_block(body, offset);
            shift_span(span, offset);
        }
        Stmt::Match {
            value,
            arms,
            else_block,
            span,
        } => {
            shift_expr(value, offset);
            for arm in arms {
                shift_block(&mut arm.body, offset);
                shift_span(&mut arm.span, offset);
            }
            if let Some(b) = else_block {
                shift_block(b, offset);
            }
            shift_span(span, offset);
        }
        Stmt::Return { value, span } => {
            if let Some(v) = value {
                shift_expr(v, offset);
            }
            shift_span(span, offset);
        }
        Stmt::DerefAssign {
            pointer,
            value,
            span,
            ..
        } => {
            shift_expr(pointer, offset);
            shift_expr(value, offset);
            shift_span(span, offset);
        }
        Stmt::FieldAssign {
            base,
            value,
            span,
            ..
        } => {
            shift_expr(base, offset);
            shift_expr(value, offset);
            shift_span(span, offset);
        }
        Stmt::StoreAssign {
            target,
            value,
            span,
            ..
        } => {
            shift_expr(target, offset);
            shift_expr(value, offset);
            shift_span(span, offset);
        }
        Stmt::Break(span) | Stmt::Continue(span) => shift_span(span, offset),
    }
}

fn shift_expr(expr: &mut Expr, offset: usize) {
    match expr {
        Expr::Call { args, span, .. } => {
            for a in args {
                shift_expr(a, offset);
            }
            shift_span(span, offset);
        }
        Expr::Interp(parts, span) | Expr::ArrayLit(parts, span) => {
            for p in parts {
                shift_expr(p, offset);
            }
            shift_span(span, offset);
        }
        Expr::Deref(e, span) | Expr::AddrOf(e, span) => {
            shift_expr(e, offset);
            shift_span(span, offset);
        }
        Expr::Cast(e, _, span) => {
            shift_expr(e, offset);
            shift_span(span, offset);
        }
        Expr::Field { base, span, .. } => {
            shift_expr(base, offset);
            shift_span(span, offset);
        }
        Expr::IndexPost { base, index, span } => {
            shift_expr(base, offset);
            shift_expr(index, offset);
            shift_span(span, offset);
        }
        Expr::RecordLit { args, span, .. } => {
            for a in args {
                shift_expr(a, offset);
            }
            shift_span(span, offset);
        }
        Expr::ArrayRepeat(e, _, span) => {
            shift_expr(e, offset);
            shift_span(span, offset);
        }
        Expr::Binary { lhs, rhs, span, .. } => {
            shift_expr(lhs, offset);
            shift_expr(rhs, offset);
            shift_span(span, offset);
        }
        Expr::Unary { expr, span, .. } => {
            shift_expr(expr, offset);
            shift_span(span, offset);
        }
        Expr::Index { index, span, .. } => {
            shift_expr(index, offset);
            shift_span(span, offset);
        }
        Expr::Assign { value, span, .. } => {
            shift_expr(value, offset);
            shift_span(span, offset);
        }
        Expr::IndexAssign { index, value, span, .. } => {
            shift_expr(index, offset);
            shift_expr(value, offset);
            shift_span(span, offset);
        }
        Expr::Int(_, span)
        | Expr::Real(_, span)
        | Expr::Bool(_, span)
        | Expr::Str(_, span)
        | Expr::Var(_, span)
        | Expr::Null(span) => shift_span(span, offset),
    }
}

/// Public entry used by `lib.rs` to decide if a source needs the module pass.
pub fn input_display(path: &Path) -> String {
    path.display().to_string()
}
