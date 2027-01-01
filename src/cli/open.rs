//! Create a dungeon and open an agent in it, with the approvals on the way.

use super::*;

/// A new snapshot reaches the guest on recreation. Offer it on a terminal;
/// `--yes` approves the snapshot only.
pub(super) fn apply_import(env: &Env, yes: bool) -> Result<()> {
    let guest = Guest::new(env);
    let recreate = hint(&env.name, "reload");
    let (state, spec) = guest.state()?;
    if state == State::Absent {
        eprintln!("The dungeon uses them when it starts.");
    } else if !yes && question::possible() && approve_drift(&guest, &spec, false)? {
        guest.replace()?;
        ui::ok(&format!(
            "Restarted dungeon {:?}. Reconnect any open apps.",
            env.name
        ));
    } else {
        ui::say(&format!(
            "Not in effect yet. Restart the dungeon with {recreate}."
        ));
    }
    Ok(())
}

/// The command a mistyped word most likely meant.
fn similar_command(word: &str) -> Option<String> {
    let commands = Cli::command();
    let names = commands
        .get_subcommands()
        .filter(|command| !command.is_hide_set())
        .flat_map(|command| command.get_name_and_visible_aliases());
    similar(word, names).map(String::from)
}

/// The name that a mistyped word is closest to, if one is close.
pub(super) fn similar<'a>(word: &str, names: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    names
        .map(|name| {
            let typos = if word.len() > 1 && name.starts_with(word) {
                0
            } else if swapped(word, name) {
                1
            } else {
                edits(word, name)
            };
            (typos, name)
        })
        // Short words are close to everything.
        .filter(|(typos, name)| *typos <= name.len() / 3)
        .min_by_key(|(typos, _)| *typos)
        .map(|(_, name)| name)
}

/// Whether the words differ only by two neighbours that changed places.
fn swapped(a: &str, b: &str) -> bool {
    let a: Vec<char> = a.chars().collect();
    (1..a.len()).any(|i| {
        let mut a = a.clone();
        a.swap(i - 1, i);
        a.into_iter().eq(b.chars())
    })
}

/// Insertions, deletions and replacements between two words.
fn edits(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let replace = diagonal + usize::from(x != *y);
            diagonal = row[j + 1];
            row[j + 1] = replace.min(row[j] + 1).min(diagonal + 1);
        }
    }
    row[b.len()]
}

pub(super) fn exists(name: &str) -> Result<bool> {
    Ok(Env::dir_for(name)?.join("config.json").exists())
}

/// A new, unsaved environment on the selected engine.
pub(super) fn new_env(
    name: &str,
    engine: Option<EngineChoice>,
    image: Option<String>,
    ssh_port: Option<u16>,
) -> Result<Env> {
    let choice = match engine {
        Some(choice) => choice,
        None => match std::env::var("DUNGEON_ENGINE").ok().as_deref() {
            None | Some("") | Some("auto") => EngineChoice::Auto,
            Some("podman") => EngineChoice::Podman,
            Some("docker") => EngineChoice::Docker,
            Some(other) => return Err(Error::new(format!("unknown DUNGEON_ENGINE {other:?}"))),
        },
    };
    Env::new(
        name,
        Config {
            schema: SCHEMA,
            engine: Engine::select(choice)?,
            image,
            ssh_port: match ssh_port {
                Some(port) => port,
                None => crate::env::free_ssh_port()?,
            },
            projects: vec![],
            opencode_import: vec![],
            opencode_config: Some(ConfigMode::Follow),
            harnesses: vec![],
            auth_setup: vec![],
            connect_offered: false,
        },
    )
}

/// Where a default was saved; only with `--verbose`.
pub(super) fn saved_in() -> Result<String> {
    Ok(if ui::verbose() {
        format!("\n  {}", settings::path()?.display())
    } else {
        String::new()
    })
}

pub(super) fn created(env: &Env) {
    eprintln!();
    ui::ok(&format!("Created dungeon {:?}.", env.name));
    if !ui::verbose() {
        return;
    }
    ui::kv("Engine", env.config.engine.program());
    ui::kv("SSH", format!("127.0.0.1:{}", env.config.ssh_port));
    if let Some(limit) = env.limits.pids_limit {
        ui::kv("Processes", format!("at most {limit}"));
    }
    if env.limits.git_guard {
        ui::kv("Git guard", "Git settings and hooks are read-only");
    }
    if env.limits.no_nested_containers {
        ui::kv("Nesting", "no containers or sandboxes of its own");
    }
    ui::kv("Config", crate::paths::tilde(&env.dir));
    ui::kv("Image", env.config.image.as_deref().unwrap_or("built in"));
}

