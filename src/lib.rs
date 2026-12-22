//! Luasing compiler library.
//!
//! The compiler is deliberately dependency-free. It parses a `.lsg` source file,
//! type-checks it while emitting x86-64 code, and writes a self-contained PE64
//! (Windows / UEFI) or ELF64 (Linux) image. No external assembler, linker or
//! runtime is required to compile.

pub mod asm;
pub mod ast;
pub mod codegen;
pub mod diag;
pub mod elf;
pub mod lexer;
pub mod parser;
pub mod pe;
pub mod runtime;
pub mod stdlib;

use std::path::Path;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    WinX64,
    UefiX64,
    LinuxX64,
}

impl Target {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "native" => Self::host(),
            "win-x64" | "windows" => Some(Target::WinX64),
            "uefi-x64" | "uefi" | "baremetal" | "bare-metal" => Some(Target::UefiX64),
            "linux-x64" | "linux" | "elf" => Some(Target::LinuxX64),
            _ => None,
        }
    }

    /// The target matching the operating system lsgc itself runs on, used
    /// when `--target` is omitted.
    pub fn host() -> Option<Self> {
        if cfg!(target_os = "windows") {
            Some(Target::WinX64)
        } else if cfg!(target_os = "linux") {
            Some(Target::LinuxX64)
        } else {
            None
        }
    }

    pub fn default_output_extension(self) -> &'static str {
        match self {
            Target::WinX64 => "exe",
            Target::UefiX64 => "efi",
            Target::LinuxX64 => "",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Target::WinX64 => "win-x64",
            Target::UefiX64 => "uefi-x64",
            Target::LinuxX64 => "linux-x64",
        }
    }
}

/// Compile one source buffer completely in memory. On success the returned
/// bytes are a ready-to-run executable image.
pub fn compile_source(source: &str, target: Target, triton: bool) -> Result<Vec<u8>, String> {
    compile_source_with_warnings(source, target, triton).map(|(image, _)| image)
}

/// Compile one source buffer and also return the non-fatal diagnostics
/// (for example deprecation warnings).
pub fn compile_source_with_warnings(
    source: &str,
    target: Target,
    triton: bool,
) -> Result<(Vec<u8>, Vec<String>), String> {
    if source.len() > 8 * 1024 * 1024 {
        return Err(crate::diag::format_error(
            source,
            crate::diag::Span::new(0, 0),
            "source file exceeds the 8 MiB limit",
        ));
    }
    let tokens = lexer::lex(source)?;
    let program = parser::parse(tokens, source)?;
    codegen::compile_with_warnings(program, source, target, triton)
}

/// Compile a file into an output path. The output is only written after a
/// complete, successful compilation.
pub fn compile_file(
    input: &Path,
    output: &Path,
    target: Target,
    triton: bool,
) -> Result<(), String> {
    compile_file_with_warnings(input, output, target, triton).map(|_| ())
}

/// Compile a file into an output path and return the non-fatal warnings.
pub fn compile_file_with_warnings(
    input: &Path,
    output: &Path,
    target: Target,
    triton: bool,
) -> Result<Vec<String>, String> {
    let metadata = std::fs::metadata(input)
        .map_err(|e| format!("could not read {}: {e}", input.display()))?;
    if metadata.is_dir() {
        return Err(format!(
            "{} is a directory, not a .lsg source file",
            input.display()
        ));
    }
    const MAX_SOURCE: u64 = 8 * 1024 * 1024;
    if metadata.len() > MAX_SOURCE {
        return Err(format!(
            "{}: source file exceeds the 8 MiB limit",
            input.display()
        ));
    }
    let file = std::fs::File::open(input)
        .map_err(|e| format!("could not read {}: {e}", input.display()))?;
    use std::io::Read;
    let mut bytes = Vec::new();
    file.take(MAX_SOURCE + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("could not read {}: {e}", input.display()))?;
    if bytes.len() as u64 > MAX_SOURCE {
        return Err(format!(
            "{}: source file exceeds the 8 MiB limit",
            input.display()
        ));
    }
    let source = String::from_utf8(bytes)
        .map_err(|_| format!("{} is not valid UTF-8", input.display()))?;
    let (image, warnings) = compile_source_with_warnings(&source, target, triton)?;
    // Write to a temporary file in the destination directory, then rename it
    // over the target so an existing output is never truncated on failure.
    let file_name = output
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "lsgc-out".to_string());
    let tmp = output.with_file_name(format!(".{file_name}.tmp-{}", std::process::id()));
    if let Err(e) = std::fs::write(&tmp, &image) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("could not write {}: {e}", output.display()));
    }
    #[cfg(unix)]
    if target == Target::LinuxX64 {
        use std::os::unix::fs::PermissionsExt;
        let result = std::fs::metadata(&tmp)
            .map_err(|e| format!("could not inspect {}: {e}", output.display()))
            .and_then(|m| {
                let mut permissions = m.permissions();
                permissions.set_mode(0o755);
                std::fs::set_permissions(&tmp, permissions).map_err(|e| {
                    format!(
                        "could not set executable permissions on {}: {e}",
                        output.display()
                    )
                })
            });
        if let Err(e) = result {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
    }
    if let Err(e) = std::fs::rename(&tmp, output) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("could not write {}: {e}", output.display()));
    }

    Ok(warnings)
}
