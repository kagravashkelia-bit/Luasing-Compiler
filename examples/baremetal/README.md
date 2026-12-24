# Luasing baremetal example (x86-64)

A minimal freestanding kernel: Luasing kernel object (`kernel.lsg`),
external GNU assembly boot stub (`stub.s`) and a linker script
(`linker.ld`). Nothing here uses an OS or firmware service.

| File | Role |
|---|---|
| `kernel.lsg` | Kernel in Luasing: header types from `boot.lsgh`, the AA08 page allocator and memory report, serial/framebuffer output, the AA07 timer handler, `luasing_trap` hook and `export task kernel_main(boot: pointer)`. |
| `boot.lsgh` | C-style header shared through `include`: packed `BootInfo` and `MemoryMapEntry` declarations plus their layout comments. Included by `kernel.lsg`; the assembly stub mirrors the same byte layout. |
| `stub.s` | GNU as boot stub: disables interrupts, sets a 16 KiB stack, clears `.bss` using the linker symbols, fills the `BootInfo` packet and calls `kernel_main(boot)` (SysV `%rdi`), then halts. |
| `linker.ld` | Places `.text/.rodata/.data/.bss` at `0x00100000`, `ENTRY(_start)`, and exports `__text_start/__text_end`, `__rodata_start/__rodata_end`, `__data_start/__data_end`, `__bss_start/__bss_end`, `__kernel_start/__kernel_end`. |

## Boot route (Multiboot v1, QEMU `-kernel`)

The image is a Multiboot v1 flat binary (`objcopy -O binary kernel.elf
kernel.bin`); the header in `stub.s` uses the AOUT kludge fields so the loader
places it at `0x00100000`. QEMU `-kernel kernel.bin` (or any Multiboot v1
loader) enters `_start` in 32-bit protected mode with `%ebx` pointing at the
Multiboot info structure:

1. the 32-bit stub clears `.bss`, builds one page-table page pair that works
   as a legacy PAE PDPT/PD for the transition and as a 4-level PML4/PDPT
   (1 GiB identity page) after the far jump, enables PAE/long mode/paging and
   jumps to the 64-bit `long_mode_entry`;
2. `long_mode_entry` sets the 16 KiB stack and fills `BootInfo` from the
   real Multiboot v1 memory map (`mmap_length` / `mmap_addr`, flag bit 6):
   usable entries become kind 1 and every other E820 type becomes kind 2, up
   to 56 loader entries. It appends the kernel image as kind 3 and each
   Multiboot module as kind 4, then calls `kernel_main(boot)` in `%rdi` and
   halts with `cli; hlt`;
3. if the loader supplied no usable mmap, the stub falls back to `mem_upper`
   for one usable range (or, with no `mem_upper`, to two static entries); it
   still reserves the kernel. Firmware-reserved entries are never handed to
   the allocator.

After the jump to `long_mode_entry` no firmware, BIOS or OS service is used:
the kernel only talks to the COM1 UART (`port_in8`/`port_out8`) and, when
`BootInfo.framebuffer` is non-zero, to the framebuffer with
`volatile_read32`/`volatile_write32`.

## Physical memory (AA08)

The kernel stays inside the single 1 GiB identity page built by the stub, so
the allocator only manages pages `0 .. 0x40000000` in 4 KiB units (262,144
pages; a 32 KiB bitmap). Memory below 1 MiB is never handed out. A set bit
means "free"; the bitmap starts all-reserved, `memory_init` marks only kind-1
ranges free and then clears the kernel and module ranges again, so firmware
reserved regions (kind 2) cannot be allocated.

- `alloc_page() -> integer` returns a page-aligned physical address (or `0`
  when the map has no free page). It scans linearly from the last successful
  allocation and wraps around at the 1 GiB limit.
- `free_page(address: integer) -> boolean` accepts only an allocated, aligned
  page inside a kind-1 range; it rejects low memory, unaligned addresses,
  kernel/module pages, non-usable ranges and double frees.
- The example reports the real number of map entries, rejects freeing a
  kernel page, allocates two pages, proves neither overlaps a reserved range,
  frees the first one and proves it is reused, then exhausts the bitmap and
  checks the exhausted count equals the usable free-page count. It finally
  reinitialises the allocator so the interrupt demo starts from a clean map.
- This is a bitmap allocator without virtual memory management, a page
  table API, copy-on-write or swapping. Range kinds are the boot loader's
  answer, not a complete firmware table: the example only maps the low 1 GiB
  and does not discover RAM above it.

## Interrupts (AA07)

The stub provides the minimal interrupt plumbing (no library, just what the
kernel needs):

- `luasing_arch_init()`: builds a 256-entry IDT (vectors 32..47 point to the
  16 IRQ stubs; everything else halts), remaps the 8259 PIC to 32..47,
  unmasks all IRQs and programs the PIT at 100 Hz.
- `luasing_irq_register(vector, handler)`: stores a Luasing task pointer
  (`task(integer) -> nothing`, passed as a compiler-generated C-ABI
  trampoline) in `irq_handlers[vector]`.
