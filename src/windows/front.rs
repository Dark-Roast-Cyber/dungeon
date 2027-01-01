//! All of `dungeon.exe`: prepare the WSL distribution, keep it awake, and run the typed
//! command in it. Nothing here knows what a command means.

#[cfg(windows)]
use super::{ADDRESS, ALLOW_LOGIN, DNS_NAME, EXE, USER};
use super::{COMPLETE, DISTRO, FLAG, Request};
use crate::{Error, Result, question};
use std::ffi::OsStr;
use std::fs;
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The release binary for Linux x64 is built on this Ubuntu version.
const SYSTEM: &str = "Ubuntu-26.04";
const SETUP: &str = include_str!("setup.sh");
/// The Linux program, next to `dungeon.exe` in the archive.
const PROGRAM: &str = "dungeon-linux";
const COMPLETION: &str = include_str!("completion.ps1");
/// The words typed so far, one per line.
const WORDS: &str = "_DUNGEON_WORDS";
/// How Windows starts `dungeon.exe` when the user signs in.
const SIGN_IN: &str = "--at-sign-in";
/// Written before setup begins, so an interrupted one can be continued.
const STARTED: &str = "started";

pub(crate) struct Front {
    wsl: PathBuf,
    reg: PathBuf,
    /// `dungeon.exe` itself.
    exe: PathBuf,
    /// Records what was set up; without it a distribution named `dungeon` is not ours.
    stamp: PathBuf,
}

/// Without what follows `run`, `exec` or `ssh`, which is for another program.
fn own(args: &[String]) -> impl Iterator<Item = &String> {
    args.iter()
        .take_while(|arg| !["run", "exec", "ssh"].contains(&arg.as_str()))
}

fn token(args: &[String]) -> Option<&String> {
    own(args).skip_while(|arg| *arg != question::FLAG).nth(1)
}

/// The Linux program reports its own errors.
#[cfg(windows)]
pub(crate) fn report(error: &Error) {
    let args = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into());
    match token(&args.collect::<Vec<_>>()) {
        Some(token) => question::error(token, &error.to_string()),
        None => eprintln!("dungeon: {error}"),
    }
}

#[cfg(windows)]
pub(crate) fn run() -> Result<i32> {
    console::ignore_interrupts();
    let mut args = std::env::args_os()
        .skip(1)
        .map(|arg| arg.into_string())
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|_| Error::new("an argument has characters that Linux cannot take"))?;
    // Answered without WSL, so they work before it is set up.
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["-V" | "--version"] => {
            println!("dungeon {}", env!("DUNGEON_VERSION"));
            return Ok(0);
        }
        ["-h" | "--help" | "help"] => {
            print!("{}", crate::HELP);
            return Ok(0);
        }
        ["completion", "powershell"] => {
            print!("{COMPLETION}");
            return Ok(0);
        }
        _ => {}
    }
    let folder = |name: &str| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .ok_or_else(|| Error::new(format!("Windows did not set {name}")))
    };
    // By full path: a `wsl.exe` in the current folder must never run.
    let system = folder("SystemRoot")?.join("System32");
    let front = Front {
        wsl: system.join("wsl.exe"),
        reg: system.join("reg.exe"),
        exe: std::env::current_exe()?,
        stamp: folder("LOCALAPPDATA")?.join("dungeon").join("wsl-setup"),
    };
    if args == [SIGN_IN] {
        front.keep_awake()?;
        return Ok(0);
    }
    if let [flag, to @ ..] = &args[..]
        && flag == ALLOW_LOGIN
    {
        let to = match to {
            [name, port] => Some((
                name.as_str(),
                port.parse().map_err(|_| Error::new("no port"))?,
            )),
            [remove] if remove == "--remove" => None,
            _ => return Err(Error::new("expected NAME PORT or --remove")),
        };
        let data = folder("ProgramData")?.join("ssh");
        let mut key = String::new();
        std::io::stdin().read_line(&mut key)?;
        let home = folder("USERPROFILE")?;
        return super::allow_login::allow_login(&key, to, &system, &data, &home);
    }
    if std::env::var_os(COMPLETE).is_some() {
        // Pressing Tab must not set anything up.
        if fs::read_to_string(&front.stamp).is_ok_and(|text| text == STARTED || text.is_empty())
            || !front.stamp.exists()
        {
            return Ok(0);
        }
        let words = std::env::var(WORDS).unwrap_or_default();
        args = vec!["--".into()];
        args.extend(words.split('\n').map(String::from));
    }
    front.prepare(&args)?;
    front.keep_awake()?;
    let text = |path: PathBuf| path.to_string_lossy().into_owned();
    let address = address();
    // Looked up only where `connect` may be offered.
    let connects = args.is_empty() || args.iter().any(|arg| arg == "connect");
    let name = address
        .as_deref()
        .filter(|_| connects)
        .and_then(|ip| dns_name(&system, ip));
    front.pass_on(&Request {
        args,
        cwd: text(std::env::current_dir()?),
        home: text(folder("USERPROFILE")?),
        drives: "/mnt".into(),
        vars: ["DUNGEON_ENV", "NO_COLOR", "SSH_CONNECTION", COMPLETE]
            .iter()
            .filter_map(|name| Some((name.to_string(), std::env::var(name).ok()?)))
            .chain(address.map(|ip| (ADDRESS.into(), ip)))
            .chain(name.map(|name| (DNS_NAME.into(), name)))
            .chain(
                std::env::var("USERNAME")
                    .ok()
                    .map(|user| (USER.into(), user)),
            )
            .chain([(EXE.into(), text(front.exe.clone()))])
            .collect(),
    })
}

