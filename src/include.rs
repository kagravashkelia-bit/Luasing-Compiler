//! C-style headers for Luasing: textual inclusion of `.lsgh` files.
//!
//! Syntax (the directive must start at column 1 and occupy the whole line):
//!
//! ```text
//! include "relative/path.lsgh"
//! ```
//!
//! Paths are resolved relative to the directory of the *including* file and
//! must have the `.lsgh` extension. A file is included at most once per
//! translation unit, so diamond graphs and cycles terminate without the need
//! for include guards. Includes are only available when compiling from a
//! file: a pathless `compile_source` buffer has no base directory.
//!
//! The expanded source is annotated with `#line N "file"` comments. The
//! lexer ignores them, and `diag::format_error` uses them to report original
//! file names and line numbers.

use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

use crate::diag::{format_error, Span};
use crate::lexer::{lex, Token, TokenKind};

const MAX_INCLUDE_DEPTH: usize = 32;
const MAX_INCLUDE_FILES: usize = 256;
const MAX_EXPANDED_BYTES: usize = 8 * 1024 * 1024;

struct Directive {
    start: usize,
    end: usize,
    line: usize,
    path: String,
    path_span: Span,
}

struct Expander {
    seen: HashSet<PathBuf>,
    files: usize,
    root_dir: PathBuf,
}

/// Expand the `include` directives of `input` into one source text.
///
/// The returned text may contain generated `#line` comments; the compiler's
/// diagnostics understand them, and the lexer treats them as normal comments.
pub fn expand_file(input: &Path) -> Result<String, String> {
    let canonical = std::fs::canonicalize(input)
        .map_err(|e| format!("could not read {}: {e}", input.display()))?;
    if canonical.is_dir() {
        return Err(format!(
            "{} is a directory, not a .lsg source file",
            input.display()
        ));
    }
    let root_dir = canonical
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."));
    let source = crate::read_source_limited(&canonical)?;
    let mut expander = Expander {
        seen: HashSet::new(),
        files: 1,
        root_dir,
    };
    expander.seen.insert(canonical.clone());
    let mut out = String::new();
    expander.expand_into(&canonical, &source, 0, &mut out)?;
    Ok(out)
}

impl Expander {
    fn display(&self, path: &Path) -> String {
        let shown = path
            .strip_prefix(&self.root_dir)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/");
        if shown.is_empty() {
            "source.lsg".to_string()
        } else {
            shown
        }
    }

    fn expand_into(
        &mut self,
        path: &Path,
        source: &str,
        depth: usize,
        out: &mut String,
    ) -> Result<(), String> {
        let display = self.display(path);
        self.push_marker(out, 1, &display)?;

        // A file that does not lex cannot contain a valid directive; leave it
        // intact so the normal compiler reports the lexical error with its
        // line number.
        let tokens = match lex(source) {
            Ok(tokens) => tokens,
            Err(_) => {
                self.push_text(out, source)?;
                return Ok(());
            }
        };
        let directives = self.find_directives(source, &tokens, &display)?;

        let mut cursor = 0usize;
        for directive in directives {
            self.push_text(out, &source[cursor..directive.start])?;
            self.include_one(path, &directive, depth, source, &display, out)?;
            self.push_marker(out, directive.line + 1, &display)?;
            cursor = directive.end;
        }
        self.push_text(out, &source[cursor..])?;
        Ok(())
    }

