from pathlib import Path

p = Path("TASKS.md")
text = p.read_bytes().decode("utf-8")
norm = text.replace("\r\n", "\n")
old = """UEFI under QEMU/EDK2 and printed the expected lines. `for i in a..b`
runs with an exclusive upper bound, evaluates both bounds once, scopes
`i` to the loop, and compiles to the same loop shape as `while`;
`match` compares an integer against `case` literal arms with an
optional `else`. The parser keeps dedicated `Stmt::For` and
`Stmt::Match` nodes instead of desugaring `for` into a `While` node.
"""
new = """UEFI under QEMU/EDK2 and printed the expected lines. `for i in a..b`
runs with an exclusive upper bound, evaluates both bounds once, scopes
`i` to the loop, and `continue` still advances it; the parser desugars
`for` into the existing `Let`/`While`/`Assign` AST nodes inside an
`if true` scope wrapper. `match` compares an integer against `case`
literal arms with an optional `else` and uses a dedicated `Stmt::Match`
node.
"""
assert old in norm
norm = norm.replace(old, new, 1)
out = norm.replace("\n", "\r\n")
p.write_bytes(out.encode("utf-8"))
print("TASKS.md updated")
