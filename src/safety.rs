//! Lightweight ownership and borrow checking for pointer locals.
//!
//! This pass is deliberately linear in the size of the AST: it keeps a small
//! per-scope state table and never builds a graph or computes a fixpoint. It
//! tracks pointer-typed locals created by `malloc`, `calloc` or `realloc`, and
//! pointer parameters as borrowed values the callee may read but not free or
//! realloc. Globals and ordinary task calls stay untracked. Diagnostics are
//! conservative: if anything might have happened, the pass assumes it did. A
//! loop body that can reach a second iteration is replayed once, entered with
//! the state one completed iteration leaves behind, so freeing or moving an
//! owned pointer in the body without reassigning it is caught on the replay
//! instead of trapping at runtime.

use crate::ast::{AssignOp, Block, Expr, Function, Program, Stmt, Type};
use crate::diag::{format_error, Span};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Other,
    Untracked,
    Parameter,
    Owned,
    Moved,
    Freed,
    Borrowed,
}

#[derive(Clone, Debug, Default)]
struct State {
    kinds: Vec<Kind>,
    /// For each binding, the binding ids it currently borrows from.
    borrows: Vec<Vec<usize>>,
}

#[derive(Clone, Debug)]
enum Fx {
    None,
    Owned,
    Move(usize),
    Borrow(Vec<usize>),
}

struct Checker<'a> {
    source: &'a str,
    warnings: Vec<String>,
    names: Vec<String>,
    spans: Vec<Span>,
    is_ptr: Vec<bool>,
    declared_unsafe: Vec<bool>,
    scopes: Vec<Vec<(String, usize)>>,
    state: State,
    unsafe_depth: usize,
    /// > 0 while replaying a loop body as its second iteration. Nested
    /// loops are not replayed again inside a replay: their own second
    /// iteration was already checked during the first pass, and the replay
    /// entry state already carries one full outer iteration, so a single
    /// pass over the nested body still sees dead pointers. This keeps the
    /// pass quadratic in loop nesting instead of exponential.
    loop_replay: usize,
}

pub fn check(program: &Program, source: &str) -> Result<Vec<String>, String> {
    let mut checker = Checker::new(source);
    for function in &program.functions {
        if function.from_prelude || function.declared {
            continue;
        }
        checker.check_function(function)?;
    }
    Ok(checker.warnings)
}

impl<'a> Checker<'a> {
    fn new(source: &'a str) -> Self {
        Self {
            source,
            warnings: Vec::new(),
            names: Vec::new(),
            spans: Vec::new(),
            is_ptr: Vec::new(),
            declared_unsafe: Vec::new(),
            scopes: Vec::new(),
            state: State::default(),
            unsafe_depth: 0,
            loop_replay: 0,
        }
    }

    fn check_function(&mut self, function: &Function) -> Result<(), String> {
        self.names.clear();
        self.spans.clear();
        self.is_ptr.clear();
        self.declared_unsafe.clear();
        self.scopes.clear();
        self.state = State::default();
        self.unsafe_depth = 0;
        self.loop_replay = 0;

        // Function parameters are borrowed inputs, not owned by the callee.
        self.push_scope();
        for param in &function.params {
            let pointer = matches!(param.ty, Type::Ptr(_));
            let kind = if pointer {
                Kind::Parameter
            } else {
                Kind::Other
            };
            self.declare(&param.name, param.span, pointer, kind);
        }
        self.check_block(&function.body)?;
        self.pop_scope();
        Ok(())
    }

    fn push_scope(&mut self) {
        self.scopes.push(Vec::new());
    }

    fn pop_scope(&mut self) {
        let Some(scope) = self.scopes.pop() else {
            return;
        };
        for (name, id) in scope.into_iter().rev() {
            let kind = self.state.kinds.get(id).copied().unwrap_or(Kind::Other);
            if kind == Kind::Owned
                && self.loop_replay == 0
                && self.unsafe_depth == 0
                && !self.declared_unsafe.get(id).copied().unwrap_or(false)
            {
                self.warnings
                    .push(format!("owned pointer '{}' is never freed", name));
            }
            self.end_borrow(id);
            self.invalidate_borrows_to(id);
        }
    }