pub(super) fn init(
    name: &str,
    engine: Option<EngineChoice>,
    projects: Vec<PathBuf>,
    image: Option<String>,
    ssh_port: Option<u16>,
    limits: LimitArgs,
) -> Result<i32> {
    create(name, engine, projects, image, ssh_port, limits)?;
    ui::say(&format!(
        "Open an agent with {}. To only start it, use {}, then sign in with {}.",
        hint(name, ""),
        hint(name, "up"),
        hint(name, "login AGENT")
    ));
    Ok(0)
}

/// Create a dungeon's configuration and key from user defaults; no container.
pub(super) fn create(
    name: &str,
    engine: Option<EngineChoice>,
    projects: Vec<PathBuf>,
    image: Option<String>,
    ssh_port: Option<u16>,
    limits: LimitArgs,
) -> Result<()> {
    if exists(name)? {
        return Err(Error::new(format!("dungeon {name:?} already exists")));
    }
    ui::banner();
    let image = match image {
        Some(image) => Some(image),
        None => Settings::load()?.image,
    };
    let mut env = new_env(name, engine, image, ssh_port)?;
    env.check_network()?;
    for path in &projects {
        env.add_project(path, None, Mode::Live)?;
    }
    // Before the dungeon exists, so it never does without them.
    settings::add_limits(
        name,
        &settings::LimitsChoice {
            git_guard: limits.git_guard.then_some(true),
            no_nested_containers: limits.no_nested_containers.then_some(true),
            pids_limit: limits.pids_limit,
        },
    )?;
    let env = Env::create(name, env.config)?;
    ssh::ensure_key(&env)?;
    created(&env);
    for project in &env.config.projects {
        eprintln!(
            "  {} -> {}",
            crate::paths::tilde(&project.path),
            env.guest_path(project)
        );
    }
    Ok(())
}

