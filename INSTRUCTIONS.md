
Rules:

- **Never claim "81 passed, 0 failed"** unless you ran the suite and
  copied the summary line verbatim.
- If a test fails, say it fails. Do not summarize around it.
- If a build fails, show the error and the file:line. Do not "fix" it by
  editing the test or the README.
- If you added a new CLI flag (`--target linux-x64`), prove it with
  `--help` output in your reply. If you added a new builtin, prove it
  with a minimal `.lsg` that compiles and runs.
- If you cannot verify (no toolchain in the environment), say so
  explicitly instead of guessing.

## 4. Keep README and code in sync

The README is a contract. Every fact in it must match the code:

- Builtin names and signatures → must match `src/runtime.rs` and the
  README table exactly. If you rename a builtin in code, update the
  README in the same change.
- Error messages → if `src/codegen.rs` says `use 'argument_count()'`
  but the builtin is now `argc()`, that is a bug. Fix the message, not
  the README.
- Targets → `--target` help text, README "Targets", and README
  "Limitations" must agree. If Linux is done, it must not appear in
  "Possible future work".
- Test counts → the number in "Status" must match the actual suite
  output.
- Comment syntax → if the parser only accepts `#`, the README must say
  only `#`. Do not document `//` unless the parser accepts it.
- When in doubt, run the compiler. The compiler is the truth.

## 5. Code hygiene

- **No mojibake.** If you see `ÃƒÂ¢Ã¢â€šÂ¬Ã¢â‚¬Â` or similar UTF-8 damage
  in a file, fix it. Common replacements:
  - `—` (em dash) instead of mojibake
  - `+` and `to_string` instead of `+\`n  and \to_string`
- **No stale comments** describing features that no longer exist or
  names that were renamed.
- **No dead code** left behind after a refactor.
- **No "TODO" left silently.** If you add one, list it in the reply.
- Preserve the existing style: comments in English, 4-space indent,
  the same naming conventions as the surrounding code.

## 6. File safety

- Do not overwrite the user's files without reading them first.
- Do not delete files unless the user asked.
- Do not "clean up" unrelated code in the same change. Keep diffs
  scoped to what was requested.
- If a change touches more than ~3 files, say why in the reply.
- If you would need to revert a previous change, ask first.

## 7. Reply format

When you finish a task, your reply must contain:

1. **What you changed** — one short list, files and why.
2. **What you verified** — the commands you ran and the actual result
   (paste the summary line or the key error). If you did not run
   anything, say "not verified" and why.
3. **What is still open** — anything you deliberately did not do, with
   the reason. No silent omissions.
4. **Language check** — your reply is in Spanish if the user wrote in
   Spanish, English if English, never Chinese.

## 8. Known project facts (do not re-learn these)

- `lsgc` is written in Rust, no crates. Compiler only (`src/`). The
  runtime for each target is emitted by the compiler, not linked.
- Three targets: `win-x64` (PE32+ console), `uefi-x64` (PE32+ UEFI
  app), `linux-x64` (static ELF64, raw syscalls, no libc).
- `vault` is Windows-only (uses CNG). Do not claim it works on Linux.
- Language has: `integer` (i64), `real` (IEEE-754 f64), `boolean`,
  `text` (UTF-8, no NUL), `bytes[N]` (stack, 1 MiB max), `integer[N]`,
  `nothing`. No heap, no structs, no pointers, no FFI, no threads.
- Comments: `#` only, one line. `//` and `--` are rejected by the
  parser.
- Traps: 70 bounds, 71 division/rem by zero or MIN/-1, 72 shift,
  73 text arena exhausted. Process-level aborts, not catchable.
- Max 4 parameters per function, max 4 arguments per print.
- Tests: `tests/run_tests.ps1` (Windows + UEFI), and
  `tests/run_tests_linux.sh` (Linux + WSL, can invoke Windows
  `lsgc.exe` via interop).

If any of the above is wrong, tell the user before acting on it.

---

*If you are an AI agent: acknowledge these rules once at the start of a
session if the user asks, then follow them for every turn in that
session. Do not re-ask for permission on things these rules already
settle.*