# Luasing baremetal-x64 (freestanding)

`--target baremetal-x64` (aliases `baremetal`, `bare-metal`) builds a
freestanding x86-64 kernel object: there is **no OS and no firmware below
the program**. This is not `uefi-x64`: UEFI applications run on firmware
services (console, input, memory map), while a baremetal object has none of
those and must talk to the hardware itself.

> Breaking change: in 0.5.0 and earlier `baremetal` and `bare-metal` were
> aliases of `uefi-x64`. They now select the freestanding target. Use `--target uefi-x64`
> for UEFI applications.

## What this target is and is not

- **Is**: a relocatable ELF64 object (`ET_REL`) for x86-64, produced with
  `--emit-object`, that an external linker and an external assembly stub turn
  into a kernel image (see AA05/AA06 for the boot stub and linker script).
- **Is not**: an executable image by itself, a firmware application, an OS,
  a bootloader or a linker. The compiler never writes a direct executable for
  this target.
- **Is not safe by default**: raw pointers, MMIO and I/O ports are the unsafe
  boundary and can hang the machine.

## Command line

```sh
lsgc kernel.lsg --target baremetal-x64 --emit-object -o kernel.o
```

Direct mode (without `--emit-object`) is rejected with the correct command in
the message. `uefi-x64` stays as it was (`lsgc boot.lsg --target uefi-x64 -o
boot.efi`).

## C-style headers (`include`)

A top-level line at column 1 includes another source file:

```lsg
include "boot.lsgh"
```

- The directive must be the whole line; `include` inside a task or indented is
  an ordinary identifier/token and does not include anything.
- The path is relative to the **including** file, never the current
  directory, and must end in `.lsgh`. Absolute paths are rejected.
- A file is expanded at most once per translation unit, so diamonds and
  include cycles terminate without guard macros. Limits: depth 32, 256 files
  and 8 MiB of expanded source.
- Expanded files get generated `#line` markers. Diagnostics therefore report
  the header's own name, line and column. The text is included before lexing,
  so a header can contain records, tasks, constants and other declarations —
  not statements outside a task.

`examples/baremetal/boot.lsgh` is the reference example: `kernel.lsg` uses it
for the packed `BootInfo`/`MemoryMapEntry` declarations while `stub.s` mirrors
the same bytes in assembly.

## Profile

The freestanding profile is enforced at compile time with the usual Luasing
diagnostics (line, column, source line and a help line that names the real
alternative):

- **Entry**: there is no process `main` and no hosted `luasing_init()`. A
  task named `main` is rejected; the kernel exports its own entry, for
  example:

  ```lsg
  export task kernel_main(boot: pointer) -> nothing
      # boot is an opaque pointer to the boot information (AA05/AA06)
  end
  ```

  Exported tasks are emitted as System V AMD64 wrappers (the same C ABI v1
  boundary as `linux-x64`), so `kernel_main` receives `boot` in `rdi`.
  Global initializers are not run automatically until the boot stub /
  explicit init arrives (AA04/AA05): keep mutable globals zero-initialised
  or constant for now.

- **Boundary**: `foreign task name(...) -> type` declares an external symbol
  the linker resolves (the ABI is the `linux-x64` SysV one); `foreign "dll"
  task ...` is rejected because there is no dynamic loader.

- **Traps**: a trap never prints or exits to an OS. Without a hook the trap
  path is an interrupt-disabled halt loop (`cli; hlt`). If the program
  declares `foreign task luasing_trap(code: integer) -> nothing`, every trap
  calls it first (System V: `code` in `rdi`; the trap number, e.g. 73
  division, 74 overflow, 75 stack, 76 null pointer, 77 bad free/header) and
  halts if it returns. The hook is an undefined external symbol the linker
  resolves.

- **Heap (opt-in)**: off by default — `malloc`, `calloc`, `realloc` and
  `free` are rejected with a diagnostic until the program declares a region
  at the top level:

  ```lsg
  heap 65536   # bytes; 1..64 MiB
  ```

  The declaration emits a global `.bss` symbol `luasing_heap` sized to the
  declared bytes (16-byte aligned) that the linker script places, and pulls
  in the allocator (`__rt_heap_alloc`/`_free`/`_realloc`). A kernel without
  `heap` carries no heap or arena data at all (`nm` shows no `__rt_heap` or
  `__rt_arena`). `heap` is rejected on hosted targets.

## Memory map, allocator and paging (AA08)

The example does not guess memory. The boot stub reads the Multiboot v1
`mmap` (flag bit 6): each entry with E820 type 1 becomes kind 1 and every
other type becomes kind 2. The kernel image is appended as kind 3 and
Multiboot modules as kind 4. Up to 56 loader entries are copied; if the loader
provides no mmap, the stub falls back to `mem_upper` (or two static entries)
and still reserves the kernel. `BootInfo.memory_map` points at that array.

