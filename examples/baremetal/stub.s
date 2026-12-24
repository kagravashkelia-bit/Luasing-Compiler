# Baremetal boot stub for examples/baremetal (GNU as, AT&T syntax, x86-64).
#
# Boot protocol (documented in README.md): the image is a Multiboot v1 ELF
# loaded at 0x00100000 (0x1BADB002 header below). QEMU `-kernel` (and any
# Multiboot v1 loader) enters _start in 32-bit protected mode with %eax =
# 0x2BADB002 and %ebx = physical address of the Multiboot info structure.
#
#   _start (32-bit)  : clear .bss, save the Multiboot pointer, build minimal
#                      identity page tables (one 1 GiB page over 0..1 GiB),
#                      enable PAE + long mode, load the 64-bit GDT and jump
#                      to long_mode_entry.
#   long_mode_entry  : set the 16 KiB stack, fill the packed BootInfo packet
#                      (real Multiboot mmap when present, else mem_upper or the
#                      static fallback), add kernel/module reservations, call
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
    lea memory_map(%rip), %rdi
    movq %rdi, 8(%rbx)          # memory_map pointer
    movq $24, 24(%rbx)          # memory_map_entry_size
    movq $0, 32(%rbx)           # framebuffer absent
    movq $0, 40(%rbx)           # width/height
    movq $0, 48(%rbx)           # pitch/bpp

    # Copy the Multiboot memory map when the loader provides one (flags bit 6).
    # Each E820 entry is: u32 size (excluding itself), u64 base, u64 length,
    # u32 type. Unknown types become "reserved"; only type 1 is usable RAM.
    xorl %r8d, %r8d             # number of MemoryMapEntry records written
    movl mb_info_ptr(%rip), %ecx
    testl %ecx, %ecx
    jz fallback_map
    testl $0x40, (%ecx)
    jz mem_upper_map
    movl 44(%ecx), %r9d         # mmap_length
    movl 48(%ecx), %esi         # mmap_addr
mmap_loop:
    testl %r9d, %r9d
    jz mmap_done
    cmpl $56, %r8d              # leave room for the kernel and modules
    jae mmap_done
    movl (%esi), %eax
    cmpl $20, %eax              # standard E820 payload size
    jne mmap_done
    leal 4(%eax), %r10d
    cmpl %r9d, %r10d
    ja mmap_done                # malformed length: keep what we copied
    movq 4(%esi), %r11
    movq %r11, 0(%rdi)
    movq 12(%esi), %r11
    movq %r11, 8(%rdi)
    movl 20(%esi), %r11d        # E820 type
    cmpl $1, %r11d
    je 1f
    movl $2, %r11d              # reserved/firmware (ACPI, NVS, bad, ...)
1:
    movl %r11d, 16(%rdi)
    movl $0, 20(%rdi)
    addq $24, %rdi
    incl %r8d
    addl %r10d, %esi
    subl %r10d, %r9d
    jmp mmap_loop
mmap_done:
    testl %r8d, %r8d
    jz mem_upper_map
    jmp add_kernel
mem_upper_map:
    testl $1, (%ecx)            # flags bit 0: mem_lower/mem_upper valid
    jz fallback_map
    movl 8(%ecx), %eax          # mem_upper: KiB above 1 MiB
    shlq $10, %rax
    testq %rax, %rax
    jz fallback_map
    movq $0x00100000, 0(%rdi)
    movq %rax, 8(%rdi)
    movl $1, 16(%rdi)
    movl $0, 20(%rdi)
    addq $24, %rdi
    incl %r8d
add_kernel:
    cmpl $63, %r8d
    jae map_done
    lea __kernel_start(%rip), %r10
    lea __kernel_end(%rip), %r11
    subq %r10, %r11
    movq %r10, 0(%rdi)
    movq %r11, 8(%rdi)
    movl $3, 16(%rdi)
    movl $0, 20(%rdi)
    addq $24, %rdi
    incl %r8d
    # Boot modules (flags bit 3) are reserved too: mod_start/mod_end are u32.
    testl $0x8, (%ecx)
    jz map_done
    movl 20(%ecx), %eax         # mods_count
    testl %eax, %eax
    jz map_done
    movl 24(%ecx), %edx         # mods_addr
module_loop:
    testl %eax, %eax
    jz map_done
    cmpl $64, %r8d
    jae map_done
    movl (%edx), %r10d
    movl 4(%edx), %r11d
    cmpl %r11d, %r10d
    jae module_next
    movq %r10, 0(%rdi)
    subq %r10, %r11
    movq %r11, 8(%rdi)
    movl $4, 16(%rdi)
    movl $0, 20(%rdi)
    addq $24, %rdi
    incl %r8d
module_next:
    addl $12, %edx
    decl %eax
    jmp module_loop
map_done:
    movq %r8, 16(%rbx)
    jmp boot_ready
fallback_map:
    # No usable Multiboot map: reserve the kernel and offer RAM 16..128 MiB.
    lea memory_map(%rip), %rdi
    movq $0x00100000, 0(%rdi)
    movq $0x00100000, 8(%rdi)
    movl $3, 16(%rdi)
    movl $0, 20(%rdi)
    movq $0x01000000, 24(%rdi)
    movq $0x07000000, 32(%rdi)
    movl $1, 40(%rdi)
    movl $0, 44(%rdi)
    movq $2, 16(%rbx)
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

    # ---- interrupt support (AA07) ----
    # IDT (256 gates), PIC remap to vectors 32..47, PIT timer at 100 Hz,
    # 16 IRQ entry stubs and one common wrapper. Handlers are Luasing tasks
    # registered with luasing_irq_register(vector, handler): the wrapper
    # saves every general register, calls handler(vector) with vector in
    # %rdi (System V ABI), sends the PIC EOI and returns with iretq, so the
    # interrupted code resumes untouched.
    .code64
    .section .text
    .globl luasing_arch_init
    .type luasing_arch_init, @function
