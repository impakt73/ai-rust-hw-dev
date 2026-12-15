//! UART verifier for the iCE Pi Zero SDRAM P0 probe.

use clap::Parser;
use serialport::SerialPort;
use std::fs::File;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, Instant};

#[derive(Parser, Debug)]
#[command(
    author,
    version,
    about = "Verify the iCE Pi Zero SDRAM P0 probe over UART"
)]
struct Args {
    /// Serial port device path (for example /dev/ttyUSB0)
    #[arg(long)]
    port: String,

    /// UART baud rate
    #[arg(long, default_value_t = 115_200)]
    baud: u32,

    /// Wait for the automatic probe boot report and require it to pass
    #[arg(long)]
    auto: bool,

    /// Send one command (for example S, R, F, A 64, W 00010000 A5A55A5A, or ?)
    #[arg(long)]
    cmd: Option<String>,

    /// Timeout in milliseconds for each wait phase
    #[arg(long, default_value_t = 10_000)]
    timeout_ms: u64,

    /// Optional path to tee the full UART transcript
    #[arg(long)]
    log: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LineKind {
    Probe,
    InitPass,
    InitFail,
    SmokePass,
    SmokeFail,
    SmokeSkip,
    Ready,
    Status,
    Reset,
    TestStart(char),
    TestProgress(char),
    TestPass(char),
    TestFail(char),
    WriteOk,
    WriteFail,
    WriteTimeout,
    DumpOk,
    DumpTimeout,
    DumpErrRange,
    Phase,
    SweepPass,
    SweepFail,
    SweepDone(u32),
    ErrCmd,
    ErrUart,
    ErrNoPll,
    Unknown,
}

fn classify_line(line: &str) -> LineKind {
    let line = line.trim();
    if line.starts_with("PROBE") {
        return LineKind::Probe;
    }
    if line == "INIT PASS" {
        return LineKind::InitPass;
    }
    if line.starts_with("INIT FAIL") {
        return LineKind::InitFail;
    }
    if line == "SMOKE PASS" {
        return LineKind::SmokePass;
    }
    if line.starts_with("SMOKE FAIL") {
        return LineKind::SmokeFail;
    }
    if line == "SMOKE SKIP" {
        return LineKind::SmokeSkip;
    }
    if line == "READY" {
        return LineKind::Ready;
    }
    if line.starts_with("STATUS") {
        return LineKind::Status;
    }
    if line == "RESET" {
        return LineKind::Reset;
    }
    if let Some(rest) = line.strip_prefix("TEST ") {
        let mut parts = rest.split_whitespace();
        if let (Some(id), Some(kind)) = (parts.next(), parts.next()) {
            if id.len() == 1 {
                let test_id = id.chars().next().unwrap_or('?');
                match kind {
                    "START" => return LineKind::TestStart(test_id),
                    "PROGRESS" => return LineKind::TestProgress(test_id),
                    "PASS" => return LineKind::TestPass(test_id),
                    "FAIL" => return LineKind::TestFail(test_id),
                    _ => {}
                }
            }
        }
    }
    if line.starts_with("W FAIL") {
        return LineKind::WriteFail;
    }
    if line.starts_with("W TIMEOUT") {
        return LineKind::WriteTimeout;
    }
    if line.starts_with("W OK ") {
        return LineKind::WriteOk;
    }
    if line.starts_with("D ERR RANGE") {
        return LineKind::DumpErrRange;
    }
    if line.starts_with("D TIMEOUT") {
        return LineKind::DumpTimeout;
    }
    if line.starts_with("D ") {
        return LineKind::DumpOk;
    }
    if line.starts_with("PHASE ") {
        return LineKind::Phase;
    }
    if let Some(rest) = line.strip_prefix("SWEEP DONE ") {
        if let Ok(count) = rest.trim().parse::<u32>() {
            return LineKind::SweepDone(count);
        }
    }
    if line.starts_with("SWEEP ") {
        if line.ends_with(" PASS") {
            return LineKind::SweepPass;
        }
        if line.ends_with(" FAIL") {
            return LineKind::SweepFail;
        }
    }
    if line.starts_with("ERR CMD") {
        return LineKind::ErrCmd;
    }
    if line.starts_with("ERR UART") {
        return LineKind::ErrUart;
    }
    if line.starts_with("ERR NOPLL") {
        return LineKind::ErrNoPll;
    }
    LineKind::Unknown
}

fn is_failure_kind(kind: &LineKind) -> bool {
    matches!(
        kind,
        LineKind::InitFail
            | LineKind::SmokeFail
            | LineKind::TestFail(_)
            | LineKind::WriteFail
            | LineKind::WriteTimeout
            | LineKind::DumpTimeout
            | LineKind::DumpErrRange
            | LineKind::SweepFail
            | LineKind::ErrCmd
            | LineKind::ErrUart
            | LineKind::ErrNoPll
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CommandExpectation {
    Status,
    Test(char),
    Write,
    Dump,
    ResetBoot,
    Phase,
    Sweep,
    ErrorReply,
}

fn expectation_for_command(cmd: &str) -> CommandExpectation {
    let cmd = cmd.trim();
    match cmd {
        "?" => CommandExpectation::Status,
        "S" => CommandExpectation::Test('S'),
        "R" => CommandExpectation::Test('R'),
        "F" => CommandExpectation::Test('F'),
        "X" => CommandExpectation::ResetBoot,
        "P+" | "P-" => CommandExpectation::Phase,
        _ if cmd.starts_with("W ") => CommandExpectation::Write,
        _ if cmd.starts_with("D ") => CommandExpectation::Dump,
        _ if cmd == "A" || cmd.starts_with("A ") => CommandExpectation::Sweep,
        _ => CommandExpectation::ErrorReply,
    }
}

fn response_is_terminal(kind: &LineKind, expectation: CommandExpectation) -> bool {
    if matches!(
        kind,
        LineKind::ErrCmd | LineKind::ErrUart | LineKind::ErrNoPll
    ) {
        return true;
    }
    match expectation {
        CommandExpectation::Status => matches!(kind, LineKind::Status),
        CommandExpectation::Test(test_id) => matches!(
            kind,
            LineKind::TestPass(id) | LineKind::TestFail(id) if *id == test_id
        ),
        CommandExpectation::Write => matches!(
            kind,
            LineKind::WriteOk | LineKind::WriteFail | LineKind::WriteTimeout
        ),
        CommandExpectation::Dump => matches!(
            kind,
            LineKind::DumpOk | LineKind::DumpTimeout | LineKind::DumpErrRange
        ),
        CommandExpectation::ResetBoot => matches!(kind, LineKind::Ready),
        CommandExpectation::Phase => matches!(kind, LineKind::Phase | LineKind::ErrNoPll),
        CommandExpectation::Sweep => matches!(kind, LineKind::SweepDone(_) | LineKind::ErrNoPll),
        CommandExpectation::ErrorReply => false,
    }
}

struct BootTracker {
    seen_probe: bool,
    seen_reset: bool,
    seen_init_pass: bool,
    seen_smoke_pass: bool,
    seen_ready: bool,
    saw_failure: bool,
}

impl BootTracker {
    fn new() -> Self {
        Self {
            seen_probe: false,
            seen_reset: false,
            seen_init_pass: false,
            seen_smoke_pass: false,
            seen_ready: false,
            saw_failure: false,
        }
    }

    fn observe(&mut self, kind: &LineKind) {
        match kind {
            LineKind::Probe => self.seen_probe = true,
            LineKind::Reset => self.seen_reset = true,
            LineKind::InitPass => self.seen_init_pass = true,
            LineKind::SmokePass => self.seen_smoke_pass = true,
            LineKind::Ready => self.seen_ready = true,
            _ => {}
        }
        if is_failure_kind(kind) {
            self.saw_failure = true;
        }
    }

    fn passed(&self, require_reset: bool) -> bool {
        !self.saw_failure
            && self.seen_probe
            && self.seen_init_pass
            && self.seen_smoke_pass
            && self.seen_ready
            && (!require_reset || self.seen_reset)
    }
}

struct CommandTracker {
    expectation: CommandExpectation,
    complete: bool,
    saw_failure: bool,
    sweep_done_count: Option<u32>,
}

impl CommandTracker {
    fn new(expectation: CommandExpectation) -> Self {
        Self {
            expectation,
            complete: false,
            saw_failure: false,
            sweep_done_count: None,
        }
    }

    fn observe(&mut self, kind: &LineKind) {
        if is_failure_kind(kind) {
            self.saw_failure = true;
        }
        if let LineKind::SweepDone(count) = kind {
            self.sweep_done_count = Some(*count);
            if *count == 0 {
                self.saw_failure = true;
            }
        }
        if response_is_terminal(kind, self.expectation) {
            self.complete = true;
        }
    }

    fn passed(&self) -> bool {
        if !self.complete || self.saw_failure {
            return false;
        }
        if self.expectation == CommandExpectation::Sweep {
            matches!(self.sweep_done_count, Some(count) if count > 0)
        } else {
            true
        }
    }
}

struct LineReader {
    buf: Vec<u8>,
}

impl LineReader {
    fn new() -> Self {
        Self { buf: Vec::new() }
    }

    fn feed(&mut self, bytes: &[u8]) -> Vec<String> {
        let mut lines = Vec::new();
        for &byte in bytes {
            if byte == b'\r' || byte == b'\n' {
                if !self.buf.is_empty() {
                    lines.push(String::from_utf8_lossy(&self.buf).into_owned());
                    self.buf.clear();
                }
            } else {
                self.buf.push(byte);
            }
        }
        lines
    }
}

fn emit_line(line: &str, log_file: &mut Option<File>) -> io::Result<()> {
    let mut stdout = io::stdout().lock();
    writeln!(stdout, "{line}")?;
    stdout.flush()?;
    if let Some(file) = log_file.as_mut() {
        writeln!(file, "{line}")?;
        file.flush()?;
    }
    Ok(())
}

fn read_lines(port: &mut dyn SerialPort, reader: &mut LineReader) -> io::Result<Vec<String>> {
    let mut raw = [0u8; 256];
    let mut lines = Vec::new();
    loop {
        match port.read(&mut raw) {
            Ok(0) => break,
            Ok(count) => lines.extend(reader.feed(&raw[..count])),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                ) =>
            {
                break;
            }
            Err(error) => return Err(error),
        }
    }
    Ok(lines)
}

fn wait_for_boot(
    port: &mut dyn SerialPort,
    reader: &mut LineReader,
    timeout: Duration,
    require_reset: bool,
    log_file: &mut Option<File>,
) -> io::Result<bool> {
    let mut tracker = BootTracker::new();
    let deadline = Instant::now() + timeout;
    loop {
        for line in read_lines(port, reader)? {
            emit_line(&line, log_file)?;
            let kind = classify_line(&line);
            tracker.observe(&kind);
        }
        if tracker.seen_ready {
            return Ok(tracker.passed(require_reset));
        }
        if Instant::now() >= deadline {
            eprintln!("ERROR: timeout waiting for boot report");
            return Ok(false);
        }
    }
}

fn wait_for_command(
    port: &mut dyn SerialPort,
    reader: &mut LineReader,
    cmd: &str,
    timeout: Duration,
    log_file: &mut Option<File>,
) -> io::Result<bool> {
    let cmd = cmd.trim();
    port.write_all(cmd.as_bytes())?;
    port.write_all(b"\r\n")?;
    port.flush()?;

    if cmd == "X" {
        return wait_for_boot(port, reader, timeout, true, log_file);
    }

    let expectation = expectation_for_command(cmd);
    let mut tracker = CommandTracker::new(expectation);
    let deadline = Instant::now() + timeout;
    loop {
        for line in read_lines(port, reader)? {
            emit_line(&line, log_file)?;
            let kind = classify_line(&line);
            tracker.observe(&kind);
        }
        if tracker.complete {
            return Ok(tracker.passed());
        }
        if Instant::now() >= deadline {
            eprintln!("ERROR: timeout waiting for command response");
            return Ok(false);
        }
    }
}

fn run(args: Args) -> io::Result<bool> {
    let mut log_file = match &args.log {
        Some(path) => Some(File::create(path)?),
        None => None,
    };
    let mut port = serialport::new(&args.port, args.baud)
        .timeout(Duration::from_millis(10))
        .open()?;
    let timeout = Duration::from_millis(args.timeout_ms);
    let mut reader = LineReader::new();
    let mut success = true;

    if args.auto && !wait_for_boot(&mut *port, &mut reader, timeout, false, &mut log_file)? {
        success = false;
    }

    if let Some(cmd) = &args.cmd {
        if !wait_for_command(&mut *port, &mut reader, cmd, timeout, &mut log_file)? {
            success = false;
        }
    }

    if !args.auto && args.cmd.is_none() {
        let deadline = Instant::now() + timeout;
        let mut saw_failure = false;
        loop {
            for line in read_lines(&mut *port, &mut reader)? {
                emit_line(&line, &mut log_file)?;
                if is_failure_kind(&classify_line(&line)) {
                    saw_failure = true;
                }
            }
            if Instant::now() >= deadline {
                break;
            }
        }
        success = !saw_failure;
    }

    Ok(success)
}

fn main() -> ExitCode {
    let args = Args::parse();
    match run(args) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("ERROR: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_boot_and_test_lines() {
        assert_eq!(
            classify_line("PROBE P0 chipclk=180 sample=0 extra=0 cas=3\r"),
            LineKind::Probe
        );
        assert_eq!(classify_line("INIT PASS"), LineKind::InitPass);
        assert_eq!(
            classify_line("INIT FAIL code=IF cycles=000186a0"),
            LineKind::InitFail
        );
        assert_eq!(classify_line("SMOKE PASS"), LineKind::SmokePass);
        assert_eq!(
            classify_line("SMOKE FAIL id=12 addr=00000100 got=00000000 exp=a5a45b5a"),
            LineKind::SmokeFail
        );
        assert_eq!(classify_line("SMOKE SKIP"), LineKind::SmokeSkip);
        assert_eq!(classify_line("READY"), LineKind::Ready);
        assert_eq!(classify_line("STATUS stage=P0 chipclk=180 sample=0 extra=0 cas=3 init=1 smoke=1 lastfail=0 phase=00000000"), LineKind::Status);
        assert_eq!(classify_line("RESET"), LineKind::Reset);
        assert_eq!(classify_line("TEST S START"), LineKind::TestStart('S'));
        assert_eq!(classify_line("TEST S PASS"), LineKind::TestPass('S'));
        assert_eq!(
            classify_line("TEST R PROGRESS bank=0 row=0"),
            LineKind::TestProgress('R')
        );
        assert_eq!(
            classify_line("TEST R FAIL id=2001 addr=0001ff00 got=00000000 exp=a5a5a5a5"),
            LineKind::TestFail('R')
        );
        assert_eq!(classify_line("TEST F PASS"), LineKind::TestPass('F'));
    }

    #[test]
    fn classifies_command_responses_and_errors() {
        assert_eq!(classify_line("W OK 00000020 a5a55a5a"), LineKind::WriteOk);
        assert_eq!(
            classify_line("W FAIL 00000020 00000000 a5a55a5a"),
            LineKind::WriteFail
        );
        assert_eq!(classify_line("W TIMEOUT 00000020"), LineKind::WriteTimeout);
        assert_eq!(classify_line("D 00000020 a5a55a5a"), LineKind::DumpOk);
        assert_eq!(classify_line("D TIMEOUT 00000020"), LineKind::DumpTimeout);
        assert_eq!(classify_line("D ERR RANGE"), LineKind::DumpErrRange);
        assert_eq!(classify_line("PHASE 00000004"), LineKind::Phase);
        assert_eq!(classify_line("SWEEP 00000004 PASS"), LineKind::SweepPass);
        assert_eq!(classify_line("SWEEP 00000004 FAIL"), LineKind::SweepFail);
        assert_eq!(classify_line("SWEEP DONE 12"), LineKind::SweepDone(12));
        assert_eq!(classify_line("ERR CMD"), LineKind::ErrCmd);
        assert_eq!(classify_line("ERR UART"), LineKind::ErrUart);
        assert_eq!(classify_line("ERR NOPLL"), LineKind::ErrNoPll);
        assert_eq!(classify_line("something else"), LineKind::Unknown);
    }

    #[test]
    fn failure_classification_targets_protocol_failures_only() {
        assert!(is_failure_kind(&LineKind::InitFail));
        assert!(is_failure_kind(&LineKind::TestFail('R')));
        assert!(is_failure_kind(&LineKind::WriteTimeout));
        assert!(is_failure_kind(&LineKind::SweepFail));
        assert!(is_failure_kind(&LineKind::ErrCmd));
        assert!(!is_failure_kind(&LineKind::Probe));
        assert!(!is_failure_kind(&LineKind::SmokeSkip));
        assert!(!is_failure_kind(&LineKind::TestStart('S')));
        assert!(!is_failure_kind(&LineKind::SweepPass));
        assert!(!is_failure_kind(&LineKind::Status));
    }

    #[test]
    fn maps_commands_to_terminal_responses() {
        assert_eq!(expectation_for_command("?"), CommandExpectation::Status);
        assert_eq!(expectation_for_command("S"), CommandExpectation::Test('S'));
        assert_eq!(expectation_for_command("R"), CommandExpectation::Test('R'));
        assert_eq!(expectation_for_command("F"), CommandExpectation::Test('F'));
        assert_eq!(expectation_for_command("X"), CommandExpectation::ResetBoot);
        assert_eq!(expectation_for_command("P+"), CommandExpectation::Phase);
        assert_eq!(expectation_for_command("A 64"), CommandExpectation::Sweep);
        assert_eq!(
            expectation_for_command("W 00000020 a5a55a5a"),
            CommandExpectation::Write
        );
        assert_eq!(
            expectation_for_command("D 00000020"),
            CommandExpectation::Dump
        );
        assert_eq!(
            expectation_for_command("bogus"),
            CommandExpectation::ErrorReply
        );

        assert!(response_is_terminal(
            &LineKind::TestPass('S'),
            CommandExpectation::Test('S')
        ));
        assert!(!response_is_terminal(
            &LineKind::TestPass('R'),
            CommandExpectation::Test('S')
        ));
        assert!(!response_is_terminal(
            &LineKind::TestStart('S'),
            CommandExpectation::Test('S')
        ));
        assert!(response_is_terminal(
            &LineKind::WriteTimeout,
            CommandExpectation::Write
        ));
        assert!(response_is_terminal(
            &LineKind::DumpErrRange,
            CommandExpectation::Dump
        ));
        assert!(response_is_terminal(
            &LineKind::ErrNoPll,
            CommandExpectation::Phase
        ));
        assert!(response_is_terminal(
            &LineKind::SweepDone(4),
            CommandExpectation::Sweep
        ));
        assert!(response_is_terminal(
            &LineKind::ErrCmd,
            CommandExpectation::Status
        ));
    }

    #[test]
    fn boot_tracker_requires_probe_init_smoke_and_ready() {
        let mut tracker = BootTracker::new();
        for line in [
            "PROBE P0 chipclk=180 sample=0 extra=0 cas=3",
            "INIT PASS",
            "SMOKE PASS",
            "READY",
        ] {
            tracker.observe(&classify_line(line));
        }
        assert!(tracker.passed(false));
        assert!(!tracker.passed(true));
    }

    #[test]
    fn boot_tracker_accepts_reset_boot_and_rejects_failures() {
        let mut reset_tracker = BootTracker::new();
        for line in [
            "RESET",
            "PROBE P0 chipclk=180 sample=0 extra=0 cas=3",
            "INIT PASS",
            "SMOKE PASS",
            "READY",
        ] {
            reset_tracker.observe(&classify_line(line));
        }
        assert!(reset_tracker.passed(true));

        let mut fail_tracker = BootTracker::new();
        for line in [
            "PROBE P0 chipclk=180 sample=0 extra=0 cas=3",
            "INIT FAIL code=IF cycles=000186a0",
            "SMOKE SKIP",
            "READY",
        ] {
            fail_tracker.observe(&classify_line(line));
        }
        assert!(!fail_tracker.passed(false));
    }

    #[test]
    fn command_tracker_handles_test_and_write_responses() {
        let mut smoke = CommandTracker::new(expectation_for_command("S"));
        smoke.observe(&classify_line("TEST S START"));
        assert!(!smoke.complete);
        smoke.observe(&classify_line("TEST S PASS"));
        assert!(smoke.complete);
        assert!(smoke.passed());

        let mut write_timeout = CommandTracker::new(expectation_for_command("W 00000020 a5a55a5a"));
        write_timeout.observe(&classify_line("W TIMEOUT 00000020"));
        assert!(write_timeout.complete);
        assert!(!write_timeout.passed());

        let mut status = CommandTracker::new(expectation_for_command("?"));
        status.observe(&classify_line("STATUS stage=P0 chipclk=180 sample=0 extra=0 cas=3 init=1 smoke=1 lastfail=0 phase=00000000"));
        assert!(status.complete);
        assert!(status.passed());
    }

    #[test]
    fn command_tracker_checks_sweep_done_count() {
        let mut passed = CommandTracker::new(expectation_for_command("A 64"));
        passed.observe(&classify_line("SWEEP 00000000 PASS"));
        passed.observe(&classify_line("SWEEP DONE 1"));
        assert!(passed.complete);
        assert!(passed.passed());

        let mut zero = CommandTracker::new(expectation_for_command("A 64"));
        zero.observe(&classify_line("SWEEP DONE 0"));
        assert!(zero.complete);
        assert!(!zero.passed());

        let mut fail = CommandTracker::new(expectation_for_command("A 64"));
        fail.observe(&classify_line("SWEEP 00000001 FAIL"));
        fail.observe(&classify_line("SWEEP DONE 3"));
        assert!(!fail.passed());

        let mut no_pll = CommandTracker::new(expectation_for_command("A 64"));
        no_pll.observe(&classify_line("ERR NOPLL"));
        assert!(no_pll.complete);
        assert!(!no_pll.passed());
    }

    #[test]
    fn line_reader_handles_crlf_chunks_and_partial_lines() {
        let mut reader = LineReader::new();
        assert!(reader.feed(b"PR").is_empty());
        assert_eq!(
            reader.feed(b"OBE P0\r\nINIT PASS\r"),
            vec!["PROBE P0", "INIT PASS"]
        );
        assert!(reader.feed(b"\n").is_empty());
        assert_eq!(reader.feed(b"READY\r\n"), vec!["READY"]);
    }
}
