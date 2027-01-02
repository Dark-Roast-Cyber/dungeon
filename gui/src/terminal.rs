//! Opens a command in the user's terminal program. Folder and dungeon names are untrusted:
//! they are arguments of a fixed script, or quoted where there has to be a script. An error
//! stays readable: the window closes only after Enter, and so does what was only run to see
//! what it prints.
//!
//! [`open`] takes a moment, to see if a window comes up. Do not call it on the UI thread.

use std::ffi::OsString;
#[cfg(all(unix, any(test, not(target_os = "macos"))))]
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
#[cfg(unix)]
use std::process::Stdio;

/// What to run in a new terminal window. `Cli::in_terminal` makes one for `dungeon`.
#[derive(Debug, Clone, PartialEq)]
pub struct Launch {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    pub folder: PathBuf,
    /// Wait for Enter also if all went well. A Mac's Terminal keeps its windows anyway.
    pub stays: bool,
}

pub fn open(launch: &Launch) -> Result<(), String> {
    #[cfg(windows)]
    return windows(launch);
    #[cfg(target_os = "macos")]
    return macos(launch);
    #[cfg(not(any(windows, target_os = "macos")))]
    linux(launch)
}

/// How long a program that should open a window may take to fail. Later it is the user's.
#[cfg(unix)]
const EARLY: std::time::Duration = std::time::Duration::from_secs(2);

/// Start it apart from this app: closing the app leaves it open. Fails also if it ends with an
/// error at once, as a launcher without a terminal does.
#[cfg(unix)]
fn start(command: &mut Command) -> std::io::Result<()> {
    command.stdin(Stdio::null());
    command.stdout(Stdio::null()).stderr(Stdio::null());
    std::os::unix::process::CommandExt::process_group(command, 0);
    let mut child = command.spawn()?;
    let until = std::time::Instant::now() + EARLY;
    while std::time::Instant::now() < until {
        match child.try_wait()? {
            Some(status) if status.success() => return Ok(()),
            Some(status) => return Err(std::io::Error::other(status.to_string())),
            None => std::thread::sleep(std::time::Duration::from_millis(20)),
        }
    }
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// Terminals, best first, with what comes before the command. All take the command as
/// separate arguments.
#[cfg(all(unix, any(test, not(target_os = "macos"))))]
const TERMINALS: [(&str, &[&str]); 14] = [
    ("xdg-terminal-exec", &[]),
    ("ptyxis", &["--new-window", "--"]),
    ("gnome-terminal", &["--"]),
    ("konsole", &["-e"]),
    ("kgx", &["--"]),
    ("kitty", &[]),
    ("alacritty", &["-e"]),
    ("foot", &[]),
    ("wezterm", &["start", "--"]),
    ("ghostty", &["-e"]),
    ("xfce4-terminal", &["-x"]),
    ("x-terminal-emulator", &["-e"]),
    ("urxvt", &["-e"]),
    ("xterm", &["-e"]),
];

/// The folder is `$1`, `$2` is not empty if the window stays, and the command is the rest. A terminal that is already open would
/// ignore the folder of a process that asks it for a window.
///
/// It ends well however the window is closed: some terminals pass its status on, which would
/// look like a terminal that cannot open.
#[cfg(all(unix, any(test, not(target_os = "macos"))))]
const SCRIPT: &str = r#"trap 'exit 0' HUP; cd -- "$1" && stays=$2 && shift 2 && "$@" && [ -z "$stays" ] || {
printf '\nPress Enter to close this window.'; read -r _; }; exit 0"#;

#[cfg(not(any(windows, target_os = "macos")))]
fn linux(launch: &Launch) -> Result<(), String> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let chosen = std::env::var_os("TERMINAL");
    first_that_opens(launch, &path, chosen.as_deref().map(Path::new))
}

