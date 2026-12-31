mod support;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use saturn_devkit::selftest::{self, Cause, Failure, Step};
use saturn_devkit::{Error, Link};
use support::{COUNTER, EXIT, Fault, PROGRAM, Program, RUN, STATUS, STOP, Sim, WRITE};

const DEADLINE: Duration = Duration::from_millis(100);
const QUIET: Duration = Duration::from_millis(2);
const VISIBLE: Duration = Duration::from_millis(60);

const STEPS: [Step; 8] = [
    Step::ClearStatus,
    Step::Start,
    Step::Signature,
    Step::CounterRises,
    Step::SetStop,
    Step::ExitMarker,
    Step::CounterStops,
    Step::MenuAnswers,
];

/// Packets that open the connection.
const OPENING: usize = 1;
// Packets after the connection is open, counted from 0.
const CLEAR_PACKET: usize = 2;
const RUN_PACKET: usize = 3;
const SIGNATURE_PACKET: usize = 4;
const SAMPLE_PACKET: usize = 6;
const STOP_PACKET: usize = 10;
const EXIT_PACKET: usize = 11;

fn console(program: Program) -> Sim {
    let sim = Sim::new();
    sim.play(program);
    sim
}

struct Outcome {
    result: Result<(), Failure>,
    passed: Vec<Step>,
    cancel: Arc<AtomicBool>,
    link: Link<Sim>,
}

/// Runs the test, with `after` called as each step passes.
fn test_with(
    sim: &Sim,
    faults: &[(usize, Fault)],
    mut after: impl FnMut(Step, &AtomicBool),
) -> Outcome {
    let cancel = Arc::new(AtomicBool::new(false));
    let mut link = Link::open_with_timing(sim.clone(), cancel.clone(), DEADLINE, QUIET)
        .expect("the simulated console answers");
    for &(ahead, fault) in faults {
        sim.fault(ahead, fault);
    }
    let mut passed = Vec::new();
    let result = selftest::run(&mut link, &cancel, VISIBLE, &mut |step| {
        passed.push(step);
        after(step, &cancel);
    });
    assert!(!sim.clear_faults(), "a fault was never reached");
    Outcome {
        result,
        passed,
        cancel,
        link,
    }
}

fn test(sim: &Sim) -> Outcome {
    test_with(sim, &[], |_, _| {})
}

/// The failure of a run that stopped at `step`, with every earlier step passed.
#[track_caller]
fn failed_at(outcome: &Outcome, step: Step) -> &Failure {
    let failure = outcome.result.as_ref().expect_err("the test passed");
    assert_eq!(failure.step, step, "{failure}");
    let before = STEPS.iter().position(|&s| s == step).unwrap();
    assert_eq!(outcome.passed, STEPS[..before]);
    let text = failure.to_string();
    assert!(text.contains(&format!("\"{step}\"")), "{text}");
    failure
}

fn stop_writes(sim: &Sim) -> usize {
    sim.packets()
        .iter()
        .filter(|p| p.opcode == WRITE && p.address == STOP)
        .count()
}

/// The program was told to stop, once, and has returned.
#[track_caller]
fn assert_stopped(sim: &Sim) {
    assert_eq!(stop_writes(sim), 1);
    assert_ne!(sim.peek(STOP, 4), [0; 4]);
    assert!(!sim.running());
    sim.assert_idle();
}

#[test]
fn every_step_passes_against_a_console_that_plays_the_program() {
    let sim = console(Program::default());
    let outcome = test(&sim);
    assert!(outcome.result.is_ok(), "{:?}", outcome.result);
    assert_eq!(outcome.passed, STEPS);
    assert_eq!(sim.calls(), [PROGRAM]);
    let image = include_bytes!("../saturn/test.prg");
    assert_eq!(sim.peek(PROGRAM, image.len()), image);
    assert_eq!(stop_writes(&sim), 1);
    assert!(!sim.running());
    sim.assert_idle();
}

#[test]
fn the_status_block_is_cleared_before_the_program_is_loaded() {
    let sim = console(Program::default());
    sim.poke(STATUS, &[0xEE; 0x44]);
    assert!(test(&sim).result.is_ok());
    let first = sim.packets().split_off(OPENING).remove(CLEAR_PACKET);
    assert_eq!((first.opcode, first.address), (WRITE, STATUS));
    assert_eq!(first.data, [0; 0x40]);
    assert_eq!(sim.peek(STATUS + 0x10, 0x30), [0; 0x30]);
    assert_eq!(sim.peek(STATUS + 0x40, 4), [0xEE; 4]);
}

#[test]
fn old_values_from_an_earlier_run_cannot_pass() {
    // A console where the program never starts, holding a finished run's block.
    let sim = Sim::new();
    sim.poke(STATUS, b"TEST");
    sim.poke(COUNTER, &1234u32.to_be_bytes());
    sim.poke(STOP, &1u32.to_be_bytes());
    sim.poke(EXIT, b"END!");
    let outcome = test(&sim);
    let failure = failed_at(&outcome, Step::Signature);
    assert!(matches!(failure.cause, Cause::Signature(0)), "{failure}");
}

