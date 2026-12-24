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
  fills `BootInfo` from the Multiboot `mem_upper` field when present, calls
  `kernel_main(boot)` and halts. The kernel configures COM1 (115200 8N1)
  with `port_out8`/`port_in8`, prints `Luasing baremetal OK`, paints a
  striped 32-bpp framebuffer pattern when `BootInfo.framebuffer != 0`, and
  returns to the stub halt loop. The Linux suite boots the flat image with
  `qemu-system-x86_64` and asserts the exact serial line (explicit SKIP if
  QEMU or objcopy is missing).
- **AA07 (done)**: IDT/PIC/PIT set-up in the stub (`luasing_arch_init`),
  handler registration from Luasing (`luasing_irq_register(vector,
  task(integer) -> nothing)`), 16 IRQ stubs plus `isr_common` (saves all GP
  registers, aligns the stack for the SysV call, calls the handler with the
  vector in `rdi`, sends the PIC EOI, restores registers and returns with
  `iretq`); bad vectors halt.
  The example counts five 100 Hz PIT ticks with `cpu_hlt()` and prints
  `Luasing interrupts OK` over COM1; the Linux suite boots it in QEMU and
  asserts both serial lines plus the `iretq`/`lidt` disassembly.
- AA08: physical memory, paging and closing documentation.
