//! The `saturn` command: arguments, files, text and exit codes.

use std::fs;
use std::io::{self, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{self, ExitCode};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use clap::{Parser, Subcommand};
use saturn_devkit::{Error, Link, memory, pads, port, selftest};

/// Exit code after a signal such as Ctrl-C stopped a command cleanly.
const CANCELLED: u8 = 130;
/// Transfers longer than this show their progress.
const SHOW_PROGRESS: usize = 4096;
/// The shortest time between two updates of the progress line.
const REDRAW: Duration = Duration::from_millis(100);

/// Read, write and run Sega Saturn memory over a USB DataLink.
#[derive(Parser)]
#[command(
    name = "saturn",
    after_help = "Addresses and counts are decimal, or hexadecimal with 0x."
)]
struct Cli {
    /// Serial port of the DataLink, used as given [default: found by its USB product name]
    #[arg(long, global = true, value_name = "PATH")]
    port: Option<String>,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Print the port of the DataLink, without sending anything
    Find,
    /// Read memory, to the screen as a hex dump or to a file
    Read {
        /// The first address to read
        #[arg(value_parser = parse_address)]
        address: u32,
        /// The number of bytes
        #[arg(value_parser = parse_count)]
        count: usize,
        /// Write the bytes to FILE instead of showing them
        #[arg(short, value_name = "FILE")]
        output: Option<PathBuf>,
    },
    /// Write a file to memory
    Write {
        /// Where the first byte goes
        #[arg(value_parser = parse_address)]
        address: u32,
        /// The file to write
        file: PathBuf,
    },
    /// Load a program into work RAM and start it
    Run {
        /// Where the program is loaded and starts
        #[arg(value_parser = parse_address)]
        address: u32,
        /// The raw program image
        file: PathBuf,
    },
    /// Check the whole setup with the built-in test program
    Test,
    /// Show the controllers and their pressed buttons until Ctrl-C
    Pads,
}

/// Why a command failed, and the exit code that says so.
#[derive(Debug)]
struct Failure {
    message: String,
    code: u8,
}

impl From<String> for Failure {
    fn from(message: String) -> Self {
        Self { message, code: 1 }
    }
}

impl From<memory::RangeError> for Failure {
    fn from(error: memory::RangeError) -> Self {
        error.to_string().into()
    }
}

impl From<port::PortError> for Failure {
    fn from(error: port::PortError) -> Self {
        use port::PortError::{NoneFound, SeveralFound};
        let hint = match error {
            NoneFound => ", or name the port with --port",
            SeveralFound(_) => " with --port",
            _ => "",
        };
        format!("{error}{hint}").into()
    }
}

fn main() -> ExitCode {
    match execute(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => {
            note(&format!("error: {}", failure.message));
            ExitCode::from(failure.code)
        }
    }
}

/// Checks the arguments, then the address range, then the input file, and only
/// then looks for the port.
fn execute(cli: Cli) -> Result<(), Failure> {
    let port = cli.port;
    match cli.command {
        Command::Find => print(writeln!(io::stdout(), "{}", find(port)?))?,
        Command::Read {
            address,
            count,
            output,
        } => {
            memory::check_read(address, count)?;
            let (port, mut link, _) = connect(port)?;
            read(&mut link, &port, address, count, output.as_deref())?;
        }
        Command::Write { address, file } => {
            memory::check_write(address, 1)?;
            let data = load(&file)?;
            memory::check_write(address, data.len())?;
            let (port, mut link, _) = connect(port)?;
            write(&mut link, &port, address, &data)?;
        }
        Command::Run { address, file } => {
            memory::check_program(address, 1)?;
            let program = load(&file)?;
            memory::check_program(address, program.len())?;
            let (port, mut link, _) = connect(port)?;
            run(&mut link, &port, address, &program)?;
        }
        Command::Test => {
            let (port, mut link, cancel) = connect(port)?;
            test(&mut link, &port, &cancel, selftest::VISIBLE)?;
        }
        Command::Pads => {
            let (port, mut link, cancel) = connect(port)?;
            watch_pads(&mut link, &port, &cancel, &mut say)?;
        }
    }
    Ok(())
}

