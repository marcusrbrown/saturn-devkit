//! Which address ranges can be read, written and loaded with a program.
//!
//! These checks need no connection.

use std::fmt;

const CACHED: u32 = 0;
const UNCACHED: u32 = 0x2000_0000;

/// Ranges that the firmware hides from the read command.
const HIDDEN: [(u32, u32); 2] = [(0x0200_0000, 0x03FF_FFFF), (0x2000_0000, 0x23FF_FFFF)];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Access {
    /// Writable, and programs can run there.
    Program,
    /// Writable.
    Data,
    Never,
}

/// Named areas by cached-view address. Addresses outside them are never writable.
const AREAS: &[(u32, u32, &str, Access)] = &[
    (0x0000_0000, 0x000F_FFFF, "boot ROM", Access::Never),
    (0x0018_0000, 0x001F_FFFF, "save memory", Access::Never),
    (0x0020_0000, 0x002F_FFFF, "low work RAM", Access::Program),
    (0x0200_0000, 0x04FF_FFFF, "the cartridge", Access::Never),
    (0x05A0_0000, 0x05A7_FFFF, "sound RAM", Access::Data),
    (0x05C0_0000, 0x05C7_FFFF, "VDP1 video RAM", Access::Data),
    (0x05E0_0000, 0x05E7_FFFF, "VDP2 video RAM", Access::Data),
    (0x05F0_0000, 0x05F7_FFFF, "colour RAM", Access::Never),
    (0x0600_0000, 0x060F_FFFF, "high work RAM", Access::Program),
];

/// Why a range is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RangeError {
    /// The range holds no bytes.
    Empty,
    /// The range runs past `0xFFFFFFFF`.
    PastEnd { address: u32, count: usize },
    /// The read touches the range `first..=last`, which the firmware hides.
    Hidden { first: u32, last: u32 },
    /// `address` is the first byte of the write that is not allowed.
    NotWritable { address: u32, region: &'static str },
    /// `address` is the first byte of the program that is outside work RAM.
    NotProgramMemory { address: u32, region: &'static str },
    /// A program starts at an odd address.
    OddAddress { address: u32 },
}

impl fmt::Display for RangeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Empty => write!(f, "the byte count is zero; give at least one byte"),
            Self::PastEnd { address, count } => write!(
                f,
                "{count} bytes from 0x{address:08X} run past the last address, 0xFFFFFFFF"
            ),
            Self::Hidden { first, last } => write!(
                f,
                "the firmware hides 0x{first:08X}-0x{last:08X} from reads; \
                 docs/datalink.md describes how to get at it"
            ),
            Self::NotWritable { address, region } => write!(
                f,
                "refusing to write to 0x{address:08X} ({region}); \
                 only work RAM, sound RAM and video RAM can be written"
            ),
            Self::NotProgramMemory { address, region } => write!(
                f,
                "a program cannot be loaded at 0x{address:08X} ({region}); \
                 use low or high work RAM"
            ),
            Self::OddAddress { address } => write!(
                f,
                "the program address 0x{address:08X} is odd; \
                 SH-2 code must start at an even address"
            ),
        }
    }
}

impl std::error::Error for RangeError {}

/// Checks that the firmware lets `count` bytes at `address` be read.
pub fn check_read(address: u32, count: usize) -> Result<(), RangeError> {
    let last = last_byte(address, count)?;
    match HIDDEN
        .iter()
        .find(|&&(first, end)| address <= end && last >= first)
    {
        Some(&(first, last)) => Err(RangeError::Hidden { first, last }),
        None => Ok(()),
    }
}

/// Checks that `count` bytes at `address` may be written.
pub fn check_write(address: u32, count: usize) -> Result<(), RangeError> {
    match first_refused(address, count, |access| access != Access::Never)? {
        Some((address, region)) => Err(RangeError::NotWritable { address, region }),
        None => Ok(()),
    }
}

