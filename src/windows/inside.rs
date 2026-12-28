//! The Linux side of a command typed on Windows.

use super::{FLAG, Request, paths};
use crate::{Error, Result};
use std::path::{Path, PathBuf};
use std::process::Command;

/// The Windows user's home in Linux. Set for the whole process by `resume`.
const HOME: &str = "DUNGEON_WINDOWS_HOME";
const DRIVES: &str = "DUNGEON_WINDOWS_DRIVES";

/// Where Linux has the Windows drives; `None` on a Linux computer.
pub(super) fn drives() -> Option<PathBuf> {
    home().and(setting(DRIVES))
}

fn setting(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

/// The Windows user's home, such as `/mnt/c/Users/me`. `None` on a Linux computer, so
/// this is also the test for running behind `dungeon.exe`.
pub(crate) fn home() -> Option<PathBuf> {
    setting(HOME)
}

/// When `dungeon.exe` started this process, run the command it carries in its place,
/// with the variables, folder and arguments it has on Windows.
pub(crate) fn resume() -> Result<()> {
    use std::os::unix::process::CommandExt;
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() != Some(FLAG) {
        return Ok(());
    }
    let request = args
        .next()
        .and_then(|text| Request::decode(&text))
        .ok_or_else(|| {
            Error::new(
                "dungeon.exe and its Linux program do not match. Install Dungeon for Windows again",
            )
        })?;
    let drives = PathBuf::from(&request.drives);
    let home = paths::to_linux(&request.home, Path::new("/"), &drives).map_err(Error::new)?;
    let mut command = Command::new(std::env::current_exe()?);
    command
        .args(&request.args)
        .envs(&request.vars)
        .env(HOME, &home)
        .env(DRIVES, &drives);
    // Podman needs the user's systemd session, which `wsl.exe --exec` may not name.
    let (uid, _) = crate::engine::host_ids()?;
    let runtime = format!("/run/user/{uid}");
    if std::env::var_os("XDG_RUNTIME_DIR").is_none() && Path::new(&runtime).is_dir() {
        command.env("XDG_RUNTIME_DIR", &runtime);
    }
    match paths::to_linux(&request.cwd, &home, &drives) {
        Ok(cwd) if cwd.is_dir() => {
            command.current_dir(cwd);
        }
        _ => crate::ui::note(&format!(
            "dungeons cannot reach the current folder {}.",
            crate::ui::clean(&request.cwd)
        )),
    }
    Err(command.exec().into())
}

/// Parser for path arguments: accepts Windows spelling behind `dungeon.exe`.
pub(crate) fn path_argument(text: std::ffi::OsString) -> std::result::Result<PathBuf, String> {
    match (home(), drives(), text.to_str()) {
        (Some(home), Some(drives), Some(typed)) => paths::to_linux(typed, &home, &drives),
        _ => Ok(text.into()),
    }
}

/// The same for arguments that name a shared folder or its path.
pub(crate) fn folder_argument(text: &str) -> std::result::Result<String, String> {
    let path = path_argument(text.into())?;
    Ok(path.to_str().unwrap_or(text).to_string())
}

/// Advice for sharing a folder that Linux reaches through the Windows file system.
pub(crate) fn slow_folder(path: &Path) -> Option<String> {
    let user = crate::paths::home().ok()?;
    path.starts_with(drives()?).then(|| {
        format!(
            "agents work more slowly in folders on Windows drives and can miss files you change there. Code in \\\\wsl.localhost\\{}{} has neither problem.",
            super::DISTRO,
            user.display().to_string().replace('/', "\\")
        )
    })
}