    fn declare(&mut self, name: &str, span: Span, pointer: bool, kind: Kind) -> usize {
        let id = self.names.len();
        self.names.push(name.to_string());
        self.spans.push(span);
        self.is_ptr.push(pointer);
        self.declared_unsafe.push(self.unsafe_depth > 0);
        if self.state.kinds.len() <= id {
            self.state.kinds.resize(id + 1, Kind::Other);
            self.state.borrows.resize(id + 1, Vec::new());
        }
        self.state.kinds[id] = kind;
        self.state.borrows[id].clear();
        if let Some(scope) = self.scopes.last_mut() {
            scope.push((name.to_string(), id));
        }
        id
    }

    fn lookup(&self, name: &str) -> Option<usize> {
        for scope in self.scopes.iter().rev() {
            for (candidate, id) in scope.iter().rev() {
                if candidate == name {
                    return Some(*id);
                }
            }
        }
        None
    }

    fn error(&self, span: Span, message: &str) -> Result<(), String> {
        if self.unsafe_depth > 0 {
            Ok(())
        } else if self.loop_replay > 0 {
            // The offending line is written once; say why it is an error
            // anyway, since the second iteration is what reaches it dead.
            let message = format!(
                "{message} on a later loop iteration; reassign the pointer \
                 inside the loop or move this after the loop"
            );
            Err(format_error(self.source, span, &message))
        } else {
            Err(format_error(self.source, span, message))
        }
    }

    fn check_read(&self, id: usize, span: Span) -> Result<(), String> {
        match self.state.kinds[id] {
            Kind::Moved => {
                let name = &self.names[id];
                self.error(span, &format!("use of moved pointer '{}'", name))
            }
            Kind::Freed => {
                let name = &self.names[id];
                self.error(span, &format!("use of freed pointer '{}'", name))
            }
            _ => Ok(()),
        }
    }

    fn ensure_not_borrowed(
        &self,
        id: usize,
        action: &str,
        span: Span,
    ) -> Result<(), String> {
        for (holder, targets) in self.state.borrows.iter().enumerate() {
            if targets.contains(&id) {
                if let Some(borrower) = self.names.get(holder) {
                    let name = &self.names[id];
                    return self.error(
                        span,
                        &format!(
                            "cannot {} '{}' while it is borrowed by '{}'",
                            action, name, borrower
                        ),
                    );
                }
            }
        }
        Ok(())
    }

    fn end_borrow(&mut self, id: usize) {
        if let Some(targets) = self.state.borrows.get_mut(id) {
            targets.clear();
        }
    }

    fn invalidate_borrows_to(&mut self, target: usize) {
        for targets in &mut self.state.borrows {
            targets.retain(|candidate| *candidate != target);
        }
    }

    fn register_borrow(&mut self, holder: usize, targets: &[usize]) {
        if let Some(list) = self.state.borrows.get_mut(holder) {
            for target in targets {
                if !list.contains(target) {
                    list.push(*target);
                }
            }
        }
    }

    fn move_var(&mut self, id: usize, span: Span) -> Result<(), String> {
        let kind = self.state.kinds[id];
        if kind == Kind::Moved || kind == Kind::Freed {
            return self.check_read(id, span);
        }
        self.ensure_not_borrowed(id, "move", span)?;
        if kind == Kind::Owned {
            self.state.kinds[id] = Kind::Moved;
        }
        self.end_borrow(id);
        self.invalidate_borrows_to(id);
        Ok(())
    }

    fn realloc_from(&mut self, id: usize, span: Span) -> Result<(), String> {
        let kind = self.state.kinds[id];
        if kind == Kind::Parameter {
            return self.error(
                span,
                &format!("cannot realloc borrowed parameter '{}'", self.names[id]),
            );
        }
        if kind == Kind::Moved || kind == Kind::Freed {
            // A cast around the expression is handled by `escape`; a plain
            // realloc of a dead pointer is still a use-after-move/free.
            self.check_read(id, span)?;
        }
        self.ensure_not_borrowed(id, "realloc", span)?;
        // realloc consumes its source. The returned allocation is owned by the
        // caller, not by the old variable; only an assignment such as
        // `p = realloc(p, n)` can give ownership back to `p`.
        self.state.kinds[id] = Kind::Moved;
        self.end_borrow(id);
        self.invalidate_borrows_to(id);
        Ok(())
    }