    fn find_directives(
        &self,
        source: &str,
        tokens: &[Token],
        display: &str,
    ) -> Result<Vec<Directive>, String> {
        let mut directives = Vec::new();
        let mut at_line_start = true;
        let mut i = 0usize;
        while i < tokens.len() {
            let token = &tokens[i];
            match &token.kind {
                TokenKind::Newline => {
                    at_line_start = true;
                    i += 1;
                    continue;
                }
                TokenKind::Eof => break,
                _ => {}
            }
            if at_line_start {
                if let TokenKind::Ident(name) = &token.kind {
                    if name == "include" {
                        // Recognise `include "x"` only when it is the whole
                        // line; `include` used as an identifier elsewhere is
                        // left alone.
                        let path = match tokens.get(i + 1).map(|t| &t.kind) {
                            Some(TokenKind::Str(path))
                                if matches!(
                                    tokens.get(i + 2).map(|t| &t.kind),
                                    Some(TokenKind::Newline) | Some(TokenKind::Eof) | None
                                ) =>
                            {
                                path.clone()
                            }
                            _ => {
                                return Err(format_at(
                                    source,
                                    display,
                                    token.span,
                                    "an include directive is written `include \"file.lsgh\"` on its own line",
                                ));
                            }
                        };
                        let line = line_number(source, token.span.start);
                        let line_start = source[..token.span.start]
                            .rfind('\n')
                            .map(|p| p + 1)
                            .unwrap_or(0);
                        if token.span.start != line_start {
                            return Err(format_at(
                                source,
                                display,
                                token.span,
                                "an include directive must start at the beginning of the line (top level)",
                            ));
                        }
                        let line_end = source[token.span.start..]
                            .find('\n')
                            .map(|p| token.span.start + p + 1)
                            .unwrap_or(source.len());
                        let path_token = &tokens[i + 1];
                        directives.push(Directive {
                            start: line_start,
                            end: line_end,
                            line,
                            path,
                            path_span: path_token.span,
                        });
                        i += 3;
                        at_line_start = true;
                        continue;
                    }
                }
            }
            at_line_start = false;
            i += 1;
        }
        Ok(directives)
    }

    fn include_one(
        &mut self,
        including: &Path,
        directive: &Directive,
        depth: usize,
        source: &str,
        display: &str,
        out: &mut String,
    ) -> Result<(), String> {
        let fail = |message: String| format_at(source, display, directive.path_span, &message);
        if depth >= MAX_INCLUDE_DEPTH {
            return Err(fail(format!(
                "include nesting exceeds the limit of {MAX_INCLUDE_DEPTH} files"
            )));
        }
        let raw = Path::new(&directive.path);
        if raw.is_absolute()
            || raw
                .components()
                .any(|c| matches!(c, Component::Prefix(_) | Component::RootDir))
        {
            return Err(fail(
                "include paths must be relative to the including file".to_string(),
            ));
        }
        let is_header = raw
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("lsgh"))
            .unwrap_or(false);
        if !is_header {
            return Err(fail("include paths must name a .lsgh header".to_string()));
        }
        let resolved = including
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join(raw);
        let canonical = match std::fs::canonicalize(&resolved) {
            Ok(p) => p,
            Err(_) => {
                return Err(fail(format!(
                    "could not read included header '{}'",
                    directive.path
                )))
            }
        };
        if canonical.is_dir() {
            return Err(fail(format!(
                "included path '{}' is a directory, not a .lsgh header",
                directive.path
            )));
        }
        if !self.seen.insert(canonical.clone()) {
            // Include-once: a diamond or a cycle simply yields no new text.
            return Ok(());
        }
        if self.files >= MAX_INCLUDE_FILES {
            self.seen.remove(&canonical);
            return Err(fail(format!(
                "too many included files (limit {MAX_INCLUDE_FILES})"
            )));
        }
        self.files += 1;
        let header = match crate::read_source_limited(&canonical) {
            Ok(header) => header,
            Err(e) => {
                self.seen.remove(&canonical);
                return Err(fail(format!("could not read included header: {e}")));
            }
        };
        if let Err(e) = self.expand_into(&canonical, &header, depth + 1, out) {
            return Err(e);
        }
        Ok(())
    }

    fn push_marker(&self, out: &mut String, line: usize, file: &str) -> Result<(), String> {
        if !out.is_empty() && !out.ends_with('\n') {
            self.push_text(out, "\n")?;
        }
        let marker = format!("#line {line} \"{}\"\n", file.replace('"', "'"));
        self.push_text(out, &marker)
    }

    fn push_text(&self, out: &mut String, text: &str) -> Result<(), String> {
        if out.len() + text.len() > MAX_EXPANDED_BYTES {
            return Err("include expansion exceeds the 8 MiB source limit".to_string());
        }
        out.push_str(text);
        Ok(())
    }
}

/// Format an error against a single not-yet-expanded file, with its `#line`
/// marker so the diagnostics show this header's name and line.
fn format_at(source: &str, display: &str, span: Span, message: &str) -> String {
    let marker = format!("#line 1 \"{}\"\n", display.replace('"', "'"));
    let offset = marker.len();
    format_error(
        &(marker + source),
        Span::new(span.start + offset, span.end + offset),
        message,
    )
}

fn line_number(source: &str, offset: usize) -> usize {
    source[..offset.min(source.len())]
        .bytes()
        .filter(|b| *b == b'\n')
        .count()
        + 1
}