fn find(port: Option<String>) -> Result<String, Failure> {
    match port {
        Some(path) => Ok(path),
        None => Ok(port::choose(&port::list()?)?.to_owned()),
    }
}

type Connection<S> = (String, Link<S>, Arc<AtomicBool>);

/// Opens the DataLink and checks that the Saturn answers. From here on, Ctrl-C,
/// `kill` and a closed terminal set the returned flag instead of ending the process.
fn connect(port: Option<String>) -> Result<Connection<impl Read + Write>, Failure> {
    let path = find(port)?;
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    ctrlc::set_handler(move || {
        flag.store(true, Ordering::SeqCst);
        note("\nStopping after the current packet");
    })
    .map_err(|error| format!("cannot catch Ctrl-C: {error}"))?;
    let stream = port::open(&path)?;
    let link = attach(&path, stream, cancel.clone())?;
    Ok((path, link, cancel))
}

/// Checks that the Saturn answers over `stream`, the open port at `path`.
fn attach<S: Read + Write>(
    path: &str,
    stream: S,
    cancel: Arc<AtomicBool>,
) -> Result<Link<S>, Failure> {
    Link::open(stream, cancel).map_err(|error| link_failure(path, &error))
}

fn link_failure(port: &str, error: &Error) -> Failure {
    let cancelled = match error {
        Error::Cancelled => true,
        Error::NotStarted(cause) => matches!(**cause, Error::Cancelled),
        _ => false,
    };
    Failure {
        message: format!("{port}: {error}"),
        code: if cancelled { CANCELLED } else { 1 },
    }
}

fn read<S: Read + Write>(
    link: &mut Link<S>,
    port: &str,
    address: u32,
    count: usize,
    output: Option<&Path>,
) -> Result<(), Failure> {
    let mut meter = Meter::new(count);
    let data = link
        .read(address, count, &mut |done| meter.update(done))
        .map_err(|error| link_failure(port, &error))?;
    let summary = meter.finish();
    match output {
        Some(path) => save(path, &data)
            .map_err(|error| format!("cannot write {}: {error}", path.display()))?,
        None => print(dump(
            &mut io::BufWriter::new(io::stdout().lock()),
            address,
            &data,
        ))?,
    }
    note(&summary);
    Ok(())
}

fn write<S: Read + Write>(
    link: &mut Link<S>,
    port: &str,
    address: u32,
    data: &[u8],
) -> Result<(), Failure> {
    let mut meter = Meter::new(data.len());
    link.write(address, data, &mut |done| meter.update(done))
        .map_err(|error| link_failure(port, &error))?;
    note(&meter.finish());
    Ok(())
}

fn run<S: Read + Write>(
    link: &mut Link<S>,
    port: &str,
    address: u32,
    program: &[u8],
) -> Result<(), Failure> {
    let mut meter = Meter::new(program.len());
    link.run(address, program, &mut |done| meter.update(done))
        .map_err(|error| link_failure(port, &error))?;
    note(&meter.finish());
    say(&format!(
        "The program at 0x{address:08X} was started. A program without the monitor leaves \
         the link unanswered until it returns, so use no other command until then."
    ));
    Ok(())
}

fn test<S: Read + Write>(
    link: &mut Link<S>,
    port: &str,
    cancel: &AtomicBool,
    visible: Duration,
) -> Result<(), Failure> {
    say(
        "Watch the television: the picture pulses red for a few seconds, then the menu looks normal again.",
    );
    selftest::run(link, cancel, visible, &mut |step| {
        say(&format!("ok: {step}"));
    })
    .map_err(|failure| {
        let code = match &failure.cause {
            selftest::Cause::Link(error) => link_failure(port, error).code,
            _ => 1,
        };
        Failure {
            message: format!("{port}: {failure}"),
            code,
        }
    })?;
    say("The test passed.");
    Ok(())
}

