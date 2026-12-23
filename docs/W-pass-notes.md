# Luasing — pass W repair notes (W01–W09)

Working notes for the fifth repair pass (audit of `0c6c722`, v0.3.1). Every
task records: what was wrong, how it was reproduced, what changed, which
tests cover it and what was actually executed.

Conventions used in the entries:

- **[R]** reproduced by executing, **[E]** static reading only, **[CI]** seen
  on GitHub Actions.
- Local verification commands (from the repository root):
  - `cargo build --release`
  - `cargo test --release`
  - `bash tests/run_tests_linux.sh` (Linux/WSL, `LSGC=<linux lsgc>`)
  - `powershell -ExecutionPolicy Bypass -File tests/run_tests.ps1`
    (Windows, `LSGC=<lsgc.exe>`)

---

## W01 [R] Heap: capacity of a free-list block was never validated

**Symptom.** A forged capacity on a freed block (`q[-2] = 1 << 40`) made the
allocator split the block outside the `.bss` arena: `malloc` segfaulted
(exit 139 on Linux) or, with a plausible-looking forged value, returned
overlapping memory with exit 0. Same path through `realloc` (grow) and
through `free` (coalescing read the capacity of its neighbours).

**Reproduction** (before the fix, Linux x86-64 release build):

| probe | old behaviour | after fix |
| --- | --- | --- |
| `sec_forged_capacity` | SIGSEGV (139) | trap 77 |
| `sec_forged_capacity_realloc` | SIGSEGV (139) | trap 77 |
| `sec_forged_capacity_neg` (`-16`) | exit 0 | trap 77 |
| `sec_forged_capacity_odd` (`65`) | exit 0 | trap 77 |
| `sec_forged_capacity_coalesce` | exit 0 | trap 77 |
| `sec_forged_capacity_live` (link to a live block with forged capacity) | exit 0 | trap 77 |

**Fix** (`src/runtime/heap.rs`).

- `__rt_heap_alloc` first-fit walk: before a free block is compared, split or
  unlinked, its capacity must be `>= 16`, a multiple of 16, and
  `header_offset + 16 + capacity <= __rt_heap_off` (unsigned: the remaining
  heap room is computed as `heap_off - header_offset - 16`, so a negative or
  huge capacity cannot wrap). Also, the link slot must not hold the heap
  magic, which is what a live block keeps there, so following a link to a
  live block traps 77 instead of handing out in-use memory.
- `__rt_heap_free`: the same link-slot magic check while walking, and both
  neighbours (`prev` and `next`) have their capacity validated before any
  coalescing arithmetic reads it.
- The block being freed already had its own capacity validated; that check is
  unchanged.

**Tests.** `tests/security/sec_forged_capacity.lsg`,
`sec_forged_capacity_{neg,odd,realloc,coalesce,live}.lsg`, wired into the
trap tables of `tests/run_tests_linux.sh` and `tests/run_tests.ps1` (expected
exit 77, one `error: invalid heap pointer` line).

**README.** Trap 77 note and the Limitations section now state that the
capacity of every free block met on the alloc/free walks is validated before
split, unlink or coalesce, and that a link to a live block traps.

**Verified.** Linux suite 469 passed / 0 failed; Windows suite 423 passed /
0 failed; `cargo test --release` green. Probes above executed on Linux
x86-64 in WSL against the release build.

---

## W02 [R] Heap: a cycle in the free list hung the allocator

**Symptom.** A freed block whose next link pointed to itself (or a two-node
cycle) passed the alignment/range check, and the alloc (or free) walk spun
forever: `malloc`/`calloc`/`free` never returned.

**Reproduction** (before the fix, Linux x86-64 release build; `timeout 10s`):

| probe | old behaviour | after fix |
| --- | --- | --- |
| `sec_forged_cycle` (`q[-1] = p - 16`, `malloc(4096)`) | killed at 10 s (exit 124) | trap 77 |
| `sec_forged_cycle_calloc` (same via `calloc`) | killed at 10 s (exit 124) | trap 77 |
| `sec_forged_cycle_free` (two-node cycle, `free`) | killed at 10 s (exit 124) | trap 77 |
| `sec_forged_cycle_free_self` (self-loop, `free`) | killed at 10 s (exit 124) | trap 77 |

