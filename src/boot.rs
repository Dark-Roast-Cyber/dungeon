//! Start at boot: which host settings are missing for running dungeons to come back
//! after the host restarts, and turning them on.

use crate::engine::{Engine, LABEL_ENV, capture, host_ids};
use crate::{Error, Result};
use std::process::Command;

const BOOT_UNIT: &str = "podman-restart.service";

fn host_answer(program: &str, args: &[&str]) -> Option<String> {
    let mut command = Command::new(program);
    command.args(args);
    // `systemctl is-enabled` prints its answer and exits nonzero for "disabled".
    let (_, out) = capture(command, None, 10).ok()?;
    Some(out.trim().to_string()).filter(|out| !out.is_empty())
}

/// The shell commands still missing for running guests to come back after a host
/// reboot. Rootless Podman needs its user restart unit and lingering. `None`: not known
/// here, for example with Docker, whose daemon restarts them itself.
pub(crate) fn missing(engine: Engine) -> Option<Vec<String>> {
    if engine != Engine::Podman {
        return None;
    }
    let unit = host_answer("systemctl", &["--user", "is-enabled", BOOT_UNIT])?;
    if !["enabled", "disabled"].contains(&unit.as_str()) {
        return None;
    }
    let (uid, _) = host_ids().ok()?;
    let linger = host_answer(
        "loginctl",
        &[
            "show-user",
            &uid.to_string(),
            "--property=Linger",
            "--value",
        ],
    );
    let mut missing = Vec::new();
    // Before 5.8 the unit starts only `always` containers; dungeons are
    // `unless-stopped`. Podman cannot tell there which ones the user stopped.
    let text = host_answer("systemctl", &["--user", "cat", BOOT_UNIT]).unwrap_or_default();
    if text.contains("restart-policy=always") && !text.contains("restart-policy=unless-stopped") {
        let dir = format!("~/.config/systemd/user/{BOOT_UNIT}.d");
        missing.push(format!(
            "mkdir -p {dir} && printf \"[Service]\\nExecStart=/usr/bin/podman start --all --filter restart-policy=unless-stopped --filter label={LABEL_ENV}\\n\" > {dir}/dungeon.conf && systemctl --user daemon-reload"
        ));
    }
    if unit != "enabled" {
        missing.push(format!("systemctl --user enable {BOOT_UNIT}"));
    }
    if linger.as_deref() != Some("yes") {
        missing.push("loginctl enable-linger".into());
    }
    Some(missing)
}

pub(crate) fn enable(steps: &[String]) -> Result<()> {
    for step in steps {
        if !crate::question::keep_answers(Command::new("sh").args(["-c", step]))
            .status()?
            .success()
        {
            return Err(Error::new(format!("this failed: {step}")));
        }
    }
    Ok(())
}