/// The address other computers use. Linux in WSL has one of its own.
#[cfg(windows)]
fn address() -> Option<String> {
    // Connecting a UDP socket picks a route and sends nothing.
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:9").ok()?;
    Some(socket.local_addr().ok()?.ip().to_string())
}

/// The name DNS has for this computer; DNS in WSL does not answer that. The Linux
/// program checks it.
#[cfg(windows)]
fn dns_name(system: &Path, ip: &str) -> Option<String> {
    let out = Command::new(system.join("nslookup.exe"))
        .args(["-timeout=2", "-retry=1", ip])
        .stdin(Stdio::null())
        .output()
        .ok()?;
    looked_up(&String::from_utf8_lossy(&out.stdout), ip)
}

/// The name in `nslookup` output, whose words depend on the language: two lines about
/// the DNS server, then the name and the address asked for.
#[cfg(any(windows, test))]
fn looked_up(text: &str, ip: &str) -> Option<String> {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let last = |line: &str| line.rsplit(char::is_whitespace).next().map(String::from);
    match lines[..] {
        [_, _, name, address, ..] if last(address)? == ip => last(name),
        _ => None,
    }
}

impl Front {
    fn wsl<S: AsRef<OsStr>>(&self, args: &[S]) -> Command {
        let mut command = Command::new(&self.wsl);
        // Its own messages are UTF-16 otherwise.
        command.env("WSL_UTF8", "1").args(args);
        command
    }

    /// `program` as root in the distribution.
    fn root(&self, program: &[&str]) -> Command {
        let mut command = self.wsl(&["--distribution", DISTRO, "--user", "root", "--exec"]);
        command.args(program);
        command
    }

    fn pass_on(&self, request: &Request) -> Result<i32> {
        let program = "/usr/local/bin/dungeon";
        let status = self
            .wsl(&["--distribution", DISTRO, "--cd", "~", "--exec", program])
            .args([FLAG, &request.encode()])
            .status()?;
        Ok(status.code().unwrap_or(1))
    }

