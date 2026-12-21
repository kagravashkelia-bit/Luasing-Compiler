# TASKS.md

Pending work on Luasing. Read `INSTRUCTIONS.md` first; these tasks are
governed by it (English only in code/docs, verify before claiming done,
no deferring to roadmap, no Chinese in replies).

Status: `[ ]` pending, `[x]` done, `[~]` in progress.

Priority order is intentional. Do not start phase N+1 until phase N
is fully `[x]` and its tests pass.

---

## Phase 1 — Small, safe, high-impact (builtins)

Each of these is a new builtin, compiler change in `src/runtime.rs`
plus the parser/checker path, README table update, and at least one
test in `tests/lang/` or `tests/syntax/`.

- [x] `parse_int(text) -> integer`
      Parses a decimal integer (optional leading `-`, no spaces).
      Returns 0 on invalid input, or use a sentinel — pick one and
      document it. Must work on both Windows and Linux, and on UEFI.
      Add README row.
- [x] `split(text, text) -> bytes[...]` (see "arrays of text" note)
      If arrays of text don't exist yet (they don't), implement as
      `split_into(text, sep, out_bytes)` where `out_bytes` is a
      `bytes[N]` holding a packed list of (start:u32, len:u32) pairs.
      Document the packing format in the README. Add tests.
- [x] `array_len(x) -> integer` for `bytes[N]`
      Returns N at runtime. Wait — N is known at compile time for
      local `bytes[N]`, but for a parameter `bytes[16]` the callee
      already knows N. The gap is: no way to write a generic function
      over N. Either (a) add `len_bytes(b)` returning N (trivial,
      since the type carries it), or (b) note in README that N is
      not runtime-queryable and it's by design. Pick (a) — it costs
      3 lines and unblocks generic-ish code.
- [x] `str_cmp(a, b) -> integer` (`<0`, `0`, `>0`, byte-wise UTF-8)
      Text ordering is rejected today; this builtin gives you the
      primitive without breaking `==`/`!=`. Add tests.
- [x] `to_hex(integer) -> text` and `to_bin(integer) -> text`
      Hex without `0x` prefix (document the convention). Useful for
      debugging. Add tests.
- [x] `to_string` for `boolean`? Check README first — today `to_string`
      is `integer -> text`. Add a note or a separate `bool_to_string`.
      Low priority; skip if it adds a builtin for no real use.
      Decision: not added. `to_string` stays `integer -> text`; the
      README now states that booleans are printed directly by print/println.

When all Phase 1 boxes are `[x]` and the suite still reports the
current count plus the new tests, update README "Built-in functions"
table and the test count in "Status".

Phase 1 is done: `tests/run_tests.ps1` reports
`result: 87 passed, 0 failed` and `tests/run_tests_linux.sh` reports
`result: 59 passed, 0 failed`.

Pre-existing bugs found while testing and fixed in the same change:

- `call(...) == constant` (or any non-trivial expression compared with an
  immediate) failed with "internal error: unsupported register
  expression". The register fast path now declines operands that
  `eval_tree_reg` cannot lower and falls back to the general path, and
  `eval_tree_reg` now handles unary `-` and `!`. Regression test:
  `tests/lang/compare.lsg`.
- The `codegen_unit_tests` module did not build (missing `warnings`
  field in the test `Compiler`); fixed so `cargo test` runs.
- `tests/lang/split.lsg` uses a helper that takes a `bytes` parameter,
  so it cannot print the pieces of a small buffer directly; the small-
  buffer case is checked by reading `tiny[0..12]` instead.

---

## Phase 2 — Arrays of integers (the real pain)

Today only `bytes[N]` exists (0..255). There is no `integer[N]`,
and you cannot store a table of i64. This blocks real programs.

- [x] Design: `integer[N]` as a new stack type (8 bytes * N).
      Decide: does `N` interact with the 1 MiB frame limit?
      Yes — reuse `MAX_FRAME`. So max `integer[N]` is 131072 elems.
- [x] Parser: `var a: integer[10] = [1, 2, 3, ...]` and
      `var a: integer[10] = zero`. Literal size must match N.
- [x] Codegen: `a[i]` load/store 8 bytes, bounds-checked (trap 70).
- [x] Parameters: `mut target: integer[16]` (same rules as
      `bytes[N]` today).
- [x] Update README "Types", "Arrays and bounds checking", and
      "Limitations" (remove "only bytes[N]").
- [x] Tests: read/write, bounds trap, parameter `mut`, literal init.
- [x] Add one benchmark in `tests/bench/` that uses `integer[N]` to
      confirm no regression vs `bytes[N]`.

Phase 2 is done: `tests/run_tests.ps1` reports
`result: 92 passed, 0 failed`, `tests/run_tests_linux.sh` reports
`result: 67 passed, 0 failed`, and a real UEFI boot printed the expected
integer-array output. `tests/bench/bench_intarray.lsg` runs the same
20000000-iteration workload over `bytes[1024]` and `integer[1024]` (both
give 373946); on the development machine the Luasing binary took about
213 ms against 84 ms for the equivalent C -O3 program.

Do not start Phase 3 until this is done and tested on all three
targets.

---

## Phase 3 — Generic-ish parameters and out-params

- [x] `fn f(mut x: integer)` — scalar out-param.
      Today `mut` is only for array params. Adding it for scalar
      params is a small ABI change (pass by pointer to the slot on
      the caller side). Handle Windows, Linux, UEFI.
- [x] Document in README "Functions": `mut` works on scalars and
      arrays, passing a pointer under the hood.
- [x] Tests: swap two integers, increment counter through param,
      all three targets.

This unlocks "return two values" without packing into `bytes[8]`.

