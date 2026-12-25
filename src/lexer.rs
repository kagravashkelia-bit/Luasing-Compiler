use crate::diag::Span;

/// One piece of a `"""..."""` literal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TemplatePart {
    /// Literal text, already unescaped.
    Text(String),
    /// The source between `{` and `}`, trimmed, with the offset of its first
    /// character in the original file (used for diagnostics).
    Expr { source: String, span: Span },
}

#[derive(Clone, Debug, PartialEq)]
pub enum TokenKind {
    Ident(String),
    Int(i64),
    /// The decimal literal `9223372036854775808`: only valid right after a
    /// unary `-`, where it becomes `INT64_MIN`. Anywhere else it is rejected
    /// as out of range.
    IntMin,
    /// A real (f64) literal.
    RealLit(f64),
    Str(String),
    /// A `"""..."""` literal: the parts are literal text, and each
    /// `{ expression }` is parsed as source when the compiler expands it.
    StrTemplate(Vec<TemplatePart>),
    /// A word that is reserved but not a current keyword: old keyword
    /// spellings (`let`, `if`, ...), foreign type names (`bool`, `i64`, ...)
    /// and dead tokens. The parser decides between a type hint (in type
    /// position), an old-keyword hint (in statement position) and a plain
    /// "reserved word" error (in name position).
    Reserved(&'static str),
    Function,
    Make,
    Record,
    Union,
    Enum,
    Alias,
    Foreign,
    Export,
    Packed,
    Heap,
    Fn,
    Returns,
    Return,
    End,
    Variable,
    Var,
    Const,
    As,
    Mut,
    If,
    Otherwise,
    Else,
    While,
    Repeat,
    Loop,
    Unsafe,
    For,
    In,
    Match,
    Case,
    Dot,
    DotDot,
    Break,
    Continue,
    Not,
    NotWord,
    True,
    False,
    Is,
    Equal,
    Less,
    Greater,
    Than,
    Of,
    All,
    Zero,
    Integer,
    Real,
    Boolean,
    Text,
    Bytes,
    Pointer,
    Null,
    Sizeof,
    Nothing,
    And,
    Or,
    AndAnd,
    OrOr,
    LParen,
    RParen,
    LBracket,
    RBracket,
    Comma,
    Assign,
    AssignAdd,
    AssignSub,
    AssignMul,
    AssignDiv,
    AssignRem,
    AssignBitAnd,
    AssignBitOr,
    AssignBitXor,
    AssignShl,
    AssignShr,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Amp,
    Pipe,
    Caret,
    Shl,
    Shr,
    Lt,
    Gt,
    EqEq,
    NotEq,
    LtEq,
    GtEq,
    Arrow,
    Colon,
    Newline,
    Eof,
}

#[derive(Clone, Debug)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
}

/// Canonical spelling of a keyword token (the spelling the language uses).
pub fn canonical_keyword_name(kind: &TokenKind) -> Option<&'static str> {
    Some(match kind {
        TokenKind::Function | TokenKind::Fn => "task",
        TokenKind::Returns | TokenKind::Return => "give",
        TokenKind::Variable | TokenKind::Var | TokenKind::Make => "make",
        TokenKind::If => "when",
        TokenKind::Else | TokenKind::Otherwise => "otherwise",
        TokenKind::Loop | TokenKind::Repeat => "repeat",
        TokenKind::Unsafe => "unsafe",
        TokenKind::While => "while",
        TokenKind::For => "for",
        TokenKind::In => "in",
        TokenKind::Match => "match",
        TokenKind::Case => "case",
        TokenKind::Break => "break",
        TokenKind::Continue => "continue",
        TokenKind::Record => "record",
        TokenKind::Union => "union",
        TokenKind::Enum => "enum",
        TokenKind::Alias => "alias",
        TokenKind::Foreign => "foreign",
        TokenKind::Packed => "packed",
        TokenKind::Heap => "heap",
        TokenKind::Export => "export",
        TokenKind::End => "end",
        TokenKind::Const => "const",
        TokenKind::As => "as",
        TokenKind::Mut => "mut",
        TokenKind::Not => "!",
        TokenKind::NotWord => "not",
        TokenKind::True => "true",
        TokenKind::False => "false",
        TokenKind::Zero => "zero",
        TokenKind::Integer => "integer",
        TokenKind::Real => "real",
        TokenKind::Boolean => "boolean",
        TokenKind::Text => "text",
        TokenKind::Bytes => "bytes",
        TokenKind::Pointer => "pointer",
        TokenKind::Null => "null",
        TokenKind::Sizeof => "sizeof",
        TokenKind::Nothing => "nothing",
        TokenKind::And => "and",
        TokenKind::Or => "or",
        TokenKind::AndAnd => "&&",
        TokenKind::OrOr => "||",
        _ => return None,
    })
}

