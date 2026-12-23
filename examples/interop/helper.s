# Assembly side of the interop example (GNU as, AT&T syntax).
# System V AMD64: the first integer argument arrives in %rdi, the result
# returns in %rax. A portable bit-counting loop (no POPCNT requirement).
    .text
    .globl asm_popcount
    .type asm_popcount, @function
asm_popcount:
    xorl %eax, %eax
1:
    testq %rdi, %rdi
    je 2f
    movq %rdi, %rcx
    andl $1, %ecx
    addq %rcx, %rax
    shrq $1, %rdi
    jmp 1b
2:
    ret
    .size asm_popcount, .-asm_popcount
    .section .note.GNU-stack,"",@progbits
