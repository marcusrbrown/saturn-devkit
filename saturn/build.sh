#!/bin/sh
# Builds the Saturn programs into raw images.
# Usage: build.sh [output-directory]    (default: the directory of this script)
# Tools: sh-elf-as, sh-elf-ld and sh-elf-objcopy, taken from $SH_ELF_PREFIX/bin
# when SH_ELF_PREFIX is set and from PATH otherwise.
set -eu

programs="test pads"
max_size=4096

src=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
out=${1:-$src}
mkdir -p -- "$out"
out=$(CDPATH='' cd -- "$out" && pwd)

tools=
if [ -n "${SH_ELF_PREFIX:-}" ]; then
    tools=$(CDPATH='' cd -- "$SH_ELF_PREFIX/bin" && pwd)/
fi

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
trap 'exit 1' HUP INT TERM

# The assembler searches the current directory for included files.
cd "$src"

for name in $programs; do
    "${tools}sh-elf-as" --isa=sh2 --big --fatal-warnings -o "$work/$name.o" "$name.s"
    "${tools}sh-elf-ld" -EB --fatal-warnings --no-undefined -T link.ld -o "$work/$name.elf" "$work/$name.o"
    "${tools}sh-elf-objcopy" -O binary "$work/$name.elf" "$work/$name.prg"

    size=$(($(wc -c <"$work/$name.prg")))
    if [ "$size" -gt "$max_size" ]; then
        echo "$name.prg is $size bytes; the limit is $max_size" >&2
        exit 1
    fi
    # Not cp: the linked file is executable and the image must not be.
    cat "$work/$name.prg" >"$out/$name.prg"
    echo "$out/$name.prg: $size bytes"
done