/// Says what each controller port shows, once at the start and after each change.
fn watch_pads<S: Read + Write>(
    link: &mut Link<S>,
    port: &str,
    cancel: &AtomicBool,
    say: &mut dyn FnMut(&str),
) -> Result<(), Failure> {
    note("Reading the controllers. Press Ctrl-C to stop.");
    let mut shown = [const { String::new() }; 2];
    pads::watch(link, cancel, &mut |ports| {
        let now = match ports {
            Some(ports) => ports.map(|port| port.to_string()),
            None => ["no data", "no data"].map(String::from),
        };
        for (index, text) in now.into_iter().enumerate() {
            if shown[index] != text {
                say(&format!("port {}: {text}", index + 1));
                shown[index] = text;
            }
        }
    })
    .map_err(|failure| match failure {
        pads::Failure::Link(error) => link_failure(port, &error),
        failure => format!("{port}: {failure}").into(),
    })
}

fn parse_address(text: &str) -> Result<u32, String> {
    u32::try_from(parse_number(text)?)
        .map_err(|_| "the number is above the last address, 0xFFFFFFFF".to_owned())
}

fn parse_count(text: &str) -> Result<usize, String> {
    usize::try_from(parse_number(text)?).map_err(|_| "the number is too large".to_owned())
}

fn parse_number(text: &str) -> Result<u64, String> {
    let (digits, radix) = match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Some(digits) => (digits, 16),
        None => (text, 10),
    };
    // `from_str_radix` alone would accept a sign.
    if digits.is_empty() || !digits.chars().all(|digit| digit.is_digit(radix)) {
        return Err("expected a number, decimal or hexadecimal with 0x".to_owned());
    }
    u64::from_str_radix(digits, radix).map_err(|_| "the number is too large".to_owned())
}