    fn check_block(&mut self, block: &Block) -> Result<(), String> {
        self.push_scope();
        for statement in &block.statements {
            self.check_stmt(statement)?;
        }
        self.pop_scope();
        Ok(())
    }

    fn check_stmt(&mut self, statement: &Stmt) -> Result<(), String> {
        match statement {
            Stmt::Let {
                name,
                ty,
                value,
                span,
                ..
            } => {
                let pointer = matches!(ty, Some(Type::Ptr(_)));
                let effect = self.eval_expr(value)?;
                let initial = if !pointer {
                    Kind::Other
                } else {
                    match effect {
                        Fx::Owned | Fx::Move(_) => Kind::Owned,
                        Fx::Borrow(_) => Kind::Borrowed,
                        Fx::None => Kind::Untracked,
                    }
                };
                let id = self.declare(name, *span, pointer, initial);
                if pointer {
                    match effect {
                        Fx::Move(source) => self.move_var(source, *span)?,
                        Fx::Borrow(targets) => self.register_borrow(id, &targets),
                        Fx::Owned | Fx::None => {}
                    }
                }
                Ok(())
            }
            Stmt::Assign {
                name,
                op,
                value,
                span,
            } => self.assign(name, *op, value, *span),
            Stmt::IndexAssign {
                name,
                index,
                value,
                span,
                ..
            } => {
                self.eval_expr(index)?;
                self.read_named(name, *span, false)?;
                self.eval_expr(value)?;
                Ok(())
            }
            Stmt::Expr { expr, .. } => {
                self.eval_expr(expr)?;
                Ok(())
            }
            Stmt::If {
                cond,
                then_block,
                else_block,
                ..
            } => {
                self.eval_expr(cond)?;
                let base = self.state.clone();
                self.check_block(then_block)?;
                let then_state = self.state.clone();
                let else_state = if let Some(block) = else_block {
                    self.state = base.clone();
                    self.check_block(block)?;
                    self.state.clone()
                } else {
                    base.clone()
                };
                self.state = self.merge(&base, &then_state, &else_state);
                Ok(())
            }
            Stmt::While { cond, body, .. } => self.check_loop(Some(cond), body),
            Stmt::Loop { body, .. } => self.check_loop(None, body),
            Stmt::Unsafe { body, .. } => {
                self.unsafe_depth += 1;
                let result = self.check_block(body);
                self.unsafe_depth -= 1;
                result
            }
            Stmt::Match {
                value,
                arms,
                else_block,
                ..
            } => {
                self.eval_expr(value)?;
                let base = self.state.clone();
                let mut merged = if let Some(block) = else_block {
                    self.check_block(block)?;
                    self.state.clone()
                } else {
                    base.clone()
                };
                for arm in arms {
                    self.state = base.clone();
                    self.check_block(&arm.body)?;
                    let arm_state = self.state.clone();
                    merged = self.merge(&base, &merged, &arm_state);
                }
                self.state = merged;
                Ok(())
            }
            Stmt::Return { value, span } => {
                if let Some(value) = value {
                    let effect = self.eval_expr(value)?;
                    if let Fx::Move(id) = effect {
                        self.move_var(id, *span)?;
                    }
                }
                Ok(())
            }
            Stmt::Break(_) | Stmt::Continue(_) => Ok(()),
            Stmt::DerefAssign {
                pointer, value, ..
            } => {
                self.eval_expr(pointer)?;
                self.eval_expr(value)?;
                Ok(())
            }
            Stmt::FieldAssign {
                base, value, ..
            } => {
                self.eval_expr(base)?;
                self.eval_expr(value)?;
                Ok(())
            }
            Stmt::StoreAssign { target, value, .. } => {
                self.eval_expr(target)?;
                self.eval_expr(value)?;
                Ok(())
            }
        }
    }

