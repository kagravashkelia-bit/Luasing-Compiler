# Luasing C ABI v1

This document fixes the boundary between Luasing and C, C++ and assembly.
It is the contract the compiler implements for `export task` and for
`foreign task` declarations without a DLL name. The direct (no-linker)
executable mode is unchanged: boundary declarations are only valid in object
mode (`--emit-object`), and using one in direct mode is a compile error with
a help line, never a silent no-op.

## Syntax

```lsg
foreign task c_add(a: integer, b: integer) -> integer
foreign task asm_popcount(x: integer) -> integer

export task luasing_add(a: integer, b: integer) -> integer
    give a + b
end
```

- `foreign "dll" task ...` keeps working on `win-x64` exactly as before: an
  import through the DLL's import table.
- `foreign task ...` (no DLL) declares an external symbol that the system
  linker resolves. It is valid only in object mode; in direct mode the
  compiler reports that the declaration needs `--emit-object`.
- `export task ...` declares a global symbol visible to C, C++ and assembly.
  It is valid only in object mode; in direct mode the compiler reports the
  error with a help line.
- `foreign` and `export` are the unsafe boundary and are visible in the
  syntax: everything that crosses is plain data and pointers.
- C++ crosses the boundary only through `extern "C"`. No class, template or
  exception crosses; the C++ side catches its own exceptions.

## Type mapping

| Luasing | C | Notes |
|---|---|---|
| `integer` | `int64_t` | Never `int` or `long`. |
| `real` | `double` | Win64: `xmm0`–`xmm3` by position. SysV: `xmm0`–`xmm7` in floating-point order, with counters separate from the integer ones. |
| `boolean` | `uint8_t` (0/1) | Normalised on entry and on return; only the low byte is valid. |
| `pointer`, `pointer[T]` | `void *`, `T *` | Unsafe zone. |
| `text` | `const char *` | UTF-8 with a NUL terminator, borrowed: the callee neither frees nor stores it. |
| `nothing` | `void` | |
| `mut x: T` (scalar) | `T *` | An explicit out-pointer at the boundary. |
| record / array by value | forbidden in v1 | Compile error with help: pass a `pointer` plus its length. |
| task-pointer / callback | function pointer | A `foreign task` parameter of type `task(...) -> ...` accepts a task name (or `null`); the compiler generates a C-ABI trampoline that calls the task. `mut` in the callback type is part of the signature and crosses as `T *`. Pointers held in variables cannot cross, and C cannot pass a callback into an exported task (compile error). |
| parameters | up to 32 | Stack according to the platform ABI; no varargs (`printf` is wrapped in C). |

## Calling convention

The boundary uses the **C ABI of the platform**, not the internal calling
convention of Luasing:

- **Linux (System V AMD64)**: integer arguments in `rdi, rsi, rdx, rcx, r8,
  r9`, floating-point arguments in `xmm0`–`xmm7` with independent counters;
  further arguments on the stack in order; the stack is 16-byte aligned at
  the `call`; integer return in `rax`, floating-point return in `xmm0`, a
  1-byte `boolean` return in `al` (the caller masks the low byte).
- **Windows (Microsoft x64)**: argument position decides the register: an
  integer in `rcx, rdx, r8, r9`, a `double` in `xmm0`–`xmm3`, in the same
  positions; 32 bytes of shadow space are reserved by the caller; arguments
  after the fourth are on the stack starting at `[rsp+32]`; `boolean`
  results are normalised in `al`.

The internal Luasing calling convention (four register arguments between
Luasing tasks) does not change: only `export`/`foreign` boundaries use the
platform C ABI.

## Memory, traps and lifetime

- Luasing's heap is its own arena with a 16-byte header. Its pointer is
  never freed with C `free`, and a C `malloc` pointer is never freed with
  Luasing's `free`. Every example documents the owner and who releases it.
- A Luasing trap ends the process. It is not a recoverable exception in C or
  C++.
- `text` arguments are borrowed `const char *` strings owned by the caller
  for the duration of the call.
- V1 is single-threaded; crossing the boundary from another thread is not
  supported.

## Initialisation and `main`

- When C or C++ owns `main`, the emitted object exports a generated,
  idempotent `luasing_init(void)` that initialises globals, the arena and
  the stack limit. It must be called before the first exported task. The
  generated header declares it.
- When the `.lsg` program has a `main` and is compiled to an object, the
  object exports a C-compatible `main` that calls `luasing_init()` and then
  the Luasing `main`.
- In Linux ELF object files the generated `luasing_init` and generated C
  `main` are **weak** symbols, so two Luasing objects can be linked together
  without a duplicate-symbol error. On Windows COFF, older linkers do not
  resolve weak external defaults reliably, so the generated boundary labels
  remain local: an object without a `task main` exports a strong
  `luasing_init`, and an object with its own `task main` exports neither
  generated entry point. `export task luasing_init` and `export task main`
  are reserved and rejected with a clear diagnostic.

## Callbacks

Since Z07 a task-pointer passed to C is a generated trampoline
(`__cb_N`) bound to that task and signature: it reads the platform C ABI
arguments (SysV or Microsoft x64), converts them to the internal convention,
calls the task and converts the result back. `mut` scalars in the callback
type are out-pointers, exactly as the Luasing type declares; passing a task
whose `mut` flags differ is a type error. Callbacks are one-way (Luasing →
C): a task pointer stored in a variable cannot cross, and an exported task
cannot take or return a task-pointer.

## Status

- `linux-x64` object mode: implemented (System V AMD64): `foreign task` calls,
  exported SysV wrappers, `luasing_init()`, C-compatible `main` and
  `--emit-header`. ELF objects contain an empty `.note.GNU-stack` section, so
  a linked binary does not get an executable stack by default.
- `win-x64` object mode: implemented (Microsoft x64): COFF objects (symbols,
  `REL32` relocations), generated wrappers for `export task` (position-based
  `rcx/rdx/r8/r9` and `xmm0`–`xmm3`, 32-byte shadow space, stack from
  `[rsp+32]`), `real` in `foreign task` and existing `foreign "dll" task`,
  `luasing_init()`, C-compatible `main` and `--emit-header`.
- `languages`: C, C++ through `extern "C"` and external assembly (GAS on
  Linux, NASM on Windows) are demonstrated in `examples/interop/`.

## Rejections (all with a diagnostic that names the fix)

- Using `export task` or `foreign task` without a DLL in direct mode.
- A record or an array by value in a boundary signature (including
  `mut a: bytes[N]` / `mut a: integer[N]`).
- `mut` on a `foreign "dll" task` parameter on Windows: the DLL side declares
  its own pointer. (Plain object-mode `foreign task` accepts `mut` scalars as
  out-pointers; see the type mapping above.)
- `mut` written where the language does not accept it (before the type, on
  a return type).
- The same name declared as both `export task` and `foreign task`, or
  duplicated in any other way, including `export task luasing_init` and
  `export task main`.
- A `mut` boolean (`boolean` out-pointer): the C side passes a `uint8_t *`,
  while the internal out-parameter writes a machine word; use a `pointer` or
  an `integer` out-parameter instead.

## Versioning

This is version 1 of the boundary. Any change to the type mapping, the
argument rules, or the `luasing_init` contract is a new version and a new
document.