    /// WSL stops a distribution once no `wsl.exe` uses it. This one has no window and
    /// ends by itself when no dungeon runs; see `keep-awake` in setup.sh.
    fn keep_awake(&self) -> Result<()> {
        let args = [
            "--distribution",
            DISTRO,
            "--exec",
            "/usr/local/lib/dungeon/keep-awake",
        ];
        #[cfg(windows)]
        console::start_alone(&self.wsl, &args)?;
        #[cfg(not(windows))]
        self.wsl(&args).spawn()?;
        Ok(())
    }

    /// Make sure the distribution exists and holds the Linux program shipped with this
    /// `dungeon.exe`.
    fn prepare(&self, args: &[String]) -> Result<()> {
        let program = self.exe.with_file_name(PROGRAM);
        let program = fs::read(&program).map_err(|e| {
            Error::new(format!(
                "{}: {e}. Unpack the whole Dungeon archive into one folder",
                program.display()
            ))
        })?;
        let wanted = self.fingerprint(&program);
        let recorded = fs::read_to_string(&self.stamp).unwrap_or_default();
        let present = self.present()?;
        if present && recorded == wanted {
            return Ok(());
        }
        if present && recorded.is_empty() {
            return Err(Error::new(format!(
                "there already is a WSL distribution named {DISTRO:?} that Dungeon did not make. Rename or remove it first; `wsl --list` shows yours"
            )));
        }
        if present && recorded != STARTED {
            eprintln!("Updating Dungeon's Linux system ...");
            return self.install(&program, &wanted);
        }
        self.confirm(args)?;
        fs::create_dir_all(self.stamp.parent().expect("inside a folder"))?;
        fs::write(&self.stamp, STARTED)?;
        if !present {
            let status = self
                .wsl(&["--install", "--distribution", SYSTEM, "--name", DISTRO])
                .args(["--no-launch", "--version", "2"])
                // Answers are for Dungeon, and its output is for whoever started it.
                .stdin(Stdio::null())
                .stdout(std::io::stderr())
                .status()?;
            if !status.success() {
                return Err(Error::new(
                    "WSL could not add the Linux system; the lines above say why. If they do not help, run `wsl --update` and try again",
                ));
            }
            // WSL reports success when it only switched on a part of Windows.
            if !self.present()? {
                return Err(Error::new(
                    "Windows must restart before it can run Linux. Restart it, then run the same command again",
                ));
            }
        }
        eprintln!("Installing Podman and Dungeon in it. This can take a few minutes ...");
        self.install(&program, &wanted)?;
        // Its settings, such as systemd, apply from the next start.
        self.wsl(&["--terminate", DISTRO])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .status()?;
        eprintln!("[ok] Dungeon is set up.");
        Ok(())
    }

    /// Changes with anything `install` puts in place.
    fn fingerprint(&self, program: &[u8]) -> String {
        use sha2::Digest;
        let mut hash = sha2::Sha256::new();
        hash.update(self.exe.as_os_str().as_encoded_bytes());
        hash.update(SETUP);
        hash.update(program);
        data_encoding::HEXLOWER.encode(&hash.finalize())
    }

    /// True when the distribution exists. An error when WSL itself is missing or old.
    fn present(&self) -> Result<bool> {
        let quiet = |arg: &[&str]| self.wsl(arg).stdin(Stdio::null()).output();
        // Also fails when WSL works but has no distribution yet.
        if let Ok(list) = quiet(&["--list", "--quiet"])
            && list.status.success()
        {
            let names = String::from_utf8_lossy(&list.stdout).replace(['\0', '\u{feff}'], "");
            return Ok(names.lines().any(|name| name.trim() == DISTRO));
        }
        // The WSL that old Windows versions carry has no `--version`.
        if quiet(&["--version"]).is_ok_and(|out| out.status.success()) {
            return Ok(false);
        }
        Err(Error::new(
            "Dungeon needs WSL, the Linux system in Windows. Open a terminal as administrator, run `wsl --install --no-distribution`, restart Windows, then try again",
        ))
    }

