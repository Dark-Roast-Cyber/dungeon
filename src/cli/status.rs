//! What is running, what a reload would change, and `doctor`.

use super::*;

/// Fixed guest probe: installed version and vendor login status by exit code only.
pub(super) const PROBE: &str = r#"for h in opencode claude codex; do
  if ! command -v "$h" >/dev/null 2>&1; then echo "$h|missing|"; continue; fi
  v=$("$h" --version 2>/dev/null | head -n 1)
  case "$h" in
    claude) if claude auth status >/dev/null 2>&1; then a=yes; else a=no; fi ;;
    codex) if codex login status >/dev/null 2>&1; then a=yes; else a=no; fi ;;
    *) a=unknown ;;
  esac
  echo "$h|$a|$v"
done"#;

/// `COUNT PATH` of plugins OpenCode recently failed to load and that are still
/// installed. Fixed script; the
/// output is guest text and is cleaned and bounded before display.
pub(super) const PLUGIN_FAILURES: &str = r#"f="$HOME/.local/share/opencode/log/opencode.log"
[ -r "$f" ] || exit 0
tail -n 2000 "$f" | grep -a "failed to load plugin" | sed -n 's/.* target=\([^ ]*\).*/\1/p' | sort | uniq -c | while read -r count path; do
  [ -e "$path" ] && echo "$count $path"
done | head -n 10"#;

pub(super) fn check(problems: &mut u32, ok: bool, text: &str, fix: &str) {
    if ok {
        ui::ok(text);
    } else {
        *problems += 1;
        ui::failed(text);
        if !fix.is_empty() {
            eprintln!("    {fix}");
        }
    }
}

/// Read-only checks for the setup problems users actually hit. Exit 1 on any failure.
pub(super) fn doctor(name: &str) -> Result<i32> {
    let mut problems = 0;
    ui::section("Host");
    for tool in ["ssh", "ssh-keygen"] {
        check(
            &mut problems,
            on_path(tool),
            &format!("{tool} is on PATH"),
            "Install the OpenSSH client.",
        );
    }
    match Defaults::load() {
        Ok(_) => ui::ok("defaults.json is valid or absent"),
        Err(e) => check(&mut problems, false, &e.to_string(), ""),
    }
    if remote_session() {
        ui::note(&format!(
            "this is an SSH session: browser sign-in needs a pasted redirect URL or a forwarded\n  \
             callback port, and apps on your computer need {}",
            hint(name, "connect remote")
        ));
    }
    if !exists(name)? {
        match Engine::select(EngineChoice::Auto) {
            Ok(engine) => ui::ok(&format!("container engine: {}", engine.program())),
            Err(e) => check(&mut problems, false, &e.to_string(), ""),
        }
        ui::note(&format!(
            "dungeon {name:?} does not exist yet; {} creates it",
            hint(name, "")
        ));
        return Ok(i32::from(problems > 0));
    }
    ui::section(&format!("Dungeon {name:?}"));
    let env = Env::load(name)?;
    let guest = Guest::new(&env);
    let (state, spec) = match guest.state() {
        Ok(found) => found,
        Err(e) => {
            check(
                &mut problems,
                false,
                &format!("{} is not usable: {e}", env.config.engine.program()),
                "",
            );
            return Ok(1);
        }
    };
    ui::ok(&format!("{} responds", env.config.engine.program()));
    match crate::engine::boot_missing(env.config.engine) {
        Some(missing) if missing.is_empty() => {
            ui::ok("running dungeons start again after a reboot");
        }
        Some(_) => ui::note(&format!(
            "dungeons stay stopped after a reboot; {} changes that",
            ui::command("`dungeon config boot`")
        )),
        None => {}
    }
    for project in &env.config.projects {
        let source = env.mount_source(project);
        check(
            &mut problems,
            source.is_dir(),
            &format!(
                "project {} ({}) is present",
                project.name,
                project.mode.label()
            ),
            &format!("{} is missing.", source.display()),
        );
    }
    if state == State::Absent {
        ui::note(&format!(
            "no container yet; {} creates it",
            hint(name, "up")
        ));
        return Ok(i32::from(problems > 0));
    }
    check(
        &mut problems,
        spec == guest.spec()?,
        "container matches the current configuration",
        &format!(
            "Settings changed since it was created: run {} to review and recreate.",
            hint(name, "")
        ),
    );
    if state != State::Running {
        ui::note(&format!(
            "the dungeon is stopped, so some checks were skipped; start it with {}",
            hint(name, "up")
        ));
        return Ok(i32::from(problems > 0));
    }
    let reachable = require_ssh(&env).is_ok()
        && ssh::command(&env)
            .args(["-o", "BatchMode=yes", "-o", "ConnectTimeout=5"])
            .arg(ssh::alias(&env))
            .arg("true")
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|status| status.success());
    check(
        &mut problems,
        reachable,
        &format!(
            "SSH reaches the dungeon on 127.0.0.1:{}",
            env.config.ssh_port
        ),
        &format!(
            "Reinstall the key and host-key pin with {}.",
            hint(name, "up")
        ),
    );
    if let Ok((status, out)) = guest.script(PLUGIN_FAILURES, &[], None, 30)
        && status.success()
    {
        let failed: Vec<(u32, String)> = out
            .lines()
            .filter_map(|line| {
                let (count, path) = line.trim().split_once(' ')?;
                let file = path.rsplit('/').next()?;
                (!file.is_empty() && file.len() <= 80)
                    .then(|| (count.parse().unwrap_or(1), ui::clean(file)))
            })
            .collect();
        for (count, file) in &failed {
            // A few failures are restarts; many are OpenCode retrying in a loop.
            let looping = if *count > 20 {
                format!(" and keeps retrying ({count} recent failures)")
            } else {
                String::new()
            };
            check(
                &mut problems,
                false,
                &format!("OpenCode could not load plugin {file} in the dungeon{looping}"),
                "It probably loads a file or package the dungeon lacks. Importing again leaves out\n    \
                 plugins that load missing files. Details are in the dungeon's OpenCode log.",
            );
        }
        if failed.is_empty() {
            ui::ok("no plugin load failures in the recent OpenCode log");
        }
    }
    eprintln!();
    if problems == 0 {
        ui::ok("No problems found.");
    } else {
        ui::failed(&format!("{problems} problem(s) found."));
    }
    Ok(i32::from(problems > 0))
}

