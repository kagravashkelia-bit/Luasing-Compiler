use std::env;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process;

use luasing::{
    compile_files_with_include_paths, compile_object_files_with_include_paths, Target,
    MAX_WARNINGS, VERSION,
};
const HELP: &str = concat!(
    "Luasing compiler (lsgc) ",
    env!("CARGO_PKG_VERSION"),
    "\n",
    "Native x86-64 compiler for the Luasing language.\n\n",
    "USAGE:\n",
    "  lsgc <file.lsg>... [options]\n\n",
    "OPTIONS:\n",
    "  -o, --output <path>    Output executable path (also --output=<path>).\n",
    "  --target <target>      win-x64, linux-x64, uefi-x64, baremetal-x64 or native.\n",
    "                         Default: the OS lsgc runs on (native).\n",
    "                         baremetal-x64 requires --emit-object.\n",
    "  --emit-object          Emit a relocatable object file (ELF .o on Linux\n",
    "                         and baremetal-x64, COFF .obj on win-x64) instead of\n",
    "                         a self-contained executable. No main is required;\n",
    "                         export/foreign task are allowed.\n",
    "  --emit-header <path>   Also write a C/C++ header for the exported tasks\n",
    "                         (luasing_init plus prototypes; ABI C v1).\n",
    "  --include-path <dir>   Add a directory after the including file's own\n",
    "                         directory when resolving include directives.\n",
    "                         Repeatable; directories are searched in order.\n",
    "  --triton               Extra optimizations. Off by default: magic-number\n",
    "                         division/remainder by a constant. Bounds checks\n",
    "                         are always preserved.\n",
    "  -h, --help             Show this help.\n",
    "  -V, --version          Show the version.\n\n",
    "EXAMPLES:\n",
    "  lsgc hello.lsg\n",
    "  lsgc vault.lsg -o vault.exe\n",
    "  lsgc hello.lsg --target linux-x64 -o hello\n",
    "  lsgc boot.lsg --target uefi-x64 -o boot.efi\n",
    "  lsgc kernel.lsg --target baremetal-x64 --emit-object -o kernel.o\n",
);

#[derive(Debug)]
struct Options {
    inputs: Vec<PathBuf>,
    output: Option<PathBuf>,
    target: Target,
    triton: bool,
    emit_object: bool,
    emit_header: Option<PathBuf>,
    include_paths: Vec<PathBuf>,
}

enum Action {
    Help,
    Version,
    Usage,
    Run(Options),
}

fn main() {
    let args: Vec<OsString> = env::args_os().skip(1).collect();
    let action = match parse_args(&args) {
        Ok(a) => a,
        Err(e) => fail(&e, 2),
    };
    let opts = match action {
        Action::Help => {
            print!("{HELP}");
            return;
        }
        Action::Version => {
            println!("lsgc {VERSION}");
            return;
        }
        Action::Usage => {
            print!("{HELP}");
            process::exit(2);
        }
        Action::Run(o) => o,
    };
    let first_input = opts.inputs[0].clone();
    let output = opts.output.clone().unwrap_or_else(|| {
        if opts.emit_object {
            default_object_output(&first_input, opts.target)
        } else {
            default_output(&first_input, opts.target)
        }
    });
    let mut seen_inputs = std::collections::HashSet::new();
    for input in &opts.inputs {
        match std::fs::metadata(input) {
            Ok(m) if m.is_dir() => fail(
                &format!(
                    "{} is a directory, not a .lsg source file",
                    input.display()
                ),
                2,
            ),
            Ok(_) => {}
            Err(e) => fail(
                &format!("could not read {}: {e}", input.display()),
                2,
            ),
        }
        let canonical = std::fs::canonicalize(input).unwrap_or_else(|_| input.clone());
        if !seen_inputs.insert(canonical.clone()) {
            fail(
                &format!(
                    "the same input file was passed more than once: {}",
                    canonical.display()
                ),
                2,
            );
        }
        if same_file(input, &output) {
            fail(
                &format!(
                    "the output {} would be the same file as the input {}; pass another path with -o (source files normally end in .lsg)",
                    output.display(),
                    input.display()
                ),
                2,
            );
        }
    }
    let compiled = if opts.emit_object {
        compile_object_files_with_include_paths(
            &opts.inputs,
            &output,
            opts.target,
            opts.triton,
            &opts.include_paths,
        )
    } else {
        compile_files_with_include_paths(
            &opts.inputs,
            &output,
            opts.target,
            opts.triton,
            &opts.include_paths,
        )
    };
    match compiled {
        Ok(warnings) => {
            // Print at most MAX_WARNINGS distinct warnings, each one bounded
            // by truncate_message, then a single count of the ones omitted:
            // a program with 30 000 deprecated comparisons cannot flood stderr.
            let total = warnings.len();
            for w in warnings.iter().take(MAX_WARNINGS) {
                eprintln!("warning: {}", luasing::diag::truncate_message(w));
            }
            if total > MAX_WARNINGS {
                eprintln!("... and {} more warnings", total - MAX_WARNINGS);
            }
        }
        Err(e) => {
            // Bound the output here too: the message can embed a path or an
            // OS error detail for an arbitrarily long `-o` value.
            eprintln!("error: {}", luasing::diag::truncate_message(&e));
            process::exit(1);
        }
    }
    if let Some(header) = &opts.emit_header {
        if opts.inputs.len() > 1 {
            fail("--emit-header requires exactly one input file", 2);
        }
        if let Err(e) = luasing::header::write_header_file_with_include_paths(
            &opts.inputs[0],
            header,
            &opts.include_paths,
        ) {
            fail(&e, 1);
        }
    }
    let _ = opts.triton;
    let size = std::fs::metadata(&output).map(|m| m.len()).unwrap_or(0);
    println!(
        "compiled {} -> {} ({} bytes, {}{})",
        opts.inputs
            .iter()
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>()
            .join(", "),
        output.display(),
        size,
        target_name(opts.target),
        if opts.emit_object { " object" } else { "" }
    );
}

