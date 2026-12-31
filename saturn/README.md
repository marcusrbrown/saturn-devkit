# Saturn programs

SH-2 assembly programs for a Saturn at the Action Replay menu. They need only GNU binutils, and the built images are committed.

| File | Purpose |
|---|---|
| `monitor.inc` | The `MONITOR` macro. It keeps the DataLink answering while a program runs. Needs Action Replay firmware 2.01. |
| `test.s` | Test program. It tints the picture red, with a level that changes, counts, answers the link, and returns to the menu when told to or after about a minute. |
| `pads.s` | Controller program. It passes on the raw controller data from the SMPC once per frame, answers the link, and returns to the menu when told to or after about 10 seconds without a request. |

`test.prg` and `pads.prg` are the raw images built from these sources.

## Build

```sh
saturn/build.sh              # writes the .prg files to saturn/
saturn/build.sh out          # writes them to out/
```

The script uses `sh-elf-as`, `sh-elf-ld` and `sh-elf-objcopy` from `PATH`, or from `$SH_ELF_PREFIX/bin` when `SH_ELF_PREFIX` is set.

### Ubuntu

```sh
sudo apt-get install binutils-sh-elf
saturn/build.sh
```

### macOS

Build GNU binutils for the `sh-elf` target from [source](https://ftp.gnu.org/gnu/binutils/). These steps install version 2.47 into `$HOME/sh-elf`:

```sh
curl -fLO https://ftp.gnu.org/gnu/binutils/binutils-2.47.tar.xz
tar xf binutils-2.47.tar.xz
mkdir build && cd build
../binutils-2.47/configure --target=sh-elf --prefix="$HOME/sh-elf" \
    --disable-nls --disable-werror --disable-gdb --disable-gdbserver \
    --disable-sim --disable-gprofng --with-system-zlib
make -j"$(sysctl -n hw.ncpu)" MAKEINFO=true
make install MAKEINFO=true
```

Then, from the repository root:

```sh
SH_ELF_PREFIX="$HOME/sh-elf" saturn/build.sh
```

## Memory layout

The host tool relies on these addresses.

| Address | Use |
|---|---|
| `0x06014000` | Program image, `0x1000` bytes at most. Execution starts at the first byte. |
| `0x06015000` | Status block: signature |
| `0x06015004` | Loop counter |
| `0x06015008` | Stop flag. The host writes a non-zero value to stop the program. |
| `0x0601500C` | Exit marker, `0x454E4421` (`END!`) |
| `0x06015010` | Free for each program. `pads.s` puts the SMPC status register here, as a 32-bit word. |
| `0x06015014` | `pads.s`: the 32 SMPC output registers, one byte each |

Each program clears its counter, stop flag and exit marker when it starts. The `saturn` tool also clears the first `0x40` bytes before it loads a program, so old values cannot pass for new ones. The signatures are `0x54455354` (`TEST`) and `0x50414453` (`PADS`).

## Use the monitor in a program

Include the file and expand the macro once per pass of the main loop. Once per frame is enough.

```asm
    .include "monitor.inc"

    .text
    .global start
start:
    sts.l   pr, @-r15       ! MONITOR overwrites PR
loop:
    MONITOR                 ! changes r0, r1, PR and T
    ! ... the program's work ...
    bra     loop
    nop
```

`start` must be the first byte of the program. To build it with the script, save it in this directory and add its name to `programs` in `build.sh`.
