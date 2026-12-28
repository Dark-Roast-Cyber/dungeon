//! `dungeon.exe --allow-login`: let another computer's SSH key log in to this Windows
//! account. The block that `connect remote` prints runs it over SSH.

use crate::{Error, Result};
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

/// Let a public key log in to this Windows account, like
/// `ssh-copy-id`, which cannot do it on Windows. `data` is the SSH server's folder.
pub(super) fn allow_login(key: &str, system: &Path, data: &Path, home: &Path) -> Result<i32> {
    let key = key.trim();
    let mut parts = key.split_whitespace();
    let base64 = |c: char| c.is_ascii_alphanumeric() || "+/=".contains(c);
    if parts.next() != Some("ssh-ed25519")
        || !parts
            .next()
            .is_some_and(|text| text.len() > 60 && text.chars().all(base64))
    {
        return Err(Error::new("expected one Ed25519 public key"));
    }
    // Windows' SSH server reads another file for administrators, unless its settings
    // were changed.
    let shared = fs::read_to_string(data.join("sshd_config")).is_ok_and(|text| {
        text.lines().any(|line| {
            !line.trim_start().starts_with('#') && line.contains("administrators_authorized_keys")
        })
    });
    let groups = Command::new(system.join("whoami.exe"))
        .arg("/groups")
        .output()?;
    let administrator = String::from_utf8_lossy(&groups.stdout).contains("S-1-5-32-544");
    let file = if shared && administrator {
        data.join("administrators_authorized_keys")
    } else {
        home.join(".ssh").join("authorized_keys")
    };
    let current = match fs::read_to_string(&file) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        result => Some(result?),
    };
    let text = current.as_deref().unwrap_or_default();
    if text.lines().any(|line| line.trim() == key) {
        return Ok(0);
    }
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir)?;
    }
    let gap = if text.is_empty() || text.ends_with('\n') {
        ""
    } else {
        "\n"
    };
    fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(&file)?
        .write_all(format!("{gap}{key}\n").as_bytes())?;
    if current.is_none() && shared && administrator {
        // The server ignores this file while other accounts can change it. The numbers
        // are Administrators and SYSTEM in every language.
        let status = Command::new(system.join("icacls.exe"))
            .arg(&file)
            .args([
                "/inheritance:r",
                "/grant",
                "*S-1-5-32-544:F",
                "/grant",
                "*S-1-5-18:F",
            ])
            .stdout(Stdio::null())
            .status()?;
        if !status.success() {
            return Err(Error::new(format!("could not protect {}", file.display())));
        }
    }
    println!("This computer can now log in without a password.");
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_goes_where_the_windows_ssh_server_looks() {
        let dir = tempfile::tempdir().unwrap();
        let at = |name: &str| dir.path().join(name);
        fs::create_dir(at("data")).unwrap();
        let tool = |name: &str, body: &str| {
            crate::script::write_script(&at(name), &format!("#!/bin/sh\n{body}\n"));
        };
        tool("whoami.exe", "echo S-1-5-32-544");
        tool(
            "icacls.exe",
            &format!("echo \"$*\" >> {}", at("acl").display()),
        );
        let key = format!("ssh-ed25519 {} me@laptop", "A".repeat(68));
        let allow = |key: &str| allow_login(key, dir.path(), &at("data"), &at("home"));
        let read = |name: &str| fs::read_to_string(at(name)).unwrap();
        for bad in ["", "ssh-rsa AAAA", "ssh-ed25519 AAAA;x"] {
            assert!(allow(bad).is_err(), "{bad}");
        }

        // An administrator, with the server's usual settings and changed ones.
        let config =
            "Match Group administrators\n  AuthorizedKeysFile x/administrators_authorized_keys\n";
        fs::write(at("data/sshd_config"), config).unwrap();
        for _ in 0..2 {
            allow(&key).unwrap();
        }
        assert_eq!(
            read("data/administrators_authorized_keys"),
            format!("{key}\n")
        );
        assert_eq!(read("acl").lines().count(), 1);
        fs::write(at("data/sshd_config"), config.replace("  Auth", "  # Auth")).unwrap();
        allow(&key).unwrap();
        assert_eq!(read("home/.ssh/authorized_keys"), format!("{key}\n"));

        // Anyone else, next to a key whose line has no end.
        fs::write(at("data/sshd_config"), config).unwrap();
        tool("whoami.exe", "echo S-1-5-32-545");
        fs::write(at("home/.ssh/authorized_keys"), "other").unwrap();
        allow(&key).unwrap();
        assert_eq!(read("home/.ssh/authorized_keys"), format!("other\n{key}\n"));
        assert_eq!(read("acl").lines().count(), 1);
    }
}