/// Replacement hint for removed keywords (old English or Spanish names).
/// Every hint names the current Luasing syntax directly.
/// Words that cannot be used as identifiers: old keyword spellings, type
/// names from other languages and the removed Spanish keywords.
pub fn reserved_word(word: &str) -> Option<&'static str> {
    Some(match word {
        "let" => "let",
        "var" => "var",
        "variable" => "variable",
        "function" => "function",
        "fn" => "fn",
        "funcion" => "funcion",
        "return" => "return",
        "returns" => "returns",
        "devuelve" => "devuelve",
        "devolver" => "devolver",
        "if" => "if",
        "si" => "si",
        "else" => "else",
        "sino" => "sino",
        "loop" => "loop",
        "repetir" => "repetir",
        "usize" => "usize",
        "bool" => "bool",
        "str" => "str",
        "void" => "void",
        "fin" => "fin",
        "constante" => "constante",
        "como" => "como",
        "mientras" => "mientras",
        "salir" => "salir",
        "continuar" => "continuar",
        "verdadero" => "verdadero",
        "falso" => "falso",
        "es" => "es",
        "menor" => "menor",
        "mayor" => "mayor",
        "todos" => "todos",
        "entero" => "entero",
        "booleano" => "booleano",
        "texto" => "texto",
        "nada" => "nada",
        _ => return None,
    })
}

pub fn old_keyword_hint(word: &str) -> Option<&'static str> {
    Some(match word {
        "let" | "var" | "variable" => "use 'make' to declare a variable",
        "function" | "fn" | "funcion" => "use 'task' for functions",
        "return" | "returns" | "devuelve" | "devolver" => "use 'give'",
        "if" | "si" => "use 'when'",
        "else" | "sino" => "use 'otherwise'",
        "loop" | "repetir" => "use 'repeat'",
        _ => return None,
    })
}

pub fn lex(source: &str) -> Result<Vec<Token>, String> {
    lex_impl(source, source, 0)
}

/// Lex a fragment that starts at byte `base` inside `full_source`; token
/// spans and diagnostic spans are reported against the full file.
pub fn lex_fragment(
    fragment: &str,
    full_source: &str,
    base: usize,
) -> Result<Vec<Token>, String> {
    lex_impl(fragment, full_source, base)
}