Kinds used by the example:

| kind | Meaning | Allocatable? |
|---|---|---|
| 1 | usable RAM | yes, only inside the mapped 1 GiB |
| 2 | firmware/BIOS reserved, ACPI, non-RAM | never |
| 3 | kernel image | never |
| 4 | Multiboot boot module | never |

The stub builds a single 1 GiB identity mapping (`PML4[0]` → a boot page
directory with one 1 GiB page). That is enough to run at `0x100000`, touch the
low memory map and reach the COM1/framebuffer. It is **not** a paging API:
there are no per-process page tables, no permission bits beyond that one
large mapping, no copy-on-write and no demand paging. The boot route therefore
leaves paging in a known, documented state: identity in `0 .. 0x40000000`,
with memory above that range not accessible. Low memory below 1 MiB is mapped
but never handed out by the allocator. The allocator mirrors that limit.

The kernel's simple physical allocator:

- wraps a 32 KiB bitmap over 262,144 4 KiB pages (`0 .. 1 GiB`); a set bit
  means free;
- starts all-reserved, marks kind-1 entries free, then clears kernel/module
  and all non-usable pages again; pages below 1 MiB stay reserved;
- exports `alloc_page() -> integer` (physical, page-aligned address, or `0`
  when exhausted) and `free_page(address: integer) -> boolean` (rejects
  unaligned, low, non-usable, reserved, kernel/module and doubly freed pages);
- scans linearly from the previous allocation and wraps at 1 GiB. It does not
  coalesce into larger blocks or support requests above a page.

The kernel's AA08 self-test reports the real map size, refusal to free a
kernel page, two allocations, a reserved-range overlap query, free/reuse,
full exhaustion and the count comparison, then reinitialises the allocator.
The QEMU tests in both suites assert those C-ABI reports (plus the AA06/AA07
lines); the serial report must contain 15 lines, and allocations must never
overlap a reserved range. The report is not a substitute for a driver: it
tests the allocator against the boot map, not against every device or ACPI
table.

## Audited builtins

Only pure, in-program builtins that do not touch an OS or firmware are
allowed in `baremetal-x64`:

| Builtin | Why it is allowed |
|---|---|
| `abs`, `min`, `max` | Pure arithmetic. |
| `len`, `len_bytes`, `str_eq`, `str_cmp` | Text scan in memory. |
| `starts_with`, `ends_with`, `contains`, `index_of` | Text scan in memory. |
| `parse_int` | Pure decimal scan to `integer`. |
| `mem_copy`, `mem_set` | Explicit memory writes. |
| `pointer_to_integer`, `integer_to_pointer` | Address/value casts. |

Everything else is rejected with a help line naming the alternative:

| Rejected | Category | Alternative in the help |
|---|---|---|
| `print`, `show`, `println`, `say`, `eprint`, `eprintln` | console | your own `foreign task` / device (volatile MMIO and port builtins arrive with AA03) |
| `read_line`, `read_password` | console input | your own driver |
| `read_file`, `write_file`, `file_exists`, `read_text`, `write_text_file`, `append_text` | filesystem | memory + your own driver |
| `list_dir`, `mkdir`, `remove` | filesystem | memory + your own driver |
| `getenv` | environment | the `boot` pointer of `kernel_main` |
| `sleep`, `time_ms` | clock/timer | your own timer via `foreign task`/MMIO |
| `argc`, `arg` | process arguments | the `boot` pointer |
| `create_vault`, `enter_vault` | OS keystore | your own storage |
| `system` | OS shell | your own driver |
| `exit` | process exit | return from `kernel_main`, the stub halts the CPU |
| `random_integer` | OS randomness | hardware source via `foreign task` or a PRNG |
| `malloc`, `calloc`, `realloc`, `free` | heap | a global `make` array until AA04 |
| `to_text`, `concat`, `to_string`, `substr`, `slice`, `split_into`, `to_hex`, `to_bin`, `write_text` | hosted text arena | your own `bytes[N]` buffer |

## Difference from `uefi-x64`

| | `uefi-x64` | `baremetal-x64` |
|---|---|---|
| Output | PE32+ UEFI application (`.efi`) | ELF64 relocatable object (`.o`) |
| Runs on | UEFI firmware (OVMF/EDK2, real firmware) | Bare metal via your own boot stub and linker script |
| Console / input / timing | UEFI firmware services | None (talk to hardware) |
| `foreign "dll"` | rejected | rejected |
| `say` / `read_line` / `time_ms` / files | Supported on UEFI where applicable | Rejected |
| Heap | Fixed 8 MiB arena in `.bss` | Rejected until declared (AA04) |
| Entry | UEFI `EfiMain` via `task main` | Exported `kernel_main(boot: pointer)` called by the stub |

