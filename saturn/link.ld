/* Programs load at 0x06014000, and execution starts at the first byte. */

OUTPUT_ARCH(sh)
ENTRY(start)

SECTIONS
{
    . = 0x06014000;
    .text : {
        *(.text .text.*)
        *(.rodata .rodata.* .data .data.* .bss .bss.* COMMON)
    }
}

ASSERT(start == 0x06014000, "start must be the first byte of the program")