#[test]
fn a_wrong_signature_names_its_step_and_stops_the_program() {
    let sim = console(Program {
        signature: 0xDEAD_BEEF,
        ..Program::default()
    });
    let outcome = test(&sim);
    let failure = failed_at(&outcome, Step::Signature);
    assert!(matches!(failure.cause, Cause::Signature(0xDEAD_BEEF)));
    assert!(failure.to_string().contains("0xDEADBEEF"), "{failure}");
    assert!(!failure.stop_not_set);
    assert_stopped(&sim);
}

#[test]
fn a_counter_that_does_not_move_names_its_step_and_stops_the_program() {
    let sim = console(Program {
        counter_start: 7,
        counter_step: 0,
        ..Program::default()
    });
    let outcome = test(&sim);
    let failure = failed_at(&outcome, Step::CounterRises);
    assert!(matches!(
        failure.cause,
        Cause::CounterStill {
            first: 7,
            second: 7
        }
    ));
    assert_stopped(&sim);
}

#[test]
fn a_counter_that_falls_is_not_rising() {
    let sim = console(Program {
        counter_start: 1000,
        counter_step: u32::MAX,
        ..Program::default()
    });
    let outcome = test(&sim);
    failed_at(&outcome, Step::CounterRises);
}

#[test]
fn the_counter_is_sampled_at_one_moment() {
    // The counter carries into its high half between some two packets.
    for counter_start in 0xFFF0..=0x1_0000 {
        let sim = console(Program {
            counter_start,
            ..Program::default()
        });
        let outcome = test(&sim);
        assert!(outcome.result.is_ok(), "{counter_start:#x}");
    }
}

#[test]
fn a_missing_exit_marker_names_its_step() {
    let sim = console(Program {
        exit_marker: None,
        ..Program::default()
    });
    let outcome = test(&sim);
    let failure = failed_at(&outcome, Step::ExitMarker);
    assert!(matches!(failure.cause, Cause::NoExitMarker(0)));
    assert!(failure.to_string().contains("END!"), "{failure}");
    assert_eq!(stop_writes(&sim), 1);
    sim.assert_idle();
}

#[test]
fn an_exit_marker_that_arrives_late_is_waited_for() {
    // The first looks at the status block find no marker.
    let sim = console(Program {
        exit_marker: None,
        ..Program::default()
    });
    let late = sim.clone();
    let writer = std::thread::spawn(move || {
        while stop_writes(&late) == 0 {
            std::thread::sleep(Duration::from_millis(1));
        }
        std::thread::sleep(Duration::from_millis(100));
        late.poke(EXIT, b"END!");
    });
    let outcome = test(&sim);
    writer.join().unwrap();
    assert!(outcome.result.is_ok(), "{:?}", outcome.result);
}

#[test]
fn a_counter_still_moving_after_the_stop_names_its_step() {
    let sim = console(Program {
        keeps_counting: true,
        ..Program::default()
    });
    let outcome = test(&sim);
    let failure = failed_at(&outcome, Step::CounterStops);
    assert!(matches!(
        failure.cause,
        Cause::CounterMoving { first, second } if first != second
    ));
    assert_eq!(stop_writes(&sim), 1);
}

#[test]
fn a_damaged_reply_after_the_start_sets_the_stop_flag() {
    for (packet, step) in [
        (SIGNATURE_PACKET, Step::Signature),
        (SAMPLE_PACKET, Step::CounterRises),
    ] {
        let sim = console(Program::default());
        let outcome = test_with(&sim, &[(packet, Fault::Flip(8))], |_, _| {});
        let failure = failed_at(&outcome, step);
        assert!(matches!(
            failure.cause,
            Cause::Link(Error::Corrupted { .. })
        ));
        assert!(!failure.stop_not_set);
        assert_stopped(&sim);
    }
}

#[test]
fn a_damaged_reply_to_the_run_packet_sets_the_stop_flag() {
    let sim = console(Program::default());
    let outcome = test_with(&sim, &[(RUN_PACKET, Fault::Flip(8))], |_, _| {});
    let failure = failed_at(&outcome, Step::Start);
    assert!(matches!(
        failure.cause,
        Cause::Link(Error::MayHaveStarted { .. })
    ));
    assert_stopped(&sim);
}

#[test]
fn a_damaged_reply_to_the_stop_flag_sets_it_again() {
    let sim = console(Program::default());
    let outcome = test_with(&sim, &[(STOP_PACKET, Fault::Flip(8))], |_, _| {});
    failed_at(&outcome, Step::SetStop);
    assert_eq!(stop_writes(&sim), 2);
    assert!(!sim.running());
}

#[test]
fn a_failure_before_the_start_does_not_set_the_stop_flag() {
    let sim = console(Program::default());
    let outcome = test_with(&sim, &[(CLEAR_PACKET, Fault::Flip(8))], |_, _| {});
    let failure = failed_at(&outcome, Step::ClearStatus);
    assert!(!failure.stop_not_set);
    assert!(sim.calls().is_empty());
    assert_eq!(stop_writes(&sim), 0);
}

