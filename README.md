[![CI](https://github.com/kagravashkelia-bit/Luasing-Compiler/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/kagravashkelia-bit/Luasing-Compiler/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/kagravashkelia-bit/Luasing-Compiler)](https://github.com/kagravashkelia-bit/Luasing-Compiler/releases)
[![License](https://img.shields.io/github/license/kagravashkelia-bit/Luasing-Compiler)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-stable-orange)](https://github.com/kagravashkelia-bit/Luasing-Compiler/blob/main/Cargo.toml)

# Luasing

Luasing (`lsgc`) is a dependency-free Rust compiler for the Luasing language.
It compiles `.lsg` source files directly to native x86-64 images: PE32+ for
Windows and UEFI, static ELF64 for Linux, and freestanding `baremetal-x64`
objects for kernels with no OS underneath. In direct mode there is no LLVM,
no external assembler, no linker and no runtime.

The language has a compact, English-like syntax and low-level systems
features: typed pointers with lightweight ownership/borrow checking and
`unsafe` blocks, a heap allocator, records, unions, enums, aliases,
explicit casts, function pointers, mutable globals, Windows DLL imports,
C ABI object interop, libraries with hand-written `.lsgh` headers and
optional namespaces, and baremetal hardware access (volatile MMIO, port I/O,
interrupts) through the freestanding target.

## Contents

- [Status](#status)
- [Download](#download)
- [Quick start](#quick-start)
- [Command line](#command-line)
- [Targets](#targets)
- [Syntax](#syntax)
- [Types](#types)
- [Tasks and functions](#tasks-and-functions)
- [Records, unions, enums and aliases](#records-unions-enums-and-aliases)
- [Constants and globals](#constants-and-globals)
- [Pointers, casts and task pointers](#pointers-casts-and-task-pointers)
- [Heap and memory](#heap-and-memory)
- [Memory safety and unsafe blocks](#memory-safety-and-unsafe-blocks)
- [Foreign tasks (FFI)](#foreign-tasks-ffi)
- [Runtime traps](#runtime-traps)
- [Builtins](#builtins)
- [Tests](#tests)
- [X pass fixes (0.3.3)](#x-pass-fixes-033)
- [32-parameter ABI (0.4.0)](#32-parameter-abi-040)
- [Fixed-width integers and packed records (AA02)](#fixed-width-integers-and-packed-records-aa02)
- [C ABI v1 interop (0.5.0)](#c-abi-v1-interop-050)
- [Release 0.6.0](#release-060)
- [Limitations](#limitations)
- [License](#license)

## Status

Verified for Luasing 0.6.0:

- `cargo build --release`: successful, also with `RUSTFLAGS=-D warnings`.
- `cargo test --release`: 28 checks passed, 0 failed (27 library unit tests and
  1 binary version test).
- Linux suite (`tests/run_tests_linux.sh`): **903 checks** with a native
  `linux-x64` compiler (WSL locally, ubuntu-latest in CI); without QEMU the
  same run ends `result: 888 passed, 0 failed, 15 skipped`, the 15 skipped
  checks being the QEMU boot block, counted in the summary line.
- Windows/UEFI suite (`tests/run_tests.ps1`): **748 checks passed, 0 failed**
  with QEMU/EDK2 installed locally (0 skipped); on the GitHub `windows-latest`
  runner (no QEMU/EDK2) 746 checks pass, 0 fail and the two real UEFI boot
  checks are reported as an explicit SKIP.
- CI (`.github/workflows/ci.yml`) runs both suites on ubuntu-latest and
  windows-latest for every branch push and pull request (tag pushes run the
  Release workflow only, so a tag does not run the suites twice), builds
  with `RUSTFLAGS=-D warnings`, checking out the exact commit under test
  with `actions/checkout`. The two jobs were green on `88dad03` (v0.4.0) and
  `1cf7ee1` (v0.3.3) in the pre-migration SHA-256 repository
  (<https://github.com/kagravashkelia-bit/Luasing-Compiler-sha256/actions/runs/51254091530>
  and
  <https://github.com/kagravashkelia-bit/Luasing-Compiler-sha256/actions/runs/51250035581>).
  The workflow has `contents: read` only,
  installs the exact toolchain with `rustup` directly (no third-party
  actions: the only `uses:` steps are GitHub's own `actions/checkout`,
  `actions/upload-artifact` and `actions/download-artifact`, pinned by
  commit SHA, v7.0.1, v7.0.2 and v8.0.2 on Node 24). Job timeouts are 40 min (Linux) and 60 min (Windows). Each
  child process (compiler, CLI, program, QEMU) is started with its own
  timeout and its whole process tree is killed when it expires, and the
  Windows runner also bounds its output readers and QEMU monitor connection;
  the *sum* of the per-test timeouts is larger than the job timeout, so a
  suite that stalls test after test is stopped by the job timeout, not by the
  per-test ones. Each suite log is uploaded as an artifact on every outcome
  (`if: always()`); that upload is best-effort (`if-no-files-found: warn`)
  when a suite dies before writing its log.
- The Windows suite emits a fixed number of checks per table entry even when
  a compile fails, so its check count does not change when tests fail.
- Releases are built from their tag by `.github/workflows/release.yml`: it
  first refuses a tag that does not match the `Cargo.toml` version, runs
  both suites on the tagged commit, builds the platform assets, MSI and installer, verifies and
  smoke-tests each asset (`scripts/verify_asset.py`, `scripts/smoke_linux.sh`,
  `scripts/smoke_windows.ps1`), and publishes the platform assets, MSI and installer with
  `SHA256SUMS.txt` (see [Download](#download)). Re-running the workflow for a
  tag that is already published replaces the assets (`gh release upload
  --clobber`), deletes any asset that is not one of the seven expected files,
  publishes the release if it is still a draft (`gh release edit
  --draft=false`), rewrites the notes and then asserts that the release
  carries exactly the six assets plus `SHA256SUMS.txt`. A `gh release view`
  failure other than "release not found" (network, auth) fails the job instead
  of being taken for a missing release, and a workflow-level `concurrency`
  group serialises re-runs of the same tag without cancelling one in flight.
  The workflow itself is read-only; only the `release` job gets
  `contents: write`, and its test jobs upload their suite logs as artifacts
  on every outcome. Both the v0.3.3 run
  (<https://github.com/kagravashkelia-bit/Luasing-Compiler-sha256/actions/runs/51250699221>)
  and the v0.4.0 run
  (<https://github.com/kagravashkelia-bit/Luasing-Compiler-sha256/actions/runs/51254540676>)
  went through `gh release create`; the re-run (`--clobber`) path has not
  been exercised by a CI run yet and is verified by reading the script until
  the workflow is re-run for a published tag.
- The published v0.3.3 and v0.4.0 releases
  (<https://github.com/kagravashkelia-bit/Luasing-Compiler/releases/tag/v0.4.0>)
  hold the platform assets and `SHA256SUMS.txt`.
- Windows-only features (vault, DLL FFI, CRLF pipes, sleep clamp) run in the
  Windows suite on real Windows, both locally and on CI; Linux `.so` imports
  run in the Linux suite. The UEFI target
  compiles `tests/uefi/uefi_input.lsg`, `tests/uefi/uefi_pointers.lsg` and
  `examples/arranque.lsg` in both suites; the real QEMU/EDK2 boot of
  `uefi_input` runs in the Windows suite when QEMU is installed.
- Not covered by these checks: UEFI firmware other than OVMF/EDK2 in QEMU,
  `read_password` on a real TTY, and executing the arm64 compiler binaries on
  real arm64 hardware. The Linux arm64 asset is executed under
  `qemu-aarch64` on the ubuntu runner: the release build step installs
  `qemu-user-static` (falling back to `qemu-user`) and **fails the job** if
  no `qemu-aarch64` is available, and `scripts/smoke_linux.sh` fails rather
  than skipping when the emulator is missing (it compiles a hello program,
  which then runs natively). The Windows arm64 asset is only inspected
  statically (PE machine type and import table), never executed.

## Download

Release binaries are on the
[Releases](https://github.com/kagravashkelia-bit/Luasing-Compiler/releases) page.
Each release is produced from its tag by `.github/workflows/release.yml` with
`RUSTFLAGS=-D warnings` and the release profile (`opt-level = "z"`, LTO,
stripped), after the Linux and Windows suites passed on the same commit.

| Asset (`lsgc-<version>-...`) | Runs on | Dependencies |
|---|---|---|
| `windows-x86_64.exe` | Windows x86-64 | Windows 10 or newer. No runtime to install: built with a static CRT, it imports only `KERNEL32.dll`, `ntdll.dll`, `bcryptprimitives.dll` and `api-ms-win-core-synch-l1-2-0.dll`. No `VCRUNTIME140.dll`, no UCRT (`api-ms-win-crt-*` / `ucrtbase`), no redistributable. |
| `windows-arm64.exe` | Windows 11 on ARM64 | Same static CRT and the same four imports as the x86-64 asset. It has only been inspected statically, never executed: Windows 10 on ARM64 (1709+) is not claimed as tested. |
| `linux-x86_64` | Linux x86-64 | Static musl binary: no shared libraries and no glibc version requirement. Run `chmod +x lsgc-<version>-linux-x86_64` after downloading. |
| `linux-arm64` | Linux ARM64 | Static musl binary: no shared libraries. Run `chmod +x lsgc-<version>-linux-arm64` after downloading. |
| `windows-x86_64.msi` | Windows x86-64 | Graphical MSI installer that places `lsgc.exe` in `Program Files\Luasing`, adds it to `PATH`, and shows a progress bar, the installed version, confirmation that installation succeeded, and uninstall instructions. |
| `install.sh` | Linux x86-64 / ARM64 | Installer script that downloads the matching binary for this machine and installs `lsgc` to `~/.local/bin`. |

The Windows MSI runs a branded setup wizard with a progress page. Its final page
confirms that the installation succeeded, shows the installed version and that
`Luasing` was added to the system `PATH`, and explains how to uninstall. After
installation, open a new terminal and run `lsgc --version` to confirm the
version. The MSI also installs a **Start menu > Luasing > Desinstalar Luasing**
shortcut that removes the program, its folder and its `PATH` entry. Alternatively,
use **Settings > Apps > Installed apps > Luasing Compiler > Uninstall** (or "Apps
& features" on older Windows versions).

Every binary asset is the `lsgc` compiler. It runs natively on the platform named in
the table and emits x86-64 output for the `win-x64`, `linux-x64` and
`uefi-x64` targets; the Windows ARM64 and Linux ARM64 assets run on ARM64
hosts and compile x86-64 programs.

Every release also contains `SHA256SUMS.txt`. Verify the download before
running it:

```bash
# Linux (in the directory with the downloaded assets)
sha256sum -c SHA256SUMS.txt --ignore-missing
chmod +x lsgc-*-linux-*
./lsgc-0.6.0-linux-x86_64 --version
```

```powershell
# Windows PowerShell: compare with the matching line of SHA256SUMS.txt
Get-FileHash .\lsgc-0.6.0-windows-x86_64.exe -Algorithm SHA256
```

## Quick start

```lsg
# hello.lsg
task main()
    make x: integer = 2
    make y: integer = 3
    say("2 + 3 = ", x + y)
end
```

With a downloaded release asset (Windows):

```powershell
.\lsgc-0.6.0-windows-x86_64.exe hello.lsg -o hello.exe
.\hello.exe
```

Or on Linux (after `chmod +x lsgc-0.6.0-linux-x86_64`):

```bash
./lsgc-0.6.0-linux-x86_64 hello.lsg --target linux-x64 -o hello && ./hello
```

Or build from source (Rust 1.100.1, the toolchain CI and releases use):

```powershell
cargo build --release
target/release/lsgc.exe hello.lsg -o hello.exe
hello.exe
```

Output:

```text
2 + 3 = 5
```

## Command line

```text
lsgc <source.lsg>... [options]
```

Options:

- `-o <path>` / `--output <path>`: output file path.
- `--target <target>`: `win-x64`, `linux-x64`, `uefi-x64`, or `native`
  (defaults to the host).
- `--triton`: enables extra optimizations: constant branch and loop folding,
  unreachable-tail pruning, integer identities, magic-number signed division
  and remainder by constants, and fixed-width division and remainder by powers
  of two. Dead code is still type-checked, and index bounds checks are
  preserved.
- `--emit-object`: emit a relocatable object (`linux-x64` ELF `.o`, `win-x64`
  COFF `.obj`) instead of a self-contained executable. No `main` is required
  and `export task` / `foreign task` (no DLL) are allowed; the system linker
  resolves the symbols. A named `foreign "lib.so"` import is direct-mode only:
  object mode rejects it and asks for a plain `foreign task` plus `-l`/`-Wl`
  linker flags. `uefi-x64` is rejected.
- `--include-path <dir>`: add a directory searched for `include` headers after
  the including file's own directory. Repeatable; directories are tried in
  command-line order. `--include-path=<dir>` is also accepted.
- `-h` / `--help`, `-V` / `--version`.

If `-o` is omitted, the extension follows the target: `.exe` for Windows,
`.efi` for UEFI, no suffix for Linux (`.o` with `--emit-object`). Output is
written only after successful compilation. Several `.lsg` inputs are linked
into one program; passing the same canonical file twice is a usage error.

CLI details:

- Exit codes: `0` success; `2` usage errors (unknown/duplicate option, empty
  `--output=`, a missing, unreadable or directory input, an output path that
  would overwrite the input); `1` compilation and output-write errors.
- Every argument is validated before acting: `lsgc --help --target bogus`
  exits 2 instead of printing help, duplicate `--triton` is an error, and the
  path after `-o` cannot start with `-`.
- `lsgc foo --target linux-x64` (no `.lsg` suffix) would default the output to
  `foo` itself; it fails with a message suggesting `-o`.
- Output is written to a temporary file in the destination directory created
  with an exclusive-create (`O_EXCL`/`CREATE_NEW`) random name, then renamed
  over the target. A pre-planted symlink cannot redirect the write, and an
  existing output becomes a regular file (its old inode and permissions are
  not preserved; linux-x64 outputs are made 0755).
- Diagnostics cap identifier-like runs in messages at 64 characters plus
  `...` and every message at 1024 bytes (`diag::MAX_DIAGNOSTIC_BYTES`), so
  even a 1 MiB function name, or 40 000 short words separated by spaces or
  newlines, produces a bounded error. The same cap applies to usage errors
  from the argument parser (`unknown option`, `unknown target`, bad paths)
  and to compile errors that embed an output path, which keeps stderr under
  2 KiB for any option or path length.
- Warnings: deprecation warnings (`comparing 'boolean' with 'integer'`) are
  deduplicated per line and message, and the CLI prints at most 20 of them
  (`luasing::MAX_WARNINGS`), each capped like every other diagnostic, followed
  by a single `... and K more warnings` line. A source with 30 000 deprecated
  comparisons therefore compiles in linear time (dedup is a hash set) and
  keeps stderr under 2 KiB instead of emitting megabytes.
- Keyword hints never suggest replacing a keyword in name or type position
  (`make x: let = 5` reports a type error and lists the accepted type names);
  `read_line`/`read_password` with `bytes[1]` asks for a larger buffer
  instead of suggesting `bytes[N]`; `abs(MIN)` traps 74 with the usual
  `(line N in task ...)` suffix; a missing enum member reports
  `unknown enum value Color.b` and names the enum and the member in the
  help line.

## Targets

| Target | Format | Notes |
|---|---|---|
| `win-x64` | PE32+ console executable | Windows runtime APIs emitted by the compiler; filesystem/env/time builtins; Windows vault; foreign DLL tasks. |
| `linux-x64` | ELF64 executable | Raw Linux syscalls, no libc by default; filesystem/env/time builtins; static unless a `foreign "lib.so"` import requests a dynamic library. |
| `uefi-x64` | PE32+ UEFI application | Entry point and console services emitted by the compiler; no filesystem/process/argument/env/random/clock/vault builtins; no foreign tasks. |
| `baremetal-x64` (`baremetal`, `bare-metal`) | ELF64 relocatable object (`.o`) with `--emit-object` | Freestanding: no OS, no firmware, no console. Indexed in [docs/baremetal.md](docs/baremetal.md). **Breaking change:** before 0.6.0 `baremetal` and `bare-metal` were aliases of `uefi-x64`; they now select this freestanding target, and a direct executable is rejected with the `--emit-object` command. |

All targets support the core language: pointers, heap, records, unions, enums,
aliases, casts, task pointers, and mutable globals.

### baremetal-x64 (freestanding)

`lsgc kernel.lsg --target baremetal-x64 --emit-object -o kernel.o` emits a
relocatable ELF64 object for a kernel: no process `main`, no `luasing_init()`,
SysV wrappers for `export task`, `foreign task` symbols resolved by the
linker, a `cli; hlt` trap path and a freestanding profile that rejects the
OS/firmware builtins (`say`, `read_line`, files, environment, time, process
arguments, vault, `foreign "dll"`, heap and the hosted text arena) with a
diagnostic and a help line naming the real alternative. The audited list of
allowed pure builtins and the difference with `uefi-x64` are in
[docs/baremetal.md](docs/baremetal.md).

## Syntax

- A UTF-8 BOM at the start of a `.lsg` or `.lsgh` file is accepted and removed.
- Comments: `#` to end of line only. `//` and `/* ... */` are errors.
- Blocks end with `end`; braces and semicolons are not used.
- One statement per line.
- Functions are declared with `task`, return with `give`.
- Variables are declared with `make name: type = value`.
- `unsafe` introduces a statement block that disables the ownership/borrow
  diagnostics (see [Memory safety and unsafe blocks](#memory-safety-and-unsafe-blocks)).
  It is a reserved word and exists only as a block statement, closed by `end`.
- Conditionals use `when`, `otherwise`, and `otherwise when`.
- Loops: `while cond`, `repeat` (infinite loop), and
  `for name in start..end` (exclusive upper bound).
- `break` and `continue` work inside loops.
- `match value` with `case` arms and optional `otherwise`.
- `include "name.lsgh"` at top level and column 1 pastes a C-style header:
  paths are relative to the including file, must end in `.lsgh`, may not be
  absolute, and a diamond is expanded once (include guards are not needed),
  while a cycle is rejected. If a header is not next to the including file,
  `--include-path <dir>` adds search directories in command-line order; a
  missing header reports every path it tried. Header identity is its canonical
  path, so reaching the same file through a relative path and an include path
  includes it once. Resolution does not depend on the compiler's working
  directory. Diagnostics point at the header's own line and column. On
  Windows the reported path no longer carries the `\\?\` verbatim prefix.
  The bundled `examples/baremetal/boot.lsgh` is a working header.
  `examples/library/` is a complete namespaced library: `geometry.lsgh`
  (interface), `geometry.lsg` (implementation) and a consumer `main.lsg`,
  compiled together as separate inputs.
- A header whose first declaration is `namespace name` is a module interface:
  it may contain types, constants, globals, `foreign task` and bodyless `task`
  declarations. Compile implementations and consumers together as separate
  `.lsg` inputs; calls use `name.task` (or an unqualified `task` when only one
  included header declares it). Declarations must have exactly one matching
  implementation, signatures must agree, private tasks cannot be accessed
  through the namespace, and the linked program has exactly one `main`.
  `include "name.lsgh" as short` gives that header's namespace a second
  qualifier (`short.task`). An unqualified mention that matches more than one
  included declaration is rejected and lists the candidates; qualify it with a
  namespace or alias. A definition local to the program's own file takes
  precedence over an imported unqualified name, while the qualified form still
  reaches the library.

Old keywords (`fn`, `return`, `if`, `else`, `loop`, `var`, `variable`,
`function`) and foreign type names are rejected: in statement or type
position the error gives the current spelling, while in a name position the
word is simply reserved (no replacement is suggested).

### Reserved words and identifiers

Identifiers are ASCII only: `[A-Za-z_][A-Za-z0-9_]*` (a non-ASCII letter such
as `ñ` is an error). These words are reserved and cannot be used as names:

- Current keywords: `task`, `foreign`, `record`, `union`, `enum`, `alias`,
  `make`, `mut`, `const`, `give`, `as`, `end`, `when`, `otherwise`, `while`,
  `repeat`, `for`, `in`, `match`, `case`, `break`, `continue`, `and`, `or`,
  `not`, `unsafe`, `true`, `false`, `null`, `zero`, `sizeof`, `integer`/`int`,
  `real`/`float`/`double`, `boolean`, `text`, `bytes`, `pointer`, `nothing`.
- Dead tokens: `is`, `equal`, `less`, `greater`, `than`, `of`, `all`.
- Old keyword spellings and Spanish words (hinted only where the old word
  would make sense, otherwise "reserved word"): `let`, `var`, `variable`,
  `function`, `fn`, `funcion`, `return`, `returns`, `devuelve`, `devolver`,
  `if`, `si`, `else`, `sino`, `loop`, `repetir`, `fin`, `constante`, `como`,
  `mientras`, `salir`, `continuar`, `verdadero`, `falso`, `es`, `menor`,
  `mayor`, `todos`.
- Foreign type names: `i64`, `u64`, `i32`, `u32`, `u8`, `usize`, `bool`,
  `str`, `void`, and the Spanish `entero`, `booleano`, `texto`, `nada`.
- Built-in and prelude function names (see [Builtins](#builtins)) are
  reserved too: top-level tasks/globals/constants and also local variables,
  parameters and `for` loop variables cannot use them (`make upper: integer`
  or `make say: ...` is an error). A local can still shadow a `const` or a
  global with a normal name.

### Literals

- Numeric literals may contain `_` only between two digits (`0x_ff`, `1__2`,
  `1_`, `1_.5` and `1e_1` are errors).
- `1.` is a valid real literal; `.5` is not (write `0.5`). Leading zeros are
  plain decimal: `007` and `08` are 7 and 8 (there is no octal).
- Real literals that overflow (`1e999`) or underflow to zero with a non-zero
  mantissa (`1e-999`) are errors.
- NUL bytes are rejected anywhere in the source, and raw control characters
  (other than tab) are rejected inside text literals; write escapes such as
  `\t` or `\x1b` instead. `\0` and `\x00` cannot appear in text (use
  `bytes[N]`).
- Trailing commas are accepted in calls, record constructors, parameter
  lists, task types, array literals and `case` lists.
- Assignment targets must be lvalues: `P(1).a = 9`, `f().a = 9` and
  `f()[0] = 1` on a temporary are compile errors.
- Duplicate enum values (`a = 1`, `b = 1`) are allowed and act as aliases:
  `match` treats them as the same case.
- Compiler nesting limits: 96 nested blocks (counting the function body as
  level 1), 96 levels of parentheses/unary nesting, 512 expression-tree
  nodes, and 64 levels of type nesting counting the innermost type as level 1
  (`pointer[` nested 63 times around `integer` is accepted, 64 is not).

- `and`, `or` and `not` are aliases of `&&`, `||` and `!` (same precedence and
  short-circuit behavior).
- `"""...{expr}..."""` template literals interpolate expressions; escapes are
  the same as normal strings (`\n`, `\t`, `\xNN`, `\u{...}`), with `\{` and
  `\}` for literal braces.
- `case 1, 2` matches several values in one `match` arm.
- Evaluation order is left to right: operands, arguments and index
  expressions are evaluated in source order, and every compound assignment
  (`x op= rhs`, `p[i] op= rhs`, field and pointer targets) loads the old value
  before evaluating the right-hand side. Overlapping writes during the RHS
  (for example through a global pointer) therefore do not affect the old value.
- Assigning to a `for` loop variable changes the value used by the next
  iteration; `continue` still advances it by one.

```lsg
task main()
    make n: integer = 0
    for i in 0..5
        n += i
    end
    say(n)                    # 10

    when n > 5
        say("big")
    otherwise when n == 5
        say("five")
    otherwise
        say("small")
    end

    make k: integer = 0
    repeat
        k += 1
        when k >= 3
            break
        end
    end
    say(k)                    # 3
end
```

`for` evaluates both bounds once, keeps the loop variable scoped to the loop,
and makes `continue` advance the variable. Assigning to the loop variable inside
the body changes the value used by the following iteration.

`match` compares an `integer` (or enum value) against literal/enum cases,
rejects duplicate case values, runs only the first matching arm, and accepts
`break`, `continue` and `give` in arms.

## Types

| Type | Size / meaning |
|---|---|
| `integer` (`int`) | Signed 64-bit integer, 8 bytes in memory. |
| `real` (`float`, `double`) | IEEE-754 double, 8 bytes. |
| `boolean` | `true` / `false`; 1 byte in memory, scalar slots are 8 bytes. |
| `text` | UTF-8 text pointer (NUL-terminated, no NUL inside text values). |
| `bytes[N]` | Stack byte array, N * 1 bytes, max 1 MiB. |
| `integer[N]` | Stack 64-bit integer array, N * 8 bytes, max 131072 elements. |
| `pointer` | Raw byte pointer, also spelled `pointer[bytes]`. |
| `pointer[T]` | Typed pointer; `T` may be a scalar, record/union, or another pointer. Whole-array targets are rejected. |
| record/union name | Aggregate value with storage size from its declaration. |
| alias name | Resolves to the aliased type. |
| `task(T1, ...) -> R` | Function pointer type (return optional, defaults to `nothing`). |
| `nothing` | Void / no value. |

`sizeof(type)` is a compile-time integer. Examples: `sizeof(integer)` = 8,
`sizeof(real)` = 8, `sizeof(boolean)` = 1, `sizeof(text)` = 8,
`sizeof(pointer)` = 8, `sizeof(task(integer) -> integer)` = 8,
`sizeof(bytes[16])` = 16, `sizeof(integer[3])` = 24, and a record/union returns
its layout size.

Arrays are initialized with `[v0, v1, ...]` or `zero`. Local `bytes[N]` and
`integer[N]` accesses are bounds-checked at run time (trap 70).

## Tasks and functions

```lsg
task add(a: integer, b: integer) -> integer
    give a + b
end

task swap(mut a: integer, mut b: integer)
    make t: integer = a
    a = b
    b = t
end

task main()
    say(add(2, 3))
    make x: integer = 1
    make y: integer = 2
    swap(x, y)
    say(x)
    say(y)
end
```

- A task takes at most **32 parameters** and a call passes at most 32
  arguments; the print-like builtins (`say`, `print`, `println`, `show`,
  `eprint`, `eprintln`) take at most 4. A `task(...)` type accepts 32
  parameters as well.
- Calling convention: the first four arguments travel in `rcx`, `rdx`, `r8`,
  `r9` (unchanged); arguments 5..32 travel on the stack, with argument 5 at
  `[rsp+32]` at the `call`, 6 at `[rsp+40]`, ... after a 32-byte shadow
  space. That is the Windows x64 layout on every target (`win-x64`,
  `linux-x64`, `uefi-x64`), so tasks, task pointers and foreign calls share
  one sequence. A record argument, an array argument or a `mut` scalar (the
  address of the caller's variable) is one 8-byte value in its register or
  stack slot, and `mut` works at any position, 5..32 included.
- `main` takes no parameters and returns `integer` or `nothing`.
- Normal parameters are passed by value. The callee's local copy is immutable
  unless written through a pointer or field/array.
- `mut` on a scalar or pointer parameter is an **out-parameter**: the caller
  passes a variable (local, global, array element, or another `mut` parameter),
  and the callee writes through a pointer to that slot.
- `mut` on `bytes[N]` / `integer[N]` passes the array by pointer so the callee
  can write elements; the argument must be a writable array (a `const` array
  or a read-only parameter is rejected).
- An array parameter without `mut` is read-only: it accepts any array,
  including a `const` array and another task's read-only parameter, and it
  can be passed on to `to_text`, `len_bytes` and other read-only builtins.
  Only a `mut` destination (`mut` parameter, `read_line`, `read_password`,
  `read_file`, `split_into`) requires a writable array.
- `mut` is rejected on `text` and records; use `bytes[N]` for writable text
  buffers and `pointer[Record]` to share a record.
- Records can be passed and returned **by value**:
  - A record parameter is copied into the callee's frame, so modifications do
    not affect the caller.
  - A record return uses a hidden destination pointer; callers can write
    `make p: Point = make_point()`, pass the result directly, or use
    `make_point().x`.
- Functions may return/take pointers, task pointers, arrays only by pointer
  argument (not by return), and records by value.
- A non-void function must return on every path.

## Records, unions, enums and aliases

```lsg
alias Count = integer

record Point
    x: integer
    y: integer
end

record Outer
    p: Point
    tag: integer
end

union Bits
    i: integer
    b: bytes[8]
end

enum Color
    red
    green
    blue = 10
end

task main()
    make p: Point = Point(1, 2)        # positional constructor
    make q: Point = p                  # value copy
    p.x += 10
    say(p.x)                           # 11
    say(q.x)                           # 1

    make z: Point = zero               # all bytes zero
    make pp: pointer[Point] = &p
    pp.y = 99                          # pointer auto-dereference for fields
    say(p.y)                           # 99

    make o: Outer = Outer(Point(10, 20), 7)   # nested constructor
    say(o.p.x)                         # 10
    say(o.p.y)                         # 20
    say(o.tag)                         # 7
    say(sizeof(Point))                 # 16

    make bits: Bits = zero
    bits.i = 65                        # little-endian bytes
    say(bits.b[0])                     # 65
    bits.b[1] = 66
    say(bits.i)                        # 16961
    say(sizeof(Bits))                  # 8

    make c: Color = Color.green
    say(c)                             # 1
    match c
    case Color.red
        say("red")
    case Color.green
        say("green")
    otherwise
        say("other")
    end
end
```

Details:

- Records place fields in declaration order. Alignment is 8 bytes for `real`,
  `text`, pointer/task-pointer, nested record and `integer[N]` fields, and 1
  byte for `integer`, `boolean` and `bytes[N]` fields. The final size is rounded
  up to the largest field alignment (minimum 1). Unions place every field at
  offset 0 and take the largest field size (aligned the same way).
- `zero` fills the whole value with zero bytes.
- `RecordName(...)` fills fields in declaration order; a `union` constructor
  takes one value for its first field. Nested record fields accept nested
  constructors, record values or `zero`.
- Field access works on record lvalues (`p.x`, `box.p.x`), record temporaries
  (`Point(1, 2).x`, `make_point().x`), pointers to records (`pp.x` and
  `(*pp).x`), and pointer elements (`arr[i].x`).
- Record copying works for initialization, assignment, fields, and pointer
  elements (`make q: Point = p`, `q = p`, `box.p = p`, `arr[1] = arr[0]`).
- Enum members are integer constants (`Color.red` = 0, `Color.green` = 1,
  `Color.blue` = 10 in the example). An enum type name behaves as `integer` at
  run time and can be used in `match` cases.
- `alias Name = type` declares a type alias before use; aliases work for scalar,
  pointer, array, record and task-pointer types.
- A field's pointer type may name a record or union declared **later** in
  the same file: `record A` with `b: pointer[B]` and `record B` with
  `a: pointer[A]` is accepted in either order, so mutual references and
  parent/child graphs work. The pointer element size is resolved after the
  whole file is parsed. By-value fields (`b: B`) still require `B` to be
  declared above, and a record can never contain itself by value.
- Into a record field, arrays and other records can be copied/assigned; whole
  records cannot be printed directly (print their fields).

## Constants and globals

Top-level constants are compile-time only and may appear before or after the
tasks that use them:

```lsg
const LIMIT: integer = 41
const NAME: text = "luasing"
const TABLE: integer[3] = [7, 8, 9]
```

Supported constant values: `integer`, `boolean`, `text` and `integer[N]` array
literals. `bytes[N]`, `real` and pointer constants are not supported. Constants
are folded into every use; locals/parameters may shadow them, but assigning to
a constant is a compile error.

Top-level mutable globals use `make NAME: type = literal`:

```lsg
make counter: integer = 0
make table: integer[3] = [10, 20, 30]
make origin: Point = Point(3, 4)
make config: Outer = Outer(Point(7, 8), 9)
make empty: Point = zero

task main()
    counter += 1
    table[1] = 22
    origin.x = 11
    say(counter)        # 1
    say(table[1])       # 22
    say(origin.x)       # 11
    say(config.p.y)     # 8
    say(empty.x)        # 0
end
```

Globals live in `.bss` and are initialized once at the start of `main`. They
can be read, assigned, indexed, have fields accessed/assigned, be passed as
`mut` out-arguments, and have their address taken. A global array is also
accepted wherever an array variable is expected: as the buffer of
`read_line`/`read_password`, `read_file`, `split_into` or `to_text`, and as a
`mut` or read-only array argument of a task (`global b: bytes[64]` passed as
`b`, the callee writes straight into the global). A global record can also be
copied/assigned field by field at run time; records can be reassigned as a whole (`g = P(2)`, `g = make_p()`);
arrays cannot be assigned as a whole (assign element by element).

### Initializers by context

| Type | Local (`make x: T = ...`) | Global (`make g: T = ...`) | Constant (`const K: T = ...`) |
|---|---|---|---|
| `integer`, enum | integer expression, `Enum.member`, or `zero` | integer literal, `Enum.member`, or `zero` | integer literal, `Enum.member`, or `zero` |
| `real` | real expression (an integer coerces) or `zero` | real literal or `zero` | not supported |
| `boolean` | boolean expression or `zero` | `true`/`false` or `zero` | `true`/`false` or `zero` |
| `text` | text expression or `zero` | text literal, template without `{...}`, or `zero` | text literal, template without `{...}`, or `zero` |
| `integer[N]` | `[..]` literal or `zero` | `[..]` literal or `zero` | `[..]` literal or `zero` |
| `bytes[N]` | `[..]` literal or `zero` | `[..]` literal or `zero` | not supported |
| `pointer`, task pointer | expression or `zero` | `null` or `zero` | not supported |
| record, union | constructor or `zero` | constructor or `zero` | not supported |

- `zero` is valid for every type in every context (0, 0.0, `false`, `""`,
  `null`, or an all-zero array/record).
- An enum type (also through an enum alias) requires a member such as `E.a`;
  a bare integer literal is rejected for locals, globals and constants.
- A union constructor takes one value for its first field; the error tells you
  to initialize through that field and assign another field afterwards.
- `make g: E = 3` is rejected; `const K: real`, pointers and records report
  "constants of type 'T' are not supported".

## Pointers, casts and task pointers

### Pointers

- `pointer` is a raw byte pointer; typed pointers include
  `pointer[integer]`, `pointer[real]`, `pointer[boolean]`, `pointer[text]`,
  `pointer[Record]`, nested pointer types like `pointer[pointer[integer]]`, and
  pointers to task-pointer types.
- `null` is the null pointer.
- Pointer types (`pointer[T]`) are mutually assignable, like `void *`, and
  `null` initializes any pointer or task-pointer. Task-pointer types are not
  interchangeable: the `mut` flags are part of the signature (see
  [Task pointers](#task-pointers)), so converting between a task pointer and
  `pointer` needs an explicit cast. Integers are not implicitly pointers; use
  casts or `integer_to_pointer`.
- `&x` takes the address of a variable, array element, field, global, or `*p`.
  Taking the address of a scalar forces it out of registers/fold caches so
  later pointer stores are visible.
- Local pointer variables are tracked by the ownership/borrow checker
  (ownership, moves, frees and live borrows are described under
  [Memory safety and unsafe blocks](#memory-safety-and-unsafe-blocks)). Raw
  `*p` reads/writes, indexing and casts remain allowed in safe code; `unsafe`
  is not required for them in this version.
- `*p` reads/writes the pointee; `p[i]` indexes without bounds checks.
  Supported writes: `*p = v`, `*p += v`, `p[i] = v`, `p[i] += v`; pointer
  variables support `p += n` and `p -= n`; struct pointer elements support
  whole-record copy.
- Pointer arithmetic scales by element size: 1 byte for raw/boolean, 8 bytes
  for integer/real/text/pointer/task-pointer, and the record size for
  `pointer[Record]`. Subtracting two pointers yields the element-count
  difference. Function pointers do not support arithmetic.
- Pointer comparisons use unsigned address comparisons; task pointers only
  support `==` and `!=`.
- Null checks trap with code 76 on dereference/store through `null`.

### Casts

`value as type` has tighter precedence than unary/binary arithmetic:

```lsg
make a: integer = 2.9 as integer     # 2, truncates toward zero
make r: real = 5 as real             # 5.0
make b: boolean = 2 as boolean       # true (nonzero)
make p: pointer[integer] = malloc(16) as pointer[integer]
make addr: integer = p as integer
```

Conversions:

- integer/boolean/real between each other:
  - real -> integer truncates toward zero;
  - integer -> boolean is `!= 0`;
  - real -> boolean is `!= 0.0`;
  - boolean/integer -> real converts numerically.
- pointer <-> pointer, task pointer <-> task pointer, and pointer/task-pointer
  <-> `integer`/`boolean` reinterpret the 64-bit value.
- Other pairs are rejected at compile time.

### Task pointers

```lsg
task twice(n: integer) -> integer
    give n * 2
end

task apply(f: task(integer) -> integer, v: integer) -> integer
    give f(v)
end

task main()
    make f: task(integer) -> integer = twice
    say(f(21))            # 42
    say(apply(twice, 7))  # 14
    make empty: task(integer) -> integer = null
    say(empty == null)    # true
end
```

A task name used as a value produces a function pointer (code address). Task
pointers can be assigned, passed, returned, compared with `null`, cast, and
called with `f(args)`. Task-pointer parameters/returns follow the same
32-argument calling convention (first four arguments in registers, the rest
on the stack); record parameters/returns are copied/materialized like normal
task calls.

Using a private task as a value is rejected with a diagnostic that says the
task is private, not that its name is unknown.

The `mut` flags of the parameters are part of the task-pointer type:
`task(integer)` passes a value, while `task(mut integer)` passes the address
of a variable and writes back through it, exactly like a direct call. A task
with a `mut` parameter only fits a task pointer that spells the same `mut`;
`null` fits any task-pointer type, and a task pointer is converted to or
from `pointer` with an explicit cast (`inc as pointer`).

```lsg
task inc(mut x: integer)
    x = x + 1
end

task main()
    make f: task(mut integer) = inc
    make v: integer = 41
    f(v)
    say(v)                       # 42
    make bad: task(integer) = inc
    # error: initializer: expected task(integer) but got task(mut integer)
end
```

A call through a task pointer follows the same rules as a direct call: a
`mut` scalar argument must be a variable or an array element (a literal is
rejected), a `mut` array argument must be a writable array (`const` arrays
and read-only parameters are rejected), and a read-only array parameter
accepts any array.

## Heap and memory

| Builtin | Signature | Contract |
|---|---|---|
| `malloc` | `malloc(size) -> pointer` | Returns a 16-byte-aligned block of at least `size` bytes, or `null` for negative/overflow/out-of-memory. `malloc(0)` returns a unique aligned block. |
| `calloc` | `calloc(count, size) -> pointer` | Computes `count * size` with overflow check, zero-fills the requested bytes, returns `null` on failure. |
| `realloc` | `realloc(p, size) -> pointer` | `realloc(null, n)` is `malloc(n)`; zero/negative size frees `p` and returns `null`; otherwise copies `min(old capacity, size)` bytes, frees the old block, and returns the new block. On failure returns `null` and keeps `p` valid. Invalid `p` traps 77. |
| `free` | `free(p) -> nothing` | Returns a block to the free list; `free(null)` is ignored. Invalid pointer or double free traps 77. |
| `mem_copy` | `mem_copy(dst, src, count) -> nothing` | Copies `count` bytes; ranges must not overlap. |
| `mem_set` | `mem_set(dst, value, count) -> nothing` | Fills `count` bytes with the low 8 bits of `value`. |
| `pointer_to_integer` | `pointer_to_integer(p) -> integer` | Raw 64-bit address. |
| `integer_to_pointer` | `integer_to_pointer(n) -> pointer` | Reinterprets integer as raw pointer. |

The heap is a demand-zero `.bss` arena: 64 MiB on `win-x64`/`linux-x64`, 8 MiB
on `uefi-x64` (adds no bytes to the executable file, works without OS
allocator calls). Each block has a 16-byte header (`capacity`, free-list link /
magic), allocations are 16-byte aligned with 16-byte minimum payload, and the
allocator is a bump pointer plus an address-sorted first-fit free list with
splitting and coalescing. These builtins are available on all three targets.
`realloc` keeps the same pointer when the new size fits in the existing block.

Limits: the compile-time ownership/borrow checker (see
[Memory safety and unsafe blocks](#memory-safety-and-unsafe-blocks)) rejects
use of a moved pointer, use-after-free, double free, freeing/moving an owner
with a live borrow, and overwriting an owned pointer without freeing it.
Runtime guards still apply on raw paths: null dereference/store traps 76;
invalid `free`, double `free`, and a corrupted or forged free-list link
encountered by `malloc`, `calloc` or `realloc` trap 77 (see the trap 77 note
under [Builtins](#builtins)). Raw pointer out-of-bounds access, and
use-after-free or a forged header that the static checker or runtime guard
cannot see, remain undefined behaviour (process fault), as in C. Stack arrays
`bytes[N]`/`integer[N]` remain bounds-checked.

## Memory safety and unsafe blocks

Luasing has a lightweight, Rust-like ownership/borrow checker for local
variables with pointer types. It runs in a single pass during compilation, so
the added compile-time cost is negligible. It is deliberately not a full Rust
borrow checker; its limits are listed at the end of this section.

An `unsafe` statement block disables the ownership/borrow diagnostics for its
statements. Blocks end with `end`, like every Luasing block, and `unsafe` is a
reserved keyword available only as a block statement:

```lsg
unsafe
    make p: pointer = malloc(8)
    *p = 1
    free(p)
end
```

The checker works on locals with pointer types:

- `malloc`, `calloc` and `realloc` results are **owning**. Assigning an owning
  pointer **moves** it and marks the source moved; using a moved variable
  afterwards is a compile error. Overwriting an owned variable without freeing
  its previous value is an error.
- `realloc(p, n)` **consumes** its source pointer as well as returning a new
  owner. Using or freeing the old variable afterwards is a compile error unless
  the result is assigned back first (`p = realloc(p, n)`).
- `free` **consumes** its argument. Double free and use-after-free are compile
  errors; the runtime still traps 77 for unsafe/raw paths. `free(null)` is
  allowed. Pointer parameters are **borrowed** by the callee: freeing or
  reallocating a parameter is a compile error (`cannot free borrowed parameter
  'p'`, `cannot realloc borrowed parameter 'p'`).
- `&x` **borrows** `x`. A pointer local derived from `&x` holds a live borrow;
  moving or freeing `x` while that borrow is live is an error.
- An `unsafe` block suppresses these diagnostics for the code it contains, but
  it does **not** suppress runtime traps. It is an escape hatch, not a proof
  that the code is free of memory bugs.
- An owned pointer that leaves a task unfreed produces a **warning**, not an
  error.

Limitations, stated plainly:

- Parameters are non-owning. Passing an owned pointer to a user task is
  treated as a borrow, and the callee cannot free or realloc that borrowed
  parameter; there is no interprocedural move analysis.
- Raw pointer dereference, indexing and casts remain allowed in safe code: the
  existing pointer type is raw, and Luasing has no Rust references or
  lifetimes. `unsafe` is not required for raw pointer dereference in this
  version.
- Records and unions do not get drop glue and there are no destructors.
- Globals and foreign boundaries are not tracked by the ownership checker.
- Loops and branches use a conservative merge.
- The checker is a lightweight pass, not a full Rust borrow checker.

## Foreign tasks (FFI)

On `win-x64`, `foreign "dll" task name(params) -> type` declares an external
DLL function using the Microsoft x64 calling convention. The compiler adds the
import to the PE import table and emits an indirect call:

```lsg
foreign "kernel32.dll" task GetCurrentProcessId() -> integer
foreign "kernel32.dll" task GetTickCount64() -> integer

task main()
    say(GetCurrentProcessId() > 0)
    say(GetTickCount64() >= 0)
end
```

On `linux-x64`, the same declaration names a shared object (`.so` or a
versioned name such as `libc.so.6`) and uses the SysV x64 calling convention.
The compiler emits `PT_INTERP`, a `DT_NEEDED` entry, a `GLOB_DAT` relocation
and a GOT slot for each imported function, then calls through the GOT:

```lsg
foreign "libc.so.6" task strlen(s: text) -> integer

task main()
    say(strlen("hello"))
end
```

- Linux foreign parameter/return types support the same set, and `mut`
  scalar parameters are accepted as out-pointers (for example `strtol`'s
  `char **` end pointer).
- A Linux import needs a name ending in `.so` or containing `.so.`. The
  direct output is static when there are no library imports; it becomes a
  dynamic ELF only when a named import is present.
- A dynamic Linux binary requires the glibc x86-64 loader at the fixed
  interpreter path `/lib64/ld-linux-x86-64.so.2` (`PT_INTERP`). On a musl
  system such as Alpine that path does not exist (musl's loader is
  `/lib/ld-musl-x86_64.so.1`), and NixOS does not provide it by default
  either, so the program does not start at all — the shell reports
  "No such file or directory" even though the binary exists. It runs on
  such systems only if a glibc loader is installed at that exact path
  (for example through nix-ld or an FHS environment) and the named
  libraries are glibc builds; rewriting the interpreter with `patchelf`
  is outside the tested support. A Linux program with no library imports
  stays fully static and has no loader requirement.
- The library name is copied verbatim into `DT_NEEDED` and follows the
  loader's rules: a plain name such as `"libc.so.6"` is searched in the
  loader's library paths (system paths, `LD_LIBRARY_PATH`, the cache),
  while a name containing `/` is a path taken as written — absolute
  (`"/opt/lib/libx.so"`), relative to the working directory
  (`"./libx.so"`, `"sub/libx.so"`), or relative to the executable with
  `"$ORIGIN/libx.so"`. A backslash is not a Linux path separator and is
  rejected at compile time.
- Every imported symbol is resolved when the program loads
  (`DT_BIND_NOW`, full RELRO: the GOT is read-only after relocation), so
  a missing library or symbol fails in the loader with exit code 127
  before `main` runs, even if the foreign task is never called.
- Only functions can be declared as `foreign task`. Data and TLS symbols
  (for example `errno` or `stdout`) and variadic functions (for example
  `printf`) cannot be declared; call a fixed-arity wrapper from your own
  shared library instead.
- In Linux object mode a named `.so` import cannot be embedded. Declare a
  plain `foreign task` instead and let the system linker resolve it with
  `-l` or `-Wl` flags.

- Supported foreign parameter/return types: `integer`, `real`, `boolean`,
  `text`, pointer/task-pointer types, and `nothing`. Records, arrays and `mut`
  are rejected on Windows `foreign "dll" task` declarations. Linux `.so`
  imports and plain object-mode `foreign task` declarations accept `mut`
  scalars as out-pointers (see
  [C ABI v1 boundary](#c-abi-v1-boundary-foreign-task-export-task)).
- Foreign names are reserved from redefinition with tasks/globals/constants.
- Calling a foreign task validates argument count/types and uses the exact
  Windows x64 ABI: the first four arguments in `rcx`, `rdx`, `r8`, `r9`, a
  32-byte shadow space, and argument 5 at `[rsp+32]`, argument 6 at
  `[rsp+40]`, ... up to 32 parameters. A 7-parameter API such as
  `CreateFileW` can be declared and called:

```lsg
foreign "kernel32.dll" task CreateFileW(path: pointer, access: integer, share: integer, security: pointer, disposition: integer, flags: integer, template: pointer) -> pointer
foreign "kernel32.dll" task CloseHandle(h: pointer) -> boolean

task main()
    make h: pointer = CreateFileW(&wide_path[0], 0x40000000, 0, null, 2, 0x80, null)
    say(CloseHandle(h))
end
```
- `foreign` library imports are still rejected on `uefi-x64` (no dynamic
  loader), and a plain `foreign task` without a library needs object mode on
  every target.

### C ABI v1 boundary (`foreign task`, `export task`)

The next boundary is written in [docs/abi-c-v1.md](docs/abi-c-v1.md): a
platform C ABI (`int64_t`, `double`, `uint8_t` for `boolean`, borrowed
`const char *` for `text`, `mut` scalars as out-pointers) with
`foreign task name(...) -> type` (no DLL: an external symbol resolved by the
system linker) and `export task name(...) ... end` (a global symbol visible
to C, C++ and assembly; C++ only through `extern "C"`). Both declarations
belong to the relocatable object mode: the direct executable mode keeps its
self-contained output and rejects them with a diagnostic and a help line.
The parser accepts both forms and rejects, with a diagnostic in both suites,
direct-mode use, records/arrays by value, `mut` on `foreign "dll" task` on
Windows, and duplicate symbols. `mut` scalars on plain object-mode
`foreign task` declarations are accepted as out-pointers per ABI C v1.

`--emit-object` writes a relocatable ELF64 (`ET_REL`) object for `linux-x64`
with `.text`, `.rodata`, `.data` and `.bss`, a symbol table (exported tasks
global, runtime helpers, internal tasks and data labels local, foreign tasks
undefined) and `.rela.text` relocations (`R_X86_64_PLT32` for calls,
`R_X86_64_PC32` for RIP-relative data). No `main` is required in object mode,
and an object without exports links with `ld -r` and `cc -shared`; the Linux
suite checks all of this with `readelf`, `nm`, `ld` and `cc`.

Several Luasing objects can be linked into one program, on both ELF and
COFF. Each object carries its own globals, arena and stack state and is
initialised exactly once, idempotently (re-initialising never resets its
globals). When C or C++ owns `main`, one `luasing_init()` call before the
first exported task is enough for all of them: the public `luasing_init`
symbol is weak in ELF objects and COMDAT in COFF objects, so the linker
keeps one copy without a duplicate-symbol error, and every exported task
wrapper first ensures its own object is initialised before running, so
exports stay safe even when the kept `luasing_init` belongs to another
object — or when an export is called before any `luasing_init()`. A
library object (no `task main`) exports `luasing_init` and its
`export task` symbols; an object with a `task main` also exports a
C-compatible `main` that initialises its own object and then runs the
Luasing `main`, with any library objects alongside initialising on first
export entry. The generated `main` is a strong symbol on both formats:
exactly one `main` may exist in the final program, and linking two
objects with `task main` (or one with a C `main`) is a duplicate-symbol
link error, never a silently discarded `main`. Declaring
`export task luasing_init` or `export task main` is rejected with a clear
diagnostic. Linux ELF objects also carry an empty `.note.GNU-stack` section,
so a linked binary does not get an executable stack by default.

On `win-x64`, `--emit-object` writes a COFF object with `.text`, `.rdata`,
`.data` and `.bss`, a symbol table (exported tasks external, internal tasks
and data labels static, foreign tasks undefined, runtime DLL imports mapped
to `__imp_<Func>` so the linker resolves them from `kernel32.lib` and
friends) and `IMAGE_REL_AMD64_REL32` relocations (`ADDR64` is supported by
the writer for absolute references). The Windows suite inspects the object
with `scripts/coff_info.py`, links it with a C `main` and runs it.

The `win-x64` boundary uses the Microsoft x64 ABI: for `foreign task` and
`export task`, argument position decides the register (integer/pointer in
`rcx/rdx/r8/r9`, `real` in `xmm0`–`xmm3`), the caller provides 32 bytes of
shadow space, arguments 5.. are at `[rsp+32]` onward, `boolean` is
normalized to 0/1 and `mut` scalars cross as pointers. `real` is accepted in
`foreign "dll" task` too (existing DLL imports keep working), and
`examples/interop/win/` has the C helper, NASM `helper.asm` (`popcnt rax,
rcx`) and C++ `main.cpp` walkthrough that the Windows suite assembles,
links and runs.

In object mode on `linux-x64` the boundary is live with the System V AMD64
C ABI: integer/pointer arguments in `rdi/rsi/rdx/rcx/r8/r9`, `real` in
`xmm0`–`xmm7` with a separate counter, stack arguments after the 6th integer
/ 8th float, 16-byte alignment at the `call`, `boolean` normalized to 0/1,
and `mut` scalars as out-pointers. Each `export task` gets a generated SysV
wrapper that initialises its own object on first entry, `luasing_init()`
(idempotent: globals, arena, stack budget) is exported, and a Luasing
`main` becomes a C-compatible `main`. `--emit-header
<path>` writes `luasing.h` (`int64_t`, `double`, `uint8_t`, `const char *`,
`void *`, `extern "C"` guards, `luasing_init`). The Linux suite compiles C
helpers, a C `main` and an exported-main object with `gcc` and runs them.
[`examples/interop/`](examples/interop/README.md) has a complete C + GNU
assembly (`asm_popcount`) + C++ (`main.cpp` with `extern "C"`) walkthrough
with the exact commands, also compiled, linked and run by the Linux suite.

Callbacks (Z07) work from Luasing to C: a `foreign task` parameter of type
`task(integer, real, mut integer) -> integer` accepts a task name (or `null`)
and the compiler generates a trampoline (`__cb_N`) that translates the
platform C ABI into the internal convention, including `mut` out-pointers
as declared by the task-pointer type. A task pointer held in a variable
cannot cross, and C cannot hand a function pointer into an exported task;
both are rejected with a diagnostic. Like an exported wrapper, the
trampoline initialises its own object before calling the task, so a stored
callback is safe to invoke even before any `luasing_init()` call. The
suites link a C helper that calls the trampoline back into a Luasing task
(integers, a `double` and a `mut`) on Linux and Windows.

## Runtime traps

Traps print one error message to stderr (or the UEFI console) and abort the
process; they are not catchable. The message names the line and the task, for
example `error: index out of range (line 8 in task main)`.

| Code | Meaning |
|---|---|
| 70 | Index out of range (`bytes[N]` / `integer[N]`, text index) |
| 71 | Division/remainder by zero, or `MIN / -1` |
| 72 | Invalid shift count |
| 73 | Text arena exhausted |
| 74 | Integer overflow |
| 75 | Call stack budget exhausted (per-call depth/stack frame check) |
| 76 | Null pointer dereference/store |
| 77 | Invalid heap pointer: outside the heap, misaligned, bad header magic, capacity zero / not a multiple of 16 / larger than the heap, or a corrupted free-list link |

UEFI has no process exit; traps write the message and halt.

## Builtins

| Group | Names |
|---|---|
| Output (all targets) | `say` (newline), `show` (no newline), `eprint`, `eprintln`; `print`/`println` accepted as aliases of `show`/`say` |
| Text | `len`, `str_eq`, `concat`, `to_string`, `starts_with`, `ends_with`, `contains`, `index_of`, `substr`, `slice`, `str_cmp`, `split_into`, `parse_int`, `trim`, `trim_start`, `trim_end`, `chomp`, `replace`, `upper`, `lower`, `to_char` |
| Conversion/bytes | `to_text`, `len_bytes`, `to_hex`, `to_bin` |
| Arguments/process (Win/Linux only) | `argc`, `arg`, `exit`, `sleep`, `system` |
| Input (all targets) | `read_line`, `read_password` |
| Files (Win/Linux only) | `read_file`, `write_file`, `file_exists`, `read_text`, `write_text_file`, `append_text`, `write_text` |
| Filesystem/env/time (Win/Linux only) | `list_dir`, `mkdir`, `remove`, `getenv`, `random_integer`, `time_ms` |
| Numbers (all targets) | `abs`, `min`, `max` |
| Heap and memory (all targets) | `malloc`, `calloc`, `realloc`, `free`, `mem_copy`, `mem_set`, `pointer_to_integer`, `integer_to_pointer` |
| Windows vault (Win only) | `create_vault`, `enter_vault` |

Notes:

- `show`/`say`/`eprint`/`eprintln` accept up to 4 arguments and print `text`,
  `integer`, `real`, `boolean`, pointers and task pointers. Pointers print as
  lowercase hexadecimal addresses without a `0x` prefix (same convention as
  `to_hex`).
- `to_string(value) -> text` accepts an `integer` only (`to_string(12)` is
  `"12"`); a `real` or `boolean` argument is a compile error. Format a `real`
  with `say`/`show`/`eprint`/`eprintln` or a `"""{x}"""` template.
- `list_dir`, `mkdir`, `remove`, `getenv`, `random_integer`, `time_ms`,
  `argc`, `arg`, `exit`, `sleep`, `system` and the file builtins are compile
  errors on `uefi-x64`. They are available on Windows and Linux; `abs`, `min`
  and `max` work on all three targets.
- Trap 77 (`invalid heap pointer`) validates the pointer and header on
  every `free`, `realloc` and `malloc`/`calloc`: the payload must be 16-byte
  aligned inside the used heap, capacity must be >= 16, a multiple of 16 and
  fit the heap, the header magic must match, and every free-list link
  traversed by `free` and by `malloc`'s first-fit walk must stay inside the
  heap with 16-byte alignment and move strictly forward (the list is
  address-sorted, so a self-loop or longer cycle traps 77 instead of hanging
  the walk). The capacity of every free block met on those
  walks is validated too (at least 16, a multiple of 16, and
  `header + 16 + capacity` inside the used heap, unsigned) before the block
  is split, unlinked or coalesced, and a link to a live block (its link slot
  holds the heap magic) traps as well. There is no side table, so a
  deliberately forged header that still looks plausible cannot be detected:
  a capacity **reduced** to another valid multiple of 16 that fits the heap,
  a capacity **enlarged** while the block still fits inside the used heap,
  and a complete header forged inside a live payload (a freed 64-byte block
  whose word before the header is set to 4096 with a live 8192-byte block
  behind it: `malloc(2048)` hands back the freed block and writing `av[200]`
  overwrites the live block, exit 0). Without a side table such a header is
  indistinguishable from a legitimate free block; header validation can only
  demand plausibility (inside the arena, aligned, multiple of 16). That is
  not a failure of the hard guarantee: a forged header never makes the
  allocator read or write outside the arena and never produces a signal or a
  hang. Restoring the magic after a `free` (as in
  `tests/security/sec_forged_free.lsg`) traps 77 because the magic slot
  doubles as the free-list next pointer, and a forged next link traps 77 on
  the next allocation that has to follow it (see
  `tests/security/sec_forged_alloc*.lsg`, `sec_forged_realloc.lsg`,
  `sec_forged_capacity*.lsg`).
- `random_integer(lo, hi)` is inclusive and swaps inverted bounds;
  `random_integer` uses `BCryptGenRandom` on Windows and `getrandom` on Linux.
- `time_ms()` is monotonic milliseconds (`GetTickCount64` or `CLOCK_MONOTONIC`),
  not wall-clock time.
- `remove` removes a file only (not a directory, not recursive).
- `list_dir` returns entry names in OS order separated by newline with no
  trailing newline, or empty text when the path is not a directory/cannot open.
- `split_into(text, separator, out_bytes)` packs `(start:u32, len:u32)`
  little-endian pairs into `out_bytes` (8 bytes per piece) and returns the
  number of pieces stored; when the buffer is too small the remaining pieces
  are dropped, so a full buffer is indistinguishable from an exact fit.
- `chomp(text)` removes one trailing line ending: LF, CRLF, or a lone CR.
- `parse_int` parses a decimal integer, allowing leading/trailing whitespace
  (only space, tab, LF and CR) and an optional `+`/`-`; overflow saturates to
  `INT64_MIN`/`INT64_MAX`, and any other trailing garbage (including after
  overflow) returns `0`.
- `index_of` returns a character (code point) index, not a byte offset.
  `substr(text, start, count)` clamps `start` to `[0, len]` and `count` to
  `[0, len - start]`; `slice(text, start, end)` clamps both bounds to
  `[0, len]` before slicing.
- Text is UTF-8. `len`, `substr`, `slice`, `index_of` and `t[i]` share one
  validator (same rules as the UEFI console): a valid 2/3/4-byte sequence is
  one character; an invalid byte (stray continuation, `C0`/`C1`, overlong
  form, UTF-16 surrogate, value above U+10FFFF, or a truncated sequence)
  counts as one 1-byte character and `t[i]` returns that raw byte value
  (0..255), so text built from arbitrary bytes round-trips without losing
  data or reading past the string.
- `upper` and `lower` change ASCII letters only; non-ASCII UTF-8 bytes pass
  through unchanged. `to_char(v)` returns `""` for invalid code points
  (`<= 0`, UTF-16 surrogates, or `> 0x10FFFF`).
- `real` formatting (`say`, `show`, `eprint`, `eprintln`, `"""{x}"""`):
  NaN and infinities print as
  `NaN`, `inf` and `-inf`; `-0.0` prints `-0`. Finite values in
  `[1e-4, 1e16)` use fixed decimal with up to 15 rounded fractional digits
  and trailing zeros trimmed (binary noise below that precision is not
  shown, e.g. `0.1 + 0.2` prints `0.3`). Other finite magnitudes use
  scientific notation with 17 correctly rounded significant digits
  (`1.7976931348623157e+308`, `4.9406564584124654e-324`), which reparses to
  the same double.
- `read_line(buffer)` reads one line on every target: the terminator is LF;
  CRLF counts as one terminator; a lone CR also terminates and the following
  LF is swallowed by the next read (no phantom empty line). EOF returns -1
  (0 for a blank line). When the buffer fills, the bytes that fit are
  returned and the next call continues the same line without losing data.
  `read_password` uses the same line rules with echo disabled and prints a
  newline afterwards. The buffer must be at least `bytes[2]` (one character
  plus the NUL terminator): `read_line(b)` or `read_password(b)` with a
  `bytes[1]` buffer is a compile error, because the runtime would return 0
  without reading anything.
- `read_text` returns `""` for files larger than 1 MiB or unreadable files and
  always reads up to 1 MiB / EOF regardless of `st_size` (on Linux a file that
  grows after `fstat` is still read to EOF). `write_file` rejects lengths
  outside the 0..capacity range with `-4` (same on both platforms).
- File builtin return codes are identical on Windows and Linux:

  | Builtin | Code | Meaning |
  |---|---|---|
  | `read_file` | >= 0 | bytes read |
  | `read_file` | `-1` | cannot open/read: missing file, directory, permission |
  | `read_file` | `-2` | file larger than the buffer capacity (buffer contents unspecified) |
  | `read_file` | `-3` | I/O error while reading |
  | `write_file` | `0` | bytes written |
  | `write_file` | `-2` | cannot open the destination |
  | `write_file` | `-3` | I/O error while writing (e.g. `/dev/full`) |
  | `write_file` | `-4` | length negative or larger than the buffer capacity (buffer untouched) |

  `write_text(path, text)` returns the integer `0` on success and `-1` on
  failure (it is the whole-file text writer without a length argument).
  `write_text_file` and `append_text` return a `boolean`. `close` errors are
  ignored, and write errors on stdout/stderr (for example `say` to `/dev/full`)
  are ignored too: the program still exits 0. Windows uses the ANSI file APIs
  (`CreateFileA`, ...), so non-ASCII paths are not supported.
- `random_integer(lo, hi)` falls back to `lo` silently if the OS random source
  fails (its signature has no error channel).
- Windows arguments: the command line is parsed from `GetCommandLineA` (ANSI);
  at most 64 arguments and 4096 bytes are kept (extra arguments/characters are
  silently truncated), quoting is simple double-quote toggling and `\"` is not
  handled as an escaped quote.
- Bit shifts reject counts outside `0..63` with trap 72; left shift wraps,
  discarding bits shifted past bit 63 (C-like unsigned behavior).
- Vault builtins use Windows CNG and are Windows-only:
  `create_vault(path: text, password: bytes, length: integer) -> integer` and
  `enter_vault(path: text, password: bytes, length: integer) -> integer`.
  `length` must be 1..64 and fit the caller's `bytes[N]` buffer, otherwise the
  result is `-5` before anything is read or written. Codes: `0` success (create
  or authenticated login); `1` wrong password or tampered file; `-1` file
  cannot be opened/read; `-2` vault file larger than 128 bytes; `-3` rename
  failed while creating; `-5` bad length; `-6` malformed vault (bad magic,
  unsupported version, or a size other than 124 bytes, e.g. 125 bytes); `-7`
  RNG/KDF/AEAD failure. `create_vault` overwrites an existing file without
  warning: it writes `<path>.tmp` first (predictable name, truncated if it
  already exists, left behind if a later step fails), has no fsync before
  `MoveFileExA`, and never stores the plaintext password.
- UEFI input and exit behaviour: the UEFI `read_line`/`read_password` accept
  only ASCII bytes 32..127 from the keyboard (0x7F is stored; tab, other
  control characters and non-ASCII input are discarded) and backspace;
  `main`'s return value is discarded (the firmware always reports
  `EFI_SUCCESS`), unlike Windows/Linux where it becomes the exit code.

## Tests

Two suites cover the shared language programs, trap codes and messages,
compiler rejections, syntax tests, `--triton` parity against the golden
`tests/lang/triton_div.expected`, CLI behavior and the examples:

- `tests/run_tests.ps1` — Windows and UEFI flow (`powershell -ExecutionPolicy
  Bypass -File tests/run_tests.ps1`): the check counts are in
  [Status](#status) (the single place the numbers are kept). It compiles and
  runs the language tests, security traps, syntax tests, CLI checks, vault
  tests, FFI, examples and UEFI compile checks. Every child process (compiler,
  CLI, programs) runs under a timeout (compilers 60 s, programs and CLI 15 s,
  the QEMU boot about 45 s), the killed child's whole process tree is stopped
  with a bounded `taskkill`, and the async stdout/stderr readers and the QEMU
  monitor connection have their own timeouts. Traps check the exit code, that
  stderr is a single `error: ` line and that it names the trap text. Rejections
  require exit code 1, the expected message and no output file. Conditional
  checks never disappear: the two real UEFI boot checks (no QEMU/EDK2) and the
  two hard-link checks (filesystem without hard links) are printed and counted
  as an explicit `SKIP` with the reason; other missing prerequisites fail.
- `tests/run_tests_linux.sh` — Linux flow (`bash tests/run_tests_linux.sh`,
  from any working directory; WSL locally, ubuntu-latest in CI): the check
  counts are in [Status](#status). It generates
  `linux-x64` ELF binaries and runs them natively with per-test timeouts (also
  on compiler and CLI invocations). Outputs are compared byte for byte with
  `cmp` against expected files; language tests also assert empty stderr, traps
  assert the exact exit code, one stderr line and the trap text, and
  rejections assert exit code 1, the message and no output file left behind.
  It also runs the compile-limit programs, non-UTF-8 rejection and UEFI
  compiles. A Windows `lsgc.exe` can drive it (paths are converted with
  `wslpath`), but the symlink and long-argument CLI checks need a native
  binary.
- Both suites end with an orphan guard that walks every `.lsg` under
  `tests/` (except `tests/out/`) and matches it by its full path relative to
  `tests/` against the referenced set: `lang/<key>` from the expected table,
  `security/<key>` from the trap/rejection tables, `syntax/<key>` from the
  syntax table, plus the explicit paths each runner compiles directly and an
  exclusion list with the reason for every file that platform does not run
  (on Linux `vault/*` and `attack/*` because the vault is win-x64 only, and
  `bench/*` on both). A basename match in another directory never counts, and
  a mention in a comment never counts: a test file no runner executes fails
  the suite.
- Test sources live under `tests/lang`, `tests/security`, `tests/syntax`,
  `tests/uefi`, `tests/vault`, `tests/attack` and `tests/bench` (the `.lsg`
  benchmarks with their C baselines). The C, Go and Python reference programs
  for the `collatz`, `sieve`, `wc` and `hello` benchmarks live under `eval/`
  (`eval/<bench>/{lsg,c,go,py}`).

### Choosing the compiler

Both scripts take the compiler from the `LSGC` environment variable when it is
set. Otherwise they search, in this order:

- `tests/run_tests.ps1`: `%LSGC%` (if set), `target\release\lsgc.exe`,
  `target\x86_64-pc-windows-gnu\release\lsgc.exe`, `target\debug\lsgc.exe`,
  `lsgc.exe` in the repository root. When `%LSGC%` is set it must name an
  existing file: a missing path fails the run with exit code 2 instead of
  falling back to another compiler.
- `tests/run_tests_linux.sh`: `$LSGC` when it is set, then
  `target/release/lsgc`, `target/release/lsgc.exe`,
  `target/x86_64-pc-windows-gnu/release/lsgc.exe`, `target/debug/lsgc`,
  `target/debug/lsgc.exe`, `lsgc`, `lsgc.exe`, all under the repository root.

A relative `LSGC` is resolved against the directory the script is invoked
from, before the script changes to the repository root (both runners). If
`LSGC` is set but does not name an existing, executable file, both scripts
fail with exit code 2 rather than silently trying another candidate; there is
no fallback to the other candidates once `LSGC` is set. Run
`cargo build --release` first (or set `LSGC=/path/to/lsgc`).

## X pass fixes (0.3.3)

The X pass closed the tasks from the fifth audit of `32496c4` (v0.3.2). Each
entry says what was wrong, what changed, and how it was verified.

### X01 — task-pointer types carry the `mut` flags of their parameters

Before: `task(...)` did not encode the `mut` flag of a parameter. A task with
a `mut` scalar parameter (`task inc(mut x: integer)`) could be stored in a
`task(integer)` pointer, which is the read-only signature; calling it passed
the value `41` where the callee expected an address and wrote through it, so
a program with no casts and no raw pointers crashed with SIGSEGV (exit 139).
The same hole let a `const` array or a read-only array parameter reach a
`mut` array parameter through a task pointer, bypassing the check a direct
call applies.

Changed: `Type::Fn` stores `(type, mut?)` per parameter, so `task(mut
integer)`, `task(mut integer[3])` and `task(mut bytes[64])` are distinct
types; the task-type parser accepts `mut` before a parameter type; a task
name used as a value produces the type with its `mut` flags; task-pointer
assignment and arguments require the exact same signature (only pointers stay
interchangeable, and `null` still fits any task pointer); a call through a
task pointer applies the direct-call discipline (`mut` scalars go through the
address-of path and write back, `mut` arrays must be writable, read-only
arrays are not required to be). Converting a task pointer to or from
`pointer` is an explicit cast.

Verified: `tests/lang/taskptr_mut.lsg` (write-back through a `task(mut
integer)` and a `task(mut integer[3])` pointer) and seven rejections
`tests/security/sec_taskptr_mut_{scalar,const,readonly,localconst,alias,param,call}.lsg`,
wired into both runners. Linux suite 526 checks, Windows suite 479 checks,
`cargo test --release` 25+1, all passing.

### X02 — the read-only array mode composes

Before: every array argument to a task went through one check that demanded
a writable array, whatever the destination. A read-only parameter (`task head(x:
bytes[64])`) could not be passed on to another read-only parameter, `to_text`
rejected read-only parameters and `const` arrays (with the stale name
`bytes_to_text requires a mutable array`), and a `const` array could not be
passed to a read-only task either, while the dangerous direction (read-only
to `mut`) was already rejected.

Changed: the array check is parametrised by the destination
(`require_array(arg, what, needs_mut)`). A `mut` array parameter, `read_line`,
`read_password`, `read_file` and `split_into` require a writable array; a
read-only array parameter and `to_text` accept any array. The `read_line`
message now names the builtin that was called.

Verified: `tests/lang/readonly_chain.lsg` (read-only chain, `to_text` on a
read-only parameter), `tests/lang/const_array_readonly.lsg` (`const` array to
a read-only task, local `const` buffer to `to_text`), and the rejections
`tests/security/sec_readonly_to_mut.lsg`, `sec_readonly_readline.lsg` and
`sec_const_array_to_mut.lsg`, wired into both runners. Linux suite 535
checks, Windows suite 486 checks, all passing.

### X03 — the linux-arm64 release asset is really executed under qemu (or the job fails)

Before: in the v0.3.2 release runs the `linux-arm64` build job passed with
the annotation `qemu-user-static unavailable; arm64 asset inspected but not
executed`: the `apt-get install qemu-user-static` line degraded to a warning
and `scripts/smoke_linux.sh` printed a SKIP and exited 0. No arm64 asset was
ever executed, while the notes claimed it was.

Changed: the release workflow installs `qemu-user-static` and falls back to
`qemu-user`; if neither provides `qemu-aarch64-static` or `qemu-aarch64` the
step emits an error and fails the job. `scripts/smoke_linux.sh` fails (exit
1) for an arm64 asset when no qemu is present instead of skipping, and its
header says so. `docs/W-pass-notes.md` now records that the v0.3.2 arm64
asset was not executed and corrects the earlier claim, and the README status
describes what the workflow does (install, fallback, hard failure).

Verified: `scripts/smoke_linux.sh` on a linux-x86_64 build prints `smoke: OK
x86_64 (native)` and exits 0; with `arm64` on a machine without qemu it
prints `smoke: FAIL arm64 execution` and exits 1. The workflow change itself
is verified by inspection only until the next release run (each run's log
line `smoke: OK arm64 (under qemu-...)` is the proof).

### X04 — the Windows check count stays fixed when a test fails to compile

Before: the W08 fix kept a check count per table entry on a compile failure,
but in the failing run it emitted one check *more* than a green run (lang 3
vs 2, traps 4 vs 3, syntax 3 vs 2), so the total depended on how many entries
failed.

Changed: the failing branches of the lang, traps and syntax tables no longer
add a `... compiles` check; they fail the same checks a green run makes
(`exits with 0` and `output` for lang/syntax, the three trap checks) with the
compiler message as detail.

Verified on Windows: with one `.lsg` from each of the three tables broken,
`tests/run_tests.ps1` reports `479 passed, 7 failed, 0 skipped` (479 + 7 =
486, the green total of `486 passed, 0 failed, 0 skipped`), and the failure
lines carry the compiler error.

### X05 — warnings are capped and deduplicated in linear time

Before: every deprecation warning was printed (only the individual message
was truncated), and the once-per-line dedup scanned a `Vec` with `contains`,
which is O(n²): 30 000 deprecated comparisons produced 2.8 MB of stderr and
took 6 s against 0.4 s for the same program without the deprecated comparison.

Changed: dedup goes through a `HashSet` (`warnings_seen`), and the CLI prints
at most `luasing::MAX_WARNINGS` (20) warning lines followed by a single
`... and K more warnings` line.

Verified: a generated program with 30 000 deprecated comparisons compiles in
0.54 s against 0.40 s for the control with no deprecated comparison, with
1 885 bytes of stderr ending in `... and 29980 more warnings`; a program with
3 warnings prints all 3 and no summary line. Both runners generate a 100-block
program (20 warning lines, `... and 80 more warnings`, stderr under 4 KiB) and
a 3-block one (3 lines, no summary). Linux suite 542 checks, Windows suite
493 checks, all passing.

### X06 — grouped residues: docs, orphan guard, asset verifier, smokes, release re-runs

- **README counts.** The Tests section repeated older counts (Windows 405,
  Linux 451) next to the Status numbers, and described `LSGC` as "if set and
  executable", suggesting a fallback. The Tests section now points to
  [Status](#status) as the single place counts live, and the `LSGC` text says
  a set `LSGC` that is not an existing executable file fails the run with
  exit 2 and does not fall back.
- **Orphan guard.** On Linux the walk only matched lower-case `*.lsg`
  (`find -name`), so `zz_upper.LSG` was invisible; on Windows the
  `tests/out` exclusion was a bare prefix (excluding `tests/outside/`,
  `tests/output/`, `tests/out2/` too) and `Get-ChildItem` ran without
  `-Force`, so hidden files were not seen. The Linux walk uses `-iname`, the
  Windows exclusion is the `tests/out/` directory with its trailing
  separator, and `Get-ChildItem -Recurse -Force -File` walks hidden and
  system entries. Verified by planting `tests/zz_upper.LSG`,
  `tests/outside/orphan1.lsg`, `tests/.hidden/orphan2.lsg` and
  `tests/out2/orphan3.lsg`: both suites report all four and fail the
  `no orphan tests` check (removed afterwards). Still out of scope and
  documented as a limit: the exclusion lists are not checked in reverse,
  symlinks are not followed, and `examples/` is outside the guard.
- **`verify_asset.py` delay imports.** The verifier only read the import
  directory (index 1); a DLL that is only delay-loaded (directory 13) was
  never looked at, and for windows-arm64 that inspection is the only check.
  It now walks the delay-import descriptor table and applies the same
  allowlist. `scripts/test_verify_asset.py` builds synthetic PE32+ images and
  checks that delay-imported `VCRUNTIME140.dll`, `ucrtbase.dll` and
  `evil.dll` are rejected while `ntdll.dll` is accepted (6 cases); both
  runners execute it.
- **Smoke timeouts.** `scripts/smoke_linux.sh` now bounds every execution of
  the asset (`timeout 30s` for `--version` and the compile, 10 s for the
  generated program) and reports a timeout as a failure.
  `scripts/smoke_windows.ps1` was rewritten around a bounded helper: every
  step has a 10-30 s timeout, the process tree is killed on expiry, the exit
  code is checked (`$LASTEXITCODE` was ignored before) and the async output
  readers are bounded too.
- **Release re-run edges.** See the Status bullet: draft releases are
  published, unexpected assets deleted, a view error no longer mistaken for a
  missing release, a post-condition asserts the five files, and a
  `concurrency` group serialises re-runs. Verified by inspection and YAML
  parse only; the actual re-run has to happen on GitHub.
- **Node 24 pins and timeout wording.** `actions/upload-artifact` moved from
  v4.6.2 to v7.0.2 and `actions/download-artifact` from v4.3.0 to v8.0.2
  (both on Node 24, same inputs), so the "Node.js 20 is deprecated" warning is
  gone. Log uploads declare `if-no-files-found: warn` (best effort after a
  crash), asset uploads `error`. The Windows runner bounds the async output
  readers after a kill (2 s) and the QEMU monitor connection (3 s), and
  `taskkill` itself is bounded to 5 s. The README wording was softened to
  match: per-child timeouts exist, but the sum can exceed the job timeout, so
  the job timeout is the backstop.
- **Trap 77 caveat.** The note now says capacities both reduced and enlarged
  (while still fitting the used heap) are undetectable without a side table,
  and names the forged header inside a live payload as a third exit-0 case;
  the hard guarantee (never outside the arena, never a signal or a hang)
  still holds.

### X07 — grouped cosmetics: diagnostics and wording

- **Field access on a non-record.** `b.x` with a `bytes[64]` global and
  `Nope.b` both said `unknown field base type`. The message now names the
  base and the field: `cannot access `.x`: `b` is `bytes[64]`, which has no
  fields`, `unknown name `Nope` in `Nope.b``, and the same for a task name,
  a non-record pointer (`pointer[integer]` is not a pointer to a record) and
  any other typed expression.
- **`say` on an array** suggests `index the array or use
  'len_bytes'/'to_text'` (`len` does not accept `bytes[N]`).
- **Buffer builtins** (`read_line`, `read_password`, `read_file`,
  `split_into`, `to_text`, ...) given a non-buffer argument now say
  `argument 1 of read_line must be a bytes[N] buffer, not text` instead of a
  generic "incompatible type".
- **Singular/plural and names.** `abs()` says `abs expects 1 argument, got
  0` (not "1 arguments"); `say(1,2,3,4,5)` says `say accepts at most 4
  arguments per call` instead of a nameless message.
- **Control characters in CLI arguments** are escaped as `\xNN` in every
  message `truncate_message` touches, so `--target=<ESC>[2J<BEL>x` prints
  `\x1b[2J\x07x` and never sends raw escapes to the terminal.
- **Record value cycles.** `A` holding a `B` by value while `B` holds an `A`
  by value (directly or through more records) reported `type 'B' is defined
  later; move its declaration above`, advice that only moves the error to the
  other record. A value cycle now reports the same message as a direct self
  reference, `a record cannot contain itself by value; use pointer[A]`; a
  plain forward reference with no cycle (`A` holds `B`, `B` holds an
  `integer`) still reports "defined later".
- **Docs.** The W-pass notes no longer say a mismatched tag stops the workflow
  "before anything is built" (the `version` job gates `build`/`release`; the
  two test jobs start in parallel); the Download table says the
  windows-arm64 asset has only been inspected statically and claims nothing
  for Windows 10 on ARM64; the log artifact names are the same in `ci.yml`
  and `release.yml` (`linux-test-suite-log`, `windows-test-suite-log`).
- Not changed on purpose: the success line `compiled ... -> ...` is not
  truncated (it is stdout, not a diagnostic), and `dbghelp.dll` appearing as a
  string in both `.exe` files is a dynamic load by the Rust runtime, not an
  import.

Verified: new rejections `tests/security/sec_field_array.lsg`,
`sec_field_unknown.lsg`, `sec_say_array_hint.lsg`, `sec_read_line_text.lsg`,
`sec_abs_args.lsg`, `sec_call_many_args.lsg`, the updated
`sec_record_mutual_value.lsg` and a control-character `--target=` check in
both runners. Linux suite 551 checks, Windows suite 502 checks, all passing.

### X08 — closing the pass

- Version `0.3.3` in `Cargo.toml` / `Cargo.lock`; `lsgc --version` prints
  `lsgc 0.3.3`; `cargo test --release` 25 + 1 passed; `cargo build --release`
  clean with `RUSTFLAGS=-D warnings`.
- Local suites: Linux 551 checks, 0 failed (WSL, native `linux-x64` build);
  Windows 502 checks, 0 failed, 0 skipped (QEMU/EDK2 installed locally).
- CI on `1cf7ee1`: run
  <https://github.com/kagravashkelia-bit/Luasing-Compiler-sha256/actions/runs/51250035581>
  — `linux` and `windows` jobs both success.
- Release on tag `v0.3.3` (`1cf7ee1`): run
  <https://github.com/kagravashkelia-bit/Luasing-Compiler-sha256/actions/runs/51250699221>
  — `version`, `linux-test`, `windows-test`, all four `build` jobs and
  `release` succeeded. Published release:
  <https://github.com/kagravashkelia-bit/Luasing-Compiler/releases/tag/v0.3.3>
  with `lsgc-0.4.0-linux-x86_64`, `lsgc-0.3.3-linux-arm64`,
  `lsgc-0.4.0-windows-x86_64.exe`, `lsgc-0.3.3-windows-arm64.exe` and
  `SHA256SUMS.txt`.
- The linux-arm64 build job carries no `qemu-user-static unavailable…`
  annotation any more (0 annotations), and `scripts/smoke_linux.sh` fails
  instead of skipping when no qemu is present, so its success means the
  arm64 asset was executed under qemu in that run. The job log itself was not
  readable without repository admin rights from this session, so the exact
  `smoke: OK arm64 (under qemu-…)` line was not quoted here.
- Downloaded the v0.3.3 assets and verified locally: `sha256sum -c
  SHA256SUMS.txt` 4/4 OK; `scripts/verify_asset.py` OK on all four (Windows
  x86-64 and arm64 import only `KERNEL32.dll`, `bcryptprimitives.dll`,
  `ntdll.dll`, `api-ms-win-core-synch-l1-2-0.dll`, no delay-imports; Linux
  x86-64 `ET_DYN` static PIE and arm64 `ET_EXEC`, both without `PT_INTERP` or
  `DT_NEEDED`); `scripts/smoke_linux.sh` on the x86-64 asset prints `smoke: OK
  x86_64 (native)` with `lsgc 0.3.3`; `scripts/smoke_windows.ps1` on the
  x86-64 asset prints `smoke: OK windows-x86_64`.
- Task summary: X01–X08 done. What ran where: Linux suite ran locally (WSL)
  and in CI; Windows suite ran locally and in CI; the Release workflow built
  and smoke-tested the Linux x86-64 asset natively and the Linux arm64 asset
  under qemu on the runner; **not executed anywhere**: the windows-arm64 asset
  (inspected statically only, in CI and locally) and the linux-arm64 asset on
  real arm64 hardware; UEFI QEMU boot ran locally only (the runner has no
  QEMU/EDK2, so those two checks are SKIPs there); the release re-run with
  `--clobber` was not exercised by a CI run.

## 32-parameter ABI (0.4.0)

Before 0.4.0 a task, a `task(...)` type, a `foreign` declaration and a call
were limited to 4 parameters/arguments, all in `rcx`, `rdx`, `r8`, `r9`.

Changed in 0.4.0:

- `MAX_PARAMS` is 32. The parser accepts up to 32 parameters in a task, a
  `foreign` declaration and a `task(...)` type, and up to 32 arguments in a
  call (print-like builtins keep their 4-argument limit, with the parse error
  naming the builtin).
- The first four arguments keep the old ABI. Arguments 5..32 are laid out on
  the stack exactly like the Windows x64 ABI: 32 bytes of shadow space at
  `[rsp+0..32)` and argument 5 at `[rsp+32]`, 6 at `[rsp+40]`, ..., on every
  target. `win-x64` foreign calls therefore follow the Windows ABI precisely
  (a 7-parameter `CreateFileW` puts its 7th argument at `[rsp+48]`).
- Direct calls, indirect (task-pointer) calls and foreign calls reserve one
  outgoing-argument area (`reserve_outgoing`), store each evaluated argument
  into its slot in source order, load `rcx`/`rdx`/`r8`/`r9` from the shadow
  slots and call. The indirect callee pointer is kept in an extra slot above
  the stack arguments, so evaluating an argument can clobber every
  caller-saved register. Nested calls made while evaluating an argument
  reserve their own area below and restore `rsp`; `FnCompiler::outgoing`
  counts reserved 8-byte units so the 16-byte alignment pad stays right at
  every depth.
- The callee binds parameters 5..32 from `[rbp + 8*pins + 48 + 8*(i-4)]`,
  where `pins` is the number of callee-saved registers pushed before
  `mov rbp, rsp` (recorded arguments, `mut` scalars, arrays and records by
  value use the same 8-byte slot).

Verified: new tests `tests/lang/params_stack.lsg` (5, 8, 12 and 32
parameters), `params_mut_stack.lsg` (`mut` scalar at 5, 8 and 32, `mut` array
at 5, read-only `const` array at 5, globals and array elements as `mut`
arguments), `params_record_stack.lsg` (records by value at 5..7 and a record
returned from a task with stack arguments), `params_nested.lsg` (nested calls
at depth 0 and inside a binary expression, recursion through stack
parameters), `params_real_text.lsg` (`real`, `boolean`, `text` and `pointer`
at 5+) and `params_indirect.lsg` (task pointers with 6 and 8 arguments, a
`mut` parameter at position 5, an indirect call through a task-pointer
parameter). `tests/lang/ffi_createfile.lsg` declares the real 7-parameter
`CreateFileW`, creates a file under `tests/out` with `CREATE_ALWAYS` and
`FILE_ATTRIBUTE_NORMAL`, closes it and removes it; the Windows suite runs it
and the Linux suite excludes it like `lang/ffi`. `sec_too_many_params` and
`sec_tasktype_many` now use 33 parameters. Linux suite 569 checks, Windows
suite 516 checks, all passing.

## Fixed-width integers and packed records (AA02)

Exact-width integer types `u8`, `u16`, `u32`, `u64`, `i8`, `i16`, `i32`,
`i64` with a defined memory width (1/2/4/8) and wrapping arithmetic on the
fixed-width types (`integer` and `i64` keep the trapping 64-bit signed
semantics; `u64` wraps). Comparisons, division and shifts use the signed or
unsigned semantics of the type, values stay canonical in registers, and
there are no implicit conversions: both sides must share the type, except
in-range integer literals. `packed record` lays fields out with no padding
and an exact `sizeof`; normal records keep their existing layout.
Details and the cast rules are in
[docs/fixed-width-integers.md](docs/fixed-width-integers.md).

## C ABI v1 interop (0.5.0)

0.5.0 adds the C / C++ / assembly interoperability series (Z01-Z07, ABI C v1
in [docs/abi-c-v1.md](docs/abi-c-v1.md)) without touching the direct mode:

- `--emit-object` writes relocatable objects: ELF64 `.o` for `linux-x64` and
  COFF `.obj` for `win-x64` (sections, symbol table, REL32/PLT32/PC32
  relocations). No `main` is required in object mode.
- `foreign task name(...) -> type` (no DLL) is an external symbol the linker
  resolves; `export task ... end` is a global C-ABI symbol. Both are rejected
  in direct mode with a diagnostic and a help line.
- The boundary uses the platform C ABI: System V AMD64 on `linux-x64` and
  Microsoft x64 on `win-x64` (`int64_t`, `double`, `uint8_t` for `boolean`,
  borrowed `const char *` for `text`, `mut` scalars as out-pointers, up to
  32 parameters). `--emit-header <path>` writes `luasing.h` with exact C types
  and `extern "C"` guards; `luasing_init()` (idempotent) is exported and a
  Luasing `main` becomes a C-compatible `main`.
- Callbacks: a `foreign task` parameter of `task(...) -> ...` type accepts a
  task name (or `null`) and gets a generated trampoline per signature; `mut`
  in the callback type crosses as a pointer.
- `examples/baremetal/` has the Multiboot v1 boot stub (`stub.s`, 32→64-bit
  trampoline), the versioned packed `BootInfo`/`MemoryMapEntry` contract
  (declared in the C-style header `boot.lsgh` and mirrored in assembly), the
  linker script (`linker.ld`, load address `0x100000`, exported
  `__text/__rodata/__data/__bss` start/end symbols) and an example kernel that
  initialises COM1, reports the real Multiboot memory map, runs the AA08
  bitmap page allocator self-test (reserved ranges preserved, free/reuse and
  exhaustion), prints `Luasing interrupts OK` after the AA07 PIT handler, and
  paints a framebuffer pattern when `BootInfo` carries one. The Linux suite
  assembles and links it with the system `as`/`ld` and the Windows suite uses
  `clang --target=x86_64-elf`/`ld.lld`; both inspect the image and boot the
  flat binary in `qemu-system-x86_64`, asserting the full serial report
  (explicit SKIP when a tool is missing).
- C-style header tests (`tests/include/`) verify an include diamond in
  `main.lsg` and a diagnostic reported inside `bad.lsgh` at line 2, column 10,
  with no output file on failure.
- AC01 module tests (`tests/modules/`) compile multi-file namespaced libraries,
  check order-independent and double-include linking, object emission, and
  reject missing or duplicate implementations, signature mismatches, private
  namespace access, include cycles, task bodies in namespaced headers, zero or
  multiple `main` tasks, ambiguous unqualified calls, duplicate inputs, include
  aliases, local definitions that shadow imports, and include-order stability.
- `examples/interop/` (Linux: C, GNU assembly, C++) and `examples/interop/win/`
  (Windows: C, NASM `popcnt rax, rcx`, C++) have the exact build commands and
  are compiled, linked and run by the suites.
- `examples/library/` is a minimal `.lsgh` library (hand-written namespaced
  header plus implementation and consumer) compiled and run by both suites.
- Hardware access builtins (baremetal-x64 only): `volatile_read8/16/32/64`,
  `volatile_write8/16/32/64`, `memory_barrier`, `port_in8/16/32`,
  `port_out8/16/32`, `cpu_hlt`, `cpu_cli`, `cpu_sti`, `cpu_pause`. They are
  emitted inline as exact instructions (no removal, merge or reordering) and
  are rejected on hosted targets with a diagnostic and help.

- Out of scope in this series: inline assembly, `foreign record` layouts,
  varargs, C++ classes/exceptions across the boundary, threads and a custom
  linker.

## Release 0.6.0

This release adds the ownership/borrow checker with `unsafe` blocks, Linux
`.so` imports through the GOT, stronger `--triton` folding and the AB fixes:

- **Memory safety.** Local pointer ownership is tracked across allocation,
  moves, borrows, `free` and `realloc`; use-after-free, double free, freeing a
  borrowed owner and leaks are diagnosed. `unsafe ... end` is the explicit
  escape hatch. Function pointer parameters are borrowed inputs and cannot be
  freed by the callee. See
  [Memory safety and unsafe blocks](#memory-safety-and-unsafe-blocks).
- **Linux shared libraries.** On `linux-x64`, `foreign "libc.so.6" task ...`
  emits a dynamic ELF with `PT_INTERP`, `DT_NEEDED`, a GOT and
  `R_X86_64_GLOB_DAT` relocations; calls use the GOT and follow the SysV ABI,
  including `mut` out-parameters. Object mode keeps plain `foreign task` for
  resolution with `-l`/`-Wl`.
- **`--triton`.** Constant branches and loops are folded, unreachable tails
  are removed, integer identities and fixed-width power-of-two division or
  remainder are simplified, and signed division uses magic numbers. Bounds
  checks are preserved, and removed code is still type-checked.
- **AB01–AB03.** `export task luasing_init` and `export task main` are
  rejected; ELF objects carry `.note.GNU-stack`; `mut` is accepted on
  object-mode `foreign task` and still rejected on Windows DLL imports.
- **Diagnostics.** `.lsgh` paths no longer show the Windows `\\?\` prefix, and
  a private task used as a value is reported as private instead of unknown.

See [Status](#status) for the verification counts and the
[ABI document](docs/abi-c-v1.md) for the C boundary details.

## Limitations

- Heap storage is a fixed `.bss` arena (64 MiB / 8 MiB UEFI); no OS-backed
  growth.
- Raw pointer out-of-bounds access is still undefined behaviour (process
  fault), as raw pointers carry no bounds metadata. For tracked local
  pointers, the compile-time ownership/borrow checker catches use-after-free,
  double free, use of a moved pointer and freeing/moving a borrowed owner; an
  `unsafe` block disables those diagnostics, and untracked paths remain
  undefined, so use-after-free through unsafe/raw code is not guaranteed to be
  diagnosed. Null dereference traps 76; an invalid `free`, a corrupted block
  header, or a free-list link that leaves the heap traps 77 (the link and the
  capacity of each free block are checked in `free`, `malloc`/`calloc` and
  `realloc`; see the trap 77 note under
  [Builtins](#builtins) for what still cannot be detected without a side
  table).
- The ownership/borrow checker is a lightweight single-pass analysis over
  local pointer variables, not a full Rust borrow checker; its limits are
  listed under
  [Memory safety and unsafe blocks](#memory-safety-and-unsafe-blocks).
- The heap free list splits and coalesces adjacent blocks; total heap capacity
  is still the fixed `.bss` arena.
- Records are copied into callee frames by value; very large records are limited
  by the 1 MiB function frame budget.
- Arrays are not first-class values; pass arrays by pointer or use
  `bytes[N]`/`integer[N]` stack buffers.
- Enum types are `integer` aliases at run time. Bare integer literals are
  rejected for enum-typed locals, globals and constants, but an arbitrary
  integer expression can still be assigned to an enum-typed variable.
- Linux output is a fixed-address non-PIE `ET_EXEC` at `0x400000` (no ASLR
  for the image itself); Windows/UEFI PE images are RIP-relative with one
  dummy base relocation in the read/write `.data` section, no IAT directory
  (imports live in `.data`), checksum 0 and no CFG/CET/`.pdata` tables.
  UEFI sets `NX_COMPAT | DYNAMIC_BASE` (0x0140) like Windows
  (`NX_COMPAT | DYNAMIC_BASE | HIGH_ENTROPY_VA`, 0x0160).
- Virtual address space per program: 128 MiB on `win-x64` and `linux-x64`
  (64 MiB text arena + 64 MiB heap) and 16 MiB on `uefi-x64` (8 MiB + 8 MiB).
  Constrained UEFI firmware may refuse a 16 MiB loader allocation, so very
  large UEFI programs can fail to load there; only OVMF/EDK2 in QEMU has been
  exercised.
- Foreign library imports exist on `win-x64` (DLL) and `linux-x64`
  (`.so`, glibc loader required as described under Foreign tasks); UEFI
  and baremetal have no dynamic loader.
- No bitfields, no variadic task syntax, no top-level function-pointer
  initializers other than `null`, no threads, no debug info/DWARF/PDB, no
  LSP/REPL, no source formatter.
- Sources larger than 8 MiB are rejected; max 32 parameters per task and 32
  arguments per call (4 for print-like builtins); max nesting depth 96,
  expression depth 512, type depth 64, and record/union size 16 MiB.
- `print`/`println` remain as compatibility aliases for older Luasing sources.
- Default stack budget traps with code 75; there is no user-configurable stack
  size flag.

## License

MIT. See `Cargo.toml` and `LICENSE`.