    fn confirm(&self, args: &[String]) -> Result<()> {
        eprintln!(
            "Dungeons run on Linux. This adds a small Linux system to Windows, only for Dungeon:\n\
             \x20 - a WSL distribution named {DISTRO:?} with {SYSTEM} and Podman (downloads several hundred MB)\n\
             \x20 - an entry that starts it when you sign in, so running dungeons come back\n\
             Your other WSL distributions stay as they are."
        );
        if own(args).any(|arg| arg == "-y" || arg == "--yes") {
            return Ok(());
        }
        const QUESTION: &str = "Type y to set it up: ";
        if let Some(token) = token(args) {
            return match question::ask(token, false, QUESTION)? {
                true => Ok(()),
                false => Err(Error::new("cancelled; nothing changed")),
            };
        }
        if !std::io::stdin().is_terminal() {
            return Err(Error::new(
                "setting this up needs your confirmation. Run `dungeon` in a terminal",
            ));
        }
        eprint!("{QUESTION}");
        let mut answer = String::new();
        std::io::stdin().read_line(&mut answer)?;
        if ["y", "yes"].contains(&answer.trim().to_lowercase().as_str()) {
            Ok(())
        } else {
            Err(Error::new("cancelled; nothing changed"))
        }
    }

    /// Put the Linux program and the settings in place, and start with Windows.
    fn install(&self, program: &[u8], fingerprint: &str) -> Result<()> {
        feed(self.root(&["tee", "/root/dungeon.new"]), program)?;
        feed(
            self.root(&["sh", "-s"]),
            SETUP.replace("\r\n", "\n").as_bytes(),
        )?;
        let start = format!("\"{}\" {SIGN_IN}", self.exe.display());
        let run = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
        let added = Command::new(&self.reg)
            .args(["add", run, "/v", "Dungeon", "/t", "REG_SZ", "/f", "/d"])
            .arg(start)
            .output();
        if !added.is_ok_and(|out| out.status.success()) {
            eprintln!(
                "note: Windows did not accept the sign-in entry. After signing in, run any `dungeon` command to start your dungeons."
            );
        }
        Ok(fs::write(&self.stamp, fingerprint)?)
    }
}

/// Run a command with `input`, showing its output only when it fails.
fn feed(mut command: Command, input: &[u8]) -> Result<()> {
    let mut log = tempfile::tempfile()?;
    let mut child = command
        .stdin(Stdio::piped())
        // `tee` repeats the program.
        .stdout(Stdio::null())
        .stderr(log.try_clone()?)
        .spawn()?;
    let mut pipe = child.stdin.take().expect("piped stdin");
    let sent = pipe.write_all(input);
    drop(pipe);
    if child.wait()?.success() && sent.is_ok() {
        return Ok(());
    }
    use std::io::{Read, Seek};
    let mut text = Vec::new();
    log.rewind()?;
    log.read_to_end(&mut text)?;
    eprintln!("{}", String::from_utf8_lossy(&text));
    Err(Error::new(
        "could not prepare Dungeon's Linux system; the lines above say why. Run the command again to retry",
    ))
}

/// The few Windows calls the standard library has no stable function for.
#[cfg(windows)]
mod console {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::ptr::{null, null_mut};

    const NO_WINDOW: u32 = 0x0800_0000;
    const LEAVE_JOB: u32 = 0x0100_0000;

    /// `STARTUPINFOW`; only its size is filled in.
    #[repr(C)]
    struct Startup {
        size: u32,
        text: [*const u16; 3],
        numbers: [u32; 8],
        show: [u16; 2],
        handles: [*mut c_void; 4],
    }

