//! A simulated DataLink box and Saturn that behave as measured in `docs/datalink.md`.
//!
//! [`Sim`] is the byte stream. Clones share one console, so a test can keep a
//! handle while a connection owns another.

// Each test file uses its own part of this module.
#![allow(dead_code)]

use std::collections::{HashMap, VecDeque};
use std::io::{self, Read, Write};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

pub const FIRST: u8 = 0x01;
pub const MIDDLE: u8 = 0x11;
pub const LAST: u8 = 0x21;
pub const WRITE: u8 = 0x09;
pub const RUN: u8 = 0x19;

/// A packet with a good sum, as the box received it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Packet {
    pub opcode: u8,
    pub address: u32,
    pub count: u8,
    pub data: Vec<u8>,
}

/// Something that goes wrong with the reply to one packet.
#[derive(Debug, Clone, Copy)]
pub enum Fault {
    /// Flip the lowest bit of one reply byte.
    Flip(usize),
    /// Send only this many reply bytes.
    Truncate(usize),
    /// Send no reply.
    Drop,
    /// Send an error reply and do not carry out the packet.
    ErrorReply,
    /// Send this many junk bytes ahead of the reply.
    Junk(usize),
    /// Deliver the reply one byte per read, pausing before each.
    Dribble(Duration),
    /// Fail the next read with this kind of error. The reply stays queued.
    ReadFails(io::ErrorKind),
}

/// Where the test program is loaded and keeps its status block.
pub const PROGRAM: u32 = 0x0601_4000;
pub const STATUS: u32 = 0x0601_5000;
pub const COUNTER: u32 = STATUS + 4;
pub const STOP: u32 = STATUS + 8;
pub const EXIT: u32 = STATUS + 12;
pub const DATA: u32 = STATUS + 16;

/// What the simulated console does once the program at [`PROGRAM`] is started.
/// The program runs between packets: it counts, and leaves when the stop flag is
/// set.
#[derive(Debug, Clone, Copy)]
pub struct Program {
    pub signature: u32,
    pub counter_start: u32,
    pub counter_step: u32,
    pub exit_marker: Option<u32>,
    /// Keep counting after writing the exit marker.
    pub keeps_counting: bool,
    /// What the program puts behind the four common words of its status block.
    pub data: [u8; 36],
}

impl Default for Program {
    /// What `saturn/test.s` does.
    fn default() -> Self {
        Self {
            signature: u32::from_be_bytes(*b"TEST"),
            counter_start: 0,
            counter_step: 1,
            exit_marker: Some(u32::from_be_bytes(*b"END!")),
            keeps_counting: false,
            data: [0; 36],
        }
    }
}

#[derive(Default)]
struct Console {
    incoming: Vec<u8>,
    outgoing: VecDeque<u8>,
    memory: HashMap<u32, u8>,
    packets: Vec<Packet>,
    calls: Vec<u32>,
    faults: HashMap<usize, Fault>,
    read_open: bool,
    jammed: bool,
    bytes_received: usize,
    dribble: Option<Duration>,
    read_failure: Option<io::ErrorKind>,
    idle: Option<io::ErrorKind>,
    write_step: Option<usize>,
    write_stalled: bool,
    program: Option<Program>,
    running: bool,
    off: bool,
    /// The packet that the box holds until the Saturn takes it.
    held: Option<Packet>,
}

#[derive(Clone)]
pub struct Sim(Arc<Mutex<Console>>);

impl Default for Sim {
    fn default() -> Self {
        Self::new()
    }
}

impl Sim {
    pub fn new() -> Self {
        Self(Arc::new(Mutex::new(Console {
            idle: Some(io::ErrorKind::TimedOut),
            ..Console::default()
        })))
    }

