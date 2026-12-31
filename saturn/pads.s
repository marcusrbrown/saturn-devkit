! Controller program: asks the SMPC for controller data once per frame, puts the
! raw reply in the status block and answers the DataLink. It returns when the
! host sets the stop flag, or after about 10 seconds without a request.
!
! Interrupts stay off while it runs, because the menu also uses the SMPC.

    .include "monitor.inc"

    .equ STATUS, 0x06015000
    .equ ST_SIGNATURE, 0
    .equ ST_COUNTER, 4                  ! frames with a complete reply
    .equ ST_STOP, 8
    .equ ST_EXIT, 12
    .equ ST_SMPC, 16                    ! SMPC status register, as a long
    .equ ST_OREG, 20                    ! the 32 output registers, one byte each

    ! SMPC registers, as offsets from IREG0. Byte access only.
    .equ IREG0, 0x20100001
    .equ IREG1, 2
    .equ IREG2, 4
    .equ COMREG, 0x1E
    .equ OREG0, 0x20
    .equ SMPC_SR, 0x60
    .equ SF, 0x62

    .equ TVSTAT, 0x25F80004             ! bit 3: vertical blank

    .equ IDLE_FRAMES, 600

! r8 = status block, r9 = IREG0, r10 = TVSTAT, r11 = frames without a request,
! r12 = caller's SR

    .text
    .global start
start:
    mov.l   r8, @-r15
    mov.l   r9, @-r15
    mov.l   r10, @-r15
    mov.l   r11, @-r15
    mov.l   r12, @-r15
    sts.l   pr, @-r15

    stc     sr, r12
    mov     r12, r0
    or      #0xF0, r0
    ldc     r0, sr                      ! interrupts off

    mov.l   .Lstatus, r8
    mov.l   .Lireg0, r9
    mov.l   .Ltvstat, r10
    mov     #0, r11
    mov.l   r11, @(ST_COUNTER, r8)      ! an earlier run may have left values
    mov.l   r11, @(ST_STOP, r8)
    mov.l   r11, @(ST_EXIT, r8)
    mov.l   .Lsignature, r0
    mov.l   r0, @(ST_SIGNATURE, r8)

.Lframe:
    ! Wait for the start of the next vertical blank.
.Ldisplay:
    mov.w   @r10, r0
    tst     #8, r0
    bf      .Ldisplay
.Lblank:
    mov.w   @r10, r0
    tst     #8, r0
    bt      .Lblank

    ! The SMPC accepts the command 300 microseconds into the blank.
    mov.w   .Ldelay, r1
.Lwait:
    dt      r1
    bf      .Lwait

    mov.w   .Lsf, r2
    add     r9, r2                      ! r2 = SF
    mov.l   .Lpolls, r1
.Lbusy:
    mov.b   @r2, r0
    tst     #1, r0
    bt      .Lidle
    dt      r1
    bf      .Lbusy
    bra     .Lserve                     ! still busy: try again next frame
    nop
.Lidle:
    mov     #0, r0                      ! controller data only
    mov.b   r0, @r9
    mov     #0x0A, r0                   ! both ports, 15-byte mode, no time saving
    mov.b   r0, @(IREG1, r9)
    mov     #0xF0, r0
    mov.b   r0, @(IREG2, r9)
    mov     #1, r0
    mov.b   r0, @r2
    mov     #0x10, r0                   ! INTBACK
    mov.w   .Lcomreg, r1
    add     r9, r1
    mov.b   r0, @r1

    mov.l   .Lpolls, r1
.Lreply:
    mov.b   @r2, r0
    tst     #1, r0
    bt      .Lcopy
    dt      r1
    bf      .Lreply
    bra     .Lserve
    nop

.Lcopy:
    mov.w   .Lsmpc_sr, r1
    add     r9, r1
    mov.b   @r1, r0
    extu.b  r0, r3
    mov.l   r3, @(ST_SMPC, r8)
    mov.w   .Loreg, r1
    add     r9, r1
    mov     r8, r2
    add     #ST_OREG, r2
    mov     #32, r4
.Lbyte:
    mov.b   @r1, r0
    mov.b   r0, @r2
    add     #2, r1
    add     #1, r2
    dt      r4
    bf      .Lbyte

    ! End the command when it holds more data than the registers do.
    mov     r3, r0
    tst     #0x20, r0
    bt      .Lcounted
    mov     #0x40, r0                   ! break
    mov.b   r0, @r9
.Lcounted:
    mov.l   @(ST_COUNTER, r8), r0
    add     #1, r0
    mov.l   r0, @(ST_COUNTER, r8)

.Lserve:
    mov     #0, r1
    MONITOR                             ! sets r1 to 1 when it served a request
    add     #1, r11
    tst     r1, r1
    bt      .Lquiet
    mov     #0, r11
.Lquiet:
    mov.l   @(ST_STOP, r8), r0
    tst     r0, r0
    bf      .Lexit
    mov.w   .Lidle_frames, r0
    cmp/ge  r0, r11
    bt      .Lexit
    bra     .Lframe
    nop

.Lexit:
    mov.l   .Lexit_marker, r0
    mov.l   r0, @(ST_EXIT, r8)
    ldc     r12, sr
    lds.l   @r15+, pr
    mov.l   @r15+, r12
    mov.l   @r15+, r11
    mov.l   @r15+, r10
    mov.l   @r15+, r9
    rts
    mov.l   @r15+, r8                   ! delay slot

.Ldelay:
    .word   3500
.Lsf:
    .word   SF
.Lcomreg:
    .word   COMREG
.Lsmpc_sr:
    .word   SMPC_SR
.Loreg:
    .word   OREG0
.Lidle_frames:
    .word   IDLE_FRAMES
    .balign 4
.Lstatus:
    .long   STATUS
.Lsignature:
    .long   0x50414453                  ! "PADS"
.Lexit_marker:
    .long   0x454E4421                  ! "END!"
.Lireg0:
    .long   IREG0
.Ltvstat:
    .long   TVSTAT
.Lpolls:
    .long   200000