/// `dungeon [PATH]`: create or reuse the dungeon, mount PATH after approval,
/// apply the OpenCode configuration mode, then open the harness.
pub(super) fn open(
    name: &str,
    flag: Option<Harness>,
    config: Option<ConfigArg>,
    auth: Option<Auth>,
    path: Option<&Path>,
    yes: bool,
    safe: bool,
) -> Result<i32> {
    let target = match path {
        Some(path) => {
            let target = std::fs::canonicalize(path).map_err(|e| {
                if e.kind() != std::io::ErrorKind::NotFound {
                    return Error::new(format!("{}: {e}", path.display()));
                }
                unknown_command(path)
            })?;
            if !target.is_dir() {
                return Err(Error::new(format!("{} is not a folder", target.display())));
            }
            Some(target)
        }
        None => None,
    };
    let cwd = std::env::current_dir()
        .ok()
        .and_then(|p| std::fs::canonicalize(p).ok());
    let settings = Settings::load()?;
    let chosen = settings.at(target.as_deref().or(cwd.as_deref()));
    let existed = exists(name)?;
    if !existed {
        ui::banner();
    }
    let harness = match flag.or(chosen.agent) {
        Some(harness) => harness,
        None => prompt_harness()?,
    };
    let mut env = if existed {
        Env::load(name)?
    } else {
        new_env(name, None, chosen.image.clone(), None)?
    };
    let drifted = if existed {
        drifted(&env)?
    } else {
        env.check_network()?;
        false
    };
    if let Some(image) = chosen.image.as_ref().filter(|_| existed)
        && env.config.image.as_ref() != Some(image)
    {
        ui::later(&format!(
            "your defaults name the image {image}, but dungeon {name:?} keeps {}. Only new dungeons use the default.",
            env.config.image.as_deref().unwrap_or("the built-in image")
        ));
    }
    let (state, spec) = if existed {
        Guest::new(&env).state()?
    } else {
        (State::Absent, String::new())
    };
    if !existed && target.is_none() && !safe && interactive() {
        offer_folder(&mut env, cwd.as_deref())?;
    }
    let mut recreate = false;
    // Safe mode works on a private copy of the directory. `--safe` starts or
    // reopens one; plain `dungeon` inside a copied directory reopens it.
    let here = target.as_deref().or(cwd.as_deref());
    let copied = here
        .and_then(|dir| env.copied(dir))
        .filter(|_| here.is_some_and(|dir| safe || env.mapped(dir).is_none()));
    let mut unsaved = Unsaved(None);
    let mut safe_project = None;
    // How much running work the user agreed to stop.
    let mut stopping = 0;
    let workdir = if let Some((project, dir)) = copied {
        if !safe && target.is_some() {
            return Err(Error::new(format!(
                "dungeon {name:?} works on a safe copy of {}. Open the copy with {}. To share the real folder instead, apply its changes with {} and delete it with {}",
                crate::paths::tilde(&project.path),
                hint(name, "--safe PATH"),
                hint(name, &format!("apply {}", project.name)),
                hint(name, &format!("discard {}", project.name))
            )));
        }
        refresh_copy(&env, &project)?;
        ui::note(&format!(
            "safe mode: agents work on a copy of {}. See changes with {}; bring them back with {}.",
            crate::paths::tilde(&project.path),
            hint(name, "diff"),
            hint(name, "apply")
        ));
        safe_project = Some(project);
        dir
    } else if safe {
        let dir = here.ok_or_else(|| Error::new("--safe needs a folder"))?;
        if env.mapped(dir).is_some() {
            return Err(Error::new(format!(
                "dungeon {name:?} already shares the real {}, so a copy would not protect it. Use another dungeon: `dungeon -d NAME --safe PATH`",
                crate::paths::tilde(dir)
            )));
        }
        let project = env.add_project(dir, None, Mode::Copy)?.clone();
        stopping = approve_copy(&env, &project, existed, &state, yes)?;
        let start = host_commit(&project.path, "HEAD");
        let report = copy::copy_project(&project.path, &env.copy_dir(&project))?;
        unsaved.0 = Some((
            name.into(),
            project.clone(),
            env.copy_dir(&project),
            baseline_path(&env, &project),
        ));
        save_baseline(&env, &project, &report.baseline)?;
        save_start(&env, &project, start.as_deref())?;
        eprintln!(
            "Copied {}. Left out {}: names that look like credentials, links and special files.",
            ui::count(report.files, "file"),
            report.skipped.len()
        );
        if ui::verbose() {
            for skipped in &report.skipped {
                eprintln!("  left out {skipped}");
            }
        }
        recreate = true;
        let dir = env.guest_path(&project);
        safe_project = Some(project);
        dir
    } else {
        match &target {
            Some(target) => match env.mapped(target) {
                Some(dir) => dir,
                None => {
                    let project = env.add_project(target, None, Mode::Live)?.clone();
                    stopping = approve_mount(&env, &project, existed, &state, yes)?;
                    recreate = true;
                    env.guest_path(&project)
                }
            },
            None => cwd
                .as_deref()
                .map(|cwd| env.guest_cwd(cwd))
                .unwrap_or_else(|| guest_home().into()),
        }
    };
    let visible = target.is_some()
        || safe_project.is_some()
        || cwd.as_deref().is_some_and(|cwd| env.mapped(cwd).is_some());
    if let Some(cwd) = cwd.as_deref().filter(|_| !visible) {
        suggest_dungeon(name, cwd);
    }
    let mut wanted = chosen.agents;
    wanted.push(harness);
    wanted.sort();
    wanted.dedup();
    env.config.select(&wanted);
    let previous = env.config.config_mode();
    match config {
        Some(ConfigArg::Follow) => env.config.opencode_config = Some(ConfigMode::Follow),
        Some(ConfigArg::Copy) => env.config.opencode_config = Some(ConfigMode::Copy),
        Some(ConfigArg::None) => env.config.opencode_config = Some(ConfigMode::None),
        Some(ConfigArg::Renew) | None => {}
    }
    // Adding a project already listed and approved stopping the guest's work.
    let approved = recreate;
    recreate |= apply_config(&mut env, config, previous, harness)?;
    // The folder on this computer, before other commands' changes can move it.
    let source: Option<PathBuf> = env
        .supplier(&workdir)
        .map(|(_, source)| source.components().collect());
    env.save()?;
    let drifted = drifted || env.saved.merged;
    unsaved.0 = None;
    if !existed {
        created(&env);
    }
    if let Some(target) = target.as_deref().filter(|t| t.to_str().is_some())
        && NAMED.get() == Some(&true)
        && chosen.dungeon.as_deref().unwrap_or("default") != name
    {
        settings::set_folder_dungeon(target, name)?;
        ui::later(&format!(
            "in {}, `dungeon` now opens dungeon {name:?}.{}",
            crate::paths::tilde(target),
            saved_in()?
        ));
    }
    if chosen.agent.is_none() {
        settings::set_agent(harness)?;
        ui::later(&format!(
            "`dungeon` now opens {}. Change it with `dungeon config agent NAME`.{}",
            harness.name(),
            saved_in()?
        ));
        if completion_missing() {
            ui::later(
                "to complete commands and folders with Tab, run `dungeon completion install`.",
            );
        }
    }

    let guest = Guest::new(&env);
    let mut keep = false;
    if state != State::Absent {
        let current = spec == guest.spec()?;
        if approved {
            let go = if drifted && !current {
                ui::warn("Other changes are waiting for a restart too.");
                approve_drift(&guest, &spec, yes)?
            } else {
                approve_new_work(&guest, stopping)?
            };
            if !go {
                return Err(Error::new(format!(
                    "the folder is not in the dungeon until it restarts. Restart it with {}",
                    hint(name, "reload")
                )));
            }
        } else if recreate && (current || !drifted) {
            // The new OpenCode snapshot was approved; stopping work was not.
            recreate = approve_stop(true, &guest.sessions()?, "restart the dungeon")?;
            keep = !recreate;
        } else if !current {
            recreate = approve_drift(&guest, &spec, yes)?;
            keep = !recreate && interactive();
        }
    }
    if keep && state == State::Running {
        ui::later(&format!(
            "the running dungeon does not have the new changes yet. Apply them with {}.",
            hint(name, "reload")
        ));
    } else if recreate && state != State::Absent {
        guest.replace()?;
        ui::ok(&format!(
            "Restarted dungeon {:?}. Reconnect any open apps.",
            env.name
        ));
    } else if state != State::Running || spec != guest.spec()? {
        guest.up()?;
    } else {
        guest.share_identity();
    }
    if let Some(project) = &safe_project {
        ignore_left_out(&env, project);
    }
    ensure_installed(&guest, &wanted)?;
    if let Some(choice) = auth_choice(&env, harness, auth)? {
        if choice == Auth::Skip {
            remember_auth(&mut env, harness)?;
        } else {
            let code = guest_login(&mut env, harness, choice == Auth::Browser)?;
            if code != 0 {
                return Ok(code);
            }
        }
    }
    let place = |env: &Env| match &source {
        Some(source) => in_guest(env, source, &workdir, safe_project.as_ref()),
        None => Ok(workdir.clone()),
    };
    if !yes {
        let folder = place(&env)?;
        offer_connect(&mut env, &folder)?;
    }
    let workdir = place(&env)?;
    let guest = Guest::new(&env);
    // The guest's own client opens this directory on the background service
    // OpenCode Desktop also uses, so a session outlives this terminal.
    // From a folder the agent cannot see, it opens in another one, whose session is
    // not the one meant.
    let keep = settings.keep_running && visible && harness != Harness::Opencode;
    let argv = if keep {
        crate::engine::kept_command(harness, &workdir)
    } else {
        vec![harness.command().into()]
    };
    let code = guest.exec(&argv, &workdir, &[])?;
    if let Some(project) = &safe_project {
        write_back(&env, &project.name, Review::Offer)?;
    }
    Ok(code)
}