## Create a minimal OS step by step

The checked-in `examples/baremetal/` is the starter; do not rebuild it from
memory. This is the complete flow from source to serial output:

1. Build the compiler with `cargo build --release`. Have an x86-64 assembler,
   linker and QEMU. On Linux the example uses GNU `as`, `ld` and `objcopy`; on
   Windows the suite uses `clang --target=x86_64-elf`, `ld.lld` and
   `llvm-objcopy`.
2. Read `kernel.lsg`, `boot.lsgh`, `stub.s` and `linker.ld`. The compiler
   produces only a relocatable kernel object; the stub and linker script are
   part of your OS.
3. Produce the Luasing object:

   ```sh
   mkdir -p build
   ./target/release/lsgc examples/baremetal/kernel.lsg \
       --target baremetal-x64 --emit-object -o build/kernel.o
   ```

4. Assemble the boot stub and link the image:

   ```sh
   as --64 examples/baremetal/stub.s -o build/stub.o
   ld -T examples/baremetal/linker.ld -z noexecstack \
       -o build/kernel.elf build/stub.o build/kernel.o
   ```

5. Turn the ELF into the Multiboot flat binary and boot it:

   ```sh
   objcopy -O binary build/kernel.elf build/kernel.bin
   qemu-system-x86_64 -kernel build/kernel.bin -display none \
       -serial file:serial.txt -monitor none -no-reboot -m 128M
   cat serial.txt
   ```

   The image prints `Luasing baremetal OK`, the AA08 memory report and
   `Luasing interrupts OK`, then halts. `-kernel` loads the Multiboot v1
   header; no BIOS disk, UEFI firmware or OS is involved after the jump to
   long mode.

6. Change `kernel_main` and `memory_report` in `kernel.lsg` for your code.
   Add declarations to `boot.lsgh` (or another `.lsgh`) and include them;
   keep the packed layout in sync with `stub.s` if you change `BootInfo`.
   Linker symbols already reserve the actual kernel image and its `.bss`.

7. Re-run the build and QEMU after every change. The example suites are a
   safe regression loop: `tests/run_tests_linux.sh` on Linux and
   `tests/run_tests.ps1` on Windows.

## Honest limits

This is a teaching kernel, not a complete operating system. In particular:

- **x86-64 only**, Multiboot v1, loaded at `0x100000`; no UEFI, ARM, RISC-V
  or 32-bit mode support. Only the first 1 GiB is identity-mapped.
- **Single CPU, single thread.** There is no scheduler, no preemption between
  tasks, no context switch, no user mode and no syscall interface.
- **No driver framework.** The example drives only COM1, a linear framebuffer
  when the loader supplies one, the 8259 PIC and the PIT. There is no disk,
  filesystem, keyboard, network, USB, PCI enumeration, ACPI or SMBIOS.
- **No memory protection.** The one large mapping has no NX/W^X or per-page
  permissions; code, data and MMIO are all reachable as raw memory. The
  allocator is a low-1 GiB bitmap, not virtual memory or a general-paged
  kernel. Requests above one page, coalescing and zones are not implemented.
- **Intentionally unsafe.** Pointers, volatile MMIO and port I/O are visible,
  unchecked casts and `pointer_to_integer` are allowed, and a bad address can
  hang the machine. Some arithmetic traps are checked, but there is no
  process boundary to contain a bug.
- **Interrupt scope.** The IDT/PIC/PIT path is a demo: the wrapper saves the
  general registers before a SysV handler, but not a full floating-point/XMM
  context, and a trap inside a handler halts rather than recovering. Handlers
  must not assume a preemptive scheduler exists.
- **No runtime services.** No libc, dynamic loader, filesystem, clock API or
  default heap; hosted builtins are compile-time errors. `heap <bytes>` is
  opt-in and static in `.bss`.
- **Boot environment assumptions.** The stub assumes a loader that enters in
  32-bit protected mode with a valid Multiboot info pointer and provides a
  usable low memory map. It does not retry alternative boot protocols.

## Compared with freestanding C

| Concern | Freestanding C | Luasing baremetal-x64 |
|---|---|---|
| Build output | ELF object from `gcc/clang -ffreestanding -nostdlib` | ELF relocatable object from `lsgc --emit-object`; linking is external |
| Runtime start | You write `_start`, stack, BSS clear, linker script | Same job, shown in `stub.s` and `linker.ld` |
| Libraries | Same: no libc unless you link one in | No libc; pure builtins are allowed and hosted ones are rejected |
| ABI interop | SysV AMD64 | Exported/foreign tasks use the same SysV AMD64 boundary, so C and assembly can be linked |
| Allocator | You implement one | The AA08 example implements a bitmap allocator over the real boot map |
| Undefined behaviour | Present in C and not removed by `-ffreestanding` | Pointers and MMIO are still unsafe; some arithmetic/stack/null checks trap |
| Tooling | Mature compilers, debuggers and static analyzers | Younger toolchain; a small, auditable compiler with explicit profile rules |
| Isolation | None unless you build it | None unless you build it |

