//! Reading the controllers through the built-in program `saturn/pads.s`, which
//! passes on the raw reply of the SMPC.

use std::fmt;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use crate::link::{Error, Link};
use crate::program::{self, EXIT_MARKER};

const PROGRAM: &[u8] = include_bytes!("../saturn/pads.prg");
const SIGNATURE: u32 = u32::from_be_bytes(*b"PADS");
/// Words of the status block: 4 common ones, the SMPC status and 8 of its output,
/// rounded up to an even count.
const WORDS: usize = 14;
/// The pause between two reads. The program has new data once per frame.
const PAUSE: Duration = Duration::from_millis(5);

/// The buttons of a digital pad, from the highest bit of its first data byte.
const BUTTONS: [&str; 13] = [
    "Right", "Left", "Down", "Up", "Start", "A", "C", "B", "R", "X", "Y", "Z", "L",
];
const DIGITAL_PAD: u8 = 0x02;

/// What is connected to one controller port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Port {
    Empty,
    Device(Device),
    /// A multitap, with `None` for each of its empty sockets.
    Multitap(Vec<Option<Device>>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Device {
    /// A standard pad and the names of its pressed buttons.
    DigitalPad(Vec<&'static str>),
    /// Any other device: its type byte and its data.
    Other { kind: u8, data: Vec<u8> },
}

impl fmt::Display for Port {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("empty"),
            Self::Device(device) => device.fmt(f),
            Self::Multitap(sockets) => {
                f.write_str("multitap")?;
                for (index, socket) in sockets.iter().enumerate() {
                    write!(f, "; {}: ", index + 1)?;
                    match socket {
                        Some(device) => device.fmt(f)?,
                        None => f.write_str("empty")?,
                    }
                }
                Ok(())
            }
        }
    }
}

impl fmt::Display for Device {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DigitalPad(pressed) if pressed.is_empty() => {
                f.write_str("digital pad, nothing pressed")
            }
            Self::DigitalPad(pressed) => write!(f, "digital pad, {}", pressed.join(" ")),
            Self::Other { kind, data } => {
                write!(f, "device type 0x{kind:02X}, data")?;
                data.iter().try_for_each(|byte| write!(f, " {byte:02x}"))
            }
        }
    }
}

/// Decodes the output registers of the SMPC. `None` means that they do not hold a
/// complete reply for both ports.
pub fn decode(output: &[u8]) -> Option<[Port; 2]> {
    let mut rest = output.iter().copied();
    Some([port(&mut rest)?, port(&mut rest)?])
}

fn port(rest: &mut impl Iterator<Item = u8>) -> Option<Port> {
    // The low half of the first byte is the number of sockets. 0 is never used by
    // a working SMPC.
    match rest.next()? {
        0 => None,
        head => match head & 0x0F {
            0 => Some(Port::Empty),
            1 => Some(device(rest)?.map_or(Port::Empty, Port::Device)),
            sockets => (0..sockets)
                .map(|_| device(rest))
                .collect::<Option<_>>()
                .map(Port::Multitap),
        },
    }
}

/// One device, or `Some(None)` for an empty socket.
fn device(rest: &mut impl Iterator<Item = u8>) -> Option<Option<Device>> {
    let kind = rest.next()?;
    if kind == 0xFF {
        return Some(None);
    }
    // The low half is the length. 0 stands for a longer form that is not decoded.
    let length = usize::from(kind & 0x0F);
    let data: Vec<u8> = rest.take(length).collect();
    if length == 0 || data.len() < length {
        return None;
    }
    Some(Some(if kind == DIGITAL_PAD {
        // A pressed button reads as 0.
        let pressed = !u16::from_be_bytes([data[0], data[1]]);
        let buttons = BUTTONS.iter().enumerate();
        Device::DigitalPad(
            buttons
                .filter(|(index, _)| pressed & (0x8000 >> index) != 0)
                .map(|(_, name)| *name)
                .collect(),
        )
    } else {
        Device::Other { kind, data }
    }))
}

/// Why watching the controllers failed.
#[derive(Debug)]
pub enum Failure {
    Link(Error),
    /// The program did not write its signature. This is what was there.
    Signature(u32),
    /// The program returned before it was told to stop.
    Ended,
    /// The program did not confirm that it stopped.
    StillRunning,
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Link(error) => error.fmt(f),
            Self::Signature(seen) => write!(
                f,
                "the controller program did not start as expected: its signature is \
                 0x{seen:08X}, not 0x{SIGNATURE:08X} (PADS)"
            ),
            Self::Ended => f.write_str(
                "the controller program ended by itself, which it does after about 10 seconds \
                 without a request",
            ),
            Self::StillRunning => f.write_str(
                "the controller program did not confirm that it stopped; \
                 it ends by itself after about 10 seconds",
            ),
        }
    }
}

impl std::error::Error for Failure {}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        Self::Link(error)
    }
}

