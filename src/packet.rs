//! The DataLink packet format, described in `docs/datalink.md`.

use std::fmt;

/// The most data bytes that one packet carries.
pub(crate) const MAX_DATA: usize = 191;

const TO_SATURN: u8 = 0x5A;
const TO_HOST: u8 = 0xA5;
const SUCCESS: u8 = 0xFF;
const ERROR: u8 = 0x00;
/// Bytes of a packet apart from its data.
const FRAME: usize = 9;

/// What is wrong with a reply that arrived in full.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Corruption {
    Direction,
    Checksum,
    Length,
    Opcode,
    Address,
    Count,
}

impl fmt::Display for Corruption {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Direction => "wrong direction byte",
            Self::Checksum => "bad checksum",
            Self::Length => "wrong length",
            Self::Opcode => "unknown opcode",
            Self::Address => "wrong address",
            Self::Count => "wrong data count",
        })
    }
}

/// Why a complete reply was not accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Rejected {
    /// An intact reply that reports an error.
    ErrorReply,
    Corrupted(Corruption),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReadStep {
    First = 0x01,
    Middle = 0x11,
    Last = 0x21,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WriteKind {
    Store = 0x09,
    Run = 0x19,
}

/// A packet to the Saturn.
#[derive(Debug)]
pub(crate) struct Request<'a> {
    opcode: u8,
    address: u32,
    count: u8,
    data: &'a [u8],
}

impl<'a> Request<'a> {
    /// `None` unless `count` is 1 to [`MAX_DATA`].
    pub(crate) fn read(step: ReadStep, address: u32, count: usize) -> Option<Self> {
        Some(Self {
            opcode: step as u8,
            address,
            count: data_count(count)?,
            data: &[],
        })
    }

    /// `None` unless `data` holds 1 to [`MAX_DATA`] bytes.
    pub(crate) fn write(kind: WriteKind, address: u32, data: &'a [u8]) -> Option<Self> {
        Some(Self {
            opcode: kind as u8,
            address,
            count: data_count(data.len())?,
            data,
        })
    }

    pub(crate) fn address(&self) -> u32 {
        self.address
    }

    pub(crate) fn encode(&self) -> Vec<u8> {
        let mut packet = Vec::with_capacity(FRAME + self.data.len());
        let length = (FRAME - 2 + self.data.len()) as u8;
        packet.extend([TO_SATURN, length, self.opcode]);
        packet.extend(self.address.to_be_bytes());
        packet.push(self.count);
        packet.extend(self.data);
        packet.push(sum(&packet[1..]));
        packet
    }

    /// The length of a good reply. It depends on the request alone.
    pub(crate) fn reply_len(&self) -> usize {
        FRAME + usize::from(self.reply_header().1)
    }

    /// Checks a reply and returns its data.
    pub(crate) fn decode<'r>(&self, reply: &'r [u8]) -> Result<&'r [u8], Rejected> {
        use Corruption::*;
        let corrupted = |problem| Err(Rejected::Corrupted(problem));

        if reply.len() != self.reply_len() {
            return corrupted(Length);
        }
        let end = reply.len() - 1;
        let (address, count) = self.reply_header();
        if reply[0] != TO_HOST {
            corrupted(Direction)
        } else if sum(&reply[1..end]) != reply[end] {
            corrupted(Checksum)
        } else if reply[2] == ERROR {
            Err(Rejected::ErrorReply)
        } else if usize::from(reply[1]) != reply.len() - 2 {
            corrupted(Length)
        } else if reply[2] != SUCCESS {
            corrupted(Opcode)
        } else if reply[3..7] != address.to_be_bytes() {
            corrupted(Address)
        } else if reply[7] != count {
            corrupted(Count)
        } else {
            Ok(&reply[8..end])
        }
    }

    /// The address and data count that a good reply carries. A write reply has neither.
    fn reply_header(&self) -> (u32, u8) {
        if self.data.is_empty() {
            (self.address, self.count)
        } else {
            (0, 0)
        }
    }
}

/// Whether an incomplete reply starts like an error reply.
pub(crate) fn is_error_reply(start: &[u8]) -> bool {
    matches!(start, [TO_HOST, _, ERROR, ..])
}

fn data_count(length: usize) -> Option<u8> {
    (1..=MAX_DATA).contains(&length).then_some(length as u8)
}

fn sum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0, |sum, byte| sum.wrapping_add(*byte))
}

#[cfg(test)]
mod tests {
    use super::*;