**Fix** (`src/runtime/heap.rs`). The free list is address-sorted by
construction, so every `next` link must move strictly forward. Both walks
(alloc's first-fit and free's insertion) now require `next == 0` or
`next > current` (unsigned) and trap 77 otherwise. That bounds the walk
without an iteration counter: addresses strictly increase inside a finite
arena.

**Tests.** `tests/security/sec_forged_cycle.lsg`,
`sec_forged_cycle_{calloc,free,free_self}.lsg` wired into both runners; the
runners already cap each program (10 s `timeout` in the Linux script, 15 s
`RunProcess` in the PowerShell script), so a regression shows up as a
failure instead of a hang.

**README.** The trap 77 note now says the traversed links must move strictly
forward and that a cycle traps 77.

**Verified.** Linux suite 481 passed / 0 failed; Windows suite 435 passed /
0 failed; `cargo test --release` 25 + 1 passed. All partial-capacity, forged
free/alloc and double-free tests still pass.

---

## W03 [R] Global array could not be passed to `read_line` or to a task

**Symptom.** `make b: bytes[64] = zero` at top level and then
`read_line(b)` failed to compile with `error: undeclared variable` (no name).
The same happened for `to_text(b)`, `read_file(path, b)`, `split_into(t, s, b)`
and for passing `b` to a task, even a read-only one, while `b[0] = 65`
worked.

**Reproduction.** `make b: bytes[64] = zero` + `make n: integer =
read_line(b)` in `main` failed on `0c6c722` with
`error: undeclared variable` pointing at `b`.

**Cause.** `require_mut_array` (`src/codegen/call.rs`) only consulted
`lookup()`, which searches local scopes. Global arrays live in
`c.globals` and are resolved by `lookup_index_var()`.

**Fix** (`src/codegen/call.rs`). `require_mut_array` is now `&mut self` and
resolves the argument through `lookup_index_var()`, so locals, mutable array
globals and top-level array constants all go through the same type/mutability
check. A global array lives at a fixed address, so `compile_expr` hands the
callee its real address and writes land in the global. Names that are not
arrays (scalars, records, constants, tasks) now report `an array is
required`, and a truly unknown name reports `undeclared variable: <name>`.

**Tests.**

- `tests/lang/global_array.lsg` (wired into the `expected`/`$lang` tables of
  both runners): global `bytes` buffer passed to `mut` and read-only task
  parameters, `to_text`, `write_file`/`read_file` and `split_into`; global
  `integer` array passed to a `mut` parameter and written back.
- `tests/lang/global_read_line.lsg` (explicit-path checks in both runners,
  fed through stdin): `read_line` into a global `bytes[64]`, expects `4` and
  `hola`.

**README.** The globals section now says a global array is accepted wherever
an array variable is expected (`read_line`/`read_password`, `read_file`,
`split_into`, `to_text`, `mut` or read-only task arguments).

**Verified.** Linux suite 486 passed / 0 failed; Windows suite 439 passed /
0 failed; `cargo test --release` green.

---

## W04 [E] Release workflow did not verify what it published

**Symptom.** `.github/workflows/release.yml` accepted any `v*` tag without
comparing it with the `Cargo.toml` version, never executed or inspected the
assets it uploaded (the only check was `file` on Linux, and the README
claimed the arm64 assets were "inspected in the workflow"), and a re-run
for an already published tag died on `gh release create`.

**Fix.**

- New `version` job: checks out the tagged commit and fails when
  `${GITHUB_REF_NAME#v}` differs from the `[package] version` in
  `Cargo.toml`. `build` (and through it `release`) needs it, so a mismatched
  tag stops before any asset is built or published. (The `linux-test` and
  `windows-test` jobs do not depend on it and start in parallel, so they may
  still compile and run the suites for a mismatched tag; the gate is on
  `build`/`release`, not on the whole workflow.)
- `scripts/verify_asset.py` (Python stdlib only): Windows assets must be
  PE32+ for the matrix machine (`x86_64` 0x8664 / `arm64` 0xAA64) whose
  import table names only `kernel32.dll`, `ntdll.dll`,
  `bcryptprimitives.dll` or `api-ms-win-core-*`; any `vcruntime*`,
  `ucrtbase`, `api-ms-win-crt-*`, `msvcp*` or unknown DLL fails. Linux
  assets must be ELF64 for the matrix machine with no `PT_INTERP` and no
  `DT_NEEDED` entry (an `ET_DYN` static-PIE image with a relocation-only
  `PT_DYNAMIC` is accepted: that is what musl produces on x86-64).