- `isr32..isr47` push a dummy error code and the vector and jump to
  `isr_common`, which saves all 15 general registers, aligns `%rsp` for the
  System V call, calls `handler(vector)` with the vector in `%rdi`, sends the
  PIC EOI (both chips for vectors ≥ 40), restores every register and returns
  with `iretq`. The handler sees normal Luasing code: globals, calls and port
  I/O work; it must not trap (a trap goes to `luasing_trap`, which halts).
- A handler that returns normally resumes the interrupted code untouched;
  a handler that faults or returns with a corrupted stack is not silently
  ignored: the stub keeps the IDT entry target and a bad vector lands in the
  halt loop (`isr_bad`), and any Luasing trap reaches the `luasing_trap`
  halt.

The example registers `timer_handler` for vector 32, enables interrupts
(`cpu_sti`), and waits with `cpu_hlt()` (the CPU sleeps until an interrupt)
until the handler has counted five ticks. Output over COM1:

```text
Luasing baremetal OK
memory map entries: 8
free pages: 32457
free kernel page: no
alloc a: 0x0000000000117000
alloc b: 0x0000000000118000
alloc a reserved range: no
alloc b reserved range: no
free a: yes
realloc a: 0x0000000000117000
reused a: yes
exhausted pages: 32457
pages match usable: yes
out of pages again: yes
Luasing interrupts OK
```

## Entry contract

- `_start` (from `stub.s`, placed first in `.text` by `*(.text.boot)`) is the
  ELF entry point.
- The stub clears `.bss` (`__bss_start .. __bss_end`), installs the stack
  from `.bss`, builds `BootInfo` in `.data`, and calls
  `kernel_main(boot)` with `boot` in `%rdi` (System V AMD64, the same ABI as
  `export task`).
- If `kernel_main` returns, the stub runs `cli; hlt` in a loop.
- `luasing_trap(code)` is defined by the stub (halts the CPU). The kernel
  declares it with `foreign task luasing_trap(code: integer) -> nothing`, so
  every Luasing trap reaches the stub hook before halting.

## BootInfo layout (packed, 56 bytes)

Mirrored byte for byte in `stub.s`:

| Offset | Field | Type | Notes |
|---|---|---|---|
| 0 | `magic` | `u32` | `0x4942534C` (`"LSBI"`) |
| 4 | `version` | `u32` | `1` |
| 8 | `memory_map` | `u64` | pointer to `MemoryMapEntry[]` |
| 16 | `memory_map_entries` | `u64` | number of entries |
| 24 | `memory_map_entry_size` | `u64` | `sizeof(MemoryMapEntry)` = 24 |
| 32 | `framebuffer` | `u64` | 0 when absent |
| 40 | `framebuffer_width` | `u32` | |
| 44 | `framebuffer_height` | `u32` | |
| 48 | `framebuffer_pitch` | `u32` | bytes per line |
| 52 | `framebuffer_bpp` | `u32` | bits per pixel |

`MemoryMapEntry` (packed, 24 bytes): `base: u64` at 0, `length: u64` at 8,
`kind: u32` at 16 (`1` usable RAM, `2` firmware/BIOS reserved, `3` kernel,
`4` boot module), `reserved: u32` at 20.

## Build and link

From the repository root (needs `lsgc`, GNU `as` and `ld`):

```sh
mkdir -p build
./target/release/lsgc examples/baremetal/kernel.lsg \
    --target baremetal-x64 --emit-object -o build/kernel.o
as --64 examples/baremetal/stub.s -o build/stub.o
ld -T examples/baremetal/linker.ld -z noexecstack -o build/kernel.elf \
    build/stub.o build/kernel.o
readelf -h build/kernel.elf        # Entry point 0x100000, EXEC
nm build/kernel.elf | grep -E '_start|kernel_main|__(text|rodata|data|bss)_'
```

The Linux suite runs these steps with the system `as` and `ld` (explicit
SKIP when they are missing).

## Boot in QEMU

```sh
objcopy -O binary build/kernel.elf build/kernel.bin
timeout 5s qemu-system-x86_64 -kernel build/kernel.bin     -display none -serial file:serial.txt -monitor none -no-reboot
cat serial.txt
```

Expected serial output (COM1, 115200 8N1):

```text
Luasing baremetal OK
memory map entries: 8
free pages: 32457
free kernel page: no
alloc a: 0x0000000000117000
alloc b: 0x0000000000118000
alloc a reserved range: no
alloc b reserved range: no
free a: yes
realloc a: 0x0000000000117000
reused a: yes
exhausted pages: 32457
pages match usable: yes
out of pages again: yes
Luasing interrupts OK
```

The Linux suite runs this boot automatically with the system `as`/`ld` and
asserts the map-derived report, the reuse test and the exhaustion check;
the Windows suite does the same with `clang --target=x86_64-elf` and `ld.lld`
(both report an explicit SKIP when the tools or QEMU are missing). The
`BootInfo` framebuffer fields are zero on the QEMU `-kernel` path; a loader
that provides a linear framebuffer fills them and the kernel paints a simple
striped pattern with volatile 32-bit writes.
