/* Linker script for examples/baremetal (x86-64 bare metal kernel).
   1 MiB load address, explicit start/end symbols for every section so the
   stub and the kernel can find them. */
ENTRY(_start)

SECTIONS
{
    . = 0x00100000;
    __kernel_start = .;

    .text : {
        __text_start = .;
        KEEP(*(.multiboot))
        *(.text.boot)
        *(.text .text.*)
        __text_end = .;
    }

    .rodata : {
        __rodata_start = .;
        *(.rodata .rodata.*)
        __rodata_end = .;
    }

    .data : {
        __data_start = .;
        *(.data .data.*)
        __data_end = .;
    }

    __load_end = .;

    .bss : {
        __bss_start = .;
        *(.bss .bss.*)
        *(COMMON)
        __bss_end = .;
    }

    __kernel_end = .;

    /DISCARD/ : {
        *(.comment)
        *(.note*)
        *(.eh_frame*)
    }
}
