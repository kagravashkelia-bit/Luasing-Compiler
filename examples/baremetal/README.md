# Luasing baremetal example (x86-64)

A minimal freestanding kernel: Luasing kernel object (`kernel.lsg`),
external GNU assembly boot stub (`stub.s`) and a linker script
(`linker.ld`). Nothing here uses an OS or firmware service.

| File | Role |
|---|---|
| `kernel.lsg` | Kernel in Luasing: packed `BootInfo` / `MemoryMapEntry` records (mirrored in `stub.s`), `luasing_trap` hook, `export task kernel_main(boot: pointer)`. |
| `stub.s` | GNU as boot stub: disables interrupts, sets a 16 KiB stack, clears `.bss` using the linker symbols, fills the `BootInfo` packet and calls `kernel_main(boot)` (SysV `%rdi`), then halts. |
| `linker.ld` | Places `.text/.rodata/.data/.bss` at `0x00100000`, `ENTRY(_start)`, and exports `__text_start/__text_end`, `__rodata_start/__rodata_end`, `__data_start/__data_end`, `__bss_start/__bss_end`, `__kernel_start/__kernel_end`. |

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
`kind: u32` at 16 (`1` usable RAM, `2` reserved, `3` kernel), `reserved: u32`
at 20.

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
SKIP when they are missing). Booting the image in QEMU arrives with AA06.