luasing_arch_init:
    # Fill all 256 IDT entries with the bad handler first.
    lea idt(%rip), %rdi
    lea isr_bad(%rip), %rax
    movq $256, %rcx
1:
    movq %rax, %r8
    movw %ax, 0(%rdi)
    movw $0x0008, 2(%rdi)
    movb $0, 4(%rdi)
    movb $0x8E, 5(%rdi)
    shrq $16, %r8
    movw %r8w, 6(%rdi)
    shrq $16, %r8
    movl %r8d, 8(%rdi)
    movl $0, 12(%rdi)
    addq $16, %rdi
    decq %rcx
    jnz 1b
    # Vectors 32..47 get the 16 IRQ stubs.
    lea idt+512(%rip), %rdi
    lea isr_table(%rip), %rsi
    movq $16, %rcx
2:
    movq (%rsi), %rax
    movq %rax, %r8
    movw %ax, 0(%rdi)
    movw $0x0008, 2(%rdi)
    movb $0, 4(%rdi)
    movb $0x8E, 5(%rdi)
    shrq $16, %r8
    movw %r8w, 6(%rdi)
    shrq $16, %r8
    movl %r8d, 8(%rdi)
    movl $0, 12(%rdi)
    addq $8, %rsi
    addq $16, %rdi
    decq %rcx
    jnz 2b
    lidt idt_ptr(%rip)

    # Remap the 8259 PIC: master -> 32..39, slave -> 40..47.
    movb $0x11, %al
    outb %al, $0x20
    outb %al, $0xA0
    movb $0x20, %al
    outb %al, $0x21
    movb $0x28, %al
    outb %al, $0xA1
    movb $0x04, %al
    outb %al, $0x21
    movb $0x02, %al
    outb %al, $0xA1
    movb $0x01, %al
    outb %al, $0x21
    outb %al, $0xA1
    # Unmask all IRQs.
    movb $0x00, %al
    outb %al, $0x21
    outb %al, $0xA1

    # PIT channel 0 at 100 Hz (divisor 11932).
    movb $0x36, %al
    outb %al, $0x43
    movw $11932, %ax
    outb %al, $0x40
    movb %ah, %al
    outb %al, $0x40
    ret
    .size luasing_arch_init, .-luasing_arch_init

    .globl luasing_irq_register
    .type luasing_irq_register, @function
luasing_irq_register:
    # rdi = vector, rsi = handler (C ABI function pointer)
    lea irq_handlers(%rip), %rax
    movq %rsi, (%rax,%rdi,8)
    ret
    .size luasing_irq_register, .-luasing_irq_register

    .macro IRQ_STUB n
isr\n:
    pushq $0
    pushq $\n
    jmp isr_common
    .endm

    IRQ_STUB 32
    IRQ_STUB 33
    IRQ_STUB 34
    IRQ_STUB 35
    IRQ_STUB 36
    IRQ_STUB 37
    IRQ_STUB 38
    IRQ_STUB 39
    IRQ_STUB 40
    IRQ_STUB 41
    IRQ_STUB 42
    IRQ_STUB 43
    IRQ_STUB 44
    IRQ_STUB 45
    IRQ_STUB 46
    IRQ_STUB 47

    .type isr_common, @function
isr_common:
    pushq %rax
    pushq %rbx
    pushq %rcx
    pushq %rdx
    pushq %rsi
    pushq %rdi
    pushq %rbp
    pushq %r8
    pushq %r9
    pushq %r10
    pushq %r11
    pushq %r12
    pushq %r13
    pushq %r14
    pushq %r15
    # Stack: 15 saved regs (120) + error code (8) + vector (8): the vector
    # pushed last sits at 120(%rsp). Save the frame in %rbp (already saved
    # above) and align %rsp so the handler is entered with the System V
    # stack alignment; interrupts can arrive with either alignment.
    movq %rsp, %rbp
    andq $-16, %rsp
    movq 120(%rbp), %rax           # vector
    lea irq_handlers(%rip), %rdx
    movq (%rdx,%rax,8), %rdx
    testq %rdx, %rdx
    jz 3f
    movq %rax, %rdi
    call *%rdx
3:
    movq 120(%rbp), %rax
    cmpq $40, %rax
    jb 4f
    movb $0x20, %al
    outb %al, $0xA0
4:
    movb $0x20, %al
    outb %al, $0x20
    movq %rbp, %rsp
    popq %r15
    popq %r14
    popq %r13
    popq %r12
    popq %r11
    popq %r10
    popq %r9
    popq %r8
    popq %rbp
    popq %rdi
    popq %rsi
    popq %rdx
    popq %rcx
    popq %rbx
    popq %rax
    addq $16, %rsp                 # drop vector and error code
    iretq
    .size isr_common, .-isr_common

    .type isr_bad, @function
isr_bad:
    cli
    hlt
    jmp isr_bad
    .size isr_bad, .-isr_bad

    .section .rodata
    .align 8
isr_table:
    .quad isr32, isr33, isr34, isr35, isr36, isr37, isr38, isr39
    .quad isr40, isr41, isr42, isr43, isr44, isr45, isr46, isr47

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
idt_ptr:
    .word 256 * 16 - 1
    .quad idt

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
    .align 16
memory_map:                 # packed MemoryMapEntry[64], 1536 bytes
    .skip 64 * 24

    .align 16
idt:
    .skip 4096
irq_handlers:
    .skip 256 * 8

    .section .note.GNU-stack,"",@progbits