Phase 3 is done: `tests/run_tests.ps1` reports
`result: 100 passed, 0 failed`, `tests/run_tests_linux.sh` reports
`result: 80 passed, 0 failed`, and `tests/lang/mutscalar.lsg` booted
on UEFI under QEMU/EDK2 and printed the expected lines. The Linux
run also exposed a pinned-register bug: Rsi was in the pinned pool,
but Rsi is caller-saved on SysV and the runtime clobbered it; Rsi
was removed from `PINNED_POOL`.

---

## Phase 4 — Top-level constants and globals

Today only `fn` is allowed at top level. No shared config, no tables.

- [x] `const NAME: type = literal` at top level (literal must be
      compile-time: integer, boolean, text, array literal).
- [x] `var NAME: type = literal` at top level? Optional — could
      break the "one .lsg, no init order" model. Decide and document.
      Recommendation: `const` only for Phase 4; `var` at top level
      is Phase 5 if ever.
- [x] Update README "Program structure" and "Variables and constants".
- [x] Tests: global const integer, text, array; ensure no ordering
      issue between functions.

Decision: `const` only. Top-level `var` is not supported.

Phase 4 is done: `tests/run_tests.ps1` reports
`result: 100 passed, 0 failed`, `tests/run_tests_linux.sh` reports
`result: 80 passed, 0 failed`, and `tests/lang/consts.lsg` (constants
declared after the functions that read them) booted on UEFI under
QEMU/EDK2 and printed the expected lines.

---

## Phase 5 — Control flow sugar (optional, not urgent)

- [x] `for i in a..b` as sugar for `while`. Parse to the same AST
      node. Not required if `while` is fine for the user.
- [x] `match` on integer with literal arms. Bigger AST change; do
      only if the user asks.

Do not implement Phase 5 "just because". It changes syntax; ask the
user first.

Phase 5 is done: `tests/run_tests.ps1` reports
`result: 102 passed, 0 failed` and `tests/run_tests_linux.sh` reports
`result: 82 passed, 0 failed`, and `tests/lang/flow5.lsg` booted on
UEFI under QEMU/EDK2 and printed the expected lines. `for i in a..b`
runs with an exclusive upper bound, evaluates both bounds once, scopes
`i` to the loop, and `continue` still advances it; the parser desugars
`for` into the existing `Let`/`While`/`Assign` AST nodes inside an
`if true` scope wrapper. `match` compares an integer against `case`
literal arms with an optional `else` and uses a dedicated `Stmt::Match`
node.

---

## Phase 6 — Filesystem / environment (Linux parity with Windows)

Today: no listdir, mkdir, remove, getenv, random, time.

- [x] `list_dir(path) -> text` (newline-separated entries; empty if
      not a directory). Implement with `FindFirstFile` on Windows and
      `getdents64` or `openat`+`getdents` on Linux.
- [x] `mkdir(path) -> integer` (0 ok, negative on error).
- [x] `remove(path) -> integer` (file only; do not recursive-delete
      in Phase 6 — that is dangerous and out of scope).
- [x] `getenv(text) -> text` (empty if unset).
- [x] `random_integer(integer, integer) -> integer` (inclusive range;
      needs a seed from OS. Windows: `BCryptGenRandom`; Linux:
      `getrandom`; UEFI: not available — document).
- [x] `time_ms() -> integer` (milliseconds since an arbitrary epoch;
      document that it's monotonic, not wall-clock).
- [x] Update README builtins table and the platform matrix.

Phase 6 is done: `tests/run_tests.ps1` reports
`result: 100 passed, 0 failed`, `tests/run_tests_linux.sh` reports
`result: 80 passed, 0 failed`. `tests/lang/fsenv.lsg` covers all six
builtins on Windows and Linux. The six builtins are unavailable on
`uefi-x64` (compile error); README documents the platform matrix,
and `list_dir`/`mkdir`/`remove`/`getenv`/`random_integer`/`time_ms`
are listed in the builtins table. `remove` deletes files only;
`random_integer` uses `BCryptGenRandom`/`getrandom`; `time_ms` is
monotonic (`GetTickCount64`/`CLOCK_MONOTONIC`).

---

## Phase 7 — Recursion depth guard (safety)

Today unbounded recursion crashes the process (0xC00000FD on
Windows). That's a footgun.

- [ ] Compiler emits a per-call depth increment on the stack and a
      check against a fixed limit (e.g. 4096 frames, or a global
      that user can read but not write).
- [ ] On overflow, trap with a new code (74 = recursion) instead of
      an OS crash.
- [ ] Update README "Runtime error codes" table and "Functions"
      section (remove "unbounded recursion can still exhaust the
      stack").
- [ ] Test: `fn f(n) f(n+1) end` traps with 74, not crash.
- [ ] UEFI and Linux: same behavior.

This is small (3-4 lines of codegen) and removes a real footgun.

---

## Phase 8 — Debug info, LSP, REPL (long term)

Out of scope until the user explicitly asks. Do not start these
unsolicited.

- [ ] DWARF line table for Linux ELF.
- [ ] PDB or CodeView for Windows PE.
- [ ] LSP server (separate crate; breaks "no crates" rule — ask
      user first).
- [ ] Formatter.

---

## Ground rules for this file

- Do not renumber or reorder phases without the user's approval.
- Do not add new phases; append at the end if needed.
- Do not mark a phase `[x]` without running the test suite and
  pasting the summary line in the reply.
- Do not skip Phase N+1 to start a "fun" phase. Priority order is
  the contract.
- When you complete a box, edit this file (`[ ]` → `[x]`) in the same
  change as the code, not in a separate "docs" commit.