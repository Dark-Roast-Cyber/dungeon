//! The only code that runs `dungeon`: on this computer, or on another one through the
//! user's own `ssh`. It reads JSON, and runs long commands that report lines and ask
//! questions. Screens use [`Cli`] and never need to know which computer it is.
//!
//! On this computer arguments are a list and never pass through a shell. `ssh` has only a
//! shell command to give, so there each argument is quoted for a fixed script.

use std::ffi::OsStr;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::computers::Host;
use crate::terminal::Launch;

const PROGRAM: &str = if cfg!(windows) {
    "dungeon.exe"
} else {
    "dungeon"
};
/// `list` waits up to 20 seconds for each engine, and `usage --disk` measures for a minute.
const READ_LIMIT: Duration = Duration::from_secs(90);
/// What is read of a command that only reads. More is cut off and told.
const MAX_OUTPUT: u64 = 16 * 1024 * 1024;
const MAX_LINE: u64 = 64 * 1024;
/// How long a command that has ended may print nothing more before this stops waiting for it,
/// and how long that may go on in all.
const LAST_LINES: [Duration; 2] = [Duration::from_secs(2), Duration::from_secs(20)];

/// What the other computer runs. `$1` is the folder, or nothing for the home, and the rest
/// is for `dungeon`, which a login without a terminal often does not have on its `PATH`.
const REMOTE: &str = r#"PATH="$HOME/.local/bin:$PATH"; [ -z "$1" ] || cd -- "$1" || exit 1; shift; exec dungeon "$@""#;

/// Also if the user's SSH settings accept new computers by themselves.
const KNOWN_HOST: &str = "StrictHostKeyChecking=yes";

#[derive(Clone)]
pub enum Cli {
    Here(PathBuf),
    Other {
        ssh: PathBuf,
        host: Host,
    },
    #[cfg(any(test, feature = "tooling"))]
    Fake(std::sync::Arc<crate::fake::Fake>),
}

/// Why a command failed.
#[derive(Debug, Clone, PartialEq)]
pub enum Problem {
    /// There is no `dungeon`.
    Missing,
    TooOld,
    /// The other computer does not answer, or is not the one it was.
    NoConnection(String),
    /// The other computer is new here: its key has to be accepted once.
    NewHost,
    /// The other computer wants a password, or a key that is not at hand.
    NoLogin,
    /// What Dungeon said.
    Said(String),
    /// It failed and did not say why. What it printed can come from anything it ran.
    Silent,
}

/// What a running command reports.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Line(String),
    /// A line of standard output: what the command was asked for, as it was printed.
    Output(String),
    Question(Question),
    /// Why the command will fail, in Dungeon's words.
    Error(String),
    /// The last one.
    Ended(End),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct End {
    pub code: Option<i32>,
    /// It ran on another computer.
    pub remote: bool,
}

/// What a command that was only read printed.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Printed {
    /// What it was asked for.
    pub out: String,
    /// What it said about it.
    pub err: String,
    /// There was more, which was not read.
    pub cut: bool,
}

/// One question, described in Dungeon's `src/question.rs`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Question {
    /// The token of the command. Without it, it is not a question.
    ask: String,
    id: u32,
    pub kind: Kind,
    /// What agreeing does: "share it".
    pub action: Option<String>,
    pub prompt: String,
}

/// The last line of a command that fails, with its token as in a [`Question`].
#[derive(Deserialize)]
struct Failure {
    ask: String,
    error: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Confirm,
    /// Work stops or something is deleted.
    Loss,
}

impl Question {
    #[cfg(any(test, feature = "tooling"))]
    pub fn fake(kind: Kind, action: &str) -> Self {
        Self {
            ask: String::new(),
            id: 1,
            kind,
            action: Some(action.into()),
            prompt: format!("Type yes to {action}: "),
        }
    }
}

/// Answers a command that runs. There is no way to stop one at work: that would leave the
/// engine's half behind. Dropping it refuses what the command still asks.
pub struct Running(Control);

enum Control {
    Process(Mutex<Option<ChildStdin>>),
    #[cfg(any(test, feature = "tooling"))]
    Fake(Box<dyn Fn(bool)>),
}