fn load(path: &Path) -> Result<Vec<u8>, Failure> {
    let data =
        fs::read(path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    if data.is_empty() {
        return Err(format!("{} is empty, so there is nothing to send", path.display()).into());
    }
    Ok(data)
}

/// Puts `data` in the file at `path`, creating its directories. A file appears
/// whole or not at all.
fn save(path: &Path, data: &[u8]) -> io::Result<()> {
    if fs::metadata(path).is_ok_and(|metadata| !metadata.is_file()) {
        // A device or a pipe takes the bytes directly. A directory fails here.
        return fs::write(path, data);
    }
    let directory = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    fs::create_dir_all(directory)?;
    let temporary = directory.join(format!(".saturn-{}.part", process::id()));
    fs::write(&temporary, data)
        .and_then(|()| fs::rename(&temporary, path))
        .inspect_err(|_| {
            let _ = fs::remove_file(&temporary);
        })
}

/// Rows of an address, 16 bytes in hexadecimal and the same bytes as text.
fn dump(out: &mut impl Write, address: u32, data: &[u8]) -> io::Result<()> {
    for (row, bytes) in data.chunks(16).enumerate() {
        let hex: Vec<String> = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        let text: String = bytes
            .iter()
            .map(|&byte| match byte {
                b' '..=b'~' => char::from(byte),
                _ => '.',
            })
            .collect();
        let at = u64::from(address) + 16 * row as u64;
        writeln!(out, "{at:08x}  {:<47}  {text}", hex.join(" "))?;
    }
    out.flush()
}

/// The result of printing data. A reader that stops early, such as `head`, is
/// not a failure.
fn print(result: io::Result<()>) -> Result<(), Failure> {
    match result {
        Err(error) if error.kind() != io::ErrorKind::BrokenPipe => {
            Err(format!("cannot write to standard output: {error}").into())
        }
        _ => Ok(()),
    }
}

/// A line on standard output. A closed output must not stop the command.
fn say(line: &str) {
    let _ = writeln!(io::stdout(), "{line}");
}

/// A line on standard error.
fn note(line: &str) {
    let _ = writeln!(io::stderr(), "{line}");
}

/// Progress of a transfer, on one line of a terminal.
struct Meter<W: Write = io::Stderr> {
    out: W,
    terminal: bool,
    total: usize,
    started: Instant,
    drawn: Option<Instant>,
}

impl Meter {
    fn new(total: usize) -> Self {
        let out = io::stderr();
        let terminal = out.is_terminal();
        Self::on(out, terminal, total)
    }
}

impl<W: Write> Meter<W> {
    fn on(out: W, terminal: bool, total: usize) -> Self {
        Self {
            out,
            terminal,
            total,
            started: Instant::now(),
            drawn: None,
        }
    }

    fn update(&mut self, done: usize) {
        let due = self
            .drawn
            .is_none_or(|drawn| done == self.total || drawn.elapsed() >= REDRAW);
        if self.terminal && self.total > SHOW_PROGRESS && due {
            let _ = write!(self.out, "\r{done} of {} bytes", self.total);
            let _ = self.out.flush();
            self.drawn = Some(Instant::now());
        }
    }

    /// Removes the progress line and returns the summary of the transfer.
    fn finish(&mut self) -> String {
        let seconds = self.started.elapsed().as_secs_f64();
        if self.drawn.take().is_some() {
            // Return to the start of the line and erase it.
            let _ = write!(self.out, "\r\x1b[K");
        }
        summary(self.total, seconds)
    }
}

/// A transfer that failed leaves its progress line; the message goes below it.
impl<W: Write> Drop for Meter<W> {
    fn drop(&mut self) {
        if self.drawn.is_some() {
            let _ = writeln!(self.out);
        }
    }
}

fn summary(bytes: usize, seconds: f64) -> String {
    let speed = bytes as f64 / seconds.max(1e-6) / 1024.0;
    format!("{bytes} bytes in {seconds:.2} s ({speed:.1} KiB/s)")
}

#[cfg(test)]
#[path = "../tests/support/mod.rs"]
mod support;

#[cfg(test)]
mod tests {
    use saturn_devkit::Corruption;

    use super::support::{Fault, Program, Sim};
    use super::*;

    const RAM: u32 = 0x0601_4000;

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

    fn scratch(name: &str) -> PathBuf {
        let directory = std::env::temp_dir().join(format!("saturn-{}-{name}", process::id()));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).unwrap();
        directory
    }

    fn entries(directory: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(directory)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_read_to_a_file_creates_its_directories_and_holds_exactly_the_bytes() {
        let directory = scratch("read");
        let sim = Sim::new();
        sim.poke(RAM, b"0123456789");
        let (mut link, _) = open(&sim);
        let output = directory.join("a/b/dump.bin");
        read(&mut link, "port", RAM, 10, Some(&output)).unwrap();
        assert_eq!(fs::read(&output).unwrap(), b"0123456789");
        read(&mut link, "port", RAM, 4, Some(&output)).unwrap();
        assert_eq!(fs::read(&output).unwrap(), b"0123");
        assert_eq!(entries(&directory.join("a/b")), ["dump.bin"]);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_read_that_fails_partway_leaves_no_file() {
        for fault in [Fault::Flip(8), Fault::Drop] {
            let directory = scratch("partway");
            let sim = Sim::new();
            let (mut link, _) = open(&sim);
            // The second packet of three.
            sim.fault(1, fault);
            let output = directory.join("sub/dump.bin");
            let failure = read(&mut link, "port", RAM, 500, Some(&output)).unwrap_err();
            assert_eq!(failure.code, 1);
            assert_eq!(entries(&directory), [] as [&str; 0]);
            fs::remove_dir_all(directory).unwrap();
        }
    }

    #[test]
    fn a_file_that_cannot_be_written_is_named_and_leaves_nothing() {
        let directory = scratch("unwritable");
        fs::write(directory.join("file"), b"old").unwrap();
        fs::create_dir(directory.join("folder")).unwrap();
        let sim = Sim::new();
        let (mut link, _) = open(&sim);
        for output in [directory.join("file/dump.bin"), directory.join("folder")] {
            let failure = read(&mut link, "port", RAM, 4, Some(&output)).unwrap_err();
            let start = format!("cannot write {}: ", output.display());
            assert!(failure.message.starts_with(&start), "{}", failure.message);
            assert_eq!(failure.code, 1);
        }
        assert_eq!(entries(&directory), ["file", "folder"]);
        assert_eq!(entries(&directory.join("folder")), [] as [&str; 0]);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_device_takes_the_bytes_directly() {
        save(Path::new("/dev/null"), b"bytes").unwrap();
    }

    #[test]
    fn write_and_run_send_the_whole_file() {
        let sim = Sim::new();
        let (mut link, _) = open(&sim);
        let data: Vec<u8> = (0..500).map(|index| index as u8).collect();
        write(&mut link, "port", 0x0020_0000, &data).unwrap();
        assert_eq!(sim.peek(0x0020_0000, 500), data);
        assert!(sim.calls().is_empty());
        run(&mut link, "port", RAM, &data).unwrap();
        assert_eq!(sim.peek(RAM, 500), data);
        assert_eq!(sim.calls(), [RAM]);
    }

    #[test]
    fn a_passing_test_succeeds_and_a_failing_one_exits_with_1() {
        let sim = Sim::new();
        sim.play(Program::default());
        let (mut link, cancel) = open(&sim);
        test(&mut link, "port", &cancel, Duration::ZERO).unwrap();

        sim.play(Program {
            signature: 0,
            ..Program::default()
        });
        let failure = test(&mut link, "/dev/cu.example", &cancel, Duration::ZERO).unwrap_err();
        assert_eq!(failure.code, 1);
        for part in ["/dev/cu.example: ", "signature is TEST"] {
            assert!(failure.message.contains(part), "{}", failure.message);
        }
    }

    #[test]
    fn ctrl_c_exits_with_130_after_a_clean_stop() {
        let sim = Sim::new();
        sim.play(Program::default());
        let (mut link, cancel) = open(&sim);
        cancel.store(true, Ordering::SeqCst);
        let failures = [
            read(&mut link, "port", RAM, 4, None),
            write(&mut link, "port", RAM, &[1]),
            run(&mut link, "port", RAM, &[0; 500]),
            test(&mut link, "port", &cancel, Duration::ZERO),
        ];
        for failure in failures {
            let failure = failure.unwrap_err();
            assert_eq!(failure.code, 130, "{}", failure.message);
            assert!(failure.message.contains("cancelled"), "{}", failure.message);
        }
        sim.assert_idle();
    }

    #[test]
    fn only_a_cancel_exits_with_130() {
        let cancelled = || Box::new(Error::Cancelled);
        assert_eq!(link_failure("port", &Error::Cancelled).code, 130);
        assert_eq!(
            link_failure("port", &Error::NotStarted(cancelled())).code,
            130
        );
        let damaged = Error::Corrupted {
            address: 0,
            problem: Corruption::Checksum,
        };
        for error in [
            damaged,
            Error::NoAnswer { address: 0 },
            Error::NotStarted(Box::new(Error::NoAnswer { address: 0 })),
            Error::MayHaveStarted {
                address: 0,
                cause: cancelled(),
            },
            Error::Closed,
        ] {
            assert_eq!(link_failure("port", &error).code, 1, "{error}");
        }
    }

    #[test]
    fn a_silent_console_names_the_port_and_what_to_do() {
        let port = "/dev/cu.usbserial-EXAMPLE";
        let silent = || Error::NoAnswer { address: 0 };
        for error in [silent(), Error::NotStarted(Box::new(silent()))] {
            let message = link_failure(port, &error).message;
            for part in [port, "Action Replay menu", "turn the console off and on"] {
                assert!(message.contains(part), "{part:?} is not in {message}");
            }
        }
    }

    #[test]
    fn a_console_that_is_off_is_reported_with_the_port() {
        let sim = Sim::new();
        sim.fault(0, Fault::Drop);
        let port = "/dev/cu.usbserial-EXAMPLE";
        let cancel = Arc::new(AtomicBool::new(false));
        let failure = attach(port, sim, cancel).err().expect("no answer");
        assert_eq!(failure.code, 1);
        for part in [port, "no complete answer", "Action Replay menu"] {
            assert!(failure.message.contains(part), "{}", failure.message);
        }
    }

    #[test]
    fn an_output_file_is_replaced_and_never_rewritten_in_place() {
        let directory = scratch("replace");
        let output = directory.join("dump.bin");
        let kept = directory.join("kept.bin");
        fs::write(&output, b"old contents").unwrap();
        fs::hard_link(&output, &kept).unwrap();
        save(&output, b"new").unwrap();
        assert_eq!(fs::read(&output).unwrap(), b"new");
        assert_eq!(fs::read(&kept).unwrap(), b"old contents");
        assert_eq!(entries(&directory), ["dump.bin", "kept.bin"]);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn port_messages_point_to_the_option() {
        let none = Failure::from(port::PortError::NoneFound);
        assert_eq!(none.code, 1);
        assert!(none.message.contains("no DataLink was found"));
        assert!(none.message.ends_with("name the port with --port"));
        let paths = vec!["/dev/cu.a".to_owned(), "/dev/cu.b".to_owned()];
        let several = Failure::from(port::PortError::SeveralFound(paths));
        assert_eq!(several.code, 1);
        assert!(several.message.contains("/dev/cu.a, /dev/cu.b"));
        assert!(several.message.ends_with("Choose one of them with --port"));
    }

    #[test]
    fn a_dump_has_the_layout_of_the_python_reader() {
        let mut out = Vec::new();
        let data: Vec<u8> = (0x1E..0x1E + 18).chain([0x7E, 0x7F]).collect();
        dump(&mut out, 0x0600_0000, &data).unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "06000000  1e 1f 20 21 22 23 24 25 26 27 28 29 2a 2b 2c 2d  .. !\"#$%&'()*+,-\n\
             06000010  2e 2f 7e 7f                                      ./~.\n"
        );
    }

    #[test]
    fn a_dump_may_end_at_the_last_address() {
        let mut out = Vec::new();
        dump(&mut out, 0xFFFF_FFF0, &[0; 16]).unwrap();
        assert!(out.starts_with(b"fffffff0  00"));
    }

    #[test]
    fn a_closed_pipe_is_not_a_failure() {
        struct Fails(io::ErrorKind);
        impl Write for Fails {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(self.0.into())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let closed = dump(&mut Fails(io::ErrorKind::BrokenPipe), 0, &[0]);
        assert!(print(closed).is_ok());
        let full = dump(&mut Fails(io::ErrorKind::StorageFull), 0, &[0]);
        assert_eq!(print(full).unwrap_err().code, 1);
    }

    fn drawn(terminal: bool, total: usize, steps: &[usize]) -> String {
        let mut out = Vec::new();
        {
            let mut meter = Meter::on(&mut out, terminal, total);
            for &done in steps {
                meter.update(done);
            }
            meter.finish();
        }
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn progress_is_drawn_on_one_line_of_a_terminal_only() {
        assert_eq!(drawn(false, 10_000, &[5000, 10_000]), "");
        assert_eq!(drawn(true, 100, &[50, 100]), "");
        assert_eq!(
            drawn(true, 10_000, &[5000, 10_000]),
            "\r5000 of 10000 bytes\r10000 of 10000 bytes\r\x1b[K"
        );
    }

    #[test]
    fn a_failed_transfer_ends_its_progress_line() {
        let mut out = Vec::new();
        Meter::on(&mut out, true, 10_000).update(5000);
        assert_eq!(out, b"\r5000 of 10000 bytes\n");
    }

    #[test]
    fn the_summary_gives_bytes_seconds_and_speed() {
        assert_eq!(summary(2048, 0.5), "2048 bytes in 0.50 s (4.0 KiB/s)");
    }
}
