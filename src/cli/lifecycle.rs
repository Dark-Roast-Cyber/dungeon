//! Install, reload, update and destroy, with approval before work stops.

use super::*;

/// Print the harness names that are not installed in the guest.
pub(super) const MISSING: &str =
    r#"for h in "$@"; do command -v "$h" >/dev/null 2>&1 || echo "$h"; done"#;

/// Harnesses recorded for this dungeon plus those the defaults ask for.
pub(super) fn selected_harnesses(env: &Env) -> Result<Vec<Harness>> {
    let mut wanted = env.config.harnesses.clone();
    let defaults = Defaults::load()?;
    wanted.extend(defaults.resolve(None).harnesses);
    for project in &env.config.projects {
        wanted.extend(defaults.resolve(Some(&project.path)).harnesses);
    }
    wanted.sort();
    wanted.dedup();
    Ok(wanted)
}

/// Prints `yes` when OpenCode's background service runs in the guest.
pub(super) const SERVICE_RUNNING: &str = r#"command -v opencode >/dev/null 2>&1 || exit 0
case "$(opencode service status 2>/dev/null)" in http*) echo yes ;; esac"#;

/// Bring running dungeons back after a host reboot. This changes the user's
/// systemd setup, so it is shown first and needs a typed answer.
pub(super) fn start_at_boot() -> Result<i32> {
    let engine = Engine::select(EngineChoice::Auto)?;
    let Some(missing) = crate::engine::boot_missing(engine) else {
        eprintln!(
            "{} is not started by your user services, so there is nothing to change here.",
            engine.program()
        );
        return Ok(0);
    };
    if missing.is_empty() {
        ui::ok("Running dungeons already start again after a reboot.");
        return Ok(0);
    }
    eprintln!(
        "Podman can start running dungeons again after a reboot, along with your other\n\
         containers that restart automatically. This runs:\n  {}",
        ui::command(&crate::engine::boot_commands(&missing))
    );
    if !interactive() {
        return Err(Error::new(
            "run this on a terminal to approve it, or run the command yourself",
        ));
    }
    if !import::confirm("Type yes to turn it on: ")? {
        return Err(Error::new("not approved; nothing changed"));
    }
    crate::engine::enable_boot(&missing)?;
    ui::ok("Dungeons you leave running start again after a reboot.");
    Ok(0)
}

/// Install the latest harnesses, then move OpenCode's background service to the
/// new version. Clients such as OpenCode Desktop reconnect to it.
pub(super) fn update_harnesses(guest: &Guest<'_>, wanted: &[Harness]) -> Result<i32> {
    let code = install(guest, wanted)?;
    if code != 0 || !wanted.contains(&Harness::Opencode) {
        return Ok(code);
    }
    let (_, running) = guest.script(SERVICE_RUNNING, &[], None, 60)?;
    if running.trim() != "yes" {
        return Ok(0);
    }
    let working: Vec<String> = guest
        .sessions()?
        .into_iter()
        .filter(|s| s.contains("OpenCode") || s.starts_with("unknown"))
        .collect();
    let later = hint(&guest.env.name, "reload");
    if (!working.is_empty() && !interactive())
        || !approve_stop(
            true,
            &working,
            "Type yes to restart the OpenCode service now: ",
        )?
    {
        ui::note(&format!(
            "OpenCode is still working, so its background service keeps the old version until {later}."
        ));
        return Ok(0);
    }
    let (status, _) = guest.script("opencode service restart >/dev/null 2>&1", &[], None, 90)?;
    if status.success() {
        ui::ok("Restarted the OpenCode service on the new version");
    } else {
        ui::warn(&format!(
            "could not restart the OpenCode service; {later} restarts the dungeon"
        ));
    }
    Ok(0)
}