    fn console(&self) -> MutexGuard<'_, Console> {
        self.0.lock().unwrap()
    }

    /// Every packet the box accepted, in order.
    pub fn packets(&self) -> Vec<Packet> {
        self.console().packets.clone()
    }

    pub fn packet_count(&self) -> usize {
        self.console().packets.len()
    }

    /// The addresses that write-and-run packets called.
    pub fn calls(&self) -> Vec<u32> {
        self.console().calls.clone()
    }

    pub fn bytes_received(&self) -> usize {
        self.console().bytes_received
    }

    /// Plays `program` when a write-and-run packet calls [`PROGRAM`]. Without
    /// this, the call returns at once.
    pub fn play(&self, program: Program) {
        self.console().program = Some(program);
    }

    /// Whether the played program has not returned.
    pub fn running(&self) -> bool {
        self.console().running
    }

    /// Turns the Saturn off. The box takes one packet and holds it.
    pub fn turn_off(&self) {
        let mut console = self.console();
        console.off = true;
        console.read_open = false;
        console.jammed = false;
        console.running = false;
    }

    /// Turns the Saturn on. It carries out the packet that the box holds, and
    /// nobody hears the reply.
    pub fn turn_on(&self) {
        let mut console = self.console();
        console.off = false;
        if let Some(packet) = console.held.take() {
            let _ = console.carry_out(&packet);
        }
    }

    pub fn jammed(&self) -> bool {
        self.console().jammed
    }

    pub fn read_open(&self) -> bool {
        self.console().read_open
    }

    /// Fails the test unless the console is healthy with no read open.
    #[track_caller]
    pub fn assert_idle(&self) {
        assert!(!self.jammed(), "the console is jammed");
        assert!(!self.read_open(), "a read was left open");
    }

    /// Applies `fault` to the reply of the packet `ahead` places after the last one.
    pub fn fault(&self, ahead: usize, fault: Fault) {
        let mut console = self.console();
        let number = console.packets.len() + ahead;
        console.faults.insert(number, fault);
    }

    /// Forgets faults that no packet has reached, and says whether there were any.
    pub fn clear_faults(&self) -> bool {
        let mut console = self.console();
        let unused = !console.faults.is_empty();
        console.faults.clear();
        unused
    }

    /// What an idle read returns: `None` for `Ok(0)`, or an error of this kind.
    pub fn set_idle(&self, idle: Option<io::ErrorKind>) {
        self.console().idle = idle;
    }

    /// Makes writes take at most `step` bytes, with a timeout before each.
    pub fn set_write_step(&self, step: usize) {
        self.console().write_step = Some(step);
    }

    /// Queues bytes for the host, as leftovers in its input.
    pub fn queue_input(&self, bytes: &[u8]) {
        self.console().outgoing.extend(bytes);
    }

    pub fn peek(&self, address: u32, count: usize) -> Vec<u8> {
        let console = self.console();
        (0..count)
            .map(|offset| console.byte(address + offset as u32))
            .collect()
    }

    pub fn poke(&self, address: u32, data: &[u8]) {
        self.console().store(address, data);
    }

    /// The cached-view addresses that have been stored to, in order.
    pub fn stored_addresses(&self) -> Vec<u32> {
        let mut addresses: Vec<u32> = self.console().memory.keys().copied().collect();
        addresses.sort_unstable();
        addresses
    }
}

/// The cached and uncached views reach the same memory.
fn cached(address: u32) -> u32 {
    if address >> 28 == 2 {
        address - 0x2000_0000
    } else {
        address
    }
}

fn sum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0, |sum, byte| sum.wrapping_add(*byte))
}

fn reply(opcode: u8, address: u32, count: u8, data: &[u8]) -> Vec<u8> {
    let mut reply = vec![0xA5, 7 + data.len() as u8, opcode];
    reply.extend(address.to_be_bytes());
    reply.push(count);
    reply.extend(data);
    reply.push(sum(&reply[1..]));
    reply
}

impl Console {
    /// Unwritten memory is zero, except for a pattern in the boot ROM.
    fn byte(&self, address: u32) -> u8 {
        let address = cached(address);
        match self.memory.get(&address) {
            Some(byte) => *byte,
            None if address < 0x0008_0000 => (address ^ (address >> 8)) as u8,
            None => 0,
        }
    }

    /// The boot ROM ignores writes, but a write through the cached view changes the
    /// copy in the CPU's cache, which later reads return.
    fn store(&mut self, address: u32, data: &[u8]) {
        for (offset, byte) in data.iter().enumerate() {
            let address = address + offset as u32;
            if !(0x2000_0000..0x2008_0000).contains(&address) {
                self.memory.insert(cached(address), *byte);
            }
        }
    }

    /// The box collects a whole packet before it looks at it.
    fn accept(&mut self, byte: u8) {
        self.bytes_received += 1;
        if self.incoming.is_empty() && byte != 0x5A {
            return;
        }
        self.incoming.push(byte);
        if self.incoming.len() >= 2 && self.incoming.len() == usize::from(self.incoming[1]) + 2 {
            let raw = std::mem::take(&mut self.incoming);
            self.handle(&raw);
        }
    }