    /// Check a loop body once from the entry state, then — if control can
    /// reach a second iteration — replay it entered with the state the
    /// first iteration leaves behind. The replay is what rejects
    /// `while ... free(p) ... end` (double free on the second turn) and
    /// moving an owned pointer in the body and reusing the source on the
    /// next turn, while patterns that reassign (`p = malloc(...)` before
    /// each `free(p)`) or declare the owned pointer inside the body stay
    /// valid because the replay starts from the reassigned/fresh state.
    /// A body that can only leave by `break`/`give` never starts a second
    /// iteration, so it is not replayed (`free(p); break` stays valid).
    fn check_loop(&mut self, cond: Option<&Expr>, body: &Block) -> Result<(), String> {
        if let Some(cond) = cond {
            self.eval_expr(cond)?;
        }
        let base = self.state.clone();
        self.check_block(body)?;
        let body_state = self.state.clone();
        let flow = block_flow(body);
        if matches!(cond, Some(Expr::Bool(false, _))) {
            // The body is still checked once above, but it never runs, so
            // it cannot change the state after the loop.
            self.state = base;
            return Ok(());
        }
        if self.loop_replay > 0 || !(flow.fall || flow.cont) {
            self.state = self.merge(&base, &body_state, &base);
            return Ok(());
        }
        self.state = after_iteration(&base, &body_state);
        self.loop_replay += 1;
        let replay = (|| {
            if let Some(cond) = cond {
                self.eval_expr(cond)?;
            }
            self.check_block(body)
        })();
        self.loop_replay -= 1;
        replay?;
        let replay_state = self.state.clone();
        self.state = self.merge(&base, &body_state, &replay_state);
        Ok(())
    }

    fn assign(
        &mut self,
        name: &str,
        op: AssignOp,
        value: &Expr,
        span: Span,
    ) -> Result<(), String> {
        let target = self.lookup(name);
        if op != AssignOp::Set {
            if let Some(id) = target {
                self.check_read(id, span)?;
            }
        }
        let effect = self.eval_expr(value)?;
        let Some(id) = target else {
            if let Fx::Move(source) = effect {
                self.move_var(source, span)?;
            }
            return Ok(());
        };

        let pointer = self.is_ptr[id];
        let same = matches!(effect, Fx::Move(source) if source == id);
        if same {
            // `p = p` neither loses nor frees the allocation.
            return Ok(());
        }

        self.ensure_not_borrowed(id, "overwrite", span)?;
        let previous = self.state.kinds[id];
        if pointer && previous == Kind::Owned {
            return self.error(
                span,
                &format!(
                    "assignment to '{}' would overwrite an owned allocation; free it first",
                    name
                ),
            );
        }

        self.end_borrow(id);
        self.invalidate_borrows_to(id);
        if !pointer {
            return Ok(());
        }
        match effect {
            Fx::Move(source) => {
                self.move_var(source, span)?;
                self.state.kinds[id] = Kind::Owned;
            }
            Fx::Owned => self.state.kinds[id] = Kind::Owned,
            Fx::Borrow(targets) => {
                self.state.kinds[id] = Kind::Borrowed;
                self.register_borrow(id, &targets);
            }
            Fx::None => self.state.kinds[id] = Kind::Untracked,
        }
        Ok(())
    }

    fn read_named(&mut self, name: &str, span: Span, escape: bool) -> Result<(), String> {
        let Some(id) = self.lookup(name) else {
            return Ok(());
        };
        if escape {
            if matches!(
                self.state.kinds[id],
                Kind::Owned | Kind::Moved | Kind::Freed
            ) {
                self.state.kinds[id] = Kind::Untracked;
                self.invalidate_borrows_to(id);
            }
            return Ok(());
        }
        self.check_read(id, span)
    }

    fn var_effect(&mut self, name: &str, span: Span, escape: bool) -> Result<Fx, String> {
        let Some(id) = self.lookup(name) else {
            return Ok(Fx::None);
        };
        let kind = self.state.kinds[id];
        if escape {
            if matches!(kind, Kind::Owned | Kind::Moved | Kind::Freed) {
                self.state.kinds[id] = Kind::Untracked;
                self.invalidate_borrows_to(id);
                return Ok(Fx::None);
            }
            return Ok(if kind == Kind::Borrowed {
                Fx::Borrow(self.state.borrows[id].clone())
            } else {
                Fx::None
            });
        }
        self.check_read(id, span)?;
        Ok(match kind {
            Kind::Owned => Fx::Move(id),
            Kind::Borrowed => Fx::Borrow(self.state.borrows[id].clone()),
            Kind::Parameter => Fx::None,
            _ => Fx::None,
        })
    }