/// Refresh a dungeon with as little downtime as possible: build while the old
/// guest runs, ask before interrupting work, then swap containers.
pub(super) fn reload(guest: &Guest<'_>, image: bool, harnesses: bool, yes: bool) -> Result<i32> {
    let (state, spec) = guest.state()?;
    let running = state == State::Running;
    let wanted = if harnesses {
        selected_harnesses(guest.env)?
    } else {
        vec![]
    };
    if state != State::Absent && spec != guest.spec()? {
        show_drift(guest, &spec)?;
        // This command is explicit, so only a terminal is asked again.
        if !yes && interactive() && !import::confirm("Type yes to apply these settings: ")? {
            return Err(Error::new("not approved; nothing changed"));
        }
    }
    if image {
        guest.build_image(true)?;
    }
    // Checked after the build, which can take minutes, right before stopping.
    let sessions = guest.sessions()?;
    if !approve_stop(
        true,
        &sessions,
        &format!("Type yes to stop them and reload {}: ", guest.container()),
    )? {
        return Err(Error::new(
            "not approved; the running dungeon was left as it was",
        ));
    }
    // Installing first keeps the gap short; the home volume carries it over.
    if running && !wanted.is_empty() {
        if install(guest, &wanted)? != 0 {
            return Err(Error::new(
                "agent update failed; the running dungeon was not replaced",
            ));
        }
        // Work may have started during the install, which can take minutes.
        let now = guest.sessions()?;
        if now.len() > sessions.len()
            && !approve_stop(
                true,
                &now,
                &format!("Type yes to stop them and reload {}: ", guest.container()),
            )?
        {
            return Err(Error::new(
                "not approved; the agents are updated, but the dungeon was not restarted",
            ));
        }
    }
    restart(guest)?;
    if !running && !wanted.is_empty() && install(guest, &wanted)? != 0 {
        return Err(Error::new(
            "the dungeon was reloaded, but its agent update failed",
        ));
    }
    if image {
        guest.prune_images();
    }
    ui::ok(&format!(
        "{} dungeon {:?}. Open connections need to reconnect.",
        if image { "Updated" } else { "Reloaded" },
        guest.env.name
    ));
    if !guest.env.config.connect_offered {
        connect_note(guest.env);
    }
    Ok(0)
}

/// Replace the container and start OpenCode's service again if it was running.
pub(super) fn restart(guest: &Guest<'_>) -> Result<()> {
    let service = guest.state()?.0 == State::Running
        && guest
            .script(SERVICE_RUNNING, &[], None, 60)?
            .1
            .trim()
            .eq("yes");
    guest.replace()?;
    if service {
        let started = guest.script("opencode service start >/dev/null 2>&1", &[], None, 90);
        if !started.is_ok_and(|(status, _)| status.success()) {
            ui::warn(&format!(
                "OpenCode's background service did not start again. Start it with {}.",
                hint(&guest.env.name, "exec -- opencode service start")
            ));
        }
    }
    Ok(())
}

/// Say so when the container still has older settings than the saved ones.
pub(super) fn note_unapplied(env: &Env) -> Result<()> {
    let guest = Guest::new(env);
    let (state, spec) = guest.state()?;
    if state != State::Absent && spec != guest.spec()? {
        ui::note(&format!(
            "some settings are saved but not applied yet. Apply them with {}.",
            hint(&env.name, "reload")
        ));
    }
    Ok(())
}

/// Ask before going on. `yes` answers for the user unless work is running in
/// the guest: stopping that always takes a typed answer.
pub(super) fn approve_stop(yes: bool, sessions: &[String], prompt: &str) -> Result<bool> {
    if sessions.is_empty() {
        return if yes {
            Ok(true)
        } else {
            import::confirm(prompt)
        };
    }
    ui::warn("This stops work running in the dungeon:");
    for session in sessions {
        eprintln!("  - {session}");
    }
    if !interactive() {
        return Err(Error::new(
            "sessions are running and --yes does not cover stopping them; rerun on a terminal to confirm",
        ));
    }
    import::confirm(prompt)
}