    fn handle(&mut self, raw: &[u8]) {
        let end = raw.len() - 1;
        if raw[1] < 7 || sum(&raw[1..end]) != raw[end] {
            return;
        }
        let packet = Packet {
            opcode: raw[2],
            address: u32::from_be_bytes([raw[3], raw[4], raw[5], raw[6]]),
            count: raw[7],
            data: raw[8..end].to_vec(),
        };
        let number = self.packets.len();
        self.packets.push(packet.clone());
        if self.jammed {
            return;
        }
        if self.off {
            self.held.get_or_insert(packet);
            return;
        }

        let fault = self.faults.remove(&number);
        if matches!(fault, Some(Fault::ErrorReply)) {
            self.outgoing.extend(reply(0x00, 0, 0, &[]));
            return;
        }
        let Some(mut answer) = self.carry_out(&packet) else {
            self.jammed = true;
            return;
        };
        self.run_program(&packet);
        match fault {
            Some(Fault::Flip(index)) => {
                let index = index % answer.len();
                answer[index] ^= 1;
            }
            Some(Fault::Truncate(length)) => answer.truncate(length),
            Some(Fault::Drop) => answer.clear(),
            Some(Fault::Junk(length)) => self.outgoing.extend(vec![0x33; length]),
            Some(Fault::Dribble(pause)) => self.dribble = Some(pause),
            Some(Fault::ReadFails(kind)) => self.read_failure = Some(kind),
            Some(Fault::ErrorReply) | None => {}
        }
        self.outgoing.extend(answer);
    }

    fn word(&self, address: u32) -> u32 {
        u32::from_be_bytes([0, 1, 2, 3].map(|offset| self.byte(address + offset)))
    }

    /// Lets the played program run after `packet` has been carried out.
    fn run_program(&mut self, packet: &Packet) {
        let Some(program) = self.program else { return };
        if packet.opcode == RUN && cached(packet.address) == PROGRAM {
            self.running = true;
            self.store(STATUS, &program.signature.to_be_bytes());
            self.store(COUNTER, &program.counter_start.to_be_bytes());
            self.store(DATA, &program.data);
        }
        if !self.running {
            return;
        }
        if self.word(STOP) != 0 {
            if let Some(marker) = program.exit_marker {
                self.store(EXIT, &marker.to_be_bytes());
            }
            if !program.keeps_counting {
                self.running = false;
                return;
            }
        }
        let counter = self.word(COUNTER).wrapping_add(program.counter_step);
        self.store(COUNTER, &counter.to_be_bytes());
    }

    /// The reply to a packet, or `None` if the packet jams the link.
    fn carry_out(&mut self, packet: &Packet) -> Option<Vec<u8>> {
        let &Packet {
            opcode,
            address,
            count,
            ref data,
        } = packet;
        assert!((1..=191).contains(&count), "invalid data count {count}");
        match (opcode, self.read_open) {
            (FIRST, false) | (MIDDLE, true) | (LAST, true) => {
                assert!(data.is_empty(), "a read packet carries no data");
                self.read_open = opcode != LAST;
                let data: Vec<u8> = (0..u32::from(count))
                    .map(|offset| self.byte(address.wrapping_add(offset)))
                    .collect();
                Some(reply(0xFF, address, count, &data))
            }
            (WRITE | RUN, false) => {
                assert_eq!(data.len(), usize::from(count), "wrong data count");
                self.store(address, data);
                if opcode == RUN {
                    self.calls.push(address);
                }
                Some(reply(0xFF, 0, 0, &[]))
            }
            _ => None,
        }
    }
}

impl Read for Sim {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let mut console = self.console();
        if let Some(kind) = console.read_failure.take() {
            return Err(kind.into());
        }
        if console.outgoing.is_empty() {
            let idle = console.idle;
            drop(console);
            thread::sleep(Duration::from_micros(200));
            return idle.map_or(Ok(0), |kind| Err(kind.into()));
        }
        let mut length = buffer.len().min(console.outgoing.len());
        if let Some(pause) = console.dribble {
            thread::sleep(pause);
            length = length.min(1);
        }
        for slot in &mut buffer[..length] {
            *slot = console.outgoing.pop_front().unwrap();
        }
        if console.outgoing.is_empty() {
            console.dribble = None;
        }
        Ok(length)
    }
}

impl Write for Sim {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut console = self.console();
        let mut length = bytes.len();
        if let Some(step) = console.write_step {
            console.write_stalled = !console.write_stalled;
            if console.write_stalled {
                return Err(io::ErrorKind::TimedOut.into());
            }
            length = length.min(step);
        }
        for byte in &bytes[..length] {
            console.accept(*byte);
        }
        Ok(length)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