The practical difference is not that one is magically safe: both trust your
kernel. Luasing makes the freestanding boundary explicit at compile time and
keeps the example's unsafe hardware work visible; C gives you decades of
tooling and existing freestanding code. Writing the same bootstrap, serial
port and page allocator in C remains a reasonable comparison and is the
baseline this example is meant to teach.

## Status of the series

- **AA01 (this phase)**: target, freestanding profile diagnostics, SysV
  export wrappers, `cli; hlt` trap path, this document.
- AA02 (done): fixed-width integers (`u8`..`i64`) and `packed record`; see
  [fixed-width-integers.md](fixed-width-integers.md).
- **AA03 (done)**: hardware builtins, baremetal-x64 only (rejected on hosted
  targets with a clear diagnostic): `volatile_read8/16/32/64(ptr)` →
  `u8/u16/u32/u64` (zero-extended), `volatile_write8/16/32/64(ptr, v)` with
  the exact width store, `memory_barrier()` → `mfence`, `port_in8/16/32(port)`
  and `port_out8/16/32(port, v)` → `in`/`out` on `dx`, `cpu_hlt()` →
  `hlt`, `cpu_cli()`/`cpu_sti()` → `cli`/`sti`, `cpu_pause()` → `pause`.
  The instructions are emitted inline as written, also with `--triton`; the
  Linux suite checks the disassembly of an emitted object.
- **AA04 (done)**: opt-in `heap <bytes>` region (global `luasing_heap` in
  `.bss`) and the `foreign task luasing_trap(code: integer) -> nothing` hook,
  with `cli; hlt` as the fallback.
- **AA05 (done)**: boot contract in [examples/baremetal/](../examples/baremetal/README.md):
  GNU as stub (`stub.s`: disables interrupts, sets a 16 KiB stack, clears
  `.bss` from `__bss_start..__bss_end`, fills the packed 56-byte `BootInfo`
  packet — magic `LSBI`, version 1, memory map pointer/count/entry size,
  framebuffer fields — calls `kernel_main(boot)` in `rdi`, then `cli; hlt`),
  defines `luasing_trap` (halts), and `linker.ld` places `.text/.rodata/
  .data/.bss` at `0x100000` with `ENTRY(_start)` and `__text/__rodata/__data/
  __bss_start/end` symbols. `MemoryMapEntry` is packed (24 bytes: base,
  length, kind, reserved).
- **AA06 (done)**: `examples/baremetal/` boots in QEMU. The stub is a
  Multiboot v1 image (AOUT kludge header, `objcopy -O binary`): 32-bit
  `_start` clears `.bss`, builds a page-table pair that works as legacy PAE
  PDPT/PD and as 4-level PML4/PDPT (1 GiB identity page), enters long mode,
  fills `BootInfo` from the Multiboot memory map (with a `mem_upper`
  fallback), calls `kernel_main(boot)` and halts. The kernel configures COM1
  (115200 8N1) with `port_out8`/`port_in8`, prints `Luasing baremetal OK`,
  paints a striped 32-bpp framebuffer pattern when `BootInfo.framebuffer !=
  0`, and returns to the stub halt loop. The suites boot the flat image with
  `qemu-system-x86_64` and assert the serial output (explicit SKIP if QEMU or
  the ELF tools are missing).
- **AA07 (done)**: IDT/PIC/PIT set-up in the stub (`luasing_arch_init`),
  handler registration from Luasing (`luasing_irq_register(vector,
  task(integer) -> nothing)`), 16 IRQ stubs plus `isr_common` (saves all GP
  registers, aligns the stack for the SysV call, calls the handler with the
  vector in `rdi`, sends the PIC EOI, restores registers and returns with
  `iretq`); bad vectors halt.
  The example counts five 100 Hz PIT ticks with `cpu_hlt()` and prints
  `Luasing interrupts OK` over COM1; the suites boot it in QEMU and assert
  both serial lines (Linux also checks the `iretq`/`lidt` disassembly).
- **AA08 (done)**: real Multiboot memory map consumption with firmware
  reserved ranges, kernel and module reservation, a 4 KiB bitmap allocator
  (`alloc_page`/`free_page`) over the mapped 1 GiB, a QEMU self-test proving
  no reserved overlap plus free/reuse and full exhaustion, the `.lsgh`
  header include used by `examples/baremetal/boot.lsgh`, and the complete
  minimal-OS guide, limits and C comparison in this document. The Windows
  and Linux suites assert the map-derived serial report; no release note was
  added because no release was requested.