/// Show how the container settings changed and ask before recreating.
/// Without a terminal or `yes`, this leaves the explicit `reload` error.
pub(super) fn approve_drift(guest: &Guest<'_>, spec: &str, yes: bool) -> Result<bool> {
    if !yes && !interactive() {
        return Ok(false);
    }
    show_drift(guest, spec)?;
    eprintln!("This restarts the dungeon. Logins, sessions and agents are kept.");
    approve_stop(
        yes,
        &guest.sessions()?,
        &format!("Type yes to restart {}: ", guest.container()),
    )
}

/// Say in plain words what applying the current settings changes. What the
/// dungeon may write to and where it listens is always shown.
pub(super) fn show_drift(guest: &Guest<'_>, spec: &str) -> Result<()> {
    let env = guest.env;
    let new = guest.create_args()?;
    let old = guest.recorded_args(spec);
    ui::section("Settings changed");
    match &old {
        Some(old) if ui::verbose() => {
            for arg in old.iter().filter(|a| !new.contains(a)) {
                eprintln!("  - {}", ui::clean(arg));
            }
            for arg in new.iter().filter(|a| !old.contains(a)) {
                eprintln!("  + {}", ui::clean(arg));
            }
        }
        Some(old) => {
            for line in describe_changes(env, old, &new) {
                eprintln!("  {}", ui::clean(&line));
            }
        }
        None => {
            eprintln!("An older version created this dungeon, so the exact changes are unknown.");
            if ui::verbose() {
                for arg in &new {
                    eprintln!("    {}", ui::clean(arg));
                }
            }
        }
    }
    let folders = |mode: Mode| {
        let paths: Vec<String> = env
            .config
            .projects
            .iter()
            .filter(|p| p.mode == mode)
            .map(|p| crate::env::tilde(&p.path))
            .collect();
        paths.join(", ")
    };
    let writable = folders(Mode::Live);
    eprintln!();
    ui::kv(
        "Can change",
        if writable.is_empty() {
            "no files on this computer"
        } else {
            &writable
        },
    );
    let readable = folders(Mode::Readonly);
    if !readable.is_empty() {
        ui::kv("Can read", readable);
    }
    ui::kv(
        "SSH",
        format!("port {} on this computer only", env.config.ssh_port),
    );
    Ok(())
}

/// A bind mount argument as (source, target, read-only).
pub(super) fn bind(arg: &str) -> Option<(&str, &str, bool)> {
    let (source, rest) = arg.strip_prefix("type=bind,src=")?.split_once(",dst=")?;
    Some(match rest.strip_suffix(",readonly") {
        Some(target) => (source, target, true),
        None => (source, rest, false),
    })
}

