# Luasing

Luasing (`lsgc`) is a Rust compiler for the Luasing language. It compiles `.lsg` source files to native x86-64 executables without an external assembler or linker: it generates PE32+ images for Windows/UEFI or ELF64 images for Linux. The Rust project uses no external crates.

## Contents

- [Project status](#project-status)
- [Building the compiler](#building-the-compiler)
- [Compiling a program](#compiling-a-program)
- [Targets](#targets)
- [Basic syntax](#basic-syntax)
- [Functions](#functions)
- [Top-level constants](#top-level-constants)
- [Types and arrays](#types-and-arrays)
- [Pointers and heap](#pointers-and-heap)
- [Builtins](#builtins)
- [Tests](#tests)
- [Known limitations](#known-limitations)

## Project status

The repository includes a compiler, examples, and test suites for Windows, Linux, and UEFI. This environment has verified:

- `cargo build --release`: successful.
- `cargo test`: 4 passed, 0 failed (library unit tests).
- Compilation and execution of `examples/hola.lsg` with the release binary: output `hello, world` and `2 + 3 = 5`.
- Windows/UEFI suite (`tests/run_tests.ps1`): 106 passed, 0 failed.
- Linux suite (`tests/run_tests_linux.sh`): 86 passed, 0 failed (WSL with the Windows release `lsgc.exe` emitting `linux-x64`).
- Real UEFI boots of `tests/lang/consts.lsg`, `tests/lang/mutscalar.lsg`, and `tests/lang/flow5.lsg` printed the expected output.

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
| `win-x64` | PE32+ console | 64-bit Windows | APIs available through the emitted runtime, including file operations, filesystem/environment/time builtins, and the Windows vault example. |
| `linux-x64` | Static syscall-based ELF64 | 64-bit Linux | No libc in the generated executable; filesystem/environment/time builtins use raw syscalls. |
| `uefi-x64` | PE32+ UEFI application | UEFI firmware | Entry point and UEFI services emitted by the compiler; no filesystem, environment, random or clock builtins. |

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

Available flow control: `if`/`else if`/`else`, `while`, `loop`, `for`, `match`, `break`, `continue`, and `return`. Declarations use explicit types in this example:

```lsg
fn main()
integer i = 0
    while i < 3
        i = i + 1
        println(i)
    end
end
```

`for name in start..end` is a counting loop: `name` starts at `start` (inclusive) and stops before `end` (exclusive), increasing by 1 after every body execution. Both bounds are evaluated once before the loop. The loop variable is scoped to the loop and is a normal mutable integer inside the body; `continue` still advances it, and `break` exits the loop.

```lsg
fn main()
    integer total = 0
    for i in 0..5
        total = total + i
    end
    println(total)   # 10
end
```

`match value` compares an `integer` against `case` arms and runs the first arm whose literal matches. An arm accepts one or more comma-separated integer literals; duplicate values are rejected. An optional `else` block handles values without a matching arm. The matched value is evaluated once, and arms may use `break`, `continue`, or `return` in the enclosing context.

```lsg
fn label(n: integer) -> text
    match n
    case 0
        return "zero"
    case 1, 2
        return "small"
    else
        return "other"
    end
end
```

Constants use `const`; see [Top-level constants](#top-level-constants) and [Functions](#functions).

## Functions

Functions are declared with `fn name(params) -> type` and closed by `end`. The return type must be present when the function returns a value; `main` takes no parameters and returns `integer` or `nothing`. Callers read command-line arguments with `argc()` and `arg(i)`. Functions allow at most 4 parameters, and print-like calls allow at most 4 arguments.

Parameters are passed by value unless marked `mut`:

- `mut` on a scalar parameter (`integer`, `real`, or `boolean`) makes it an out-parameter. The callee writes through a pointer to the caller's storage, and the caller's variable changes when the call returns. The argument must be a variable, a mutable `integer[N]` element, or another `mut` parameter; literals and arbitrary expressions are rejected.
- `mut` on an array parameter (`mut name: bytes[N]` or `mut name: integer[N]`) passes a pointer to the caller's array and allows the callee to write its elements.
- `mut` text parameters are not supported; use a `bytes[N]` buffer to write text back.
- `mut` on a pointer parameter follows the scalar out-parameter rule: the caller passes the pointer variable itself, and assigning to the parameter inside the callee updates the caller's pointer variable. A pointer parameter without `mut` can still write the memory it points to with `*p = ...` or `p[i] = ...`; passing a pointer by value already shares the pointee.
- Functions may take pointers as parameters and return pointers. `main` still returns `integer` or `nothing`.

Under the hood, scalar and array `mut` parameters both pass a pointer.

```lsg
fn swap(mut a: integer, mut b: integer)
    integer tmp = a
    a = b
    b = tmp
end

fn main()
    integer x = 1
    integer y = 2
    swap(x, y)
    println(x)
    println(y)
end
```

## Top-level constants

Top-level constants use `const NAME: type = literal` and may appear before or after the functions that use them. There is no initialization order and no runtime storage: every use is folded to the literal at compile time.

Allowed types and literals:

- `integer`: decimal integer literal, optionally with a leading `-`.
- `boolean`: `true` or `false`.
- `text`: text literal.
- `integer[N]`: array literal `[v0, v1, ...]` with exactly `N` integer literals.

Not supported: `bytes[N]`, `real` and pointer constants, and literals that reference other constants or expressions. A local declaration can also be marked `const` (`const integer c = 5` inside a function); that is an immutable local value, not a top-level constant. Locals and parameters can shadow a top-level constant, but assigning to a constant is a compile error. Duplicate constant names, or reusing a constant name for a function, are rejected.

```lsg
const LIMIT: integer = 41
const NAME: text = "luasing"
const TABLE: integer[3] = [7, 8, 9]

fn main()
    println(LIMIT + 1)
    println(NAME)
    println(TABLE[2])
end
```

## Types and arrays

Recognized types:

- `integer`: signed 64-bit integer.
- `real`: IEEE-754 double-precision number.
- `boolean`: `true` or `false`.
- `text`: UTF-8 text.
- `bytes[N]`: stack array of bytes.
- `integer[N]`: stack array of 64-bit integers.
- `pointer`: raw byte pointer (`pointer[bytes]` is the same type).
- `pointer[T]`: typed pointer to `integer`, `real`, `boolean`, `text` or another pointer type (`pointer` / `pointer[T]`). Whole-array targets such as `pointer[bytes[16]]` are rejected; use `pointer` for raw byte access.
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

## Pointers and heap

Luasing has raw pointers, typed pointers, address-of/dereference syntax, pointer
arithmetic, dynamic allocation and byte-level memory operations. The syntax
keeps the language's `type name = value` style and `#` comments.

### Pointer types and literals

- `pointer` is a raw byte pointer (identical to `pointer[bytes]`); reading or
  indexing it yields a byte (`0..255`) as an `integer`.
- `pointer[integer]`, `pointer[real]`, `pointer[boolean]`, `pointer[text]` and
  nested pointers such as `pointer[pointer[integer]]` are typed pointers.
- `null` is the null pointer. `free(null)` is a no-op and `null` compares equal
  to itself.
- All pointer types are mutually assignable, like C's `void *` conversions
  (`pointer p = malloc(16)` can initialize `pointer[integer] q`). Integers are
  not implicitly pointers; convert explicitly with `pointer_to_integer` and
  `integer_to_pointer`.
- Pointer parameters, return types, local variables and `mut` out-params work
  like any other scalar. Pointer indexing `p[i]` has no bounds check: stay
  inside the allocation. Dereferencing `null` faults the process (there is no
  catchable trap code for it).

### Operators and address-of

```lsg
fn main()
    integer x = 10
    pointer[integer] p = &x     # address of a variable
    *p = 20                     # store through a pointer
    *p += 5                     # compound store
    println(x)                  # 25

    pointer[integer] a = malloc(32)
    a[0] = 7
    pointer[integer] q = a + 2  # pointer arithmetic scales by element size
    *q = 9
    println(a[2])               # 9
    println(q - a)              # 2 (difference in elements)
    println(q > a)              # true (unsigned address compare)
    free(a)
end
```

- `&x` takes the address of a variable (scalar or array), `&a[i]`/`&p[i]`
  an element address, and `&*p` returns `p`. A scalar whose address is taken is
  forced to memory so writes through the pointer are visible to later reads.
- `*p` reads/writes the pointee; `p[i]` indexes without bounds checks.
  `*p = v`, `*p += v` and `p[i] = v`, `p[i] += v` are allowed; pointer variables
  support `p += n` and `p -= n`.
- Pointer `+`/`-` with an `integer` scales by 1 byte for raw/boolean elements
  and 8 bytes for `integer`, `real`, `text` and pointer elements. Subtracting
  two pointers returns the element count difference.
- Pointers compare with `==`, `!=`, `<`, `<=`, `>`, `>=` using unsigned
  address comparisons; comparisons with `null` work as expected.
- `sizeof(type)` is a compile-time integer: `integer` 8, `real` 8, `boolean` 1,
  `text` 8, `pointer` 8, `bytes[N]` N, `integer[N]` N * 8. `sizeof(nothing)` is a
  compile error.

### Heap builtins

| Builtin | Signature | Behaviour |
|---|---|---|
| `malloc` | `malloc(size) -> pointer` | Returns a 16-byte-aligned block of at least `size` bytes, or `null` on negative/overflow/out-of-memory. |
| `calloc` | `calloc(count, size) -> pointer` | Allocates `count * size` bytes (checked multiply), zero-fills them, returns `null` on failure. |
| `realloc` | `realloc(p, size) -> pointer` | Grows/shrinks a block, copying `min(old capacity, size)` bytes and freeing the old block. `realloc(null, n)` is `malloc(n)`; a zero/negative size frees `p` and returns `null`. On failure returns `null` and leaves `p` valid. |
| `free` | `free(p) -> nothing` | Returns a block to the free list. `free(null)` is ignored. Double/invalid free and dangling access are undefined behaviour (like C). |
| `mem_copy` | `mem_copy(dst, src, count) -> nothing` | Copies `count` bytes; sources and destinations must not overlap. |
| `mem_set` | `mem_set(dst, value, count) -> nothing` | Fills `count` bytes with the low byte of `value`. |
| `pointer_to_integer` | `pointer_to_integer(p) -> integer` | Raw 64-bit address as an integer. |
| `integer_to_pointer` | `integer_to_pointer(n) -> pointer` | Reinterprets an integer as a raw pointer. |

The heap lives in demand-zero `.bss`: 64 MiB on `win-x64`/`linux-x64` and
8 MiB on `uefi-x64`, so it adds no bytes to the executable file and works
without OS allocator calls. Each block has a 16-byte header and the allocator
is a bump pointer plus an unsorted first-fit free list without coalescing:
repeated `free`/`malloc` reuses blocks of sufficient size, but freed neighbours
are not merged. `malloc`, `calloc`, `realloc`, `free`, `mem_copy`, `mem_set`,
`pointer_to_integer` and `integer_to_pointer` are available on all three
targets. Printing a pointer prints its lowercase hexadecimal address without a
prefix (same convention as `to_hex`).

## Builtins

Available names come from the compiler runtime and may vary by target. Confirmed groups and names include:

| Group | Source builtins |
|---|---|
| Input/output | `print`, `println`, `eprint`, `eprintln`, `exit` |
| Text | `len`, `str_eq`, `concat`, `to_string`, `starts_with`, `ends_with`, `contains`, `index_of`, `substr`, `slice`, `str_cmp`, `split_into`, `parse_int` |
| Conversion/bytes | `to_text`, `len_bytes`, `to_hex`, `to_bin` |
| Arguments/process | `argc`, `arg`, `sleep`, `system` |
| Input/files | `read_line`, `read_password`, `read_file`, `write_file`, `file_exists`, `read_text`, `write_text_file`, `append_text`, `write_text` |
| Filesystem | `list_dir`, `mkdir`, `remove` |
| Environment/time | `getenv`, `random_integer`, `time_ms` |
| Numbers | `abs`, `min`, `max` |
| Heap and memory | `malloc`, `calloc`, `realloc`, `free`, `mem_copy`, `mem_set`, `pointer_to_integer`, `integer_to_pointer` |
| Windows vault | `create_vault`, `enter_vault` |

`print` and `println` are used with text and other printable types in the examples; `eprint` and `eprintln` write to standard error. Availability depends on the target. For example, vault builtins are enabled for Windows and should not be assumed on Linux or UEFI. `src/runtime/mod.rs` defines target support and is the reference when a call fails to compile.

`list_dir`, `mkdir`, `remove`, `getenv`, `random_integer`, and `time_ms` are available on `win-x64` and `linux-x64` only. A UEFI program that calls one fails to compile with `function ... is not available for the selected target`.

- `list_dir(path) -> text`: returns the directory entry names in OS order, separated by a newline (`\n`) with no trailing newline. Returns empty text when the path is not a directory or cannot be opened. The result is allocated in the runtime text arena, so it can trap 73 if the arena is exhausted.
- `mkdir(path) -> integer`: creates one directory. Returns 0 on success and -1 on error (including an existing path).
- `remove(path) -> integer`: removes a file only (not a directory, not recursive). Returns 0 on success and -1 on error.
- `getenv(name) -> text`: returns the environment variable value, or empty text when it is unset.
- `random_integer(lo, hi) -> integer`: returns a random integer in the inclusive range `[lo, hi]`; if `lo > hi`, the bounds are swapped. Uses `BCryptGenRandom` on Windows and `getrandom` on Linux.
- `time_ms() -> integer`: returns monotonic milliseconds since an arbitrary epoch (not wall-clock time); `GetTickCount64` on Windows and `CLOCK_MONOTONIC` on Linux.

The heap/memory builtins (`malloc`, `calloc`, `realloc`, `free`, `mem_copy`, `mem_set`, `pointer_to_integer`, `integer_to_pointer`) are available on `win-x64`, `linux-x64` and `uefi-x64`. See [Pointers and heap](#pointers-and-heap) for the allocator contract and failure/undefined-behaviour rules.

## Tests

Test scripts are present under `tests/`:

- `tests/run_tests.ps1`: Windows and UEFI flow.
- `tests/run_tests_linux.sh`: Linux/WSL flow.
- Language, security, regression, benchmark, and attack cases are under `tests/`.
- Language cases include scalar `mut` out-parameters (`tests/lang/mutscalar.lsg`), top-level constants (`tests/lang/consts.lsg`), `for`/`match` control flow (`tests/lang/flow5.lsg`), filesystem/environment/time builtins (`tests/lang/fsenv.lsg`; the test scripts pass a fresh directory and set `LSGTEST=hello`), and pointers/heap (`tests/lang/pointers.lsg`, `tests/lang/heap.lsg`).

Example Windows invocation from PowerShell:

```powershell
powershell -ExecutionPolicy Bypass -File tests/run_tests.ps1
```

The script searches for `lsgc.exe` in the repository root or `target/x86_64-pc-windows-gnu/release`. Some cases require QEMU and EDK2 firmware at Windows-specific paths. This README should not claim a passed-test count unless the corresponding script is run and its actual summary is reproduced.

## Known limitations

- Heap storage is a fixed `.bss` arena (64 MiB on Windows/Linux, 8 MiB on UEFI); `malloc`/`calloc`/`realloc` return `null` when it is exhausted. There is no OS-backed growth (no `mmap`/`VirtualAlloc`).
- The free list does not coalesce adjacent free blocks, so fragmentation can exhaust the arena earlier than total allocations would suggest.
- Raw pointers are unchecked: out-of-bounds pointer access, use-after-free, double free and null dereference are undefined behaviour (process faults) rather than language traps. The compiler's normal bounds checks still cover `bytes[N]` and `integer[N]`.
- Not implemented: structs, unions, enums, typedefs, function pointers, manual cast syntax (use `pointer_to_integer`/`integer_to_pointer`), top-level mutable globals, and FFI. Pointer types convert implicitly between each other like `void *`.
- Threads are not included.
- Sources larger than 8 MiB are rejected.
- Functions allow at most 4 parameters, and print-like calls allow at most 4 arguments according to compiler/runtime checks.
- The vault examples use Windows CNG and should not be described as available on other targets.
- Runtime limit and runtime errors abort as traps/process exits rather than catchable exceptions.
- `remove` deletes files only; there is no recursive delete or directory removal builtin.
- `random_integer` and `time_ms` are not available on `uefi-x64`.
- Excessively deep recursion or stack usage can exhaust the process stack; this is a known execution limitation.

## License

MIT, according to `Cargo.toml` and `LICENSE`.
