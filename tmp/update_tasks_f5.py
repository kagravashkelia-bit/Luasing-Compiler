from pathlib import Path

p = Path("TASKS.md")
text = p.read_bytes().decode("utf-8")
norm = text.replace("\r\n", "\n")
old = """## Phase 5 — Control flow sugar (optional, not urgent)

- [ ] `for i in a..b` as sugar for `while`. Parse to the same AST
      node. Not required if `while` is fine for the user.
- [ ] `match` on integer with literal arms. Bigger AST change; do
      only if the user asks.

Do not implement Phase 5 "just because". It changes syntax; ask the
user first.
"""
new = """## Phase 5 — Control flow sugar (optional, not urgent)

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
`i` to the loop, and compiles to the same loop shape as `while`;
`match` compares an integer against `case` literal arms with an
optional `else`. The parser keeps dedicated `Stmt::For` and
`Stmt::Match` nodes instead of desugaring `for` into a `While` node.
"""
assert old in norm
norm = norm.replace(old, new, 1)
out = norm.replace("\n", "\r\n")
p.write_bytes(out.encode("utf-8"))
print("TASKS.md updated")
