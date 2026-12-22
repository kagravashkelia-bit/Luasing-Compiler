use std::env;
use std::path::{Path, PathBuf};
use std::process;

use luasing::{compile_file_with_warnings, Target, VERSION};
const HELP: &str = concat!(
    "Luasing compiler (lsgc) ",
    env!("CARGO_PKG_VERSION"),
    "\n",
    "Native x86-64 compiler for the Luasing language.\n\n",
    "USAGE:\n",
    "  lsgc <file.lsg> [options]\n\n",
    "OPTIONS:\n",
    "  -o <path>              Output executable path.\n",
    "  --target <target>      win-x64, linux-x64, uefi-x64 or native.\n",
    "                         Default: the OS lsgc runs on (native).\n",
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
);

#[derive(Debug)]
struct Options {
    input: PathBuf,
    output: Option<PathBuf>,
    target: Target,
    triton: bool,
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        print!("{HELP}");
        return;
    }
    if args.iter().any(|a| a == "-V" || a == "--version") {
        println!("lsgc {VERSION}");
        return;
    }
    let opts = match parse_args(&args) {
        Ok(Some(o)) => o,
        Ok(None) => {
            print!("{HELP}");
            process::exit(2);
        }
        Err(e) => fail(&e, 2),
    };
    let output = opts
        .output
        .clone()
        .unwrap_or_else(|| default_output(&opts.input, opts.target));
    if opts.input.is_dir() {
        fail(
            &format!(
                "{} is a directory, not a .lsg source file",
                opts.input.display()
            ),
            2,
        );
    }
    if same_file(&opts.input, &output) {
        fail("the output cannot be the same file as the input", 2);
    }
    match compile_file_with_warnings(&opts.input, &output, opts.target, opts.triton) {
        Ok(warnings) => {
            for w in warnings {
                eprintln!("warning: {w}");
            }
        }
        Err(e) => {
            eprintln!("error: {e}");
            process::exit(1);
        }
    }
    let _ = opts.triton;
    let size = std::fs::metadata(&output).map(|m| m.len()).unwrap_or(0);
    println!(
        "compiled {} -> {} ({} bytes, {})",
        opts.input.display(),
        output.display(),
        size,
        target_name(opts.target)
    );
}

fn parse_args(args: &[String]) -> Result<Option<Options>, String> {
    if args.is_empty() {
        return Ok(None);
    }
    let mut input: Option<PathBuf> = None;
    let mut output: Option<PathBuf> = None;
    let mut target: Option<Target> = None;
    let mut triton = false;
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        match arg.as_str() {
            "-o" | "--output" => {
                i += 1;
                let value = args.get(i).ok_or("missing path after -o")?;
                if output.replace(PathBuf::from(value)).is_some() {
                    return Err("option -o was specified twice".to_string());
                }
            }
            "--target" => {
                i += 1;
                let value = args.get(i).ok_or("missing target after --target")?;
                target = Some(parse_target(value)?);
            }
            "--triton" => {
                triton = true;
            }
            _ if arg.starts_with("--target=") => {
                target = Some(parse_target(&arg["--target=".len()..])?);
            }
            _ if arg.starts_with('-') => {
                return Err(format!("unknown option: {arg}"));
            }
            _ => {
                if input.replace(PathBuf::from(arg)).is_some() {
                    return Err("only one input file can be compiled at a time".to_string());
                }
            }
        }
        i += 1;
    }
    let input = input.ok_or("missing input file")?;
    let target = match target {
        Some(t) => t,
        None => Target::host().ok_or_else(|| {
            "cannot detect the host operating system; pass --target (win-x64, linux-x64 or uefi-x64)"
                .to_string()
        })?,
    };
    Ok(Some(Options {
        input,
        output,
        target,
        triton,
    }))
}

fn parse_target(value: &str) -> Result<Target, String> {
    Target::parse(value)
        .ok_or_else(|| format!("unknown target: {value} (use win-x64, linux-x64 or uefi-x64)"))
}

fn default_output(input: &Path, target: Target) -> PathBuf {
    input.with_extension(target.default_output_extension())
}

fn target_name(target: Target) -> &'static str {
    target.name()
}

fn same_file(input: &Path, output: &Path) -> bool {
    if input == output {
        return true;
    }
    let Ok(input) = std::fs::canonicalize(input) else {
        return false;
    };
    let output_norm = if output.exists() {
        std::fs::canonicalize(output).ok()
    } else {
        let parent = output
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        std::fs::canonicalize(parent)
            .ok()
            .and_then(|p| output.file_name().map(|name| p.join(name)))
    };
    output_norm.map(|o| o == input).unwrap_or(false)
}

fn fail(message: &str, code: i32) -> ! {
    eprintln!("error: {message}");
    eprintln!("use lsgc --help for usage");
    process::exit(code)
}
