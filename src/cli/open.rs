//! Create a dungeon and open an agent in it, with the approvals on the way.

use super::*;

/// A new snapshot reaches the guest on recreation. Offer it on a terminal;
/// `--yes` approves the snapshot only.
pub(super) fn apply_import(env: &Env, yes: bool) -> Result<()> {
    use std::io::IsTerminal;
    let guest = Guest::new(env);
    let recreate = ui::command(&hint(&env.name, "reload"));
    if guest.state()?.0 == State::Absent {
        eprintln!("The next start of {} uses it.", guest.container());
    } else if !yes
        && std::io::stdin().is_terminal()
        && approve_stop(
            false,
            &guest.sessions()?,
            &format!(
                "Type yes to restart {} now (logins, sessions and agents are kept): ",
                guest.container()
            ),
        )?
    {
        guest.replace()?;
        eprintln!(
            "Restarted {}; logins, sessions and agents were kept.",
            guest.container()
        );
    } else {
        eprintln!("Apply this configuration with {recreate}.");
    }
    Ok(())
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
    Ok(Env {
        name: name.into(),
        dir: Env::dir_for(name)?,
        config: Config {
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
    })
}

/// Where a default was saved; only with `--verbose`.
pub(super) fn saved_in() -> Result<String> {
    Ok(if ui::verbose() {
        format!("\n  {}", Defaults::path()?.display())
    } else {
        String::new()
    })
}

pub(super) fn created(env: &Env) {
    eprintln!();
    ui::ok(&format!("Created dungeon {:?}", env.name));
    if !ui::verbose() {
        return;
    }
    ui::kv("Engine", env.config.engine.program());
    ui::kv("SSH", format!("127.0.0.1:{}", env.config.ssh_port));
    ui::kv("Config", env.dir.display());
    ui::kv("Image", env.config.image.as_deref().unwrap_or("built in"));
}

pub(super) fn init(
    name: &str,
    engine: Option<EngineChoice>,
    projects: Vec<PathBuf>,
    image: Option<String>,
    ssh_port: Option<u16>,
) -> Result<i32> {
    create(name, engine, projects, image, ssh_port)?;
    eprintln!(
        "Next: {} (or {}, then {}).",
        ui::command(&hint(name, "")),
        ui::command(&hint(name, "up")),
        ui::command(&hint(name, "login AGENT"))
    );
    Ok(0)
}

/// Create a dungeon's configuration and key from user defaults; no container.
pub(super) fn create(
    name: &str,
    engine: Option<EngineChoice>,
    projects: Vec<PathBuf>,
    image: Option<String>,
    ssh_port: Option<u16>,
) -> Result<()> {
    if exists(name)? {
        return Err(Error::new(format!("dungeon {name:?} already exists")));
    }
    ui::banner();
    let image = match image {
        Some(image) => Some(image),
        None => Defaults::load()?.image,
    };
    let mut env = new_env(name, engine, image, ssh_port)?;
    for path in &projects {
        env.add_project(path, None, Mode::Live)?;
    }
    let env = Env::create(name, env.config)?;
    ssh::ensure_key(&env)?;
    created(&env);
    for project in &env.config.projects {
        eprintln!(
            "  {} -> {}",
            project.path.display(),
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
                Error::new(format!(
                    "{}: {e} (not a directory or a dungeon command; see `dungeon --help`)",
                    path.display()
                ))
            })?;
            if !target.is_dir() {
                return Err(Error::new(format!(
                    "{} is not a directory",
                    target.display()
                )));
            }
            Some(target)
        }
        None => None,
    };
    let cwd = std::env::current_dir()
        .ok()
        .and_then(|p| std::fs::canonicalize(p).ok());
    let mut defaults = Defaults::load()?;
    let settings = defaults.resolve(target.as_deref().or(cwd.as_deref()));
    let existed = exists(name)?;
    if !existed {
        ui::banner();
    }
    let harness = match flag.or(settings.harness) {
        Some(harness) => harness,
        None => prompt_harness()?,
    };
    let mut env = if existed {
        Env::load(name)?
    } else {
        new_env(name, None, settings.image.clone(), None)?
    };
    if let Some(image) = settings.image.as_ref().filter(|_| existed)
        && env.config.image.as_ref() != Some(image)
    {
        ui::later(&format!(
            "defaults select image {image}, but dungeon {name:?} keeps {}; an existing dungeon's image never changes.",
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
    let workdir = if let Some((project, dir)) = copied {
        if !safe && target.is_some() {
            return Err(Error::new(format!(
                "{} is a safe copy in dungeon {name:?}. Reopen it with {}, or write it back with {} and remove the copy to mount the directory live",
                project.path.display(),
                hint(name, "--safe PATH"),
                hint(name, &format!("apply {}", project.name))
            )));
        }
        refresh_copy(&env, &project)?;
        ui::note(&format!(
            "safe mode: working on a copy of {}. {} lists changes; {} writes them back.",
            project.path.display(),
            hint(name, "diff"),
            hint(name, "apply")
        ));
        safe_project = Some(project);
        dir
    } else if safe {
        let dir = here.ok_or_else(|| Error::new("--safe needs a directory"))?;
        if env.mapped(dir).is_some() {
            return Err(Error::new(format!(
                "{} is already mounted live in dungeon {name:?}, so a copy would not protect it. Use another dungeon: `dungeon -d NAME --safe PATH`",
                dir.display()
            )));
        }
        let project = env.add_project(dir, None, Mode::Copy)?.clone();
        approve_copy(&env, &project, existed, &state, yes)?;
        let report = copy::copy_project(&project.path, &env.copy_dir(&project))?;
        unsaved.0 = Some(env.copy_dir(&project));
        save_baseline(&env, &project, &report.baseline)?;
        eprintln!(
            "Copied {} file(s); skipped {} (credential-like names, symlinks and special files).",
            report.files,
            report.skipped.len()
        );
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
                    approve_mount(&env, &project, existed, &state, yes)?;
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
    if let (None, None, Some(cwd)) = (&target, &safe_project, cwd.as_deref())
        && env.mapped(cwd).is_none()
    {
        suggest_dungeon(name, cwd);
    }
    let mut wanted = settings.harnesses;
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
    env.save()?;
    unsaved.0 = None;
    if !existed {
        created(&env);
    }
    if let Some(target) = target.as_deref().filter(|t| t.to_str().is_some())
        && NAMED.get() == Some(&true)
        && settings.dungeon.as_deref().unwrap_or("default") != name
    {
        defaults
            .projects
            .entry(target.to_path_buf())
            .or_default()
            .dungeon = Some(name.into());
        defaults.save()?;
        ui::later(&format!(
            "plain `dungeon` in {} now selects dungeon {name:?}.{}",
            crate::env::tilde(target),
            saved_in()?
        ));
    }
    if settings.harness.is_none() {
        defaults.harness = Some(harness);
        defaults.save()?;
        ui::later(&format!(
            "`dungeon` now opens {} by default.{}",
            harness.name(),
            saved_in()?
        ));
    }

    let guest = Guest::new(&env);
    let mut keep = false;
    if state != State::Absent && !approved {
        if recreate {
            // The new OpenCode snapshot was approved; stopping work was not.
            recreate = approve_stop(
                true,
                &guest.sessions()?,
                &format!("Type yes to stop them and restart {}: ", guest.container()),
            )?;
            keep = !recreate;
        } else if spec != guest.spec()? {
            recreate = approve_drift(&guest, &spec, yes)?;
            keep = !recreate && interactive();
        }
    }
    if keep && state == State::Running {
        ui::later(&format!(
            "this dungeon still runs with its old settings. Apply the new ones with {}.",
            hint(name, "reload")
        ));
    } else if recreate && state != State::Absent {
        guest.replace()?;
        eprintln!(
            "Restarted {}; logins, sessions and agents were kept.",
            guest.container()
        );
    } else if state != State::Running || spec != guest.spec()? {
        guest.up()?;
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
    if !yes {
        offer_connect(&mut env, &workdir)?;
    }
    let guest = Guest::new(&env);
    // The guest's own client opens this directory on the background service
    // OpenCode Desktop also uses, so a session outlives this terminal.
    let code = guest.exec(&[harness.command().into()], &workdir, &[])?;
    if let Some(project) = &safe_project {
        write_back(&env, &project.name, Review::Offer)?;
    }
    Ok(code)
}

pub(super) fn approve_copy(
    env: &Env,
    project: &crate::env::Project,
    existed: bool,
    state: &State,
    yes: bool,
) -> Result<()> {
    eprintln!(
        "Safe mode: a private copy of {} appears at {} in dungeon {:?}{}.\n\
         Agents read and edit only the copy. Nothing reaches {} until you approve it with {}.\n\
         Credential-like names and symlinks are not copied.",
        project.path.display(),
        env.guest_path(project),
        env.name,
        if existed { "" } else { " (created now)" },
        project.path.display(),
        hint(&env.name, "apply")
    );
    if *state != State::Absent {
        eprintln!(
            "This restarts dungeon {:?}. Logins, sessions and agents are kept.",
            env.name
        );
    }
    if !approve_stop(yes, &Guest::new(env).sessions()?, "Type yes to copy it: ")? {
        return Err(Error::new("not approved; nothing changed"));
    }
    Ok(())
}

/// A copy no configuration names yet; deleted if opening it stops before saving.
pub(super) struct Unsaved(pub(super) Option<PathBuf>);

impl Drop for Unsaved {
    fn drop(&mut self) {
        if let Some(dir) = &self.0 {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

/// Point at dungeons that already share this folder, or at sharing it. Selection
/// stays explicit.
pub(super) fn suggest_dungeon(current: &str, cwd: &Path) {
    let others: Vec<String> = crate::env::list()
        .unwrap_or_default()
        .into_iter()
        .filter(|other| other != current)
        .filter(|other| Env::load(other).is_ok_and(|env| env.mapped(cwd).is_some()))
        .map(|other| ui::command(&hint(&other, "")))
        .collect();
    if others.is_empty() {
        if crate::env::check_project_path(cwd).is_ok() {
            ui::later(&format!(
                "this folder is not shared, so the agent could not see it. Share it with {}.",
                ui::command(&hint(current, "share ."))
            ));
        }
    } else {
        ui::later(&format!(
            "this folder is not shared with dungeon {current:?}. It is shared with: {}\n  \
             Add `.` once (`dungeon -d NAME .`) to make plain `dungeon` select that one here.",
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
                    "configuration review requires a terminal; --yes only approves the project mount",
                ));
            }
            let entries = env.config.opencode_import.clone();
            import::import(env, &entries, false, false)?;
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

pub(super) fn approve_mount(
    env: &Env,
    project: &crate::env::Project,
    existed: bool,
    state: &State,
    yes: bool,
) -> Result<()> {
    eprintln!(
        "Share {} with dungeon {:?}{} ({}).",
        crate::env::tilde(&project.path),
        env.name,
        if existed { "" } else { " (created now)" },
        project.mode.access()
    );
    ui::warn("Its agents can change these files immediately.");
    settings_warning(env, project);
    if *state != State::Absent {
        eprintln!(
            "This restarts the dungeon. Logins, sessions and agents are kept; changes outside its home are lost."
        );
    }
    if !approve_stop(yes, &Guest::new(env).sessions()?, "Type yes to share it: ")? {
        return Err(Error::new("not approved; nothing changed"));
    }
    Ok(())
}

/// What sharing a settings directory means beyond sharing source code.
pub(super) fn settings_warning(env: &Env, project: &crate::env::Project) {
    if !crate::env::is_settings(&project.path) || project.mode == Mode::Copy {
        return;
    }
    if project.mode == Mode::Live {
        ui::warn(
            "Programs on this computer load these settings, so an agent can change what they run here.",
        );
    }
    ui::warn("The dungeon can read any API keys stored in them.");
    if import::shared(env) {
        ui::note("They replace the dungeon's own OpenCode settings and imports while shared.");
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
    let Some(dir) = cwd.filter(|dir| crate::env::check_project_path(dir).is_ok()) else {
        return Ok(());
    };
    ui::section("Folder");
    eprintln!(
        "Your agent only sees folders you share. Share {} (read/write)?",
        crate::env::tilde(dir)
    );
    ui::warn("Agents can change these files immediately.");
    if import::confirm("Type yes to share it, or press Enter to skip: ")? {
        let project = env.add_project(dir, None, Mode::Live)?.clone();
        settings_warning(env, &project);
    }
    Ok(())
}

pub(super) fn prompt_harness() -> Result<Harness> {
    use std::io::BufRead;
    if !interactive() {
        return Err(Error::new(
            "no default agent yet: rerun with --agent opencode|claude|codex (it is remembered)",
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