#[cfg(all(unix, any(test, not(target_os = "macos"))))]
fn first_that_opens(
    launch: &Launch,
    path: &std::ffi::OsStr,
    chosen: Option<&Path>,
) -> Result<(), String> {
    let find = |name: &Path| {
        // An absolute name stays as it is when joined.
        let mut places = std::env::split_paths(path).map(|folder| folder.join(name));
        places.find(|path| crate::cli::is_program(path))
    };
    let mut failed = None;
    for terminal in candidates(chosen) {
        let Some(found) = find(terminal) else {
            continue;
        };
        match start(&mut linux_command(&found, launch)) {
            Ok(()) => return Ok(()),
            Err(e) => failed = Some(format!("{} did not open: {e}.", terminal.display())),
        }
    }
    if let Some(failed) = failed {
        return Err(format!("No terminal window could be opened. {failed}"));
    }
    Err("No terminal program was found. Install one, such as GNOME Terminal or kitty.".into())
}

/// The system's own choice, then `$TERMINAL`, then the others.
#[cfg(all(unix, any(test, not(target_os = "macos"))))]
fn candidates(chosen: Option<&Path>) -> impl Iterator<Item = &Path> {
    let mut known = TERMINALS.iter().map(|(name, _)| Path::new(*name));
    let chosen = chosen.filter(|name| !name.as_os_str().is_empty());
    known.next().into_iter().chain(chosen).chain(known)
}

#[cfg(all(unix, any(test, not(target_os = "macos"))))]
fn linux_command(terminal: &Path, launch: &Launch) -> Command {
    let name = terminal.file_name().unwrap_or_default();
    let known = TERMINALS.iter().find(|(known, _)| *known == name);
    let mut command = Command::new(terminal);
    command.args(known.map_or(&["-e"][..], |(_, before)| before));
    command.args(["/bin/sh", "-c", SCRIPT, "sh"]);
    command.arg(&launch.folder);
    command.arg(if launch.stays { "stays" } else { "" });
    command.arg(&launch.program);
    command.args(&launch.args);
    command
}

/// Terminal opens a file that holds the command. Typing it in with AppleScript would need a
/// permission, and a control character in a name would act as a key.
#[cfg(target_os = "macos")]
fn macos(launch: &Launch) -> Result<(), String> {
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;
    let failed = |e: std::io::Error| format!("Terminal could not be opened: {e}");
    let mut file = tempfile::Builder::new()
        .prefix("dungeon-")
        .suffix(".command")
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempfile()
        .map_err(failed)?;
    file.write_all(&macos_script(launch)).map_err(failed)?;
    // The script deletes it.
    let (_, path) = file.keep().map_err(|e| failed(e.error))?;
    start(
        Command::new("/usr/bin/open")
            .args(["-a", "Terminal"])
            .arg(path),
    )
    .map_err(failed)
}

#[cfg(all(unix, any(test, target_os = "macos")))]
fn macos_script(launch: &Launch) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;
    let quote = |bytes: &[u8]| {
        let mut quoted = vec![b'\''];
        for &byte in bytes {
            match byte {
                b'\'' => quoted.extend(br"'\''"),
                _ => quoted.push(byte),
            }
        }
        quoted.push(b'\'');
        quoted
    };
    let mut script = b"#!/bin/sh\nrm -f -- \"$0\"\ncd -- ".to_vec();
    script.extend(quote(launch.folder.as_os_str().as_bytes()));
    script.extend(b" && exec ");
    script.extend(quote(launch.program.as_os_str().as_bytes()));
    for arg in &launch.args {
        script.push(b' ');
        script.extend(quote(arg.as_bytes()));
    }
    script.push(b'\n');
    script
}