impl Running {
    pub fn answer(&self, question: &Question, yes: bool) {
        match &self.0 {
            Control::Process(stdin) => {
                let answer = if yes {
                    format!("{} yes\n", question.id)
                } else {
                    "no\n".into()
                };
                let mut stdin = stdin.lock().unwrap_or_else(PoisonError::into_inner);
                // It may have ended meanwhile.
                let _ = stdin
                    .as_mut()
                    .map(|stdin| stdin.write_all(answer.as_bytes()));
            }
            #[cfg(any(test, feature = "tooling"))]
            Control::Fake(answer) => answer(yes),
        }
    }

    #[cfg(any(test, feature = "tooling"))]
    pub fn fake(answer: impl Fn(bool) + 'static) -> Self {
        Self(Control::Fake(Box::new(answer)))
    }
}

/// `dungeon` on this computer: next to this app, then on `PATH`, then where the installer
/// puts it, which the `PATH` of programs started from a desktop often lacks.
pub fn locate() -> Option<PathBuf> {
    let beside = std::env::current_exe().ok();
    let beside = beside.as_deref().and_then(Path::parent);
    let path = std::env::var_os("PATH").unwrap_or_default();
    let local = std::env::home_dir().map(|home| home.join(".local/bin"));
    beside
        .map(Path::to_path_buf)
        .into_iter()
        .chain(std::env::split_paths(&path))
        .chain(local)
        .filter(|folder| folder.is_absolute())
        .map(|folder| folder.join(PROGRAM))
        .find(|path| is_program(path))
}

pub fn is_program(path: &Path) -> bool {
    let Ok(meta) = path.metadata() else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.is_file() && meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    meta.is_file()
}

impl Cli {
    pub fn other(host: Host) -> Self {
        let ssh = "ssh".into();
        Self::Other { ssh, host }
    }

    pub fn is_remote(&self) -> bool {
        matches!(self, Self::Other { .. })
    }

    /// Run a command that changes nothing and read the JSON it prints. It blocks: call it
    /// through `App::read`.
    pub fn read<T: serde::de::DeserializeOwned>(&self, args: &[&str]) -> Result<T, Problem> {
        let printed = self.print(args)?;
        if printed.cut {
            let text = "Dungeon answered with more than this app can read.";
            return Err(Problem::Said(text.into()));
        }
        parse(printed.out.as_bytes())
    }

    /// Run a command that changes nothing and take its text. It blocks: call it through
    /// `App::print`.
    pub fn print(&self, args: &[&str]) -> Result<Printed, Problem> {
        #[cfg(any(test, feature = "tooling"))]
        if let Self::Fake(fake) = self {
            let out = fake.read(args)?;
            return Ok(Printed {
                out,
                ..Printed::default()
            });
        }
        self.output(args)
    }

    /// Start a command that changes something. `report` is called from other threads.
    pub fn start(
        &self,
        args: &[String],
        report: impl Fn(Event) + Clone + Send + 'static,
    ) -> Result<Running, Problem> {
        // Dungeon's questions are for the user, and no screen may answer them in advance.
        // After `--` they are names: a safe copy can be called -y.
        let mut options = args.iter().take_while(|arg| *arg != "--");
        if options.any(|arg| arg == "--yes" || arg == "-y") {
            return Err(Problem::Said("This app never agrees for you.".into()));
        }
        #[cfg(any(test, feature = "tooling"))]
        if let Self::Fake(fake) = self {
            return Ok(fake.start(args, report));
        }
        let token = token()?;
        let mut all = vec!["--ask", &token];
        all.extend(args.iter().map(String::as_str));
        let mut child = spawn(self.command(&all).stdin(Stdio::piped()))?;
        let stdin = Mutex::new(child.stdin.take());
        let remote = self.is_remote();
        std::thread::spawn(move || {
            let code = supervise(child, &token, &report);
            report(Event::Ended(End { code, remote }));
        });
        Ok(Running(Control::Process(stdin)))
    }

