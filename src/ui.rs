//! Dungeon's own stderr rendering. Styling (colour, Unicode glyphs, in-place
//! progress) applies only when stderr is a terminal, NO_COLOR is unset and TERM
//! is not `dumb`; otherwise the same words are printed plainly.

use crate::Result;
use std::fmt::Display;
use std::io::{IsTerminal, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

// Readable on light and dark backgrounds: bold cyan or yellow turns bright and fades on
// white, and Windows PowerShell's old window has magenta as its background. The scripts
// for other computers have the same styles in style.sh and scripts/install.sh.
/// Headings and questions.
const BOLD: &str = "\x1b[1m";
/// What to type or copy.
const ACCENT: &str = "\x1b[36m";
const DIM: &str = "\x1b[2m";
const GREEN: &str = "\x1b[32m";
const YELLOW: &str = "\x1b[33m";
const RED: &str = "\x1b[1;31m";
const SPINNER: [char; 10] = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];
const BANNER: &str = "  _   _   _   _   _
 | |_| |_| |_| |_| |
 |      _____      |   D U N G E O N
 |     |     |     |
 |_____|_____|_____|";

static VERBOSE: AtomicBool = AtomicBool::new(false);

pub(crate) fn init(verbose: bool) {
    VERBOSE.store(verbose, Ordering::Relaxed);
}

pub(crate) fn verbose() -> bool {
    VERBOSE.load(Ordering::Relaxed)
}

fn wanted() -> bool {
    std::env::var_os("NO_COLOR").is_none()
        && std::env::var_os("TERM").is_none_or(|term| term != "dumb")
}

fn styled() -> bool {
    static STYLED: OnceLock<bool> = OnceLock::new();
    *STYLED.get_or_init(|| std::io::stderr().is_terminal() && wanted())
}

/// The same for standard output.
pub(crate) fn styled_out() -> bool {
    static STYLED: OnceLock<bool> = OnceLock::new();
    *STYLED.get_or_init(|| std::io::stdout().is_terminal() && wanted())
}

fn paint(style: &str, text: impl Display) -> String {
    if styled() {
        format!("{style}{text}\x1b[0m")
    } else {
        text.to_string()
    }
}

/// `text` without control characters, and each command in backticks painted by `paint`.
/// Every message goes through this, so `text` must not be painted before.
fn commands(text: &str, paint: impl Fn(&str, String) -> String) -> String {
    let text = clean_text(text);
    let parts: Vec<&str> = text.split('`').collect();
    if parts.len().is_multiple_of(2) {
        return text;
    }
    let painted = parts.iter().enumerate().map(|(i, part)| match i % 2 {
        0 => part.to_string(),
        _ => paint(ACCENT, format!("`{part}`")),
    });
    painted.collect()
}

fn marked(text: &str) -> String {
    commands(text, paint)
}

/// A plain line, with the commands in it accented.
pub(crate) fn say(text: &str) {
    eprintln!("{}", marked(text));
}

/// `say` for standard output.
pub(crate) fn say_out(text: &str) {
    println!("{}", commands(text, paint_out));
}

fn glyph(fancy: &'static str, plain: &'static str) -> &'static str {
    if styled() { fancy } else { plain }
}

pub(crate) fn banner() {
    for line in BANNER.lines() {
        eprintln!("{}", paint(ACCENT, line));
    }
    eprintln!(
        "{}",
        paint(DIM, "A persistent container for your coding agents.")
    );
}

pub(crate) fn section(title: &str) {
    eprintln!();
    eprintln!("{} {}", paint(DIM, glyph("──", "--")), paint(BOLD, title));
}

pub(crate) fn kv(key: &str, value: impl Display) {
    eprintln!("  {}  {value}", paint(DIM, format!("{key:<10}")));
}

/// `1 file`, `2 files`.
pub(crate) fn count(n: impl TryInto<u64>, noun: &str) -> String {
    let n = n.try_into().unwrap_or(u64::MAX);
    format!("{n} {noun}{}", if n == 1 { "" } else { "s" })
}

pub(crate) fn note(text: &str) {
    eprintln!("{} {}", paint(DIM, "note:"), marked(text));
}

static LATER: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// A note that is not urgent: shown after everything else, once the agent has
/// closed, instead of scrolling past before it opens.
pub(crate) fn later(text: &str) {
    if let Ok(mut notes) = LATER.lock() {
        notes.push(text.into());
    }
}

