# The hardware

## Identification

The console is very likely a Cross Products **MS100 Modified Saturn**. The [May 1995 Cross Products price list](https://segaretro.org/images/3/3c/Cross_Products_UK_Price_List_-_May_1995.pdf) describes that product as a "Production Saturn fitted with shielded NMI cables and CD switch" and lists it at £500 ([$800 for export](https://segaretro.org/images/e/e6/Cross_Products_Export_Price_List_-_May_1995.pdf)).

| Seen on the unit | Matches |
|---|---|
| Retail US label, model MK-80000, made in Japan, low serial number | "Production Saturn" |
| Side panel "Cross Products, Saturn CD Switch, © 1995" with VCD port, VCD/CD toggle and RESET button | "CD switch"; the same panel is drawn in the [Mirage manual](https://segaretro.org/images/a/a1/MIRAGE_Universal_CD_Emulator_Manual.pdf), pages 14 and 15 |
| Round cable leaving the front of the case, ending in a 2×5 socket | "Shielded NMI cables" |

The kit was designed to work with two other boxes:

- **CartDev**: cartridge-slot debugger, connected to a PC by SCSI.
- **Mirage**: CD emulator with its own hard disk, connected to a PC by SCSI.

## VCD port

This is **not a SCSI port**, although the connector looks like one. Do not attach a SCSI device to it.

- The Mirage manual (page 14) connects this port to the Mirage's "CD INTERFACE". SCSI is a separate connector on the Mirage, used for the PC and disks.
- VCD means "virtual CD" here. It is unrelated to the Video CD card slot on the back of the console.
- The manual (page 42 of its text, PDF page 56) says a modified production Saturn must first boot a "Saturn Key Disc" with the switch set to CD, then change to VCD.
- No published pinout or voltage was found.
- It probably carries the same signals as the ribbon between the CD drive and the main board, with the toggle choosing between the two. That is a deduction and needs tracing inside the case.

## 10-pin cable

This is very likely a CartDev control cable, not a serial port. Sega's [CartDev Rev. B installation guide](https://segaretro.org/images/a/ab/Saturn_CartDev_Rev.B_Hardware_Instalation_Guide.pdf) connects the "Saturn NMI cable" to the CartDev's "Saturn Control Interface".

- One [CartDev owner](https://obscuregamers.com/threads/adding-nmi-cable-to-retail-saturn-for-cart-dev.3972) describes the cable as a 10-pin IDC connector wired to header CN12, "next to the controller boards". This cable leaves the case at that spot. The published mapping sends header pins 1 to 8 to cable pins 2, 4, 5, 7, 8, 6, 1, 10.
- A reverse-engineered [VA0.5 schematic](https://consolemods.org/wiki/images/1/1b/Sega_saturn_va0.5_schematics.pdf) shows a debug header with reset and NMI for both SH-2s, CD subsystem reset, and 68000 reset and halt.
- Neither source has been checked against this unit. The two name the header differently, so do not combine them without tracing the board.

If the signals are confirmed, a microcontroller could use this cable to reset or interrupt the console from the host.

## Action Replay 4M Plus

- Firmware: "ACTION REPLAY (PLUS) Version 2.01".
- DB25 port on top, used by the [DataLink](datalink.md).
- Reads of the cartridge area through the DataLink return `FF5C`, because the firmware [hides its own ROM](datalink.md#addresses-the-read-command-hides). `5C` is the ID of a 4 MiB RAM cartridge.
- The ROM at `0x02000000` is 256 KiB and repeats every 256 KiB. A program running on the Saturn copied it twice with identical results (SHA-1 `db5e4db9efffb22be09f12ddeee24f82c3ac1a96`). It holds the firmware, the cheat code list and saved games, so another cartridge will differ.
- The flash chips have not been identified, and there is no tested way to recover from a failed flash. Do not reflash the cartridge until there is.
