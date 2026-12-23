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
