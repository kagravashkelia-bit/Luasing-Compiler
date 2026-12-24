# Baremetal boot stub for examples/baremetal (GNU as, AT&T syntax, x86-64).
#
# Entry contract (documented in README.md):
#   _start is the ELF entry (-T linker.ld sets ENTRY(_start)).
#   * The stub disables interrupts, sets a 16 KiB stack from .bss and clears
#     the whole .bss (__bss_start .. __bss_end from the linker script).
#   * It fills the BootInfo packet (packed layout mirrored from kernel.lsg):
#     magic "LSBI", version 1, pointer/size/count of a static memory map and
#     zeroed framebuffer fields.
#   * It calls kernel_main(boot) with the pointer in %rdi (System V AMD64).
#   * If kernel_main returns, the stub halts the CPU (cli; hlt loop).

    .section .text.boot
    .globl _start
    .type _start, @function
_start:
    cli
    lea kernel_stack_top(%rip), %rsp

    # Clear .bss = [__bss_start, __bss_end)
    lea __bss_start(%rip), %rdi
    lea __bss_end(%rip), %rcx
    xor %eax, %eax
1:
    cmp %rcx, %rdi
    jae 2f
    movb $0, (%rdi)
    inc %rdi
    jmp 1b
2:
    # Fill the BootInfo packet with the memory map location.
    lea boot_info(%rip), %rbx
    lea memory_map(%rip), %rax
    movq %rax, 8(%rbx)      # memory_map
    movq $2, 16(%rbx)       # memory_map_entries
    movq $24, 24(%rbx)      # memory_map_entry_size
    movq $0, 32(%rbx)       # framebuffer absent for now
    movq $0, 40(%rbx)       # width/height 0
    movq $0, 48(%rbx)       # pitch/bpp 0

    lea boot_info(%rip), %rdi   # first C argument: boot pointer
    call kernel_main

3:
    cli
    hlt
    jmp 3b
    .size _start, .-_start

    .section .text
    .globl luasing_trap
    .type luasing_trap, @function
luasing_trap:
    cli
    hlt
    jmp luasing_trap
    .size luasing_trap, .-luasing_trap

    .section .data
    .align 8
boot_info:                  # packed BootInfo, 56 bytes
    .ascii "LSBI"           # magic = 0x4942534C
    .long 1                 # version
    .quad 0                 # memory_map (filled at boot)
    .quad 0                 # memory_map_entries
    .quad 0                 # memory_map_entry_size
    .quad 0                 # framebuffer
    .long 0                 # framebuffer_width
    .long 0                 # framebuffer_height
    .long 0                 # framebuffer_pitch
    .long 0                 # framebuffer_bpp

    .align 8
memory_map:                 # packed MemoryMapEntry[2], 48 bytes
    .quad 0x0000000000100000   # base: kernel load area
    .quad 0x0000000000100000   # length
    .long 3                    # kind: kernel
    .long 0
    .quad 0x0000000001000000   # base: usable RAM region (example)
    .quad 0x0000000007000000   # length
    .long 1                    # kind: usable
    .long 0

    .section .bss
    .align 16
kernel_stack:
    .skip 16384
kernel_stack_top:
    .section .note.GNU-stack,"",@progbits
