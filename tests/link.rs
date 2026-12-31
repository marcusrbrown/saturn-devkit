mod support;

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use saturn_devkit::{Corruption, Error, Link, RangeError};
use support::{FIRST, Fault, LAST, MIDDLE, Packet, RUN, Sim, WRITE};

const DEADLINE: Duration = Duration::from_millis(100);
const QUIET: Duration = Duration::from_millis(2);
const RAM: u32 = 0x0601_4000;

fn open_cancellable(sim: &Sim) -> (Link<Sim>, Arc<AtomicBool>) {
    let cancel = Arc::new(AtomicBool::new(false));
    let link = Link::open_with_timing(sim.clone(), cancel.clone(), DEADLINE, QUIET)
        .expect("the simulated console answers");
    (link, cancel)
}

fn open(sim: &Sim) -> Link<Sim> {
    open_cancellable(sim).0
}

fn open_error(sim: &Sim) -> Error {
    let cancel = Arc::new(AtomicBool::new(false));
    match Link::open_with_timing(sim.clone(), cancel, DEADLINE, QUIET) {
        Ok(_) => panic!("open succeeded"),
        Err(error) => error,
    }
}

fn pattern(length: usize) -> Vec<u8> {
    (0..length).map(|index| (index * 7 + 3) as u8).collect()
}

fn read<S: Read + Write>(link: &mut Link<S>, address: u32, count: usize) -> Result<Vec<u8>, Error> {
    link.read(address, count, &mut |_| {})
}

fn write(link: &mut Link<Sim>, address: u32, data: &[u8]) -> Result<(), Error> {
    link.write(address, data, &mut |_| {})
}

fn run(link: &mut Link<Sim>, address: u32, program: &[u8]) -> Result<(), Error> {
    link.run(address, program, &mut |_| {})
}

fn since(sim: &Sim, mark: usize) -> Vec<Packet> {
    sim.packets().split_off(mark)
}

/// Opcode, address and count of each packet.
fn shapes(packets: &[Packet]) -> Vec<(u8, u32, u8)> {
    packets
        .iter()
        .map(|p| (p.opcode, p.address, p.count))
        .collect()
}

/// Checks that the connection refuses every further call without sending.
#[track_caller]
fn assert_closed(link: &mut Link<Sim>, sim: &Sim) {
    let sent = sim.bytes_received();
    assert!(matches!(read(link, 0, 4), Err(Error::Closed)));
    assert!(matches!(write(link, RAM, &[1]), Err(Error::Closed)));
    assert!(matches!(run(link, RAM, &[0, 9]), Err(Error::Closed)));
    assert_eq!(sim.bytes_received(), sent, "bytes were sent");
}

#[test]
fn opening_sends_zeros_then_writes_one_byte_to_the_boot_rom() {
    let sim = Sim::new();
    open(&sim);
    assert_eq!(sim.bytes_received(), 200 + 10);
    assert_eq!(shapes(&sim.packets()), [(WRITE, 0x2000_0000, 1)]);
    assert_eq!(sim.stored_addresses(), []);
    sim.assert_idle();
}

#[test]
fn opening_discards_leftover_input() {
    let sim = Sim::new();
    sim.queue_input(&[0xA5; 500]);
    open(&sim);
    sim.assert_idle();
}

#[test]
fn opening_clears_a_cut_off_packet() {
    let mut long_write = vec![0x5A, 198, WRITE, 0x06, 0x01, 0x40, 0x00, 191];
    long_write.extend([0x55; 72]);
    let short_read = [0x5A, 7, FIRST, 0, 0, 0, 0, 8, 0x10];
    for (packet, cut) in [
        (&short_read[..], 1),
        (&short_read[..], 5),
        (&long_write[..], 72),
    ] {
        let sim = Sim::new();
        sim.clone().write_all(&packet[..cut]).unwrap();
        open(&sim);
        sim.assert_idle();
        assert_eq!(sim.stored_addresses(), [], "cut at {cut}");
        assert_eq!(shapes(&sim.packets()), [(WRITE, 0x2000_0000, 1)]);
    }
}

#[test]
fn a_command_while_the_console_is_off_does_no_harm_once_it_is_on() {
    let sim = Sim::new();
    sim.turn_off();
    assert!(matches!(open_error(&sim), Error::NoAnswer { .. }));
    assert!(matches!(open_error(&sim), Error::NoAnswer { .. }));
    sim.turn_on();
    sim.assert_idle();
    let mut link = open(&sim);
    assert_eq!(read(&mut link, 0, 4).unwrap(), sim.peek(0, 4));
    sim.assert_idle();
}

