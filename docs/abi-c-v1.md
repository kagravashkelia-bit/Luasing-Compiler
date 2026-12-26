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

Each emitted object carries its own globals, arena and stack state, and
each object is initialised exactly once, idempotently: initialising an
object that is already initialised is a no-op and never resets its
globals, so a value mutated through an exported task survives any later
initialisation call.

- When C or C++ owns `main`, call the generated `luasing_init(void)` once
  before the first exported task. The generated header declares it. One
  call is enough no matter how many Luasing objects are linked: the public
  `luasing_init` symbol belongs to whichever object the linker kept (see
  below) and initialises that object, and every exported task wrapper
  first ensures that **its own** object is initialised before running.
  Exports of the other objects are therefore safe after that single call,
  in either link order. An exported task called before any
  `luasing_init()` is likewise safe: its wrapper initialises its object
  first. Calling `luasing_init()` once up front is still the documented
  entry point; it initialises one object eagerly instead of on first use.
- When the `.lsg` program has a `task main` and is compiled to an object,
  the object exports a C-compatible `main` (on both ELF and COFF) that
  initialises its own object and then calls the Luasing `main`, plus
  `luasing_init` and any `export task` symbols. Library objects linked
  alongside it need no extra call: their exports initialise them on first
  entry, as above.
- A library object (no `task main`) exports `luasing_init` and its
  `export task` symbols, and no `main`. An object with neither exports
  nor `task main` exports only `luasing_init`; linking it alongside other
  Luasing objects is allowed and its state is simply unreachable from C.
- The generated `luasing_init` never causes a duplicate-symbol error when
  several Luasing objects are linked: it is a **weak** symbol in Linux ELF
  objects and a **COMDAT** symbol in Windows COFF objects, so the linker
  keeps one copy. Which copy is kept does not matter, because of the
  per-object initialisation in each exported wrapper described above.
- The generated C `main` is a **strong** symbol on both ELF and COFF.
  Exactly one `main` may exist in the final program: linking two Luasing
  objects that both have a `task main`, or a Luasing object with
  `task main` together with a C `main`, is a duplicate-symbol link error.
  No `main` is ever silently discarded or chosen by link order.
- Global initialisers are literal values; no user code runs during
  initialisation, so initialisation cannot re-enter itself through
  Luasing code. V1 is single-threaded (see above); entering an exported
  task or a callback from a signal handler or another thread is not
  supported.
- `export task luasing_init` and `export task main` are reserved and
  rejected with a clear diagnostic.

## Callbacks

Since Z07 a task-pointer passed to C is a generated trampoline
(`__cb_N`) bound to that task and signature: it reads the platform C ABI
arguments (SysV or Microsoft x64), converts them to the internal convention,
calls the task and converts the result back. `mut` scalars in the callback
type are out-pointers, exactly as the Luasing type declares; passing a task
whose `mut` flags differ is a type error. Callbacks are one-way (Luasing →
C): a task pointer stored in a variable cannot cross, and an exported task
cannot take or return a task-pointer. A callback trampoline ensures its
own object is initialised before calling the task, exactly like an
exported task wrapper, so C may invoke a stored callback even if no
`luasing_init()` call has happened yet.

## Status

- `linux-x64` object mode: implemented (System V AMD64): `foreign task` calls,
  exported SysV wrappers, `luasing_init()`, C-compatible `main` and
  `--emit-header`. Several Luasing objects link together under the
  multi-object initialisation contract above. ELF objects contain an empty
  `.note.GNU-stack` section, so a linked binary does not get an executable
  stack by default.
- `win-x64` object mode: implemented (Microsoft x64): COFF objects (symbols,
  `REL32` relocations), generated wrappers for `export task` (position-based
  `rcx/rdx/r8/r9` and `xmm0`–`xmm3`, 32-byte shadow space, stack from
  `[rsp+32]`), `real` in `foreign task` and existing `foreign "dll" task`,
  `luasing_init()`, C-compatible `main` and `--emit-header`. Several Luasing
  objects link together under the multi-object initialisation contract
  above.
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
document. Making the implementation honour this contract where it
previously did not — every linked object initialising, no `main`
silently discarded — is a conformance fix, not a new version: the
C-facing signatures and the one-`luasing_init()`-call rule are unchanged.