fn lex_impl(source: &str, full_source: &str, base: usize) -> Result<Vec<Token>, String> {
    let format_error = |_src: &str, span: Span, message: &str| {
        crate::diag::format_error(
            full_source,
            Span::new(span.start + base, span.end + base),
            message,
        )
    };
    let keyword_hint = |_src: &str, start: usize, end: usize, message: &str| {
        format_error(_src, Span::new(start, end), message)
    };
    let bytes = source.as_bytes();
    if let Some(pos) = bytes.iter().position(|&b| b == 0) {
        return Err(format_error(
            source,
            Span::new(pos, pos + 1),
            "NUL bytes cannot appear in source text; use 'bytes[N]' for binary data",
        ));
    }
    let mut i = if source.len() >= 3 && bytes[0] == 0xEF && bytes[1] == 0xBB && bytes[2] == 0xBF {
        3
    } else {
        0
    };
    let mut tokens = Vec::new();
        while i < bytes.len() {
        let ch = source[i..].chars().next().unwrap();
        if ch == '\n' {
            tokens.push(Token {
                kind: TokenKind::Newline,
                span: Span::new(i, i + 1),
            });
            i += 1;
            continue;
        }
        if ch.is_whitespace() {
            i += ch.len_utf8();
            continue;
        }
        if ch == '#' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if ch == '/' && (bytes.get(i + 1) == Some(&b'/') || bytes.get(i + 1) == Some(&b'*')) {
            return Err(format_error(
                source,
                Span::new(i, i + 2),
                "use '#' for comments",
            ));
        }
        if ch.is_ascii_alphabetic() || ch == '_' {
            let start = i;
            i += 1;
            while i < bytes.len() {
                let c = source[i..].chars().next().unwrap();
                if c.is_ascii_alphanumeric() || c == '_' {
                    i += 1;
                } else {
                    break;
                }
            }
            let text = &source[start..i];
            if let Some(word) = reserved_word(text) {
                tokens.push(Token {
                    kind: TokenKind::Reserved(word),
                    span: Span::new(start, i),
                });
                continue;
            }
            let kind = match text {
                "task" => TokenKind::Fn,
                "record" => TokenKind::Record,
                "union" => TokenKind::Union,
                "enum" => TokenKind::Enum,
                "alias" => TokenKind::Alias,
                "make" => TokenKind::Make,
                "foreign" => TokenKind::Foreign,
                "packed" => TokenKind::Packed,
                "heap" => TokenKind::Heap,
                "export" => TokenKind::Export,
                "give" => TokenKind::Return,
                "end" => TokenKind::End,
                "const" => TokenKind::Const,
                "as" => TokenKind::As,
                "mut" => TokenKind::Mut,
                "when" => TokenKind::If,
                "otherwise" => TokenKind::Else,
                "while" => TokenKind::While,
                "repeat" => TokenKind::Loop,
                "unsafe" => TokenKind::Unsafe,
                "for" => TokenKind::For,
                "in" => TokenKind::In,
                "match" => TokenKind::Match,
                "case" => TokenKind::Case,
                "break" => TokenKind::Break,
                "continue" => TokenKind::Continue,
                "not" => TokenKind::NotWord,
                "true" => TokenKind::True,
                "false" => TokenKind::False,
                "is" => TokenKind::Is,
                "equal" => TokenKind::Equal,
                "less" => TokenKind::Less,
                "greater" => TokenKind::Greater,
                "than" => TokenKind::Than,
                "of" => TokenKind::Of,
                "all" => TokenKind::All,
                "zero" => TokenKind::Zero,
                // `int` is a short alias for `integer`.
                "integer" | "int" => TokenKind::Integer,
                // The language has one 64-bit floating-point type. Both
                // `float` and `double` are accepted as aliases for `real`;
                // neither is 32-bit.
                "real" | "float" | "double" => TokenKind::Real,
                "boolean" => TokenKind::Boolean,
                "text" => TokenKind::Text,
                "bytes" => TokenKind::Bytes,
                "pointer" => TokenKind::Pointer,
                "null" => TokenKind::Null,
                "sizeof" => TokenKind::Sizeof,
                "nothing" => TokenKind::Nothing,
                "and" => TokenKind::And,
                "or" => TokenKind::Or,

                "usize" => {
                    return Err(keyword_hint(
                        source,
                        start,
                        i,
                        "use 'integer' or 'u64' as the type name",
                    ))
                }
                "bool" => {
                    return Err(keyword_hint(
                        source,
                        start,
                        i,
                        "use 'boolean' as the type name",
                    ))
                }
                "str" => {
                    return Err(keyword_hint(
                        source,
                        start,
                        i,
                        "use 'text' as the type name",
                    ))
                }
                "void" => {
                    return Err(keyword_hint(
                        source,
                        start,
                        i,
                        "use 'nothing' as the return type",
                    ))
                }

                "fin" => return Err(keyword_hint(source, start, i, "use 'end'")),
                "constante" => return Err(keyword_hint(source, start, i, "use 'const'")),
                "como" => return Err(keyword_hint(source, start, i, "use ':' to declare a type")),
                "mientras" => return Err(keyword_hint(source, start, i, "use 'while'")),
                "salir" => return Err(keyword_hint(source, start, i, "use 'break'")),
                "continuar" => return Err(keyword_hint(source, start, i, "use 'continue'")),
                "verdadero" => return Err(keyword_hint(source, start, i, "use 'true'")),
                "falso" => return Err(keyword_hint(source, start, i, "use 'false'")),
                "es" => return Err(keyword_hint(source, start, i, "use '==' to compare")),
                "menor" => return Err(keyword_hint(source, start, i, "use '<'")),
                "mayor" => return Err(keyword_hint(source, start, i, "use '>'")),
                "todos" => {
                    return Err(keyword_hint(
                        source,
                        start,
                        i,
                        "use 'zero' to fill an array",
                    ))
                }
                "entero" => return Err(keyword_hint(source, start, i, "use 'integer'")),
                "booleano" => return Err(keyword_hint(source, start, i, "use 'boolean'")),
                "texto" => return Err(keyword_hint(source, start, i, "use 'text'")),
                "nada" => return Err(keyword_hint(source, start, i, "use 'nothing'")),
                _ => TokenKind::Ident(text.to_string()),
            };
            tokens.push(Token {
                kind,
                span: Span::new(start, i),
            });
            continue;
        }
        if ch.is_ascii_digit() {
            let start = i;
            let mut radix = 10u32;
            if ch == '0' && (bytes.get(i + 1) == Some(&b'x') || bytes.get(i + 1) == Some(&b'X')) {
                radix = 16;
                i += 2;
            } else if ch == '0'
                && (bytes.get(i + 1) == Some(&b'b') || bytes.get(i + 1) == Some(&b'B'))
            {
                radix = 2;
                i += 2;
            }
            let digits_start = i;
            let mut any = false;
            let digit_ok = |b: u8, radix: u32| -> bool {
                let d = match b {
                    b'0'..=b'9' => (b - b'0') as u32,
                    b'a'..=b'f' => (b - b'a' + 10) as u32,
                    b'A'..=b'F' => (b - b'A' + 10) as u32,
                    _ => return false,
                };
                d < radix
            };
            while i < bytes.len() {
                let b = bytes[i];
                if b == b'_' {
                    let prev_ok = i > digits_start && digit_ok(bytes[i - 1], radix);
                    let next_ok = bytes
                        .get(i + 1)
                        .map(|&n| digit_ok(n, radix))
                        .unwrap_or(false);
                    if !prev_ok || !next_ok {
                        return Err(format_error(
                            source,
                            Span::new(i, i + 1),
                            "underscores in numeric literals must be between two digits",
                        ));
                    }
                    i += 1;
                    continue;
                }
                let digit = match b {
                    b'0'..=b'9' => (b - b'0') as u32,
                    b'a'..=b'f' => (b - b'a' + 10) as u32,
                    b'A'..=b'F' => (b - b'A' + 10) as u32,
                    _ => break,
                };
                if digit >= radix {
                    break;
                }
                any = true;
                i += 1;
            }
            if !any {
                return Err(format_error(
                    source,
                    Span::new(start, i),
                    "malformed integer literal",
                ));
            }
            // Float literal: if a '.' or exponent follows, parse as real.
            // `..` starts a range, so `0..10` is two integers around DotDot,
            // not a malformed real literal. This check happens before the
            // integer range check so real literals of any magnitude work.
            let dotdot = i < bytes.len()
                && bytes[i] == b'.'
                && bytes.get(i + 1) == Some(&b'.');
            let is_float = i < bytes.len()
                && !dotdot
                && (bytes[i] == b'.' || bytes[i] == b'e' || bytes[i] == b'E');
            if is_float && radix == 10 {
                // Scan the fractional part and an optional exponent. A sign
                // is only part of the literal right after 'e'/'E', so
                // `1.5-2.0` stays three tokens instead of one bad literal.
                let mut k = i;
                let mut seen_dot = false;
                let mut seen_exp = false;
                while k < bytes.len() {
                    let b = bytes[k];
                    match b {
                        b'0'..=b'9' => k += 1,
                        b'_' => {
                            let prev_ok = k > 0 && bytes[k - 1].is_ascii_digit();
                            let next_ok = bytes
                                .get(k + 1)
                                .map(|n| n.is_ascii_digit())
                                .unwrap_or(false);
                            if !prev_ok || !next_ok {
                                return Err(format_error(
                                    source,
                                    Span::new(k, k + 1),
                                    "underscores in numeric literals must be between two digits",
                                ));
                            }
                            k += 1;
                        }
                        b'.' if !seen_dot && !seen_exp => {
                            seen_dot = true;
                            k += 1;
                        }
                        b'e' | b'E' if !seen_exp => {
                            seen_exp = true;
                            k += 1;
                            if k < bytes.len() && (bytes[k] == b'+' || bytes[k] == b'-') {
                                k += 1;
                            }
                        }
                        _ => break,
                    }
                }
                let text: String = (start..k)
                    .map(|x| bytes[x] as char)
                    .filter(|c| *c != '_')
                    .collect();
                let val: f64 = text.parse().map_err(|_| {
                    format_error(source, Span::new(start, k), "malformed real literal")
                })?;
                if !val.is_finite() {
                    return Err(format_error(
                        source,
                        Span::new(start, k),
                        "real literal is not finite (out of range)",
                    ));
                }
                if val == 0.0 {
                    // Underflow: a non-zero mantissa that rounds to zero is
                    // an error, symmetric with overflow.
                    let mantissa = text
                        .split(|c| c == 'e' || c == 'E')
                        .next()
                        .unwrap_or("");
                    if mantissa.chars().any(|c| ('1'..='9').contains(&c)) {
                        return Err(format_error(
                            source,
                            Span::new(start, k),
                            "real literal underflows (out of range)",
                        ));
                    }
                }
                tokens.push(Token {
                    kind: TokenKind::RealLit(val),
                    span: Span::new(start, k),
                });
                i = k;
                continue;
            }
            // Integer literal: accumulate with range checking. Decimal
            // accepts exactly 9223372036854775808 as `IntMin` (for the
            // `-9223372036854775808` spelling of INT64_MIN).
            let mut value: u64 = 0;
            let mut overflow = false;
            for &b in &bytes[digits_start..i] {
                if b == b'_' {
                    continue;
                }
                let digit = match b {
                    b'0'..=b'9' => (b - b'0') as u64,
                    b'a'..=b'f' => (b - b'a' + 10) as u64,
                    b'A'..=b'F' => (b - b'A' + 10) as u64,
                    _ => unreachable!(),
                };
                match value
                    .checked_mul(radix as u64)
                    .and_then(|v| v.checked_add(digit))
                {
                    Some(v) => value = v,
                    None => {
                        overflow = true;
                        break;
                    }
                }
            }
            if !overflow && value == 1u64 << 63 {
                tokens.push(Token {
                    kind: TokenKind::IntMin,
                    span: Span::new(start, i),
                });
                continue;
            }
            if overflow || value > i64::MAX as u64 {
                return Err(format_error(
                    source,
                    Span::new(start, i),
                    "integer literal out of range (signed 64-bit)",
                ));
            }
            tokens.push(Token {
                kind: TokenKind::Int(value as i64),
                span: Span::new(start, i),
            });
            continue;
        }
        if ch == '"' && bytes.get(i + 1) == Some(&b'"') && bytes.get(i + 2) == Some(&b'"') {
            let (parts, end) = lex_multiline(source, full_source, base, i)?;
            tokens.push(Token {
                kind: TokenKind::StrTemplate(parts),
                span: Span::new(i, end),
            });
            i = end;
            continue;
        }
        if ch == '"' {
            let start = i;
            i += 1;
            let mut value = String::new();
            let mut closed = false;
            while i < bytes.len() {
                let c = source[i..].chars().next().unwrap();
                if c == '"' {
                    i += 1;
                    closed = true;
                    break;
                }
                if c == '\n' {
                    break;
                }
                if (c as u32) < 0x20 && c != '\t' || c == '\u{7f}' {
                    return Err(format_error(
                        source,
                        Span::new(i, i + c.len_utf8()),
                        "raw control characters are not allowed in text literals; use an escape sequence",
                    ));
                }
                if c == '\\' {
                    if i + 1 >= bytes.len() {
                        break;
                    }
                    let (escaped, next_i) = decode_escape(source, bytes, i, false)
                        .map_err(|(sp, msg)| format_error(source, sp, &msg))?;
                    value.push(escaped);
                    i = next_i;
                    continue;
                }
                value.push(c);
                i += c.len_utf8();
            }
            if !closed {
                return Err(format_error(
                    source,
                    Span::new(start, i),
                    "unclosed text literal",
                ));
            }
            tokens.push(Token {
                kind: TokenKind::Str(value),
                span: Span::new(start, i),
            });
            continue;
        }
        let two = bytes.get(i + 1).copied();
        let three = bytes.get(i + 2).copied();
        let start = i;
        let (kind, used) = match (bytes[i], two, three) {
            (b'=', Some(b'='), _) => (TokenKind::EqEq, 2),
            (b'!', Some(b'='), _) => (TokenKind::NotEq, 2),
            (b'<', Some(b'='), _) => (TokenKind::LtEq, 2),
            (b'>', Some(b'='), _) => (TokenKind::GtEq, 2),
            (b'&', Some(b'&'), _) => (TokenKind::AndAnd, 2),
            (b'|', Some(b'|'), _) => (TokenKind::OrOr, 2),
            (b'<', Some(b'<'), Some(b'=')) => (TokenKind::AssignShl, 3),
            (b'>', Some(b'>'), Some(b'=')) => (TokenKind::AssignShr, 3),
            (b'+', Some(b'='), _) => (TokenKind::AssignAdd, 2),
            (b'-', Some(b'='), _) => (TokenKind::AssignSub, 2),
            (b'*', Some(b'='), _) => (TokenKind::AssignMul, 2),
            (b'/', Some(b'='), _) => (TokenKind::AssignDiv, 2),
            (b'%', Some(b'='), _) => (TokenKind::AssignRem, 2),
            (b'&', Some(b'='), _) => (TokenKind::AssignBitAnd, 2),
            (b'|', Some(b'='), _) => (TokenKind::AssignBitOr, 2),
            (b'^', Some(b'='), _) => (TokenKind::AssignBitXor, 2),
            (b'-', Some(b'>'), _) => (TokenKind::Arrow, 2),
            (b'.', Some(b'.'), _) => (TokenKind::DotDot, 2),
            (b'.', _, _) => (TokenKind::Dot, 1),
            (b'<', Some(b'<'), _) => (TokenKind::Shl, 2),
            (b'>', Some(b'>'), _) => (TokenKind::Shr, 2),
            (b'=', _, _) => (TokenKind::Assign, 1),
            (b'+', _, _) => (TokenKind::Plus, 1),
            (b'-', _, _) => (TokenKind::Minus, 1),
            (b'*', _, _) => (TokenKind::Star, 1),
            (b'/', _, _) => (TokenKind::Slash, 1),
            (b'%', _, _) => (TokenKind::Percent, 1),
            (b'&', _, _) => (TokenKind::Amp, 1),
            (b'|', _, _) => (TokenKind::Pipe, 1),
            (b'^', _, _) => (TokenKind::Caret, 1),
            (b'<', _, _) => (TokenKind::Lt, 1),
            (b'>', _, _) => (TokenKind::Gt, 1),
            (b'!', _, _) => (TokenKind::Not, 1),
            (b'(', _, _) => (TokenKind::LParen, 1),
            (b')', _, _) => (TokenKind::RParen, 1),
            (b'[', _, _) => (TokenKind::LBracket, 1),
            (b']', _, _) => (TokenKind::RBracket, 1),
            (b',', _, _) => (TokenKind::Comma, 1),
            (b':', _, _) => (TokenKind::Colon, 1),
            (b'{', _, _) | (b'}', _, _) => {
                return Err(format_error(
                    source,
                    Span::new(start, i + 1),
                    "braces are not used; every block ends with 'end'",
                ))
            }
            (b';', _, _) => {
                return Err(format_error(
                    source,
                    Span::new(start, i + 1),
                    "semicolons are not used; write one statement per line",
                ))
            }
            _ => {
                if ch.is_alphabetic() {
                    return Err(format_error(
                        source,
                        Span::new(i, i + ch.len_utf8()),
                        &format!(
                            "identifiers are ASCII only; '{ch}' cannot be used in a name"
                        ),
                    ));
                }
                return Err(format_error(
                    source,
                    Span::new(i, i + ch.len_utf8()),
                    &format!("unexpected character {ch:?}"),
                ));
            }
        };
        i += used;
        tokens.push(Token {
            kind,
            span: Span::new(start, i),
        });
    }
    tokens.push(Token {
        kind: TokenKind::Eof,
        span: Span::new(source.len(), source.len()),
    });
    if base != 0 {
        for t in &mut tokens {
            t.span.start += base;
            t.span.end += base;
        }
    }
    Ok(tokens)
}