#[test]
fn the_simulated_console_jams_like_the_real_one() {
    let first = [0x5A, 7, FIRST, 0, 0, 0, 0, 1, 9];
    let middle = [0x5A, 7, MIDDLE, 0, 0, 0, 0, 1, 25];
    let last = [0x5A, 7, LAST, 0, 0, 0, 0, 1, 41];
    for packets in [&[first, first][..], &[middle], &[last]] {
        let sim = Sim::new();
        for packet in packets {
            sim.clone().write_all(packet).unwrap();
        }
        assert!(sim.jammed(), "{packets:?}");
    }

    // A read left open by an earlier run cannot be cleared.
    let sim = Sim::new();
    sim.clone().write_all(&first).unwrap();
    let error = open_error(&sim);
    assert!(matches!(error, Error::NoAnswer { .. }), "{error:?}");
    assert!(sim.jammed());
}

#[test]
fn reads_of_every_shape_return_the_data_and_close() {
    let sim = Sim::new();
    sim.poke(RAM, &pattern(1000));
    let mut link = open(&sim);
    for (count, counts) in [
        (1, vec![1, 1]),
        (2, vec![1, 1]),
        (3, vec![1, 2]),
        (191, vec![95, 96]),
        (192, vec![96, 96]),
        (382, vec![191, 191]),
        (383, vec![191, 191, 1]),
        (1000, vec![191, 191, 191, 191, 191, 45]),
    ] {
        let mark = sim.packet_count();
        let mut progress = Vec::new();
        let data = link
            .read(RAM, count, &mut |done| progress.push(done))
            .unwrap();
        assert_eq!(data, pattern(count), "{count}");
        assert_eq!(progress.last(), Some(&count));
        assert!(progress.is_sorted());
        sim.assert_idle();

        let mut address = RAM;
        let expected: Vec<_> = counts
            .iter()
            .enumerate()
            .map(|(index, &length)| {
                let opcode = match index {
                    0 => FIRST,
                    i if i + 1 == counts.len() => LAST,
                    _ => MIDDLE,
                };
                let shape = (opcode, address, length);
                if count > 1 {
                    address += u32::from(length);
                }
                shape
            })
            .collect();
        assert_eq!(shapes(&since(&sim, mark)), expected, "{count}");
    }
}

#[test]
fn reads_work_up_to_the_last_address() {
    let sim = Sim::new();
    let mut link = open(&sim);
    assert_eq!(read(&mut link, 0xFFFF_FF00, 256).unwrap().len(), 256);
    sim.fault(0, Fault::Flip(8));
    let mark = sim.packet_count();
    let result = read(&mut link, 0xFFFF_FFFF, 1);
    assert!(matches!(result, Err(Error::Corrupted { .. })));
    assert_eq!(
        shapes(&since(&sim, mark)),
        [(FIRST, 0xFFFF_FFFF, 1), (LAST, 0xFFFF_FFFF, 1)]
    );
    sim.assert_idle();
}

#[test]
fn a_write_lands_exactly() {
    let sim = Sim::new();
    let mut link = open(&sim);
    let data = pattern(1000);
    let mark = sim.packet_count();
    let mut progress = Vec::new();
    link.write(RAM, &data, &mut |done| progress.push(done))
        .unwrap();

    assert_eq!(progress, [191, 382, 573, 764, 955, 1000]);
    assert_eq!(sim.peek(RAM, 1000), data);
    assert_eq!(
        sim.stored_addresses(),
        (RAM..RAM + 1000).collect::<Vec<_>>()
    );
    let packets = since(&sim, mark);
    assert!(packets.iter().all(|p| p.opcode == WRITE));
    sim.assert_idle();
}