fn parse_args(args: &[OsString]) -> Result<Action, String> {
    if args.is_empty() {
        return Ok(Action::Usage);
    }
    let mut inputs: Vec<PathBuf> = Vec::new();
    let mut output: Option<PathBuf> = None;
    let mut target: Option<Target> = None;
    let mut triton = false;
    let mut emit_object = false;
    let mut emit_header: Option<PathBuf> = None;
    let mut include_paths: Vec<PathBuf> = Vec::new();
    let mut help = false;
    let mut version = false;
    let mut end_of_options = false;
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        if end_of_options {
            set_input(PathBuf::from(arg), &mut inputs)?;
            i += 1;
            continue;
        }
        let Some(text) = arg.to_str() else {
            // Non-UTF-8 arguments can only be paths.
            set_input(PathBuf::from(arg), &mut inputs)?;
            i += 1;
            continue;
        };
        match text {
            "-h" | "--help" => {
                help = true;
            }
            "-V" | "--version" => {
                version = true;
            }
            "--" => {
                end_of_options = true;
            }
            "-o" | "--output" => {
                i += 1;
                let value = args.get(i).ok_or("missing path after -o")?;
                let path = PathBuf::from(value);
                let looks_like_option = path
                    .to_str()
                    .map(|v| v.starts_with('-'))
                    .unwrap_or(false);
                if path.as_os_str().is_empty() || looks_like_option {
                    return Err(
                        "missing path after -o (a path cannot start with '-')".to_string()
                    );
                }
                set_output(path, &mut output)?;
            }
            "--target" => {
                i += 1;
                let value = args.get(i).ok_or("missing target after --target")?;
                let value = value
                    .to_str()
                    .ok_or("the target name is not valid UTF-8")?;
                set_target(value, &mut target)?;
            }
            "--triton" => {
                if triton {
                    return Err("option --triton was specified twice".to_string());
                }
                triton = true;
            }
            "--emit-object" => {
                if emit_object {
                    return Err("option --emit-object was specified twice".to_string());
                }
                emit_object = true;
            }
            "--emit-header" => {
                i += 1;
                let value = args.get(i).ok_or("missing path after --emit-header")?;
                let path = PathBuf::from(value);
                if path.as_os_str().is_empty()
                    || path
                        .to_str()
                        .map(|v| v.starts_with('-'))
                        .unwrap_or(false)
                {
                    return Err(
                        "missing path after --emit-header (a path cannot start with '-')"
                            .to_string(),
                    );
                }
                if emit_header.replace(path).is_some() {
                    return Err("option --emit-header was specified twice".to_string());
                }
            }
            _ if text.starts_with("--emit-header=") => {
                let value = &text["--emit-header=".len()..];
                if value.is_empty() {
                    return Err("option --emit-header needs a non-empty path".to_string());
                }
                if emit_header.replace(PathBuf::from(value)).is_some() {
                    return Err("option --emit-header was specified twice".to_string());
                }
            }
            "--include-path" => {
                i += 1;
                let value = args.get(i).ok_or("missing directory after --include-path")?;
                let path = PathBuf::from(value);
                let looks_like_option = path
                    .to_str()
                    .map(|v| v.starts_with('-'))
                    .unwrap_or(false);
                if path.as_os_str().is_empty() || looks_like_option {
                    return Err(
                        "missing directory after --include-path (a path cannot start with '-')"
                            .to_string(),
                    );
                }
                include_paths.push(path);
            }
            _ if text.starts_with("--include-path=") => {
                let value = &text["--include-path=".len()..];
                if value.is_empty() {
                    return Err("option --include-path needs a non-empty directory".to_string());
                }
                include_paths.push(PathBuf::from(value));
            }
            _ if text.starts_with("--target=") => {
                set_target(&text["--target=".len()..], &mut target)?;
            }
            _ if text.starts_with("--output=") => {
                let value = &text["--output=".len()..];
                if value.is_empty() {
                    return Err("option --output needs a non-empty path".to_string());
                }
                set_output(PathBuf::from(value), &mut output)?;
            }
            _ if text.starts_with('-') => {
                return Err(format!("unknown option: {text}"));
            }
            _ => {
                set_input(PathBuf::from(arg), &mut inputs)?;
            }
        }
        i += 1;
    }
    // --help / --version take effect only after every argument validated.
    if help {
        return Ok(Action::Help);
    }
    if version {
        return Ok(Action::Version);
    }
    if inputs.is_empty() {
        return Err("missing input file".to_string());
    }
    let target = match target {
        Some(t) => t,
        None => Target::host().ok_or_else(|| {
            "cannot detect the host operating system; pass --target (win-x64, linux-x64, uefi-x64 or baremetal-x64)"
                .to_string()
        })?,
    };
    Ok(Action::Run(Options {
        inputs,
        output,
        target,
        triton,
        emit_object,
        emit_header,
        include_paths,
    }))
}