pub(super) fn list() -> Result<i32> {
    for name in crate::env::list()? {
        match Env::load(&name) {
            Ok(env) => {
                let projects: Vec<String> = env
                    .config
                    .projects
                    .iter()
                    .map(|p| format!("{}({})", p.name, p.mode.label()))
                    .collect();
                println!(
                    "{name}\t{}\t127.0.0.1:{}\t{}",
                    env.config.engine.program(),
                    env.config.ssh_port,
                    if projects.is_empty() {
                        "no projects".into()
                    } else {
                        projects.join(" ")
                    }
                )
            }
            Err(e) => println!("{name}\tinvalid: {e}"),
        }
    }
    Ok(0)
}

/// One line per fact, then the one next step that matters most.
pub(super) fn status(guest: &Guest<'_>) -> Result<i32> {
    let env = guest.env;
    let (state, spec) = guest.state()?;
    let running = state == State::Running;
    println!(
        "{}: {}",
        env.name,
        match &state {
            State::Absent => "not started yet",
            State::Running => "running",
            State::Stopped => "stopped",
            State::Other(other) => other,
        }
    );
    let row = |label: &str, text: &str| println!("  {label:<8} {text}");
    let mut review = None;
    for (i, project) in env.config.projects.iter().enumerate() {
        let detail = match (project.mode, pending(env, project)) {
            (Mode::Copy, Some(count)) if count > 0 => {
                review.get_or_insert(&project.name);
                format!("private copy, {count} change(s) to review")
            }
            (Mode::Copy, Some(_)) => "private copy, nothing to apply".into(),
            (Mode::Live, _) if crate::env::is_settings(&project.path) => {
                "read/write, used by programs on this computer".into()
            }
            (mode, _) => mode.access().to_string(),
        };
        row(
            if i == 0 { "Shares" } else { "" },
            &format!("{} ({detail})", crate::env::tilde(&project.path)),
        );
    }
    if env.config.projects.is_empty() {
        row("Shares", "nothing");
    }
    let mut sign_in = None;
    let mut reachable = true;
    if running {
        let agents: Vec<String> = probe(guest)
            .into_iter()
            .filter(|(_, auth, _)| !matches!(auth.as_str(), "missing" | ""))
            .map(|(agent, auth, version)| {
                let signed = match auth.as_str() {
                    "yes" => " (signed in)",
                    "no" => {
                        sign_in.get_or_insert(agent);
                        " (not signed in)"
                    }
                    _ => "",
                };
                format!("{} {}{signed}", agent.name(), short_version(&version))
            })
            .collect();
        row(
            "Agents",
            &if agents.is_empty() {
                "none installed yet".into()
            } else {
                agents.join(", ")
            },
        );
        reachable = ssh::config_path(env).exists() && ssh::reachable(env);
        row(
            "SSH",
            &format!(
                "{}, port {} on this computer only{}",
                ssh::alias(env),
                env.config.ssh_port,
                if reachable { "" } else { " (not reachable)" }
            ),
        );
    }
    let name = &env.name;
    let next = if state != State::Absent && spec != guest.spec()? {
        for line in changed_briefly(guest, &spec)? {
            println!("{line}");
        }
        format!("Apply changed settings with {}.", hint(name, "reload"))
    } else if !running {
        format!("Start it with {}.", hint(name, ""))
    } else if !reachable {
        format!("Repair SSH access with {}.", hint(name, "up"))
    } else if let Some(copy) = review {
        format!(
            "Review the changes with {}.",
            hint(name, &format!("diff {copy}"))
        )
    } else if env.config.projects.is_empty() {
        format!("Share a folder with {}.", hint(name, "share PATH"))
    } else if let Some(agent) = sign_in {
        format!(
            "Sign in with {}.",
            hint(name, &format!("login {}", agent.command()))
        )
    } else {
        format!("Use it from other apps with {}.", hint(name, "connect"))
    };
    println!("{next}");
    other_dungeons(name)?;
    Ok(0)
}