#[test]
fn running_sends_the_tail_first_and_the_run_packet_last() {
    let sim = Sim::new();
    let mut link = open(&sim);

    let program = pattern(500);
    let mark = sim.packet_count();
    let mut progress = Vec::new();
    link.run(RAM, &program, &mut |done| progress.push(done))
        .unwrap();
    assert_eq!(
        shapes(&since(&sim, mark)),
        [
            (WRITE, RAM + 191, 191),
            (WRITE, RAM + 382, 118),
            (RUN, RAM, 191)
        ]
    );
    assert_eq!(progress.last(), Some(&500));
    assert!(progress.is_sorted());
    assert_eq!(sim.peek(RAM, 500), program);
    assert_eq!(sim.calls(), [RAM]);

    let mark = sim.packet_count();
    run(&mut link, 0x2601_4000, &pattern(100)).unwrap();
    assert_eq!(shapes(&since(&sim, mark)), [(RUN, 0x2601_4000, 100)]);
    assert_eq!(sim.calls(), [RAM, 0x2601_4000]);
}

#[test]
fn replies_that_arrive_one_byte_at_a_time_are_assembled() {
    let sim = Sim::new();
    sim.poke(RAM, &pattern(400));
    let cancel = Arc::new(AtomicBool::new(false));
    let patient = Duration::from_secs(5);
    let mut link = Link::open_with_timing(sim.clone(), cancel, patient, QUIET).unwrap();
    for ahead in 0..3 {
        sim.fault(ahead, Fault::Dribble(Duration::ZERO));
    }
    assert_eq!(read(&mut link, RAM, 400).unwrap(), pattern(400));
    sim.fault(0, Fault::Dribble(Duration::ZERO));
    write(&mut link, RAM, &[1, 2, 3]).unwrap();
    assert!(!sim.clear_faults());
    sim.assert_idle();
}

#[test]
fn a_trickling_reply_does_not_extend_the_deadline() {
    let sim = Sim::new();
    let mut link = open(&sim);
    // The 200-byte reply would take over 2 s to arrive.
    sim.fault(0, Fault::Dribble(Duration::from_millis(10)));
    let started = Instant::now();
    let result = read(&mut link, RAM, 1000);
    assert!(
        matches!(result, Err(Error::NoAnswer { address: RAM })),
        "{result:?}"
    );
    assert!(started.elapsed() >= DEADLINE);
    assert!(started.elapsed() < Duration::from_secs(1));
    assert_closed(&mut link, &sim);
}

#[test]
fn a_corrupted_reply_to_a_first_or_middle_packet_closes_the_read() {
    let sim = Sim::new();
    sim.poke(RAM, &pattern(1000));
    let mut link = open(&sim);
    for packet in [0, 1, 4] {
        // Every part of the reply, including its length byte.
        for index in [0, 1, 2, 3, 7, 8, 199] {
            let mark = sim.packet_count();
            sim.fault(packet, Fault::Flip(index));
            let address = RAM + 191 * packet as u32;
            let result = read(&mut link, RAM, 1000);
            assert!(
                matches!(result, Err(Error::Corrupted { address: a, .. }) if a == address),
                "{result:?}"
            );
            let sent = shapes(&since(&sim, mark));
            assert_eq!(sent.len(), packet + 2, "packet {packet}, byte {index}");
            assert_eq!(sent[packet + 1], (LAST, address + 191, 1));
            sim.assert_idle();
        }
    }
    assert_eq!(read(&mut link, RAM, 1000).unwrap(), pattern(1000));
}

#[test]
fn a_corrupted_reply_names_the_problem() {
    let sim = Sim::new();
    let mut link = open(&sim);
    sim.fault(0, Fault::Flip(0));
    let error = read(&mut link, RAM, 4).unwrap_err();
    assert!(matches!(
        error,
        Error::Corrupted {
            problem: Corruption::Direction,
            ..
        }
    ));
    assert!(
        error.to_string().contains("wrong direction byte"),
        "{error}"
    );
}

#[test]
fn a_corrupted_closing_reply_sends_nothing_more() {
    let sim = Sim::new();
    sim.poke(RAM, &pattern(1000));
    let mut link = open(&sim);
    let mark = sim.packet_count();
    sim.fault(5, Fault::Flip(20));
    let result = read(&mut link, RAM, 1000);
    assert!(
        matches!(result, Err(Error::Corrupted { address, .. }) if address == RAM + 955),
        "{result:?}"
    );
    assert_eq!(sim.packet_count(), mark + 6);
    sim.assert_idle();
    assert_eq!(read(&mut link, RAM, 1000).unwrap(), pattern(1000));
}

