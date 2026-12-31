# USB DataLink

The "USB DATALINK for Sega Saturn V1.0" box, made by Gaming Enterprises, connects a computer to the DB25 port on an Action Replay cartridge.

**Tested** means it was run on this unit. **Source** means it was read in other people's code or documents and has not been run here.

## Host side

- Tested: the box contains an FTDI MM232R module (FT232R, USB ID `0403:6001`).
- Tested: macOS 15 attaches its built-in `AppleUSBFTDI` driver and creates `/dev/cu.usbserial-*`. No driver has to be written or installed.
- Tested: 375000 baud, 8 data bits, no parity, 2 stop bits.
- Tested: reads work with the console at the menu of Action Replay (Plus) firmware 2.01. Another owner [reported that 2.01 did not work](https://segaxtreme.net/threads/old-pro-action-replay-cart-with-usb-datalink.25052/) with a different cartridge.
- Not known: whether the link responds while a retail game is running.

## Packets

Taken from [Satlink-Linux](https://github.com/VGKintsugi/Satlink-Linux) (MIT), which follows the vendor's protocol specification V1.1. The vendor site returned HTTP 403 on 2026-12-30, so the specification itself has not been read. libyaul's old [`ssload`](https://github.com/yaul-org/libyaul/blob/master/tools/ssload/datalink.c) uses the same opcodes. It also lists a second DataLink revision that runs at 288000 baud with smaller packets.

| Offset | Size | Field |
|---|---|---|
| 0 | 1 | Direction: `5A` to the Saturn, `A5` to the host |
| 1 | 1 | Length, not counting the direction and checksum bytes |
| 2 | 1 | Opcode |
| 3 | 4 | Address, big-endian |
| 7 | 1 | Data count, 191 at most |
| 8 | n | Data, when present |
| 8+n | 1 | Sum of every byte after the direction byte, modulo 256 |

| Opcode | Meaning | Status |
|---|---|---|
| `01` | First packet of a read | Tested |
| `11` | Middle packet of a read | Tested |
| `21` | Last packet of a read | Tested |
| `09` | Write | Source |
| `19` | Write, then jump to the address | Source |
| `FF` | Reply: success | Tested |
| `00` | Reply: error | Source |

A read uses at least two packets, `01` then `21`.

## Measurements (2026-12-30)

| Test | Result |
|---|---|
| 512 KiB boot ROM read | 40.79 s, 12.6 KiB/s, no checksum errors |
| Boot ROM identity | CRC32 `f90f0089`, SHA-1 `3bb41feb82838ab9a35601ac666de5aacfd17a58`. Matches "Overseas v1.00a (941115)" in [MAME](https://github.com/mamedev/mame/blob/master/src/mame/sega/sat_console.cpp) |
| Round trip, 2-byte payload | 1.43 ms |
| Round trip, 191-byte payload | 14.77 ms, of which 6.13 ms is serial wire time |
| Cartridge ID read at `0x24FFFFF0` | `FF5C` repeated |

Each extra byte costs about 71 µs, against 29 µs on the serial wire. The limit is therefore in the DataLink box or the Action Replay handshake, not in USB or macOS. Asking macOS for a lower receive latency made no difference.

At this speed, 1 MiB takes about 81 seconds and a 650 MiB disc about 15 hours. A single-speed CD delivers 150 KiB/s, so the link is about 12 times too slow to stream a disc.

Write speed has not been measured.
