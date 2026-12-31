//! The connection to the Saturn.
//!
//! A read is open from its first packet to its closing packet. Opening a second
//! read, or closing when none is open, jams the link until the console is turned
//! off and on. So every read is closed while the link still answers, and nothing
//! more is sent once the state of the link is unknown.

use std::fmt;
use std::io::{self, Read, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::memory::{self, RangeError};
use crate::packet::{self, Corruption, MAX_DATA, ReadStep, Rejected, Request, WriteKind};

/// The uncached view. A write through the cached view would change the copy of
/// the boot ROM in the CPU's cache.
const BOOT_ROM: u32 = 0x2000_0000;
/// The time from sending a packet to having its whole reply.
const REPLY_DEADLINE: Duration = Duration::from_secs(2);
/// The input counts as empty once nothing has arrived for this long.
const QUIET: Duration = Duration::from_millis(50);
/// Enough zero bytes to complete the longest packet.
const CLEARING: [u8; 200] = [0; 200];

/// Why a connection call failed.
#[derive(Debug)]
pub enum Error {
    /// The range is not allowed. Nothing was sent.
    Refused(RangeError),
    /// The whole reply did not arrive in time. The link state is unknown.
    NoAnswer { address: u32 },
    /// A whole reply arrived but failed its checks. The link stays usable.
    Corrupted { address: u32, problem: Corruption },
    /// The DataLink answered with an error. The link state is unknown.
    ErrorReply { address: u32 },
    /// The cancel flag was set.
    Cancelled,
    /// The packet that starts the program was not confirmed. It is not resent.
    MayHaveStarted { address: u32, cause: Box<Error> },
    /// Loading stopped before the packet that starts the program.
    NotStarted(Box<Error>),
    /// An earlier failure left the link state unknown. Nothing was sent.
    Closed,
    /// The stream failed. The link state is unknown.
    Io(io::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused(range) => range.fmt(f),
            Self::NoAnswer { address } => write!(
                f,
                "no complete answer from the Saturn (packet for 0x{address:08X}). \
                 Check that the Saturn is on and showing the Action Replay menu. \
                 If it still does not answer, turn the console off and on; Reset is not enough"
            ),
            Self::Corrupted { address, problem } => write!(
                f,
                "the reply for 0x{address:08X} arrived damaged ({problem}). \
                 Try again; if it keeps happening, check the cables"
            ),
            Self::ErrorReply { address } => write!(
                f,
                "the DataLink reported an error for 0x{address:08X}. \
                 Turn the console off and on before trying again"
            ),
            Self::Cancelled => f.write_str("cancelled"),
            Self::MayHaveStarted { address, cause } => write!(
                f,
                "the program at 0x{address:08X} may have started: the packet that starts it \
                 was not confirmed, and it was not sent again. \
                 Check the television. Cause: {cause}"
            ),
            Self::NotStarted(cause) => write!(f, "the program was not started: {cause}"),
            Self::Closed => f.write_str(
                "an earlier failure left the link in an unknown state, so nothing more is sent; \
                 turn the console off and on, then try again",
            ),
            Self::Io(error) => write!(
                f,
                "the serial port failed: {error}. \
                 Check the USB cable, then turn the console off and on"
            ),
        }
    }
}

impl std::error::Error for Error {}

impl From<RangeError> for Error {
    fn from(range: RangeError) -> Self {
        Self::Refused(range)
    }
}

/// A connection to a Saturn through a DataLink.
///
/// # The stream
///
/// A `read` on the stream must return within a short time even when nothing
/// arrives, with `Ok(0)` or a `TimedOut` or `WouldBlock` error. A `write` must
/// return within a short time too. The reply deadline is checked only between
/// calls, so a stream that blocks makes the connection block. `Interrupted` is
/// retried. Any other error ends the connection.
pub struct Link<S> {
    stream: S,
    cancel: Arc<AtomicBool>,
    reply_deadline: Duration,
    quiet: Duration,
    /// Set when the state of the link is unknown.
    lost: bool,
}

impl<S: Read + Write> Link<S> {
    /// Clears what an earlier run may have left, then checks that the Saturn
    /// answers a one-byte write to the boot ROM, which changes nothing.
    ///
    /// Setting `cancel` makes calls on this connection stop between packets with
    /// the link left usable. The connection never clears the flag.
    pub fn open(stream: S, cancel: Arc<AtomicBool>) -> Result<Self, Error> {
        Self::open_with_timing(stream, cancel, REPLY_DEADLINE, QUIET)
    }

