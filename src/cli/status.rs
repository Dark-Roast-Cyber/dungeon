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

/// `good` or `bad`, whichever is so, and what to do about `bad`.
fn check(problems: &mut u32, ok: bool, [good, bad]: [&str; 2], fix: &str) {
    if ok {
        ui::ok(good);
    } else {
        problem(problems, bad, fix);
    }
}

fn problem(problems: &mut u32, text: &str, fix: &str) {
    *problems += 1;
    ui::failed(text);
    if !fix.is_empty() {
        ui::say(&format!("    {fix}"));
    }
}

/// Read-only checks for the setup problems users actually hit. Exit 1 on any failure.
pub(super) fn doctor(name: &str) -> Result<i32> {
    let mut problems = 0;
    ui::section("This computer");
    for tool in ["ssh", "ssh-keygen"] {
        check(
            &mut problems,
            on_path(tool),
            [
                &format!("`{tool}` is installed"),
                &format!("`{tool}` is not installed"),
            ],
            "Install the OpenSSH client.",
        );
    }
    let readable = match Settings::load() {
        Ok(_) => {
            ui::ok("your settings can be read");
            true
        }
        Err(e) => {
            problem(&mut problems, &e.to_string(), "");
            false
        }
    };
    if remote_session() && crate::windows::home().is_none() {
        ui::note(&format!(
            "you are connected over SSH. To use apps on the computer you are at, run {}.\n  \
             Signing in with a browser there takes an extra step, which `dungeon login` explains.",
            hint(name, "connect remote")
        ));
    }
    let exists = exists(name)?;
    if !readable || !exists {
        match Engine::select(EngineChoice::Auto) {
            Ok(engine) => ui::ok(&format!("{} works", engine.program())),
            Err(e) => problem(&mut problems, &e.to_string(), ""),
        }
        ui::note(&if readable {
            format!(
                "dungeon {name:?} does not exist yet. Create it with {}.",
                hint(name, "")
            )
        } else {
            "dungeons were not checked. Correct your settings first, then run `dungeon doctor` again.".into()
        });
        return Ok(i32::from(problems > 0));
    }
    ui::section(&format!("Dungeon {name:?}"));
    let env = Env::load(name)?;
    let guest = Guest::new(&env);
    let (state, spec) = match guest.state() {
        Ok(found) => found,
        Err(e) => {
            problem(&mut problems, &e.to_string(), "");
            return Ok(1);
        }
    };
    ui::ok(&format!("{} works", env.config.engine.program()));
    match crate::boot::missing(env.config.engine) {
        Some(missing) if missing.is_empty() => {
            ui::ok("dungeons you leave running start again after a reboot");
        }
        Some(_) => ui::note(
            "dungeons stay stopped after a reboot. Change that with `dungeon config boot`.",
        ),
        None => {}
    }
    for project in &env.config.projects {
        let source = env.mount_source(project);
        check(
            &mut problems,
            source.is_dir(),
            [
                &format!(
                    "{} exists ({})",
                    crate::paths::tilde(&project.path),
                    project.mode.access()
                ),
                &format!("{} is missing", source.display()),
            ],
            "Put it back, or stop sharing it with `dungeon unshare`.",
        );
    }
    if state == State::Absent {
        ui::note(&format!(
            "it has not been started yet. Start it with {}.",
            hint(name, "up")
        ));
        return Ok(i32::from(problems > 0));
    }
    check(
        &mut problems,
        spec == guest.spec()?,
        [
            "the dungeon runs with your current settings",
            "some changes are waiting for a restart",
        ],
        &format!("Review and apply them with {}.", hint(name, "reload")),
    );
    if state != State::Running {
        ui::note(&format!(
            "the dungeon is stopped, so some checks were skipped. Start it with {}.",
            hint(name, "up")
        ));
        return Ok(i32::from(problems > 0));
    }
    let port = env.config.ssh_port;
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
        [
            &format!("apps can reach the dungeon over SSH (port {port})"),
            &format!("apps cannot reach the dungeon over SSH (port {port})"),
        ],
        &format!("Set up its SSH access again with {}.", hint(name, "up")),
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
                format!(" and keeps trying ({count} recent failures)")
            } else {
                String::new()
            };
            problem(
                &mut problems,
                &format!("OpenCode in the dungeon could not load the plugin {file}{looping}"),
                "OpenCode's log in the dungeon says why. If it needs a file that is only on this\n    \
                 computer, importing your settings again leaves it out.",
            );
        }
        if failed.is_empty() && env.config.harnesses.contains(&Harness::Opencode) {
            ui::ok("no recent plugin problems in OpenCode");
        }
    }
    eprintln!();
    if problems == 0 {
        ui::ok("No problems found.");
    } else {
        ui::failed(&format!("{} found.", ui::count(problems, "problem")));
    }
    Ok(i32::from(problems > 0))
}