/// What runs in the new console. This app has no console of its own to wait in, so PowerShell
/// waits. It gets everything in its environment and hands it on as it is: no name is ever
/// part of a command of PowerShell's or of `cmd.exe`'s.
#[cfg(any(windows, test))]
const WAITS: &str = "$start = New-Object Diagnostics.ProcessStartInfo \
    $env:DUNGEON_GUI_PROGRAM, $env:DUNGEON_GUI_ARGS; \
    $start.WorkingDirectory = $env:DUNGEON_GUI_FOLDER; \
    $start.UseShellExecute = $false; \
    $code = 1; \
    try { $run = [Diagnostics.Process]::Start($start); $run.WaitForExit(); $code = $run.ExitCode } \
    catch { Write-Host $_ } \
    if ($code -ne 0 -or $env:DUNGEON_GUI_STAYS) { Write-Host ''; Write-Host 'Press Enter to close this window.'; \
    $null = [Console]::ReadLine() }";

/// `args` as one line that Windows programs take apart again, by the rules of Microsoft's C
/// runtime, which Rust programs and OpenSSH follow.
#[cfg(any(windows, test))]
fn windows_line<'a>(args: impl IntoIterator<Item = &'a str>) -> String {
    let words = args.into_iter().map(|arg| {
        let mut word = String::from('"');
        let mut slashes = 0;
        for c in arg.chars() {
            if c == '"' {
                // Those before a quote count double, and one more keeps the quote.
                word.extend(std::iter::repeat_n('\\', slashes + 1));
            }
            slashes = if c == '\\' { slashes + 1 } else { 0 };
            word.push(c);
        }
        word.extend(std::iter::repeat_n('\\', slashes));
        word.push('"');
        word
    });
    words.collect::<Vec<_>>().join(" ")
}