#[test]
fn a_corrupted_write_reply_leaves_the_connection_usable() {
    let sim = Sim::new();
    let mut link = open(&sim);
    let mark = sim.packet_count();
    sim.fault(1, Fault::Flip(8));
    let result = write(&mut link, RAM, &pattern(1000));
    assert!(
        matches!(result, Err(Error::Corrupted { address, .. }) if address == RAM + 191),
        "{result:?}"
    );
    assert_eq!(sim.packet_count(), mark + 2);
    write(&mut link, RAM, &[1]).unwrap();
    sim.assert_idle();
}

#[test]
fn leftover_input_is_discarded_after_a_corrupted_reply() {
    let sim = Sim::new();
    sim.poke(RAM, &pattern(1000));
    let mut link = open(&sim);
    // A first packet, a closing packet and a write packet.
    for (packet, writing) in [(0, false), (5, false), (0, true)] {
        // More junk than one reply holds.
        sim.fault(packet, Fault::Junk(300));
        let result = if writing {
            write(&mut link, RAM, &pattern(1000))
        } else {
            read(&mut link, RAM, 1000).map(drop)
        };
        assert!(matches!(result, Err(Error::Corrupted { .. })), "{result:?}");
        assert_eq!(read(&mut link, RAM, 1000).unwrap(), pattern(1000));
        sim.assert_idle();
    }
}

#[test]
fn a_second_bad_reply_while_closing_a_read() {
    let sim = Sim::new();
    let mut link = open(&sim);

    // The closing reply is damaged too: the read is closed all the same.
    sim.fault(0, Fault::Flip(8));
    sim.fault(1, Fault::Flip(8));
    let result = read(&mut link, RAM, 1000);
    assert!(
        matches!(result, Err(Error::Corrupted { address: RAM, .. })),
        "{result:?}"
    );
    sim.assert_idle();

    // The closing reply is lost: the state is unknown.
    sim.fault(0, Fault::Flip(8));
    sim.fault(1, Fault::Drop);
    let result = read(&mut link, RAM, 1000);
    assert!(matches!(result, Err(Error::NoAnswer { .. })), "{result:?}");
    assert_closed(&mut link, &sim);
}

#[test]
fn an_error_partial_or_missing_reply_ends_the_connection() {
    for fault in [Fault::ErrorReply, Fault::Truncate(5), Fault::Drop] {
        // A read's first, middle and closing packets, then a write packet.
        for (packet, writing) in [(0, false), (2, false), (5, false), (1, true)] {
            let sim = Sim::new();
            let mut link = open(&sim);
            let mark = sim.packet_count();
            sim.fault(packet, fault);
            let result = if writing {
                write(&mut link, RAM, &pattern(1000))
            } else {
                read(&mut link, RAM, 1000).map(drop)
            };
            let right_error = match fault {
                Fault::ErrorReply => matches!(result, Err(Error::ErrorReply { .. })),
                _ => matches!(result, Err(Error::NoAnswer { .. })),
            };
            assert!(right_error, "{fault:?} on packet {packet}: {result:?}");
            assert_eq!(sim.packet_count(), mark + packet + 1, "{fault:?}");
            assert_closed(&mut link, &sim);
        }
    }
}

#[test]
fn a_stream_failure_ends_the_connection() {
    let sim = Sim::new();
    let mut link = open(&sim);
    sim.fault(0, Fault::ReadFails(io::ErrorKind::BrokenPipe));
    let result = read(&mut link, RAM, 1000);
    assert!(matches!(result, Err(Error::Io(_))), "{result:?}");
    assert_closed(&mut link, &sim);
}

#[test]
fn a_stream_may_report_nothing_yet_in_several_ways() {
    for idle in [
        None,
        Some(io::ErrorKind::TimedOut),
        Some(io::ErrorKind::WouldBlock),
        Some(io::ErrorKind::Interrupted),
    ] {
        let sim = Sim::new();
        sim.set_idle(idle);
        let mut link = open(&sim);
        sim.fault(0, Fault::ReadFails(io::ErrorKind::Interrupted));
        assert_eq!(read(&mut link, RAM, 4).unwrap(), [0; 4], "{idle:?}");
        sim.fault(0, Fault::Drop);
        let result = read(&mut link, RAM, 4);
        assert!(matches!(result, Err(Error::NoAnswer { .. })), "{result:?}");
    }
}

#[test]
fn a_stream_may_take_a_packet_in_pieces() {
    let sim = Sim::new();
    sim.set_write_step(7);
    let mut link = open(&sim);
    write(&mut link, RAM, &pattern(400)).unwrap();
    assert_eq!(read(&mut link, RAM, 400).unwrap(), pattern(400));
    sim.assert_idle();
}