/// Checks that a program of `length` bytes may be loaded and started at `address`.
pub fn check_program(address: u32, length: usize) -> Result<(), RangeError> {
    let refused = first_refused(address, length, |access| access == Access::Program)?;
    if address & 1 != 0 {
        return Err(RangeError::OddAddress { address });
    }
    match refused {
        Some((address, region)) => Err(RangeError::NotProgramMemory { address, region }),
        None => Ok(()),
    }
}

/// The last address of a range that is not empty and fits in 32 bits.
fn last_byte(address: u32, count: usize) -> Result<u32, RangeError> {
    let after_first = (count as u64).checked_sub(1).ok_or(RangeError::Empty)?;
    u64::from(address)
        .checked_add(after_first)
        .and_then(|last| u32::try_from(last).ok())
        .ok_or(RangeError::PastEnd { address, count })
}

/// The first address of a range that is not allowed, with the name of its area.
/// A range is allowed when it lies inside one area that `allows` accepts.
fn first_refused(
    address: u32,
    count: usize,
    allows: fn(Access) -> bool,
) -> Result<Option<(u32, &'static str)>, RangeError> {
    let last = last_byte(address, count)?;
    let view = address & 0xF000_0000;
    if view != CACHED && view != UNCACHED {
        let region = "an address view other than cached or uncached";
        return Ok(Some((address, region)));
    }
    let base = address - view;
    let refused = match area(base) {
        Some(&(_, end, _, access)) if allows(access) => {
            if last - view <= end {
                return Ok(None);
            }
            end + 1
        }
        _ => base,
    };
    let region = area(refused).map_or("unmapped memory or hardware registers", |area| area.2);
    Ok(Some((refused + view, region)))
}

