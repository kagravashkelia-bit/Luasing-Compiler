; Assembly side of the Windows interop example (NASM, win64).
; Microsoft x64: the first integer argument arrives in RCX, the result
; returns in RAX.
bits 64
default rel

section .text
global asm_popcount
asm_popcount:
    popcnt rax, rcx
    ret