#[test]
fn a_stream_that_never_goes_quiet_does_not_hang_the_opening() {
    struct Babble;
    impl Read for Babble {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            buffer.fill(0x33);
            Ok(buffer.len())
        }
    }
    impl Write for Babble {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    let cancel = Arc::new(AtomicBool::new(false));
    let started = Instant::now();
    let result = Link::open_with_timing(Babble, cancel, DEADLINE, QUIET);
    assert!(matches!(result, Err(Error::Corrupted { .. })));
    assert!(started.elapsed() < Duration::from_secs(2));
}

#[test]
fn a_silent_saturn_gives_an_error_within_the_deadline() {
    let sim = Sim::new();
    sim.fault(0, Fault::Drop);
    let cancel = Arc::new(AtomicBool::new(false));
    let started = Instant::now();
    // The real deadline of 2 seconds.
    let result = Link::open(sim.clone(), cancel);
    let elapsed = started.elapsed();
    assert!(matches!(result, Err(Error::NoAnswer { .. })));
    assert!(elapsed >= Duration::from_secs(2), "{elapsed:?}");
    assert!(elapsed < Duration::from_millis(3500), "{elapsed:?}");
    assert_eq!(sim.packet_count(), 1);
}

#[test]
fn error_messages_say_what_to_do() {
    let sim = Sim::new();
    let mut link = open(&sim);
    sim.fault(0, Fault::Drop);
    let silent = read(&mut link, RAM, 4).unwrap_err().to_string();
    for part in [
        "the Saturn is on",
        "Action Replay menu",
        "turn the console off and on",
        "Reset is not enough",
    ] {
        assert!(silent.contains(part), "{silent}");
    }
    let closed = read(&mut link, RAM, 4).unwrap_err().to_string();
    assert!(closed.contains("turn the console off and on"), "{closed}");
}

#[test]
fn cancelling_a_read_closes_it_and_leaves_the_connection_usable() {
    let sim = Sim::new();
    sim.poke(RAM, &pattern(1000));
    let (mut link, cancel) = open_cancellable(&sim);
    // Cancel after the first, a middle and the last but one packet.
    for after in [1, 3, 5] {
        let mark = sim.packet_count();
        let mut packets = 0;
        let result = link.read(RAM, 1000, &mut |_| {
            packets += 1;
            cancel.store(packets == after, Ordering::SeqCst);
        });
        assert!(matches!(result, Err(Error::Cancelled)), "{result:?}");
        let sent = shapes(&since(&sim, mark));
        assert_eq!(sent.len(), after + 1);
        assert_eq!(sent[after], (LAST, RAM + 191 * after as u32, 1));
        sim.assert_idle();
        cancel.store(false, Ordering::SeqCst);
    }
    assert_eq!(read(&mut link, RAM, 1000).unwrap(), pattern(1000));

    let mark = sim.packet_count();
    let result = link.read(RAM, 1, &mut |_| cancel.store(true, Ordering::SeqCst));
    assert!(matches!(result, Err(Error::Cancelled)), "{result:?}");
    assert_eq!(
        shapes(&since(&sim, mark)),
        [(FIRST, RAM, 1), (LAST, RAM, 1)]
    );
    sim.assert_idle();

    // The flag stays set, so nothing more is sent.
    let sent = sim.bytes_received();
    assert!(matches!(read(&mut link, RAM, 4), Err(Error::Cancelled)));
    assert!(matches!(write(&mut link, RAM, &[1]), Err(Error::Cancelled)));
    assert_eq!(sim.bytes_received(), sent);
}

#[test]
fn a_bad_reply_to_the_closing_packet_of_a_cancelled_read() {
    let sim = Sim::new();
    let (mut link, cancel) = open_cancellable(&sim);
    sim.fault(1, Fault::Flip(8));
    let result = link.read(RAM, 1000, &mut |_| cancel.store(true, Ordering::SeqCst));
    assert!(matches!(result, Err(Error::Cancelled)), "{result:?}");
    sim.assert_idle();

    cancel.store(false, Ordering::SeqCst);
    sim.fault(1, Fault::Drop);
    let result = link.read(RAM, 1000, &mut |_| cancel.store(true, Ordering::SeqCst));
    assert!(matches!(result, Err(Error::NoAnswer { .. })), "{result:?}");
    cancel.store(false, Ordering::SeqCst);
    assert_closed(&mut link, &sim);
}

