# What already exists

Checked on 2026-12-30. Nothing on this page has been built or run here unless it says so.

## Compilers

| Route | State |
|---|---|
| GCC (`sh-elf`) | Works, and every current Saturn SDK uses it |
| Clang/LLVM | No SuperH backend upstream. [Draft PR 181287](https://github.com/llvm/llvm-project/pull/181287) adds SH-1 to SH-4A; last updated 2026-11-23, still open |
| Rust | No SuperH target. [Rust for Dreamcast](https://dreamcast.rs/status.html) uses `rustc_codegen_gcc` for SH-4 little-endian. The Saturn needs SH-2 big-endian, which nobody was found to have shown working |

## SDKs

| SDK | Licence | Notes |
|---|---|---|
| [Jo Engine](https://github.com/johannes-fetz/joengine) | MIT | 2026.15 released 2026-12-28. No longer uses Sega's SGL. Documents a macOS build |
| [libyaul](https://github.com/yaul-org/libyaul) | MIT | Active on `develop`. The 2018 `master` branch still holds a GDB stub and the `ssload` DataLink loader, both absent from `develop` |
| [SaturnRingLib](https://github.com/ReyeMe/SaturnRingLib) | MIT wrapper | Depends on Sega's proprietary SGL |

## Debuggers and analysis

- [Ymir](https://github.com/ymir-emu/Ymir) (GPL-3.0): emulator with Apple Silicon builds and an SH-2 debugger.
- [Ghidra](https://github.com/NationalSecurityAgency/ghidra) with the [Saturn loader](https://github.com/VGKintsugi/Ghidra-SegaSaturn-Loader).
- [redumper](https://github.com/superg/redumper) (GPL-3.0): disc dumping, with macOS ARM64 builds. Needs a supported optical drive.
- [saturnkit](https://github.com/vs-sr-dev/saturnkit): lists and extracts CUE/ISO contents.

## CD emulation

| Route | Fit for this console |
|---|---|
| Streaming over the DataLink | Ruled out: about 12 times slower than a single-speed CD |
| VCD port | The original purpose of this unit. Needs the pinout traced and a custom adapter. No open project was found |
| [SAROO](https://github.com/tpunix/SAROO) (GPL-3.0) | Cartridge slot, no case opening. Takes the slot the Action Replay uses |
| Satiator | Video CD card slot on the back, so the Action Replay can stay in. Closed device, open menu |
| Fenrir, MODE, Rhea | Replace the drive. No published firmware source was found |

The [drive protocol notes](https://github.com/megavolt85/sega_saturn_drive_log) are a starting point for the VCD route.

## What this repository does not publish

Boot ROMs, cartridge firmware, disc images, game assets and Sega SDK files.
