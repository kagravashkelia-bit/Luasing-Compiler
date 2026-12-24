//! Luasing compiler library.
//!
//! The compiler is deliberately dependency-free. It parses a `.lsg` source file,
//! type-checks it while emitting x86-64 code, and writes a self-contained PE64
//! (Windows / UEFI) or ELF64 (Linux) image. No external assembler, linker or
//! runtime is required to compile.

pub mod asm;
pub mod ast;
pub mod codegen;
pub mod coff_obj;
pub mod diag;
pub mod elf;
pub mod elf_obj;
pub mod header;
pub mod include;
pub mod lexer;
pub mod modules;
pub mod parser;
pub mod pe;
pub mod runtime;
pub mod stdlib;

use std::path::{Path, PathBuf};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Maximum number of `warning:` lines the CLI prints for one compilation.
/// Further distinct warnings are summarised in a single `... and K more
/// warnings` line, so stderr stays bounded no matter how large the source is.
pub const MAX_WARNINGS: usize = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    WinX64,
    UefiX64,
    LinuxX64,
    /// Freestanding x86-64: no OS, no firmware, no console. Object mode only
    /// (`--emit-object`); `baremetal` and `bare-metal` are aliases of this
    /// target (they used to alias `uefi-x64` before 0.6.0).
    BaremetalX64,
}

impl Target {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "native" => Self::host(),
            "win-x64" | "windows" => Some(Target::WinX64),
            "uefi-x64" | "uefi" => Some(Target::UefiX64),
            "linux-x64" | "linux" | "elf" => Some(Target::LinuxX64),
            "baremetal-x64" | "baremetal" | "bare-metal" => Some(Target::BaremetalX64),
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
            Target::BaremetalX64 => "o",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Target::WinX64 => "win-x64",
            Target::UefiX64 => "uefi-x64",
            Target::LinuxX64 => "linux-x64",
            Target::BaremetalX64 => "baremetal-x64",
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
    let source = strip_utf8_bom(source);
    if source.len() > 8 * 1024 * 1024 {
        return Err(crate::diag::format_error(
            source,
            crate::diag::Span::new(0, 0),
            "source file exceeds the 8 MiB limit",
        ));
    }
    if target == Target::BaremetalX64 {
        return Err(crate::diag::format_error(
            source,
            crate::diag::Span::new(0, 0),
            "the baremetal-x64 target only produces relocatable objects, never a direct executable; compile with: lsgc <file.lsg> --target baremetal-x64 --emit-object -o kernel.o",
        ));
    }
    let tokens = lexer::lex(source)?;
    let program = parser::parse(tokens, source)?;
    parser::check_direct_mode(&program, source, target)?;
    codegen::compile_with_warnings(program, source, target, triton)
}

/// Compile one source buffer into a relocatable object (`--emit-object`).
/// Boundary declarations (`export task`, `foreign task`) are allowed here
/// instead of being rejected as in direct mode.
pub fn compile_object_source(
    source: &str,
    target: Target,
    triton: bool,
) -> Result<Vec<u8>, String> {
    compile_object_source_with_warnings(source, target, triton).map(|(o, _)| o)
}

/// Compile one source buffer into a relocatable object and also return the
/// non-fatal diagnostics.
pub fn compile_object_source_with_warnings(
    source: &str,
    target: Target,
    triton: bool,
) -> Result<(Vec<u8>, Vec<String>), String> {
    let source = strip_utf8_bom(source);
    if source.len() > 8 * 1024 * 1024 {
        return Err(crate::diag::format_error(
            source,
            crate::diag::Span::new(0, 0),
            "source file exceeds the 8 MiB limit",
        ));
    }
    let tokens = lexer::lex(source)?;
    let program = parser::parse(tokens, source)?;
    codegen::compile_object(program, source, target, triton)
}

fn compile_paths_bytes(
    paths: &[PathBuf],
    target: Target,
    triton: bool,
    object: bool,
    include_paths: &[PathBuf],
) -> Result<(Vec<u8>, Vec<String>), String> {
    let (program, source) = modules::prepare_with_include_paths(paths, include_paths)?;
    if object {
        codegen::compile_object(program, &source, target, triton)
    } else {
        parser::check_direct_mode(&program, &source, target)?;
        codegen::compile_with_warnings(program, &source, target, triton)
    }
}

/// Compile one or more `.lsg` inputs into an executable at `output`.
pub fn compile_files(
    inputs: &[PathBuf],
    output: &Path,
    target: Target,
    triton: bool,
) -> Result<(), String> {
    compile_files_with_warnings(inputs, output, target, triton).map(|_| ())
}

/// Compile one or more `.lsg` inputs into an executable and return warnings.
pub fn compile_files_with_warnings(
    inputs: &[PathBuf],
    output: &Path,
    target: Target,
    triton: bool,
) -> Result<Vec<String>, String> {
    compile_files_with_include_paths(inputs, output, target, triton, &[])
}