/// A new console, which Windows opens in the terminal program the user chose. `wt.exe` is
/// not named, because it reads a `;` in an argument as the start of another command.
#[cfg(windows)]
fn windows(launch: &Launch) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
    let args: Option<Vec<&str>> = launch.args.iter().map(|arg| arg.to_str()).collect();
    let args = args.ok_or("A name here cannot be given to a terminal.")?;
    let system = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    let place = PathBuf::from(system).join(r"System32\WindowsPowerShell\v1.0");
    let mut command = Command::new(place.join("powershell.exe"));
    command
        .args(["-NoLogo", "-NoProfile", "-Command", WAITS])
        .env("DUNGEON_GUI_PROGRAM", &launch.program)
        .env("DUNGEON_GUI_ARGS", windows_line(args))
        .env("DUNGEON_GUI_FOLDER", &launch.folder)
        .env("DUNGEON_GUI_STAYS", if launch.stays { "1" } else { "" })
        // Windows looks for a program without a path here first. In a shared folder it could
        // be an agent's.
        .current_dir(&place)
        .creation_flags(CREATE_NEW_CONSOLE);
    let mut child = command
        .spawn()
        .map_err(|e| format!("The terminal could not be opened: {e}"))?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// A folder and arguments that would do harm if a shell read them.
    const FOLDER: &str = "it's $(touch hit); `touch hit` \"x\"\n-e";

    /// What the command prints that `run` starts in such a folder.
    fn prints(run: impl FnOnce(&Launch) -> Command) -> (String, bool) {
        let root = tempfile::tempdir().unwrap();
        // macOS reaches its temporary folder through a link.
        let place = root.path().canonicalize().unwrap();
        let folder = place.join(FOLDER);
        std::fs::create_dir(&folder).unwrap();
        let args = [
            "-c",
            r#"pwd; printf '%s|' "$@""#,
            "sh",
            FOLDER,
            "--dungeon=a b",
        ];
        let mut command = run(&Launch {
            program: "/bin/sh".into(),
            args: args.map(Into::into).into(),
            folder: folder.clone(),
            stays: false,
        });
        let output = command.current_dir(&place).output().unwrap();
        let hit = place.join("hit").exists() || folder.join("hit").exists();
        let text = String::from_utf8(output.stdout).unwrap();
        let shown = text.replace(&*place.to_string_lossy(), "");
        (shown, hit)
    }

    #[test]
    fn names_are_never_read_by_a_shell() {
        let wanted = (format!("/{FOLDER}\n{FOLDER}|--dungeon=a b|"), false);
        // `env` stands in for a terminal: it runs its arguments.
        let linux = prints(|launch| {
            let made = linux_command("/usr/bin/kitty".as_ref(), launch);
            let mut command = Command::new("/usr/bin/env");
            command.args(made.get_args());
            command
        });
        assert_eq!(linux, wanted);
        let macos = prints(|launch| {
            let file = launch.folder.with_file_name("run.command");
            std::fs::write(&file, macos_script(launch)).unwrap();
            let mut command = Command::new("/bin/sh");
            command.arg(file);
            command
        });
        assert_eq!(macos, wanted);
    }

    /// What is left on the screen after `program` with an Enter at hand.
    fn leaves(program: &str, stays: bool) -> String {
        let launch = Launch {
            program: program.into(),
            args: vec![],
            folder: "/".into(),
            stays,
        };
        let made = linux_command("/usr/bin/kitty".as_ref(), &launch);
        let mut command = Command::new("/usr/bin/env");
        command.args(made.get_args()).stdin(Stdio::null());
        String::from_utf8(command.output().unwrap().stdout).unwrap()
    }

    #[test]
    fn a_window_stays_after_an_error_or_if_it_should() {
        let waits = "\nPress Enter to close this window.";
        assert_eq!(leaves("true", false), "");
        assert_eq!(leaves("true", true), waits);
        assert_eq!(leaves("false", false), waits);
    }

    #[test]
    fn windows_programs_get_each_argument_as_it_is() {
        let line = |args: &[&str]| windows_line(args.iter().copied());
        assert_eq!(line(&["a b", "", "c"]), r#""a b" "" "c""#);
        assert_eq!(line(&[r"C:\a b\"]), r#""C:\a b\\""#);
        assert_eq!(
            line(&[r#"say "x\" & del %x%"#]),
            r#""say \"x\\\" & del %x%""#
        );
        assert!(!WAITS.contains('"') && !WAITS.contains('\n'));
    }

    #[test]
    fn a_launcher_that_fails_is_passed_over() {
        let root = tempfile::tempdir().unwrap();
        let launch = Launch {
            program: "/d".into(),
            args: vec![],
            folder: "/f".into(),
            stays: false,
        };
        let path = root.path().as_os_str();
        let none = first_that_opens(&launch, path, None).unwrap_err();
        assert!(none.starts_with("No terminal program was found"), "{none}");
        crate::fake::script(root.path(), "xdg-terminal-exec", "exit 3");
        let failed = first_that_opens(&launch, path, None).unwrap_err();
        assert!(
            failed.contains("xdg-terminal-exec did not open"),
            "{failed}"
        );
        let opened = root.path().join("opened");
        let body = format!("echo > '{}'", opened.display());
        crate::fake::script(root.path(), "kitty", &body);
        assert_eq!(first_that_opens(&launch, path, None), Ok(()));
        assert!(opened.exists());
    }

    #[test]
    fn every_terminal_gets_the_command_its_own_way() {
        let launch = Launch {
            program: "/d".into(),
            args: vec![],
            folder: "/f".into(),
            stays: false,
        };
        for (terminal, before) in [
            ("/usr/bin/ptyxis", &["--new-window", "--"][..]),
            ("/usr/bin/kitty", &[]),
            ("/opt/mine", &["-e"]),
        ] {
            let command = linux_command(terminal.as_ref(), &launch);
            let args: Vec<_> = command.get_args().collect();
            assert_eq!(args[..before.len()], *before, "{terminal}");
            assert_eq!(args[before.len()], "/bin/sh", "{terminal}");
        }
    }

    #[test]
    fn the_users_choice_comes_right_after_the_systems() {
        let names = |chosen: Option<&'static str>| -> Vec<&Path> {
            candidates(chosen.map(Path::new)).take(2).collect()
        };
        assert_eq!(
            names(Some("foot")),
            ["xdg-terminal-exec", "foot"].map(Path::new)
        );
        assert_eq!(
            names(Some("")),
            ["xdg-terminal-exec", "ptyxis"].map(Path::new)
        );
    }
}
