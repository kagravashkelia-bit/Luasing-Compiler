#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub fn new(start: usize, end: usize) -> Self {
        Self { start, end }
    }

    pub fn join(self, other: Span) -> Self {
        Self {
            start: self.start.min(other.start),
            end: self.end.max(other.end),
        }
    }
}

/// Format one compile error as a source snippet:
///
/// ```text
/// initializer: expected integer but got text
///   --> line 2, column 22
///    |
///  2 |     integer x = "hola"
///    |                      ^^^^^^
/// help: change this value to type 'integer', or change the declared type to 'text'
/// ```
///
/// The span is clamped to the source and to UTF-8 character boundaries, so a
/// malformed span from an internal caller can never panic the compiler.
pub fn format_error(source: &str, span: Span, message: &str) -> String {
    // A huge identifier must not turn a diagnostic into a megabyte dump:
    // identifiers in messages are capped at 64 characters plus "..." and
    // the whole message at MAX_DIAGNOSTIC_BYTES.
    let message = truncate_message(message);
    let message = message.as_str();
    let start = clamp_to_char_boundary(source, span.start.min(source.len()));
    let end = clamp_to_char_boundary(source, span.end.max(start).min(source.len()));
    // Line boundaries follow the lexer: LF terminates a line and CRLF
    // counts once. A lone CR inside a line is kept in the line and shown
    // as \x0d by the sanitizer instead of moving the terminal cursor.
    let mut line_no = 1usize;
    let mut line_start = 0usize;
    {
        let mut i = 0usize;
        while i < start {
            let ch = source[i..].chars().next().unwrap();
            let next = i + ch.len_utf8();
            if ch == '\n' {
                line_no += 1;
                line_start = next;
            }
            i = next;
        }
    }
    // Headers are textually included with generated `#line N "file"` comment
    // lines. Translate the expanded position back to the file and line the
    // programmer wrote. Sources without markers keep the historical
    // "line N, column C" heading.
    let origin = if source.contains("#line ") {
        logical_origin(source, line_start)
    } else {
        None
    };
    if let Some((_, mapped_line)) = &origin {
        line_no = *mapped_line;
    }
    let mut line_end = source.len();
    {
        let mut j = line_start;
        while j < source.len() {
            let ch = source[j..].chars().next().unwrap();
            if ch == '\n' {
                line_end = j;
                break;
            }
            j += ch.len_utf8();
        }
    }
    // CRLF: the CR belongs to the terminator, not to the visible line.
    if line_end > line_start && source.as_bytes().get(line_end - 1) == Some(&b'\r') {
        line_end -= 1;
    }
    let line = &source[line_start..line_end];
    // A generated marker is an implementation detail of textual includes,
    // never source text the programmer wrote. If an internal caller hands us
    // a zero span that lands on one, omit the location rather than leaking it.
    if parse_line_marker(line).is_some() {
        return format_message_without_source(message);
    }
    let line_chars: Vec<char> = line.chars().collect();
    let col0 = source[line_start..start].chars().count().min(line_chars.len());
    let mark_len = source[start..end].chars().count().max(1);
    // Window of about 120 characters around the error, with ellipses when the
    // line is longer. Never dump a multi-megabyte line into a diagnostic.
    const WINDOW: usize = 120;
    let line_chars_n = line_chars.len();
    let mut vis_start = 0usize;
    let mut prefix_dots = false;
    let mut suffix_dots = false;
    if line_chars_n > WINDOW {
        if col0 <= 50 {
            vis_start = 0;
            suffix_dots = true;
        } else if col0 + 50 >= line_chars_n {
            vis_start = line_chars_n - WINDOW;
            prefix_dots = true;
        } else {
            vis_start = col0 - 50;
            prefix_dots = true;
            suffix_dots = true;
        }
    }
    let take_n = (line_chars_n - vis_start).min(WINDOW);
    let prefix_cols = if prefix_dots { 3 } else { 0 };
    // Absolute display column reported in the header line.
    let mut abs_cursor = 0usize;
    let mut scratch = String::new();
    for &c in &line_chars[..col0] {
        render_source_char(c, &mut abs_cursor, &mut scratch);
    }
    let col = abs_cursor + 1;
    // Display column of the error inside the windowed line.
    let rel = col0.saturating_sub(vis_start);
    let mut win_cursor = prefix_cols;
    scratch.clear();
    for &c in line_chars[vis_start..vis_start + rel.min(take_n)].iter() {
        render_source_char(c, &mut win_cursor, &mut scratch);
    }
    let display_col = win_cursor + 1;
    // Build the visible, sanitized line (control characters shown as \xNN,
    // tabs expanded to spaces so the caret lines up).
    let mut visible_line = String::new();
    if prefix_dots {
        visible_line.push_str("...");
    }
    let mut cursor = prefix_cols;
    for &c in &line_chars[vis_start..vis_start + take_n] {
        render_source_char(c, &mut cursor, &mut visible_line);
    }
    let visible_width = cursor;
    if suffix_dots {
        visible_line.push_str("...");
    }
    // Width of the highlighted span in display cells.
    let mut mark_cursor = 0usize;
    scratch.clear();
    let mark_end = (col0 + mark_len).min(line_chars_n);
    for &c in &line_chars[col0.min(line_chars_n)..mark_end] {
        render_source_char(c, &mut mark_cursor, &mut scratch);
    }
    let mark_cells = mark_cursor.max(1);
    let room = visible_width
        .saturating_sub(display_col.saturating_sub(1))
        .max(1);
    let carets = mark_cells.min(40).min(room);
    let gutter = line_no.to_string().len().max(3);
    let pad = " ".repeat(gutter);
    let mut out = String::new();
    out.push_str(message);
    out.push('\n');
    match &origin {
        Some((file, _)) => out.push_str(&format!("  --> {file}: line {line_no}, column {col}\n")),
        None => out.push_str(&format!("  --> line {line_no}, column {col}\n")),
    }
    out.push_str(&format!("{pad} |\n{line_no:>gutter$} | {visible_line}\n"));
    out.push_str(&format!(
        "{pad} | {}{}\n",
        " ".repeat(display_col.saturating_sub(1)),
        "^".repeat(carets)
    ));
    if let Some(help) = suggest_fix(source, start, end, message) {
        out.push_str(&format!("help: {help}\n"));
    }
    out
}

