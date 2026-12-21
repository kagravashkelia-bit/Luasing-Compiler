use crate::ast::*;
use crate::diag::{format_error, Span};
use crate::lexer::{Token, TokenKind};
const MAX_DEPTH: usize = 96;
const MAX_ARRAY: usize = 1024 * 1024;
/// `integer[N]` elements are 8 bytes each, so the 1 MiB frame limit allows
/// at most 131072 of them.
const MAX_INT_ARRAY: usize = (1024 * 1024) / 8;
const MAX_PARAMS: usize = 4;
const RESERVED_BUILTINS: &[&str] = &[
    "print", "println", "eprint", "eprintln", "len", "str_eq", "to_text", "argc", "arg",
    "exit", "read_line", "read_password", "read_file", "write_file", "file_exists",
    "create_vault", "enter_vault", "sleep", "abs", "min", "max", "write", "write_line",
    "write_error", "length", "texts_equal", "bytes_to_text", "argument_count", "argument",
    "absolute", "minimum", "maximum",
    "trim", "trim_start", "trim_end", "chomp", "replace", "upper", "lower",
    "split", "split_lines", "slice", "read_text", "write_text_file",
    "append_text", "parse_int", "split_into", "len_bytes", "str_cmp",
    "to_hex", "to_bin",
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
    let user_names: std::collections::HashSet<String> = program
        .functions
        .iter()
        .map(|f| f.name.clone())
        .collect();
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

/// Standard-library helpers written in Luasing itself. A helper is only
/// added when the program does not define a function with its name, so an
/// existing program that never calls them compiles to the same code as
/// before.
fn prelude() -> Option<&'static str> {
    Some(PRELUDE)
}
const PRELUDE: &str = r#"
fn trim(s: text) -> text
    return trim_end(trim_start(s))
end

fn trim_start(s: text) -> text
integer n = len(s)
integer i = 0
    loop
        if i >= n
            break
        end
integer c = s[i]
        if c == 32 || c == 9 || c == 10 || c == 13
            i = i + 1
        else
            break
        end
    end
    return substr(s, i, n - i)
end

fn trim_end(s: text) -> text
integer n = len(s)
    loop
        if n <= 0
            break
        end
integer c = s[n - 1]
        if c == 32 || c == 9 || c == 10 || c == 13
            n = n - 1
        else
            break
        end
    end
    return substr(s, 0, n)
end

fn chomp(s: text) -> text
integer n = len(s)
    if n > 0 && s[n - 1] == 10
        n = n - 1
        if n > 0 && s[n - 1] == 13
            n = n - 1
        end
    end
    return substr(s, 0, n)
end

fn replace(s: text, old: text, new: text) -> text
text out = ""
integer n = len(s)
integer m = len(old)
integer i = 0
    if m == 0
        return s
    end
    while i < n
        if i + m <= n && substr(s, i, m) == old
            out = out + new
            i = i + m
        else
            out = out + substr(s, i, 1)
            i = i + 1
        end
    end
    return out
end

fn upper(s: text) -> text
text out = ""
integer n = len(s)
integer i = 0
    while i < n
integer c = s[i]
        if c >= 97 && c <= 122
            c = c - 32
        end
        out = out + to_char(c)
        i = i + 1
    end
    return out
end

fn lower(s: text) -> text
text out = ""
integer n = len(s)
integer i = 0
    while i < n
integer c = s[i]
        if c >= 65 && c <= 90
            c = c + 32
        end
        out = out + to_char(c)
        i = i + 1
    end
    return out
end

fn to_char(c: integer) -> text
bytes[8] b = zero
    b[0] = c
    b[1] = 0
    return to_text(b)