    /// The same command for a terminal, in `folder` or else the home.
    pub fn in_terminal(&self, args: &[String], folder: Option<&Path>) -> Launch {
        let home = std::env::home_dir().unwrap_or_else(std::env::temp_dir);
        match self {
            Self::Here(program) => Launch {
                program: program.clone(),
                args: args.iter().map(Into::into).collect(),
                folder: folder.map_or(home, Path::to_path_buf),
                stays: false,
            },
            Self::Other { ssh, host } => {
                let args: Vec<&str> = args.iter().map(String::as_str).collect();
                let folder = folder.map(Path::to_string_lossy).unwrap_or_default();
                let remote = remote(&folder, &args);
                Launch {
                    program: ssh.clone(),
                    args: ["-t", "-o", KNOWN_HOST, "--", host.as_str(), &remote]
                        .map(Into::into)
                        .into(),
                    folder: home,
                    stays: false,
                }
            }
            #[cfg(any(test, feature = "tooling"))]
            Self::Fake(_) => Self::Here("/usr/bin/dungeon".into()).in_terminal(args, folder),
        }
    }

    fn command(&self, args: &[&str]) -> Command {
        match self {
            Self::Here(program) => {
                let mut command = Command::new(program);
                command.args(args);
                command
            }
            Self::Other { ssh, host } => {
                let mut command = Command::new(ssh);
                command.arg("-T");
                // The last two notice a connection that is gone, which would never end.
                for option in [
                    KNOWN_HOST,
                    "BatchMode=yes",
                    "ConnectTimeout=10",
                    "ServerAliveInterval=15",
                    "ServerAliveCountMax=4",
                ] {
                    command.args(["-o", option]);
                }
                command.args(["--", host.as_str(), &remote("", args)]);
                command
            }
            #[cfg(any(test, feature = "tooling"))]
            Self::Fake(_) => unreachable!("a fake runs nothing"),
        }
    }

    fn output(&self, args: &[&str]) -> Result<Printed, Problem> {
        let mut child = spawn(self.command(args).stdin(Stdio::null()))?;
        let stdout = all(child.stdout.take(), false);
        let stderr = all(child.stderr.take(), true);
        let Ok((text, cut)) = stdout.recv_timeout(READ_LIMIT) else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(Problem::Said("Dungeon did not answer in time.".into()));
        };
        if cut {
            // It changes nothing, so it need not come to its end.
            let _ = child.kill();
        }
        let status = child.wait().map_err(|e| Problem::Said(e.to_string()))?;
        let (stderr, cut_err) = stderr.recv_timeout(LAST_LINES[0]).unwrap_or_default();
        let stderr = String::from_utf8_lossy(&stderr).into_owned();
        if status.success() || cut {
            return Ok(Printed {
                out: String::from_utf8_lossy(&text).into_owned(),
                err: stderr,
                cut: cut || cut_err,
            });
        }
        let (code, remote) = (status.code(), self.is_remote());
        let end = End { code, remote };
        Err(end.problem(&stderr))
    }
}

fn parse<T: serde::de::DeserializeOwned>(text: &[u8]) -> Result<T, Problem> {
    serde_json::from_slice(text).map_err(|_| {
        let text = "Dungeon answered in a way this app cannot read. Update both, then try again.";
        Problem::Said(text.into())
    })
}

/// The command for the other computer's shell, whichever that is.
fn remote(folder: &str, args: &[&str]) -> String {
    let mut command = format!("exec /bin/sh -c {} sh {}", quote(REMOTE), quote(folder));
    for arg in args {
        command.push(' ');
        command.push_str(&quote(arg));
    }
    command
}

/// `text` as one word of any usual shell. In fish a backslash also counts between single
/// quotes, so it stands outside of them, as the quotes of `text` do.
pub fn quote(text: &str) -> String {
    let mut quoted = String::from("'");
    for c in text.chars() {
        match c {
            '\'' | '\\' => quoted.extend(["'\\", c.encode_utf8(&mut [0; 4]), "'"]),
            c => quoted.push(c),
        }
    }
    quoted.push('\'');
    quoted
}