- `scripts/smoke_linux.sh` / `scripts/smoke_windows.ps1`: run `--version`
  (must print `lsgc <version>`), compile a hello program for `linux-x64` /
  `win-x64` and run it, expecting `hola` / `5`. The x86-64 assets run
  natively; the Linux arm64 asset was meant to run under `qemu-aarch64`
  (`qemu-user-static` installed in the step) with an explicit SKIP when the
  emulator is missing, and the Windows arm64 asset reports an explicit SKIP
  because the runner cannot execute it. **Correction (X03):** the v0.3.2
  runs `51232516320` and `51233239200` both hit the SKIP — the
  `qemu-user-static` install degrades to a warning and `smoke_linux.sh`
  exits 0 without running the asset — so **no linux-arm64 asset has been
  executed on the runner for v0.3.2**; it was only inspected. Since X03 the
  step installs `qemu-user-static` with a `qemu-user` fallback, fails the
  job when no `qemu-aarch64` is available, and `smoke_linux.sh` fails (never
  skips) for an arm64 asset without qemu.
- `build` gained an `arch` matrix field and `VERSION` in `GITHUB_ENV`; the
  verify and smoke steps run on the just-built asset, before upload.
- `release`: asserts the four expected names exist and that there are exactly
  four `lsgc-*` files before writing `SHA256SUMS.txt`; publishes with
  `gh release create`, or, when the release already exists, re-uploads the
  assets with `gh release upload --clobber` and rewrites the title and notes
  with `gh release edit` (idempotent re-run).
- README Status/Download wording updated: what the workflow actually checks
  and that only the Linux arm64 asset is executed (under QEMU).

**Verified locally (not on GitHub Actions).** The version-check `sed`
formula returns `0.3.1` for this repo and reports mismatch for `v9.9.9`;
the checksum step logic was replayed on the published v0.3.1 assets under
WSL; both YAML files parse; `verify_asset.py` accepts the four published
v0.3.1 assets and rejects a normal dynamically linked MSVC build
(`forbidden runtime import: api-ms-win-crt-...`); `smoke_linux.sh` passes on
v0.3.1 `linux-x86_64` and skips `linux-arm64` without QEMU;
`smoke_windows.ps1` passes on v0.3.1 `windows-x86_64.exe`. The workflow run
itself is only exercised on GitHub after the push.

---

## W05 [R] Orphan guard only compared basenames and skipped most test folders

**Symptom.** The guard at the end of both runners matched test files by bare
basename (`expected[$base]`) and only listed `lang/*.lsg`, `security/*.lsg`
and `syntax/*.lsg`. A copy of `lang/flow.lsg` at `security/flow.lsg` therefore
counted as "covered" (the `flow` key), and any orphan under `tests/vault/`,
`tests/uefi/`, `tests/attack/` or `tests/bench/` was never looked at: the
suites reported all green without running them.

**Reproduction.** With the old guard, adding `tests/security/flow.lsg` (copy
of the lang test), `tests/vault/zz_orphan.lsg`, `tests/uefi/zz_orphan.lsg`
and `tests/attack/zz_orphan.lsg` kept the Linux suite at 451/0 and the
Windows suite green.

**Fix.** `tests/run_tests_linux.sh` and `tests/run_tests.ps1`:

- Build a referenced set keyed by the full path relative to `tests/`
  (`lang/<key>` from the expected table, `security/<key>` from the trap and
  rejection tables, `syntax/<key>` from the syntax table) plus the explicit
  paths in `direct_linux` / `$directWin`. A file is covered only by its own
  relative path; a basename match in another directory no longer counts.
- Scan every `.lsg` under `tests/` recursively (skipping `tests/out/`), not
  just three directories.
- Files that are not run on a platform are listed with the reason:
  `vault/*` and `attack/attack` (vault builtins are win-x64 only, covered by
  the Windows suite) and `bench/*` (benchmark inputs, not correctness tests)
  on Linux; `bench/*` on Windows. `uefi/uefi_input` and `uefi/uefi_pointers`
  are explicit paths in both runners.