pub(super) fn list() -> Result<i32> {
    let names = crate::env::list()?;
    if names.is_empty() {
        ui::say("There are no dungeons yet. Create one with `dungeon`.");
    }
    summaries("", &names);
    Ok(0)
}

/// `f` for every item at once, so that an engine that hangs is waited for only once.
pub(super) fn each<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    std::thread::scope(|s| {
        let started: Vec<_> = items.iter().map(|item| s.spawn(|| f(item))).collect();
        started.into_iter().map(finished).collect()
    })
}

pub(super) fn finished<T>(thread: std::thread::ScopedJoinHandle<'_, T>) -> T {
    (thread.join()).unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}

/// Whether changes wait for a restart, from what `Guest::state` returned.
pub(super) fn stale(guest: &Guest<'_>, state: &State, spec: &str) -> Result<bool> {
    Ok(*state != State::Absent && spec != guest.spec()?)
}

/// One dungeon in `list --json`, described in docs/architecture.md. What could not
/// be found out is null, and `error` says why.
#[derive(Default, serde::Serialize)]
struct Listed {
    name: String,
    default: bool,
    engine: Option<Engine>,
    state: Option<String>,
    restart_needed: Option<bool>,
    folders: Vec<crate::env::Project>,
    agents: Vec<Harness>,
    ssh_port: Option<u16>,
    error: Option<String>,
}

pub(super) fn list_json() -> Result<i32> {
    let usual = usual_name(&Settings::load()?);
    let listed = each(&crate::env::list()?, |name| {
        let mut listed = Listed {
            name: name.clone(),
            default: *name == usual,
            ..Listed::default()
        };
        listed.error = listed.fill().err().map(|e| e.to_string());
        listed
    });
    println!("{}", serde_json::to_string(&listed)?);
    Ok(0)
}

impl Listed {
    fn fill(&mut self) -> Result<()> {
        let env = Env::load(&self.name)?;
        self.engine = Some(env.config.engine);
        self.folders.clone_from(&env.config.projects);
        self.agents.clone_from(&env.config.harnesses);
        self.ssh_port = Some(env.config.ssh_port);
        let guest = Guest::new(&env);
        let (state, spec) = guest.state()?;
        self.state = Some(state.describe().into());
        self.restart_needed = Some(stale(&guest, &state, &spec)?);
        Ok(())
    }
}

/// Each dungeon on one line.
fn summaries(indent: &str, names: &[String]) {
    let width = names.iter().map(String::len).max().unwrap_or(0);
    for (name, summary) in names.iter().zip(each(names, |name| summary(name))) {
        let shown = ui::name(&format!("{name:<width$}"));
        println!("{indent}{shown}  {summary}");
    }
}

fn summary(name: &str) -> String {
    let line = Env::load(name).and_then(|env| {
        let (state, _) = Guest::new(&env).state()?;
        let state = ui::state(state.describe());
        let shares: Vec<String> = env
            .config
            .projects
            .iter()
            .map(|p| {
                let (path, mode) = (crate::paths::tilde(&p.path), p.mode.describe());
                // Commands take this name; say it when the path does not.
                if p.path.file_name().is_some_and(|f| f == p.name.as_str()) {
                    format!("{path} ({mode})")
                } else {
                    format!("{path} as {} ({mode})", p.name)
                }
            })
            .collect();
        Ok(if shares.is_empty() {
            format!("{state}, shares nothing")
        } else {
            format!("{state}, shares {}", shares.join(", "))
        })
    });
    line.unwrap_or_else(|e| format!("not usable: {}", ui::clean_text(&e.to_string())))
}

/// What limits the dungeon, and whether the running guest really has it.
fn limits(guest: &Guest<'_>, running: bool) -> Result<Vec<(&'static str, String)>> {
    let env = guest.env;
    let mut rows = vec![];
    if !env.network.is_open() {
        let mut text = env.network.describe();
        if running && !guest.network_limited()? {
            let fix = hint(&env.name, "reload");
            text.push_str(&format!(" (not in effect; fix it with {fix})"));
        }
        rows.push(("Network", text));
    }
    if env.limits.no_nested_containers {
        let mut text = String::from("no containers or sandboxes of its own");
        if running && !guest.nesting_blocked() {
            text.push_str(" (not in effect)");
        }
        rows.push(("Limits", text));
    }
    Ok(rows)
}

