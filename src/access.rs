//! The `authorized_keys` line that lets another computer's key pass through this
//! computer's SSH server to one dungeon, and nothing else. Both the Linux program and
//! `dungeon.exe` write it, each to its own system's file.

use crate::{Error, Result};

/// Ends each line, so a dungeon's lines can be found again: `dungeon:NAME:PORT`.
fn mark(name: &str, port: u16) -> String {
    format!(" dungeon:{name}:{port}")
}

/// `restrict` refuses terminals, agents and file copies. Forwarding is then allowed to the
/// dungeon's port alone, and `permitlisten` names a port only root could open. The command
/// runs instead of any other; its words mean the same in every Windows and Linux shell.
fn line(key: &str, name: &str, port: u16) -> Result<String> {
    let mut parts = key.split_whitespace();
    let base64 = |c: char| c.is_ascii_alphanumeric() || "+/=".contains(c);
    let key = match (parts.next(), parts.next()) {
        (Some("ssh-ed25519"), Some(key)) if key.len() > 60 && key.chars().all(base64) => key,
        _ => return Err(Error::new("expected one Ed25519 public key")),
    };
    Ok(format!(
        "restrict,port-forwarding,permitopen=\"127.0.0.1:{port}\",permitlisten=\"localhost:1\",\
         command=\"echo This key only reaches a dungeon\" ssh-ed25519 {key}{}",
        mark(name, port)
    ))
}

/// `text` with the key let through to this dungeon; `None` when it is already.
pub(crate) fn add(text: &str, key: &str, name: &str, port: u16) -> Result<Option<String>> {
    let line = line(key, name, port)?;
    if text.lines().any(|known| known == line) {
        return Ok(None);
    }
    // The server uses a key's first line only, so one for another port must go.
    let mut text = remove_key(text, key).unwrap_or_else(|| text.to_string());
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    Ok(Some(text + &line + "\n"))
}

/// `text` without the lines written here for `key`; `None` when it has none.
pub(crate) fn remove_key(text: &str, key: &str) -> Option<String> {
    let key = key.split_whitespace().nth(1)?;
    without(text, |line| line.split(' ').any(|word| word == key))
}

/// `text` without the lines written here for one dungeon; `None` when it has none.
#[cfg(unix)]
pub(crate) fn remove_dungeon(text: &str, name: &str, port: u16) -> Option<String> {
    without(text, |line| line.ends_with(&mark(name, port)))
}

fn without(text: &str, drop: impl Fn(&str) -> bool) -> Option<String> {
    let ours = |line: &str| {
        line.starts_with("restrict,port-forwarding,permitopen=\"127.0.0.1:")
            && line.contains(" dungeon:")
    };
    let kept: String = text
        .split_inclusive('\n')
        .filter(|line| !(ours(line.trim_end()) && drop(line.trim_end())))
        .collect();
    (kept.len() != text.len()).then_some(kept)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_lines_written_here_are_replaced_or_removed() {
        let key = |c: &str| format!("ssh-ed25519 {}", c.repeat(68));
        let (a, b) = (key("A"), key("B"));
        for bad in ["", "ssh-rsa AAAA", "ssh-ed25519 AAAA;x"] {
            assert!(add("", bad, "work", 42001).is_err(), "{bad}");
        }
        // The user's own line for the same key, without an end, is never touched.
        let own = format!("# mine\n{a} me@laptop");
        let one = add(&own, &a, "work", 42001).unwrap().unwrap();
        assert!(one.starts_with(&format!("{own}\nrestrict,")), "{one}");
        assert!(one.contains("permitopen=\"127.0.0.1:42001\""), "{one}");
        assert_eq!(add(&one, &a, "work", 42001).unwrap(), None);

        let moved = add(&one, &a, "work", 42002).unwrap().unwrap();
        assert!(!moved.contains("42001"), "{moved}");
        let two = add(&moved, &b, "work-2", 42003).unwrap().unwrap();
        assert_eq!(remove_dungeon(&two, "work", 42003), None);
        assert_eq!(remove_dungeon(&two, "work-2", 42003).unwrap(), moved);
        assert_eq!(remove_key(&moved, &a).unwrap(), format!("{own}\n"));
        assert_eq!(remove_key(&own, &a), None);
    }
}
