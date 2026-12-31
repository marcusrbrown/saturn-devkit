---
date: 2026-12-30
topic: usb-dev-tool
---

# USB development tool

## Summary

A Rust command-line tool that finds the USB DataLink, reads and writes Saturn memory, and loads and runs programs. It ships with a small test program that proves the program ran. Programs can keep answering the tool while they run, so memory can be inspected live. A second stage adds controllers.

---

## Problem Frame

The console is a 1995 development unit, but the boxes it was built to work with are missing. The USB DataLink is the only working connection to it. Its original software was Windows-only, and the vendor's site refuses requests.

Reading, writing and running small programs from macOS all work, as recorded in [the DataLink notes](../datalink.md). They work only through throwaway scripts with hand-assembled code. Trying a real program on the console still means burning a disc, and the drive's condition is unknown.

The other planned projects need the same connection. Without a shared base, each one would write its own.

---

## Key Flows

- F1. Load and run
  - **Trigger:** The developer has a built Saturn program and the console is at the Action Replay menu.
  - **Steps:** The tool finds the DataLink, checks that the console answers, sends the program, confirms every packet was accepted, then starts it.
  - **Outcome:** The program is running on the console.
  - **Failure path:** If any packet fails, the tool does not start the program. It reports the address that failed.
  - **Covered by:** R1, R2, R5, R6, R9
- F2. Prove the setup works
  - **Trigger:** The developer has just connected the hardware, or suspects a fault.
  - **Steps:** One command loads the test program. The program changes the screen and answers over USB while it runs. The tool checks the answer, then tells the program to stop.
  - **Outcome:** The tool reports a pass or names the step that failed. The console is back at the Action Replay menu.
  - **Covered by:** R7, R8, R9
- F3. Inspect a running program
  - **Trigger:** A program that includes the monitor is running.
  - **Steps:** The developer asks for a memory range. The monitor answers without the program being restarted. The second stage adds controller state.
  - **Outcome:** The developer sees live values.
  - **Covered by:** R11, R12, R13

---

## Requirements

**Connection**
- R1. The tool finds the DataLink without being told which serial port to use. The developer can name a port instead.
- R2. The tool checks that the Saturn answers before it starts a transfer.

**Memory**
- R3. The developer can read any address range that the firmware allows, to the screen or to a file. The tool refuses a range that the firmware hides, and says so.
- R4. The developer can write a file to a chosen address.
- R5. The connection refuses to write to the cartridge area or to the console's internal save memory. This covers direct writes, program loads and other programs that use the connection. This version has no override.

**Programs**
- R6. The developer can load a program at a chosen address and start it with one command.
- R7. The test program shows a visible change on the television, answers over USB while it runs, and returns to the menu when told to stop.
- R8. The test program runs without the developer installing a Saturn compiler. Its source and build steps are in the repository.

**Failures**
- R9. Each failure states what went wrong and what to check. Missing DataLink, silent console, corrupted reply and refused write are distinct messages.
- R10. The tool never waits forever for a reply.

**Live inspection**
- R11. A program can include a small monitor that answers memory reads and writes while the program runs. The test program uses it.
- R12. The developer can see which controllers are connected and which buttons are pressed. This is the second stage.
- R13. Memory commands and the write limits in R5 work the same way whether the menu or a monitor is answering.

**Reuse**
- R14. Other programs can use the DataLink connection without going through the command line.

---

## Acceptance Examples

- AE1. **Covers R1.** Given no matching USB device is plugged in, when the developer runs any command, the tool says that no DataLink was found and exits with a failure status.
- AE6. **Covers R1, R9.** Given two matching USB devices, when the developer runs a command without naming a port, the tool sends nothing. It lists both ports and asks for one.
- AE2. **Covers R2, R9, R10.** Given the DataLink is plugged in and the console is off, when the developer reads memory, the tool stops within a few seconds. It names the port it used, says the Saturn did not answer, and says to check for the Action Replay menu.
- AE3. **Covers R5.** Given a file that starts in ordinary memory and runs into a protected area, when the developer writes it, the tool refuses before sending any data.
- AE4. **Covers R6.** Given the USB cable is pulled halfway through a load, when the transfer fails, the program is not started.
- AE5. **Covers R7, R8.** Given a Mac with no Saturn compiler, when the developer runs the test command, the screen changes and the tool reports a pass.

---

## Success Criteria

- Changing a Saturn program and seeing it run on the real console takes one command and no disc.
- The boot ROM read through the tool has the same SHA-1 as the one in the DataLink notes.
- Someone else who owns this DataLink can follow the README and reach a passing test.
- The command-line tool reaches the DataLink only through the shared connection in R14.
- Second stage: pressing a button on a controller shows up on the Mac while a program is running.

---

## Scope Boundaries

- Reflashing the Action Replay. Its firmware is backed up, but there is no tested way to recover from a failed flash.
- CD emulation. The connection is about 12 times slower than a single-speed CD.
- Debugging retail games.
- Breakpoints, single-stepping and GDB support.
- A graphical Mac app.
- The other DataLink hardware revision, which uses a different speed. There is no unit to test with.
- Platforms other than macOS on Apple Silicon are not tested or promised.

---

## Key Decisions

- **Command line first:** the other projects can build on it, and it can be scripted.
- **Rust:** one installable program, and shared code if the later SDK work uses Rust.
- **Live memory access is in the first stage:** a running program can call the Action Replay's own USB handler. A test on the console answered 2,391 reads in 10 seconds this way.
- **The host always asks first:** no way has been found for a program to send bytes on its own, so programs leave results in memory for the tool to read.
- **Port matching uses the USB product name:** the DataLink's USB ID is shared with many other devices. The product name is narrower but not unique, so two matches stop the tool instead of making it guess.
- **Only known-safe memory is writable:** work RAM, sound RAM and video RAM. Everything else is refused, not warned about. A stray write could damage the only working connection or erase saved games. What the tool can write is cleared by turning the console off. The limit covers what the tool sends, not what a loaded program does.
- **The Python reader is temporary:** `tools/datalink_read.py` is removed once the Rust tool gives the same results.

---

## Dependencies / Assumptions

- Reading, writing, running, returning to the menu and answering while running have all been tested on this console with firmware 2.01. Other firmware versions keep the USB handler at an unknown address.
- Something must be answering before each load: the menu, or a program with the monitor. A program that does neither needs a console reset.
- The test program is built with an open-source SH-2 compiler and does not use Sega's libraries.

---

## Outstanding Questions

### Deferred to Planning

- [Affects R6][Technical] Which memory does the Action Replay menu use? `0x06014000`-`0x060C0000` was empty at the menu and safe to load into.
- [Affects R11][Technical] Should the monitor call the Action Replay's handler or carry its own copy? The handler is smaller. A copy would work with other firmware versions.
- [Affects R11][Technical] How often must a program call the monitor, and what happens if a transfer stops halfway?
- [Affects R8][Technical] Which SH-2 compiler setup builds the test program on Apple Silicon?

---

## Sources / Research

- [DataLink notes](../datalink.md): packet format, Saturn-side protocol, and measured speeds.
- [Hardware notes](../hardware.md): the console and its other connectors.
- [Existing tools](../landscape.md): compilers, SDKs and emulators.
- [Satlink-Linux](https://github.com/VGKintsugi/Satlink-Linux) (MIT): a working read, write and run implementation.
- [libyaul `master` branch](https://github.com/yaul-org/libyaul/tree/master) (MIT): a second DataLink loader in `tools/ssload`, and an older GDB stub that may inform the monitor.