/// Compile one or more `.lsg` inputs using ordered header search directories.
pub fn compile_files_with_include_paths(
    inputs: &[PathBuf],
    output: &Path,
    target: Target,
    triton: bool,
    include_paths: &[PathBuf],
) -> Result<Vec<String>, String> {
    let (image, warnings) =
        compile_paths_bytes(inputs, target, triton, false, include_paths)?;
    write_output_atomic(output, &image, target == Target::LinuxX64)?;
    Ok(warnings)
}

/// Compile one or more `.lsg` inputs into a relocatable object at `output`.
pub fn compile_object_files(
    inputs: &[PathBuf],
    output: &Path,
    target: Target,
    triton: bool,
) -> Result<Vec<String>, String> {
    compile_object_files_with_include_paths(inputs, output, target, triton, &[])
}

/// Compile one or more `.lsg` inputs to an object using header search dirs.
pub fn compile_object_files_with_include_paths(
    inputs: &[PathBuf],
    output: &Path,
    target: Target,
    triton: bool,
    include_paths: &[PathBuf],
) -> Result<Vec<String>, String> {
    let (object, warnings) =
        compile_paths_bytes(inputs, target, triton, true, include_paths)?;
    write_output_atomic(output, &object, false)?;
    Ok(warnings)
}

/// Compile a file into a relocatable object at `output`. Like the
/// executable path, the output is only written after a complete, successful
/// compilation (written atomically through a temporary file).
pub fn compile_object_file(
    input: &Path,
    output: &Path,
    target: Target,
    triton: bool,
) -> Result<Vec<String>, String> {
    compile_object_files(&[input.to_path_buf()], output, target, triton)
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
    let (image, warnings) =
        compile_paths_bytes(&[input.to_path_buf()], target, triton, false, &[])?;
    // Write to a temporary file in the destination directory, then rename it
    // over the target so an existing output is never truncated on failure.
    let file_name = output
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "lsgc-out".to_string());
    // The temporary file is created with create_new (O_EXCL / CREATE_NEW),
    // which never follows a pre-planted symlink, and its name carries a
    // random suffix from a time/pid-seeded xorshift generator instead of a
    // predictable `.name.tmp-pid`. The rename replaces the destination; if an
    // older output existed its inode and permissions are not preserved (the
    // new file gets the platform defaults, 0755 for linux-x64).
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0)
        ^ ((std::process::id() as u64) << 32)
        ^ 0x9e37_79b9_7f4a_7c15;
    let mut state = seed | 1;
    let mut tmp = None;
    let mut writer = None;
    for _ in 0..100 {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let candidate = output.with_file_name(format!(".{file_name}.tmp-{state:016x}"));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => {
                tmp = Some(candidate);
                writer = Some(file);
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("could not write {}: {e}", output.display())),
        }
    }
    let (Some(tmp), Some(mut file)) = (tmp, writer) else {
        return Err(format!(
            "could not create a temporary file next to {}",
            output.display()
        ));
    };
    use std::io::Write;
    if let Err(e) = file.write_all(&image).and_then(|_| file.flush()) {
        drop(file);
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("could not write {}: {e}", output.display()));
    }
    drop(file);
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

/// Remove a UTF-8 byte-order mark only at the very start of a source file.
/// Any BOM elsewhere is left in place so the lexer still rejects it.
fn strip_utf8_bom(source: &str) -> &str {
    source.strip_prefix('\u{feff}').unwrap_or(source)
}

/// Read a `.lsg` source file with the same limits as the executable path
/// (8 MiB, must be regular UTF-8 content).
pub(crate) fn read_source_limited(input: &Path) -> Result<String, String> {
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
    let text = String::from_utf8(bytes)
        .map_err(|_| format!("{} is not valid UTF-8", input.display()))?;
    Ok(strip_utf8_bom(&text).to_string())
}

/// Write `image` next to `output` through a unique temporary file and rename
/// it into place, so an existing output is never truncated on failure. When
/// `executable` is true (linux-x64 executables) the file gets mode 0755.
fn write_output_atomic(output: &Path, image: &[u8], executable: bool) -> Result<(), String> {
    let _ = executable;
    let file_name = output
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "lsgc-out".to_string());
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0)
        ^ ((std::process::id() as u64) << 32)
        ^ 0x9e37_79b9_7f4a_7c15;
    let mut state = seed | 1;
    let mut tmp = None;
    let mut writer = None;
    for _ in 0..100 {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let candidate = output.with_file_name(format!(".{file_name}.tmp-{state:016x}"));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => {
                tmp = Some(candidate);
                writer = Some(file);
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("could not write {}: {e}", output.display())),
        }
    }
    let (Some(tmp), Some(mut file)) = (tmp, writer) else {
        return Err(format!(
            "could not create a temporary file next to {}",
            output.display()
        ));
    };
    use std::io::Write;
    if let Err(e) = file.write_all(image).and_then(|_| file.flush()) {
        drop(file);
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("could not write {}: {e}", output.display()));
    }
    drop(file);
    #[cfg(unix)]
    if executable {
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
    Ok(())
}
