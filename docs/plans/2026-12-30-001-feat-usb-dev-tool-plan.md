---
title: "feat: Add a Rust USB development tool for the Saturn"
type: feat
status: completed
date: 2026-12-30
origin: docs/brainstorms/2026-12-30-usb-dev-tool-requirements.md
---

# feat: Add a Rust USB development tool for the Saturn

## Overview

One Rust package provides a library for the DataLink connection and a command-line tool named `saturn`. The tool finds the DataLink, reads and writes memory, runs programs, and runs a built-in test. Two small Saturn programs, written in SH-2 assembly, are committed ready to run. Controller input comes last.

## Problem Frame

The USB DataLink is the only working connection to this development console. Reading, writing, running and live answers have all been tried on the hardware, but only through throwaway scripts with hand-assembled code (see origin: `docs/brainstorms/2026-12-30-usb-dev-tool-requirements.md`).

The link has one sharp edge. An abandoned read cannot be detected safely, and the next command then jams the console until it is turned off and on. The protocol rules and test results are in `docs/datalink.md`.

## Requirements Trace

| Requirement | Units |
|---|---|
| R1. Find the DataLink, or accept a named port | U3 |
| R2. Check that the Saturn answers before a transfer | U2, U3 |
| R3. Read any address range the firmware allows, to the screen or a file | U1, U2, U3 |
| R4. Write a file to a chosen address | U2, U3 |
| R5. Refuse writes to the cartridge and save memory, everywhere | U1, U2 |
| R6. Load and start a program with one command | U2, U3 |
| R7. Test program: visible change, live USB answers, clean stop | U4 |
| R8. Test program needs no Saturn compiler; source and build steps included | U4, U5 |
| R9. Distinct, actionable failure messages | U1, U2, U3 |
| R10. Never wait forever | U2 |
| R11. A program can include a small monitor | U4 |
| R12. Show connected controllers and pressed buttons | U7 |
| R13. Same commands and limits for the menu and the monitor | U2, U4 |
| R14. Other programs can use the connection as a library | U2, U3 |

The table lists the units that build each requirement. U6 checks them on the console. The origin's flows map to U3 (load and run), U4 (prove the setup works) and U4 plus U7 (inspect a running program). Its acceptance examples AE1 to AE6 are named in the test scenarios below.

## Scope Boundaries

- No reflashing of the Action Replay, no CD emulation, no debugging of retail games.
- No breakpoints, single-stepping or GDB support.
- No graphical app.
- No support for the other DataLink revision, which runs at a different speed.
- Only macOS on Apple Silicon is tested or promised.
- The tool sends no writes to hardware registers, colour RAM or the cartridge's 4 MiB of expansion RAM in this version. Programs running on the Saturn can still use them.
- No built-in way to read the addresses that the firmware hides. That needs a small Saturn program, as described in `docs/datalink.md`.

### Deferred to Separate Tasks

- Testing "START WITH COMMS" with a retail game: a separate experiment.
- A monitor that carries its own copy of the USB handler, for other firmware versions or to recover from an abandoned read: future work.

## Context & Research

### Relevant Code and Patterns

- `tools/datalink_read.py`: working packet format, reply checks and per-reply deadline. The Rust tool replaces it.
- `docs/datalink.md`: packet table, Saturn-side protocol, hidden addresses and interruption results.
- The sibling project `sio-tools`: exit codes 0, 1 and 2, command-line tests that need no hardware, SHA-pinned GitHub Actions with read-only permissions, and a README that starts with what the reader can do.

### External References