    const READ_REPLY: [u8; 17] = [
        0xa5, 0x0f, 0xff, 0x00, 0x00, 0x00, 0x00, 0x08, 0x20, 0x00, 0x02, 0x00, 0x06, 0x00, 0x20,
        0x00, 0x5e,
    ];
    const WRITE_REPLY: [u8; 9] = [0xa5, 0x07, 0xff, 0x00, 0x00, 0x00, 0x00, 0x00, 0x06];

    fn read_8() -> Request<'static> {
        Request::read(ReadStep::First, 0, 8).unwrap()
    }

    /// The recorded read reply with one byte replaced and the sum made right again.
    fn altered(index: usize, value: u8) -> Vec<u8> {
        let mut reply = READ_REPLY.to_vec();
        reply[index] = value;
        let end = reply.len() - 1;
        reply[end] = sum(&reply[1..end]);
        reply
    }

    #[test]
    fn encodes_the_recorded_read() {
        assert_eq!(
            read_8().encode(),
            [0x5a, 0x07, 0x01, 0x00, 0x00, 0x00, 0x00, 0x08, 0x10]
        );
    }

    #[test]
    fn encodes_each_opcode() {
        for (step, opcode) in [
            (ReadStep::First, 0x01),
            (ReadStep::Middle, 0x11),
            (ReadStep::Last, 0x21),
        ] {
            assert_eq!(Request::read(step, 0, 1).unwrap().encode()[2], opcode);
        }
        for (kind, opcode) in [(WriteKind::Store, 0x09), (WriteKind::Run, 0x19)] {
            let packet = Request::write(kind, 0x0601_4000, &[0xab, 0xcd])
                .unwrap()
                .encode();
            assert_eq!(
                packet,
                [
                    0x5a,
                    0x09,
                    opcode,
                    0x06,
                    0x01,
                    0x40,
                    0x00,
                    0x02,
                    0xab,
                    0xcd,
                    0xca_u8.wrapping_add(opcode)
                ]
            );
        }
    }

    #[test]
    fn decodes_the_recorded_read_reply() {
        assert_eq!(read_8().reply_len(), READ_REPLY.len());
        assert_eq!(
            read_8().decode(&READ_REPLY),
            Ok(&[0x20, 0x00, 0x02, 0x00, 0x06, 0x00, 0x20, 0x00][..])
        );
    }

    #[test]
    fn accepts_the_recorded_write_reply() {
        for kind in [WriteKind::Store, WriteKind::Run] {
            let request = Request::write(kind, 0x0601_4000, &[1, 2, 3]).unwrap();
            assert_eq!(request.reply_len(), WRITE_REPLY.len());
            assert_eq!(request.decode(&WRITE_REPLY), Ok(&[][..]));
        }
    }

    #[test]
    fn each_fault_in_a_reply_has_its_own_error() {
        let decode = |reply: &[u8]| read_8().decode(reply).unwrap_err();
        let corrupted = Rejected::Corrupted;

        let mut bad_sum = READ_REPLY;
        bad_sum[16] ^= 1;
        assert_eq!(decode(&bad_sum), corrupted(Corruption::Checksum));
        let mut bad_direction = READ_REPLY;
        bad_direction[0] = 0x5a;
        assert_eq!(decode(&bad_direction), corrupted(Corruption::Direction));
        assert_eq!(decode(&altered(2, 0x00)), Rejected::ErrorReply);
        assert_eq!(decode(&altered(2, 0x7f)), corrupted(Corruption::Opcode));
        assert_eq!(decode(&altered(6, 0x04)), corrupted(Corruption::Address));
        assert_eq!(decode(&altered(7, 0x07)), corrupted(Corruption::Count));
        assert_eq!(decode(&altered(1, 0x0e)), corrupted(Corruption::Length));
        assert_eq!(decode(&READ_REPLY[..16]), corrupted(Corruption::Length));
    }

    #[test]
    fn a_damaged_error_reply_counts_as_corrupted() {
        let mut reply = READ_REPLY;
        reply[2] = 0x00;
        assert_eq!(
            read_8().decode(&reply),
            Err(Rejected::Corrupted(Corruption::Checksum))
        );
    }

    #[test]
    fn a_packet_holds_1_to_191_bytes() {
        let data = [0; 192];
        for count in [1, 191] {
            assert!(Request::read(ReadStep::First, 0, count).is_some());
            assert!(Request::write(WriteKind::Store, 0, &data[..count]).is_some());
        }
        for count in [0, 192, 256, 257] {
            assert!(Request::read(ReadStep::First, 0, count).is_none());
        }
        assert!(Request::write(WriteKind::Store, 0, &data[..0]).is_none());
        assert!(Request::write(WriteKind::Store, 0, &data).is_none());
        let full = Request::write(WriteKind::Store, 0, &data[..191]).unwrap();
        assert_eq!(full.encode().len(), 200);
    }
}
