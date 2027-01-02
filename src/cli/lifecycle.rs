//! Install, reload, update and destroy, with approval before work stops.

use super::*;
use crate::packages::{Package, Packages};

/// Print the harness names that are not installed in the guest.
pub(super) const MISSING: &str =
    r#"for h in "$@"; do command -v "$h" >/dev/null 2>&1 || echo "$h"; done"#;

/// Harnesses recorded for this dungeon plus those the defaults ask for.
pub(super) fn selected_harnesses(env: &Env) -> Result<Vec<Harness>> {
    let mut wanted = env.config.harnesses.clone();
    let settings = Settings::load()?;
    wanted.extend(settings.at(None).agents);
    for project in &env.config.projects {
        wanted.extend(settings.at(Some(&project.path)).agents);
    }
    wanted.sort();
    wanted.dedup();
    Ok(wanted)
}

/// Said before every restart, in the same words.
pub(super) const RESTARTS: &str =
    "This restarts the dungeon. Logins, sessions and files are kept; open apps must reconnect.";

/// Prints `yes` when OpenCode's background service runs in the guest.
pub(super) const SERVICE_RUNNING: &str = r#"command -v opencode >/dev/null 2>&1 || exit 0
case "$(opencode service status 2>/dev/null)" in http*) echo yes ;; esac"#;

