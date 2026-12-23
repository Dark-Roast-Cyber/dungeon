//! Dungeon on Windows. Dungeons need Linux, so `dungeon.exe` keeps a WSL distribution
//! of its own, named `dungeon`, and runs the Linux `dungeon` in it. All behavior is in
//! the Linux program; only these files know about Windows:
//!
//! ```text
//! dungeon.exe        front.rs    set up and wake the distribution, pass the command on
//!   wsl.exe -d dungeon --exec dungeon --from-windows REQUEST
//! dungeon (Linux)    inside.rs   decode the request, start itself again with it
//!                    paths.rs    C:\src\app -> /mnt/c/src/app
//!                    ssh.rs      write the SSH names into the Windows user's ~/.ssh
//! setup.sh                       what the distribution consists of; run as its root
//! ```
//!
//! `front.rs` is all of `dungeon.exe`; the other files are built for Linux only.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[cfg(any(windows, test))]
pub(crate) mod front;
#[cfg(unix)]
pub(crate) mod inside;
#[cfg(unix)]
pub(crate) mod paths;
#[cfg(unix)]
pub(crate) mod ssh;

#[cfg(unix)]
pub(crate) use inside::home;

/// The distribution's name, as in `\\wsl.localhost\dungeon`.
pub(crate) const DISTRO: &str = "dungeon";

/// First argument of the Linux program when `dungeon.exe` starts it.
pub(crate) const FLAG: &str = "--from-windows";

/// One command typed on Windows. It crosses `wsl.exe` as one Base64 word because
/// quotes, backslashes and empty arguments do not survive that reliably.
#[derive(Serialize, Deserialize, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request {
    pub(crate) args: Vec<String>,
    /// The folder it was typed in and the user's home, as Windows spells them.
    pub(crate) cwd: String,
    pub(crate) home: String,
    /// Where the distribution has the Windows drives.
    pub(crate) drives: String,
    /// Windows variables that mean the same in the Linux program.
    pub(crate) vars: BTreeMap<String, String>,
}

impl Request {
    #[cfg(any(windows, test))]
    pub(crate) fn encode(&self) -> String {
        let json = serde_json::to_vec(self).expect("strings serialize");
        data_encoding::BASE64URL_NOPAD.encode(&json)
    }

    #[cfg(unix)]
    pub(crate) fn decode(text: &str) -> Option<Self> {
        let json = data_encoding::BASE64URL_NOPAD
            .decode(text.as_bytes())
            .ok()?;
        serde_json::from_slice(&json).ok()
    }
}