    /// [`Link::open`] with shorter waits, for tests.
    #[doc(hidden)]
    pub fn open_with_timing(
        stream: S,
        cancel: Arc<AtomicBool>,
        reply_deadline: Duration,
        quiet: Duration,
    ) -> Result<Self, Error> {
        let mut link = Self {
            stream,
            cancel,
            reply_deadline,
            quiet,
            lost: false,
        };
        // The box waits for the rest of a cut-off packet. Zeros complete it with a
        // bad sum, and the box ignores zeros between packets.
        link.send(&CLEARING, Instant::now() + reply_deadline)
            .map_err(Error::Io)?;
        link.drain()?;
        // When the Saturn is off, the box holds this packet and the Saturn takes it
        // when it is turned on. A read packet would then open a read that nobody
        // closes. A write is complete in itself, and the boot ROM ignores it.
        link.check_cancel()?;
        let request = Request::write(WriteKind::Store, BOOT_ROM, &[0]).expect("1 byte");
        link.exchange(&request)?;
        Ok(link)
    }

    /// Reads `count` bytes. `progress` gets the number of bytes read so far.
    pub fn read(
        &mut self,
        address: u32,
        count: usize,
        progress: &mut dyn FnMut(usize),
    ) -> Result<Vec<u8>, Error> {
        memory::check_read(address, count)?;
        self.check_usable()?;
        self.check_cancel()?;

        // A first packet, middle packets as needed and a closing packet. A 1-byte
        // read asks for the same address twice.
        let at = |taken: usize| address + taken.min(count - 1) as u32;
        let mut data = Vec::new();
        let mut step = ReadStep::First;
        let mut length = (count / 2).clamp(1, MAX_DATA);
        loop {
            let request = Request::read(step, at(data.len()), length).expect("1 to 191 bytes");
            match self.exchange(&request) {
                Ok(bytes) => data.extend(bytes),
                Err(error @ Error::Corrupted { .. }) if step != ReadStep::Last => {
                    self.close_read(at(data.len() + length))?;
                    return Err(error);
                }
                Err(error) => return Err(error),
            }
            progress(data.len().min(count));

            if step == ReadStep::Last {
                // Only a 1-byte read has a byte to spare: keep the newer one.
                data.drain(..data.len() - count);
                return Ok(data);
            }
            if let Err(cancelled) = self.check_cancel() {
                self.close_read(at(data.len()))?;
                return Err(cancelled);
            }
            let left = count - data.len().min(count - 1);
            length = left.min(MAX_DATA);
            step = if left <= MAX_DATA {
                ReadStep::Last
            } else {
                ReadStep::Middle
            };
        }
    }

    /// Writes `data`. `progress` gets the number of bytes written so far.
    pub fn write(
        &mut self,
        address: u32,
        data: &[u8],
        progress: &mut dyn FnMut(usize),
    ) -> Result<(), Error> {
        memory::check_write(address, data.len())?;
        self.check_usable()?;
        self.store(address, data, progress)
    }

    /// Loads `program` at `address` and calls it. `progress` gets the number of
    /// bytes loaded so far.
    ///
    /// The reply arrives when the program starts, not when it returns. A program
    /// that does not answer the link itself makes later reads fail and can leave
    /// the console needing to be turned off and on.
    pub fn run(
        &mut self,
        address: u32,
        program: &[u8],
        progress: &mut dyn FnMut(usize),
    ) -> Result<(), Error> {
        memory::check_program(address, program.len())?;
        self.check_usable()?;

        // The start of the program goes last, in the packet that also calls it.
        let (head, tail) = program.split_at(program.len().min(MAX_DATA));
        self.store(address + head.len() as u32, tail, progress)
            .and_then(|()| self.check_cancel())
            .map_err(|cause| Error::NotStarted(Box::new(cause)))?;

        let request = Request::write(WriteKind::Run, address, head).expect("1 to 191 bytes");
        self.exchange(&request)
            .map_err(|cause| Error::MayHaveStarted {
                address,
                cause: Box::new(cause),
            })?;
        progress(program.len());
        Ok(())
    }