/// Lex a `"""..."""` literal starting at byte offset `start`. Returns the
/// parsed template parts and the exclusive end offset.
/// Decode one backslash escape starting at `esc_start`. Returns the decoded
/// character and the next byte position. Spans in errors are relative to
/// `source` (the caller shifts them when lexing a fragment).
fn decode_escape(
    source: &str,
    bytes: &[u8],
    esc_start: usize,
    allow_braces: bool,
) -> Result<(char, usize), (Span, String)> {
    let mut i = esc_start + 1;
    let esc = source[i..].chars().next().unwrap();
    i += esc.len_utf8();
    let ch = match esc {
        'n' => '\n',
        'r' => '\r',
        't' => '\t',
        '\\' => '\\',
        '"' => '"',
        '{' if allow_braces => '{',
        '}' if allow_braces => '}',
        '0' => {
            return Err((
                Span::new(esc_start, i),
                "NUL cannot appear in text; use 'bytes[N]' for binary data".to_string(),
            ))
        }
        'x' => {
            let (b1, b2) = match (bytes.get(i).copied(), bytes.get(i + 1).copied()) {
                (Some(a), Some(b)) => (a, b),
                _ => {
                    return Err((
                        Span::new(esc_start, bytes.len()),
                        "incomplete \\x escape".to_string(),
                    ))
                }
            };
            if !b1.is_ascii_hexdigit() || !b2.is_ascii_hexdigit() {
                return Err((
                    Span::new(esc_start, (i + 2).min(bytes.len())),
                    "invalid \\xNN escape".to_string(),
                ));
            }
            let hi = (b1 as char).to_digit(16).unwrap() as u8;
            let lo = (b2 as char).to_digit(16).unwrap() as u8;
            let v = hi * 16 + lo;
            if v == 0 {
                return Err((
                    Span::new(esc_start, i + 2),
                    "NUL cannot appear in text".to_string(),
                ));
            }
            if v >= 0x80 {
                return Err((
                    Span::new(esc_start, i + 2),
                    "\\x above 0x7F is not valid UTF-8; write the character directly"
                        .to_string(),
                ));
            }
            i += 2;
            v as char
        }
        'u' => {
            if i >= bytes.len() || bytes[i] != b'{' {
                return Err((
                    Span::new(esc_start, i),
                    "expected \\u{XXXX}".to_string(),
                ));
            }
            i += 1;
            let hstart = i;
            while i < bytes.len() && bytes[i] != b'}' {
                i += 1;
            }
            if i >= bytes.len() {
                return Err((
                    Span::new(esc_start, bytes.len()),
                    "unclosed \\u escape".to_string(),
                ));
            }
            let hex = &source[hstart..i];
            let cp = u32::from_str_radix(hex, 16).map_err(|_| {
                (
                    Span::new(hstart, i),
                    "invalid unicode escape".to_string(),
                )
            })?;
            if cp == 0 {
                return Err((
                    Span::new(hstart, i),
                    "NUL cannot appear in text".to_string(),
                ));
            }
            let cc = char::from_u32(cp).ok_or_else(|| {
                (
                    Span::new(hstart, i),
                    "invalid Unicode code point".to_string(),
                )
            })?;
            i += 1;
            cc
        }
        other => {
            return Err((
                Span::new(esc_start, i),
                format!("unknown escape \\{other}"),
            ))
        }
    };
    Ok((ch, i))
}