/// Where the container has a folder of this computer, or a safe `copy`. Asked of the
/// container itself: with changes waiting for a restart, `expected` may have the files
/// of another folder, or the real ones instead of the copy.
pub(super) fn in_guest(
    env: &Env,
    source: &Path,
    expected: &str,
    copy: Option<&crate::env::Project>,
) -> Result<String> {
    let guest = Guest::new(env);
    let (_, spec) = guest.state()?;
    let args = match guest.recorded_args(&spec) {
        Some(args) => args,
        None if spec == guest.spec()? => guest.create_args()?,
        // Made by an older version, which kept no record.
        None if copy.is_none() => return Ok(expected.into()),
        None => vec![],
    };
    args.iter()
        .filter_map(|arg| bind(arg))
        .filter_map(|(from, to, _)| Some((from, to, source.strip_prefix(from).ok()?)))
        .max_by_key(|(from, ..)| from.len())
        .map(|(_, to, rest)| Path::new(to).join(rest).components().collect::<PathBuf>())
        .map(|place| place.display().to_string())
        .ok_or_else(|| {
            Error::new(format!(
                "{} is not in the running dungeon yet. Restart it with {}, then open it again",
                match copy {
                    Some(project) => format!("the safe copy {}", project.name),
                    None => crate::paths::tilde(source),
                },
                hint(&env.name, "reload")
            ))
        })
}