fn area(address: u32) -> Option<&'static (u32, u32, &'static str, Access)> {
    AREAS
        .iter()
        .find(|&&(first, last, ..)| (first..=last).contains(&address))
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORK_RAM: [(u32, u32); 2] = [(0x0020_0000, 0x002F_FFFF), (0x0600_0000, 0x060F_FFFF)];
    const OTHER_WRITABLE: [(u32, u32); 3] = [
        (0x05A0_0000, 0x05A7_FFFF),
        (0x05C0_0000, 0x05C7_FFFF),
        (0x05E0_0000, 0x05E7_FFFF),
    ];
    const HIDDEN: [(u32, u32); 2] = [(0x0200_0000, 0x03FF_FFFF), (0x2000_0000, 0x23FF_FFFF)];
    const UNCACHED: u32 = 0x2000_0000;

    fn size(first: u32, last: u32) -> usize {
        (last - first) as usize + 1
    }

    #[test]
    fn every_writable_region_is_writable_to_its_edges_in_both_views() {
        for (first, last) in WORK_RAM.into_iter().chain(OTHER_WRITABLE) {
            for view in [0, UNCACHED] {
                let (first, last) = (first + view, last + view);
                assert_eq!(check_write(first, size(first, last)), Ok(()));
                assert_eq!(check_write(last, 1), Ok(()));
                assert!(check_write(first - 1, 1).is_err(), "{first:08x}");
                assert!(check_write(first - 1, 2).is_err(), "{first:08x}");
                assert!(check_write(last + 1, 1).is_err(), "{last:08x}");
                assert!(check_write(last, 2).is_err(), "{last:08x}");
            }
        }
    }

    #[test]
    fn protected_addresses_are_not_writable() {
        for (address, region) in [
            (0x0200_0000, "cartridge"),
            (0x2200_0000, "cartridge"),
            (0x0018_0000, "save memory"),
            (0x2018_0000, "save memory"),
            (0x0240_0000, "cartridge"),
            (0x05A8_0000, "unmapped"),
            (0x05F0_0000, "colour RAM"),
            (0x0610_0000, "unmapped"),
            (0x0000_0000, "boot ROM"),
            (0x4600_0000, "view"),
            (0xFFFF_FE00, "view"),
        ] {
            let error = check_write(address, 1).unwrap_err();
            assert!(
                matches!(error, RangeError::NotWritable { address: at, .. } if at == address),
                "{error:?}"
            );
            assert!(error.to_string().contains(region), "{error}");
        }
    }

    #[test]
    fn a_write_that_leaves_work_ram_is_refused_as_a_whole() {
        assert_eq!(check_write(0x060F_FFFF, 1), Ok(()));
        for (address, count, outside) in [
            (0x060F_FFFF, 2, 0x0610_0000),
            (0x060F_FF00, 0x1000, 0x0610_0000),
            (0x260F_FF00, 0x1000, 0x2610_0000),
            (0x002F_FF00, 0x1000, 0x0030_0000),
        ] {
            let error = check_write(address, count).unwrap_err();
            assert!(
                matches!(error, RangeError::NotWritable { address, .. } if address == outside),
                "{error:?}"
            );
        }
    }

    #[test]
    fn reads_that_touch_a_hidden_range_are_refused_and_name_it() {
        for (first, last) in HIDDEN {
            let hidden = Err(RangeError::Hidden { first, last });
            assert_eq!(check_read(first, 1), hidden);
            assert_eq!(check_read(last, 1), hidden);
            assert_eq!(check_read(first - 1, 2), hidden);
            assert_eq!(check_read(last, 2), hidden);
            assert_eq!(check_read(first - 1, size(first, last) + 2), hidden);
            assert_eq!(check_read(first - 1, 1), Ok(()));
            assert_eq!(check_read(last + 1, 1), Ok(()));
            let text = check_read(first, 1).unwrap_err().to_string();
            assert!(
                text.contains(&format!("0x{first:08X}-0x{last:08X}")),
                "{text}"
            );
            assert!(text.contains("docs/datalink.md"), "{text}");
        }
    }

    #[test]
    fn a_range_may_end_at_the_last_address_and_no_further() {
        assert_eq!(check_read(0xFFFF_FFFF, 1), Ok(()));
        assert_eq!(check_read(0xFFFF_FF00, 0x100), Ok(()));
        for count in [0x101, usize::MAX] {
            let past = Err(RangeError::PastEnd {
                address: 0xFFFF_FF00,
                count,
            });
            assert_eq!(check_read(0xFFFF_FF00, count), past);
            assert_eq!(check_write(0xFFFF_FF00, count), past);
            assert_eq!(check_program(0xFFFF_FF00, count), past);
        }
    }

    #[test]
    fn empty_ranges_are_refused() {
        assert_eq!(check_read(0, 0), Err(RangeError::Empty));
        assert_eq!(check_write(0x0600_0000, 0), Err(RangeError::Empty));
        assert_eq!(check_program(0x0601_4000, 0), Err(RangeError::Empty));
    }

    #[test]
    fn programs_load_into_work_ram_only() {
        for (first, last) in WORK_RAM {
            for view in [0, UNCACHED] {
                let (first, last) = (first + view, last + view);
                assert_eq!(check_program(first, size(first, last)), Ok(()));
                assert!(check_program(last - 1, 4).is_err());
            }
        }
        for (first, _) in OTHER_WRITABLE {
            assert!(matches!(
                check_program(first, 2),
                Err(RangeError::NotProgramMemory { .. })
            ));
        }
        let video = check_program(0x05E0_0000, 2).unwrap_err().to_string();
        assert!(video.contains("VDP2 video RAM"), "{video}");
        assert!(check_program(0x0018_0000, 2).is_err());
        assert!(check_program(0x4601_4000, 2).is_err());
    }

    #[test]
    fn programs_start_at_an_even_address() {
        assert_eq!(
            check_program(0x0601_4001, 2),
            Err(RangeError::OddAddress {
                address: 0x0601_4001
            })
        );
        assert_eq!(check_program(0x0601_4002, 1), Ok(()));
    }
}
