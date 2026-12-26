# Contributing to Luasing

Luasing is a small native systems compiler (`lsgc`) written in Rust with
**no external dependencies**: `Cargo.toml` declares none, and changes
should keep it that way. In direct mode the compiler emits tiny native
binaries itself — no LLVM and no system linker — for `win-x64`,
`linux-x64`, `uefi-x64` and `baremetal-x64` (the last one as a
relocatable object). The C boundary is documented in
[`docs/abi-c-v1.md`](docs/abi-c-v1.md); if a change alters that
contract, update the document in the same change and follow its
versioning rule.

## Building

```sh
cargo build --release
```

CI builds with `RUSTFLAGS=-D warnings`, so a warning is a failing
build. Check locally the same way before sending a change:

```sh
RUSTFLAGS=-D warnings cargo build --release
cargo test --release
```

## Running the test suites

Both suites drive the built compiler and execute the programs it
produces, so run the one for your host:

```sh
# Linux (or WSL)
bash tests/run_tests_linux.sh
```

```powershell
# Windows
powershell -NoProfile -ExecutionPolicy Bypass -File tests/run_tests.ps1
```

Each suite ends with a summary line (`result: X passed, Y failed,
Z skipped` on Linux). Some checks need host tools — a C compiler,
binutils (`readelf`, `nm`, `ld`, `objdump`), QEMU/EDK2 for the real
UEFI and baremetal boots — and are reported as an explicit `SKIP`
counting the checks not run when a tool is missing; CI installs them
and runs everything. A green local run with skips is therefore not
the same as a full run: say which checks were skipped when you report
results.

When you add a test program under `tests/`, wire it into every suite
that can run it (Linux and Windows). The Linux suite has an orphan
guard that fails if a `.lsg` file under `tests/` is not run by the
runner or listed with an exclusion reason, and the README check
counts must be updated in the same change when totals move.

## Reporting bugs

Use the bug report issue template. A report that can be acted on
without a round of questions contains:

- the `lsgc` version (`lsgc --version`) or the commit you built;
- the target (`win-x64`, `linux-x64`, `uefi-x64`, `baremetal-x64`)
  and the exact command line;
- a minimal `.lsg` program that reproduces the problem;
- what you expected and what actually happened, including the full
  compiler diagnostic or program output and the exit code.

Compiler diagnostics are part of the product: an error should name
the line, column and source line and suggest the fix where that is
possible. A diagnostic that points at the wrong place or suggests
nothing actionable is a bug worth reporting on its own.

## Making changes

- Keep the change minimal and scoped: fix the cause, do not rework
  neighbouring code in the same change, and do not add dependencies.
- Add a regression test for a bug fix and wire it into the suites
  before or together with the fix.
- Update `README.md` and `docs/` in the same change when behaviour,
  limits or check counts change; the README must not claim behaviour
  the compiler does not have.
- Commit messages follow the style already in the history:
  `type(scope): summary`, for example `fix(abi): ...`,
  `feat(modules): ...`, `docs: ...`, `ci: ...`, `release: vX.Y.Z`.
  The summary says what changed and why it matters, in one line.
