# USB DataLink

The "USB DATALINK for Sega Saturn V1.0" box, made by Gaming Enterprises, connects a computer to the DB25 port on an Action Replay cartridge.

**Tested** means it was run on this unit. **Source** means it was read in other people's code or documents and has not been run here.

## Host side

- Tested: the box contains an FTDI MM232R module (FT232R, USB ID `0403:6001`). Many other devices share that ID. The USB product name, `MM232R USB MODULE`, is narrower but not unique to the DataLink.
- Tested: macOS 15 attaches its built-in `AppleUSBFTDI` driver and creates `/dev/cu.usbserial-*`. No driver has to be written or installed.
- Tested: 375000 baud, 8 data bits, no parity, 2 stop bits.
- Tested: reads work with the console at the menu of Action Replay (Plus) firmware 2.01. Another owner [reported that 2.01 did not work](https://segaxtreme.net/threads/old-pro-action-replay-cart-with-usb-datalink.25052/) with a different cartridge.
- Not known: whether the link responds while a retail game is running. The Action Replay menu has a "START WITH COMMS" option, which has not been tried.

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
| `09` | Write | Tested |
| `19` | Write, then call the address as a subroutine | Tested |
| `FF` | Reply: success | Tested |
| `00` | Reply: error | Source |

A read uses at least two packets, `01` then `21`. The reply to a write has a zero address and a zero count.

## Saturn side

Tested on 2026-12-30 by reading the console's RAM at the menu, disassembling it, and running small programs.

The DataLink box handles the packets above. The Saturn never sees `5A` or `A5`. It exchanges single bytes with the box through three cartridge registers:

| Address | Use |
|---|---|
| `0x22100001` | Bit 0 is 1 when a byte is ready |
| `0x22180001` | Byte from the box |
| `0x22080001` | Byte to the box |

Each exchange waits for the ready bit, reads one byte, then writes one byte.

The menu checks the input register on every pass. When it holds `I` (`49`), the menu calls the handler in cartridge ROM at `0x0200CA94`. The handler sends `D` and `O`, expects `I` and `N`, then reads a command byte. Command 1 reads memory. Command 9 writes memory, and calls the start address if the next flag byte is 1.

### Running programs

- A program that returns with `rts` goes back to the menu, and the link keeps working. No reset is needed.
- A running program can answer the link itself. When `0x22180001` holds `I`, set `r1` to 1 and call `0x0200CA94`. The handler saves and restores every register.
- A test program that did this in a loop answered 2,391 small reads in 10 seconds. It also accepted writes and stopped when the host set a flag in its memory.
- No way has been found for a program to send bytes that the host did not ask for. The host has to poll.

### Interrupted transfers

The box collects a whole packet and checks its sum before it passes anything to the Saturn. It ignores a packet with a wrong sum and sends no reply. Tested results:

| Interruption | Result | Fix |
|---|---|---|
| Any packet cut off partway | The box waits for the rest | Send 200 zero bytes. The box drops the packet and memory is unchanged, unless the zeros happen to give the right sum (about 1 time in 256). |
| Read stopped after `01`, before `21` | Works again once `21` is sent, even after the port is reopened | Send `21` |
| New `01` while a read is open | Link jams and the menu freezes | Power cycle |
| `21` when no read is open | Link jams, but the menu still accepts controller input | Power cycle |

Sending 200 zero bytes to an idle link does no harm. In the one jam where Reset was tried, it brought back a frozen menu, and only turning the console off and on cleared it.

The box also holds a packet that is sent while the Saturn is off, and the Saturn carries it out when it is turned on. If that packet is `01`, the menu freezes at power-on, because nobody closes the read. A `09` packet does no harm.

To check that the Saturn answers, write one byte to the boot ROM through its uncached view, `0x20000000`. That takes a single packet, opens no read and changes nothing. A write to `0x00000000` can change the copy in the CPU's cache, and later reads then return the wrong byte.

The host cannot safely ask whether a read is open, because the wrong guess jams the link. A program must close every read that it starts.

The reply to `19` arrives as soon as the program starts, not when it returns.

### Memory that accepts writes

The handler writes one byte at a time. On this console, random patterns and single bytes read back correctly from low work RAM, sound RAM, VDP1 video RAM and VDP2 video RAM. Sega's [sound manual](https://infochunk.com/saturn/segahtml_en/hard/scsp/hon/p01_10.htm) forbids single-byte access to sound RAM from the main CPU, so other consoles may differ. Colour RAM does not accept single-byte writes, according to [Sega's VDP2 manual](https://infochunk.com/saturn/segahtml_en/hard/vdp2/hon/p01_20.htm). That was not tested.

Use one view of an address for both writing and reading. A write through the uncached view (`0x2xxxxxxx`) does not update the CPU's cache, so a read through the cached view can return the old bytes.

### Addresses the read command hides

The handler replaces some addresses with `0x24000000`, which reads as `FF5C`. This is a check in the firmware, not a hardware limit.

- `0x02000000`-`0x03FFFFFF`: cartridge ROM and link registers.
- `0x20000000`-`0x23FFFFFF`: the uncached view of the boot ROM, low work RAM, I/O registers and cartridge ROM.

Code running on the Saturn can read these addresses. Copy the data to work RAM, then read it from there.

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

Writing runs at almost the same speed: 16 KiB took 1.31 s, 12.2 KiB/s, and read back without errors.
