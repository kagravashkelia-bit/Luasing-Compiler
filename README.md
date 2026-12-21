# Luasing

Luasing (`lsgc`) is a Rust compiler for the Luasing language. It compiles `.lsg` source files to native x86-64 executables without an external assembler or linker: it generates PE32+ images for Windows/UEFI or ELF64 images for Linux. The Rust project uses no external crates.

## Contents

- [Project status](#project-status)
- [Building the compiler](#building-the-compiler)
- [Compiling a program](#compiling-a-program)
- [Targets](#targets)
- [Basic syntax](#basic-syntax)
- [Types and arrays](#types-and-arrays)
- [Builtins](#builtins)
- [Tests](#tests)
- [Known limitations](#known-limitations)

## Project status

The repository includes a compiler, examples, and test suites for Windows, Linux, and UEFI. This environment has verified:

- `cargo build --release`: successful.
- Compilation and execution of `examples/hola.lsg` with the release binary: output `hello, world` and `2 + 3 = 5`.

No overall passed-test count is included because no single final suite and reproduced summary were run in this session.

## Building the compiler

Requirements: Rust/Cargo and, for running or testing targets, tools appropriate to the host system.

From the repository root:

```powershell
cargo build --release
```

The generated executable is under `target/release` (for example, `target/release/lsgc.exe` on Windows). To run through Cargo without first creating a persistent binary:

```powershell
cargo run --release -- examples/hola.lsg -o hola.exe
```

## Compiling a program

```text
lsgc <source.lsg> [options]
```

Implemented options:

- `-o <path>`: output path.
- `--output <path>`: equivalent to `-o`.
- `--target <target>`: `win-x64`, `linux-x64`, or `uefi-x64`. When omitted, the compiler uses the recognized host operating system.
- `--triton`: enables additional optimizations.
- `-h`, `--help`: shows help.
- `-V`, `--version`: shows the version.

Examples:

```powershell
lsgc examples/hola.lsg -o hola.exe
lsgc examples/hola.lsg --target linux-x64 -o hola
lsgc examples/arranque.lsg --target uefi-x64 -o arranque.efi
lsgc examples/hola.lsg --triton -o hola.exe
```

If `-o` is omitted, the output uses the target's default extension: `.exe` for Windows, `.efi` for UEFI, and no suffix for Linux.

## Targets

| Target | Format | Use | Notable support |
|---|---|---|---|
| `win-x64` | PE32+ console | 64-bit Windows | APIs available through the emitted runtime, including file operations and the Windows vault example. |
| `linux-x64` | Static syscall-based ELF64 | 64-bit Linux | No libc in the generated executable. |
| `uefi-x64` | PE32+ UEFI application | UEFI firmware | Entry point and UEFI services emitted by the compiler. |

The target parser also accepts `native` and selects a compatible host. The main help text lists `win-x64`, `linux-x64`, and `uefi-x64` explicitly and may not display `native` in that option summary.

## Basic syntax

Luasing uses functions, type-prefixed declarations, and blocks terminated by `end`. Only `#` is supported for single-line comments; `//` and `--` are not valid comments.

```lsg
# Example
fn main()
    println("hello, world")
    print("2 + 3 = ")
    println(2 + 3)
end
```

Functions with parameters and a return value:

```lsg
fn add(a: integer, b: integer) -> integer
    return a + b
end

fn main()
    println(add(2, 3))
end
```

Available flow control: `if`/`else if`/`else`, `while`, `loop`, `break`, `continue`, and `return`. Declarations use explicit types in this example:

```lsg
fn main()
integer i = 0
    while i < 3
        i = i + 1
        println(i)
    end
end
```

Constants use `const` when applicable. Array parameters that are modified by a function use `mut` and may only be arrays: `mut name: bytes[N]` or `mut name: integer[N]`.

## Types and arrays

Recognized types:

- `integer`: signed 64-bit integer.
- `real`: IEEE-754 double-precision number.
- `boolean`: `true` or `false`.
- `text`: UTF-8 text.
- `bytes[N]`: stack array of bytes.
- `integer[N]`: stack array of 64-bit integers.
- `nothing`: no return value/void.

Array example:

```lsg
fn main()
integer[4] values = [10, -20, 30, 40]
bytes[16] buffer = zero
    println(values[0])
    values[1] += 5
    println(values[1])
end
```

Array literals must use compatible initialized values. `zero` requires an explicit array type in the declaration. The compiler limits `bytes[N]` to 1 MiB and `integer[N]` to 131072 elements (1 MiB of storage).

## Builtins

Available names come from the compiler runtime and may vary by target. Confirmed groups and names include:

| Group | Source builtins |
|---|---|
| Input/output | `print`, `println`, `eprint`, `eprintln`, `exit` |
| Text | `len`, `str_eq`, `concat`, `to_string`, `starts_with`, `ends_with`, `contains`, `index_of`, `substr`, `slice`, `str_cmp`, `split_into`, `parse_int` |
| Conversion/bytes | `to_text`, `len_bytes`, `to_hex`, `to_bin` |
| Arguments/process | `argc`, `arg`, `sleep`, `system` |
| Input/files | `read_line`, `read_password`, `read_file`, `write_file`, `file_exists`, `read_text`, `write_text_file`, `append_text`, `write_text` |
| Numbers | `abs`, `min`, `max` |
| Windows vault | `create_vault`, `enter_vault` |

`print` and `println` are used with text and other printable types in the examples; `eprint` and `eprintln` write to standard error. Availability depends on the target. For example, vault builtins are enabled for Windows and should not be assumed on Linux or UEFI. `src/runtime.rs` defines target support and is the reference when a call fails to compile.

## Tests

Test scripts are present under `tests/`:

- `tests/run_tests.ps1`: Windows and UEFI flow.
- `tests/run_tests_linux.sh`: Linux/WSL flow.
- Language, security, regression, benchmark, and attack cases are under `tests/`.

Example Windows invocation from PowerShell:

```powershell
powershell -ExecutionPolicy Bypass -File tests/run_tests.ps1
```

The script searches for `lsgc.exe` in the repository root or `target/x86_64-pc-windows-gnu/release`. Some cases require QEMU and EDK2 firmware at Windows-specific paths. This README should not claim a passed-test count unless the corresponding script is run and its actual summary is reproduced.

## Known limitations

- The language implementation uses stack and arrays; heap storage, structs, general pointers, and FFI are not documented as language features here.
- Threads are not included.
- Sources larger than 8 MiB are rejected.
- Functions allow at most 4 parameters, and print-like calls allow at most 4 arguments according to compiler/runtime checks.
- The vault examples use Windows CNG and should not be described as available on other targets.
- Runtime limit and runtime errors abort as traps/process exits rather than catchable exceptions.
- Excessively deep recursion or stack usage can exhaust the process stack; this is a known execution limitation.

## License

MIT, according to `Cargo.toml` and `LICENSE`.