fn lex_multiline(
    source: &str,
    full_source: &str,
    base: usize,
    start: usize,
) -> Result<(Vec<TemplatePart>, usize), String> {
    let format_error = |_src: &str, span: Span, message: &str| {
        crate::diag::format_error(
            full_source,
            Span::new(span.start + base, span.end + base),
            message,
        )
    };
    let bytes = source.as_bytes();
    let mut i = start + 3; // past opening """
    let mut parts = Vec::new();
    let mut buf = String::new();
    let mut closed = false;
    while i < bytes.len() {
        let c = source[i..].chars().next().unwrap();
        if c == '"' && bytes.get(i + 1) == Some(&b'"') && bytes.get(i + 2) == Some(&b'"') {
            if !buf.is_empty() {
                parts.push(TemplatePart::Text(buf.clone()));
                buf.clear();
            }
            i += 3;
            closed = true;
            break;
        }
        if c == '{' {
            if !buf.is_empty() {
                parts.push(TemplatePart::Text(buf.clone()));
                buf.clear();
            }
            i += 1;
            let expr_start = i;
            let mut depth = 0usize;
            let mut expr_src = String::new();
            while i < bytes.len() {
                let cc = source[i..].chars().next().unwrap();
                if cc == '{' {
                    depth += 1;
                    expr_src.push(cc);
                    i += cc.len_utf8();
                    continue;
                }
                if cc == '}' {
                    if depth == 0 {
                        break;
                    }
                    depth -= 1;
                    expr_src.push(cc);
                    i += cc.len_utf8();
                    continue;
                }
                if cc == '"' {
                    // skip nested string
                    expr_src.push(cc);
                    i += cc.len_utf8();
                    while i < bytes.len() {
                        let ch2 = source[i..].chars().next().unwrap();
                        expr_src.push(ch2);
                        i += ch2.len_utf8();
                        if ch2 == '\\' {
                            if i < bytes.len() {
                                let ch3 = source[i..].chars().next().unwrap();
                                expr_src.push(ch3);
                                i += ch3.len_utf8();
                            }
                            continue;
                        }
                        if ch2 == '"' {
                            break;
                        }
                    }
                    continue;
                }
                if cc == '\n' {
                    return Err(format_error(
                        source,
                        Span::new(expr_start, i),
                        "unterminated expression in multiline string",
                    ));
                }
                expr_src.push(cc);
                i += cc.len_utf8();
            }
            if i >= bytes.len() {
                return Err(format_error(
                    source,
                    Span::new(start, i),
                    "unclosed text literal",
                ));
            }
            i += 1; // past }
            let trimmed = expr_src.trim();
            if trimmed.is_empty() {
                return Err(format_error(
                    source,
                    Span::new(expr_start, i - 1),
                    "empty interpolation",
                ));
            }
            let lead = expr_src.len() - expr_src.trim_start().len();
            let span_start = base + expr_start + lead;
            let span_end = span_start + trimmed.len();
            parts.push(TemplatePart::Expr {
                source: trimmed.to_string(),
                span: Span::new(span_start, span_end),
            });
            continue;
        }
        if c == '\\' {
            if i + 1 >= bytes.len() {
                return Err(format_error(
                    source,
                    Span::new(start, i),
                    "unclosed text literal",
                ));
            }
            let (escaped, next_i) = decode_escape(source, bytes, i, true)
                .map_err(|(sp, msg)| format_error(source, sp, &msg))?;
            buf.push(escaped);
            i = next_i;
            continue;
        }
        buf.push(c);
        i += c.len_utf8();
    }
    if !closed {
        return Err(format_error(
            source,
            Span::new(start, i),
            "unclosed text literal",
        ));
    }
    if !buf.is_empty() {
        parts.push(TemplatePart::Text(buf));
    }
    Ok((parts, i))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_keyword_hints_point_at_accepted_syntax() {
        let pairs = [
            ("let", "make"),
            ("var", "make"),
            ("variable", "make"),
            ("function", "task"),
            ("fn", "task"),
            ("funcion", "task"),
            ("return", "give"),
            ("returns", "give"),
            ("devuelve", "give"),
            ("devolver", "give"),
            ("if", "when"),
            ("si", "when"),
            ("else", "otherwise"),
            ("sino", "otherwise"),
            ("loop", "repeat"),
            ("repetir", "repeat"),
        ];
        for (old, replacement) in pairs {
            let hint = old_keyword_hint(old).expect(old);
            assert!(
                hint.contains(&format!("'{replacement}'")),
                "hint for {old} should name {replacement}: {hint}"
            );
            assert!(
                lex(replacement).is_ok(),
                "replacement {replacement} must be accepted by the lexer"
            );
            // In statement position the parser reports the old-keyword hint.
            let src = format!("task main()
    {old} x: integer = 1
end
");
            let tokens = lex(&src).expect("reserved words lex as tokens");
            let err = crate::parser::parse(tokens, &src).expect_err(old);
            assert!(
                err.contains(replacement),
                "error for {old} should mention {replacement}: {err}"
            );
        }
    }

    #[test]
    fn reserved_words_lex_as_reserved_tokens() {
        let tokens = lex("bool").expect("reserved words lex as tokens");
        assert!(matches!(tokens[0].kind, TokenKind::Reserved("bool")));
        let tokens = lex("let").expect("old keywords lex as tokens");
        assert!(matches!(tokens[0].kind, TokenKind::Reserved("let")));
        // The parser uses the type hint only in type position and a plain
        // reserved-word error in name position.
        let src = "task main()
    make bool: integer = 1
end
";
        let err = crate::parser::parse(lex(src).unwrap(), src).expect_err("name position");
        assert!(err.contains("reserved word"), "{err}");
        assert!(!err.contains("boolean"), "{err}");
        let src = "task main()
    make x: bool = true
end
";
        let err = crate::parser::parse(lex(src).unwrap(), src).expect_err("type position");
        assert!(err.contains("use 'boolean' as the type name"), "{err}");
    }

    #[test]
    fn canonical_keyword_names_use_current_spelling() {
        assert_eq!(canonical_keyword_name(&TokenKind::Fn), Some("task"));
        assert_eq!(canonical_keyword_name(&TokenKind::Return), Some("give"));
        assert_eq!(canonical_keyword_name(&TokenKind::If), Some("when"));
        assert_eq!(canonical_keyword_name(&TokenKind::Else), Some("otherwise"));
        assert_eq!(canonical_keyword_name(&TokenKind::Loop), Some("repeat"));
        assert_eq!(canonical_keyword_name(&TokenKind::Make), Some("make"));
    }
}