**Acceptance run.** With the four orphans above present: Linux
`ORPHAN security/flow.lsg`, `ORPHAN vault/zz_orphan.lsg`,
`ORPHAN uefi/zz_orphan.lsg`, `ORPHAN attack/zz_orphan.lsg` and
`FAIL no orphan tests -> expected [0] got [4]` (485 passed, 1 failed);
Windows `FAIL no orphan tests -> attack/zz_orphan, security/flow,
uefi/zz_orphan, vault/zz_orphan` (438 passed, 1 failed). After removing them:
Linux 486 passed / 0 failed, Windows 439 passed / 0 failed — same counts as
before the change.

---

## W06 [R] Residual diagnostics

### 1. Giant CLI option / path dumped megabytes to stderr

`truncate_long_words` only capped runs of identifier characters, so
`--target=` followed by 40 000 `"x "` pairs wrote 80 087 bytes to stderr
(same with `\n` or `-` separators). And the compile-error path in `main.rs`
(`eprintln!("error: {e}")`) never truncated at all: a 100 000-character
`-o` path produced 100 059 bytes on stderr.

Fix: `diag::truncate_message` now also enforces a hard total limit,
`MAX_DIAGNOSTIC_BYTES = 1024` (UTF-8 aware, appends `...`). `format_error`
uses it, and `main.rs` routes compile errors and warnings through it too.
Measured after the fix (Linux): `--target=` + 40 000 `"x "` → 1058 bytes,
newline variant → 1058, dash variant → 1058; `-o /zzz…(100 000)` → 126
bytes; `--output=zzz…` → 125; long directory component → 134. Exit codes
unchanged (2 for usage errors, 1 for compile errors).

### 2. Keyword in type position suggested another keyword

`make x: let = 5` said `'let' is a reserved word and cannot be used as a
type` but helped with `replace 'let' with 'make'` (and `var`, `if`, `else`,
`return`, `si` suggested `make` / `when` / `otherwise` / `give`). `suggest_fix`
only suppressed the swap for name positions.

Fix: `suggest_fix` treats `as a type` like name position, and the
`reserved` branch answers `as a type` with the list of accepted type names
instead of a keyword hint. All six keywords now end with
`help: use a type name such as integer, real, boolean, text, bytes[N], ...`.

### 3. `read_line(bytes[1])` suggested switching away from text

The `bytes[1]` message contains the word "NUL", and the generic
`message.contains("NUL")` rule answered with `use a bytes[N] buffer ... instead
of text` although the buffer already is `bytes[1]`.

Fix: the hint is now keyed on the actual NUL-in-text wordings
(`nul byte` / `nul cannot appear`), and a dedicated rule answers
`needs a buffer of at least bytes[` with
``declare the buffer with at least `bytes[2]` (one character plus the terminator)``.
NUL-in-text errors (checked by compiling `say("a\x00b")` and `fuzz_nul_str`)
still suggest `bytes[N]`.

### 4. Wording and missing context

- `say()` reported `print/println expects at least 1 argument` (old names);
  `compile_print` now interpolates the name actually written, e.g.
  `say expects at least 1 argument` (and the argument-type message too).
- `Color.b` (nonexistent enum member) reported `unknown field base type`;
  the parser now recognizes an enum-typed base and reports
  `unknown enum value Color.b` with
  `help: Color has no member b; use one of its declared enum values`.
- `abs(MIN)` trapped 74 with a bare `integer overflow`: the runtime helper
  `__rt_abs` has no call site. `abs` is now emitted inline at the call site,
  so the overflow trap uses the per-site message label:
  `error: integer overflow (line 4 in task main)`.

**Tests added** (wired into both runners): `tests/security/sec_abs_overflow.lsg`
(trap 74 + explicit line/task check), `sec_type_keyword.lsg`,
`sec_say_empty.lsg`, `sec_enum_member.lsg` in the rejection tables, a
per-keyword type-position loop (`let var if else return si`) asserting no
keyword-swap hint, the `bytes[1]` hint check, the NUL-in-text hint check, the
enum-member naming check, and four bounded-stderr checks (giant `--target=`
with spaces and with newlines, giant `-o` path: exit code and stderr < 2 KiB).
The Windows runner uses 8000 repetitions instead of 40 000 / 100 000 to stay
inside the 32 KiB Windows command-line limit.

**Verified.** Linux suite 513 passed / 0 failed; Windows suite 466 passed /
0 failed; `cargo test --release` 25 + 1 passed. All probes re-run on Linux
x86-64 (WSL, release build).