    fn store(
        &mut self,
        mut address: u32,
        data: &[u8],
        progress: &mut dyn FnMut(usize),
    ) -> Result<(), Error> {
        let mut written = 0;
        for chunk in data.chunks(MAX_DATA) {
            self.check_cancel()?;
            let request = Request::write(WriteKind::Store, address, chunk).expect("1 to 191 bytes");
            self.exchange(&request)?;
            address += chunk.len() as u32;
            written += chunk.len();
            progress(written);
        }
        Ok(())
    }

    /// Closes the open read with a 1-byte packet. A damaged reply still shows
    /// that the read is closed.
    fn close_read(&mut self, address: u32) -> Result<(), Error> {
        let request = Request::read(ReadStep::Last, address, 1).expect("1 byte");
        match self.exchange(&request) {
            Ok(_) | Err(Error::Corrupted { .. }) => Ok(()),
            Err(error) => Err(error),
        }
    }

    /// Sends one packet and returns the data of its reply. After a whole but
    /// damaged reply the link is still usable. After any other failure it is not.
    fn exchange(&mut self, request: &Request) -> Result<Vec<u8>, Error> {
        let address = request.address();
        let mut reply = vec![0; request.reply_len()];
        let deadline = Instant::now() + self.reply_deadline;
        let received = self
            .send(&request.encode(), deadline)
            .and_then(|()| self.receive(&mut reply, deadline))
            .map_err(|error| self.lose(Error::Io(error)))?;

        if received < reply.len() {
            let error = if packet::is_error_reply(&reply[..received]) {
                Error::ErrorReply { address }
            } else {
                Error::NoAnswer { address }
            };
            return Err(self.lose(error));
        }
        match request.decode(&reply) {
            Ok(data) => Ok(data.to_vec()),
            Err(Rejected::ErrorReply) => Err(self.lose(Error::ErrorReply { address })),
            Err(Rejected::Corrupted(problem)) => {
                self.drain()?;
                Err(Error::Corrupted { address, problem })
            }
        }
    }

    fn send(&mut self, packet: &[u8], deadline: Instant) -> io::Result<()> {
        let mut sent = 0;
        loop {
            let step = if sent < packet.len() {
                self.stream.write(&packet[sent..]).map(|length| {
                    sent += length;
                    false
                })
            } else {
                self.stream.flush().map(|()| true)
            };
            match step {
                Ok(true) => return Ok(()),
                Err(error) if !is_nothing_yet(&error) => return Err(error),
                _ if Instant::now() >= deadline => {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "the port stopped accepting data",
                    ));
                }
                _ => {}
            }
        }
    }

    /// Fills `reply` until it is complete or the deadline passes, and returns
    /// the number of bytes that arrived.
    fn receive(&mut self, reply: &mut [u8], deadline: Instant) -> io::Result<usize> {
        let mut received = 0;
        while received < reply.len() {
            match self.stream.read(&mut reply[received..]) {
                Ok(length) => received += length,
                Err(error) if is_nothing_yet(&error) => {}
                Err(error) => return Err(error),
            }
            if Instant::now() >= deadline {
                break;
            }
        }
        Ok(received)
    }

    /// Discards input until it is quiet, for no longer than the reply deadline.
    fn drain(&mut self) -> Result<(), Error> {
        let started = Instant::now();
        let mut last_input = started;
        let mut discarded = [0; 256];
        while last_input.elapsed() < self.quiet && started.elapsed() < self.reply_deadline {
            match self.stream.read(&mut discarded) {
                Ok(0) => {}
                Ok(_) => last_input = Instant::now(),
                Err(error) if is_nothing_yet(&error) => {}
                Err(error) => return Err(self.lose(Error::Io(error))),
            }
        }
        Ok(())
    }

    fn lose(&mut self, error: Error) -> Error {
        self.lost = true;
        error
    }

    fn check_usable(&self) -> Result<(), Error> {
        if self.lost {
            Err(Error::Closed)
        } else {
            Ok(())
        }
    }

    fn check_cancel(&self) -> Result<(), Error> {
        if self.cancel.load(Ordering::SeqCst) {
            Err(Error::Cancelled)
        } else {
            Ok(())
        }
    }
}

/// Errors that only mean that nothing happened yet.
fn is_nothing_yet(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
    )
}
