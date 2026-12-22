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
    let start = clamp_to_char_boundary(source, span.start.min(source.len()));
    let end = clamp_to_char_boundary(source, span.end.max(start).min(source.len()));
    let mut line_no = 1usize;
    let mut line_start = 0usize;
    for (i, ch) in source.char_indices() {
        if i >= start {
            break;
        }
        if ch == '\n' {
            line_no += 1;
            line_start = i + 1;
        }
    }
    let line_end = source[line_start..]
        .find('\n')
        .map(|n| line_start + n)
        .unwrap_or(source.len());
    let line = &source[line_start..line_end];
    let col = source[line_start..start].chars().count() + 1;
    let mark_len = source[start..end].chars().count().max(1);
    // Window of about 120 characters around the error, with ellipses when the
    // line is longer. Never dump a multi-megabyte line into a diagnostic.
    const WINDOW: usize = 120;
    let line_chars = line.chars().count();
    let col0 = (col - 1).min(line_chars);
    let mut vis_start = 0usize;
    let mut prefix_dots = false;
    let mut suffix_dots = false;
    if line_chars > WINDOW {
        if col0 <= 50 {
            vis_start = 0;
            suffix_dots = true;
        } else if col0 + 50 >= line_chars {
            vis_start = line_chars - WINDOW;
            prefix_dots = true;
        } else {
            vis_start = col0 - 50;
            prefix_dots = true;
            suffix_dots = true;
        }
    }
    let take_n = (line_chars - vis_start).min(WINDOW);
    let mut visible_line = String::new();
    if prefix_dots {
        visible_line.push_str("...");
    }
    visible_line.extend(line.chars().skip(vis_start).take(take_n));
    if suffix_dots {
        visible_line.push_str("...");
    }
    let prefix_cols = if prefix_dots { 3 } else { 0 };
    let display_col = prefix_cols + col0.saturating_sub(vis_start) + 1;
    let visible_len = visible_line.chars().count();
    let display_col = display_col.min(visible_len.saturating_add(1));
    let room = visible_len
        .saturating_sub(display_col.saturating_sub(1))
        .max(1);
    let carets = mark_len.min(40).min(room);
    let gutter = line_no.to_string().len().max(3);
    let pad = " ".repeat(gutter);
    let mut out = String::new();
    out.push_str(message);
    out.push('\n');
    out.push_str(&format!("  --> line {line_no}, column {col}\n"));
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
    // "use 'make' to declare a variable" on the token `let`.
    if let Some(token) = token {
        if let Some(hint) = crate::lexer::old_keyword_hint(token) {
            if let Some(replacement) = first_quoted(hint) {
                return Some(format!("replace `{token}` with `{replacement}`"));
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

    if lower.starts_with("unknown function:") {
        if let Some(replacement) = quoted {
            return Some(format!("use `{replacement}` instead"));
        }
        if let Some(name) = closest_name(source, token) {
            return Some(format!("did you mean `{name}`?"));
        }
        let name = message
            .split_once("unknown function:")
            .map(|(_, n)| n.trim())
            .filter(|n| !n.is_empty())
            .unwrap_or("the function");
        return Some(format!(
            "define `task {name}(...)` before calling it, or check the spelling"
        ));
    }

    if lower.starts_with("expected ") && lower.contains(", found ") {
        let found = lower.split_once(", found ").map(|(_, f)| f).unwrap_or("");
        let found = found.split_whitespace().next().unwrap_or(found);
        return Some(match found {
            "end of file" | "eof" => {
                "the file ends too early: close the block with `end` or finish the expression"
                    .to_string()
            }
            "newline" => "the line ends too early: finish the statement on one line".to_string(),
            "end" => "the block ends too early: add the missing code before `end`".to_string(),
            _ => format!("remove or replace `{found}` with the expected syntax"),
        });
    }
    if lower.contains("expected") && lower.contains("but got") {
        let expected = word_after(&lower, "expected ");
        let got = word_after(&lower, "but got ");
        return match (expected, got) {
            (Some(expected), Some(got)) => Some(format!(
                "change this value to type '{expected}', or change the declared type to '{got}'"
            )),
            _ => Some("change the value or the type annotation so both sides match".to_string()),
        };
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
    if lower.contains("nul") {
        return Some("use a `bytes[N]` buffer for binary data instead of `text`".to_string());
    }
    if lower.contains("braces are not used") {
        return Some("remove the braces and close the block with `end`".to_string());
    }
    if lower.contains("semicolons are not used") {
        return Some("remove the `;` and keep one statement per line".to_string());
    }
    if lower.contains("unexpected character") {
        return match token {
            Some(token) => Some(format!("remove or replace the character `{token}`")),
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
        return Some("rename it; built-in names cannot be redefined".to_string());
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

fn word_after<'a>(message: &'a str, marker: &str) -> Option<&'a str> {
    let rest = message.split_once(marker)?.1;
    let end = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(rest.len());
    let word = &rest[..end];
    if word.is_empty() {
        None
    } else {
        Some(word)
    }
}

fn short(text: &str) -> Option<&str> {
    if text.is_empty() || text.len() > 40 {
        None
    } else {
        Some(text)
    }
}

/// Closest identifier already present in the source, used for typo hints on
/// unknown function names.
fn closest_name(source: &str, needle: Option<&str>) -> Option<String> {
    let needle = needle?;
    if needle.len() < 3 {
        return None;
    }
    let mut best: Option<(&str, usize)> = None;
    let mut seen = std::collections::HashSet::new();
    for word in source.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')) {
        if word.len() < 3 || word == needle || !seen.insert(word) {
            continue;
        }
        if word.len().abs_diff(needle.len()) > 2 {
            continue;
        }
        let distance = levenshtein(needle, word);
        if distance <= 2 && best.map(|(_, d)| distance < d).unwrap_or(true) {
            best = Some((word, distance));
        }
    }
    best.map(|(word, _)| word.to_string())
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
}
