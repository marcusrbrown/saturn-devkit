//! The steps of `saturn test`: load the built-in test program, watch it work and
//! tell it to stop. The program is `saturn/test.s`.

use std::fmt;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use crate::link::{Error, Link};
use crate::program::{self, EXIT_MARKER};

const PROGRAM: &[u8] = include_bytes!("../saturn/test.prg");
const SIGNATURE: u32 = u32::from_be_bytes(*b"TEST");

/// How long the tint stays on the screen for someone to see it.
pub const VISIBLE: Duration = Duration::from_secs(4);

/// One step of the test, in the order they run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    ClearStatus,
    Start,
    Signature,
    CounterRises,
    SetStop,
    ExitMarker,
    CounterStops,
    MenuAnswers,
}

impl fmt::Display for Step {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::ClearStatus => "clear the status block",
            Self::Start => "load and start the program",
            Self::Signature => "signature is TEST",
            Self::CounterRises => "counter rises",
            Self::SetStop => "set the stop flag",
            Self::ExitMarker => "exit marker is END!",
            Self::CounterStops => "counter has stopped",
            Self::MenuAnswers => "menu answers a boot ROM read",
        })
    }
}

/// What was wrong in the step that failed.
#[derive(Debug)]
pub enum Cause {
    Link(Error),
    Signature(u32),
    CounterStill { first: u32, second: u32 },
    NoExitMarker(u32),
    CounterMoving { first: u32, second: u32 },
}

impl fmt::Display for Cause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Link(error) => error.fmt(f),
            Self::Signature(seen) => write!(
                f,
                "the signature is 0x{seen:08X}, not 0x{SIGNATURE:08X} (TEST), \
                 so the program did not start as expected"
            ),
            Self::CounterStill { first, second } => write!(
                f,
                "the program's counter did not rise: 0x{first:08X}, then 0x{second:08X}"
            ),
            Self::NoExitMarker(seen) => write!(
                f,
                "the exit marker is 0x{seen:08X}, not 0x{EXIT_MARKER:08X} (END!), \
                 so the program did not confirm that it stopped"
            ),
            Self::CounterMoving { first, second } => write!(
                f,
                "the program's counter still changes after the stop: \
                 0x{first:08X}, then 0x{second:08X}"
            ),
        }
    }
}

impl From<Error> for Cause {
    fn from(error: Error) -> Self {
        Self::Link(error)
    }
}

/// The step that failed, and why.
#[derive(Debug)]
pub struct Failure {
    pub step: Step,
    pub cause: Cause,
    /// The program may be running, and the stop flag could not be set.
    pub stop_not_set: bool,
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "test step \"{}\" failed: {}", self.step, self.cause)?;
        if self.stop_not_set {
            f.write_str(
                ". The test program may still be running; it ends by itself after about a minute",
            )?;
        }
        Ok(())
    }
}

impl std::error::Error for Failure {}

/// Runs the test and calls `passed` after each step that succeeds. `cancel` is
/// the flag that `link` was opened with. The program runs for `visible`, normally
/// [`VISIBLE`], before it is told to stop.
///
/// After a failure with the program running, the stop flag is set if the link is
/// still usable, even when the failure was a cancel.
pub fn run<S: Read + Write>(
    link: &mut Link<S>,
    cancel: &AtomicBool,
    visible: Duration,
    passed: &mut dyn FnMut(Step),
) -> Result<(), Failure> {
    let mut step = Step::ClearStatus;
    steps(link, cancel, visible, &mut step, passed).map_err(|cause| {
        let may_be_running = match step {
            Step::Start => matches!(cause, Cause::Link(Error::MayHaveStarted { .. })),
            Step::Signature | Step::CounterRises | Step::SetStop => true,
            _ => false,
        };
        let stop_not_set =
            may_be_running && program::despite_cancel(cancel, || program::set_stop(link)).is_err();
        Failure {
            step,
            cause,
            stop_not_set,
        }
    })
}

/// Runs the steps, leaving `step` at the one that failed.
fn steps<S: Read + Write>(
    link: &mut Link<S>,
    cancel: &AtomicBool,
    visible: Duration,
    step: &mut Step,
    passed: &mut dyn FnMut(Step),
) -> Result<(), Cause> {
    let mut advance = |step: &mut Step, next| {
        passed(*step);
        *step = next;
    };

    program::clear_status(link)?;
    advance(step, Step::Start);

    program::start(link, PROGRAM)?;
    advance(step, Step::Signature);

    let signature = program::status(link, 2)?[0];
    if signature != SIGNATURE {
        return Err(Cause::Signature(signature));
    }
    advance(step, Step::CounterRises);

    let first = counter(link)?;
    let shown = Instant::now();
    while shown.elapsed() < visible && !cancel.load(Ordering::SeqCst) {
        thread::sleep(Duration::from_millis(10));
    }
    let second = counter(link)?;
    if second <= first {
        return Err(Cause::CounterStill { first, second });
    }
    advance(step, Step::SetStop);

    program::set_stop(link)?;
    advance(step, Step::ExitMarker);

    let marker = program::wait_for_exit(link)?;
    if marker != EXIT_MARKER {
        return Err(Cause::NoExitMarker(marker));
    }
    advance(step, Step::CounterStops);

    let (first, second) = (counter(link)?, counter(link)?);
    if second != first {
        return Err(Cause::CounterMoving { first, second });
    }
    advance(step, Step::MenuAnswers);

    link.read(0, 16, &mut |_| {})?;
    passed(*step);
    Ok(())
}

/// The loop counter. An 8-byte read asks for each half in its own packet, so the
/// program cannot change the counter partway through it.
fn counter<S: Read + Write>(link: &mut Link<S>) -> Result<u32, Error> {
    Ok(program::status(link, 2)?[1])
}
