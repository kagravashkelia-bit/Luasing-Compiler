use crate::ast::*;
use crate::diag::{format_error, Span};
use crate::lexer::{Token, TokenKind};
use crate::stdlib::prelude;
const MAX_DEPTH: usize = 96;
const MAX_ARRAY: usize = 1024 * 1024;
/// `integer[N]` elements are 8 bytes each, so the 1 MiB frame limit allows
/// at most 131072 of them.
const MAX_INT_ARRAY: usize = (1024 * 1024) / 8;
const MAX_PARAMS: usize = 4;
/// Built-in names and standard-library helpers written in Luasing. A user
/// function cannot reuse these names.
const RESERVED_BUILTINS: &[&str] = &[
    "print",
    "println",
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
    "write",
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

pub fn parse(tokens: Vec<Token>, source: &str) -> Result<Program, String> {
    let mut p = Parser {
        tokens,
        source,
        pos: 0,
        depth: 0,
        prelude: false,
    };
    let mut program = p.program()?;
    // Function names may not be repeated, but a prelude helper is only added
    // when the user did not define it, so checking the names is enough.
    let user_names: std::collections::HashSet<String> =
        program.functions.iter().map(|f| f.name.clone()).collect();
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
            prelude: true,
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

struct Parser<'a> {
    tokens: Vec<Token>,
    source: &'a str,
    pos: usize,
    depth: usize,
    /// Parsing the compiler's own standard-library prelude: its names are
    /// not reserved.
    prelude: bool,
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
        let t = self.advance();
        match t.kind {
            TokenKind::Ident(name) => Ok((name, t.span)),
            _ => Err(self.err(
                t.span,
                &format!(
                    "expected {what}, found {} (language words are reserved)",
                    describe(&t.kind)
                ),
            )),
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
        let mut names = std::collections::HashSet::new();
        let mut const_names = std::collections::HashSet::new();
        loop {
            self.skip_newlines();
            if self.is(&TokenKind::Eof) {
                break;
            }
            if self.is(&TokenKind::Function) {
                return Err(self.err(
                    self.peek().span,
                    "the 'function' keyword was removed; use 'fn'",
                ));
            }
            if self.is(&TokenKind::Const) {
                let k = self.const_item()?;
                if !const_names.insert(k.name.clone()) {
                    return Err(self.err(
                        k.span,
                        &format!("duplicate constant '{}'", k.name),
                    ));
                }
                if names.contains(&k.name) {
                    return Err(self.err(
                        k.span,
                        &format!("'{}' is already the name of a function", k.name),
                    ));
                }
                consts.push(k);
                continue;
            }
            if !self.is(&TokenKind::Fn) {
                let t = self.peek();
                return Err(self.err(
                    t.span,
                    "only functions and 'const' declarations are allowed at the top level: write 'fn name(...)' or 'const NAME: type = literal'",
                ));
            }
            let f = self.function()?;
            if !names.insert(f.name.clone()) {
                return Err(self.err(f.span, &format!("duplicate function '{}'", f.name)));
            }
            if const_names.contains(&f.name) {
                return Err(self.err(
                    f.span,
                    &format!("'{}' is already the name of a constant", f.name),
                ));
            }
            functions.push(f);
        }
        if functions.is_empty() {
            return Err(self.err(
                Span::new(0, 0),
                "the program has no functions (missing 'fn main')",
            ));
        }
        Ok(Program { functions, consts })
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
        if ty == Type::Void {
            return Err(self.err(start, "a constant cannot have type 'nothing'"));
        }
        self.expect(TokenKind::Assign, "'=' and a literal value")?;
        let tok = self.peek().clone();
        let value = match (&ty, &tok.kind) {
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
            (Type::Str, TokenKind::Str(s)) => {
                let s = s.clone();
                self.advance();
                ConstValue::Text(s)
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
                    "a 'bytes[N]' constant is not supported; use an integer array or a text constant",
                ))
            }
            (Type::Real, _) => {
                return Err(self.err(
                    tok.span,
                    "a 'real' constant is not supported; use an integer, boolean, text or integer array constant",
                ))
            }
            _ => {
                return Err(self.err(
                    tok.span,
                    &format!(
                        "the value of a '{}' constant must be a {} literal",
                        ty.name(),
                        ty.name()
                    ),
                ))
            }
        };
        let end = self.tokens[self.pos.saturating_sub(1).min(self.tokens.len() - 1)].span;
        self.line_end("after the constant")?;
        Ok(ConstItem {
            name,
            ty,
            value,
            span: start.join(end).join(nspan),
        })
    }

    fn function(&mut self) -> Result<Function, String> {
        let start = self.expect(TokenKind::Fn, "'fn'")?.span;
        let (name, nspan) = self.take_ident("a function name")?;
        if !self.prelude && RESERVED_BUILTINS.contains(&name.as_str()) {
            return Err(self.err(nspan, &format!("'{}' is a reserved builtin name", name)));
        }
        self.expect(TokenKind::LParen, "'(' after the function name")?;
        let mut params = Vec::new();
        if !self.is(&TokenKind::RParen) {
            loop {
                let mutable = self.eat(TokenKind::Mut);
                let (pname, pspan) = self.take_ident("a parameter name")?;
                self.expect(TokenKind::Colon, "':' before the parameter type")?;
                let ty = self.ty()?;
                if ty == Type::Void {
                    return Err(self.err(pspan, "a parameter cannot have type 'nothing'"));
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
                        "at most 4 parameters per function (Luasing x86-64 ABI)",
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
        let body = self.block_until(&[TokenKind::End])?;
        let end = self
            .expect(TokenKind::End, "'end' to close the function")?
            .span;
        Ok(Function {
            name,
            params,
            ret,
            body,
            span: start.join(end),
            from_prelude: self.prelude,
        })
    }

    fn ty(&mut self) -> Result<Type, String> {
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
            let inner = self.ty()?;
            self.expect(TokenKind::RBracket, "']' after the pointer element type")?;
            if inner == Type::Void {
                return Err(self.err(
                    self.peek().span,
                    "a pointer cannot point to 'nothing'",
                ));
            }
            if inner.is_array() {
                return Err(self.err(
                    self.peek().span,
                    "a pointer cannot point to a whole array; use 'pointer' for raw bytes or 'pointer[integer]'",
                ));
            }
            return Ok(Type::Ptr(Box::new(inner)));
        }
        if self.eat(TokenKind::Bytes) {
            if !self.eat(TokenKind::LBracket) {
                return Err(self.err(
                    self.peek().span,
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
        let t = self.peek();
        Err(self.err(
            t.span,
            "expected a type: 'integer' (or 'int'), 'real' (or 'float'/'double'), 'boolean', 'text', 'bytes[N]', 'integer[N]', 'pointer[T]' or 'nothing'",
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
        if self.is(&TokenKind::Variable) {
            return Err(self.err(start, "the 'variable' keyword was removed; use 'var'"));
        }
        if self.is(&TokenKind::Returns) {
            return Err(self.err(start, "the 'returns' keyword was removed; use 'return' for a return statement or '->' for the return type"));
        }
        if self.is(&TokenKind::Otherwise) {
            return Err(self.err(start, "the 'otherwise' keyword was removed; use 'else'"));
        }
        if self.is(&TokenKind::Repeat) {
            return Err(self.err(start, "the 'repeat' keyword was removed; use 'loop'"));
        }
        if self.is(&TokenKind::As) {
            return Err(self.err(start, "the 'as' keyword was removed; use ':' before a type"));
        }
        if self.is(&TokenKind::Of) || self.is(&TokenKind::All) {
            return Err(self.err(
                start,
                "the old 'of'/'all' syntax was removed; use 'bytes[N]' and 'zero'",
            ));
        }

        // The only declaration form is `type name = value`, optionally
        // preceded by `const`: `integer x = 0`, `bytes[16] b = zero`.
        // `var`, `let` and `name: type` are rejected with a hint.
        if self.is(&TokenKind::Var) {
            return Err(self.err(
                start,
                "the 'var' keyword was removed; write the type first, for example 'integer x = 0'",
            ));
        }
        let declare = self.is(&TokenKind::Const)
            || matches!(
                self.peek().kind,
                TokenKind::Integer
                    | TokenKind::Real
                    | TokenKind::Boolean
                    | TokenKind::Text
                    | TokenKind::Bytes
                    | TokenKind::Pointer
            );
        if declare {
            let mutable = !self.is(&TokenKind::Const);
            if !mutable {
                self.advance();
            }
            let ty = self.ty()?;
            let (name, _nspan) = self.take_ident("a variable name")?;
            if ty == Type::Void {
                return Err(self.err(start, "a variable cannot have type 'nothing'"));
            }
            self.expect(
                TokenKind::Assign,
                "'=' and an initial value (variables are always initialized)",
            )?;
            let value = if self.is(&TokenKind::Zero) {
                let zero_span = self.peek().span;
                self.advance();
                let n = match &ty {
                    Type::Array(n) | Type::IntArray(n) => *n,
                    _ => {
                        return Err(self.err(
                            start,
                            "'zero' needs an explicit array type: 'bytes[N] b = zero' or 'integer[N] a = zero'",
                        ))
                    }
                };
                Expr::ArrayRepeat(Box::new(Expr::Int(0, zero_span)), n, start.join(zero_span))
            } else {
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
            self.line_end("after 'loop'")?;
            let body = self.block_until(&[TokenKind::End])?;
            let end = self.expect(TokenKind::End, "'end' to close the loop")?.span;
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
            self.line_end("after 'return'")?;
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
            }
            let target = match expr {
                Expr::Var(name, _) => Target::Var(name),
                Expr::Index { name, index, .. } => Target::Index(name, *index),
                Expr::Deref(inner, _) => Target::Deref(*inner),
                other => {
                    return Err(self.err(
                        other.span(),
                        "only a variable, an array/pointer element or '*pointer' can be on the left of '='",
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
        self.enter(start)?;
        let mut branches: Vec<(Expr, Block)> = Vec::new();
        let cond = self.expr()?;
        self.line_end("after the 'if' condition")?;
        let body = self.block_until(&[TokenKind::Else, TokenKind::End])?;
        branches.push((cond, body));
        let mut else_block = None;
        while self.is(&TokenKind::Else) {
            self.advance();
            if self.eat(TokenKind::If) {
                let cond = self.expr()?;
                self.line_end("after the 'else if' condition")?;
                let body = self.block_until(&[TokenKind::Else, TokenKind::End])?;
                branches.push((cond, body));
            } else {
                self.line_end("after 'else'")?;
                else_block = Some(self.block_until(&[TokenKind::End])?);
                break;
            }
        }
        self.expect(TokenKind::End, "'end' to close the 'if'")?;
        self.leave();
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
            _ => Err(self.err(start, "internal error while building 'if'")),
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
                    let neg = self.eat(TokenKind::Minus);
                    let tok = self.advance();
                    let v = match tok.kind {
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
                                "expected an integer literal after 'case'",
                            ))
                        }
                    };
                    let v = if neg && v != i64::MIN {
                        match v.checked_neg() {
                            Some(n) => n,
                            None => {
                                return Err(self.err(
                                    tok.span,
                                    "this integer literal does not fit in 64 bits",
                                ))
                            }
                        }
                    } else {
                        v
                    };
                    if !seen.insert(v) {
                        return Err(self.err(
                            tok.span,
                            &format!("'{v}' is already handled by another 'case'"),
                        ));
                    }
                    values.push(v);
                    if !self.eat(TokenKind::Comma) {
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
                self.line_end("after 'else'")?;
                let body = self.block_until(&[
                    TokenKind::Case,
                    TokenKind::Else,
                    TokenKind::End,
                ])?;
                if !self.is(&TokenKind::End) {
                    return Err(self
                        .err(self.peek().span, "'else' must be the last arm in a 'match'"));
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
                &format!("expected 'case', 'else' or 'end' in a 'match', found {found}"),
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
        for part in parts {
            match part {
                TemplatePart::Text(t) => out.push(Expr::Str(t, span)),
                TemplatePart::Expr {
                    source,
                    span: espan,
                } => {
                    let mut tokens = crate::lexer::lex(&source)?;
                    for t in &mut tokens {
                        t.span = Span::new(t.span.start + espan.start, t.span.end + espan.start);
                    }
                    let mut sub = Parser {
                        tokens,
                        source: self.source,
                        pos: 0,
                        depth: self.depth,
                        prelude: self.prelude,
                    };
                    let e = sub.expr()?;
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
            Ok(Expr::Str(String::new(), span))
        } else {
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
        while self.eat(TokenKind::OrOr) {
            let rhs = self.and_expr()?;
            let span = lhs.span().join(rhs.span());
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
        while self.eat(TokenKind::AndAnd) {
            let rhs = self.bitor_expr()?;
            let span = lhs.span().join(rhs.span());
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
        while self.eat(TokenKind::Pipe) {
            let rhs = self.bitxor_expr()?;
            let span = lhs.span().join(rhs.span());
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
        while self.eat(TokenKind::Caret) {
            let rhs = self.bitand_expr()?;
            let span = lhs.span().join(rhs.span());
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
        while self.eat(TokenKind::Amp) {
            let rhs = self.equality_expr()?;
            let span = lhs.span().join(rhs.span());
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
        if self.eat(TokenKind::EqEq) {
            let rhs = self.comparison_expr()?;
            if self.is_comparison(&self.peek().kind) {
                return Err(self.err(
                    self.peek().span,
                    "do not chain comparisons; combine conditions with '&&'",
                ));
            }
            let span = lhs.span().join(rhs.span());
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
            let span = lhs.span().join(rhs.span());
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
        let span = lhs.span().join(rhs.span());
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
        loop {
            let op = if self.eat(TokenKind::Shl) {
                BinOp::Shl
            } else if self.eat(TokenKind::Shr) {
                BinOp::Shr
            } else {
                break;
            };
            let rhs = self.add_expr()?;
            let span = lhs.span().join(rhs.span());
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
        loop {
            let op = if self.eat(TokenKind::Plus) {
                BinOp::Add
            } else if self.eat(TokenKind::Minus) {
                BinOp::Sub
            } else {
                break;
            };
            let rhs = self.mul_expr()?;
            let span = lhs.span().join(rhs.span());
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
        let mut lhs = self.unary()?;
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
            let rhs = self.unary()?;
            let span = lhs.span().join(rhs.span());
            lhs = Expr::Binary {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
                span,
            };
        }
        Ok(lhs)
    }

    fn unary(&mut self) -> Result<Expr, String> {
        let start = self.peek().span;
        self.enter(start)?;
        if self.eat(TokenKind::Minus) {
            // `-9223372036854775808` is the one negative literal that does
            // not fit as a positive `i64`: consume it directly as INT64_MIN.
            if self.is(&TokenKind::IntMin) {
                let tok = self.advance();
                let span = start.join(tok.span);
                self.leave();
                return Ok(Expr::Int(i64::MIN, span));
            }
            let e = self.unary()?;
            let span = start.join(e.span());
            self.leave();
            return Ok(Expr::Unary {
                op: UnOp::Neg,
                expr: Box::new(e),
                span,
            });
        }
        if self.eat(TokenKind::Not) {
            let e = self.unary()?;
            let span = start.join(e.span());
            self.leave();
            return Ok(Expr::Unary {
                op: UnOp::Not,
                expr: Box::new(e),
                span,
            });
        }
        if self.eat(TokenKind::NotWord) {
            self.leave();
            return Err(self.err(start, "the 'not' keyword was removed; use '!'"));
        }
        if self.eat(TokenKind::Star) {
            // Dereference: `*p`.
            let e = self.unary()?;
            let span = start.join(e.span());
            self.leave();
            return Ok(Expr::Deref(Box::new(e), span));
        }
        if self.eat(TokenKind::Amp) {
            // Address of: `&x`, `&a[i]`, `&*p`.
            let e = self.unary()?;
            let span = start.join(e.span());
            self.leave();
            return Ok(Expr::AddrOf(Box::new(e), span));
        }
        let e = self.primary()?;
        self.leave();
        Ok(e)
    }

    fn primary(&mut self) -> Result<Expr, String> {
        let tok = self.advance();
        match tok.kind {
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
                    let mut args = Vec::new();
                    if !self.is(&TokenKind::RParen) {
                        loop {
                            args.push(self.expr()?);
                            if args.len() > MAX_PARAMS {
                                return Err(self.err(tok.span, "at most 4 arguments per call"));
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
                    Ok(Expr::Call {
                        name,
                        args,
                        span: tok.span.join(end),
                    })
                } else if self.eat(TokenKind::LBracket) {
                    let index = self.expr()?;
                    let end = self.expect(TokenKind::RBracket, "']'")?.span;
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
                if self.is(&TokenKind::RBracket) {
                    return Err(self.err(tok.span, "an array literal cannot be empty"));
                }
                loop {
                    items.push(self.expr()?);
                    if !self.eat(TokenKind::Comma) {
                        break;
                    }
                }
                let end = self.expect(TokenKind::RBracket, "']'")?.span;
                Ok(Expr::ArrayLit(items, tok.span.join(end)))
            }
            TokenKind::Null => Ok(Expr::Null(tok.span)),
            TokenKind::Sizeof => {
                self.expect(TokenKind::LParen, "'(' after 'sizeof'")?;
                let t = self.ty()?;
                let end = self.expect(TokenKind::RParen, "')' after the sizeof type")?.span;
                match t.byte_size() {
                    Some(n) => Ok(Expr::Int(n as i64, tok.span.join(end))),
                    None => Err(self.err(tok.span, "'sizeof' cannot measure 'nothing'")),
                }
            }
            TokenKind::Zero => Err(self.err(
                tok.span,
                "'zero' is only valid as an array initializer: 'bytes[N] b = zero'",
            )),
            other => {
                let found = describe(&other);
                let hint = match other {
                    TokenKind::And | TokenKind::Or => {
                        " the 'and'/'or' keywords were removed; use '&&'/'||'"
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
                    TokenKind::Variable => " the 'variable' keyword was removed; use 'var'",
                    TokenKind::Function => " the 'function' keyword was removed; use 'fn'",
                    TokenKind::Returns => {
                        " the 'returns' keyword was removed; use 'return' or '->'"
                    }
                    TokenKind::Repeat => " the 'repeat' keyword was removed; use 'loop'",
                    TokenKind::Otherwise => " the 'otherwise' keyword was removed; use 'else'",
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
    match kind {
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
        TokenKind::Variable => "'variable'".into(),
        TokenKind::Var => "'var'".into(),
        TokenKind::Const => "'const'".into(),
        TokenKind::As => "'as'".into(),
        TokenKind::Mut => "'mut'".into(),
        TokenKind::If => "'if'".into(),
        TokenKind::Otherwise => "'otherwise'".into(),
        TokenKind::Else => "'else'".into(),
        TokenKind::While => "'while'".into(),
        TokenKind::Repeat => "'repeat'".into(),
        TokenKind::Loop => "'loop'".into(),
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
        TokenKind::Eof => "end of file".into(),
    }
}
