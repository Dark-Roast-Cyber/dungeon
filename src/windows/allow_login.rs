//! `dungeon.exe --allow-login`: let another computer's SSH key pass through this
//! Windows account to one dungeon. The script of `connect remote` runs it over SSH.

use crate::{Error, Result, access};
use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

/// Let a public key pass through this Windows account to one dungeon, or no longer
/// (`to` is `None`). `data` is the SSH server's folder.
pub(super) fn allow_login(
    key: &str,
    to: Option<(&str, u16)>,
    system: &Path,
    data: &Path,
    home: &Path,
) -> Result<i32> {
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
    let changed = match to {
        Some((name, port)) => access::add(text, key, name, port)?,
        None => access::remove_key(text, key),
    };
    let Some(changed) = changed else {
        return Ok(0);
    };
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir)?;
    }
    // Written in place, so the file keeps its access rights.
    fs::write(&file, changed)?;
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
        let allow = |key: &str| {
            allow_login(
                key,
                Some(("work", 42001)),
                dir.path(),
                &at("data"),
                &at("home"),
            )
        };
        let read = |name: &str| fs::read_to_string(at(name)).unwrap();
        let line = access::add("", &key, "work", 42001).unwrap().unwrap();
        assert!(allow("ssh-rsa AAAA").is_err());

        // An administrator, with the server's usual settings and changed ones.
        let config =
            "Match Group administrators\n  AuthorizedKeysFile x/administrators_authorized_keys\n";
        fs::write(at("data/sshd_config"), config).unwrap();
        for _ in 0..2 {
            allow(&key).unwrap();
        }
        assert_eq!(read("data/administrators_authorized_keys"), line);
        assert_eq!(read("acl").lines().count(), 1);
        fs::write(at("data/sshd_config"), config.replace("  Auth", "  # Auth")).unwrap();
        allow(&key).unwrap();
        assert_eq!(read("home/.ssh/authorized_keys"), line);

        // Anyone else, next to a key whose line has no end.
        fs::write(at("data/sshd_config"), config).unwrap();
        tool("whoami.exe", "echo S-1-5-32-545");
        fs::write(at("home/.ssh/authorized_keys"), "other").unwrap();
        allow(&key).unwrap();
        assert_eq!(read("home/.ssh/authorized_keys"), format!("other\n{line}"));
        assert_eq!(read("acl").lines().count(), 1);
        allow_login(&key, None, dir.path(), &at("data"), &at("home")).unwrap();
        assert_eq!(read("home/.ssh/authorized_keys"), "other\n");
    }
}