pub(crate) fn flush_later() {
    let notes = LATER.lock().map(|mut n| std::mem::take(&mut *n));
    for text in notes.unwrap_or_default() {
        note(&text);
    }
}

/// Continuation lines align under the first line's text.
pub(crate) fn warn(text: &str) {
    for (i, line) in text.lines().enumerate() {
        let line = marked(line);
        if i == 0 {
            eprintln!("{} {line}", paint(YELLOW, "warning:"));
        } else {
            eprintln!("         {line}");
        }
    }
}

fn ok_mark() -> String {
    paint(GREEN, glyph("✓", "[ok]"))
}

fn failed_mark() -> String {
    paint(RED, glyph("×", "[failed]"))
}

pub(crate) fn ok(text: &str) {
    eprintln!("{} {}", ok_mark(), marked(text));
}

pub(crate) fn failed(text: &str) {
    eprintln!("{} {}", failed_mark(), marked(text));
}

/// The top-level error line.
pub(crate) fn error(message: impl Display) {
    let message = message.to_string();
    // Errors with advice are sentences; end them like one.
    let end = if message.contains(". ") && !message.ends_with(['.', ':', '?', '\n']) {
        "."
    } else {
        ""
    };
    eprintln!("{} {}{end}", paint(RED, "dungeon:"), marked(&message));
}

pub(crate) fn command(text: &str) -> String {
    paint(ACCENT, text)
}

pub(crate) fn dim(text: &str) -> String {
    paint(DIM, text)
}

/// Something to copy, alone on its line below what it is.
pub(crate) fn value(label: &str, value: &str) {
    eprintln!("  {}\n    {}", paint(DIM, label), paint(ACCENT, value));
}

/// Something to paste, on standard output.
pub(crate) fn paste(text: &str) -> String {
    paint_out(ACCENT, text.into())
}

/// A name that starts a line of standard output.
pub(crate) fn name(text: &str) -> String {
    paint_out(BOLD, text.into())
}

/// A dungeon's state, for standard output.
pub(crate) fn state(text: &str) -> String {
    if text == "running" {
        paint_out(GREEN, text.into())
    } else {
        text.into()
    }
}

/// The names above columns of standard output.
pub(crate) fn columns(text: &str) -> String {
    paint_out(DIM, text.into())
}

/// A padded label and a fact, on standard output.
pub(crate) fn row(label: &str, text: &str) {
    println!(
        "{} {}",
        paint_out(DIM, label.into()),
        commands(&clean(text), paint_out)
    );
}

/// Print a prompt without a newline. The label before ` [choices]` is bold.
pub(crate) fn prompt(text: &str) -> Result<()> {
    let label = text.find(" [").unwrap_or(text.trim_end().len());
    eprint!("{}{}", paint(BOLD, &text[..label]), &text[label..]);
    std::io::stderr().flush()?;
    Ok(())
}

/// The boundary printed before a vendor CLI takes over the terminal.
pub(crate) fn login_start(vendor: &str) {
    let rule = paint(DIM, glyph("──", "--"));
    eprintln!();
    eprintln!("{rule} {} {rule}", paint(BOLD, format!("{vendor} sign-in")));
    let _ = std::io::stderr().flush();
}

/// Untrusted names cannot forge headings, warnings or prompts.
pub(crate) fn clean(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { '?' } else { c })
        .collect()
}

/// `clean` for text that may have several lines, such as an error.
pub(crate) fn clean_text(text: &str) -> String {
    text.replace("\r\n", "\n")
        .chars()
        .map(|c| match c {
            '\n' | '\t' => c,
            c if c.is_control() => '?',
            c => c,
        })
        .collect()
}

/// The name of a changed file above what changed in it, for standard output.
pub(crate) fn diff_heading(what: &str, name: &str) -> String {
    paint_out(BOLD, format!("== {what}: {}", clean(name)))
}

/// A cleaned line of a file's changes, for standard output. Tabs stay.
pub(crate) fn diff_line(line: &str) -> String {
    let text = clean_text(line);
    match line.as_bytes().first() {
        Some(b'+') => paint_out(GREEN, text),
        Some(b'-') => paint_out(RED, text),
        Some(b'@') => paint_out(DIM, text),
        _ => text,
    }
}