- [`serialport` 4.10.1](https://github.com/serialport/serialport-rs/tree/v4.10.1): sets non-standard speeds on macOS through `IOSSIOSPEED`, reports the USB product name, and lists each device twice, as `/dev/cu.*` and `/dev/tty.*`.
- [Satlink-Linux](https://github.com/VGKintsugi/Satlink-Linux): sends the start of the program last, with the write-and-run packet.
- [Ubuntu 24.04 packages](https://packages.ubuntu.com/noble/allpackages): `binutils-sh-elf` 2.40+2, enough to assemble and link without GCC.
- Sega's manuals: the [VDP2 colour offset registers](https://infochunk.com/saturn/segahtml_en/hard/vdp2/hon/p13_10.htm) cannot be read back, and writing zero to the enable register turns the effect off. [VDP1](https://docs.exodusemulator.com/Archives/SSDDV1R1E/b/b01/hon/p019.htm) and [VDP2](https://infochunk.com/saturn/segahtml_en/hard/vdp2/hon/p01_20.htm) video RAM accept single-byte writes. Colour RAM does not. The [sound manual](https://infochunk.com/saturn/segahtml_en/hard/scsp/hon/p01_10.htm) forbids them for sound RAM. The [SMPC manual](https://infochunk.com/saturn/segahtml_en/hard/smpc/hon/p03_12.htm) covers controller reading.

## Prior-Art Survey

```json
{
  "schema_version": 2,
  "verdict": "build-new-within-scope",
  "scope": "saturn-devkit repository, plus a crates.io and GitHub keyword search on 2026-12-30 that found no DataLink library",
  "freshness": { "vcs_reference": "ece4a962176599d568d9e7f61ee37f7197659db1" },
  "budget": { "max_search_passes": 3, "max_candidate_inspections": 10, "exhausted": false },
  "candidates": [
    {
      "path_or_symbol": "tools/datalink_read.py",
      "description": "Owns find_port, read_packet, read_memory and hexdump, with READ_START, READ_CONT and READ_END. Contains no write or execute opcodes.",
      "disposition": "insufficient",
      "insufficiency_reason": "Read-only Python script with no write, run or write guard. The requirements call for a Rust library and command-line tool that replace it."
    }
  ],
  "excluded_scopes": [
    { "scope": "sio-tools", "reason": "Sibling project consulted for conventions; it contains no DataLink or Saturn code." },
    { "scope": "VGKintsugi/Satlink-Linux", "reason": "External C code, consulted for packet order only." },
    { "scope": "yaul-org/libyaul tools/ssload", "reason": "External C code, consulted for protocol behaviour only." }
  ]
}
```

## Key Technical Decisions

- **One package, library plus binary.** The binary uses only the library's public interface, which keeps R14 honest without a workspace.
- **`serialport` and `clap`.** `serialport` covers both the unusual speed and the USB product name. Its MPL-2.0 licence applies to its own files and is compatible with this MIT project. `serial2` would need separate USB lookup code. `nusb` would bypass the macOS driver that already works.
- **`ctrlc` for Ctrl-C.** The standard library has no signal handling, and an unhandled Ctrl-C can jam the link.
- **The connection owns all safety rules.** Address checks, read closing and recovery live in the library, so every caller gets them.
- **Writes use an allowlist.** A missed alias is then refused instead of allowed. The writable regions are:
  - low work RAM, `0x00200000`-`0x002FFFFF`
  - high work RAM, `0x06000000`-`0x060FFFFF`
  - sound RAM, `0x05A00000`-`0x05A7FFFF`
  - VDP1 video RAM, `0x05C00000`-`0x05C7FFFF`
  - VDP2 video RAM, `0x05E00000`-`0x05E7FFFF`
- **Colour RAM is left out.** The handler writes single bytes, and Sega's manual forbids them there. A program can load its own colours from work RAM.
- **Sound RAM is allowed.** Sega's manual forbids single-byte writes from the main CPU, but every pattern written on this console read back correctly.
- **Reads of hidden addresses are refused.** The firmware returns `FF5C` for them, which looks like real data. The error names the blocked range and points to the workaround in `docs/datalink.md`.
- **Every read is closed while the link still answers.** The box replies only to packets it accepted, so a complete reply shows where the read stands, even if its contents are corrupted. The table under High-Level Technical Design gives the rule for each case. When the state is unknown, the connection sends nothing more and tells the user to turn the console off and on.
- **Opening the connection clears leftovers.** It sends 200 zero bytes, discards any input, then writes one byte to the boot ROM, which changes nothing. The zero bytes clear a packet that an earlier run cut off, and do nothing on an idle link. They cannot close a read that a killed run left open. In that case the write jams the link, and the user has to turn the console off and on. The check is a write because the box holds a packet that is sent while the console is off. A held read packet would freeze the menu at the next power-on.
- **The start of a program goes last.** `run` writes everything after the first chunk, then sends the first chunk with write-and-run. A failure before that packet means the program did not start. A lost reply to that packet is reported as "may have started" and is never resent.
- **`run` does not check the program afterwards.** A program without the monitor does not answer, and polling it could leave a read open.
- **The monitor calls the Action Replay's handler.** It is a few instructions and already tested. It ties programs to firmware 2.01, so the monitor source says so.
- **The visible sign is a colour offset.** It tints the whole picture whatever the menu draws. The registers cannot be read back, so the test program sets them to zero when it stops.
- **Assembly with binutils only.** The programs are tens of instructions long. A C toolchain adds nothing yet.

## Open Questions

### Resolved During Planning

- Can the expansion RAM be written safely? Not established, so it stays outside the allowlist.
- Which memory is safe to load into? `0x06014000`-`0x060C0000` was empty at the menu. The two built-in programs load at `0x06014000`. `run` accepts any even address in work RAM and refuses other regions.
- Handler call or own copy? Handler call, for the reasons above.
- How often must a program poll? There is no deadline on the Saturn side: the box waits. Slow polling only slows the host, so the reply deadline is the limit. One call per frame is enough.
- What if a transfer stops halfway? See the interruption table in `docs/datalink.md`.
- Which regions accept the handler's single-byte writes? Low work RAM, sound RAM and both video RAMs passed random patterns and single-byte writes on the console while the menu was showing.
- Which compiler setup? `binutils-sh-elf` on Ubuntu, and the same GNU binutils built for `sh-elf` on a Mac.

### Deferred to Implementation

- Do macOS and Ubuntu binutils produce identical bytes? If not, the Ubuntu build is the reference.
- What does the operating system report when the cable is pulled during a transfer? The message depends on it.
- Does reading controllers conflict with the menu's own interrupt code? U7 starts by finding out.

## Output Structure

    Cargo.toml
    Cargo.lock
    src/
      lib.rs            public interface
      packet.rs         packet encoding and checks
      memory.rs         writable and hidden address ranges
      link.rs           connection: read, write, run, recovery
      port.rs           finding and opening the DataLink
      main.rs           command-line tool
    tests/
      support/mod.rs    simulated DataLink box and Saturn
      link.rs
      cli.rs
    saturn/
      monitor.inc       monitor for other programs to include
      test.s
      pads.s
      link.ld
      build.sh
      test.prg          committed build output
      pads.prg          committed build output
    .github/workflows/ci.yaml

## High-Level Technical Design

> *This illustrates the intended approach and is directional guidance for review, not implementation specification. The implementing agent should treat it as context, not code to reproduce.*

Read states inside the connection:

```mermaid
stateDiagram-v2
    [*] --> Idle: open, clear leftovers, boot ROM write succeeds
    Idle --> ReadOpen: first read packet sent, reply seen
    ReadOpen --> ReadOpen: middle packet, reply good
    ReadOpen --> Idle: closing packet, reply seen
    ReadOpen --> Closing: corrupted reply or Ctrl-C
    Closing --> Idle: closing packet, reply seen
    Idle --> Lost: no reply
    ReadOpen --> Lost: no reply
    Closing --> Lost: no reply
    Lost --> [*]: send nothing, ask for a power cycle
```

What the connection does after each reply:

| Last packet sent | Complete but corrupted reply | Error reply, partial reply or no reply |
|---|---|---|
| First or middle read packet | Read is open: send the closing packet, then report the error | State unknown: stop, ask for a power cycle |
| Closing read packet | Read is closed: report the error, link still usable | State unknown: stop, ask for a power cycle |
| Write | Report the error, link still usable | State unknown: stop, ask for a power cycle |
| Write and run | Report "may have started" | Report "may have started" |

Commands:

| Command | Purpose |
|---|---|
| `saturn find` | List matching DataLinks. Sends nothing. |
| `saturn read <address> <count> [-o file]` | Hex dump, or raw bytes to a file |
| `saturn write <address> <file>` | Write a file to memory |
| `saturn run <address> <file>` | Load a program and start it |
| `saturn test` | Prove that the whole setup works |
| `saturn pads` | Show controllers and buttons until Ctrl-C |

All commands accept `--port`. Exit codes are 0 for success, 1 for a failure and 2 for wrong usage.

## Implementation Units

Dependency order: U1, U2, U3, U4, then U5 and U6 in either order, then U7.

- [x] **U1. Packets and address rules**

**Goal:** Encode and check packets, and classify any address range. No I/O.

**Requirements:** R3, R5, R9

**Dependencies:** None

**Files:**
- Create: `Cargo.toml`, `Cargo.lock`, `src/lib.rs`, `src/packet.rs`, `src/memory.rs`
- Test: unit tests inside `src/packet.rs` and `src/memory.rs`

**Approach:**
- Represent the opcodes as an enumeration, so an invalid packet cannot be built.
- Do range arithmetic in 64 bits. The last valid byte is `0xFFFFFFFF`.
- Treat the cached and uncached views of an address (`0x0xxxxxxx` and `0x2xxxxxxx`) as the same region when checking writes. Refuse writes through any other view.

**Execution note:** Test-first. The recorded packets below are the fixtures.

**Patterns to follow:** The packet table in `docs/datalink.md`; `read_packet` in `tools/datalink_read.py`.

**Test scenarios:**
- Happy path: a read of 8 bytes at address 0 encodes to `5a 07 01 00 00 00 00 08 10`.
- Happy path: the recorded reply `a5 0f ff 00 00 00 00 08 20 00 02 00 06 00 20 00 5e` decodes to its 8 data bytes.
- Happy path: the recorded write reply `a5 07 ff 00 00 00 00 00 06` is accepted.
- Error path: one flipped bit in the sum, a wrong direction byte, opcode `00`, a wrong address and a wrong count each give a distinct error.
- Edge case: 191 data bytes are accepted and 192 are refused.
- Edge case: a range that ends exactly at `0xFFFFFFFF` is valid, and one byte longer is refused.
- Edge case: a write from `0x060FFFFF` of 1 byte is allowed, and of 2 bytes is refused.
- Edge case: writes to `0x02000000`, `0x22000000`, `0x00180000`, `0x20180000`, `0x02400000`, `0x05A80000`, `0x05F00000` and `0x06100000` are all refused.
- Edge case (AE3): a write that starts in work RAM and ends outside it is refused as a whole.
- Edge case: reads that touch `0x02000000`-`0x03FFFFFF` or `0x20000000`-`0x23FFFFFF` at either end are refused, and the error names the range.

**Verification:** Every writable region in this plan and every hidden range in `docs/datalink.md` has a passing test.

- [x] **U2. Connection with recovery**

**Goal:** Read, write and run over a byte stream, and never leave a read open while the link still answers.

**Requirements:** R2, R3, R4, R5, R6, R9, R10, R13, R14

**Dependencies:** U1

**Files:**
- Create: `src/link.rs`, `tests/support/mod.rs`
- Modify: `src/lib.rs`
- Test: `tests/link.rs`

**Approach:**
- Work over standard read and write traits, so tests replace the serial port. The stream must return within a short time even when nothing arrives. State that as part of the public interface. The serial port meets it with a timeout of about 250 ms, which covers writes too.
- Give each packet one overall deadline of about 2 seconds, from sending to complete reply. A stream of partial data must not extend it.
- Allow one packet in flight at a time, because write replies do not name an address.
- Take a cancel check from the caller. Look at it between packets only.
- Start every read with a first packet and end it with a closing packet, with middle packets between them when needed. Read 1 byte by reading the same address in both packets.
- The simulated Saturn copies the measured behaviour: it ignores packets with a bad sum, waits on a cut-off packet, and jams for good when a read is opened twice or closed when none is open.

**Execution note:** Build the simulated Saturn first. A jam in it must fail the test.

**Test scenarios:**
- Happy path: reads of 1, 2, 3, 191, 192, 382, 383 and 1000 bytes return the right data and end with the read closed.
- Happy path: a 1000-byte write lands exactly, with nothing outside the range changed.
- Happy path: running a 500-byte program sends the tail first and the run packet last. A 100-byte program sends only the run packet.
- Edge case: opening after a cut-off packet clears it, for a cut at 1, 5 and 72 bytes.
- Edge case: replies that arrive one byte at a time are assembled correctly.
- Error path: a corrupted reply to a first or middle packet closes the read, then reports the address.
- Error path: a corrupted reply to a closing packet sends nothing more, and the next read works.
- Error path: an error reply and a partial reply both end the connection without another packet.
- Error path: cancelling a long read closes it and leaves the link usable.
- Error path (AE4): a write failure during loading sends no run packet and reports that the program did not start.
- Error path: a lost reply to the run packet is reported as "may have started", and nothing is resent.
- Error path (AE2): a silent Saturn gives an error within the deadline, and later calls on that connection fail without sending anything.
- Error path: a refused write sends no bytes at all, for direct writes and for program loads.
- Error path: an odd program address, an empty program and a program address in video RAM are refused before sending.
- Integration: a random mix of 1000 reads, writes, cancels and corrupted replies never jams the simulated Saturn.

**Verification:** All tests pass without hardware. No test path leaves a read open except when replies stop.

- [x] **U3. Command-line tool**

**Goal:** Provide `find`, `read`, `write` and `run`.

**Requirements:** R1, R2, R3, R4, R6, R9, R14

**Dependencies:** U2

**Files:**
- Create: `src/port.rs`, `src/main.rs`
- Modify: `src/lib.rs`, `Cargo.toml`
- Test: `tests/cli.rs`, unit tests inside `src/port.rs`

**Approach:**
- Match the USB product name `MM232R USB MODULE` on `/dev/cu.*` ports only. A port without a product name does not match.
- Open at 375000 baud, 8 data bits, no parity, 2 stop bits, no flow control, for exclusive use.
- Accept addresses and counts in hexadecimal with `0x`, or in decimal.
- Check arguments, files and address ranges before opening the port.
- Write a read's output file only after the whole read succeeds.
- Turn Ctrl-C into the connection's cancel check. The tool stops after the current packet and closes any open read.
- Send data to standard output, and progress and errors to standard error.

**Test scenarios:**
- Happy path: one matching device listed as both `cu` and `tty` gives one match.
- Error path (AE1): no matching device gives "no DataLink was found" and exit code 1.
- Error path (AE6): two matching devices list both ports, send nothing and give exit code 1.
- Error path: a generic FTDI device with another product name does not match.
- Error path: a refused write address gives its message and exit code 1, even with no DataLink connected.
- Error path: a missing input file, a bad address and a count of zero each give a clear message.
- Error path (AE2): the silent-console message names the port, says to check for the Action Replay menu, and says to turn the console off and on if the menu is frozen.
- Integration: the binary compiles against the library's public interface only.

**Verification:** Each failure in R9 has its own message, and `saturn --help` describes every command.

- [x] **U4. Monitor, test program and `saturn test`**

**Goal:** Prove the whole path on the console with one command, and give other programs a monitor to include.

**Requirements:** R7, R8, R11, R13

**Dependencies:** U2, U3

**Files:**
- Create: `saturn/monitor.inc`, `saturn/test.s`, `saturn/link.ld`, `saturn/build.sh`, `saturn/test.prg`
- Modify: `src/main.rs`
- Test: `tests/link.rs`, `tests/cli.rs`

**Approach:**
- The monitor checks the input register for `I`, sets `r1` to 1 and calls the handler. Its comments state how to include it, that one call per frame is enough, and that it needs firmware 2.01.
- The test program keeps a small status block at a fixed address: a signature, a loop counter, a stop flag and an exit marker.
- The program ends by itself if the host goes away. Set the loop limit to last about a minute. The host's checks take a few seconds.
- `saturn test` loads the program, checks the signature, sees the counter rise, sets the stop flag, then checks the exit marker and that the counter has stopped. It prints what to look for on the television.
- On failure, the command names the step. It sets the stop flag only if the link still answers.
- The program file is built into the binary.

**Technical design:** *(directional guidance)* set the colour offset, then loop: raise the counter, change the red level, call the monitor, leave when the stop flag is set or the loop limit is reached. Then clear the colour offset, write the exit marker and return.

**Test scenarios:**
- Happy path (AE5): against a simulated Saturn that plays the program's part, every step passes and the exit code is 0.
- Error path: a wrong signature, a counter that does not move, and a missing exit marker each name their step.
- Edge case: a second run clears the status block first, so old values cannot pass.
- Integration: on the console, the picture changes colour, the menu returns to normal, and `saturn read` works afterwards.

**Verification:** `saturn test` passes on the console twice in a row without a reset.

- [x] **U5. Continuous integration**

**Goal:** Run the hardware-free checks on every change, and prove that the committed programs match their source.

**Requirements:** R8

**Dependencies:** U3, U4

**Files:**
- Create: `.github/workflows/ci.yaml`

**Approach:**
- On macOS: formatting, lints and tests.
- On Ubuntu 24.04: install the pinned `binutils-sh-elf` version, run `saturn/build.sh`, and compare the output with the committed files.
- Pin actions by commit and keep permissions read-only, as in `sio-tools`.

**Test scenarios:** Test expectation: none -- configuration only. Its own check is below.

**Verification:** Both jobs pass. Changing one byte of a committed program makes the Ubuntu job fail.

- [x] **U6. Hardware check, documentation and removal of the Python reader**

**Goal:** Confirm the tool on the real console, then make it the documented way in.

**Requirements:** R3, R4, R6, R8, R9

**Dependencies:** U3, U4

**Files:**
- Create: `docs/hardware-check.md`
- Modify: `README.md`, `docs/datalink.md`
- Delete: `tools/datalink_read.py`

**Approach:**
- Write a short checklist that anyone with this DataLink can follow.
- Include: boot ROM hash, a 16 KiB write and read-back, one write to each allowed memory region, `saturn test` twice, Ctrl-C during a long read followed by another read, and a command with the console off.
- Run it, record the results and the measured speed, then delete the Python reader.

**Test scenarios:**
- Integration: a 512 KiB boot ROM read has SHA-1 `3bb41feb82838ab9a35601ac666de5aacfd17a58`.
- Integration: after Ctrl-C during that read, the next read works without a power cycle.
- Integration: a written pattern reads back correctly from each allowed region.
- Error path: with the console off, the tool stops within a few seconds with the right message.

**Verification:** Every checklist item has a recorded result, and the README leads a new user to a passing `saturn test`.

- [x] **U7. Controllers**

**Goal:** Show connected controllers and pressed buttons while a program runs.

**Requirements:** R12

**Dependencies:** U4, U6

**Files:**
- Create: `saturn/pads.s`, `saturn/pads.prg`
- Modify: `src/main.rs`, `saturn/build.sh`, `docs/hardware-check.md`, `README.md`
- Test: `tests/cli.rs`, unit tests for the decoder in `src/main.rs`

**Approach:**
- `saturn/pads.s` asks the system controller chip (SMPC) for controller data once per frame, with its `INTBACK` command. It copies the raw reply to its status block and calls the monitor.
- The Mac decodes the raw reply, so adding a controller type needs no new Saturn code.
- The program must be the only user of the SMPC. Start by checking how the menu's interrupt code uses it. The likely approach is to wait until the SMPC is idle, hold interrupts off for the whole run, and restore them on exit.
- Issue the command at least 300 µs after vertical blank starts, as Sega's manual requires. Continue the command when the reply says more data remains.
- Button bits are 0 when pressed.
- Decode the standard digital pad. Show any other device by its raw type code.
- `saturn pads` prints a line when something changes. Ctrl-C stops the program and returns to the menu.

**Test scenarios:**
- Happy path: a reply of `f0` for a port shows no controller.
- Happy path: `f1 02` followed by two button bytes shows a digital pad, with several held buttons decoded correctly.
- Edge case: an unknown controller type prints its type code and is not treated as an error.
- Edge case: an incomplete reply is shown as "no data", not as buttons.
- Integration: on the console, pressing and releasing each button on a pad appears on the Mac, and the menu accepts input after Ctrl-C.

**Verification:** Every button on a standard pad shows up correctly in both ports.

## System-Wide Impact

- **Console state:** loading into low work RAM can overwrite the Action Replay menu. The console then needs a power cycle, and nothing permanent is lost.
- **Error propagation:** the library returns typed errors, and only the binary turns them into text and exit codes.
- **Unchanged:** the tool never writes to the cartridge. The dumps folder stays out of version control.

## Risks & Dependencies

| Risk | Mitigation |
|---|---|
| The tool is killed, or the cable is pulled, during a read | Cannot be prevented. The next command stops within the deadline and explains the power cycle. |
| A loaded program writes to the cartridge itself | Accepted. The guard covers what the tool sends, as the requirements state. |
| A command is used while a program without the monitor is running | The read may stay open and jam the link. `run` and the README warn about it. |
| The simulated Saturn differs from the real one | It copies measured behaviour only, and U6 repeats the important cases on the console. |

Hazards considered and declined:

- Stale instructions after reloading at the same address: Declined — not established at the current pin. 30 of 30 reloads ran the new code.
- A data byte equal to `I` stalling a running program: Declined — not established at the current pin. Writes ending in that byte did not slow the test loop.
- Several users or programs sharing one port: Declined — covered by exclusive open.

## Sources & References

- **Origin document:** [requirements](../brainstorms/2026-12-30-usb-dev-tool-requirements.md)
- [DataLink notes](../datalink.md), [hardware notes](../hardware.md), [existing tools](../landscape.md)
- [libyaul `ssload`](https://github.com/yaul-org/libyaul/blob/master/tools/ssload/datalink.c)
