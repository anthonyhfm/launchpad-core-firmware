MEMORY
{
    /* Leave the bootloader settings page at 0x0800FC00 untouched. */
    FLASH : ORIGIN = 0x08003400, LENGTH = 0xC800
    RAM   : ORIGIN = 0x20000000, LENGTH = 20K
}
