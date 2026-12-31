! Test program: tints the picture through the VDP2 colour offset, fading the red
! level, and answers the DataLink until the host sets the stop flag or the loop
! limit is reached (about a minute). Then it removes the tint and returns.

    .include "monitor.inc"

    .equ STATUS, 0x06015000
    .equ ST_SIGNATURE, 0
    .equ ST_COUNTER, 4
    .equ ST_STOP, 8
    .equ ST_EXIT, 12

    ! VDP2 colour offset registers, as offsets from CLOFEN. Word writes only.
    .equ CLOFEN, 0x25F80110             ! layers that get the offset
    .equ CLOFSL, 2                      ! which offset each layer uses
    .equ COAR, 4                        ! offset A red
    .equ COAG, 6                        ! offset A green
    .equ COAB, 8                        ! offset A blue

    .equ LIMIT, 0x01400000

! r4 = status block, r5 = CLOFEN, r6 = loop limit. MONITOR leaves them alone.

    .text
    .global start
start:
    sts.l   pr, @-r15
    mov.l   .Lstatus, r4
    mov     #0, r0                      ! an earlier run may have left values
    mov.l   r0, @(ST_COUNTER, r4)
    mov.l   r0, @(ST_STOP, r4)
    mov.l   r0, @(ST_EXIT, r4)
    mov.l   .Lsignature, r0
    mov.l   r0, @(ST_SIGNATURE, r4)

    mov.l   .Lclofen, r5
    mov     #0x7F, r0                   ! all layers
    mov.w   r0, @r5
    mov     #0, r0
    mov.w   r0, @(CLOFSL, r5)
    mov.w   r0, @(COAG, r5)
    mov.w   r0, @(COAB, r5)

    mov.l   .Llimit, r6
.Lloop:
    mov.l   @(ST_COUNTER, r4), r0
    add     #1, r0
    mov.l   r0, @(ST_COUNTER, r4)

    shlr8   r0                          ! red = (counter >> 10) & 0xFF
    shlr2   r0
    extu.b  r0, r0
    mov.w   r0, @(COAR, r5)

    MONITOR

    mov.l   @(ST_STOP, r4), r0
    tst     r0, r0
    bf      .Lexit
    mov.l   @(ST_COUNTER, r4), r0
    cmp/hs  r6, r0                      ! counter >= limit, unsigned
    bf      .Lloop

.Lexit:
    mov     #0, r0
    mov.w   r0, @r5
    mov.w   r0, @(COAR, r5)
    mov.l   .Lexit_marker, r0
    mov.l   r0, @(ST_EXIT, r4)
    lds.l   @r15+, pr
    rts
    nop

    .balign 4
.Lstatus:
    .long   STATUS
.Lsignature:
    .long   0x54455354                  ! "TEST"
.Lclofen:
    .long   CLOFEN
.Llimit:
    .long   LIMIT
.Lexit_marker:
    .long   0x454E4421                  ! "END!"