#[test]
fn a_failure_after_the_program_returned_sends_nothing_more() {
    let sim = console(Program::default());
    let outcome = test_with(&sim, &[(EXIT_PACKET, Fault::Flip(8))], |_, _| {});
    failed_at(&outcome, Step::ExitMarker);
    assert_eq!(stop_writes(&sim), 1);
}

#[test]
fn a_silent_link_gets_nothing_more_and_says_the_program_may_run() {
    let sim = console(Program::default());
    let outcome = test_with(&sim, &[(SIGNATURE_PACKET, Fault::Drop)], |_, _| {});
    let failure = failed_at(&outcome, Step::Signature);
    assert!(matches!(failure.cause, Cause::Link(Error::NoAnswer { .. })));
    assert!(failure.stop_not_set);
    assert!(
        failure.to_string().contains("may still be running"),
        "{failure}"
    );
    assert_eq!(stop_writes(&sim), 0);
    assert_eq!(sim.packets().len(), OPENING + SIGNATURE_PACKET + 1);
}

#[test]
fn a_program_that_still_runs_is_stopped_before_another_is_loaded() {
    for signature in [*b"TEST", *b"PADS"].map(u32::from_be_bytes) {
        let sim = console(Program {
            signature,
            ..Program::default()
        });
        let cancel = Arc::new(AtomicBool::new(false));
        let mut link = Link::open_with_timing(sim.clone(), cancel, DEADLINE, QUIET).unwrap();
        link.run(PROGRAM, &[0; 4], &mut |_| {}).unwrap();
        assert!(sim.running());

        sim.play(Program::default());
        let earlier = sim.packet_count();
        test(&sim).result.unwrap();
        let packets = sim.packets().split_off(earlier);
        let place = |opcode, address| {
            packets
                .iter()
                .position(|packet| (packet.opcode, packet.address) == (opcode, address))
                .expect("the packet was sent")
        };
        assert!(place(WRITE, STOP) < place(WRITE, STATUS));
        assert!(place(WRITE, STATUS) < place(RUN, PROGRAM));
    }
}

#[test]
fn the_program_stays_visible_before_it_is_stopped() {
    let sim = console(Program::default());
    let mut signature = None;
    let mut counted = None;
    let outcome = test_with(&sim, &[], |step, _| match step {
        Step::Signature => signature = Some(Instant::now()),
        Step::CounterRises => counted = Some(Instant::now()),
        _ => {}
    });
    outcome.result.unwrap();
    assert!(counted.unwrap() - signature.unwrap() >= VISIBLE);
}

#[test]
fn cancelling_while_the_program_is_visible_stops_it_at_once() {
    let sim = console(Program::default());
    let cancel = Arc::new(AtomicBool::new(false));
    let mut link = Link::open_with_timing(sim.clone(), cancel.clone(), DEADLINE, QUIET).unwrap();
    let flag = cancel.clone();
    let started = Instant::now();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        flag.store(true, Ordering::SeqCst);
    });
    let failure =
        selftest::run(&mut link, &cancel, Duration::from_secs(30), &mut |_| {}).unwrap_err();
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(matches!(failure.cause, Cause::Link(Error::Cancelled)));
    assert!(!failure.stop_not_set);
}

#[test]
fn cancelling_after_the_start_still_stops_the_program() {
    for last_passed in [Step::Start, Step::Signature, Step::CounterRises] {
        let sim = console(Program::default());
        let mut outcome = test_with(&sim, &[], |step, cancel| {
            if step == last_passed {
                cancel.store(true, Ordering::SeqCst);
            }
        });
        let failure = outcome.result.as_ref().expect_err("cancelled");
        assert!(matches!(failure.cause, Cause::Link(Error::Cancelled)));
        assert!(!failure.stop_not_set);
        assert_stopped(&sim);
        // The caller's flag stays set.
        assert!(outcome.cancel.load(Ordering::SeqCst));
        assert!(matches!(
            outcome.link.read(0, 4, &mut |_| {}),
            Err(Error::Cancelled)
        ));
    }
}

#[test]
fn cancelling_before_the_start_sends_nothing() {
    let sim = console(Program::default());
    let outcome = test_with(&sim, &[], |step, cancel| {
        if step == Step::ClearStatus {
            cancel.store(true, Ordering::SeqCst);
        }
    });
    failed_at(&outcome, Step::Start);
    assert!(!sim.packets().iter().any(|p| p.opcode == RUN));
    assert_eq!(stop_writes(&sim), 0);
}

#[test]
fn the_last_step_needs_an_answer_to_a_boot_rom_read() {
    let sim = console(Program::default());
    let watched = sim.clone();
    let outcome = test_with(&sim, &[], |step, _| {
        if step == Step::CounterStops {
            watched.fault(0, Fault::Drop);
        }
    });
    failed_at(&outcome, Step::MenuAnswers);
    let last = sim.packets().pop().unwrap();
    assert!(last.address < 0x0008_0000, "{:#x}", last.address);
}
