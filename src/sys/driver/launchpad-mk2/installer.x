/* SPDX-License-Identifier: GPL-3.0-only */
/* Copyright (C) 2026 Anthony Hofmeister */
ENTRY(Reset)
MEMORY { FLASH : ORIGIN = 0x08003400, LENGTH = 2K }
SECTIONS
{
    .vectors ORIGIN(FLASH) : {
        LONG(0x20005000);
        LONG(Reset);
    } > FLASH
    .mk2_check 0x08003528 : { LONG(0); LONG(0); } > FLASH
    .boot_version 0x08003530 : {
        LONG(0x00000998);
        LONG(0x6E69614D);
        LONG(Reset);
        LONG(0x20005000);
        LONG(Reset);
    } > FLASH
    .text 0x08003544 : {
        KEEP(*(.text.Reset))
        *(.text .text.* .rodata .rodata.*)
    } > FLASH
    /DISCARD/ : { *(.ARM.exidx* .ARM.extab*) }
}
ASSERT(SIZEOF(.text) <= 0x6bc, "MK2 installer overlaps payload");