/// Format a program-wide diagnostic that has no meaningful source location.
/// It never prints a fake line or a generated `#line` marker.
pub fn format_message_without_source(message: &str) -> String {
    let message = truncate_message(message);
    let help = suggest_fix("", 0, 0, &message);
    let mut out = message;
    out.push('\n');
    if let Some(help) = help {
        out.push_str(&format!("help: {help}\n"));
    }
    out
}

/// Describe a real location for diagnostics that mention several source
/// positions in one message. Expanded sources keep their `#line` mapping.
pub fn describe_location(source: &str, span: Span) -> String {
    let start = clamp_to_char_boundary(source, span.start.min(source.len()));
    let mut line_no = 1usize;
    let mut line_start = 0usize;
    let mut i = 0usize;
    while i < start {
        let ch = source[i..].chars().next().unwrap();
        let next = i + ch.len_utf8();
        if ch == '\n' {
            line_no += 1;
            line_start = next;
        }
        i = next;
    }
    let origin = if source.contains("#line ") {
        logical_origin(source, line_start)
    } else {
        None
    };
    if let Some((_, mapped_line)) = &origin {
        line_no = *mapped_line;
    }
    let col = source[line_start..start].chars().count() + 1;
    match origin {
        Some((file, _)) => format!("{file}: line {line_no}, column {col}"),
        None => format!("line {line_no}, column {col}"),
    }
}

/// Return the original `(file, line)` for an expanded-source line by reading
/// the generated `#line` markers that precede it.
pub(crate) fn logical_origin(source: &str, target_line_start: usize) -> Option<(String, usize)> {
    let mut pos = 0usize;
    let mut logical_line = 1usize;
    let mut file: Option<String> = None;
    while pos < target_line_start {
        let rest = &source[pos..target_line_start];
        let len = rest.find('\n').unwrap_or(rest.len());
        let line = rest[..len].trim_end_matches('\r');
        if let Some((number, name)) = parse_line_marker(line) {
            logical_line = number;
            file = Some(name);
        } else {
            logical_line += 1;
        }
        if len < rest.len() {
            pos += len + 1;
        } else {
            break;
        }
    }
    file.map(|name| (name, logical_line))
}

/// Parse a generated `#line N "file"` marker (the file name is stored
/// without embedded quotes).
fn parse_line_marker(line: &str) -> Option<(usize, String)> {
    let rest = line.strip_prefix("#line ")?;
    let (number, quoted) = rest.split_once(' ')?;
    let number: usize = number.parse().ok()?;
    let quoted = quoted.trim();
    let quoted = quoted.strip_prefix('"')?.strip_suffix('"')?;
    if quoted.is_empty() {
        return None;
    }
    Some((number, quoted.to_string()))
}

/// Render one source character into `out` at terminal column `*cursor`,
/// advancing the cursor by its display width. Control characters (ESC, CR,
/// NUL, ...) are shown as `\xNN` text so they never reach the terminal raw;
/// tabs expand to the next 8-column stop; wide characters (CJK, emoji) take
/// two cells.
fn render_source_char(c: char, cursor: &mut usize, out: &mut String) {
    let cp = c as u32;
    if c == '\t' {
        let next_stop = (*cursor / 8 + 1) * 8;
        let spaces = next_stop - *cursor;
        out.push_str(&" ".repeat(spaces));
        *cursor = next_stop;
    } else if cp < 0x20 || cp == 0x7f {
        out.push_str(&format!("\\x{:02x}", cp));
        *cursor += 4;
    } else {
        out.push(c);
        *cursor += char_cells(c);
    }
}

