# Hardware check

`cargo test` runs against a simulated console. Run this check on a real one before a release, or when you set up a new console.

Build with `cargo build --release`. Turn the Saturn on and leave it at the Action Replay menu. `saturn` below means `target/release/saturn`.

| Check | Command | Expected | Result, 2026-12-30 |
|---|---|---|---|
| Find the DataLink | `saturn find` | One `/dev/cu.usbserial-*` path | Pass |
| Whole setup | `saturn test`, twice | Red pulses, then a normal menu. `The test passed.` both times | Pass |
| Long read | `saturn read 0 0x80000 -o boot`, then `shasum boot` | The hash of your boot ROM | Pass: `3bb41feb82838ab9a35601ac666de5aacfd17a58`, 12.5 KiB/s |
| Write and read back | 16 KiB of random data at `0x06040000` | Identical | Pass, 11.9 KiB/s |
| Each writable region | 511 random bytes at `0x002F0000`, `0x05A7F000`, `0x05C7F000` and `0x05E7F000` | Identical | Pass |
| Read while a program runs | `saturn run 0x06014000 saturn/test.prg`, then `saturn read 0x06015000 8` twice | The second word rises | Pass |
| Ctrl-C | Press Ctrl-C during a long read, then run `saturn read 0 16` | Exit code 130, no output file, and the second read works | Pass. Also passes for `kill` and a closed terminal. |
| Controllers | `saturn pads`, then press every button | Each button by name. After Ctrl-C the menu accepts input. | Pass, all 13 buttons in port 1. Port 2 and other devices were not tested. |
| Console off | `saturn read 0 16` with the console off | An error within a few seconds that says to check the menu | Pass, 2.6 s |
| Power on after that | Turn the console on, then `saturn read 0 16` | The menu accepts input, and the read works | Pass |
| Cable pulled | Pull the USB cable during a read | An error within a few seconds that says to check the cable, and no output file | Pass |

The menu keeps data in most of these regions. `0x06014000` to `0x060C0000` was free. Anywhere else, read the old bytes first and write them back afterwards.

The boot ROM hash depends on the console's region and version. The one above is "Overseas v1.00a (941115)".