fn paint_out(style: &str, text: String) -> String {
    if styled_out() {
        format!("{style}{text}\x1b[0m")
    } else {
        text
    }
}

/// One indented, cleaned line per item.
pub(crate) fn clean_lines(items: &[String]) -> String {
    let lines: Vec<String> = items.iter().map(|i| format!("  {}", clean(i))).collect();
    lines.join("\n")
}

fn size(bytes: u64) -> String {
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..1_048_576 => format!("{:.1} KiB", bytes as f64 / 1024.0),
        _ => format!("{:.1} MiB", bytes as f64 / 1_048_576.0),
    }
}

/// A size that is read at a glance: two or three digits, in the units disks are sold in.
pub(crate) fn amount(bytes: u64) -> String {
    let (mut value, mut units) = (bytes as f64, ["B", "KB", "MB", "GB", "TB"].iter());
    let mut unit = units.next();
    while value >= 999.5
        && let Some(next) = units.next()
    {
        value /= 1000.0;
        unit = Some(next);
    }
    let digits = usize::from(value < 9.95 && bytes >= 1000);
    format!("{value:.digits$} {}", unit.unwrap_or(&""))
}

/// Everything shown before a configuration import is approved. Document
/// files (`DOCUMENTS`) outside `listed` entries are counted per directory;
/// every other file is listed, and `--verbose` lists them all.
pub(crate) struct Review<'a> {
    pub title: &'a str,
    pub source: &'a Path,
    pub destination: &'a str,
    pub entries: &'a [String],
    pub files: &'a [(PathBuf, u64)],
    pub skipped: &'a [String],
    /// Directory entries whose files are always listed in full.
    pub listed: &'a [&'a str],
    /// (label, names, guidance) for entries left out unless named explicitly.
    pub omitted: (&'a str, &'a [String], &'a str),
    pub notes: &'a [&'a str],
    pub warnings: &'a [&'a str],
}

const DOCUMENTS: &[&str] = &["md", "json", "jsonc", "yaml", "yml", "txt"];

fn document(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| DOCUMENTS.contains(&ext.to_ascii_lowercase().as_str()))
}

pub(crate) fn review(r: &Review<'_>) {
    section(r.title);
    kv("From", crate::paths::tilde(r.source));
    kv("To", r.destination);
    eprintln!();
    let total: u64 = r.files.iter().map(|(_, bytes)| bytes).sum();
    eprintln!(
        "{}  {}, {}",
        paint(BOLD, "Copy"),
        count(r.files.len(), "file"),
        size(total)
    );
    let line = |bytes: u64, indent: &str, path: &Path| {
        let size = paint(DIM, format!("  {:>9}", size(bytes)));
        eprintln!("{size}  {indent}{}", clean(&path.display().to_string()));
    };
    let mut collapsed = false;
    for entry in r.entries {
        let files: Vec<_> = r
            .files
            .iter()
            .filter(|(p, _)| p.starts_with(entry))
            .collect();
        if let [(path, bytes)] = files.as_slice()
            && path == Path::new(entry)
        {
            line(*bytes, "", path);
            continue;
        }
        let heading = paint(BOLD, format!("{}/", clean(entry)));
        let full = verbose() || r.listed.contains(&entry.as_str());
        let (counted, shown): (Vec<_>, Vec<_>) = files
            .iter()
            .copied()
            .partition(|(path, _)| !full && document(path));
        if counted.is_empty() {
            eprintln!("  {heading} ({})", files.len());
        } else {
            let bytes: u64 = files.iter().map(|(_, bytes)| bytes).sum();
            eprintln!("  {heading} ({}, {})", files.len(), size(bytes));
            collapsed = true;
        }
        for (path, bytes) in shown {
            line(*bytes, "  ", path.strip_prefix(entry).unwrap_or(path));
        }
        if !counted.is_empty() {
            let text = format!("{} not listed", count(counted.len(), "document"));
            eprintln!("               {}", paint(DIM, text));
        }
    }
    if collapsed {
        eprintln!();
        eprintln!(
            "{}",
            paint(
                DIM,
                "Documents are only counted. `dungeon --verbose ...` lists every file."
            )
        );
    }
    if !r.skipped.is_empty() {
        eprintln!();
        eprintln!("{}", paint(DIM, "Skipped"));
        for skipped in r.skipped {
            eprintln!("  {}", clean(skipped));
        }
    }
    let (label, names, guidance) = r.omitted;
    omitted(label, names, guidance);
    eprintln!();
    for note in r.notes {
        eprintln!("{note}");
    }
    for warning in r.warnings {
        warn(warning);
    }
    eprintln!();
}