---

## W07 [E] Docs and runners stale after the static CRT switch

**Symptom.** The README Download table and the release-notes template still
told Windows 7/8 users to install UCRT update KB2999226 and said the assets
import `api-ms-win-crt-*` "when used"; the published `.exe` files import no
UCRT at all (checked: `KERNEL32.dll`, `ntdll.dll`, `bcryptprimitives.dll`,
`api-ms-win-core-synch-l1-2-0.dll`), and the "same as above" row for
`windows-arm64.exe` implied a Windows 7/8 ARM64 that does not exist. The
Linux download instructions lacked `chmod +x`. `tests/run_tests.ps1`
resolved a relative `LSGC` against the repository root (after
`Set-Location $root`) instead of the invocation directory, and a missing
`LSGC` silently fell back to the next candidate, so the suite could test a
different compiler than requested. Both runner headers described the old
behaviour, and the README placed the Go/Python benchmark references in
`tests/bench` while they live in `eval/<bench>/{lsg,c,go,py}`.

**Fix.**

- README Download table: the two `.exe` rows now say Windows 10+ (Windows 11
  on ARM64 for the arm64 asset), static CRT, the exact four imports, no
  VCRUNTIME140 and no UCRT; the Linux rows say `chmod +x`; the verify
  snippet and the Quick start show the Linux `chmod +x` and a Linux compile
  example.
- `release.yml` notes template: same corrections (no KB2999226, no UCRT,
  `chmod +x` for Linux assets, no fictional Windows 7/8 ARM64).
- `tests/run_tests.ps1`: captures the invocation directory before
  `Set-Location`, resolves a relative `LSGC` against it, and exits with code
  2 with `LSGC=<value> was not found (resolved to <path>)` when the given
  file does not exist — no silent fallback. The Linux runner already resolved
  relative `LSGC` against the invocation directory and now prints
  `LSGC=<value> is not an executable file` instead of the generic message.
- Both runner header comments rewritten to describe the current selection
  and coverage (including the orphan guard and the QEMU/UEFI behaviour).
- README: orphan-guard description updated to the relative-path rule from
  W05; benchmark references moved to `eval/`.

**Verified.** `LSGC=nope/nothere.exe` from the repo root: prints
`LSGC=nope/nothere.exe was not found (resolved to
C:\Users\tonyq\OneDrive\Escritorio\Luasing\nope\nothere.exe)` and exits 2.
From `tests/` with `LSGC=..\target\release\lsgc.exe`: resolves to
`C:\Users\tonyq\OneDrive\Escritorio\Luasing\target\release\lsgc.exe` and the
full Windows suite passes 466 / 0. `grep -n "UCRT\|KB2999226\|api-ms-win-crt"` over README.md and release.yml
matches only the new text that says no UCRT is needed (no KB2999226 mention
remains).

---

## W08 [E] CI and release hardening

**Findings and changes.**

- **Permissions.** `release.yml` had `contents: write` at workflow level, so
  every job (version, test, build) could write. Now the workflow is
  `contents: read` and only the `release` job declares `contents: write`.
  `ci.yml` stays `contents: read`.
- **Actions pinned by SHA.** `dtolnay/rust-toolchain@stable` was a moving
  branch. It is gone: both workflows install the exact toolchain with
  `rustup toolchain install ${{ env.RUST_TOOLCHAIN }} --profile minimal
  --no-self-update` + `rustup default`, no third-party action involved. The
  remaining `actions/*` steps are pinned by commit SHA with the version in a
  comment: `actions/upload-artifact@ea165f8d65b6e75b540449e92b4886f43607fa02`
  (v4.6.2) and
  `actions/download-artifact@d3f86a106a0bac45b974a628896c90dbdf5c8093`
  (v4.3.0).
- **Timeouts and process trees (ps1).** `RunProcess` and `RunExeStdin` only
  called `$p.Kill()`, which kills the direct child: a grandchild holding the
  redirected pipes kept the async reads blocked. New `Stop-Tree` helper
  (`taskkill /T /F` with a `Stop-Process` fallback) plus a 2 s wait for the
  process to go away; the `sleep_clamp` probe and the QEMU boot now use the
  same helper (the QEMU session also has a 45 s budget and logs a warning if
  it overruns). Job timeouts raised to 40 min (Linux) and 60 min (Windows) so
  the sum of per-test timeouts fits inside the job.
