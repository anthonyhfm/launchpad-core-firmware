/* SPDX-License-Identifier: GPL-3.0-only */
/* Copyright (C) 2026 Anthony Hofmeister */

/* Claim movable input sections before cortex-m-rt's catch-all patterns.
   Reset, exception trampolines, vectors and the pre-init check must stay
   available even if the upper image is missing. */
SECTIONS
{
    CLASS(startup) { *(.text.__pre_init .mk2_start .mk2_start.*) }
    /* Cortex-M exception and device interrupt entry points use unmangled
       names beginning with a capital letter. Keep vector targets local. */
    CLASS(handlers) { *(.text.[A-Z]* .text.main) }
    CLASS(prefer_upper) {
        /* Keep the sequencer together, leaving room for growth in both images. */
        *(.text.*storage* .text.*settings* .text.*instrument_grid* .text.*sequencer*)
        *(.rodata .rodata.*)
    }
    CLASS(prefer_lower) { *(.text .text.*) }
}

INCLUDE link.x

MEMORY
{
    UPPER : ORIGIN = 0x08010000, LENGTH = 48K
    COREFS : ORIGIN = 0x0801C000, LENGTH = 16K
}
SECTIONS
{
    .mk2_check 0x08003528 : { LONG(0); LONG(0); } > FLASH
}
INSERT BEFORE .boot_version;

/* LLD moves whole input sections to the next reference to their class
   when a region fills. Explicit .upper sections never move. */
SECTIONS
{
    .startup : ALIGN(4) { CLASS(startup) } > FLASH
    .lower : ALIGN(4) {
        CLASS(handlers)
        CLASS(prefer_lower)
    } > FLASH
    .upper ORIGIN(UPPER) : {
        *(.upper .upper.*)
        CLASS(prefer_upper)
        CLASS(prefer_lower)
        . = ALIGN(4);
    } > UPPER
    .lower_tail : ALIGN(4) {
        CLASS(prefer_upper)
        . = ALIGN(4);
    } > FLASH
}
/* The check must never fetch code or constants from the image it is checking. */
NOCROSSREFS_TO(.upper .startup .vector_table .text)
ASSERT(__pre_init >= ADDR(.startup) && __pre_init < ADDR(.startup) + SIZEOF(.startup), "MK2 pre-init must be pinned");
ASSERT(ORIGIN(FLASH) + LENGTH(FLASH) == 0x0800FC00, "MK2 settings overlap");
ASSERT(ORIGIN(UPPER) + LENGTH(UPPER) == ORIGIN(COREFS), "MK2 coreFS overlap");
ASSERT(ORIGIN(COREFS) == 0x0801C000 && LENGTH(COREFS) == 16K, "MK2 coreFS layout");