    /// `PROCESS_INFORMATION`
    #[repr(C)]
    struct Started {
        process: *mut c_void,
        thread: *mut c_void,
        ids: [u32; 2],
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetConsoleCtrlHandler(handler: extern "system" fn(u32) -> i32, add: i32) -> i32;
        fn CloseHandle(handle: *mut c_void) -> i32;
        fn CreateProcessW(
            program: *const u16,
            command_line: *mut u16,
            process_security: *const c_void,
            thread_security: *const c_void,
            inherit_handles: i32,
            flags: u32,
            environment: *const c_void,
            folder: *const u16,
            startup: *const Startup,
            started: *mut Started,
        ) -> i32;
    }

    /// Ctrl-C (0) and Ctrl-Break (1) are for the command in Linux; stay to return its
    /// exit code. Closing the window still ends this process.
    extern "system" fn ignore(event: u32) -> i32 {
        i32::from(event <= 1)
    }

    pub(super) fn ignore_interrupts() {
        // SAFETY: the handler is a plain function that lives as long as the process.
        unsafe { SetConsoleCtrlHandler(ignore, 1) };
    }

    /// Start a program that outlives this one, without a window. `args` need no quoting.
    ///
    /// It gets none of our handles: holding on to a pipe, it would keep a script that
    /// reads our output waiting. It also leaves our job, with which Windows' SSH server
    /// ends everything started in a session.
    pub(super) fn start_alone(program: &Path, args: &[&str]) -> std::io::Result<()> {
        let wide = |text: &std::ffi::OsStr| text.encode_wide().chain([0]).collect::<Vec<u16>>();
        let line = format!("\"{}\" {}", program.display(), args.join(" "));
        let program = wide(program.as_os_str());
        let startup = Startup {
            size: size_of::<Startup>() as u32,
            text: [null(); 3],
            numbers: [0; 8],
            show: [0; 2],
            handles: [null_mut(); 4],
        };
        // Leaving is refused where the job forbids it.
        for flags in [NO_WINDOW | LEAVE_JOB, NO_WINDOW] {
            let mut line = wide(line.as_ref());
            let mut started = Started {
                process: null_mut(),
                thread: null_mut(),
                ids: [0; 2],
            };
            // SAFETY: the structures match the Windows definitions, every pointer is null
            // or outlives the call, and the returned handles are closed once.
            unsafe {
                if CreateProcessW(
                    program.as_ptr(),
                    line.as_mut_ptr(),
                    null(),
                    null(),
                    0,
                    flags,
                    null(),
                    null(),
                    &startup,
                    &mut started,
                ) != 0
                {
                    CloseHandle(started.thread);
                    CloseHandle(started.process);
                    return Ok(());
                }
            }
        }
        Err(std::io::Error::last_os_error())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Keeps its distributions in the file `list` and logs every call.
    const WSL: &str = r#"#!/bin/sh
d=$(dirname "$0")
echo "$*" >> "$d/calls"
case "$*" in
  "--list --quiet") [ -s "$d/list" ] && cat "$d/list" ;;
  --version) [ ! -e "$d/no-wsl" ] ;;
  --install*) [ ! -e "$d/restart" ] || exit 0
    [ ! -e "$d/offline" ] && printf 'dungeon\r\n' >> "$d/list" ;;
  *"tee /root/dungeon.new") tee "$d/program" ;;
  *"--exec sh -s") cat > "$d/script"; echo why >&2; [ ! -e "$d/broken" ] ;;
  *--from-windows*) exit 7 ;;