/// Differences between two sets of create arguments. Anything without its own
/// wording is shown as it is, so no change goes unmentioned.
pub(super) fn describe_changes(env: &Env, old: &[String], new: &[String]) -> Vec<String> {
    let access = |readonly| if readonly { "read-only" } else { "read/write" };
    let name = |source: &str| {
        let path = Path::new(source);
        let own = |dir: &str| {
            path.strip_prefix(env.dir.join(dir))
                .ok()
                .map(|rest| rest.display().to_string())
        };
        if let Some(entry) = own("import/opencode") {
            format!("your OpenCode settings: {entry}")
        } else if let Some(copy) = own("copies") {
            format!("private copy {copy}")
        } else if path == env.dir.join("opencode-service.json") {
            "a separate OpenCode service file".into()
        } else {
            crate::env::tilde(path)
        }
    };
    let find = |args: &[String], source: &str| -> Option<(String, bool)> {
        args.iter()
            .filter_map(|arg| bind(arg))
            .find(|(s, ..)| *s == source)
            .map(|(_, target, readonly)| (target.to_string(), readonly))
    };
    let moved = new
        .iter()
        .any(|arg| arg.starts_with("type=volume,") && !old.contains(arg));
    let mut lines = Vec::new();
    for arg in old.iter().filter(|arg| !new.contains(arg)) {
        if let Some((source, ..)) = bind(arg) {
            if find(new, source).is_none() {
                lines.push(format!("Removed: {}", name(source)));
            }
        } else if !["type=volume,", "127.0.0.1:"]
            .iter()
            .any(|known| arg.starts_with(known))
            && Some(arg) != old.last()
        {
            lines.push(format!("Removed container option {arg}"));
        }
    }
    for arg in new.iter().filter(|arg| !old.contains(arg)) {
        lines.push(if let Some((source, target, readonly)) = bind(arg) {
            match find(old, source) {
                Some((_, before)) if before != readonly => format!(
                    "{} is now {}, not {}",
                    name(source),
                    access(readonly),
                    access(before)
                ),
                // Dungeon's own files inside the home move with it.
                Some(_) if moved && Path::new(source).starts_with(&env.dir) => continue,
                Some(_) => format!("{} is now at {target}", name(source)),
                None => format!("Added: {} ({})", name(source), access(readonly)),
            }
        } else if arg.starts_with("type=volume,") {
            format!("The dungeon's home is now at {}", guest_home())
        } else if arg.starts_with("127.0.0.1:") {
            format!("SSH port is now {}", env.config.ssh_port)
        } else if Some(arg) == new.last() {
            "New system image".into()
        } else {
            format!("Added container option {arg}")
        });
    }
    lines
}

pub(super) fn ensure_installed(guest: &Guest<'_>, wanted: &[Harness]) -> Result<()> {
    let names: Vec<&str> = wanted.iter().map(|h| h.command()).collect();
    let (status, out) = guest.script(MISSING, &names, None, 60)?;
    if !status.success() {
        return Err(Error::new("could not check the installed agents"));
    }
    let missing: Vec<Harness> = wanted
        .iter()
        .copied()
        .filter(|h| out.lines().any(|l| l == h.command()))
        .collect();
    if !missing.is_empty() && install(guest, &missing)? != 0 {
        return Err(Error::new("agent installation failed"));
    }
    Ok(())
}

pub(super) fn install(guest: &Guest<'_>, harnesses: &[Harness]) -> Result<i32> {
    let mut argv: Vec<String> = ["npm", "install", "--global", "--no-fund", "--no-audit"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    argv.extend(harnesses.iter().map(|h| format!("{}@latest", h.package())));
    let names: Vec<&str> = harnesses.iter().map(|h| h.command()).collect();
    let names = names.join(", ");
    ui::section("Agent install");
    let status = ui::run(
        &mut guest.exec_command(&argv, guest_home())?,
        ui::Task {
            running: &format!("Installing {names}"),
            done: &format!("Installed {names}"),
            failed: &format!("Could not install {names}"),
            output: "Install output:",
            build_steps: false,
        },
    )?;
    Ok(crate::engine::exit_code(status))
}

pub(super) fn destroy(guest: &Guest<'_>, yes: bool) -> Result<i32> {
    let env = guest.env;
    eprintln!(
        "This deletes container {}, home volume {} (logins, sessions, agents and home files)\n\
         and {} (configuration and any project copies). Live project directories on the host are not touched.",
        guest.container(),
        guest.volume(),
        env.dir.display()
    );
    if !yes && !import::confirm("Type yes to destroy: ")? {
        return Err(Error::new("not confirmed; nothing changed"));
    }
    guest.remove_container()?;
    guest.remove_volume()?;
    std::fs::remove_dir_all(&env.dir)?;
    eprintln!("Destroyed {:?}.", env.name);
    let mut defaults = Defaults::load()?;
    if defaults.forget(&env.name) {
        defaults.save()?;
        ui::note("removed it from your defaults.");
    }
    Ok(0)
}
