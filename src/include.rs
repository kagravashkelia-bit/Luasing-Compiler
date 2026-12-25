//! C-style headers for Luasing: textual inclusion of `.lsgh` files.
//!
//! Syntax (the directive must start at column 1 and occupy the whole line):
//!
//! ```text
//! include "relative/path.lsgh"
//! include "relative/path.lsgh" as alias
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

use std::collections::{HashMap, HashSet};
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
    alias: Option<String>,
    alias_span: Span,
}

/// An `include "x.lsgh" as alias` directive: `alias` becomes another name for
/// the header's namespace in this translation unit.
pub struct IncludeAlias {
    pub name: String,
    pub namespace: String,
}

struct Expander {
    seen: HashSet<PathBuf>,
    /// Headers currently being expanded; a repeat here is a cycle, while a
    /// repeat in `seen` after the header closed is just a diamond.
    active: HashSet<PathBuf>,
    aliases: HashMap<String, String>,
    files: usize,
    root_dir: PathBuf,
    include_paths: Vec<PathBuf>,
}

/// Expand the `include` directives of `input` into one source text.
///
/// The returned text may contain generated `#line` comments; the compiler's
/// diagnostics understand them, and the lexer treats them as normal comments.
pub fn expand_file(input: &Path) -> Result<String, String> {
    expand_file_with_aliases(input).map(|(source, _)| source)
}

/// Like [`expand_file`], additionally returning the namespace aliases declared
/// with `include "x.lsgh" as alias`.
pub fn expand_file_with_aliases(input: &Path) -> Result<(String, Vec<IncludeAlias>), String> {
    expand_file_with_aliases_and_paths(input, &[])
}

/// Like [`expand_file`], additionally returning the namespace aliases declared
/// with `include "x.lsgh" as alias`.
pub fn expand_file_with_include_paths(
    input: &Path,
    include_paths: &[PathBuf],
) -> Result<String, String> {
    expand_file_with_aliases_and_paths(input, include_paths).map(|(source, _)| source)
}

/// Like [`expand_file_with_aliases`], using `include_paths` as ordered fallback
/// search directories for headers not found next to the including file.
pub fn expand_file_with_aliases_and_paths(
    input: &Path,
    include_paths: &[PathBuf],
) -> Result<(String, Vec<IncludeAlias>), String> {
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
    // Make search directories absolute once, relative to the compiler's
    // working directory. Resolution of an include then depends only on the
    // including file and these directories, never on the process cwd.
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let include_paths: Vec<PathBuf> = include_paths
        .iter()
        .map(|p| {
            if p.is_absolute() {
                p.clone()
            } else {
                cwd.join(p)
            }
        })
        .collect();
    let mut expander = Expander {
        seen: HashSet::new(),
        active: HashSet::new(),
        aliases: HashMap::new(),
        files: 1,
        root_dir,
        include_paths,
    };
    expander.seen.insert(canonical.clone());
    expander.active.insert(canonical.clone());
    let mut out = String::new();
    expander.expand_into(&canonical, &source, 0, &mut out)?;
    let aliases = expander
        .aliases
        .into_iter()
        .map(|(name, namespace)| IncludeAlias { name, namespace })
        .collect();
    Ok((out, aliases))
}