/// Entries left out of a default selection, with how to opt in.
pub(crate) fn omitted(label: &str, names: &[String], guidance: &str) {
    if names.is_empty() {
        return;
    }
    let names: Vec<String> = names.iter().map(|n| clean(n)).collect();
    eprintln!();
    eprintln!("{} {}", paint(YELLOW, label), names.join(", "));
    say(guidance);
}

/// Labels for a long, non-interactive command run by `run`.
pub(crate) struct Task<'a> {
    pub running: &'a str,
    pub done: &'a str,
    pub failed: &'a str,
    pub output: &'a str,
    pub build_steps: bool,
}

/// Run a non-interactive command. Quiet by default: output is captured and
/// replayed only on failure. With `--verbose` it streams to the terminal.
pub(crate) fn run(command: &mut Command, task: Task<'_>) -> Result<ExitStatus> {
    let start = Instant::now();
    let live = styled() && !verbose();
    if !live {
        eprintln!("{} ...", task.running);
    }
    if verbose() {
        let status = crate::question::keep_answers(command).status()?;
        finish(&task, status, None, start);
        return Ok(status);
    }
    // The reader has its own offset. `into_file` unlinks the path at once, so
    // an interrupted run leaves no captured output behind.
    let log = tempfile::NamedTempFile::new()?;
    let mut reader = log.reopen()?;
    let mut child = command
        .stdin(Stdio::null())
        .stdout(log.as_file().try_clone()?)
        .stderr(log.into_file())
        .spawn()?;
    let (mut pending, mut step, mut frame) = (Vec::new(), None, 0);
    let status = loop {
        let exited = child.try_wait()?;
        if task.build_steps {
            reader.read_to_end(&mut pending)?;
            if let Some(end) = pending.iter().rposition(|b| *b == b'\n') {
                for line in String::from_utf8_lossy(&pending[..end]).lines() {
                    let next = build_step(line).or(step);
                    if next != step && crate::question::token().is_some() {
                        eprintln!("{}", detail(next, start));
                    }
                    step = next;
                }
                pending.drain(..=end);
            }
            if pending.len() > 1 << 16 {
                pending.clear();
            }
        }
        if let Some(status) = exited {
            break status;
        }
        if live {
            let spinner = paint(ACCENT, SPINNER[frame % SPINNER.len()]);
            let detail = paint(DIM, detail(step, start));
            eprint!("\r\x1b[2K{spinner} {}  {detail}", task.running);
            let _ = std::io::stderr().flush();
            frame += 1;
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    if live {
        eprint!("\r\x1b[2K");
    }
    finish(&task, status, step, start);
    if !status.success() {
        let mut output = Vec::new();
        reader.seek(SeekFrom::Start(0))?;
        reader.read_to_end(&mut output)?;
        let text: String = String::from_utf8_lossy(&output)
            .chars()
            .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
            .collect();
        eprintln!();
        eprintln!("{}", paint(DIM, task.output));
        eprint!("{text}");
        if !text.is_empty() && !text.ends_with('\n') {
            eprintln!();
        }
        eprintln!();
    }
    Ok(status)
}

fn finish(task: &Task<'_>, status: ExitStatus, step: Option<(u32, u32)>, start: Instant) {
    let (mark, text, step) = if status.success() {
        (ok_mark(), task.done, None)
    } else {
        (failed_mark(), task.failed, step)
    };
    eprintln!("{mark} {text}  {}", paint(DIM, detail(step, start)));
}

fn detail(step: Option<(u32, u32)>, start: Instant) -> String {
    let secs = start.elapsed().as_secs();
    let clock = if secs >= 3600 {
        format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
    } else {
        format!("{:02}:{:02}", secs / 60, secs % 60)
    };
    match step {
        Some((n, m)) => format!("step {n}/{m}  {clock}"),
        None => clock,
    }
}

/// `n/m` from Podman `STEP n/m:`, legacy Docker `Step n/m :` and BuildKit
/// `#5 [n/m] ...` or `#5 [stage n/m] ...` lines.
fn build_step(line: &str) -> Option<(u32, u32)> {
    let line = line.trim();
    let token = if let Some(rest) = line
        .strip_prefix("STEP ")
        .or_else(|| line.strip_prefix("Step "))
    {
        let (token, tail) = rest.split_once(':')?;
        (tail.is_empty() || tail.starts_with(' ')).then_some(())?;
        token.trim_end()
    } else {
        let rest = line.strip_prefix('#')?;
        let (id, rest) = rest.split_once(" [")?;
        id.bytes().all(|b| b.is_ascii_digit()).then_some(())?;
        rest.split_once(']')?.0.rsplit(' ').next()?
    };
    let (n, m) = token.split_once('/')?;
    let (n, m) = (n.parse::<u32>().ok()?, m.parse::<u32>().ok()?);
    (n >= 1 && n <= m).then_some((n, m))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_use_bytes_then_one_decimal_binary_units() {
        assert_eq!(size(0), "0 B");
        assert_eq!(size(1000), "1000 B");
        assert_eq!(size(6963), "6.8 KiB");
        assert_eq!(size(184_320), "180.0 KiB");
        assert_eq!(size(5 << 20), "5.0 MiB");
    }

    #[test]
    fn amounts_have_two_or_three_digits() {
        for (bytes, text) in [
            (0, "0 B"),
            (7, "7 B"),
            (999, "999 B"),
            (1000, "1.0 KB"),
            (9_960, "10 KB"),
            (312_400_000, "312 MB"),
            (999_600_000, "1.0 GB"),
            (1_234_000_000, "1.2 GB"),
            (5_000_000_000_000_000, "5000 TB"),
        ] {
            assert_eq!(amount(bytes), text);
        }
    }

    #[test]
    fn build_steps_are_parsed_only_from_step_lines() {
        assert_eq!(build_step("STEP 3/9: RUN apt-get update\n"), Some((3, 9)));
        assert_eq!(build_step("Step 3/9 : RUN apt-get update"), Some((3, 9)));
        assert_eq!(build_step("#5 [3/9] RUN apt-get update"), Some((3, 9)));
        assert_eq!(build_step("#7 [stage-1 4/9] COPY x y"), Some((4, 9)));
        for line in [
            "STEP 10/9: RUN x",
            "STEP 0/9: FROM x",
            "STEP 3/0: FROM x",
            "#5 [internal] load build definition",
            "#5 0.231 Get:1 http://deb.debian.org trixie InRelease",
            "Temporary failure resolving 'deb.debian.org'",
            "STEP 3/9 RUN x",
            "",
        ] {
            assert_eq!(build_step(line), None, "{line}");
        }
    }

    #[test]
    fn control_characters_are_replaced() {
        assert_eq!(clean("a\x1b[2Kb\r\nwarning\t"), "a?[2Kb??warning?");
        assert_eq!(diff_line(" \ta\x1b[2Kb\r"), " \ta?[2Kb?");
        assert_eq!(clean("plain/ü.md"), "plain/ü.md");
    }

    #[test]
    fn only_whole_commands_in_backticks_are_accented() {
        let shown = |text| commands(text, |_, command| format!("<{command}>"));
        assert_eq!(shown("Run `a b`, then `c`."), "Run <`a b`>, then <`c`>.");
        assert_eq!(shown("`a`"), "<`a`>");
        assert_eq!(shown("a ` b"), "a ` b");
        assert_eq!(shown("plain"), "plain");
        // Text from outside cannot bring its own styles; an error keeps its lines.
        assert_eq!(shown("\x1b[31m `a\x1b[m`\r\n\tb\r"), "?[31m <`a?[m`>\n\tb?");
    }

    #[test]
    fn run_gives_the_command_no_stdin_and_returns_its_failing_status() {
        let mut command = Command::new("sh");
        command.args(["-c", "read line || exit 3"]);
        let status = run(
            &mut command,
            Task {
                running: "Testing",
                done: "Tested",
                failed: "Test failed",
                output: "Test output:",
                build_steps: true,
            },
        )
        .unwrap();
        assert_eq!(status.code(), Some(3));
    }
}