/// Starts the controller program and calls `seen` with what each frame shows, or
/// `None` for a frame without a complete reply. It returns after `cancel` is set
/// and the program has stopped. `cancel` is the flag that `link` was opened with.
pub fn watch<S: Read + Write>(
    link: &mut Link<S>,
    cancel: &AtomicBool,
    seen: &mut dyn FnMut(Option<[Port; 2]>),
) -> Result<(), Failure> {
    program::clear_status(link)?;
    program::start(link, PROGRAM)?;
    let result = match poll(link, cancel, seen) {
        Err(Failure::Link(Error::Cancelled)) => Ok(()),
        result => result,
    };
    if matches!(result, Err(Failure::Ended)) {
        return result;
    }
    let stopped = program::despite_cancel(cancel, || {
        program::set_stop(link)?;
        program::wait_for_exit(link)
    });
    result?;
    match stopped? {
        EXIT_MARKER => Ok(()),
        _ => Err(Failure::StillRunning),
    }
}

fn poll<S: Read + Write>(
    link: &mut Link<S>,
    cancel: &AtomicBool,
    seen: &mut dyn FnMut(Option<[Port; 2]>),
) -> Result<(), Failure> {
    let mut last_frame = 0;
    while !cancel.load(Ordering::SeqCst) {
        let words = program::status(link, WORDS)?;
        if words[0] != SIGNATURE {
            return Err(Failure::Signature(words[0]));
        }
        if words[3] == EXIT_MARKER {
            return Err(Failure::Ended);
        }
        // The counter stays at 0 until the first reply.
        if words[1] != last_frame {
            last_frame = words[1];
            let output: Vec<u8> = words[5..13]
                .iter()
                .flat_map(|word| word.to_be_bytes())
                .collect();
            seen(decode(&output));
        }
        thread::sleep(PAUSE);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pad(pressed: &[&'static str]) -> Port {
        Port::Device(Device::DigitalPad(pressed.to_vec()))
    }

    #[test]
    fn one_idle_pad_and_an_empty_port() {
        // Recorded from the console. What follows the two ports is left over.
        let output = [
            0xf1, 0x02, 0xff, 0xff, 0xf0, 0x21, 0x10, 0x10, 0x00, 0x04, 0x2e, 0x41,
        ];
        let ports = decode(&output).unwrap();
        assert_eq!(ports, [pad(&[]), Port::Empty]);
        assert_eq!(ports[0].to_string(), "digital pad, nothing pressed");
        assert_eq!(ports[1].to_string(), "empty");
    }

    #[test]
    fn every_button_has_its_own_bit() {
        for (index, name) in BUTTONS.iter().enumerate() {
            let [high, low] = (!(0x8000u16 >> index)).to_be_bytes();
            let ports = decode(&[0xf0, 0xf1, 0x02, high, low]).unwrap();
            assert_eq!(ports, [Port::Empty, pad(&[name])]);
        }
    }

    #[test]
    fn held_buttons_are_listed_together() {
        // Up, A and Start, then L.
        let ports = decode(&[0xf1, 0x02, 0xe3, 0xf7, 0xf0]).unwrap();
        assert_eq!(ports[0], pad(&["Up", "Start", "A", "L"]));
        assert_eq!(ports[0].to_string(), "digital pad, Up Start A L");
    }

    #[test]
    fn the_unused_low_bits_are_not_buttons() {
        let ports = decode(&[0xf1, 0x02, 0xff, 0xf8, 0xf0]).unwrap();
        assert_eq!(ports[0], pad(&[]));
    }

    #[test]
    fn another_device_shows_its_type_and_data() {
        let ports = decode(&[0xf1, 0x16, 1, 2, 3, 4, 5, 6, 0xf0]).unwrap();
        assert_eq!(
            ports[0].to_string(),
            "device type 0x16, data 01 02 03 04 05 06"
        );
        assert_eq!(ports[1], Port::Empty);
    }

    #[test]
    fn a_multitap_lists_its_sockets() {
        let output = [
            0x16, 0x02, 0xff, 0xff, 0xff, 0x02, 0xfb, 0xff, 0xff, 0xff, 0xff, 0xf0,
        ];
        let ports = decode(&output).unwrap();
        assert_eq!(
            ports[0].to_string(),
            "multitap; 1: digital pad, nothing pressed; 2: empty; 3: digital pad, A; \
             4: empty; 5: empty; 6: empty"
        );
        assert_eq!(ports[1], Port::Empty);
    }

    #[test]
    fn an_incomplete_reply_is_no_data() {
        for output in [
            &[][..],
            &[0; 32],
            &[0xf0],
            &[0xf1, 0x02, 0xff],
            &[0xf1, 0x02, 0xff, 0xff],
            &[0xf1, 0x20, 0x01, 0xff, 0xf0],
            &[0x16, 0x02, 0xff, 0xff],
        ] {
            assert_eq!(decode(output), None, "{output:02x?}");
        }
    }
}
