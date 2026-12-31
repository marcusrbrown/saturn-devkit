#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.11"
# dependencies = ["pyserial>=3.5"]
# ///
"""Read Sega Saturn memory through a USB DataLink. Contains no write or execute opcodes.

The Saturn must be on and showing the Action Replay menu.

    uv run --script tools/datalink_read.py 0x00000000 64
    uv run --script tools/datalink_read.py 0x06000000 65536 -o dumps/wram.bin
"""

import argparse
import sys
import time
from pathlib import Path

import serial
from serial.tools import list_ports

FTDI_FT232R = (0x0403, 0x6001)
BAUD = 375_000
MAX_DATA = 191
TO_SATURN, TO_HOST = 0x5A, 0xA5
READ_START, READ_CONT, READ_END = 0x01, 0x11, 0x21
SUCCESS = 0xFF
REPLY_TIMEOUT_S = 2.0


class LinkError(Exception):
    pass


def find_port() -> str:
    ports = [p.device for p in list_ports.comports() if (p.vid, p.pid) == FTDI_FT232R]
    if len(ports) != 1:
        raise LinkError(f"expected one FT232R serial port, found {ports or 'none'}; pass --port")
    return ports[0]


def read_packet(link: serial.Serial, opcode: int, address: int, count: int) -> bytes:
    body = bytes([7, opcode]) + address.to_bytes(4, "big") + bytes([count])
    link.write(bytes([TO_SATURN]) + body + bytes([sum(body) & 0xFF]))

    expected = count + 9
    reply = bytearray()
    deadline = time.monotonic() + REPLY_TIMEOUT_S
    while len(reply) < expected and time.monotonic() < deadline:
        reply += link.read(expected - len(reply))

    if len(reply) != expected:
        raise LinkError(f"{address:08x}: got {len(reply)} of {expected} bytes; is the Action Replay menu showing?")
    if sum(reply[1:-1]) & 0xFF != reply[-1]:
        raise LinkError(f"{address:08x}: bad checksum")
    if reply[0] != TO_HOST or reply[2] != SUCCESS or reply[3:7] != address.to_bytes(4, "big") or reply[7] != count:
        raise LinkError(f"{address:08x}: unexpected reply header {reply[:8].hex(' ')}")
    return bytes(reply[8:-1])


def read_memory(link: serial.Serial, address: int, count: int) -> bytes:
    # A read is always at least two packets: READ_START, then READ_END.
    data = bytearray(read_packet(link, READ_START, address, min(count // 2, MAX_DATA)))
    while len(data) < count:
        left = count - len(data)
        opcode = READ_END if left <= MAX_DATA else READ_CONT
        data += read_packet(link, opcode, address + len(data), min(left, MAX_DATA))
    return bytes(data)


def hexdump(address: int, data: bytes) -> None:
    for offset in range(0, len(data), 16):
        row = data[offset : offset + 16]
        text = "".join(chr(b) if 32 <= b < 127 else "." for b in row)
        print(f"{address + offset:08x}  {row.hex(' '):<47}  {text}")


def main() -> int:
    parser = argparse.ArgumentParser(description="Read Saturn memory over a USB DataLink.")
    parser.add_argument("address", type=lambda s: int(s, 0))
    parser.add_argument("count", type=lambda s: int(s, 0))
    parser.add_argument("-o", "--output", type=Path, help="write raw bytes here instead of a hex dump")
    parser.add_argument("--port")
    args = parser.parse_args()
    if args.count < 4 or not 0 <= args.address <= 0xFFFFFFFF - args.count:
        parser.error("count must be at least 4 and the range must fit in 32 bits")

    try:
        port = args.port or find_port()
        with serial.Serial(port, BAUD, stopbits=serial.STOPBITS_TWO, timeout=0.25, write_timeout=2) as link:
            link.reset_input_buffer()
            started = time.monotonic()
            data = read_memory(link, args.address, args.count)
            elapsed = time.monotonic() - started
    except (LinkError, serial.SerialException) as error:
        print(f"error: {error}", file=sys.stderr)
        return 1

    if args.output:
        args.output.parent.mkdir(parents=True, exist_ok=True)
        args.output.write_bytes(data)
    else:
        hexdump(args.address, data)
    print(f"{len(data)} bytes in {elapsed:.2f} s ({len(data) / elapsed / 1024:.1f} KiB/s)", file=sys.stderr)
    return 0


if __name__ == "__main__":
    sys.exit(main())
