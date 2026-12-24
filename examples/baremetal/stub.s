# Baremetal boot stub for examples/baremetal (GNU as, AT&T syntax, x86-64).
#
# Boot protocol (documented in README.md): the image is a Multiboot v1 ELF
# loaded at 0x00100000 (0x1BADB002 header below). QEMU `-kernel` (and any
# Multiboot v1 loader) enters _start in 32-bit protected mode with %eax =
# 0x2BADB002 and %ebx = physical address of the Multiboot info structure.
#
#   _start (32-bit)  : clear .bss, save the Multiboot pointer, build minimal
#                      identity page tables (2 MiB pages over the first 1 GiB),
#                      enable PAE + long mode, load the 64-bit GDT and jump
#                      to long_mode_entry.
#   long_mode_entry  : set the 16 KiB stack, fill the packed BootInfo packet
#                      (memory map from the Multiboot mem_upper field when
#                      present, else the static fallback map), call
#                      kernel_main(boot) with boot in %rdi (System V), and
#                      halt with cli; hlt if it returns.
#
# No firmware or OS service is called after the jump.

    .section .multiboot,"a"
    .align 4
multiboot_header:
    .long 0x1BADB002            # magic
    .long 0x00010003            # flags: AOUT kludge + align + memory info
    .long -(0x1BADB002 + 0x00010003) # checksum
    .long multiboot_header      # header_addr (physical)
    .long __kernel_start        # load_addr: file offset 0 is loaded here
    .long __load_end            # load_end_addr: end of file data
    .long __bss_end             # bss_end_addr
    .long _start                # entry_addr

    .section .text.boot
    .code32
    .globl _start
    .type _start, @function
_start:
    cli
    movl $kernel_stack_top, %esp

    # Clear .bss = [__bss_start, __bss_end) (32-bit addresses, all < 4 GiB).
    movl $__bss_start, %edi
    movl $__bss_end, %ecx
    xorl %eax, %eax
1:
    cmpl %ecx, %edi
    jae 2f
    movb $0, (%edi)
    incl %edi
    jmp 1b
2:
    # Save the Multiboot info pointer (%ebx) for the 64-bit stage.
    movl %ebx, mb_info_ptr

    # Trampoline tables (work both as legacy PAE PDPT and as PML4):
    #   boot_pt[0] -> boot_pd | 3
    #   boot_pd[0] = 0x83: one 1 GiB page (64-bit) / 2 MiB huge page (legacy)
    # mapping virtual 0..2 MiB to physical 0..2 MiB, enough for the jump.
    movl $boot_pd, %eax
    orl $3, %eax
    movl %eax, boot_pt
    movl $0x83, boot_pd
    # The same boot_pt page works as a 4-level PML4 in long mode:
    #   PML4[0] = boot_pd | 3  -> PDPT = boot_pd, whose entry 0 is 0x83:
    #   a 1 GiB identity page covering 0..1 GiB (the whole kernel image,
    #   stack and page tables live below 2 MiB). In legacy PAE the same
    #   entries are a 2 MiB huge page, enough for the far jump itself.

    # GDT with a 64-bit code segment and a data segment.
    lgdt gdt64_ptr

    # PAE + long mode + paging (CR3 = trampoline table).
    movl $boot_pt, %eax
    movl %eax, %cr3
    movl %cr4, %eax
    orl $(1 << 5), %eax
    movl %eax, %cr4
    movl $0xC0000080, %ecx
    rdmsr
    orl $(1 << 8), %eax
    wrmsr
    movl %cr0, %eax
    orl $(1 << 31), %eax
    movl %eax, %cr0

    # Far jump to the 64-bit code segment (selector 0x08).
    ljmp $0x08, $long_mode_entry
    .size _start, .-_start

    .code64
    .type long_mode_entry, @function
long_mode_entry:
    cli
    movw $0x10, %ax
    movw %ax, %ds
    movw %ax, %es
    movw %ax, %ss
    movw %ax, %fs
    movw %ax, %gs
    movq $kernel_stack_top, %rsp

    # Fill the BootInfo packet (packed layout mirrored from kernel.lsg).
    lea boot_info(%rip), %rbx
    lea memory_map(%rip), %rax
    movq %rax, 8(%rbx)          # memory_map pointer
    movq $24, 24(%rbx)          # memory_map_entry_size
    movq $0, 32(%rbx)           # framebuffer absent
    movq $0, 40(%rbx)           # width/height
    movq $0, 48(%rbx)           # pitch/bpp

    # Use the Multiboot memory info when the loader provided it.
    movl mb_info_ptr(%rip), %ecx
    testl %ecx, %ecx
    jz no_mbi
    testl $1, (%ecx)            # flags bit 0: mem_lower/mem_upper valid
    jz no_mbi
    movl 8(%ecx), %eax          # mem_upper: KiB above 1 MiB
    shlq $10, %rax
    testq %rax, %rax
    jnz 4f
    movq $0x00100000, %rax
4:
    movq $0x00100000, memory_map(%rip)        # base
    movq %rax, memory_map+8(%rip)             # length of usable RAM above 1 MiB
    movl $1, memory_map+16(%rip)              # kind: usable
    movl $0, memory_map+20(%rip)
    lea __kernel_start(%rip), %rdx
    lea __kernel_end(%rip), %rax
    subq %rdx, %rax
    movq %rdx, memory_map+24(%rip)            # kernel region base
    movq %rax, memory_map+32(%rip)            # kernel region length
    movl $3, memory_map+40(%rip)              # kind: kernel
    movl $0, memory_map+44(%rip)
    movq $2, 16(%rbx)                         # two entries
    jmp boot_ready
no_mbi:
    movq $2, 16(%rbx)                         # static fallback map
boot_ready:
    lea boot_info(%rip), %rdi                 # first argument: boot pointer
    call kernel_main
5:
    cli
    hlt
    jmp 5b
    .size long_mode_entry, .-long_mode_entry

    # Trap hook for `foreign task luasing_trap(code: integer) -> nothing`.
    .section .text
    .globl luasing_trap
    .type luasing_trap, @function
luasing_trap:
    cli
    hlt
    jmp luasing_trap
    .size luasing_trap, .-luasing_trap

    .section .rodata
    .align 8
gdt64:
    .quad 0
    .quad 0x00AF9A000000FFFF    # 64-bit code
    .quad 0x00AF92000000FFFF    # data
gdt64_end:

    .section .data
    .align 8
gdt64_ptr:
    .word gdt64_end - gdt64 - 1
    .quad gdt64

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
memory_map:                 # packed MemoryMapEntry[2], 48 bytes (fallback)
    .quad 0x0000000000100000
    .quad 0x0000000000100000
    .long 3
    .long 0
    .quad 0x0000000001000000
    .quad 0x0000000007000000
    .long 1
    .long 0

    .section .bss
    .align 16
kernel_stack:
    .skip 16384
kernel_stack_top:

    .align 4096
boot_pt:
    .skip 4096
boot_pd:
    .skip 4096
    .align 8
mb_info_ptr:
    .skip 8

    .section .note.GNU-stack,"",@progbits