    fn eval_expr(&mut self, expr: &Expr) -> Result<Fx, String> {
        self.eval_expr_mode(expr, false)
    }

    fn eval_expr_mode(&mut self, expr: &Expr, escape: bool) -> Result<Fx, String> {
        match expr {
            Expr::Int(..)
            | Expr::Real(..)
            | Expr::Bool(..)
            | Expr::Str(..)
            | Expr::Null(..) => Ok(Fx::None),
            Expr::Interp(parts, _) => {
                for part in parts {
                    self.eval_expr_mode(part, escape)?;
                }
                Ok(Fx::None)
            }
            Expr::Var(name, span) => self.var_effect(name, *span, escape),
            Expr::Deref(inner, _) => {
                self.eval_expr_mode(inner, escape)?;
                Ok(Fx::None)
            }
            Expr::AddrOf(inner, _) => {
                self.eval_expr_mode(inner, escape)?;
                let mut targets = Vec::new();
                if let Some(id) = root_var(inner).and_then(|name| self.lookup(name)) {
                    targets.push(id);
                }
                Ok(Fx::Borrow(targets))
            }
            Expr::Cast(inner, _, _) => {
                // A cast is the explicit escape hatch: it breaks ownership
                // tracking and may read a moved/freed pointer without making
                // the compatibility reference tests uncompilable.
                self.eval_expr_mode(inner, true)
            }
            Expr::Field { base, .. } => {
                self.eval_expr_mode(base, escape)?;
                Ok(Fx::None)
            }
            Expr::IndexPost { base, index, .. } => {
                self.eval_expr_mode(base, escape)?;
                self.eval_expr_mode(index, escape)?;
                Ok(Fx::None)
            }
            Expr::RecordLit { args, .. } => {
                for arg in args {
                    self.eval_expr_mode(arg, escape)?;
                }
                Ok(Fx::None)
            }
            Expr::ArrayLit(items, _) => {
                for item in items {
                    self.eval_expr_mode(item, escape)?;
                }
                Ok(Fx::None)
            }
            Expr::ArrayRepeat(item, _, _) => {
                self.eval_expr_mode(item, escape)?;
                Ok(Fx::None)
            }
            Expr::Binary { lhs, rhs, .. } => {
                let left = self.eval_expr_mode(lhs, escape)?;
                let right = self.eval_expr_mode(rhs, escape)?;
                Ok(combine_borrows(vec![left, right]))
            }
            Expr::Unary { expr, .. } => {
                let inner = self.eval_expr_mode(expr, escape)?;
                Ok(combine_borrows(vec![inner]))
            }
            Expr::Call { name, args, span } => self.eval_call(name, args, *span, escape),
            Expr::Index { name, index, span } => {
                self.read_named(name, *span, escape)?;
                self.eval_expr_mode(index, escape)?;
                Ok(Fx::None)
            }
            Expr::Assign {
                name,
                op,
                value,
                span,
            } => {
                self.assign(name, *op, value, *span)?;
                Ok(Fx::None)
            }
            Expr::IndexAssign {
                name,
                index,
                value,
                span,
                ..
            } => {
                self.read_named(name, *span, escape)?;
                self.eval_expr_mode(index, escape)?;
                self.eval_expr_mode(value, escape)?;
                Ok(Fx::None)
            }
        }
    }

