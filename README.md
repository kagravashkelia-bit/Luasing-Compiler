# Luasing

Luasing (`lsgc`) is a Rust compiler for the Luasing language. It compiles `.lsg`
source files to native x86-64 executables without an external assembler or
linker: it generates PE32+ images for Windows/UEFI or static ELF64 images for
Linux. The Rust project uses no external crates.

The language syntax is English-like and compact: `task`, `make`, `give`, `when`,
`otherwise`, `repeat`, `say` and `end`. Heterogeneous low-level features are
first-class: typed pointers, heap allocation, records, unions, enums, aliases,
explicit casts, function pointers and mutable globals.

## Contents

- [Project status](#project-status)
- [Building the compiler](#building-the-compiler)
- [Compiling a program](#compiling-a-program)
- [Targets](#targets)
- [Basic syntax](#basic-syntax)
- [Types](#types)
- [Functions](#functions)
- [Records, unions, enums and aliases](#records-unions-enums-and-aliases)
- [Top-level constants and globals](#top-level-constants-and-globals)
- [Pointers, casts, function pointers and heap](#pointers-casts-function-pointers-and-heap)
- [Foreign tasks (FFI)](#foreign-tasks-ffi)
- [Builtins](#builtins)
- [Tests](#tests)
- [Known limitations](#known-limitations)

## Project status

The repository includes a compiler, examples, and test suites for Windows, Linux
and UEFI. Verified in this environment:

- `cargo build --release`: successful.
- `cargo test`: 4 passed, 0 failed (library unit tests).
- Windows/UEFI suite (`tests/run_tests.ps1`): 114 passed, 0 failed.
- Linux suite (`tests/run_tests_linux.sh`): 94 passed, 0 failed (WSL with the
  release `lsgc.exe` emitting `linux-x64`).
- Real UEFI boots of `tests/uefi/uefi_input.lsg` and a pointer/heap record/pointer program printed the expected output.

## Building the compiler

Requirements: Rust/Cargo and, for running or testing targets, tools appropriate
to the host system.

```powershell
cargo build --release
```

The generated executable is under `target/release` (for example
`target/release/lsgc.exe` on Windows). To run through Cargo without creating a
persistent binary:

```powershell
cargo run --release -- examples/hola.lsg -o hola.exe
```

## Compiling a program

```text
lsgc <source.lsg> [options]
```

Options:

- `-o <path>` / `--output <path>`: output path.
- `--target <target>`: `win-x64`, `linux-x64`, `uefi-x64` or `native`.
- `--triton`: enables extra optimizations (magic-number division/remainder).
- `-h`, `--help`; `-V`, `--version`.

Examples:

```powershell
lsgc examples/hola.lsg -o hola.exe
lsgc examples/hola.lsg --target linux-x64 -o hola
lsgc examples/arranque.lsg --target uefi-x64 -o arranque.efi
lsgc examples/hola.lsg --triton -o hola.exe
```

If `-o` is omitted, the output uses the target's default extension: `.exe` for
Windows, `.efi` for UEFI, no suffix for Linux.

## Targets

| Target | Format | Use | Notable support |
|---|---|---|---|
| `win-x64` | PE32+ console | 64-bit Windows | Runtime APIs, filesystem/environment/time builtins, Windows vault. |
| `linux-x64` | Static syscall-based ELF64 | 64-bit Linux | No libc in the output; filesystem/time builtins use raw syscalls. |
| `uefi-x64` | PE32+ UEFI application | UEFI firmware | Compiler-emitted entry and console; no filesystem/env/random/clock builtins. |

All three targets support pointers, heap allocation, casts, records, unions,
enums, aliases, function pointers and mutable globals. The heap is a fixed
`.bss` arena (64 MiB on Windows/Linux, 8 MiB on UEFI).

## Basic syntax

- Comments: `#` to end of line only.
- Every block ends with `end`; there are no braces or semicolons.
- Declarations read like English: `make name: type = value`.
- Functions are `task name(params) -> type` ... `end`.
- Return values with `give value`.
- Conditions use `when` / `otherwise` / `otherwise when`.
- Infinite loops use `repeat` ... `end`; `while cond ... end` and
  `for i in start..end ... end` are also available.
- `break` and `continue` work inside loops.

```lsg
# hello.lsg
task main()
    make x: integer = 2
    make y: integer = 3
    say("2 + 3 = ", x + y)
end
```

Old keywords (`fn`, `return`, `if`, `else`, `loop`, `var`) are rejected with
a message pointing to `task`, `give`, `when`, `otherwise`, `repeat` and `make`.

## Types

| Type | Meaning |
|---|---|
| `integer` | Signed 64-bit integer (alias `int`). |
| `real` | IEEE-754 double (aliases `float`, `double`). |
| `boolean` | `true` / `false`, stored as 1 byte in memory. |
| `text` | UTF-8 text value (pointer to a NUL-terminated string). |
| `bytes[N]` | Stack byte array, `N` up to 1 MiB. |
| `integer[N]` | Stack 64-bit integer array, `N` up to 131072. |
| `pointer` | Raw byte pointer (`pointer[bytes]` is identical). |
| `pointer[T]` | Typed pointer to `integer`, `real`, `boolean`, `text`, a record/union or another pointer. |
| `record` / `union` name | Aggregate value declared at top level. |
| `task(T1, T2) -> R` | Function pointer type (return optional). |
| alias name | Resolves to the aliased type. |
| `nothing` | No return value (void). |

`sizeof(type)` is a compile-time integer: `integer` 8, `real` 8, `boolean` 1,
`text` 8, `pointer` 8, `task(...)` 8, `bytes[N]` N, `integer[N]` N * 8 and a
record/union its aligned layout size.

Arrays are initialized with `[v0, v1, ...]` or `zero`; bounds are checked and
out-of-range access traps with code 70.

## Functions

```lsg
task add(a: integer, b: integer) -> integer
    give a + b
end

task main()
    say(add(2, 3))
end
```

- At most 4 parameters per task and at most 4 arguments per call/print.
- `main` takes no parameters and returns `integer` or `nothing`.
- Parameters are passed by value unless marked `mut`.
- `mut name: scalar` is an out-parameter: the caller passes a variable (or array
  element/global) and the callee writes through a pointer to the caller's slot.
- `mut name: bytes[N]` / `mut name: integer[N]` passes the array by pointer.
- `mut` is not supported on `text` or records.
- A pointer parameter without `mut` already shares its pointee: `*p = ...` and
  `p[i] = ...` write the caller's memory.
- Function pointers can be parameters (`f: task(integer) -> integer`) and return
  values; call them with `f(x)`.

```lsg
task swap(mut a: integer, mut b: integer)
    make t: integer = a
    a = b
    b = t
end
```

## Records, unions, enums and aliases

```lsg
alias Count = integer

record Point
    x: integer
    y: integer
end

union Bits
    i: integer
    b: bytes[8]
end

enum Color
    red
    green
    blue
end

task main()
    make p: Point = Point(1, 2)   # positional constructor
    make q: Point = p             # value copy
    p.x += 10
    say(p.x)                      # 11
    say(q.x)                      # 1
    make z: Point = zero          # all bytes zero
    make pp: pointer[Point] = &p
    pp.y = 99                     # pointer auto-dereference for fields
    say(p.y)                      # 99
    say(sizeof(Point))            # 16

    make bits: Bits = zero
    bits.i = 65
    say(bits.b[0])                # 65 (little-endian layout)
    bits.b[1] = 66
    say(bits.i)                   # 16961

    make c: Color = Color.green
    say(c)                        # 1
    match c
    case Color.green
        say("green")
    otherwise
        say("other")
    end
end
```

- Records align each field to 8 bytes for scalars/pointers/records and 1 byte
  for booleans/byte arrays; the total size is aligned to the largest field
  alignment. Unions put every field at offset 0 and take the largest field size.
- Field access works on record values (`p.x`), record lvalues (`box.p.x`),
  pointers to records (`pp.x`, same as `(*pp).x`) and pointer elements
  (`ptr[i].x`).
- `zero` initializes every byte to 0; `RecordName(...)` initializes fields in
  declaration order (`union` takes one value for its first field). Nested record
  fields accept nested constructors, record values or `zero`.
- Record value copying (`make q: Point = p`, `q = p`, `box.p = p`) copies the
  bytes. Records can be passed to tasks and returned from tasks by value: the
  callee receives its own copy for parameters, and record returns use a hidden
  destination pointer (callers can write `make q: Point = make_point()` or
  `make_point().x`).
- Enum members are integer constants (`Color.red` is 0, `Color.green` is 1 and
  so on; `member = 42` sets an explicit value). An enum type name is an
  `integer` at runtime and can be used in
  `match` cases.
- `alias Name = type` declares a type alias; aliases must be declared before
  use. Aliases work for scalar, pointer, array, record and function pointer
  types.

## Top-level constants and globals

`const NAME: type = literal` is compile-time only: every use is folded to the
literal. Supported types: `integer`, `boolean`, `text` and `integer[N]` array
literals. Constants may be declared in any order.

`make NAME: type = literal` declares a mutable global. Globals live in `.bss`
and are initialized once at the start of `main`; they can be read, assigned,
passed as `mut` arguments and have their address taken.

```lsg
make counter: integer = 0
make table: integer[3] = [10, 20, 30]
make origin: Point = zero

task main()
    counter += 1
    table[1] = 22
    origin.x = 11
    say(counter)        # 1
    say(table[1])       # 22
    say(origin.x)       # 11
end
```

Supported global initializers: integer, real, boolean, text, `null` for
pointer/task globals, array literals/`zero`, `zero` for any type, and record
constructors (including nested constructors) such as
`make origin: Point = Point(3, 4)`. Global arrays and records are mutable and
can be indexed/addressed normally.

## Pointers, casts, function pointers and heap

### Pointers

- `pointer` is a raw byte pointer; `pointer[integer]`, `pointer[real]`,
  `pointer[boolean]`, `pointer[text]`, `pointer[Record]` and nested pointer
  types are typed pointers.
- `null` is the null pointer.
- All pointer types are mutually assignable like `void *`, and also assignable
  to/from function pointers.
- `&x` takes an address (variable, array element, field or global); `&*p`
  returns `p`.
- `*p` reads/writes the pointee; `p[i]` indexes without bounds checks.
  `*p = v`, `*p += v`, `p[i] = v`, `p[i] += v`, `p += n`, `p -= n` are supported.
- Pointer arithmetic scales by the element size (1 byte for raw/boolean, 8 for
  scalar/pointer elements, record size for `pointer[Record]`). Subtracting two
  pointers yields the element count difference.
- Pointer comparisons use unsigned address comparisons; function pointers only
  support `==` and `!=`.
- Dereferencing or storing through `null` traps with code 76. Invalid or
  double `free` traps with code 77. Out-of-bounds pointer access and
  use-after-free remain raw-pointer undefined behaviour (process fault), as in
  C. Array bounds checks still protect `bytes[N]`/`integer[N]`.

### Casts

`value as type` converts explicitly at higher precedence than `+`/`-`/`*`:

```lsg
make a: integer = 2.9 as integer     # 2, truncates toward zero
make r: real = 5 as real             # 5.0
make b: boolean = 2 as boolean       # true (nonzero)
make p: pointer[integer] = malloc(16) as pointer[integer]
make addr: integer = p as integer
```

Supported conversions: integer/boolean/real between each other (real to integer
truncates, integer to boolean is `!= 0`), and any pointer/function pointer to or
from any pointer/function pointer, `integer` or `boolean` (bit reinterpret).

### Function pointers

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

A task name used as a value produces a function pointer (its code address);
function pointer variables can be called with `f(args)`, passed, returned,
compared with `null` and cast to/from pointers or integers. Function pointers
do not support arithmetic.

### Heap builtins

| Builtin | Signature | Behaviour |
|---|---|---|
| `malloc` | `malloc(size) -> pointer` | 16-byte aligned block of at least `size` bytes, or `null` on negative/overflow/out-of-memory. |
| `calloc` | `calloc(count, size) -> pointer` | Checked `count * size`, zero-filled, or `null` on failure. |
| `realloc` | `realloc(p, size) -> pointer` | Copies `min(old capacity, size)` and frees the old block. `realloc(null, n)` is `malloc(n)`; zero/negative size frees `p` and returns `null`; failure leaves `p` valid and returns `null`. |
| `free` | `free(p) -> nothing` | Returns a block to the free list; `free(null)` is ignored. |
| `mem_copy` | `mem_copy(dst, src, count) -> nothing` | Copies `count` bytes (ranges must not overlap). |
| `mem_set` | `mem_set(dst, value, count) -> nothing` | Fills `count` bytes with the low byte of `value`. |
| `pointer_to_integer` | `pointer_to_integer(p) -> integer` | Raw 64-bit address. |
| `integer_to_pointer` | `integer_to_pointer(n) -> pointer` | Reinterprets integer as a raw pointer. |

The heap is demand-zero `.bss` (64 MiB Windows/Linux, 8 MiB UEFI) with a
16-byte header per block, a bump pointer and an unsorted first-fit free list
without coalescing. All heap/memory builtins are available on all three targets.
Printing a pointer prints its lowercase hex address without a prefix.

## Foreign tasks (FFI)

On `win-x64`, `foreign "dll" task name(params) -> type` declares an external
DLL function using the Microsoft x64 calling convention. The compiler adds the
DLL import to the PE import table and emits a direct indirect call:

```lsg
foreign "kernel32.dll" task GetCurrentProcessId() -> integer
foreign "kernel32.dll" task GetTickCount64() -> integer

task main()
    say(GetCurrentProcessId() > 0)
    say(GetTickCount64() >= 0)
end
```

Foreign parameters and return types support `integer`, `boolean`, `text`,
pointer/task-pointer types and `nothing` (no `real`, records or arrays, and no
`mut`). Foreign tasks can be called directly; their names cannot be redefined.
On `linux-x64` and `uefi-x64` a `foreign` declaration is rejected at compile
time because those targets do not link a system dynamic loader.

## Builtins

| Group | Builtins |
|---|---|
| Output | `say` (newline), `show` (no newline), `eprint`, `eprintln`, `exit` — `print`/`println` accepted as aliases of `show`/`say` |
| Text | `len`, `str_eq`, `concat`, `to_string`, `starts_with`, `ends_with`, `contains`, `index_of`, `substr`, `slice`, `str_cmp`, `split_into`, `parse_int`, `trim`, `trim_start`, `trim_end`, `chomp`, `replace`, `upper`, `lower`, `to_char` |
| Conversion/bytes | `to_text`, `len_bytes`, `to_hex`, `to_bin` |
| Arguments/process | `argc`, `arg`, `sleep`, `system` |
| Input/files | `read_line`, `read_password`, `read_file`, `write_file`, `file_exists`, `read_text`, `write_text_file`, `append_text`, `write_text` |
| Filesystem/env/time (Win/Linux) | `list_dir`, `mkdir`, `remove`, `getenv`, `random_integer`, `time_ms` |
| Numbers | `abs`, `min`, `max` |
| Heap and memory | `malloc`, `calloc`, `realloc`, `free`, `mem_copy`, `mem_set`, `pointer_to_integer`, `integer_to_pointer` |
| Windows vault | `create_vault`, `enter_vault` |

`list_dir`, `mkdir`, `remove`, `getenv`, `random_integer` and `time_ms` are
unavailable on `uefi-x64` (compile error). Vault builtins use Windows CNG and are
Windows-only. `show`/`say`/`eprint`/`eprintln` accept up to 4 arguments and print
text, integer, real, boolean, pointer or function pointer values.

## Tests

- `tests/run_tests.ps1`: Windows and UEFI flow (`powershell -ExecutionPolicy Bypass -File tests/run_tests.ps1`).
- `tests/run_tests_linux.sh`: Linux/WSL flow (`bash tests/run_tests_linux.sh`).
- Language cases include `tests/lang/pointers.lsg`, `heap.lsg`,
  `mutscalar.lsg`, `consts.lsg`, `flow5.lsg`, `fsenv.lsg`,
  `tests/lang/advanced.lsg` (aliases, records, unions, enums, casts, globals,
  task pointers), `tests/lang/records.lsg` (records by value, nested and global
  constructors) and `tests/lang/ffi.lsg` (Windows foreign tasks).

Test counts in this README must match the scripts' actual `result:` line; run
the suites before updating them.

## Known limitations

- Enums are named integer constants, not distinct runtime types; enum types are
  `integer` and do not reject other integers.
- Heap storage is a fixed `.bss` arena (64 MiB / 8 MiB UEFI) with no OS-backed
  growth; the free list does not coalesce adjacent free blocks.
- Raw pointer out-of-bounds access and use-after-free remain process-fault
  undefined behaviour (raw pointers carry no bounds/lifetime metadata). Null
  dereference traps with code 76 and invalid/double free traps with code 77.
- Foreign tasks (`foreign "dll" task ...`) are only available on `win-x64`.
  Linux/UEFI outputs are static images without a dynamic loader.
- Records are copied into callee frames by value; very large records are still
  limited by the 1 MiB function stack frame budget.
- Not implemented: bitfields, top-level function-pointer initializers other than
  `null`, threads, debug info/LSP/REPL. `print`/`println` remain aliases for
  compatibility with older Luasing sources.
- Sources larger than 8 MiB are rejected; at most 4 parameters per task and 4
  arguments per call/print; recursion depth is bounded by an explicit stack
  budget trap (code 75); array bounds trap 70, division trap 71, shift trap 72,
  text arena trap 73, overflow trap 74.

## License

MIT, according to `Cargo.toml` and `LICENSE`.