fn set_input(value: PathBuf, input: &mut Vec<PathBuf>) -> Result<(), String> {
    input.push(value);
    Ok(())
}

fn set_output(value: PathBuf, output: &mut Option<PathBuf>) -> Result<(), String> {
    if output.replace(value).is_some() {
        return Err("option -o was specified twice".to_string());
    }
    Ok(())
}

fn set_target(value: &str, target: &mut Option<Target>) -> Result<(), String> {
    if target.is_some() {
        return Err("option --target was specified twice".to_string());
    }
    *target = Some(parse_target(value)?);
    Ok(())
}

fn parse_target(value: &str) -> Result<Target, String> {
    Target::parse(value)
        .ok_or_else(|| format!("unknown target: {value} (use win-x64, linux-x64, uefi-x64 or baremetal-x64)"))
}

fn default_output(input: &Path, target: Target) -> PathBuf {
    input.with_extension(target.default_output_extension())
}

fn default_object_output(input: &Path, target: Target) -> PathBuf {
    let ext = if target == Target::WinX64 { "obj" } else { "o" };
    input.with_extension(ext)
}

fn target_name(target: Target) -> &'static str {
    target.name()
}

fn same_file(input: &Path, output: &Path) -> bool {
    if input == output {
        return true;
    }
    let (Ok(im), Ok(om)) = (std::fs::metadata(input), std::fs::metadata(output)) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        return im.dev() == om.dev() && im.ino() == om.ino();
    }
    #[cfg(windows)]
    {
        let _ = (im, om);
        return match (win_file_id(input), win_file_id(output)) {
            (Some(a), Some(b)) => a == b,
            _ => false,
        };
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (im, om);
        false
    }
}

fn fail(message: &str, code: i32) -> ! {
    // Bound the output like format_error does: an option value of 1 MiB
    // must not turn stderr into a megabyte dump.
    let message = luasing::diag::truncate_message(message);
    eprintln!("error: {message}");
    eprintln!("use lsgc --help for usage");
    process::exit(code)
}

#[cfg(windows)]
#[repr(C)]
struct ByHandleFileInformation {
    dw_file_attributes: u32,
    ft_creation: [u32; 2],
    ft_access: [u32; 2],
    ft_write: [u32; 2],
    dw_volume_serial_number: u32,
    n_file_size_high: u32,
    n_file_size_low: u32,
    n_number_of_links: u32,
    n_file_index_high: u32,
    n_file_index_low: u32,
}

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn CreateFileW(
        lp_file_name: *const u16,
        dw_desired_access: u32,
        dw_share_mode: u32,
        lp_security_attributes: *mut core::ffi::c_void,
        dw_creation_disposition: u32,
        dw_flags_and_attributes: u32,
        h_template_file: *mut core::ffi::c_void,
    ) -> *mut core::ffi::c_void;
    fn GetFileInformationByHandle(
        h_file: *mut core::ffi::c_void,
        lp_file_information: *mut ByHandleFileInformation,
    ) -> i32;
    fn CloseHandle(h_object: *mut core::ffi::c_void) -> i32;
}

#[cfg(windows)]
fn win_file_id(path: &Path) -> Option<(u32, u64)> {
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let handle = CreateFileW(
            wide.as_ptr(),
            0,
            7,
            core::ptr::null_mut(),
            3,
            0x0200_0000,
            core::ptr::null_mut(),
        );
        if handle as isize == -1 {
            return None;
        }
        let mut info: ByHandleFileInformation = core::mem::zeroed();
        let ok = GetFileInformationByHandle(handle, &mut info);
        CloseHandle(handle);
        if ok == 0 {
            None
        } else {
            let index = ((info.n_file_index_high as u64) << 32) | info.n_file_index_low as u64;
            Some((info.dw_volume_serial_number, index))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_matches_manifest() {
        assert_eq!(VERSION, env!("CARGO_PKG_VERSION"));
        assert_eq!(VERSION, "0.6.0");
    }
}