/// One line per fact, then the one next step that matters most.
pub(super) fn status(guest: &Guest<'_>) -> Result<i32> {
    let env = guest.env;
    let (state, spec) = guest.state()?;
    let running = state == State::Running;
    println!("{}: {}", ui::name(&env.name), ui::state(state.describe()));
    let row = |label: &str, text: &str| ui::row(&format!("  {label:<8}"), text);
    let mut review = None;
    for (i, project) in env.config.projects.iter().enumerate() {
        let detail = match (project.mode, pending(env, project)) {
            (Mode::Copy, Some(count)) if count > 0 => {
                review.get_or_insert(&project.name);
                format!("safe copy, {} to review", ui::count(count, "change"))
            }
            (Mode::Copy, Some(_)) => "safe copy, no changes to apply".into(),
            (Mode::Live, _) if crate::paths::is_settings(&project.path) => {
                "read/write, also used by your own programs".into()
            }
            (mode, _) => mode.access().to_string(),
        };
        row(
            if i == 0 { "Shares" } else { "" },
            &format!("{} ({detail})", crate::paths::tilde(&project.path)),
        );
    }
    if env.config.projects.is_empty() {
        row("Shares", "nothing");
    }
    for (label, text) in limits(guest, running)? {
        row(label, &text);
    }
    if import::outdated(env) {
        row("OpenCode", &outdated_copy(env));
    }
    let mut sign_in = None;
    let mut reachable = true;
    if running {
        let (agents, kept) = probe(guest);
        let agents: Vec<String> = agents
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
        for session in kept {
            row("Running", &session);
        }
        ssh::ensure_name(env)?;
        reachable = ssh::config_path(env).exists() && ssh::reachable(env);
        row(
            "SSH",
            &format!(
                "{}, port {} on this computer only{}",
                ssh::name(env),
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
        format!("Apply this with {}.", hint(name, "reload"))
    } else if !running {
        format!("Start it with {}.", hint(name, ""))
    } else if !reachable {
        format!(
            "Apps cannot connect over SSH. Fix it with {}.",
            hint(name, "up")
        )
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
    ui::say_out(&next);
    other_dungeons(name)?;
    Ok(0)
}

/// What a reload would change, under a heading.
pub(super) fn changed_briefly(guest: &Guest<'_>, spec: &str) -> Result<Vec<String>> {
    let Some(old) = guest.recorded_args(spec) else {
        return Ok(vec!["Some changes are waiting for a restart.".into()]);
    };
    let changes = describe_changes(guest.env, &old, &guest.create_args()?);
    let mut lines = vec!["After a restart:".to_string()];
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
    println!(
        "\n{} (choose one with -d NAME):",
        ui::name("Other dungeons")
    );
    summaries("  ", &others);
    Ok(())
}

/// Name dungeons whose container does not match this build or their settings.
pub(super) fn outdated() -> Result<i32> {
    for name in crate::env::list()? {
        let stale = Env::load(&name).and_then(|env| {
            let guest = Guest::new(&env);
            let (state, spec) = guest.state()?;
            stale(&guest, &state, &spec)
        });
        if stale.unwrap_or(false) {
            // Always with -d: the line may be used from another folder.
            ui::say_out(&format!(
                "Dungeon {name:?} needs a restart to use this version: `dungeon -d {name} reload`"
            ));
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

/// Each agent with its sign-in state (`yes`, `no`, `unknown`, `missing`) and version,
/// then those that run without needing a terminal.
type Probe = (Vec<(Harness, String, String)>, Vec<String>);

pub(super) fn probe(guest: &Guest<'_>) -> Probe {
    use crate::engine::{TMUX_SESSIONS, tmux_session};
    let out = guest
        .script(&format!("{PROBE}\n{TMUX_SESSIONS}"), &[], None, 60)
        .ok()
        .map(|(_, out)| out)
        .unwrap_or_default();
    let agents = Harness::ALL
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
        .collect();
    (agents, out.lines().filter_map(tmux_session).collect())
}

fn outdated_copy(env: &Env) -> String {
    format!(
        "its copy of your settings is out of date; update it with {}",
        hint(&env.name, "--agent opencode")
    )
}

/// A line of `status --verbose`.
fn detail(label: &str, text: &str) {
    ui::row(&format!("{label:<12}"), text);
}

/// What an app on this computer needs to connect without the set-up of `connect local`.
fn ssh_details(env: &Env) {
    detail(
        "",
        &format!("user dungeon, key file {}", ssh::key_path(env).display()),
    );
    if let Some(pin) = ssh::host_fingerprint(env) {
        detail("", &format!("host key {pin}"));
    }
    if let Some(config) =
        shell_path(&ssh::config_path(env)).filter(|_| ssh::config_path(env).exists())
    {
        detail("", &format!("ssh -F {config} {}", ssh::name(env)));
    }
}

pub(super) fn status_details(guest: &Guest<'_>) -> Result<i32> {
    let env = guest.env;
    let (state, spec) = guest.state()?;
    let drift = state != State::Absent && spec != guest.spec()?;
    let state_text = match &state {
        State::Absent => format!("not started yet (start it with {})", hint(&env.name, "up")),
        State::Running => "running".into(),
        State::Stopped => format!("stopped (start it with {})", hint(&env.name, "up")),
        State::Other(s) => s.clone(),
    };
    detail("Dungeon", &format!("{} ({})", env.name, env.dir.display()));
    detail("Engine", env.config.engine.program());
    let image = guest.image()?;
    let present = if guest.image_present()? {
        "present"
    } else {
        "built at the next start"
    };
    detail("Image", &format!("{image} ({present})"));
    detail("Container", &format!("{} {state_text}", guest.container()));
    if drift {
        detail(
            "",
            &format!(
                "changes are waiting for a restart: {}",
                hint(&env.name, "reload")
            ),
        );
    }
    let volume = if guest.volume_present()? {
        "present"
    } else {
        "created at the first start"
    };
    detail(
        "Home",
        &format!(
            "{} at {} ({volume}; not your own home)",
            guest.volume(),
            guest_home()
        ),
    );
    if env.config.projects.is_empty() {
        detail(
            "Shares",
            &format!(
                "nothing (share a folder with {})",
                hint(&env.name, "share PATH")
            ),
        );
    }
    for (i, project) in env.config.projects.iter().enumerate() {
        let label = if i == 0 { "Shares" } else { "" };
        let source = if project.mode == Mode::Copy {
            format!(
                "{} (safe copy of {}{})",
                env.copy_dir(project).display(),
                project.path.display(),
                match pending(env, project) {
                    Some(0) => ", no changes to apply".into(),
                    Some(count) => format!(", {} to review", ui::count(count, "change")),
                    None => String::new(),
                }
            )
        } else {
            project.path.display().to_string()
        };
        detail(
            label,
            &format!(
                "{source} at {} ({})",
                env.guest_path(project),
                project.mode.describe()
            ),
        );
    }
    for (label, text) in limits(guest, state == State::Running)? {
        detail(label, &text);
    }
    let imported = if env.config.opencode_import.is_empty() {
        "nothing copied in".to_string()
    } else {
        format!("{} (read-only copy)", env.config.opencode_import.join(", "))
    };
    if import::shared(env) {
        detail(
            "OpenCode",
            "uses your own settings, shared (~/.config/opencode)",
        );
    } else {
        detail(
            "OpenCode",
            &format!("settings: {}, {imported}", env.config.config_mode().label()),
        );
        if import::outdated(env) {
            detail("", &outdated_copy(env));
        }
    }
    let fingerprint = ssh::fingerprint(env).unwrap_or_else(|| "no key yet".into());
    let extra = ssh::extra_keys(env)?.lines().count();
    detail(
        "SSH",
        &format!(
            "127.0.0.1:{}, key only, {fingerprint}, {} added",
            env.config.ssh_port,
            ui::count(extra, "key")
        ),
    );
    if crate::windows::home().is_none() {
        ssh_details(env);
    }
    if state != State::Running {
        return Ok(0);
    }
    let reachable = ssh::config_path(env).exists() && ssh::reachable(env);
    if reachable {
        detail(
            "",
            &format!(
                "works: {}, {}, {}",
                hint(&env.name, "connect"),
                hint(&env.name, "ssh"),
                hint(&env.name, "tunnel PORT")
            ),
        );
    } else {
        detail(
            "",
            &format!("cannot connect; fix it with {}", hint(&env.name, "up")),
        );
    }
    let (agents, kept) = probe(guest);
    for (i, (harness, auth, version)) in agents.into_iter().enumerate() {
        let label = if i == 0 { "Agents" } else { "" };
        let name = harness.command();
        let login = hint(&env.name, &format!("login {name}"));
        let text = match auth.as_str() {
            "missing" | "" => format!(
                "not installed; add it with {}",
                hint(&env.name, &format!("update agent {name}"))
            ),
            "yes" => format!("{version}, signed in"),
            "no" => format!("{version}, not signed in; use {login}"),
            _ => format!("{version}; sign in with {login} or /connect inside it"),
        };
        detail(label, &format!("{name}: {text}"));
    }
    for session in kept {
        detail("Running", &session);
    }
    Ok(0)
}