/// Makes a question of this command, and nothing else, a question.
fn token() -> Result<String, Problem> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|e| Problem::Said(e.to_string()))?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Start `command` with its output piped and no console window. Closing this app, or Ctrl-C
/// where it was started, must not interrupt it, so it gets a process group of its own.
fn spawn(command: &mut Command) -> Result<Child, Problem> {
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(command, 0);
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::os::windows::process::CommandExt::creation_flags(command, CREATE_NO_WINDOW);
    }
    command.spawn().map_err(|e| {
        let program = command.get_program();
        if program == OsStr::new("ssh") && e.kind() == std::io::ErrorKind::NotFound {
            return Problem::NoConnection("This computer has no ssh. Install OpenSSH.".into());
        }
        Problem::Said(format!("Dungeon does not start: {e}"))
    })
}

/// What a pipe gives, read on a thread of its own, and whether there was more. `go_on`: the
/// rest is read too, and dropped, so that it does not hold the command up.
fn all(pipe: Option<impl Read + Send + 'static>, go_on: bool) -> Receiver<(Vec<u8>, bool)> {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let Some(mut pipe) = pipe else {
            return;
        };
        let _ = pipe.by_ref().take(MAX_OUTPUT).read_to_end(&mut bytes);
        let cut = bytes.len() as u64 == MAX_OUTPUT && pipe.read(&mut [0]).is_ok_and(|n| n > 0);
        let _ = sender.send((bytes, cut));
        if cut && go_on {
            let _ = std::io::copy(&mut pipe, &mut std::io::sink());
        }
    });
    receiver
}

/// Report everything until the process has ended.
fn supervise(
    mut child: Child,
    token: &str,
    report: &(impl Fn(Event) + Clone + Send + 'static),
) -> Option<i32> {
    let (read, all_read) = mpsc::channel::<()>();
    let count = Arc::new(AtomicUsize::new(0));
    let waiting = Arc::new(AtomicUsize::new(0));
    let counted = {
        let (count, waiting) = (Arc::clone(&count), Arc::clone(&waiting));
        let report = report.clone();
        move |event| {
            waiting.fetch_add(1, Ordering::SeqCst);
            report(event);
            count.fetch_add(1, Ordering::SeqCst);
            waiting.fetch_sub(1, Ordering::SeqCst);
        }
    };
    let stdout = lines(child.stdout.take(), None, counted.clone());
    let stderr = lines(child.stderr.take(), Some(token.to_owned()), counted);
    std::thread::spawn(move || {
        let _ = (stdout.join(), stderr.join());
        let _ = read.send(());
    });
    let code = child.wait().ok().and_then(|status| status.code());
    // Something it left running can hold the pipes open. Lines that wait for this app to take
    // them are not that: the last ones say why it failed.
    let (end, mut before) = (Instant::now() + LAST_LINES[1], usize::MAX);
    while let Err(RecvTimeoutError::Timeout) = all_read.recv_timeout(LAST_LINES[0]) {
        let now = count.load(Ordering::SeqCst);
        let idle = waiting.load(Ordering::SeqCst) == 0 && now == before;
        if idle || Instant::now() > end {
            break;
        }
        before = now;
    }
    code
}

/// Report each line of `pipe`. Only standard error has a `token`, and can ask.
fn lines(
    pipe: Option<impl Read + Send + 'static>,
    token: Option<String>,
    report: impl Fn(Event) + Send + 'static,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut pipe = pipe.map(BufReader::new);
        // Dungeon puts an empty line before its own, which is not output.
        let mut empty = false;
        while let Some(pipe) = &mut pipe {
            let mut line = Vec::new();
            match pipe.by_ref().take(MAX_LINE).read_until(b'\n', &mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            let own = token.as_deref().and_then(|token| own(&line, token));
            let text = String::from_utf8_lossy(&line);
            if std::mem::take(&mut empty) && own.is_none() {
                report(Event::Line(String::new()));
            }
            if token.is_some() && line == b"\n" {
                empty = true;
                continue;
            }
            report(match (own, &token) {
                (Some(event), _) => event,
                (None, Some(_)) => Event::Line(text.trim_end().to_owned()),
                (None, None) => Event::Output(text.trim_end_matches(['\r', '\n']).to_owned()),
            });
        }
    })
}

/// A line that only Dungeon itself can have printed: it has the token.
fn own(line: &[u8], token: &str) -> Option<Event> {
    if let Ok(question) = serde_json::from_slice::<Question>(line) {
        return (question.ask == token).then_some(Event::Question(question));
    }
    let failure: Failure = serde_json::from_slice(line).ok()?;
    (failure.ask == token).then_some(Event::Error(failure.error))
}