/// What a reload would change, under a heading.
pub(super) fn changed_briefly(guest: &Guest<'_>, spec: &str) -> Result<Vec<String>> {
    let Some(old) = guest.recorded_args(spec) else {
        return Ok(vec!["Settings changed.".into()]);
    };
    let changes = describe_changes(guest.env, &old, &guest.create_args()?);
    let mut lines = vec!["Settings changed:".to_string()];
    lines.extend(changes.iter().map(|line| format!("  {}", ui::clean(line))));
    Ok(lines)
}

/// One line per dungeon other than `current`.
pub(super) fn other_dungeons(current: &str) -> Result<()> {
    let others: Vec<String> = crate::env::list()?
        .into_iter()
        .filter(|name| name != current)
        .collect();
    if others.is_empty() {
        return Ok(());
    }
    println!("\nOther dungeons (use -d NAME):");
    for name in others {
        let line = Env::load(&name).and_then(|env| {
            let state = match Guest::new(&env).state()?.0 {
                State::Absent => "not started".to_string(),
                State::Running => "running".into(),
                State::Stopped => "stopped".into(),
                State::Other(other) => other,
            };
            let shares: Vec<String> = env
                .config
                .projects
                .iter()
                .map(|p| crate::env::tilde(&p.path))
                .collect();
            Ok(if shares.is_empty() {
                state
            } else {
                format!("{state}, shares {}", shares.join(", "))
            })
        });
        match line {
            Ok(line) => println!("  {name:<8} {line}"),
            Err(e) => println!("  {name:<8} not usable: {e}"),
        }
    }
    Ok(())
}

/// Name dungeons whose container does not match this build or their settings.
pub(super) fn outdated() -> Result<i32> {
    for name in crate::env::list()? {
        let stale = Env::load(&name).and_then(|env| {
            let guest = Guest::new(&env);
            let (state, spec) = guest.state()?;
            Ok(state != State::Absent && spec != guest.spec()?)
        });
        if stale.unwrap_or(false) {
            println!("Dungeon {name:?} needs {}.", hint(&name, "reload"));
        }
    }
    Ok(0)
}

/// The number in text such as `opencode v2.6.7` or `2.1.357 (Claude Code)`.
pub(super) fn short_version(text: &str) -> &str {
    text.split_whitespace()
        .map(|word| word.trim_start_matches('v'))
        .find(|word| word.starts_with(|c: char| c.is_ascii_digit()))
        .unwrap_or("")
}