/// Terminal cell width of a printable character (approximation covering the
/// characters that appear in source files).
fn char_cells(c: char) -> usize {
    let cp = c as u32;
    if (0x1100..=0x115F).contains(&cp)
        || (0x2E80..=0xA4CF).contains(&cp)
        || (0xAC00..=0xD7A3).contains(&cp)
        || (0xF900..=0xFAFF).contains(&cp)
        || (0xFE30..=0xFE4F).contains(&cp)
        || (0xFF00..=0xFF60).contains(&cp)
        || (0xFFE0..=0xFFE6).contains(&cp)
        || (0x1F300..=0x1FAFF).contains(&cp)
        || (0x2600..=0x27BF).contains(&cp)
    {
        2
    } else {
        1
    }
}

/// Hard upper bound, in bytes, for one diagnostic message produced by
/// `truncate_message`. Chosen so that any single error line printed by the
/// CLI stays well under 2 KiB even with wrapper text around it.
pub const MAX_DIAGNOSTIC_BYTES: usize = 1024;

/// Cap identifier-like runs and the total length of a plain message. CLI
/// argument errors and other strings that never pass through
/// `format_error` use this too, so a 1 MiB option value (or 40 000 short
/// words separated by spaces or newlines) cannot dump a megabyte to stderr.
pub fn truncate_message(message: &str) -> String {
    let capped = truncate_long_words(message);
    let sanitized = escape_control_chars(&capped);
    if sanitized.len() <= MAX_DIAGNOSTIC_BYTES {
        return sanitized;
    }
    let mut out = String::with_capacity(MAX_DIAGNOSTIC_BYTES);
    for ch in sanitized.chars() {
        if out.len() + ch.len_utf8() + 3 > MAX_DIAGNOSTIC_BYTES {
            break;
        }
        out.push(ch);
    }
    out.push_str("...");
    out
}

