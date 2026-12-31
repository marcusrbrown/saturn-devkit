//! Finding and opening the DataLink.

use std::fmt;
use std::io::{self, Read, Write};
use std::time::Duration;

use serialport::{DataBits, FlowControl, Parity, SerialPortType, StopBits};

/// The USB product name of the module in the DataLink.
const PRODUCT: &str = "MM232R USB MODULE";
const BAUD: u32 = 375_000;
/// The longest that one read or write waits. A read returns as soon as any bytes
/// arrive.
const TIMEOUT: Duration = Duration::from_millis(50);

/// A serial port as the system describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortInfo {
    pub path: String,
    /// The USB product name, if the port has one.
    pub product: Option<String>,
}

/// Why no port was found or opened.
#[derive(Debug)]
pub enum PortError {
    /// No port is a DataLink.
    NoneFound,
    /// More than one port is a DataLink. These are their paths.
    SeveralFound(Vec<String>),
    /// The system could not list its ports.
    List(io::Error),
    Open {
        path: String,
        cause: io::Error,
    },
}

impl fmt::Display for PortError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoneFound => write!(
                f,
                "no DataLink was found: no serial port has the USB product name \"{PRODUCT}\". \
                 Check the USB cable"
            ),
            Self::SeveralFound(paths) => write!(
                f,
                "more than one DataLink was found: {}. Choose one of them",
                paths.join(", ")
            ),
            Self::List(cause) => write!(f, "cannot list the serial ports: {cause}"),
            Self::Open { path, cause } => write!(
                f,
                "cannot open {path}: {cause}. \
                 Check the path, and that no other program is using the port"
            ),
        }
    }
}

impl std::error::Error for PortError {}

/// Every serial port of the system. Nothing is opened.
pub fn list() -> Result<Vec<PortInfo>, PortError> {
    let ports = serialport::available_ports().map_err(|error| PortError::List(error.into()))?;
    Ok(ports
        .into_iter()
        .map(|port| PortInfo {
            product: match port.port_type {
                SerialPortType::UsbPort(usb) => usb.product,
                _ => None,
            },
            path: port.port_name,
        })
        .collect())
}

/// The path of the one DataLink among `ports`. macOS lists each device as
/// `/dev/cu.*` and `/dev/tty.*`, and only the first is used.
pub fn choose(ports: &[PortInfo]) -> Result<&str, PortError> {
    let found: Vec<&str> = ports
        .iter()
        .filter(|port| port.path.starts_with("/dev/cu."))
        .filter(|port| port.product.as_deref() == Some(PRODUCT))
        .map(|port| port.path.as_str())
        .collect();
    match found[..] {
        [] => Err(PortError::NoneFound),
        [path] => Ok(path),
        _ => Err(PortError::SeveralFound(
            found.into_iter().map(String::from).collect(),
        )),
    }
}

/// Opens `path` for exclusive use with the DataLink's settings: 375000 baud, 8
/// data bits, no parity, 2 stop bits and no flow control. The stream meets the
/// terms of [`crate::Link`]. Nothing is sent.
pub fn open(path: &str) -> Result<impl Read + Write + use<>, PortError> {
    // `serialport` opens for exclusive use by default.
    serialport::new(path, BAUD)
        .data_bits(DataBits::Eight)
        .parity(Parity::None)
        .stop_bits(StopBits::Two)
        .flow_control(FlowControl::None)
        .timeout(TIMEOUT)
        .open()
        .map(NoDrain)
        .map_err(|error| PortError::Open {
            path: path.to_owned(),
            cause: error.into(),
        })
}

/// A port whose `flush` does nothing. The system has the bytes once `write`
/// returns, and waiting for the port to drain can block without limit.
struct NoDrain<T>(T);

impl<T: Read> Read for NoDrain<T> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.0.read(buffer)
    }
}

impl<T: Write> Write for NoDrain<T> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn port(path: &str, product: Option<&str>) -> PortInfo {
        PortInfo {
            path: path.to_owned(),
            product: product.map(str::to_owned),
        }
    }

    /// One device as macOS lists it.
    fn device(serial: &str, product: &str) -> [PortInfo; 2] {
        ["cu", "tty"].map(|kind| port(&format!("/dev/{kind}.usbserial-{serial}"), Some(product)))
    }

    #[test]
    fn a_device_listed_as_cu_and_tty_is_one_match() {
        let mut ports = vec![port("/dev/cu.Bluetooth-Incoming-Port", None)];
        ports.extend(device("A1", PRODUCT));
        assert_eq!(choose(&ports).unwrap(), "/dev/cu.usbserial-A1");
        ports.reverse();
        assert_eq!(choose(&ports).unwrap(), "/dev/cu.usbserial-A1");
    }

    #[test]
    fn a_tty_path_alone_does_not_match() {
        let ports = [port("/dev/tty.usbserial-A1", Some(PRODUCT))];
        assert!(matches!(choose(&ports), Err(PortError::NoneFound)));
    }

    #[test]
    fn no_matching_device_is_an_error() {
        for ports in [vec![], vec![port("/dev/cu.debug-console", None)]] {
            let error = choose(&ports).unwrap_err();
            assert!(matches!(error, PortError::NoneFound));
            assert!(error.to_string().contains("no DataLink was found"));
        }
    }

    #[test]
    fn two_matching_devices_are_both_listed() {
        let ports = [device("A1", PRODUCT), device("B2", PRODUCT)].concat();
        let error = choose(&ports).unwrap_err();
        let PortError::SeveralFound(paths) = &error else {
            panic!("{error:?}");
        };
        assert_eq!(paths, &["/dev/cu.usbserial-A1", "/dev/cu.usbserial-B2"]);
        for path in paths {
            assert!(error.to_string().contains(path), "{error}");
        }
    }

    #[test]
    fn other_product_names_do_not_match() {
        for product in [
            "FT232R USB UART",
            "MM232R USB MODULE 2",
            "MM232R",
            "mm232r usb module",
            "",
        ] {
            let ports = device("A1", product);
            assert!(
                matches!(choose(&ports), Err(PortError::NoneFound)),
                "{product:?}"
            );
        }
    }

    #[test]
    fn a_port_without_a_product_name_does_not_match() {
        let ports = [port("/dev/cu.usbserial-A1", None)];
        assert!(matches!(choose(&ports), Err(PortError::NoneFound)));
    }

    #[test]
    fn a_port_that_does_not_exist_is_named_in_the_error() {
        let path = "/nonexistent/saturn-port";
        let error = open(path).err().expect("there is no such port");
        assert!(matches!(&error, PortError::Open { .. }));
        assert!(error.to_string().contains(path), "{error}");
    }

    #[test]
    fn flushing_does_not_reach_the_port() {
        struct Draining;
        impl Write for Draining {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                Ok(bytes.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                panic!("the port was drained");
            }
        }
        let mut port = NoDrain(Draining);
        assert_eq!(port.write(&[1, 2]).unwrap(), 2);
        port.flush().unwrap();
    }
}