/// Each agent with its sign-in state (`yes`, `no`, `unknown`, `missing`) and version.
pub(super) fn probe(guest: &Guest<'_>) -> Vec<(Harness, String, String)> {
    let out = guest
        .script(PROBE, &[], None, 60)
        .ok()
        .map(|(_, out)| out)
        .unwrap_or_default();
    Harness::ALL
        .into_iter()
        .map(|harness| {
            let line = out
                .lines()
                .find(|l| l.starts_with(&format!("{}|", harness.command())))
                .unwrap_or("");
            let mut parts = line.splitn(3, '|').skip(1);
            let auth = parts.next().unwrap_or("").to_string();
            let version = parts
                .next()
                .unwrap_or("")
                .chars()
                .filter(|c| c.is_ascii_graphic() || *c == ' ')
                .take(60)
                .collect();
            (harness, auth, version)
        })
        .collect()
}

pub(super) fn status_details(guest: &Guest<'_>) -> Result<i32> {
    let env = guest.env;
    let (state, spec) = guest.state()?;
    let drift = state != State::Absent && spec != guest.spec()?;
    let state_text = match &state {
        State::Absent => format!("absent (run {})", hint(&env.name, "up")),
        State::Running => "running".into(),
        State::Stopped => format!("stopped (run {})", hint(&env.name, "up")),
        State::Other(s) => s.clone(),
    };
    println!("Dungeon      {} ({})", env.name, env.dir.display());
    println!("Engine       {}", env.config.engine.program());
    let image = guest.image()?;
    let present = if guest.image_present()? {
        "present"
    } else {
        "built on next up"
    };
    println!("Image        {image} ({present})");
    println!("Container    {} {state_text}", guest.container());
    if drift {
        println!(
            "             configuration changed: run {} (home is kept)",
            hint(&env.name, "reload")
        );
    }
    let volume = if guest.volume_present()? {
        "present"
    } else {
        "created on next up"
    };
    println!(
        "Home         {} -> {} ({volume}; separate from this computer's home)",
        guest.volume(),
        guest_home()
    );
    if env.config.projects.is_empty() {
        println!(
            "Projects     none (open one with {})",
            hint(&env.name, "PATH")
        );
    }
    for (i, project) in env.config.projects.iter().enumerate() {
        let label = if i == 0 { "Projects" } else { "" };
        let source = if project.mode == Mode::Copy {
            format!(
                "{} (safe copy of {}{})",
                env.copy_dir(project).display(),
                project.path.display(),
                match pending(env, project) {
                    Some(0) => ", nothing to apply".into(),
                    Some(count) => format!(", {count} change(s) to review"),
                    None => String::new(),
                }
            )
        } else {
            project.path.display().to_string()
        };
        println!(
            "{label:<12} {source} -> {} ({})",
            env.guest_path(project),
            project.mode.describe()
        );
    }
    let imported = if env.config.opencode_import.is_empty() {
        "nothing imported".to_string()
    } else {
        format!("{} (read-only copy)", env.config.opencode_import.join(", "))
    };
    if import::shared(env) {
        println!("OpenCode cfg shared with this computer (~/.config/opencode)");
    } else {
        println!(
            "OpenCode cfg {}: {imported}",
            env.config.config_mode().label()
        );
    }
    let fingerprint = ssh::fingerprint(env).unwrap_or_else(|| "no key yet".into());
    let extra = ssh::extra_keys(env)?.lines().count();
    println!(
        "SSH          127.0.0.1:{} key-only, {fingerprint}, {extra} additional keys",
        env.config.ssh_port
    );
    if state != State::Running {
        return Ok(0);
    }
    let reachable = ssh::config_path(env).exists() && ssh::reachable(env);
    if reachable {
        println!(
            "             reachable: {}, {}, {}",
            hint(&env.name, "connect"),
            hint(&env.name, "ssh"),
            hint(&env.name, "tunnel PORT")
        );
    } else {
        println!(
            "             not reachable with this key: run {} to reinstall access",
            hint(&env.name, "up")
        );
    }
    for (i, (harness, auth, version)) in probe(guest).into_iter().enumerate() {
        let label = if i == 0 { "Agents" } else { "" };
        let name = harness.command();
        let login = hint(&env.name, &format!("login {name}"));
        let text = match auth.as_str() {
            "missing" | "" => format!(
                "not installed: {}",
                hint(&env.name, &format!("update agent {name}"))
            ),
            "yes" => format!("{version}, logged in"),
            "no" => format!("{version}, not logged in: {login}"),
            _ => format!("{version}, login with {login} or /connect in the TUI"),
        };
        println!("{label:<12} {name}: {text}");
    }
    Ok(0)
}