esac
"#;

    fn front(dir: &Path) -> Front {
        for (name, body) in [("wsl", WSL), ("reg", WSL)] {
            crate::script::write_script(&dir.join(name), body);
        }
        fs::write(dir.join(PROGRAM), "linux program").unwrap();
        Front {
            wsl: dir.join("wsl"),
            reg: dir.join("reg"),
            exe: dir.join("dungeon.exe"),
            stamp: dir.join("state/wsl-setup"),
        }
    }

    #[test]
    fn sets_up_once_updates_in_place_and_leaves_foreign_distributions_alone() {
        let dir = tempfile::tempdir().unwrap();
        let at = |name: &str| dir.path().join(name);
        let front = front(dir.path());
        let calls = || {
            let text = fs::read_to_string(at("calls")).unwrap_or_default();
            let _ = fs::remove_file(at("calls"));
            text
        };
        let yes = ["share".to_string(), "--yes".into()];
        // Without a terminal nothing is added unasked.
        assert!(front.prepare(&[]).is_err());
        let agents = ["run", "claude", "-y"].map(String::from);
        assert!(front.prepare(&agents).is_err());
        assert!(!calls().contains("--install") && !front.stamp.exists());

        fs::write(at("no-wsl"), "").unwrap();
        let error = front.prepare(&yes).unwrap_err().to_string();
        assert!(error.contains("wsl --install --no-distribution"), "{error}");
        fs::remove_file(at("no-wsl")).unwrap();

        fs::write(at("offline"), "").unwrap();
        assert!(front.prepare(&yes).is_err());
        fs::remove_file(at("offline")).unwrap();
        fs::write(at("restart"), "").unwrap();
        let error = front.prepare(&yes).unwrap_err().to_string();
        assert!(error.contains("must restart"), "{error}");
        fs::remove_file(at("restart")).unwrap();

        // A setup that failed half-way continues without a second distribution.
        fs::write(at("broken"), "").unwrap();
        calls();
        assert!(front.prepare(&yes).is_err());
        assert!(calls().contains("--install --distribution Ubuntu-26.04 --name dungeon"));
        fs::remove_file(at("broken")).unwrap();
        front.prepare(&yes).unwrap();
        let log = calls();
        assert!(!log.contains("--install") && log.contains("--terminate dungeon"));
        assert!(log.contains("--at-sign-in"), "{log}");
        assert_eq!(fs::read(at("program")).unwrap(), b"linux program");
        assert_eq!(fs::read_to_string(at("script")).unwrap(), SETUP);

        front.prepare(&[]).unwrap();
        assert_eq!(calls(), "--list --quiet\n");
        front.keep_awake().unwrap();
        // A new version never stops running dungeons.
        fs::write(at(PROGRAM), "newer").unwrap();
        front.prepare(&[]).unwrap();
        assert!(!calls().contains("--terminate"));
        assert_eq!(fs::read(at("program")).unwrap(), b"newer");

        fs::remove_file(&front.stamp).unwrap();
        let error = front.prepare(&yes).unwrap_err().to_string();
        assert!(error.contains("did not make"), "{error}");
    }

    #[test]
    fn nslookup_answers_are_read_in_any_language() {
        let ip = "192.0.2.7";
        let text = "Server:  router\r\nAddress:  192.0.2.1\r\n\r\nName:    me.example.test\r\nAddress:  192.0.2.7\r\n\r\n";
        assert_eq!(looked_up(text, ip).unwrap(), "me.example.test");
        assert_eq!(
            looked_up("Server:  router\nAddress:  192.0.2.1\n\n", ip),
            None
        );
        assert_eq!(looked_up("", ip), None);
    }

    #[test]
    fn completion_script_keeps_empty_words_out_of_the_arguments() {
        assert!(COMPLETION.contains(COMPLETE) && COMPLETION.contains(WORDS));
    }

    #[test]
    fn a_command_crosses_unchanged_with_its_exit_code() {
        let dir = tempfile::tempdir().unwrap();
        let front = front(dir.path());
        let request = Request {
            args: ["exec", "", "it's \"C:\\x\\\"", "é"]
                .map(String::from)
                .into(),
            cwd: r"C:\src".into(),
            home: r"C:\Users\me".into(),
            drives: "/mnt".into(),
            vars: [("NO_COLOR".to_string(), "1".to_string())].into(),
        };
        assert_eq!(front.pass_on(&request).unwrap(), 7);
        let calls = fs::read_to_string(dir.path().join("calls")).unwrap();
        let word = calls.trim().rsplit(' ').next().unwrap();
        assert_eq!(Request::decode(word).unwrap(), request);
    }
}
