# Saturn Development Kit

Open research and tools for a Cross Products development Saturn from 1995, driven from a modern Mac.

| Goal | Start here |
|---|---|
| Read, write and run programs on a real Saturn over USB | [Use the `saturn` tool](#use-the-saturn-tool) |
| Write a Saturn program that answers the Mac while it runs | [Saturn programs](saturn/README.md) |
| Use the connection from another Rust program | [Library](#use-the-library) |
| Learn what this console and its extra connectors are | [Hardware notes](docs/hardware.md) |

## Use the `saturn` tool

You need:

- a Saturn with an Action Replay cartridge, showing the Action Replay menu. Firmware 2.01 is the only version tested.
- the "USB DATALINK for Sega Saturn V1.0" box, connected to the cartridge and the Mac. macOS already has the driver.
- [Rust](https://rustup.rs) 1.85 or later.

Build the tool, then check the whole setup:

```sh
cargo build --release
target/release/saturn test
```

The picture pulses red for a few seconds, then the menu looks normal again. The last line is `The test passed.`

### Commands

```sh
saturn find                              # print the DataLink's port; sends nothing
saturn read 0x06000000 256               # show memory
saturn read 0x00000000 0x80000 -o boot   # save memory to a file
saturn write 0x06040000 data             # write a file to memory
saturn run 0x06014000 saturn/test.prg    # load a program and start it
saturn test                              # check the whole setup
saturn pads                              # show controllers and pressed buttons until Ctrl-C
```

Addresses and counts are decimal, or hexadecimal with `0x`. Transfers run at about 12.5 KiB/s. Use `--port` when the tool cannot choose a port itself.

Exit codes are 0 for success, 1 for a failure, 2 for wrong usage and 130 after Ctrl-C. Ctrl-C is the normal way to stop `saturn pads`, so that exits with 0.

The Action Replay menu keeps its own code and data in both banks of work RAM. `0x06014000` to `0x060C0000` was free at the menu, so load programs and data there. The built-in programs use `0x06014000` to `0x06015040`. Let a program return to the menu before you load another over it.

### What it refuses

- **Writes** go only to work RAM, sound RAM and video RAM. The cartridge and save memory are protected. Turning the console off clears everything the tool can write.
- **Reads** of some addresses are [hidden by the cartridge firmware](docs/datalink.md#addresses-the-read-command-hides).

The limits cover what the tool sends. A program that you run can write anywhere.

### When it does not answer

| Problem | What to do |
|---|---|
| `no DataLink was found` | Check the USB cable, or name the port with `--port`. |
| `no complete answer from the Saturn` | Check that the Action Replay menu is showing. If it is, turn the console off and on. Reset is not enough. |
| A program you started is still running | Wait until it returns to the menu, or turn the console off and on. Only programs that include the [monitor](saturn/README.md#use-the-monitor-in-a-program) answer while they run. |

Ctrl-C is safe: the tool finishes the current packet first. Pulling the cable or force-quitting during a read can jam the link until the console is turned off and on.

## Use the library

The `saturn_devkit` crate holds everything except the command line. `Link` works over any stream that implements `Read` and `Write`, so programs can be tested without a console.

## Tests

`cargo test` needs no hardware. It runs against a simulated DataLink and Saturn. The [hardware check](docs/hardware-check.md) covers the real console.

## Research

- [Hardware](docs/hardware.md): what the console is and what its extra connectors do
- [DataLink](docs/datalink.md): packet format, Saturn-side protocol and measured speed
- [Landscape](docs/landscape.md): compilers, SDKs, debuggers and CD emulators that already exist

## Planned

- CD-ROM emulation
- A modern open-source SDK
- A disc and cartridge explorer for retail games

## Licence

[MIT](LICENSE)