fn display_path(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let trimmed = raw
        .strip_prefix(r"\\?\")
        .or_else(|| raw.strip_prefix("//?/"))
        .unwrap_or(raw.as_ref());
    trimmed.to_string()
}

impl Expander {
    fn display(&self, path: &Path) -> String {
        let shown = display_path(path.strip_prefix(&self.root_dir).unwrap_or(path));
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
        // A `.lsgh` with a namespace or with bodyless public declarations is
        // a library interface: tell the parser to read its tasks as
        // declarations rather than as textual task bodies.
        let library_header = depth > 0 && is_library_header(source);
        if library_header {
            self.push_text(out, "__lsg_begin_header\n")?;
        }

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
        if library_header {
            self.push_text(out, "\n__lsg_end_header\n")?;
        }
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
                        // Recognise `include "x"` or `include "x" as alias`
                        // only when it is the whole line; `include` used as an
                        // identifier elsewhere is left alone.
                        let path = match tokens.get(i + 1).map(|t| &t.kind) {
                            Some(TokenKind::Str(path)) => path.clone(),
                            _ => {
                                return Err(format_at(
                                    source,
                                    display,
                                    token.span,
                                    "an include directive is written `include \"file.lsgh\"` or `include \"file.lsgh\" as alias` on its own line",
                                ));
                            }
                        };
                        let mut alias = None;
                        let mut alias_span = token.span;
                        let mut end_index = i + 2;
                        if matches!(tokens.get(i + 2).map(|t| &t.kind), Some(TokenKind::As)) {
                            match tokens.get(i + 3).map(|t| (&t.kind, t.span)) {
                                Some((TokenKind::Ident(name), span)) => {
                                    alias = Some(name.clone());
                                    alias_span = span;
                                    end_index = i + 4;
                                }
                                _ => {
                                    return Err(format_at(
                                        source,
                                        display,
                                        token.span,
                                        "an include alias must be an identifier after `as`",
                                    ));
                                }
                            }
                        }
                        if !matches!(
                            tokens.get(end_index).map(|t| &t.kind),
                            Some(TokenKind::Newline) | Some(TokenKind::Eof) | None
                        ) {
                            return Err(format_at(
                                source,
                                display,
                                token.span,
                                "an include directive is written `include \"file.lsgh\"` or `include \"file.lsgh\" as alias` on its own line",
                            ));
                        }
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
                            alias,
                            alias_span,
                        });
                        i = end_index + 1;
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
        // Search order: next to the including file first, then each
        // --include-path in the order given. Canonicalization both proves the
        // candidate exists and gives every route to the same header one
        // identity for include-once/diamond/cycle handling.
        let mut attempted = Vec::new();
        let relative = including
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join(raw);
        attempted.push(relative.clone());
        let mut found = std::fs::canonicalize(&relative).ok();
        if found.is_none() {
            for dir in &self.include_paths {
                let candidate = dir.join(raw);
                attempted.push(candidate.clone());
                if let Ok(canonical) = std::fs::canonicalize(&candidate) {
                    found = Some(canonical);
                    break;
                }
            }
        }
        let canonical = match found {
            Some(p) => p,
            None => {
                let tried = attempted
                    .iter()
                    .map(|p| display_path(p))
                    .collect::<Vec<_>>()
                    .join(", ");
                return Err(fail(format!(
                    "could not read included header '{}'; tried: {tried}",
                    directive.path
                )));
            }
        };
        if canonical.is_dir() {
            return Err(fail(format!(
                "included path '{}' is a directory, not a .lsgh header",
                directive.path
            )));
        }
        if self.active.contains(&canonical) {
            return Err(fail(format!(
                "include cycle detected: '{}' is already being included",
                directive.path
            )));
        }
        let header = match crate::read_source_limited(&canonical) {
            Ok(header) => header,
            Err(e) => {
                return Err(fail(format!("could not read included header: {e}")));
            }
        };
        if let Some(alias) = &directive.alias {
            let Some(namespace) = header_namespace(&header) else {
                return Err(format_at(
                    source,
                    display,
                    directive.alias_span,
                    "an include alias requires a header with a namespace",
                ));
            };
            if let Some(existing) = self.aliases.get(alias) {
                if existing != &namespace {
                    return Err(format_at(
                        source,
                        display,
                        directive.alias_span,
                        &format!(
                            "include alias '{alias}' is already used for namespace '{existing}'"
                        ),
                    ));
                }
            } else {
                self.aliases.insert(alias.clone(), namespace);
            }
        }
        if !self.seen.insert(canonical.clone()) {
            // Include-once: a diamond after the header closed yields no new
            // text, but its alias is still available in this unit.
            return Ok(());
        }
        if self.files >= MAX_INCLUDE_FILES {
            self.seen.remove(&canonical);
            return Err(fail(format!(
                "too many included files (limit {MAX_INCLUDE_FILES})"
            )));
        }
        self.files += 1;
        self.active.insert(canonical.clone());
        let result = self.expand_into(&canonical, &header, depth + 1, out);
        self.active.remove(&canonical);
        result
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

/// The namespace named by the first real declaration of a header, if any.
fn header_namespace(source: &str) -> Option<String> {
    let tokens = lex(source).ok()?;
    let mut names = tokens
        .iter()
        .filter(|token| !matches!(token.kind, TokenKind::Newline | TokenKind::Eof));
    match names.next()?.kind {
        TokenKind::Ident(ref word) if word == "namespace" => match names.next()?.kind {
            TokenKind::Ident(ref name) => Some(name.clone()),
            _ => None,
        },
        _ => None,
    }
}

/// True when the first real top-level declaration of a header is `namespace`.
fn has_namespace_decl(source: &str) -> bool {
    for line in source.lines() {
        let text = line.trim();
        if text.is_empty() || text.starts_with('#') || text.starts_with("include ") {
            continue;
        }
        return text == "namespace"
            || text.starts_with("namespace ")
            || text.starts_with("namespace\t");
    }
    false
}

/// A namespace-less header is a library interface when it declares a bodyless
/// task or a global. A header that only contains task bodies keeps the old
/// textual-inclusion behavior.
fn is_library_header(source: &str) -> bool {
    if has_namespace_decl(source) {
        return true;
    }
    let lines: Vec<&str> = source.lines().collect();
    for (index, line) in lines.iter().enumerate() {
        if line.starts_with("global ") || line.starts_with("global\t") {
            return true;
        }
        let task = line.starts_with("task ") || line.starts_with("foreign task ");
        if !task {
            continue;
        }
        let next = lines[index + 1..]
            .iter()
            .map(|line| *line)
            .find(|line| !line.trim().is_empty());
        let has_body = next
            .map(|line| line.starts_with(' ') || line.starts_with('\t'))
            .unwrap_or(false);
        if !has_body {
            return true;
        }
    }
    false
}

fn line_number(source: &str, offset: usize) -> usize {
    source[..offset.min(source.len())]
        .bytes()
        .filter(|b| *b == b'\n')
        .count()
        + 1
}