- **Log artifacts.** `release.yml` test jobs now tee their suite output to
  `linux-suite.log` / `windows-suite.log` and upload it; both workflows
  upload the logs with `if: always()` instead of only on failure, so a
  timeout or cancellation still leaves the log behind. The release job
  publishes only `dist/lsgc-*` and `dist/SHA256SUMS.txt` so the extra log
  artifacts downloaded into `dist/` cannot leak into the release.
- **Stable Windows check count.** A failed compile used to emit one check
  instead of three (language/syntax) or four (traps), collapsing the total.
  Those loops now emit the full set of failing checks on a compile error, so
  the count is the same on red and green runs.
- **Stronger rejections.** Non-UTF-8 source rejection on Windows is now three
  checks (exit code 1, message mentions UTF-8, no output file), matching
  Linux, and FFI-on-UEFI is now checked the same way (exit code, message
  naming win-x64, no output file) in both runners — the Linux runner gained
  the uefi-x64 rejection check it did not have.
- **Tag trigger.** `ci.yml` ran on every `push`, tags included, duplicating
  the suites that `release.yml` runs for the same tag. CI now triggers on
  `push: branches: ['**']` plus `pull_request`.
- **Four-asset checksum assertion** was already added in W04.

**Verified.** `python -c "import yaml; ..."` parses both workflow files;
`grep uses:` shows only the three SHA-pinned `actions/*` references (no
`dtolnay` or `@v4` tags); the Windows suite (full run) passes 470 / 0 with
the new Stop-Tree helper and stable counts; the Linux suite passes 516 / 0
with the added uefi-x64 FFI rejection checks. Neither workflow was executed
on GitHub Actions in this environment — that is verified by the run linked in
W09 once pushed.

---

## W09 Closing the pass

Everything below was executed; nothing here is taken from a compile-only or
static-only check unless it says so.

### CI on the final HEAD

- CI run `51233226176` on `main` (`2d6333e`, the final code commit of this
  pass): **success** — `linux` success, `windows` success.
  <https://github.com/kagravashkelia-bit/Luasing-Compiler/actions/runs/51233226176>
- CI run `51234041855` on `3b599f3` (the docs-only closing commit): **success**
  — `linux` and `windows` both success. Every commit after this one is
  docs-only and runs the same suites.
  <https://github.com/kagravashkelia-bit/Luasing-Compiler/actions/runs/51234041855>
- Earlier run on the version-bump commit `df148d1`: CI run `51231891461`
  success (linux + windows),
  <https://github.com/kagravashkelia-bit/Luasing-Compiler/actions/runs/51231891461>.

### Local suites (final HEAD)

- `RUSTFLAGS="-D warnings" cargo build --release`: clean.
- `cargo test --release`: 25 library + 1 binary test passed, 0 failed.
- `bash tests/run_tests_linux.sh` (native `linux-x64` release compiler, WSL
  Ubuntu, 6.18 kernel): **516 checks passed, 0 failed**.
- `powershell -File tests/run_tests.ps1` (Windows, release `lsgc.exe`, QEMU
  and EDK2 installed locally): **470 checks passed, 0 failed, 0 skipped**.
  On the `windows-latest` runner (no QEMU) the two UEFI boot checks are
  reported as SKIP: 468 passed, 0 failed, 2 skipped — that is the number the
  Release run below reports.
- README Status section carries these counts and says "checks".

### Version and release

- `Cargo.toml` version `0.3.2`; `lsgc --version` prints `lsgc 0.3.2`
  (`cargo test` asserts it, and both runners now read the expected string
  from `Cargo.toml` instead of hardcoding it).
- Tag `v0.3.2` pushed; Release workflow run `51233239200`:
  **success** — `version`, `linux-test`, `windows-test`, the four `build`
  matrix jobs and `release` all succeeded.
  <https://github.com/kagravashkelia-bit/Luasing-Compiler/actions/runs/51233239200>
- Published release: <https://github.com/kagravashkelia-bit/Luasing-Compiler/releases/tag/v0.3.2>
  with `lsgc-0.3.2-linux-x86_64`, `lsgc-0.3.2-linux-arm64`,
  `lsgc-0.3.2-windows-x86_64.exe`, `lsgc-0.3.2-windows-arm64.exe` and
  `SHA256SUMS.txt`.