#[test]
fn cancelling_a_write_stops_after_the_current_packet() {
    let sim = Sim::new();
    let (mut link, cancel) = open_cancellable(&sim);
    let mark = sim.packet_count();
    let result = link.write(RAM, &pattern(1000), &mut |_| {
        cancel.store(true, Ordering::SeqCst)
    });
    assert!(matches!(result, Err(Error::Cancelled)), "{result:?}");
    assert_eq!(shapes(&since(&sim, mark)), [(WRITE, RAM, 191)]);
    sim.assert_idle();
}

#[test]
fn cancelling_a_run_stops_before_the_program_starts() {
    let sim = Sim::new();
    let (mut link, cancel) = open_cancellable(&sim);
    // Cancel during loading, then after the last loading packet.
    for (after, sent) in [(1, 1), (2, 2)] {
        cancel.store(false, Ordering::SeqCst);
        let mark = sim.packet_count();
        let mut packets = 0;
        let result = link.run(RAM, &pattern(500), &mut |_| {
            packets += 1;
            cancel.store(packets == after, Ordering::SeqCst);
        });
        assert!(
            matches!(&result, Err(Error::NotStarted(cause)) if matches!(**cause, Error::Cancelled)),
            "{result:?}"
        );
        assert_eq!(sim.packet_count(), mark + sent);
    }

    let mark = sim.packet_count();
    let result = run(&mut link, RAM, &pattern(100));
    assert!(matches!(result, Err(Error::NotStarted(_))), "{result:?}");
    assert_eq!(sim.packet_count(), mark);
    assert_eq!(sim.calls(), []);
}

#[test]
fn a_failed_load_does_not_start_the_program() {
    for fault in [
        Fault::Flip(8),
        Fault::Drop,
        Fault::ErrorReply,
        Fault::ReadFails(io::ErrorKind::BrokenPipe),
    ] {
        let sim = Sim::new();
        let mut link = open(&sim);
        let mark = sim.packet_count();
        sim.fault(1, fault);
        let error = run(&mut link, RAM, &pattern(1000)).unwrap_err();
        let Error::NotStarted(cause) = &error else {
            panic!("{fault:?}: {error:?}");
        };
        let right_cause = match fault {
            Fault::Flip(_) => matches!(**cause, Error::Corrupted { .. }),
            Fault::Drop => matches!(**cause, Error::NoAnswer { .. }),
            Fault::ErrorReply => matches!(**cause, Error::ErrorReply { .. }),
            _ => matches!(**cause, Error::Io(_)),
        };
        assert!(right_cause, "{fault:?}: {cause:?}");
        assert!(error.to_string().contains("not started"), "{error}");
        assert!(error.to_string().contains(&cause.to_string()), "{error}");
        assert_eq!(sim.packet_count(), mark + 2, "{fault:?}");
        assert!(since(&sim, mark).iter().all(|p| p.opcode == WRITE));
        assert_eq!(sim.calls(), []);
    }
}

#[test]
fn a_bad_reply_to_the_run_packet_means_it_may_have_started() {
    for fault in [
        Fault::Flip(8),
        Fault::Drop,
        Fault::Truncate(4),
        Fault::ErrorReply,
        Fault::ReadFails(io::ErrorKind::BrokenPipe),
    ] {
        let sim = Sim::new();
        let mut link = open(&sim);
        let mark = sim.packet_count();
        sim.fault(2, fault);
        let error = run(&mut link, RAM, &pattern(500)).unwrap_err();
        assert!(
            matches!(error, Error::MayHaveStarted { address: RAM, .. }),
            "{fault:?}: {error:?}"
        );
        assert!(error.to_string().contains("may have started"), "{error}");

        let sent = since(&sim, mark);
        assert_eq!(sent.len(), 3, "nothing is resent after {fault:?}");
        assert_eq!(sent[2].opcode, RUN);

        // A damaged reply still shows where the connection stands.
        if matches!(fault, Fault::Flip(_)) {
            write(&mut link, RAM, &[1]).unwrap();
        } else {
            assert_closed(&mut link, &sim);
        }
    }
}

