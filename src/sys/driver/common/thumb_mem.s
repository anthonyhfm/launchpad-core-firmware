@ SPDX-License-Identifier: GPL-3.0-only
@ Copyright (C) 2026 Anthony Hofmeister

@ Small RGB targets would otherwise link multiple copies of the
@ compiler's memory loops. Share the aligned and unaligned Arm EABI
@ entry points. All are void and use only r0-r3 and the condition flags.
@ All lengths are in bytes, including for the aligned entry points.
@
@ __aeabi_memcpy(dest, src, count). The 4/8 variants guarantee alignment
@ of both pointers. Never read a word beyond the supplied source.
.syntax unified
.thumb
.section .text.__aeabi_memcpy, "ax", %progbits
.p2align 1
.global __aeabi_memcpy
.global __aeabi_memcpy4
.global __aeabi_memcpy8
.thumb_func
__aeabi_memcpy:
    orr r3, r0, r1
    tst r3, #3
    bne 2f
.thumb_func
__aeabi_memcpy4:
.thumb_func
__aeabi_memcpy8:
1:
    cmp r2, #4
    blo 2f
    ldr r3, [r1], #4
    str r3, [r0], #4
    subs r2, #4
    b 1b
2:
    cbz r2, 4f
3:
    ldrb r3, [r1], #1
    strb r3, [r0], #1
    subs r2, #1
    bne 3b
4:
    bx lr

@ __aeabi_memclr(dest, count) and __aeabi_memset(dest, count, byte).
@ The Arm EABI takes the length in r1 and the fill byte in r2.
.section .text.__aeabi_memset, "ax", %progbits
.p2align 1
.global __aeabi_memclr
.global __aeabi_memclr4
.global __aeabi_memclr8
.global __aeabi_memset
.global __aeabi_memset4
.global __aeabi_memset8
.thumb_func
__aeabi_memclr:
.thumb_func
__aeabi_memclr4:
.thumb_func
__aeabi_memclr8:
    movs r2, #0
.thumb_func
__aeabi_memset:
.thumb_func
__aeabi_memset4:
.thumb_func
__aeabi_memset8:
    tst r0, #3
    bne 2f
    uxtb r2, r2
    orr r2, r2, r2, lsl #8
    orr r2, r2, r2, lsl #16
1:
    cmp r1, #4
    blo 2f
    str r2, [r0], #4
    subs r1, #4
    b 1b
2:
    cbz r1, 4f
3:
    strb r2, [r0], #1
    subs r1, #1
    bne 3b
4:
    bx lr

@ Forward copies are safe when dest <= src, including overlapping ranges.
@ For higher destinations copy from the end without alignment assumptions.
.section .text.__aeabi_memmove, "ax", %progbits
.p2align 1
.global __aeabi_memmove
.global __aeabi_memmove4
.global __aeabi_memmove8
.thumb_func
__aeabi_memmove:
.thumb_func
__aeabi_memmove4:
.thumb_func
__aeabi_memmove8:
    cmp r0, r1
    bls.w __aeabi_memcpy
    cbz r2, 2f
1:
    subs r2, #1
    ldrb r3, [r1, r2]
    strb r3, [r0, r2]
    bne 1b
2:
    bx lr