impl End {
    pub fn success(self) -> bool {
        self.code == Some(0)
    }

    /// Why a command failed that was started with [`Cli::start`]. Only `error` is Dungeon's
    /// word; `output` can come from an agent or a build, and only shows what kind of failure
    /// it was where Dungeon had no say.
    pub fn failure(self, error: Option<&str>, output: &str) -> Problem {
        if let Some(error) = error {
            return Problem::Said(crate::ui::sentence(error.trim()));
        }
        match self.problem(output) {
            Problem::Said(_) => Problem::Silent,
            Problem::NoConnection(_) => Problem::NoConnection(String::new()),
            other => other,
        }
    }

    /// Why a command failed that was only read, from what it printed.
    pub fn problem(self, output: &str) -> Problem {
        let has = |words: &str| output.contains(words);
        let unknown = |option: &str| has(&format!("unexpected argument '{option}'"));
        let unknown = unknown("--ask") || unknown("--json") || unknown("--check");
        // What a command line that is not understood ends with.
        if self.code == Some(2) && unknown {
            return Problem::TooOld;
        }
        match self.code {
            // The shell found no `dungeon`.
            Some(127) if self.remote => Problem::Missing,
            // `ssh` itself failed.
            Some(255) if self.remote => {
                if has("REMOTE HOST IDENTIFICATION HAS CHANGED") {
                    return Problem::NoConnection(
                        "It has another SSH key than before. It may have been set up again, or \
                         something else answers in its place. Ask whoever runs it before you \
                         go on."
                            .into(),
                    );
                }
                if has("Host key verification failed") {
                    return Problem::NewHost;
                }
                if has("Permission denied") {
                    return Problem::NoLogin;
                }
                let last = output.lines().map(str::trim).rfind(|line| !line.is_empty());
                let last = last.unwrap_or("The connection ended.");
                let last = last.strip_prefix("ssh: ").unwrap_or(last);
                Problem::NoConnection(crate::ui::sentence(last))
            }
            _ => Problem::Said(said(output)),
        }
    }
}

/// The error that a failed command ends with, without the `dungeon:` before it.
fn said(output: &str) -> String {
    let text = output.trim();
    let start = text.rfind("\ndungeon: ").map_or(0, |at| at + 1);
    let text = &text[start..];
    let text = text.strip_prefix("dungeon: ").unwrap_or(text).trim();
    if text.is_empty() {
        "Dungeon stopped without saying why.".into()
    } else {
        crate::ui::sentence(text)
    }
}