- The first attempt (run `51232516320`, commit `df148d1`) failed in the
  Linux x86_64 smoke step: `smoke_linux.sh` was passed the bare file name
  `lsgc-0.3.2-linux-x86_64`, which bash looked up in `PATH` instead of the
  working directory (the arm64 job passed because `qemu-aarch64` takes a
  file argument). Fixed in `2d6333e` (prefix `./` for bare names, fail early
  when the file is not executable), the tag was moved to that commit and the
  re-run above is green. The tag had published nothing before, so no release
  was left half-written.

### Verification of the published v0.3.2 assets (done locally, after download)

- `sha256sum -c SHA256SUMS.txt` (WSL): all four assets OK.
- `python scripts/verify_asset.py`:
  - `linux-x86_64`: ELF64 ET_DYN static PIE, no `PT_INTERP`, no `DT_NEEDED`
    (1 012 320 bytes).
  - `linux-arm64`: ELF64 ET_EXEC, no `PT_INTERP`, no `DT_NEEDED` (856 240
    bytes).
  - `windows-x86_64.exe`: imports `KERNEL32.dll`, `bcryptprimitives.dll`,
    `ntdll.dll`, `api-ms-win-core-synch-l1-2-0.dll` (774 144 bytes).
  - `windows-arm64.exe`: same four imports (704 000 bytes).
- `bash scripts/smoke_linux.sh <asset> x86_64 0.3.2`: `--version` prints
  `lsgc 0.3.2`, compiles a hello and it prints `hola` / `5`. The arm64 asset
  is not executed locally (no `qemu-aarch64` in this WSL) and was **not
  executed on the runner either** for v0.3.2: the run logged `qemu-user-static
  unavailable; arm64 asset inspected but not executed` and the smoke script
  skipped it (see X03). The earlier sentence in this file claiming it ran
  under `qemu-aarch64-static` was wrong.
- The Windows x86_64 asset was smoke-tested by the workflow on
  `windows-latest` (`smoke: OK windows-x86_64`).

### What ran where

| Check | Windows (local) | Linux (WSL local) | GitHub Actions |
|---|---|---|---|
| `cargo build --release` / `-D warnings` | run | run | run (both) |
| `cargo test --release` | run | run | run (both) |
| `tests/run_tests.ps1` | run, 470/0 (QEMU installed) | — | run on windows-latest, 468/0 + 2 UEFI SKIP |
| `tests/run_tests_linux.sh` | — | run, 516/0 | run on ubuntu-latest, 516/0 |
| `verify_asset.py` on v0.3.2 assets | run | run | run per asset in the build job |
| `smoke_windows.ps1` | run (on v0.3.1 asset) | — | run on both Windows assets (arm64 SKIP) |
| `smoke_linux.sh` | — | run (x86_64; arm64 not run, no qemu) | run on x86_64; arm64 NOT executed on the v0.3.2 runner (qemu install failed, smoke skipped — fixed in X03) |
| UEFI QEMU boot (`uefi_input`) | run, passed | not applicable | skipped on the runner (no QEMU) |
| Windows arm64 asset executed | no | no | no (inspected only) |

### Task summary

| Task | State | Notes |
|---|---|---|
| W01 free-block capacity | done | trap 77 on all forged-capacity variants |
| W02 free-list cycle | done | `next > current` in both walks, trap 77 |
| W03 global arrays in `require_mut_array` | done | `read_line`, `to_file`, `split_into`, `to_text`, task args |
| W04 release workflow verification | done | version gate, verify + smoke per asset, 4-asset assertion, idempotent publish |
| W05 orphan guard | done | relative paths, all `tests/` folders, exclusions with reasons |
| W06 diagnostics | done | bounded stderr, keyword/type help, `bytes[1]` hint, `say()`, enum member, `abs` trap site |
| W07 docs/runner drift | done | CRT/UCRT wording, `chmod +x`, `LSGC` resolution, headers, `eval/` |
| W08 CI hardening | done | minimal permissions, SHA-pinned actions, log artifacts, tree kill, stable counts, tag trigger |
| W09 closing | done | CI green, release 0.3.2 published and verified |

Known limits left documented as such: Windows arm64 asset is inspected but
never executed (no runner can run it); the UEFI boot test needs QEMU/EDK2
and is skipped on `windows-latest`; a forged header with a plausible
in-arena capacity remains undetectable without a side table (README).
