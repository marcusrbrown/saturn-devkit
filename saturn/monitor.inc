! Monitor: lets the DataLink reach the console while a program is running.
!
! Put .include "monitor.inc" in a program and expand MONITOR in its main loop.
! One call per frame is enough. Without it, the DataLink does not answer while
! the program runs.
!
! Needs Action Replay firmware 2.01: MONITOR calls the cartridge's USB handler
! at 0x0200CA94 when the byte from the DataLink is 'I' (0x49).
!
! MONITOR changes r0, r1, PR and the T bit. r1 is set to 1, and PR is
! overwritten, only when the handler is called: a program that returns with rts
! must save PR first. The handler saves and restores r0-r14 and PR. It uses the
! caller's stack, so r15 must be valid.
!
! MONITOR carries its own constants and needs no literal pool from the program.
! Do not put it in a delay slot.

.macro MONITOR
    mov.l   .Lmonitor_input\@, r0
    mov.b   @r0, r0
    cmp/eq  #0x49, r0
    bf      .Lmonitor_done\@
    mov.l   .Lmonitor_handler\@, r0
    jsr     @r0
    mov     #1, r1                      ! delay slot
    bra     .Lmonitor_done\@
    nop
    .balign 4
.Lmonitor_input\@:
    .long   0x22180001
.Lmonitor_handler\@:
    .long   0x0200CA94
.Lmonitor_done\@:
.endm