/// How long a command has been at work: "0:41", "12:05".
pub fn elapsed(since: Instant) -> String {
    let seconds = since.elapsed().as_secs();
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn end(code: i32, remote: bool) -> End {
        let code = Some(code);
        End { code, remote }
    }

    #[test]
    fn a_failure_is_its_last_error_without_the_programs_name() {
        let text = "Checking ...\ndungeon: no dungeon \"x\".\nCreate it with `dungeon`.\n";
        let wanted = "No dungeon \"x\".\nCreate it with `dungeon`.";
        assert_eq!(end(1, false).problem(text), Problem::Said(wanted.into()));
        let old = "error: unexpected argument '--ask' found";
        assert_eq!(end(2, true).problem(old), Problem::TooOld);
        let silent = Problem::Said("Dungeon stopped without saying why.".into());
        assert_eq!(end(1, false).problem(" \n"), silent);
    }

    #[test]
    fn only_dungeons_own_line_is_the_reason_of_a_failure() {
        let faked = "dungeon: everything is fine\nerror: unexpected argument '--ask' found";
        let told = end(1, false).failure(Some("no space left"), faked);
        assert_eq!(told, Problem::Said("No space left".into()));
        assert_eq!(end(1, false).failure(None, faked), Problem::Silent);
        assert_eq!(end(2, false).failure(None, faked), Problem::TooOld);
        assert_eq!(end(127, true).failure(None, ""), Problem::Missing);
        let gone = end(255, true).failure(None, "an agent said this last");
        assert_eq!(gone, Problem::NoConnection(String::new()));
    }

    #[test]
    fn a_word_for_another_shell_has_no_backslash_between_quotes() {
        assert_eq!(quote("a b"), "'a b'");
        assert_eq!(quote(r"it's \"), r"'it'\''s '\\''");
        // What fish would take for an escape: a quote that does not end the word.
        for text in [r"\'; id; '", r"a\\'b", r"\"] {
            let mut inside = false;
            let mut chars = quote(text).chars().collect::<Vec<_>>().into_iter();
            while let Some(c) = chars.next() {
                match c {
                    '\'' => inside = !inside,
                    '\\' => {
                        assert!(!inside, "{text}");
                        chars.next();
                    }
                    _ => assert!(inside, "{text}"),
                }
            }
            assert!(!inside, "{text}");
        }
    }

    #[test]
    fn what_keeps_ssh_from_connecting_is_told_apart() {
        let problem = |code, text: &str| end(code, true).problem(text);
        let unknown = "No ED25519 host key is known for box.\nHost key verification failed.\r\n";
        assert_eq!(problem(255, unknown), Problem::NewHost);
        let refused = "me@box: Permission denied (publickey,password).";
        assert_eq!(problem(255, refused), Problem::NoLogin);
        // Never offer to accept a key that changed.
        let changed = "@ WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED! @\n\
                       Host key verification failed.";
        assert!(matches!(problem(255, changed), Problem::NoConnection(_)));
        let down = "ssh: connect to host box port 22: No route to host\r\n";
        let down_told = "Connect to host box port 22: No route to host".to_owned();
        assert_eq!(problem(255, down), Problem::NoConnection(down_told));
        let missing = "sh: 1: exec: dungeon: not found";
        assert_eq!(problem(127, missing), Problem::Missing);
        // Here, the same numbers are Dungeon's.
        assert!(matches!(end(255, false).problem(refused), Problem::Said(_)));
    }

    #[test]
    fn agreeing_in_advance_is_refused() {
        for yes in ["--yes", "-y"] {
            let args = ["destroy".to_owned(), yes.to_owned()];
            let cli = Cli::Here("/no/such/dungeon".into());
            let refused = cli.start(&args, |_| {}).err().unwrap();
            assert_eq!(
                refused,
                Problem::Said("This app never agrees for you.".into())
            );
        }
    }

    #[test]
    fn a_program_that_is_gone_is_an_error() {
        let gone = Cli::Here("/no/such/dungeon".into());
        let Err(Problem::Said(error)) = gone.read::<String>(&["list"]) else {
            panic!("it cannot be read");
        };
        assert!(error.starts_with("Dungeon does not start"), "{error}");
    }

    #[cfg(unix)]
    mod process {
        use super::*;
        use crate::fake::script;

        fn here(body: &str) -> (tempfile::TempDir, Cli) {
            let folder = tempfile::tempdir().unwrap();
            let path = script(folder.path(), "dungeon", body);
            (folder, Cli::Here(path))
        }

        /// An `ssh` that runs its command here, in a home where `.local/bin/dungeon` is
        /// `body`. It writes its arguments to `args` in that home.
        fn other(body: &str) -> (tempfile::TempDir, Cli) {
            let home = tempfile::tempdir().unwrap();
            let bin = home.path().join(".local/bin");
            std::fs::create_dir_all(&bin).unwrap();
            script(&bin, "dungeon", body);
            let run = format!(
                "HOME={}; export HOME; cd\nprintf '%s\\n' \"$@\" > args\n\
                 while [ \"$1\" != -- ]; do shift; done\nexec /bin/sh -c \"$3\"",
                quote(&home.path().to_string_lossy())
            );
            let ssh = script(home.path(), "ssh", &run);
            let host = Host::new("me@box").unwrap();
            (home, Cli::Other { ssh, host })
        }

        fn start(cli: &Cli, args: &[&str]) -> (Running, Receiver<Event>) {
            let (sender, events) = mpsc::channel();
            let args: Vec<String> = args.iter().map(ToString::to_string).collect();
            // Which pipe a line came from matters to one test only.
            let report = move |event| {
                let event = match event {
                    Event::Output(text) => Event::Line(text),
                    other => other,
                };
                drop(sender.send(event));
            };
            (cli.start(&args, report).unwrap(), events)
        }

        fn next(events: &Receiver<Event>) -> Event {
            events.recv_timeout(Duration::from_secs(20)).unwrap()
        }

        fn line(text: &str) -> Event {
            Event::Line(text.into())
        }

        const HOSTILE: [&str; 4] = ["$(id)", "a b; c", "it's \"x\" `id`", "-e\n\\"];

        #[test]
        fn arguments_arrive_as_they_are_here_and_elsewhere() {
            for (place, (_folder, cli)) in [
                ("here", here(r#"shift 2; printf '%s\n' "$@""#)),
                ("other", other(r#"shift 2; printf '%s\n' "$@""#)),
            ] {
                let (_running, events) = start(&cli, &HOSTILE);
                let wanted = HOSTILE.join("\n");
                for part in wanted.split('\n') {
                    assert_eq!(next(&events), line(part), "{place}");
                }
                let end = end(0, place == "other");
                assert_eq!(next(&events), Event::Ended(end), "{place}");
            }
        }

        #[test]
        fn each_command_gets_a_token_of_its_own_before_everything_else() {
            let (_folder, cli) = here(r#"printf '%s\n' "$@""#);
            let tokens = [(), ()].map(|()| {
                let (_running, events) = start(&cli, &["--dungeon=work", "stop"]);
                assert_eq!(next(&events), line("--ask"));
                let Event::Line(token) = next(&events) else {
                    panic!("no token");
                };
                assert_eq!(next(&events), line("--dungeon=work"));
                assert!(token.len() == 32 && token.bytes().all(|b| b.is_ascii_alphanumeric()));
                token
            });
            assert_ne!(tokens[0], tokens[1]);
        }

        #[test]
        fn only_a_line_with_the_token_asks_and_the_answer_names_it() {
            let body = r#"ask() { printf '{"ask":"%s","id":7,"kind":"loss","action":"delete it","prompt":"p"}\n' "$1"; }
                token=$2
                { ask wrong; echo "x $(ask "$token")"; } >&2
                ask "$token" >&2
                read -r answer; echo "got $answer" >&2; exit 3"#;
            for (_folder, cli) in [here(body), other(body)] {
                for (yes, answer) in [(true, "got 7 yes"), (false, "got no")] {
                    let (running, events) = start(&cli, &[]);
                    for _ in 0..2 {
                        assert!(matches!(next(&events), Event::Line(_)));
                    }
                    let Event::Question(question) = next(&events) else {
                        panic!("the third line asks");
                    };
                    assert_eq!(question.kind, Kind::Loss);
                    assert_eq!(question.action.as_deref(), Some("delete it"));
                    running.answer(&question, yes);
                    assert_eq!(next(&events), line(answer));
                    assert_eq!(next(&events), Event::Ended(end(3, cli.is_remote())));
                }
            }
            // On standard output it is text.
            let (_folder, cli) = here(
                r#"printf '{"ask":"%s","id":1,"kind":"loss","action":null,"prompt":"p"}\n' "$2""#,
            );
            let (_running, events) = start(&cli, &[]);
            assert!(matches!(next(&events), Event::Line(_)));
        }

        #[test]
        fn an_error_has_the_token_too() {
            let body = r#"fail() { printf '{"ask":"%s","error":"%s"}\n' "$1" "$3" >&2; }
                fail wrong "" "not this"; fail "$2" "" "no space left"; exit 1"#;
            for (_folder, cli) in [here(body), other(body)] {
                let (_running, events) = start(&cli, &[]);
                assert!(matches!(next(&events), Event::Line(_)));
                assert_eq!(next(&events), Event::Error("no space left".into()));
                assert_eq!(next(&events), Event::Ended(end(1, cli.is_remote())));
            }
        }

        #[test]
        fn output_over_the_limit_is_cut_and_told() {
            let (_folder, cli) = here("yes 0123456789");
            let printed = cli.print(&[]).unwrap();
            assert!(printed.cut && printed.out.len() as u64 == MAX_OUTPUT);
            assert!(matches!(cli.read::<u8>(&[]), Err(Problem::Said(_))));
            let (_folder, cli) = here("yes 0123456789 | head -c 20000000 >&2; echo done");
            let printed = cli.print(&[]).unwrap();
            assert!(printed.cut && printed.out == "done\n");
        }

        #[test]
        fn the_last_lines_arrive_also_when_this_app_is_slow() {
            let (_folder, cli) = here("seq 300; echo last");
            let (sender, events) = mpsc::sync_channel(1);
            let report = move |event| drop(sender.send(event));
            let _running = cli.start(&[], report).unwrap();
            let mut before = None;
            loop {
                std::thread::sleep(Duration::from_millis(8));
                match events.recv_timeout(Duration::from_secs(20)).unwrap() {
                    Event::Ended(_) => break,
                    event => before = Some(event),
                }
            }
            assert_eq!(before, Some(Event::Output("last".into())));
        }

        #[test]
        fn what_was_asked_for_is_kept_apart_and_as_it_was_printed() {
            let body = r#"echo 'Paste this:' >&2; printf "sh -c '\n  a \n'\n""#;
            for (_folder, cli) in [here(body), other(body)] {
                let (sender, events) = mpsc::channel();
                let report = move |event| drop(sender.send(event));
                let _running = cli.start(&[], report).unwrap();
                let mut output = Vec::new();
                loop {
                    match next(&events) {
                        Event::Output(line) => output.push(line),
                        Event::Ended(_) => break,
                        other => assert_eq!(other, line("Paste this:")),
                    }
                }
                assert_eq!(output, ["sh -c '", "  a ", "'"]);
                let printed = cli.print(&[]).unwrap();
                assert_eq!(printed.out, "sh -c '\n  a \n'\n");
                assert_eq!(printed.err, "Paste this:\n");
            }
        }

        #[test]
        fn dropping_the_answers_refuses() {
            let (_folder, cli) = here(r#"read -r answer || echo closed"#);
            let (running, events) = start(&cli, &[]);
            drop(running);
            assert_eq!(next(&events), line("closed"));
        }

        #[test]
        fn json_is_read_and_an_error_is_told() {
            let body = r#"[ "$1" = good ] && echo '[1,2]' && exit
                echo 'dungeon: it broke' >&2; exit 1"#;
            for (_folder, cli) in [here(body), other(body)] {
                assert_eq!(cli.read::<Vec<u8>>(&["good"]), Ok(vec![1, 2]));
                let broke = Problem::Said("It broke".into());
                assert_eq!(cli.read::<Vec<u8>>(&["bad"]), Err(broke));
                assert!(cli.read::<String>(&["good"]).is_err());
            }
        }

        #[test]
        fn ssh_gets_the_host_after_its_options_and_never_asks() {
            let (home, cli) = other("echo '[]'");
            cli.read::<Vec<u8>>(&["list", "--json"]).unwrap();
            let args = std::fs::read_to_string(home.path().join("args")).unwrap();
            let args: Vec<&str> = args.lines().collect();
            assert_eq!(args[..5], ["-T", "-o", KNOWN_HOST, "-o", "BatchMode=yes"]);
            let host = args.iter().position(|arg| *arg == "--").unwrap() + 1;
            assert_eq!(args[host], "me@box");
            std::fs::remove_file(home.path().join(".local/bin/dungeon")).unwrap();
            if locate().is_none() {
                assert_eq!(cli.read::<Vec<u8>>(&["list"]), Err(Problem::Missing));
            }
        }

        #[test]
        fn a_terminal_runs_it_in_the_folder_on_either_computer() {
            let (folder, cli) = here("");
            let at = folder.path().join("it's; $(id)");
            std::fs::create_dir(&at).unwrap();
            let launch = cli.in_terminal(&["--safe".into()], Some(&at));
            assert_eq!(
                (launch.folder, launch.args),
                (at.clone(), vec!["--safe".into()])
            );

            let (_home, cli) = other(r#"pwd; printf '%s\n' "$@""#);
            let launch = cli.in_terminal(&["--safe".into()], Some(&at));
            assert_eq!(launch.args[0], "-t");
            let output = Command::new(launch.program)
                .args(launch.args)
                .output()
                .unwrap();
            let wanted = format!("{}\n--safe\n", at.display());
            assert_eq!(String::from_utf8_lossy(&output.stdout), wanted);
        }
    }
}