/// Escape every control character except the newline that multi-line
/// diagnostics use. Option values, paths and OS error text echoed in a
/// message must never reach the terminal raw: `--target=<ESC>[2J` would
/// otherwise clear the screen (or worse) from a compiler argument. The
/// source renderer already shows control characters as `\xNN`; this extends
/// the same rule to everything else the CLI prints.
fn escape_control_chars(message: &str) -> String {
    let mut out = String::with_capacity(message.len());
    for c in message.chars() {
        if c != '\n' && c.is_control() {
            let cp = c as u32;
            if cp <= 0xff {
                out.push_str(&format!("\\x{:02x}", cp));
            } else {
                out.push_str(&format!("\\u{{{:x}}}", cp));
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Cap every identifier-like run (ASCII alphanumerics and `_`) in a message
/// to 64 characters, appending `...` when truncated.
fn truncate_long_words(message: &str) -> String {
    fn flush(run: &mut String, out: &mut String) {
        if run.chars().count() > 64 {
            out.extend(run.chars().take(64));
            out.push_str("...");
        } else {
            out.push_str(run);
        }
        run.clear();
    }
    let mut out = String::new();
    let mut run = String::new();
    for ch in message.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            run.push(ch);
        } else {
            flush(&mut run, &mut out);
            out.push(ch);
        }
    }
    flush(&mut run, &mut out);
    out
}

fn clamp_to_char_boundary(source: &str, mut i: usize) -> usize {
    i = i.min(source.len());
    while i > 0 && !source.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// Best-effort repair hint for a diagnostic. The compiler keeps returning a
/// plain `String`, so the suggestion is derived from the message and the
/// highlighted source text instead of changing every error site.
fn suggest_fix(source: &str, start: usize, end: usize, message: &str) -> Option<String> {
    let lower = message.to_ascii_lowercase();
    let token = source.get(start..end).unwrap_or("").trim();
    let token = short(token);
    let quoted = first_quoted(message);

    // The lexer's keyword hints already name the replacement:
    // "use 'make' to declare a variable" on the token `let`. A keyword used
    // as a name or as a type is not misplaced statement syntax, so never
    // suggest swapping it for another keyword there (make x: let = 5 used
    // to suggest replacing `let` with `make`).
    let name_position = lower.contains("as a name")
        || lower.contains("builtin name")
        || lower.contains("as a type");
    if let Some(token) = token {
        if !name_position {
            if let Some(hint) = crate::lexer::old_keyword_hint(token) {
                if let Some(replacement) = first_quoted(hint) {
                    return Some(format!("replace `{token}` with `{replacement}`"));
                }
            }
        }
    }
    if lower.starts_with("use '") {
        if let (Some(replacement), Some(token)) = (quoted, token) {
            if token != replacement {
                return Some(format!("replace `{token}` with `{replacement}`"));
            }
        }
        return Some(message.to_string());
    }

    if lower.starts_with("unknown enum value ") {
        let rest = message
            .split_once("unknown enum value ")
            .map(|(_, r)| r.trim())
            .unwrap_or("");
        let (ename, member) = rest.rsplit_once('.').unwrap_or((rest, ""));
        if !ename.is_empty() && !member.is_empty() {
            return Some(format!(
                "`{ename}` has no member `{member}`; use one of its declared enum values"
            ));
        }
        return Some("use a member declared in that enum".to_string());
    }

    if lower.starts_with("unknown function:") {
        let name = message
            .split_once("unknown function:")
            .map(|(_, n)| n.trim())
            .unwrap_or("")
            .split_whitespace()
            .next()
            .unwrap_or("the function");
        if let Some(replacement) = quoted {
            return Some(format!("use `{replacement}` instead"));
        }
        if let Some(cand) = closest_callable(source, name) {
            return Some(format!("did you mean `{cand}`?"));
        }
        return Some(format!(
            "define `task {name}(...)` before calling it, or check the spelling"
        ));
    }

    if lower.starts_with("expected ") && lower.contains(", found ") {
        let expected_part = message
            .split_once(", found ")
            .map(|(e, _)| e)
            .unwrap_or("expected")
            .trim();
        let expected_short = expected_part
            .strip_prefix("expected ")
            .unwrap_or(expected_part)
            .split(": ")
            .next()
            .unwrap_or(expected_part)
            .trim();
        let rest = message
            .split_once(", found ")
            .map(|(_, f)| f)
            .unwrap_or("")
            .trim();
        let bare = if let Some(b) = rest.strip_prefix("a ") {
            b
        } else if let Some(b) = rest.strip_prefix("an ") {
            b
        } else if let Some(b) = rest.strip_prefix("the ") {
            b
        } else {
            rest
        };
        let bare_lower = bare.to_ascii_lowercase();
        if bare_lower.starts_with("end of file") || bare_lower == "eof" {
            return Some(
                "the file ends too early: close the block with `end` or finish the expression"
                    .to_string(),
            );
        }
        if bare_lower.starts_with("newline") {
            return Some("the line ends too early: finish the statement on one line".to_string());
        }
        if bare_lower == "end"
            || bare_lower.starts_with("end ")
            || bare_lower.starts_with("end,")
            || bare_lower.starts_with("end'")
        {
            return Some("the block ends too early: add the missing code before `end`".to_string());
        }
        if let Some(inner_rest) = rest.strip_prefix('\'') {
            if let Some(close) = inner_rest.find('\'') {
                let token_text = &inner_rest[..close];
                let after = inner_rest[close + 1..].trim();
                let after_lower = after.to_ascii_lowercase();
                if after_lower.contains("boolean operators") {
                    return Some(
                        "'and'/'or' combine two boolean values; write a value on each side, like `a and b`"
                            .to_string(),
                    );
                }
                if after_lower.contains("reserved") {
                    return Some(
                        "rename it; keywords and built-in names cannot be reused".to_string(),
                    );
                }
                if after.starts_with(';') {
                    // The rest belongs to the message (for example "; each
                    // statement goes on its own line"), not a repair hint.
                    if after_lower.contains("each statement") {
                        return Some("put each statement on its own line".to_string());
                    }
                    return None;
                }
                if !after.is_empty() && !after.starts_with(':') && !after.starts_with('(') {
                    return Some(after.to_string());
                }
                if !token_text.is_empty() && token_text.len() <= 40 {
                    return Some(format!(
                        "remove or replace `{token_text}` with the expected syntax"
                    ));
                }
            }
        }
        if bare.len() < rest.len() {
            // A descriptive phrase such as "a number": never quote the article.
            if let Some(found) = short(rest) {
                return Some(format!(
                    "write {expected_short} here instead of {found}"
                ));
            }
        }
        if let Some(found) = short(rest) {
            return Some(format!(
                "remove or replace `{found}` with the expected syntax"
            ));
        }
        return None;
    }
    if let Some(e_start) = message.find("expected ") {
        if let Some(got_rel) = message[e_start..].find(" but got ") {
            let expected = message[e_start + 9..e_start + got_rel].trim();
            let got_rest = &message[e_start + got_rel + 9..];
            let got = got_rest
                .split(';')
                .next()
                .unwrap_or(got_rest)
                .split(" (")
                .next()
                .unwrap_or(got_rest)
                .trim();
            if !expected.is_empty() && !got.is_empty() {
                return Some(format!(
                    "change this value to type '{expected}', or change the declared type to '{got}'"
                ));
            }
        }
    }

    if lower.contains("must be 'boolean'") || lower.contains("only accept 'boolean'") {
        return Some(
            "use a boolean expression, for example a comparison such as `x == 0`".to_string(),
        );
    }
    if lower.contains("ordering comparisons only accept 'integer'") {
        return Some("compare integers, or use `str_cmp(a, b)` to order text".to_string());
    }
    if lower.contains("same type") || lower.contains("incompatible type") {
        return Some(
            "convert one side so both values have the same type (`integer`, `real`, `text` or `boolean`)"
                .to_string(),
        );
    }
    if lower.contains("only accept 'integer'") || lower.contains("only accepts 'integer'") {
        return Some("use an 'integer' value, not a 'boolean', 'text' or array".to_string());
    }
    if lower.contains("index must be") {
        return Some(
            "use an 'integer' index, such as a variable or an arithmetic expression".to_string(),
        );
    }
    if lower.contains("is not an array") {
        return Some(
            "declare it as `bytes[N]` or `integer[N]`, or index a different variable".to_string(),
        );
    }
    if lower.contains("not mutable") {
        return Some("add `mut` to the parameter declaration (`task f(mut name: type)`), or declare a local with `make` instead of `const`".to_string());
    }
    if lower.contains("is 'constant'") || lower.contains("it is declared 'const'") {
        return Some("declare it with its type (without `const`) if it must change".to_string());
    }
    if lower.contains("duplicate function") {
        return Some("rename one of the functions".to_string());
    }
    if lower.contains("duplicate parameter") {
        return Some("rename one of the parameters".to_string());
    }
    if lower.contains("missing 'task main'") {
        return Some("add `task main()` with a body that ends in `end`".to_string());
    }
    if lower.contains("main cannot take parameters") {
        return Some(
            "remove the parameters from `main` and read them with `argc()` / `arg(i)`".to_string(),
        );
    }
    if lower.contains("main must return") {
        return Some("declare `main` as returning `integer` or `nothing`".to_string());
    }
    if lower.contains("unclosed text literal") {
        return Some("add the missing closing `\"`".to_string());
    }
    if lower.contains("unknown escape") {
        return Some(
            "use a valid escape (`\\n`, `\\t`, `\\r`, `\\\\`, `\\\"`, `\\xNN`, `\\u{...}`) or remove the backslash"
                .to_string(),
        );
    }
    if lower.contains("incomplete \\x escape") || lower.contains("invalid \\xnn escape") {
        return Some("write exactly two hex digits after `\\x`, for example `\\x41`".to_string());
    }
    if lower.contains("unicode escape") || lower.contains("unicode code point") {
        return Some("write a valid code point as `\\u{XXXX}`, for example `\\u{41}`".to_string());
    }
    // A `read_line`/`read_password` buffer that is too small is already a
    // bytes[N]: the useful hint is the minimum size, not switching to bytes.
    if lower.contains("needs a buffer of at least bytes[") {
        return Some(
            "declare the buffer with at least `bytes[2]` (one character plus the terminator)"
                .to_string(),
        );
    }
    // Only NUL-in-text errors suggest switching to a bytes buffer: the word
    // "NUL" alone also appears in the read_line capacity message above.
    if lower.contains("nul byte") || lower.contains("nul cannot appear") {
        return Some("use a `bytes[N]` buffer for binary data instead of `text`".to_string());
    }
    if lower.contains("global pointer needs") {
        return Some("initialize it with `null` or `zero`".to_string());
    }
    if lower.contains("braces are not used") {
        return Some("remove the braces and close the block with `end`".to_string());
    }
    if lower.contains("semicolons are not used") {
        return Some("remove the `;` and keep one statement per line".to_string());
    }
    if lower.contains("unexpected character") {
        return match token {
            Some(token) => {
                let mut shown = String::new();
                let mut cur = 0usize;
                for c in token.chars() {
                    render_source_char(c, &mut cur, &mut shown);
                }
                Some(format!("remove or replace the character `{shown}`"))
            }
            None => Some("remove or replace the unexpected character".to_string()),
        };
    }
    if lower.contains("malformed integer literal") {
        return Some(
            "use decimal digits, or a `0x` hex / `0b` binary prefix followed by valid digits"
                .to_string(),
        );
    }
    if lower.contains("integer literal out of range") {
        return Some(
            "use a value between -9223372036854775808 and 9223372036854775807".to_string(),
        );
    }
    if lower.contains("malformed real literal") {
        return Some("use a valid decimal number such as `1.5` or `2e10`".to_string());
    }
    if lower.contains("out of range") {
        return Some("use a value inside the accepted range".to_string());
    }
    if lower.contains("array too large") || lower.contains("stack frame") {
        return Some("use a smaller array or fewer local variables".to_string());
    }
    if lower.contains("nesting too deep") {
        return Some("reduce the nesting; the compiler limit is 96 levels".to_string());
    }
    if lower.contains("has no functions") {
        return Some("add at least `task main()`".to_string());
    }
    if lower.contains("reserved") {
        if lower.contains("as a type") {
            // A keyword in type position is not a statement keyword to swap
            // for another keyword: name the types that are accepted.
            return Some(
                "use a type name such as `integer`, `real`, `boolean`, `text`, `bytes[N]`, `integer[N]`, a record, an enum or `nothing`"
                    .to_string(),
            );
        }
        if lower.contains("as a name") || lower.contains("builtin name") {
            return Some("rename it; keywords and built-in names cannot be reused".to_string());
        }
        if let Some(q) = quoted {
            if let Some(hint) = crate::lexer::old_keyword_hint(q) {
                return Some(hint.to_string());
            }
        }
        return Some("rename it; keywords and built-in names cannot be reused".to_string());
    }
    if lower.contains("only the baremetal-x64 target allows") {
        return Some(
            "compile with `--target baremetal-x64 --emit-object` and link the object into your kernel; a hosted process has no hardware access"
                .to_string(),
        );
    }
    if lower.contains("baremetal-x64") {
        if lower.contains("only produces relocatable objects") {
            return Some(
                "compile with `--emit-object` and link the object with the kernel stub"
                    .to_string(),
            );
        }
        if lower.contains("no special meaning") {
            return Some(
                "remove `main` and export the kernel entry task instead, for example `export task kernel_main(boot: pointer) -> nothing`"
                    .to_string(),
            );
        }
        if lower.contains("no dynamic loader") {
            return Some(
                "remove the quoted DLL name: `foreign task name(...) -> type` declares a symbol the linker resolves"
                    .to_string(),
            );
        }
        if lower.contains("console input") {
            return Some(
                "read input through your own `foreign task` or device driver; there is no console below a kernel"
                    .to_string(),
            );
        }
        if lower.contains("console") {
            return Some(
                "write to your own device through a `foreign task`; volatile MMIO and port builtins arrive with AA03"
                    .to_string(),
            );
        }
        if lower.contains("filesystem") {
            return Some(
                "keep data in memory; there is no filesystem in baremetal, talk to your own driver"
                    .to_string(),
            );
        }
        if lower.contains("environment") {
            return Some(
                "pass configuration in the `boot` pointer that `kernel_main` receives"
                    .to_string(),
            );
        }
        if lower.contains("clock/timer") {
            return Some(
                "program a timer through your own `foreign task` or MMIO register".to_string(),
            );
        }
        if lower.contains("process arguments") {
            return Some("use the `boot` pointer passed to `kernel_main`".to_string());
        }
        if lower.contains("keystore") {
            return Some(
                "vault builtins need an OS; store secrets in your own code or device".to_string(),
            );
        }
        if lower.contains("os shell") {
            return Some(
                "there is no OS below baremetal; drive hardware through `foreign task`".to_string(),
            );
        }
        if lower.contains("process to exit") {
            return Some(
                "return from `kernel_main` and let the stub stop the CPU (`cli; hlt`)"
                    .to_string(),
            );
        }
        if lower.contains("os randomness") {
            return Some(
                "use a hardware entropy source through `foreign task` or a kernel PRNG"
                    .to_string(),
            );
        }
        if lower.contains("uses the heap") {
            return Some(
                "the heap is off by default in baremetal; declare a region at the top of the file (`heap 65536`) or use a global `make` array"
                    .to_string(),
            );
        }
        if lower.contains("hosted arena") {
            return Some(
                "write into a `bytes[N]` buffer you own instead of building text".to_string(),
            );
        }
        return Some(
            "baremetal-x64 is freestanding (no OS or firmware); see docs/baremetal.md".to_string(),
        );
    }
    if lower.contains("object mode") {
        if lower.contains("export task") {
            return Some(
                "remove `export` for the direct mode, or compile with `--emit-object` to emit a relocatable object file"
                    .to_string(),
            );
        }
        return Some(
            "compile with `--emit-object` to emit a relocatable object file that the system linker resolves (on win-x64 you can also name the DLL: `foreign \"dll\" task ...`)"
                .to_string(),
        );
    }
    if lower.contains("does not fit in ") {
        return Some(
            "pick a value inside the type's range, or cast explicitly with `as` when truncation is intended"
                .to_string(),
        );
    }
    if lower.contains("fixed-width integer cannot cross the c abi v1 boundary") {
        return Some("cast it at the boundary: `x as integer` going out, `value as u8` coming in".to_string());
    }
    if lower.contains("cast explicitly (as ") {
        return Some(
            "fixed-width arithmetic needs the same type on both sides; cast the other operand".to_string(),
        );
    }
    if lower.contains("cannot cross the c abi boundary by value") {
        return Some(
            "pass a `pointer` plus an explicit length (or `pointer[Record]`) instead".to_string(),
        );
    }
    if lower.contains("task-pointer cannot cross from c into an exported task") {
        return Some(
            "declare the callback as a parameter of a `foreign task` instead (Luasing passes a task to C through a generated trampoline)"
                .to_string(),
        );
    }
    if lower.contains("foreign task cannot return a task-pointer") {
        return Some(
            "callbacks are passed from Luasing to C as `foreign task` parameters; a foreign task returns plain data".to_string(),
        );
    }
    if lower.contains("callback parameters support") {
        return Some(
            "a callback parameter can be integer, real, boolean, text or pointer (records and arrays go as pointer + length)"
                .to_string(),
        );
    }
    if lower.contains("callback return types support") {
        return Some(
            "a callback returns integer, real, boolean, text, pointer or nothing".to_string(),
        );
    }
    if lower.contains("source file exceeds") {
        return Some("split the program into smaller source files".to_string());
    }
    None
}

fn first_quoted(message: &str) -> Option<&str> {
    let start = message.find('\'')? + 1;
    let end = message[start..].find('\'')? + start;
    Some(&message[start..end])
}

fn short(text: &str) -> Option<&str> {
    if text.is_empty() || text.len() > 40 {
        None
    } else {
        Some(text)
    }
}

/// Closest callable name for an `unknown function` typo hint. Candidates
/// are the functions declared in the source (the `task Name(` form, found by
/// lexing so strings and comments never contribute) plus the built-in names;
/// the written name itself is excluded.
fn closest_callable(source: &str, name: &str) -> Option<String> {
    if name.len() < 3 || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    let mut candidates: Vec<String> = crate::runtime::BUILTIN_NAMES
        .iter()
        .map(|s| s.to_string())
        .collect();
    if let Ok(tokens) = crate::lexer::lex(source) {
        for w in tokens.windows(3) {
            let is_decl = matches!(w[0].kind, crate::lexer::TokenKind::Fn)
                && matches!(w[1].kind, crate::lexer::TokenKind::Ident(_))
                && matches!(w[2].kind, crate::lexer::TokenKind::LParen);
            if is_decl {
                if let crate::lexer::TokenKind::Ident(n) = &w[1].kind {
                    candidates.push(n.clone());
                }
            }
        }
    }
    let limit = if name.len() >= 6 { 3 } else { 2 };
    let mut best: Option<(String, usize)> = None;
    for cand in candidates {
        if cand == name || cand.len().abs_diff(name.len()) > limit {
            continue;
        }
        let d = levenshtein(name, &cand);
        if d <= limit && best.as_ref().map(|(_, bd)| d < *bd).unwrap_or(true) {
            best = Some((cand, d));
        }
    }
    best.map(|(n, _)| n)
}

fn levenshtein(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    let mut current = vec![0usize; b.len() + 1];
    for (i, ca) in a.chars().enumerate() {
        current[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cost = if ca == *cb { 0 } else { 1 };
            current[j + 1] = (previous[j + 1] + 1)
                .min(current[j] + 1)
                .min(previous[j] + cost);
        }
        std::mem::swap(&mut previous, &mut current);
    }
    previous[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn points_at_the_failing_line_and_column() {
        let source = "fn main()\n    integer x = \"hola\"\nend\n";
        let start = source.find("\"hola\"").unwrap();
        let out = format_error(
            source,
            Span::new(start, start + 6),
            "initializer: expected integer but got text",
        );
        assert!(out.contains("line 2, column 17"));
        assert!(out.contains("integer x = \"hola\""));
        assert!(out.contains("^^^^^^"));
        assert!(out.contains("help: change this value to type 'integer'"));
    }

    #[test]
    fn hides_generated_line_markers_from_diagnostics() {
        let source = "#line 1 \"real.lsg\"\ntask main()\nend\n";
        let out = format_error(
            source,
            Span::new(0, 0),
            "the program declares more than one 'main' task",
        );
        assert!(!out.contains("#line"), "{out}");
        assert!(out.contains("more than one 'main'"), "{out}");
    }

    #[test]
    fn locationless_messages_have_no_fake_location() {
        let out = format_message_without_source("missing 'task main'");
        assert!(out.contains("missing 'task main'"), "{out}");
        assert!(!out.contains("line "), "{out}");
        assert!(out.contains("help: add `task main()`"), "{out}");
    }

    #[test]
    fn clamps_spans_to_utf8_boundaries() {
        let source = "fn main()\n    println(\"á\")\nend\n";
        let inside = source.find('á').unwrap() + 1;
        let out = format_error(source, Span::new(inside, inside), "unexpected character");
        assert!(out.contains("line 2"));
        assert!(out.contains("println"));
    }

    #[test]
    fn suggests_a_replacement_for_keyword_hints() {
        let source = "let x: integer = 1\n";
        let out = format_error(source, Span::new(0, 3), "use 'make' to declare a variable");
        assert!(out.contains("help: replace `let` with `make`"));
    }

    #[test]
    fn suggests_a_defined_helper_not_the_typo_itself() {
        let source = "task helper() -> integer\n    give 1\nend\ntask main()\n    say(helpr())\nend\n";
        let start = source.find("helpr").unwrap();
        let out = format_error(
            source,
            Span::new(start, start + 7),
            "unknown function: helpr",
        );
        assert!(out.contains("did you mean `helper`?"), "{out}");
        assert!(!out.contains("did you mean `helpr`?"), "{out}");
    }

    #[test]
    fn found_phrase_never_quotes_the_article_and_eof_is_reached() {
        let source = "task main()\n    say(1)\nend\n";
        let out = format_error(
            source,
            Span::new(18, 19),
            "expected an expression, found a number",
        );
        assert!(!out.contains("remove or replace `a`"), "{out}");
        assert!(out.contains("write an expression here instead of a number"), "{out}");

        let out = format_error(
            source,
            Span::new(18, 19),
            "expected an expression, found end of file",
        );
        assert!(out.contains("the file ends too early"), "{out}");
    }

    #[test]
    fn type_help_keeps_the_full_type_name() {
        let source = "task main()\n    make x: integer = b\nend\n";
        let start = source.find("= b").unwrap() + 2;
        let out = format_error(
            source,
            Span::new(start, start + 1),
            "initializer: expected integer but got bytes[4]",
        );
        assert!(
            out.contains("change the declared type to 'bytes[4]'"),
            "{out}"
        );
    }

    #[test]
    fn control_characters_are_shown_as_text() {
        let esc = char::from(27u8);
        let source = format!("task main()\n    a: {}[31mbytes = zero\nend\n", esc);
        let start = source.find("bytes").unwrap();
        let out = format_error(&source, Span::new(start, start + 5), "bad bytes type");
        assert!(!out.contains(esc), "raw ESC leaked into the diagnostic");
        assert!(out.contains("x1b"), "{out}");
    }

    #[test]
    fn caret_aligns_with_tabs_and_emoji() {
        // Tab expansion: the caret sits under `bytes` in the rendered line.
        let source = "task main()\n\t\tmake b: bytes = zero\nend\n";
        let start = source.find("bytes").unwrap();
        let out = format_error(&source, Span::new(start, start + 5), "bad bytes type");
        let src_line = out.lines().find(|l| l.contains("make b")).unwrap();
        let caret_line = out.lines().find(|l| l.contains('^')).unwrap();
        assert_eq!(
            caret_line.find('^').unwrap(),
            src_line.find("bytes").unwrap(),
            "{out}"
        );
        assert!(src_line.contains("        make b"), "{out}");

        // Wide characters take two cells: the caret moves one extra column.
        let emoji = char::from_u32(0x1F600).unwrap();
        let source = format!("task main()\n    say(\"{}\", bogus)\nend\n", emoji);
        let start = source.find("bogus").unwrap();
        let out = format_error(
            &source,
            Span::new(start, start + 5),
            "unknown function: bogus",
        );
        let src_line = out
            .lines()
            .find(|l| l.contains(" | ") && l.contains("bogus"))
            .unwrap();
        let caret_line = out.lines().find(|l| l.contains('^')).unwrap();
        let prefix_chars = src_line[..src_line.find("bogus").unwrap()].chars().count();
        assert_eq!(
            caret_line.find('^').unwrap(),
            prefix_chars + 1,
            "{out}"
        );
    }

    #[test]
    fn long_identifiers_are_truncated_in_diagnostics() {
        let name = "a".repeat(100_000);
        let source = format!("task main()
    say({name}())
end
");
        let start = source.find(&name).unwrap();
        let out = format_error(
            &source,
            Span::new(start, start + name.len()),
            &format!("unknown function: {name}"),
        );
        assert!(out.len() < 2048, "diagnostic too large: {}", out.len());
        assert!(out.contains("..."), "{out}");
    }

    #[test]
    fn reserved_word_in_name_position_asks_to_rename() {
        let source = "task main()\n    make si: integer = 1\nend\n";
        let start = source.find("si").unwrap();
        let out = format_error(
            source,
            Span::new(start, start + 2),
            "'si' is a reserved word and cannot be used as a name",
        );
        assert!(out.contains("help: rename it"), "{out}");
        assert!(!out.contains("replace `si`"), "{out}");
    }

    #[test]
    fn keyword_used_as_a_name_never_repeats_the_message() {
        let source = "task main()\n    make float: integer = 1\nend\n";
        let start = source.find("float").unwrap();
        let out = format_error(
            source,
            Span::new(start, start + 5),
            "expected a variable name, found 'float' (language words are reserved)",
        );
        assert!(out.contains("help: rename it"), "{out}");
        assert!(!out.contains("help: (language words"), "{out}");
    }

    #[test]
    fn boolean_operator_help_does_not_duplicate_the_message() {
        let source = "task main()\n    say(and)\nend\n";
        let start = source.find("and").unwrap();
        let out = format_error(
            source,
            Span::new(start, start + 3),
            "expected an expression, found 'and'; 'and'/'or' are boolean operators, not values",
        );
        assert!(out.contains("combine two boolean values"), "{out}");
        assert!(!out.contains("help: ;"), "{out}");
    }

    #[test]
    fn statement_line_help_does_not_start_with_a_semicolon() {
        let source = "task main()\n    say(1) say(2)\nend\n";
        let start = source.find("say(2)").unwrap();
        let out = format_error(
            source,
            Span::new(start, start + 3),
            "expected a newline after the call, found 'say'; each statement goes on its own line",
        );
        assert!(out.contains("help: put each statement on its own line"), "{out}");
        assert!(!out.contains("help: ;"), "{out}");
    }

    #[test]
    fn cli_messages_are_truncated_like_diagnostics() {
        let huge = "a".repeat(100_000);
        let out = truncate_message(&format!("unknown target: {huge} (use win-x64)"));
        assert!(out.len() < 2048, "message too large: {}", out.len());
        assert!(out.contains("..."), "{out}");
    }
}