    fn eval_call(
        &mut self,
        name: &str,
        args: &[Expr],
        span: Span,
        escape: bool,
    ) -> Result<Fx, String> {
        match name {
            "malloc" | "calloc" => {
                for arg in args {
                    self.eval_expr_mode(arg, escape)?;
                }
                Ok(Fx::Owned)
            }
            "realloc" => {
                if let Some(first) = args.first() {
                    if let Expr::Var(name, _) = first {
                        if let Some(id) = self.lookup(name) {
                            if self.state.kinds[id] == Kind::Parameter {
                                self.error(
                                    span,
                                    &format!("cannot realloc borrowed parameter '{}'", name),
                                )?;
                            }
                        }
                    }
                    let effect = self.eval_expr_mode(first, escape)?;
                    if let Fx::Move(id) = effect {
                        self.realloc_from(id, span)?;
                    }
                }
                for arg in args.iter().skip(1) {
                    self.eval_expr_mode(arg, escape)?;
                }
                Ok(Fx::Owned)
            }
            "free" => {
                if let Some(first) = args.first() {
                    self.free_arg(first, span, escape)?;
                }
                for arg in args.iter().skip(1) {
                    self.eval_expr_mode(arg, escape)?;
                }
                Ok(Fx::None)
            }
            "pointer_to_integer" => {
                // An integer is an untyped raw address; like an explicit cast,
                // it deliberately steps outside the ownership model. Existing
                // security tests use this conversion to inspect freed memory.
                for arg in args {
                    self.eval_expr_mode(arg, true)?;
                }
                Ok(Fx::None)
            }
            _ => {
                for arg in args {
                    self.eval_expr_mode(arg, escape)?;
                }
                Ok(Fx::None)
            }
        }
    }

    fn free_arg(&mut self, arg: &Expr, span: Span, escape: bool) -> Result<(), String> {
        if let Expr::Var(name, _) = arg {
            let Some(id) = self.lookup(name) else {
                return Ok(());
            };
            let kind = self.state.kinds[id];
            if !escape {
                match kind {
                    Kind::Moved => return self.check_read(id, span),
                    Kind::Freed => {
                        return self.error(
                            span,
                            &format!("double free of pointer '{}'", name),
                        )
                    }
                    Kind::Parameter => {
                        return self.error(
                            span,
                            &format!("cannot free borrowed parameter '{}'", name),
                        )
                    }
                    _ => {}
                }
                self.ensure_not_borrowed(id, "free", span)?;
            }
            self.end_borrow(id);
            self.invalidate_borrows_to(id);
            if kind == Kind::Owned || kind == Kind::Borrowed {
                self.state.kinds[id] = Kind::Freed;
            } else if escape && kind == Kind::Moved {
                self.state.kinds[id] = Kind::Freed;
            }
            return Ok(());
        }
        self.eval_expr_mode(arg, escape)?;
        Ok(())
    }

    fn merge(&self, base: &State, first: &State, second: &State) -> State {
        let count = base.kinds.len();
        let mut merged = State {
            kinds: Vec::with_capacity(count),
            borrows: Vec::with_capacity(count),
        };
        for id in 0..count {
            let a = first.kinds.get(id).copied().unwrap_or(base.kinds[id]);
            let b = second.kinds.get(id).copied().unwrap_or(base.kinds[id]);
            merged.kinds.push(merge_kind(base.kinds[id], a, b));

            let mut targets = Vec::new();
            for state in [base, first, second] {
                if let Some(list) = state.borrows.get(id) {
                    for target in list {
                        if *target < count && !targets.contains(target) {
                            targets.push(*target);
                        }
                    }
                }
            }
            merged.borrows.push(targets);
        }
        merged
    }
}

/// The state a second loop iteration starts with: the state one completed
/// iteration leaves behind, restricted to bindings that existed before the
/// loop (body locals are declared fresh on every turn). Keeping `Freed`
/// exact, instead of merging with the entry state, is what makes the
/// replay report a double free rather than a generic use of a moved
/// pointer; conditional effects inside the body were already merged
/// conservatively when the body was checked.
fn after_iteration(base: &State, body: &State) -> State {
    let count = base.kinds.len();
    let mut entry = State {
        kinds: Vec::with_capacity(count),
        borrows: Vec::with_capacity(count),
    };
    for id in 0..count {
        entry
            .kinds
            .push(body.kinds.get(id).copied().unwrap_or(base.kinds[id]));
        let mut targets = Vec::new();
        if let Some(list) = body.borrows.get(id) {
            for target in list {
                if *target < count && !targets.contains(target) {
                    targets.push(*target);
                }
            }
        }
        entry.borrows.push(targets);
    }
    entry
}

