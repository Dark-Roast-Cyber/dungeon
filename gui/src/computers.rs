//! Which computers have dungeons: this one, and others the user added by their SSH name.
//! The list and the last choice are in the app's own settings file, `prefs.json` in the
//! platform's configuration folder. How to sign in there stays in the user's SSH settings.

use std::fmt;
use std::path::{Path, PathBuf};

use rune::prefs::{Prefs, ToPrefsValue};

use crate::cli::Cli;

const LIST: &str = "computers";
const CHOSEN: &str = "computer";

/// An SSH name: `user@host`, or a `Host` from `~/.ssh/config`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Host(String);

impl Host {
    pub fn new(name: &str) -> Result<Self, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("Enter a name, such as me@workstation.".into());
        }
        // `ssh` would read it as an option.
        if name.starts_with('-') {
            return Err("A computer's name cannot start with a dash.".into());
        }
        let odd = |c: char| c.is_whitespace() || c.is_control() || crate::ui::misleads(c);
        if name.chars().any(odd) || name.len() > 255 {
            return Err("A computer's name cannot have spaces or hidden characters.".into());
        }
        Ok(Self(name.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Host {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Computer {
    Here,
    Other(Host),
}

impl fmt::Display for Computer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Here => f.write_str("This computer"),
            Self::Other(host) => host.fmt(f),
        }
    }
}

pub struct Computers {
    prefs: Prefs,
    others: Vec<Host>,
    /// `dungeon` on this computer.
    program: Option<PathBuf>,
    /// This computer can have dungeons, or has the program at least.
    offers_here: bool,
    chosen: Option<Computer>,
}

impl Computers {
    /// `can_run`: dungeons run on this kind of computer.
    pub fn new(prefs: Prefs, program: Option<PathBuf>, can_run: bool) -> Self {
        let saved: Vec<String> = prefs.get(LIST).unwrap_or_default();
        // The file can be edited by hand.
        let mut others: Vec<Host> = saved
            .iter()
            .filter_map(|name| Host::new(name).ok())
            .collect();
        others.sort();
        others.dedup();
        let last: Option<String> = prefs.get(CHOSEN);
        let mut computers = Self {
            offers_here: can_run || program.is_some(),
            prefs,
            others,
            program,
            chosen: None,
        };
        let last = last.and_then(|name| Host::new(&name).ok());
        let last = last.map(Computer::Other);
        let known = |computer: &Computer| computers.all().contains(computer);
        computers.chosen = last
            .filter(known)
            .or_else(|| computers.all().first().cloned());
        computers
    }

    pub fn all(&self) -> Vec<Computer> {
        let here = self.offers_here.then_some(Computer::Here);
        let others = self.others.iter().cloned().map(Computer::Other);
        here.into_iter().chain(others).collect()
    }

    /// None when there is none to choose: on a Mac, before another one is added.
    pub fn chosen(&self) -> Option<&Computer> {
        self.chosen.as_ref()
    }

    /// What runs `dungeon` on the chosen computer. None when it is not installed here.
    pub fn cli(&self) -> Option<Cli> {
        match self.chosen.as_ref()? {
            Computer::Here => self.program.clone().map(Cli::Here),
            Computer::Other(host) => Some(Cli::other(host.clone())),
        }
    }

    /// Whether `dungeon` is installed on this computer.
    pub fn is_installed(&self) -> bool {
        self.program.is_some()
    }

    /// Look for `dungeon` on this computer again.
    pub fn look_again(&mut self) {
        self.program = crate::cli::locate();
        self.offers_here |= self.program.is_some();
    }

    pub fn choose(&mut self, computer: Computer) -> Result<(), String> {
        let name = match &computer {
            Computer::Here => "",
            Computer::Other(host) => host.as_str(),
        };
        let name = name.to_owned();
        self.chosen = Some(computer);
        self.keep(CHOSEN, &name)
    }

    /// Add and choose it.
    pub fn add(&mut self, host: Host) -> Result<(), String> {
        if !self.others.contains(&host) {
            self.others.push(host.clone());
            self.others.sort();
            self.save()?;
        }
        self.choose(Computer::Other(host))
    }

    /// Only takes it off the list; its dungeons stay.
    pub fn remove(&mut self, host: &Host) -> Result<(), String> {
        self.others.retain(|other| other != host);
        if self.chosen == Some(Computer::Other(host.clone())) {
            self.chosen = self.all().first().cloned();
        }
        self.save()
    }

    fn save(&mut self) -> Result<(), String> {
        let names: Vec<String> = self.others.iter().map(ToString::to_string).collect();
        self.keep(LIST, &names)
    }

    /// Save to a file that only this user can read, which Rune leaves to us.
    fn keep(&mut self, key: &str, value: &impl ToPrefsValue) -> Result<(), String> {
        let file = self.prefs.path().map(Path::to_path_buf);
        let folder = file.as_deref().and_then(Path::parent);
        folder
            .map_or(Ok(()), private_folder)
            .map_err(|e| e.to_string())
            .and_then(|()| self.prefs.set(key, value).map_err(|e| e.to_string()))
            .and_then(|()| {
                file.map_or(Ok(()), |file| private(&file))
                    .map_err(|e| e.to_string())
            })
            .map_err(|e| format!("Your list of computers could not be saved: {e}"))
    }
}

fn private_folder(folder: &Path) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.recursive(true).create(folder)
}

#[cfg(unix)]
fn private(file: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o600))
}

/// The user's folder is already private on Windows.
#[cfg(not(unix))]
fn private(_: &Path) -> std::io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_that_ssh_could_misread_is_refused() {
        for bad in [
            "",
            " ",
            "-oProxyCommand=x",
            "a b",
            "a\nb",
            "a\u{1b}b",
            "a\u{202e}b",
        ] {
            assert!(Host::new(bad).is_err(), "{bad:?}");
        }
        for good in [
            "box",
            "me@box.example",
            " me@10.0.0.2 ",
            "ssh://me@box:2222",
        ] {
            assert_eq!(Host::new(good).unwrap().as_str(), good.trim());
        }
    }

    #[test]
    fn the_list_and_the_choice_are_kept_in_a_private_file() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("app/prefs.json");
        let open = || Computers::new(Prefs::at(&file), None, true);
        let mut computers = open();
        assert_eq!(computers.chosen(), Some(&Computer::Here));
        let host = Host::new("me@box").unwrap();
        computers.add(host.clone()).unwrap();
        computers.add(host.clone()).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = file.metadata().unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        let mut computers = open();
        assert_eq!(
            computers.all(),
            [Computer::Here, Computer::Other(host.clone())]
        );
        assert_eq!(computers.chosen(), Some(&Computer::Other(host.clone())));
        assert!(computers.cli().unwrap().is_remote());
        computers.remove(&host).unwrap();
        assert_eq!(computers.chosen(), Some(&Computer::Here));
        assert_eq!(open().all(), [Computer::Here]);
    }

    #[test]
    fn a_mac_offers_itself_only_with_dungeon_installed() {
        let all = |program: Option<&str>| {
            Computers::new(Prefs::memory(), program.map(Into::into), false).all()
        };
        assert_eq!(all(None), []);
        assert_eq!(all(Some("/opt/dungeon")), [Computer::Here]);
    }
}