/// The number of running sessions it may stop.
pub(super) fn approve_copy(
    env: &Env,
    project: &crate::env::Project,
    existed: bool,
    state: &State,
    yes: bool,
) -> Result<usize> {
    eprintln!(
        "Safe mode: agents work on a private copy of {}, at {} in {} {:?}.\n\
         Nothing changes in {} until you run {}.\n\
         Links and names that look like credentials are left out of the copy.",
        crate::paths::tilde(&project.path),
        env.guest_path(project),
        if existed {
            "dungeon"
        } else {
            "the new dungeon"
        },
        env.name,
        crate::paths::tilde(&project.path),
        hint(&env.name, "apply")
    );
    if *state != State::Absent {
        eprintln!("{RESTARTS}");
    }
    let sessions = Guest::new(env).sessions()?;
    if !approve_stop(yes, &sessions, "make the copy")? {
        return Err(Error::new("cancelled; nothing changed"));
    }
    Ok(sessions.len())
}

/// A new copy of the named dungeon, with its directory and baseline. Deleted if
/// opening it stops before it is saved.
pub(super) struct Unsaved(Option<(String, crate::env::Project, PathBuf, PathBuf)>);

impl Drop for Unsaved {
    fn drop(&mut self) {
        let Some((name, project, dir, baseline)) = &self.0 else {
            return;
        };
        // Copying OpenCode settings saves too, so it may be there after all.
        let saved = Env::read(name).map_or(true, |config| {
            config.is_some_and(|c| c.projects.contains(project))
        });
        if !saved {
            let _ = std::fs::remove_dir_all(dir);
            let _ = std::fs::remove_file(baseline);
            let _ = std::fs::remove_file(baseline.with_extension("start"));
        }
    }
}

/// PATH names nothing here, so it was probably meant as a command.
pub(super) fn unknown_command(path: &Path) -> Error {
    Error::new(format!(
        "there is no command or folder {:?}. {}",
        path.display().to_string(),
        match path.to_str().and_then(similar_command) {
            Some(command) => format!("Did you mean `dungeon {command}`?"),
            None => "See `dungeon help` for the commands".into(),
        }
    ))
}

/// Point at dungeons that already share this folder, or at sharing it. Without `-d`, one
/// that is alone in sharing it was selected already.
pub(super) fn suggest_dungeon(current: &str, cwd: &Path) {
    let others: Vec<String> = crate::env::list()
        .unwrap_or_default()
        .into_iter()
        .filter(|other| other != current)
        .filter(|other| Env::load(other).is_ok_and(|env| env.mapped(cwd).is_some()))
        .map(|other| hint(&other, ""))
        .collect();
    if others.is_empty() {
        if crate::paths::check_project_path(cwd).is_ok() {
            ui::later(&format!(
                "the agent could not see this folder, because it is not shared. Share it with {}.",
                hint(current, "share .")
            ));
        }
    } else {
        ui::later(&format!(
            "dungeon {current:?} could not see this folder. These dungeons can: {}.\n  \
             To always use one of them here, run `dungeon -d NAME .` once.",
            others.join(", ")
        ));
    }
}

/// Apply `--config` and the persisted mode; true when the snapshot changed.
pub(super) fn apply_config(
    env: &mut Env,
    config: Option<ConfigArg>,
    previous: ConfigMode,
    harness: Harness,
) -> Result<bool> {
    match config {
        Some(ConfigArg::Copy | ConfigArg::Renew) => {
            use std::io::IsTerminal;
            if !std::io::stdin().is_terminal() {
                return Err(Error::new(
                    "reviewing your OpenCode settings needs a terminal; --yes only covers sharing the folder",
                ));
            }
            import::renew(env)?;
            if config == Some(ConfigArg::Renew) {
                // Renewing from `none` keeps the approved snapshot instead of removing it next launch.
                env.config.opencode_config = Some(match previous {
                    ConfigMode::None => ConfigMode::Copy,
                    mode => mode,
                });
            }
            Ok(true)
        }
        _ if env.config.config_mode() == ConfigMode::None => {
            if env.config.opencode_import.is_empty() {
                return Ok(false);
            }
            import::remove(env)?;
            Ok(true)
        }
        _ if env.config.config_mode() == ConfigMode::Follow && harness == Harness::Opencode => {
            import::refresh(env)
        }
        _ => Ok(false),
    }
}