/// Where control can go when a block or statement finishes: fall through to
/// what follows, `continue` to the next iteration, or `break` out of the
/// enclosing loop. `give` goes nowhere. Only used to decide whether a loop
/// body can start a second iteration.
#[derive(Clone, Copy, Default)]
struct Flow {
    fall: bool,
    cont: bool,
    brk: bool,
}

impl Flow {
    fn either(self, other: Flow) -> Flow {
        Flow {
            fall: self.fall || other.fall,
            cont: self.cont || other.cont,
            brk: self.brk || other.brk,
        }
    }
}

fn block_flow(block: &Block) -> Flow {
    let mut flow = Flow {
        fall: true,
        ..Flow::default()
    };
    for statement in &block.statements {
        if !flow.fall {
            break;
        }
        let step = stmt_flow(statement);
        flow = Flow {
            fall: step.fall,
            cont: flow.cont || step.cont,
            brk: flow.brk || step.brk,
        };
    }
    flow
}

fn stmt_flow(statement: &Stmt) -> Flow {
    match statement {
        Stmt::Break(_) => Flow {
            brk: true,
            ..Flow::default()
        },
        Stmt::Continue(_) => Flow {
            cont: true,
            ..Flow::default()
        },
        Stmt::Return { .. } => Flow::default(),
        Stmt::If {
            then_block,
            else_block,
            ..
        } => {
            let then_flow = block_flow(then_block);
            let else_flow = match else_block {
                Some(block) => block_flow(block),
                None => Flow {
                    fall: true,
                    ..Flow::default()
                },
            };
            then_flow.either(else_flow)
        }
        Stmt::Match {
            arms, else_block, ..
        } => {
            let mut flow = match else_block {
                Some(block) => block_flow(block),
                None => Flow {
                    fall: true,
                    ..Flow::default()
                },
            };
            for arm in arms {
                flow = flow.either(block_flow(&arm.body));
            }
            flow
        }
        // A `while` may not enter, or may exit by its condition; the
        // `break`/`continue` inside it target it, not the enclosing loop.
        Stmt::While { .. } => Flow {
            fall: true,
            ..Flow::default()
        },
        // A `repeat` only falls through by breaking out of it.
        Stmt::Loop { body, .. } => Flow {
            fall: block_flow(body).brk,
            ..Flow::default()
        },
        Stmt::Unsafe { body, .. } => block_flow(body),
        _ => Flow {
            fall: true,
            ..Flow::default()
        },
    }
}

fn merge_kind(base: Kind, a: Kind, b: Kind) -> Kind {
    if a == Kind::Freed && b == Kind::Freed {
        return Kind::Freed;
    }
    if matches!(a, Kind::Moved | Kind::Freed) || matches!(b, Kind::Moved | Kind::Freed) {
        return Kind::Moved;
    }
    if matches!(a, Kind::Parameter) || matches!(b, Kind::Parameter) {
        return Kind::Parameter;
    }
    if matches!(a, Kind::Owned) || matches!(b, Kind::Owned) {
        return Kind::Owned;
    }
    if matches!(a, Kind::Borrowed) || matches!(b, Kind::Borrowed) {
        return Kind::Borrowed;
    }
    if base == Kind::Other {
        return Kind::Other;
    }
    Kind::Untracked
}

fn combine_borrows(effects: Vec<Fx>) -> Fx {
    let mut targets = Vec::new();
    for effect in effects {
        if let Fx::Borrow(found) = effect {
            for target in found {
                if !targets.contains(&target) {
                    targets.push(target);
                }
            }
        }
    }
    if targets.is_empty() {
        Fx::None
    } else {
        Fx::Borrow(targets)
    }
}

/// The binding at the root of an addressable expression. `&a[i]`, `&p.x`
/// and `&*p` all borrow the variable they start from.
fn root_var(expr: &Expr) -> Option<&str> {
    match expr {
        Expr::Var(name, _) | Expr::Index { name, .. } => Some(name),
        Expr::Field { base, .. } | Expr::IndexPost { base, .. } => root_var(base),
        Expr::Deref(base, _) | Expr::Cast(base, _, _) => root_var(base),
        _ => None,
    }
}
