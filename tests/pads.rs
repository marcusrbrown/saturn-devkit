//! Watching the controllers of a simulated Saturn.

mod support;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use saturn_devkit::pads::{self, Failure, Port};
use saturn_devkit::{Error, Link};
use support::{DATA, EXIT, Fault, Program, STOP, Sim};

/// The SMPC status, then an idle pad in port 1 and nothing in port 2.
const IDLE_PAD: [u8; 9] = [0, 0, 0, 0xc0, 0xf1, 0x02, 0xff, 0xff, 0xf0];

fn program() -> Program {
    let mut data = [0; 36];
    data[..IDLE_PAD.len()].copy_from_slice(&IDLE_PAD);
    Program {
        signature: u32::from_be_bytes(*b"PADS"),
        data,
        ..Program::default()
    }
}

fn open(sim: &Sim) -> (Link<Sim>, Arc<AtomicBool>) {
    let cancel = Arc::new(AtomicBool::new(false));
    let link = Link::open_with_timing(
        sim.clone(),
        cancel.clone(),
        Duration::from_millis(100),
        Duration::from_millis(2),
    )
    .expect("the simulated console answers");
    (link, cancel)
}

#[test]
fn presses_are_seen_and_a_cancel_stops_the_program() {
    let sim = Sim::new();
    sim.play(program());
    let (mut link, cancel) = open(&sim);
    let mut seen = Vec::new();
    pads::watch(&mut link, &cancel, &mut |ports| {
        let [first, second] = ports.expect("a complete reply");
        assert_eq!(second, Port::Empty);
        seen.push(first.to_string());
        match seen.len() {
            1 => sim.poke(DATA + 6, &[0xfb]),
            2 => sim.poke(DATA + 6, &[0xff]),
            _ => cancel.store(true, Ordering::SeqCst),
        }
    })
    .unwrap();
    assert_eq!(
        seen,
        [
            "digital pad, nothing pressed",
            "digital pad, A",
            "digital pad, nothing pressed"
        ]
    );
    assert!(!sim.running());
    assert!(cancel.load(Ordering::SeqCst), "the flag is left set");
    sim.assert_idle();
}

#[test]
fn an_incomplete_reply_is_passed_on_as_no_data() {
    let sim = Sim::new();
    sim.play(Program {
        data: [0; 36],
        ..program()
    });
    let (mut link, cancel) = open(&sim);
    pads::watch(&mut link, &cancel, &mut |ports| {
        assert_eq!(ports, None);
        cancel.store(true, Ordering::SeqCst);
    })
    .unwrap();
}

#[test]
fn a_wrong_signature_stops_the_program() {
    let sim = Sim::new();
    sim.play(Program {
        signature: 7,
        ..program()
    });
    let (mut link, cancel) = open(&sim);
    let failure = pads::watch(&mut link, &cancel, &mut |_| {}).unwrap_err();
    assert!(matches!(failure, Failure::Signature(7)), "{failure:?}");
    assert!(!sim.running());
}

#[test]
fn a_program_that_ended_by_itself_is_reported() {
    let sim = Sim::new();
    sim.play(program());
    let (mut link, cancel) = open(&sim);
    let failure = pads::watch(&mut link, &cancel, &mut |_| sim.poke(EXIT, b"END!")).unwrap_err();
    assert!(matches!(failure, Failure::Ended), "{failure:?}");
    assert_eq!(sim.peek(STOP, 4), [0; 4], "it needs no stop flag");
}

#[test]
fn a_program_that_does_not_confirm_its_stop_is_reported() {
    let sim = Sim::new();
    sim.play(Program {
        exit_marker: None,
        ..program()
    });
    let (mut link, cancel) = open(&sim);
    let failure = pads::watch(&mut link, &cancel, &mut |_| {
        cancel.store(true, Ordering::SeqCst);
    })
    .unwrap_err();
    assert!(matches!(failure, Failure::StillRunning), "{failure:?}");
}

#[test]
fn a_cancel_before_the_start_and_a_lost_link_are_errors() {
    let sim = Sim::new();
    sim.play(program());
    let (mut link, cancel) = open(&sim);
    cancel.store(true, Ordering::SeqCst);
    let failure = pads::watch(&mut link, &cancel, &mut |_| {}).unwrap_err();
    assert!(matches!(failure, Failure::Link(Error::Cancelled)));
    assert!(sim.calls().is_empty());

    cancel.store(false, Ordering::SeqCst);
    let failure = pads::watch(&mut link, &cancel, &mut |_| sim.fault(0, Fault::Drop)).unwrap_err();
    assert!(
        matches!(failure, Failure::Link(Error::NoAnswer { .. })),
        "{failure:?}"
    );
}