end
"#;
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
            Err(self.err(
                self.peek().span,
                &format!("expected {what}, found {found}"),
            ))
        }
    }

    fn err(&self, span: Span, message: &str) -> String {
        format_error(self.source, span, message)
    }

    fn enter(&mut self, span: Span) -> Result<(), String> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(self.err(
                span,
                "nesting too deep (compiler limit: 96)",
            ));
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
        let mut names = std::collections::HashSet::new();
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
            if !self.is(&TokenKind::Fn) {
                let t = self.peek();
                return Err(self.err(
                    t.span,
                    "only functions are allowed at the top level: write 'fn name(...)'",
                ));
            }
            let f = self.function()?;
            if !names.insert(f.name.clone()) {
                return Err(self.err(f.span, &format!("duplicate function '{}'", f.name)));
            }
            functions.push(f);
        }
        if functions.is_empty() {
            return Err(self.err(
                Span::new(0, 0),
                "the program has no functions (missing 'fn main')",
            ));
        }
        Ok(Program { functions })
    }

    fn function(&mut self) -> Result<Function, String> {
        let start = self.expect(TokenKind::Fn, "'fn'")?.span;
        let (name, nspan) = self.take_ident("a function name")?;
        if !self.prelude && RESERVED_BUILTINS.contains(&name.as_str()) {
            return Err(self.err(
                nspan,
                &format!("'{}' is a reserved builtin name", name),
            ));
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
                if mutable && !ty.is_array() {
                    return Err(self.err(
                        pspan,
                        "'mut' only makes sense on 'bytes[N]' or 'integer[N]' parameters",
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
        let end = self.expect(TokenKind::End, "'end' to close the function")?.span;
        Ok(Function {
            name,
            params,
            ret,
            body,
            span: start.join(end),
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
                        return Err(self.err(
                            count_tok.span,
                            "the array size must be greater than zero",
                        ))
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
                    return Err(self.err(
                        count_tok.span,
                        "the array size must be greater than zero",
                    ))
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
                return Err(self.err(
                    count_tok.span,
                    "array too large (maximum 1 MiB of bytes)",
                ));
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
            "expected a type: 'integer' (or 'int'), 'real' (or 'float'/'double'), 'boolean', 'text', 'bytes[N]', 'integer[N]' or 'nothing'",
        ))
    }

    fn block_until(&mut self, stops: &[TokenKind]) -> Result<Block, String> {
        let start = self.peek().span;
        self.enter(start)?;
        let mut statements = Vec::new();
        loop {
            self.skip_newlines();
            if self.is(&TokenKind::Eof) {
                return Err(self.err(
                    self.peek().span,
                    "missing an 'end' to close this block",
                ));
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
        if self.is(&TokenKind::Constant) {
            return Err(self.err(start, "the 'constant' keyword was removed; use 'const'"));
        }
        if self.is(&TokenKind::Mutable) {
            return Err(self.err(start, "the 'mutable' keyword was removed; use 'mut' only on array parameters"));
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
                Expr::ArrayRepeat(
                    Box::new(Expr::Int(0, zero_span)),
                    n,
                    start.join(zero_span),
                )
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
            let end = self.expect(TokenKind::End, "'end' to close the 'while'")?.span;
            return Ok(Stmt::While {
                cond,
                body,
                span: start.join(end),
            });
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
            let (name, index) = match expr {
                Expr::Var(name, _) => (name, None),
                Expr::Index { name, index, .. } => (name, Some(*index)),
                other => {
                    return Err(self.err(
                        other.span(),
                        "only a variable or an array element can be on the left of '='",
                    ));
                }
            };
            let value = self.expr()?;
            let span = start.join(value.span());
            self.line_end("after the assignment")?;
            return Ok(match index {
                Some(index) => Stmt::IndexAssign {
                    name,
                    index,
                    op,
                    value,
                    span,
                },
                None => Stmt::Assign {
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
                TemplatePart::Expr { source, span: espan } => {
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
        match out.len() {
            0 => Ok(Expr::Str(String::new(), span)),
            1 => Ok(out.remove(0)),
            _ => {
                let mut it = out.into_iter();
                let mut acc = it.next().unwrap();
                for e in it {
                    let s = acc.span().join(e.span());
                    acc = Expr::Binary {
                        op: BinOp::Add,
                        lhs: Box::new(acc),
                        rhs: Box::new(e),
                        span: s,
                    };
                }
                Ok(acc)
            }
        }
    }

    fn starts_expr(&self) -> bool {
        matches!(
            self.peek().kind,
            TokenKind::Int(_)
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
        let e = self.primary()?;
        self.leave();
        Ok(e)
    }

    fn primary(&mut self) -> Result<Expr, String> {
        let tok = self.advance();
        match tok.kind {
            TokenKind::Int(v) => Ok(Expr::Int(v, tok.span)),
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
                    TokenKind::Mutable => {
                        " the 'mutable' keyword was removed; use 'mut' only on array parameters"
                    }
                    TokenKind::Variable => " the 'variable' keyword was removed; use 'var'",
                    TokenKind::Constant => " the 'constant' keyword was removed; use 'const'",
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

fn describe(kind: &TokenKind) -> String {
    match kind {
        TokenKind::Ident(name) => format!("'{name}'"),
        TokenKind::Int(_) => "a number".into(),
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
        TokenKind::Constant => "'constant'".into(),
        TokenKind::Const => "'const'".into(),
        TokenKind::As => "'as'".into(),
        TokenKind::Mutable => "'mutable'".into(),
        TokenKind::Mut => "'mut'".into(),
        TokenKind::If => "'if'".into(),
        TokenKind::Otherwise => "'otherwise'".into(),
        TokenKind::Else => "'else'".into(),
        TokenKind::While => "'while'".into(),
        TokenKind::Repeat => "'repeat'".into(),
        TokenKind::Loop => "'loop'".into(),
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