#[test]
fn a_refused_range_sends_nothing() {
    let sim = Sim::new();
    let mut link = open(&sim);
    let sent = sim.bytes_received();

    for address in [0x0200_0000, 0x0018_0000, 0x05F0_0000, 0x060F_FF00] {
        for result in [
            write(&mut link, address, &pattern(1000)),
            run(&mut link, address, &pattern(1000)),
            write(&mut link, address, &[]),
        ] {
            assert!(
                matches!(result, Err(Error::Refused(_))),
                "{address:08x}: {result:?}"
            );
        }
    }
    for result in [
        read(&mut link, 0x0200_0000, 4),
        read(&mut link, 0x01FF_FF00, 0x200),
        read(&mut link, 0, 0),
    ] {
        assert!(matches!(result, Err(Error::Refused(_))), "{result:?}");
    }

    assert_eq!(sim.bytes_received(), sent);
    assert_eq!(sim.stored_addresses(), []);
}

#[test]
fn a_bad_program_is_refused_before_sending() {
    let sim = Sim::new();
    let mut link = open(&sim);
    let sent = sim.bytes_received();

    let odd = run(&mut link, RAM + 1, &[0, 9]);
    assert!(matches!(
        odd,
        Err(Error::Refused(RangeError::OddAddress { .. }))
    ));
    let empty = run(&mut link, RAM, &[]);
    assert!(matches!(empty, Err(Error::Refused(RangeError::Empty))));
    let video = run(&mut link, 0x05E0_0000, &[0, 9]);
    assert!(matches!(
        video,
        Err(Error::Refused(RangeError::NotProgramMemory { .. }))
    ));

    assert_eq!(sim.bytes_received(), sent);
}

/// A xorshift generator with a fixed seed, so that a failure repeats.
struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % limit as u64) as usize
    }
}

#[test]
fn a_random_mix_of_operations_never_jams_the_console() {
    const REGIONS: [u32; 5] = [0x0020_0000, RAM, 0x05A0_0000, 0x05C0_0000, 0x05E0_0000];
    let sim = Sim::new();
    let (mut link, cancel) = open_cancellable(&sim);
    let mut random = Random(0x2545_F491_4F6C_DD1D);
    let mut model: HashMap<u32, u8> = HashMap::new();
    let (mut succeeded, mut corrupted, mut cancelled) = (0, 0, 0);

    for operation in 0..1000 {
        let address = REGIONS[random.below(REGIONS.len())] + random.below(0x800) as u32;
        let count = 1 + random.below(1200);
        let faulted = random.below(3) == 0;
        if faulted {
            sim.fault(random.below(8), Fault::Flip(random.below(200)));
        }
        let cancel_after = (random.below(4) == 0).then(|| random.below(8));
        cancel.store(random.below(25) == 0, Ordering::SeqCst);
        let mut packets = 0;
        let mut progress = |_| {
            if cancel_after == Some(packets) {
                cancel.store(true, Ordering::SeqCst);
            }
            packets += 1;
        };

        let result = if random.below(2) == 0 {
            link.read(address, count, &mut progress).map(|data| {
                assert_eq!(data, sim.peek(address, count), "operation {operation}");
            })
        } else {
            let data: Vec<u8> = (0..count).map(|_| random.below(256) as u8).collect();
            let result = link.write(address, &data, &mut progress);
            let after = sim.peek(address, count);
            for (offset, (&now, &new)) in after.iter().zip(&data).enumerate() {
                let byte = model.entry(address + offset as u32).or_insert(0);
                // A failed write leaves each byte either old or new.
                assert!(now == new || (result.is_err() && now == *byte));
                *byte = now;
            }
            result
        };

        let hit = faulted && !sim.clear_faults();
        match result {
            Ok(()) => {
                assert!(!hit, "operation {operation} ignored a damaged reply");
                succeeded += 1;
            }
            Err(Error::Corrupted { .. }) => {
                assert!(hit, "operation {operation}");
                corrupted += 1;
            }
            Err(Error::Cancelled) => {
                assert!(cancel.load(Ordering::SeqCst), "operation {operation}");
                cancelled += 1;
            }
            Err(error) => panic!("operation {operation}: {error:?}"),
        }
        sim.assert_idle();
    }

    assert!(succeeded > 300, "{succeeded}");
    assert!(corrupted > 100, "{corrupted}");
    assert!(cancelled > 100, "{cancelled}");
    let stored = sim.stored_addresses();
    assert!(stored.iter().all(|address| model.contains_key(address)));
    for (&address, &byte) in &model {
        assert_eq!(sim.peek(address, 1), [byte], "{address:08x}");
    }
}
