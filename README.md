# Saturn Development Kit

Open research and tools for a Cross Products development Saturn from 1995, driven from a modern Mac.

## Working today

Read any Saturn address over the USB DataLink. Turn the console on, leave it at the Action Replay menu, and run:

```sh
uv run --script tools/datalink_read.py 0x00000000 64
```

No driver is needed on macOS. The tool cannot write to the console.

## Research

- [Hardware](docs/hardware.md): what the console is and what its extra connectors do
- [DataLink](docs/datalink.md): wire protocol and measured speed
- [Landscape](docs/landscape.md): compilers, SDKs, debuggers and CD emulators that already exist

## Planned

- USB development: load and run programs, inspect memory and peripherals
- CD-ROM emulation
- A modern open-source SDK
- A disc and cartridge explorer for retail games

## Licence

[MIT](LICENSE)