/// The number of running sessions it may stop.
pub(super) fn approve_mount(
    env: &Env,
    project: &crate::env::Project,
    existed: bool,
    state: &State,
    yes: bool,
) -> Result<usize> {
    eprintln!(
        "Share {} ({}) with {} {:?}.",
        crate::paths::tilde(&project.path),
        project.mode.access(),
        if existed {
            "dungeon"
        } else {
            "the new dungeon"
        },
        env.name
    );
    ui::warn(EDITS_REAL_FILES);
    folder_warnings(env, project);
    if *state != State::Absent {
        eprintln!("{RESTARTS}");
    }
    let sessions = Guest::new(env).sessions()?;
    if !approve_stop(yes, &sessions, "share it")? {
        return Err(Error::new("cancelled; nothing changed"));
    }
    Ok(sessions.len())
}

/// Said whenever a folder is shared read/write, in the same words.
pub(super) const EDITS_REAL_FILES: &str = "Agents edit your real files there, not a copy.";

/// What sharing a settings directory means beyond sharing source code.
pub(super) fn folder_warnings(env: &Env, project: &crate::env::Project) {
    if project.mode != Mode::Copy
        && let Some(advice) = crate::windows::inside::slow_folder(&project.path)
    {
        ui::later(&advice);
    }
    if !crate::paths::is_settings(&project.path) || project.mode == Mode::Copy {
        return;
    }
    ui::warn(if project.mode == Mode::Live {
        "Your own programs load these settings, so an agent could change what they run here,\n\
         on this computer. Agents can also read any API keys in them."
    } else {
        "Agents can read any API keys in them."
    });
    if import::shared(env) {
        ui::note("While shared, they are used instead of the dungeon's own OpenCode settings.");
        let broken = import::unloadable(env);
        if !broken.is_empty() {
            ui::warn(&format!(
                "These load files the dungeon does not have. OpenCode keeps retrying them there:\n{}",
                ui::clean_lines(&broken)
            ));
        }
    }
}

/// A new dungeon sees no files. Offer the current folder, unless it is the home
/// or another place that is never shared.
pub(super) fn offer_folder(env: &mut Env, cwd: Option<&Path>) -> Result<()> {
    let Some(dir) = cwd.filter(|dir| crate::paths::check_project_path(dir).is_ok()) else {
        return Ok(());
    };
    ui::section("Folder");
    eprintln!(
        "Agents see only the folders you share. Share {}?",
        crate::paths::tilde(dir)
    );
    ui::warn(EDITS_REAL_FILES);
    if import::confirm("Type y to share it, or press Enter to skip: ")? {
        let project = env.add_project(dir, None, Mode::Live)?.clone();
        folder_warnings(env, &project);
    }
    Ok(())
}

pub(super) fn prompt_harness() -> Result<Harness> {
    use std::io::BufRead;
    if !interactive() {
        return Err(Error::new(
            "choose an agent first: add --agent opencode, claude or codex. Dungeon remembers it",
        ));
    }
    ui::section("Which agent do you want to use?");
    for (i, agent) in Harness::ALL.iter().enumerate() {
        eprintln!("  {}  {}", ui::command(&(i + 1).to_string()), agent.name());
    }
    loop {
        ui::prompt("Choose [1-3, Enter for 1]: ")?;
        let mut line = String::new();
        if std::io::stdin().lock().read_line(&mut line)? == 0 {
            return Err(Error::new("no agent chosen"));
        }
        if let Some(agent) = agent_answer(line.trim()) {
            return Ok(agent);
        }
    }
}

/// A menu number or name; Enter picks the first.
pub(super) fn agent_answer(answer: &str) -> Option<Harness> {
    match answer {
        "" => Some(Harness::ALL[0]),
        "1" | "2" | "3" => Some(Harness::ALL[answer.parse::<usize>().ok()? - 1]),
        name => Harness::from_str(name, true).ok(),
    }
}
