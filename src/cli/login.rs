//! Choose a sign-in method and run an agent's own login.

use super::*;

pub(super) fn guest_login(env: &mut Env, harness: Harness, browser: bool) -> Result<i32> {
    let guest = Guest::new(env);
    let device = harness == Harness::Codex && !browser;
    eprintln!();
    if device {
        eprintln!("Open the URL in any browser and enter the code shown by Codex.");
    } else if remote_session() {
        eprintln!("{REMOTE_LOGIN}");
    } else {
        eprintln!(
            "Open the sign-in URL on this computer.\nDungeon forwards the sign-in callback to the agent."
        );
    }
    ui::login_start(harness.name());
    let code = match harness {
        Harness::Codex if device => guest.exec(
            &["codex".into(), "login".into(), "--device-auth".into()],
            guest_home(),
            &[],
        )?,
        Harness::Codex => ssh::browser_login(&guest, &["codex", "login"])?,
        Harness::Claude => ssh::browser_login(&guest, &["claude", "auth", "login"])?,
        Harness::Opencode => {
            ssh::browser_login(&guest, &["opencode", "auth", "login", "--standalone"])?
        }
    };
    if code == 0 {
        ui::ok(&format!(
            "Signed in to {} in dungeon {:?}.",
            harness.name(),
            env.name
        ));
        remember_auth(env, harness)?;
        return Ok(code);
    }
    if code == 130 {
        eprintln!("{} sign-in cancelled.", harness.name());
    } else {
        ui::failed(&format!("{} sign-in failed (exit {code}).", harness.name()));
    }
    let retry = format!(
        "login {}{}",
        harness.command(),
        if harness == Harness::Codex && browser {
            " --browser"
        } else {
            ""
        }
    );
    eprintln!("Try again: {}", ui::command(&hint(&env.name, &retry)));
    if device {
        eprintln!(
            "If your organisation disables device codes: {}",
            ui::command(&hint(&env.name, "login codex --browser"))
        );
    }
    Ok(code)
}

/// Shown instead of the host-browser instructions when Dungeon itself runs
/// over SSH, where the browser is usually on the connecting computer.
pub(super) const REMOTE_LOGIN: &str = "This is an SSH session. Dungeon forwards the sign-in callback to this host only.\n\
If your browser is on another computer, use one of these:\n  \
- Approve in the browser, then paste the full redirected URL from its address bar\n    \
into the login prompt when offered. The page itself will fail to load. Keep the URL private.\n  \
- Before approving, forward the callback port from that computer in another terminal:\n      \
ssh -N -L PORT:localhost:PORT THIS_HOST\n    \
PORT is the one in the sign-in URL's redirect_uri. Use `localhost`, not 127.0.0.1.";

pub(super) fn remote_session() -> bool {
    ["SSH_CONNECTION", "SSH_TTY"]
        .iter()
        .any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()))
}

pub(super) fn remember_auth(env: &mut Env, harness: Harness) -> Result<()> {
    if !env.config.auth_setup.contains(&harness) {
        env.config.auth_setup.push(harness);
        env.save()?;
    }
    Ok(())
}

pub(super) fn auth_choice(env: &Env, harness: Harness, flag: Option<Auth>) -> Result<Option<Auth>> {
    use std::io::IsTerminal;
    if flag.is_some() || env.config.auth_setup.contains(&harness) || !std::io::stdin().is_terminal()
    {
        return Ok(flag);
    }
    let codex = harness == Harness::Codex;
    ui::section("Sign in");
    eprintln!(
        "{} in dungeon {:?}\nThe login stays in the dungeon, separate from this computer's.\n",
        harness.name(),
        env.name
    );
    let number = |n: &str| ui::command(&format!("{n}."));
    if codex {
        eprintln!("  {} Sign in with a device code", number("1"));
        eprintln!("  {} Sign in with a browser", number("2"));
        eprintln!(
            "     {}",
            ui::dim("Use this if your organisation disables device codes.")
        );
    } else {
        eprintln!("  {} Sign in", number("1"));
    }
    let skip = if codex { "3" } else { "2" };
    eprintln!(
        "  {} Skip and keep any existing login\n\nSign in later: {}",
        number(skip),
        ui::command(&hint(&env.name, &format!("login {}", harness.command())))
    );
    let choices = if codex {
        "1/2/3, default 3"
    } else {
        "1/2, default 2"
    };
    loop {
        ui::prompt(&format!("Choose [{choices}]: "))?;
        let mut line = String::new();
        if std::io::stdin().read_line(&mut line)? == 0 {
            return Err(Error::new("authentication setup cancelled"));
        }
        if let Some(choice) = auth_answer(line.trim(), codex) {
            return Ok(Some(choice));
        }
    }
}

/// A sign-in menu answer. Codex has device code, browser and skip; the other
/// harnesses have sign in and skip. Enter skips.
pub(super) fn auth_answer(answer: &str, codex: bool) -> Option<Auth> {
    match (answer, codex) {
        ("1" | "login", _) => Some(Auth::Login),
        ("browser", _) | ("2", true) => Some(Auth::Browser),
        ("" | "skip", _) | ("3", true) | ("2", false) => Some(Auth::Skip),
        _ => None,
    }
}