/// Bring running dungeons back after a host reboot. This changes the user's
/// systemd setup, so it is shown first and needs a typed answer.
pub(super) fn start_at_boot() -> Result<i32> {
    let engine = Engine::select(EngineChoice::Auto)?;
    let Some(missing) = crate::boot::missing(engine) else {
        eprintln!(
            "{}",
            if engine == Engine::Docker {
                "Nothing to set up: dungeons you leave running start again when Docker does."
            } else {
                "Dungeon could not tell how Podman starts containers here, so it changed nothing."
            }
        );
        return Ok(0);
    };
    if missing.is_empty() {
        ui::ok("Dungeons you leave running already start again after a reboot.");
        return Ok(0);
    }
    eprintln!(
        "Podman can start running dungeons again after a reboot, along with your other\n\
         containers that restart automatically. This runs:\n  {}",
        ui::command(&missing.join("\n  "))
    );
    if !question::possible() {
        return Err(Error::new(
            "run this in a terminal to confirm it, or run the command above yourself",
        ));
    }
    if !import::confirm("Type y to turn it on: ")? {
        return Err(Error::new("cancelled; nothing changed"));
    }
    crate::boot::enable(&missing)?;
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
        .filter(|s| {
            s.ends_with(" working")
                || s.starts_with("OpenCode background")
                || s.starts_with("unknown")
        })
        .collect();
    let later = hint(&guest.env.name, "reload");
    if (!working.is_empty() && !question::possible())
        || !approve_stop(true, &working, "restart OpenCode's service")?
    {
        ui::note(&format!(
            "OpenCode is still working, so it keeps its old version for now. {later} switches to the new one."
        ));
        return Ok(0);
    }
    let (status, _) = guest.script("opencode service restart >/dev/null 2>&1", &[], None, 90)?;
    if status.success() {
        ui::ok("OpenCode's background service now runs the new version");
    } else {
        ui::warn(&format!(
            "OpenCode's background service did not restart, so it may still run the old version. Try {later}."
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
        if !yes
            && question::possible()
            && !import::confirm("Type y to restart it with these changes: ")?
        {
            return Err(Error::new("cancelled; nothing changed"));
        }
    }
    if image {
        guest.build_image(true)?;
    }
    // Checked after the build, which can take minutes, right before stopping.
    let sessions = guest.sessions()?;
    if !approve_stop(true, &sessions, "restart the dungeon")? {
        return Err(Error::new("cancelled; the dungeon keeps running as before"));
    }
    // Installing first keeps the gap short; the home volume carries it over.
    if running && !wanted.is_empty() {
        if install(guest, &wanted)? != 0 {
            return Err(Error::new(
                "the agents could not be updated; the dungeon keeps running as before",
            ));
        }
        // Work may have started during the install, which can take minutes.
        let now = guest.sessions()?;
        if now.len() > sessions.len() && !approve_stop(true, &now, "restart the dungeon")? {
            return Err(Error::new(
                "cancelled; the agents are updated, but the dungeon was not restarted",
            ));
        }
    }
    restart(guest)?;
    if !running && !wanted.is_empty() && install(guest, &wanted)? != 0 {
        return Err(Error::new(
            "the dungeon restarted, but its agents could not be updated",
        ));
    }
    if image {
        guest.prune_images();
    }
    ui::ok(&format!(
        "{} dungeon {:?}. Reconnect any open apps.",
        if image {
            "Updated and restarted"
        } else {
            "Restarted"
        },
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

/// Whether the container still has other settings than the saved ones. Asked before
/// a command changes some itself, so that its restart does not apply others unseen.
/// Settings that cannot be used now, such as for a folder being unshared, count.
pub(super) fn drifted(env: &Env) -> Result<bool> {
    let guest = Guest::new(env);
    let (state, spec) = guest.state()?;
    Ok(state != State::Absent && guest.spec().map_or(true, |wanted| wanted != spec))
}

/// Say so when the container still has older settings than the saved ones.
pub(super) fn note_unapplied(env: &Env) -> Result<()> {
    if drifted(env)? {
        ui::note(&format!(
            "the running dungeon does not have all saved changes yet. Apply them with {}.",
            hint(&env.name, "reload")
        ));
    }
    Ok(())
}

pub(super) fn name_work(what: &str, sessions: &[String]) {
    if !sessions.is_empty() {
        ui::warn(what);
    }
    for session in sessions {
        eprintln!("  - {session}");
    }
}

/// Ask before going on. `yes` answers for the user unless work is running in
/// the guest: stopping that always takes a typed answer. `action` says what for.
pub(super) fn approve_stop(yes: bool, sessions: &[String], action: &str) -> Result<bool> {
    if sessions.is_empty() {
        return if yes {
            Ok(true)
        } else {
            import::confirm(&format!("Type y to {action}: "))
        };
    }
    name_work(
        "Work is still running in the dungeon and would be stopped:",
        sessions,
    );
    if !question::possible() {
        return Err(Error::new(format!(
            "work is still running{}. Wait for it to finish, or run this again in a terminal to confirm",
            if yes {
                ", and --yes never stops work"
            } else {
                ""
            }
        )));
    }
    import::confirm_loss(&format!("Type yes to stop this work and {action}: "))
}

/// Show how the container settings changed and ask before recreating.
/// Without a terminal or `yes`, this leaves the explicit `reload` error.
pub(super) fn approve_drift(guest: &Guest<'_>, spec: &str, yes: bool) -> Result<bool> {
    if !yes && !question::possible() {
        return Ok(false);
    }
    show_drift(guest, spec)?;
    let sessions = guest.sessions()?;
    Ok(
        approve_stop(yes, &sessions, "restart it with these changes")?
            && approve_new_work(guest, sessions.len())?,
    )
}

/// Ask again right before a restart if more work runs than the `approved` sessions,
/// as an answer may have taken a while.
pub(super) fn approve_new_work(guest: &Guest<'_>, approved: usize) -> Result<bool> {
    let now = guest.sessions()?;
    Ok(now.len() <= approved || approve_stop(true, &now, "restart the dungeon")?)
}

/// The same changes as the engine gets them, for `--verbose`.
fn show_arguments(old: &[String], new: &[String]) {
    eprintln!();
    for (sign, from, to) in [("-", old, new), ("+", new, old)] {
        for arg in from.iter().filter(|arg| !to.contains(arg)) {
            eprintln!("  {sign} {}", ui::clean(arg));
        }
    }
}

/// Say in plain words what applying the current settings changes. What agents
/// can edit is always shown, and the SSH port unless it stays the same.
pub(super) fn show_drift(guest: &Guest<'_>, spec: &str) -> Result<()> {
    let env = guest.env;
    let new = guest.create_args()?;
    let old = guest.recorded_args(spec);
    ui::section(&format!("What changes in dungeon {:?}", env.name));
    match &old {
        Some(old) => {
            for line in describe_changes(env, old, &new) {
                eprintln!("  {}", ui::clean(&line));
            }
            if ui::verbose() {
                show_arguments(old, &new);
            }
        }
        None => {
            eprintln!(
                "An older version of Dungeon made this one, so the exact changes are unknown."
            );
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
            .map(|p| crate::paths::tilde(&p.path))
            .collect();
        paths.join(", ")
    };
    let (writable, readable) = (folders(Mode::Live), folders(Mode::Readonly));
    eprintln!();
    eprintln!("After that, on this computer:");
    eprintln!(
        "  Agents can edit {}",
        if writable.is_empty() {
            "none of your files"
        } else {
            &writable
        }
    );
    if !readable.is_empty() {
        eprintln!("  Agents can read {readable}");
    }
    let port = format!("127.0.0.1:{}:", env.config.ssh_port);
    if !old.is_some_and(|old| old.iter().any(|arg| arg.starts_with(&port))) {
        eprintln!(
            "  SSH to the dungeon uses port {}, closed to other computers",
            env.config.ssh_port
        );
    }
    eprintln!();
    eprintln!("{RESTARTS}");
    Ok(())
}

/// A bind mount argument as (source, target, read-only).
pub(super) fn bind(arg: &str) -> Option<(&str, &str, bool)> {
    let (source, rest) = arg.strip_prefix("type=bind,src=")?.split_once(",dst=")?;
    // Shared paths never contain a comma.
    let (target, options) = rest.split_once(',').unwrap_or((rest, ""));
    Some((source, target, options.split(',').any(|o| o == "readonly")))
}

/// The shared repository a `--git-guard` mount belongs to; each has several.
fn guarded<'a>(source: &'a str, old: &[String], new: &[String]) -> Option<&'a Path> {
    let git = Path::new(source).ancestors().find(|d| d.ends_with(".git"));
    let repository = git?.parent()?;
    let mut mounts = old.iter().chain(new).filter_map(|arg| bind(arg));
    mounts
        .any(|(shared, ..)| Path::new(shared) == repository)
        .then_some(repository)
}

/// Differences between two sets of create arguments. Anything without its own
/// wording is shown as it is, so no change goes unmentioned.
pub(super) fn describe_changes(env: &Env, old: &[String], new: &[String]) -> Vec<String> {
    let access = |readonly| if readonly { "read-only" } else { "read/write" };
    // What a mount is to the user, and how it reads when it appears or goes away.
    let phrase = |source: &str, added: Option<&str>| {
        let path = Path::new(source);
        let own = |dir: &str| {
            path.strip_prefix(env.dir.join(dir))
                .ok()
                .map(|rest| rest.display().to_string())
        };
        if let Some(entry) = own("import/opencode") {
            return match added {
                Some(_) => format!("Your OpenCode settings are copied in: {entry}"),
                None => format!("Your OpenCode settings are no longer copied in: {entry}"),
            };
        }
        if let Some(copy) = own("copies") {
            return match added {
                Some(_) => format!("The safe copy {copy} is added"),
                None => format!("The safe copy {copy} is removed"),
            };
        }
        if path == env.dir.join("opencode-service.json") {
            return match added {
                Some(_) => {
                    "OpenCode in the dungeon keeps its own service password, not yours".into()
                }
                None => "OpenCode's separate service password is no longer needed".into(),
            };
        }
        if let Some(repository) = guarded(source, old, new) {
            let folder = crate::paths::tilde(repository);
            return match added {
                Some(_) => format!("Git settings and hooks in {folder} become read-only"),
                None => format!("Git settings and hooks in {folder} are no longer read-only"),
            };
        }
        let folder = crate::paths::tilde(path);
        match added {
            Some(access) => format!("{folder} is shared ({access})"),
            None => format!("{folder} is no longer shared"),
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
    let nesting = |arg: &str| arg.starts_with("seccomp=");
    let mut options_changed = false;
    let mut lines = Vec::new();
    for arg in old.iter().filter(|arg| !new.contains(arg)) {
        if let Some((source, ..)) = bind(arg) {
            let gone = |folder: &Path| find(new, &folder.to_string_lossy()).is_none();
            if gone(Path::new(source)) && !guarded(source, old, new).is_some_and(gone) {
                lines.push(phrase(source, None));
            }
        } else if arg.starts_with("--network=") {
            if env.network.is_open() {
                lines.push(format!("It can reach {}", env.network.describe()));
            }
        } else if nesting(arg) {
            lines.push("Dungeon no longer keeps programs in the dungeon from making containers and sandboxes".into());
        } else if !["type=volume,", "127.0.0.1:"]
            .iter()
            .any(|known| arg.starts_with(known))
            && Some(arg) != old.last()
        {
            lines.push(format!("Container option removed: {arg}"));
        }
    }
    for arg in new.iter().filter(|arg| !old.contains(arg)) {
        lines.push(if let Some((source, target, readonly)) = bind(arg) {
            match find(old, source) {
                Some((_, before)) if before != readonly => format!(
                    "{} becomes {} (was {})",
                    crate::paths::tilde(Path::new(source)),
                    access(readonly),
                    access(before)
                ),
                // Dungeon's own files inside the home move with it.
                Some(_) if moved && Path::new(source).starts_with(&env.dir) => continue,
                Some((before, _)) if before == target => {
                    options_changed = true;
                    continue;
                }
                Some(_) => format!(
                    "{} appears at {target} in the dungeon",
                    crate::paths::tilde(Path::new(source))
                ),
                None => phrase(source, Some(access(readonly))),
            }
        } else if arg.starts_with("type=volume,") {
            format!(
                "`~` in the dungeon becomes {}. It still sees only the folders you share",
                guest_home()
            )
        } else if arg.starts_with("--network=") {
            format!("It can reach {}", env.network.describe())
        } else if nesting(arg) {
            "Programs in the dungeon cannot make containers or sandboxes, so Codex's own sandbox does not work".into()
        } else if arg.starts_with("127.0.0.1:") {
            format!("SSH moves to port {}", env.config.ssh_port)
        } else if Some(arg) == new.last() {
            "The dungeon's system image is replaced with the current one".into()
        } else {
            format!("Container option added: {arg}")
        });
    }
    if options_changed {
        lines.push(
            "Set-user-ID programs and device files in shared folders have no effect in the dungeon"
                .into(),
        );
    }
    lines.dedup();
    lines
}

pub(super) fn ensure_installed(guest: &Guest<'_>, wanted: &[Harness]) -> Result<()> {
    let names: Vec<&str> = wanted.iter().map(|h| h.command()).collect();
    let (status, out) = guest.script(MISSING, &names, None, 60)?;
    if !status.success() {
        return Err(Error::new("could not check which agents are installed"));
    }
    let missing: Vec<Harness> = wanted
        .iter()
        .copied()
        .filter(|h| out.lines().any(|l| l == h.command()))
        .collect();
    if !missing.is_empty() && install(guest, &missing)? != 0 {
        return Err(Error::new(
            "could not install the agent; the output above says why",
        ));
    }
    Ok(())
}

pub(super) fn install(guest: &Guest<'_>, harnesses: &[Harness]) -> Result<i32> {
    // npm would keep trying for minutes.
    if guest.env.network.is_closed() {
        return Err(Error::new(format!(
            "agents are installed from the internet, which this dungeon cannot reach. Allow it with {}, install them, then turn it off again",
            hint(&guest.env.name, "network --internet on")
        )));
    }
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

/// Install approved OpenCode plugins from npm. Like signing in, this starts the
/// guest and installs OpenCode if needed. One failure does not stop the others.
pub(super) fn install_packages(env: &mut Env, wanted: Vec<Package>) -> Result<i32> {
    if wanted.is_empty() {
        return Ok(0);
    }
    let again = hint(&env.name, "import opencode --add plugins");
    if env.network.is_closed() {
        return Err(Error::new(format!(
            "the plugins are not installed: they come from the internet, which this dungeon cannot reach. Allow it with {}, then run {again}",
            hint(&env.name, "network --internet on")
        )));
    }
    let guest = Guest::new(env);
    if guest.state()?.0 != State::Running {
        guest.up().map_err(|e| {
            Error::new(format!(
                "the plugins are not installed yet: {e}. Then run {again}"
            ))
        })?;
    }
    let adds_opencode = !guest.has_opencode()?;
    if adds_opencode {
        ensure_installed(&guest, &[Harness::Opencode])?;
    }
    let mut packages = Packages {
        wanted,
        ..Packages::default()
    };
    import::skip_present(&guest, &mut packages)?;
    for name in &packages.present {
        ui::ok(&format!("The dungeon already has {name}."));
    }
    let mut code = 0;
    for Package { spec, .. } in &packages.wanted {
        let argv = ["opencode", "plugin", "add", spec].map(String::from);
        let status = ui::run(
            &mut guest.exec_command(&argv, guest_home())?,
            ui::Task {
                running: &format!("Installing {spec}"),
                done: &format!("Installed {spec}"),
                failed: &format!("Could not install {spec}"),
                output: "Install output:",
                build_steps: false,
            },
        )?;
        if !status.success() {
            code = 1;
            ui::say(&format!(
                "Try again: {}",
                hint(&env.name, &format!("exec -- opencode plugin add {spec}"))
            ));
        }
    }
    if adds_opencode && env.config.select(&[Harness::Opencode]) {
        env.save()?;
    }
    Ok(code)
}

pub(super) fn destroy(guest: &Guest<'_>, yes: bool) -> Result<i32> {
    let env = guest.env;
    eprintln!(
        "This permanently deletes dungeon {:?}: its logins, sessions, agents, settings\n\
         and safe copies, including changes in them you have not applied.\n\
         Your shared folders stay as they are.",
        env.name
    );
    name_work("Work is still running in it and stops:", &guest.sessions()?);
    if !yes && !import::confirm_loss("Type yes to delete it: ")? {
        return Err(Error::new("cancelled; nothing changed"));
    }
    guest.remove_container()?;
    guest.remove_networks(None);
    guest.remove_volume()?;
    ssh::shut_out(env, None)?;
    {
        // So that a command saving right now does not bring part of it back.
        let _lock = settings::lock()?;
        std::fs::remove_dir_all(&env.dir)?;
    }
    crate::windows::ssh::refresh();
    ui::ok(&format!("Deleted dungeon {:?}.", env.name));
    if settings::forget(&env.name)? {
        ui::note("its settings are removed from config.toml.");
    }
    Ok(0)
}
