//! What the built-in Saturn programs have in common. `saturn/README.md` gives
//! their memory layout.

use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use crate::link::{Error, Link};

pub(crate) const ADDRESS: u32 = 0x0601_4000;
/// The status block: signature, loop counter, stop flag, exit marker, then data
/// of the program's own.
pub(crate) const STATUS: u32 = 0x0601_5000;
const STOP: u32 = STATUS + 8;
const CLEARED: [u8; 0x40] = [0; 0x40];
pub(crate) const EXIT_MARKER: u32 = u32::from_be_bytes(*b"END!");
pub(crate) const TEST: u32 = u32::from_be_bytes(*b"TEST");
pub(crate) const PADS: u32 = u32::from_be_bytes(*b"PADS");

/// How long a program has to write its exit marker after the stop flag is set.
const EXIT_WAIT: Duration = Duration::from_secs(1);

/// Clears the status block. A built-in program that is still running is stopped
/// first: loading another over it would destroy the code that it returns to.
pub(crate) fn clear_status<S: Read + Write>(link: &mut Link<S>) -> Result<(), Error> {
    let words = status(link, 4)?;
    if [TEST, PADS].contains(&words[0]) && words[3] != EXIT_MARKER {
        // A running program answers at once. Without an answer, these are only old
        // values in memory.
        set_stop(link)?;
        wait_for_exit(link)?;
    }
    link.write(STATUS, &CLEARED, &mut |_| {})
}

pub(crate) fn start<S: Read + Write>(link: &mut Link<S>, image: &[u8]) -> Result<(), Error> {
    link.run(ADDRESS, image, &mut |_| {})
}

pub(crate) fn set_stop<S: Read + Write>(link: &mut Link<S>) -> Result<(), Error> {
    link.write(STOP, &1u32.to_be_bytes(), &mut |_| {})
}

/// The first `count` words of the status block. `count` is even, so that no word
/// is split between two packets.
pub(crate) fn status<S: Read + Write>(link: &mut Link<S>, count: usize) -> Result<Vec<u32>, Error> {
    let bytes = link.read(STATUS, count * 4, &mut |_| {})?;
    Ok(bytes
        .chunks_exact(4)
        .map(|word| u32::from_be_bytes([word[0], word[1], word[2], word[3]]))
        .collect())
}

/// Waits a short time for the exit marker, and returns the last value seen.
pub(crate) fn wait_for_exit<S: Read + Write>(link: &mut Link<S>) -> Result<u32, Error> {
    let waiting = Instant::now();
    loop {
        let marker = status(link, 4)?[3];
        if marker == EXIT_MARKER || waiting.elapsed() >= EXIT_WAIT {
            return Ok(marker);
        }
        thread::sleep(Duration::from_millis(10));
    }
}

/// Runs `action` with the cancel flag lifted, so that a cancel does not keep a
/// program running. If another cancel interrupts it, it runs again.
pub(crate) fn despite_cancel<T>(
    cancel: &AtomicBool,
    mut action: impl FnMut() -> Result<T, Error>,
) -> Result<T, Error> {
    let mut cancelled = false;
    loop {
        cancelled |= cancel.swap(false, Ordering::SeqCst);
        let result = action();
        if !matches!(result, Err(Error::Cancelled)) {
            cancel.fetch_or(cancelled, Ordering::SeqCst);
            return result;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_cancel_does_not_skip_the_action() {
        for before in [false, true] {
            let cancel = AtomicBool::new(before);
            let mut attempts = 0;
            let result = despite_cancel(&cancel, || {
                attempts += 1;
                if attempts < 3 {
                    cancel.store(true, Ordering::SeqCst);
                    return Err(Error::Cancelled);
                }
                Ok(attempts)
            });
            assert_eq!(result.unwrap(), 3);
            assert!(cancel.load(Ordering::SeqCst), "the flag is left set");
        }
        let cancel = AtomicBool::new(false);
        despite_cancel(&cancel, || Ok(())).unwrap();
        assert!(!cancel.load(Ordering::SeqCst));
    }
}
