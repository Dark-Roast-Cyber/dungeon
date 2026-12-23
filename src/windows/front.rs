//! All of `dungeon.exe`: prepare the WSL distribution, keep it awake, and run the typed
//! command in it. Nothing here knows what a command means.

use super::{DISTRO, FLAG, Request};
use crate::{Error, Result};
use std::ffi::OsStr;
use std::fs;
use std::io::{IsTerminal, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// The release binary for Linux x64 is built on this Ubuntu version.
const SYSTEM: &str = "Ubuntu-26.04";
const SETUP: &str = include_str!("setup.sh");
/// The Linux program, next to `dungeon.exe` in the archive.
const PROGRAM: &str = "dungeon-linux";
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

#[cfg(windows)]
pub(crate) fn run() -> Result<i32> {
    console::prepare();
    let args = std::env::args_os()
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
    front.prepare(&args)?;
    front.keep_awake()?;
    let text = |path: PathBuf| path.to_string_lossy().into_owned();
    front.pass_on(&Request {
        args,
        cwd: text(std::env::current_dir()?),
        home: text(folder("USERPROFILE")?),
        drives: "/mnt".into(),
        vars: ["DUNGEON_ENV", "NO_COLOR", "SSH_CONNECTION"]
            .iter()
            .filter_map(|name| Some((name.to_string(), std::env::var(name).ok()?)))
            .collect(),
    })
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
        let mut command = self.wsl(&[
            "--distribution",
            DISTRO,
            "--exec",
            "/usr/local/lib/dungeon/keep-awake",
        ]);
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut command, console::NO_WINDOW);
        command.spawn()?;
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
        // What follows `run`, `exec` or `ssh` is for another program.
        let mut own = args
            .iter()
            .take_while(|arg| !["run", "exec", "ssh"].contains(&arg.as_str()));
        if own.any(|arg| arg == "-y" || arg == "--yes") {
            return Ok(());
        }
        if !std::io::stdin().is_terminal() {
            return Err(Error::new(
                "setting this up needs your confirmation. Run `dungeon` in a terminal",
            ));
        }
        eprint!("Type yes to set it up: ");
        let mut answer = String::new();
        std::io::stdin().read_line(&mut answer)?;
        if answer.trim().eq_ignore_ascii_case("yes") {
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

/// The few Windows calls the standard library has no function for.
#[cfg(windows)]
mod console {
    use std::os::windows::io::AsRawHandle;

    pub(super) const NO_WINDOW: u32 = 0x0800_0000;
    const INHERIT: u32 = 1;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetConsoleCtrlHandler(handler: extern "system" fn(u32) -> i32, add: i32) -> i32;
        fn SetHandleInformation(handle: *mut std::ffi::c_void, mask: u32, flags: u32) -> i32;
    }

    /// Ctrl-C (0) and Ctrl-Break (1) are for the command in Linux; stay to return its
    /// exit code. Closing the window still ends this process.
    extern "system" fn ignore(event: u32) -> i32 {
        i32::from(event <= 1)
    }

    pub(super) fn prepare() {
        // SAFETY: the handler is a plain function, and the handles belong to this process
        // for its whole life. Without the second call the windowless `wsl.exe` would hold
        // on to a pipe, and `dungeon status | more` would never end.
        unsafe {
            SetConsoleCtrlHandler(ignore, 1);
            for handle in [
                std::io::stdin().as_raw_handle(),
                std::io::stdout().as_raw_handle(),
                std::io::stderr().as_raw_handle(),
            ] {
                SetHandleInformation(handle.cast(), INHERIT, 0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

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
            fs::write(dir.join(name), body).unwrap();
            fs::set_permissions(dir.join(name), fs::Permissions::from_mode(0o755)).unwrap();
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
