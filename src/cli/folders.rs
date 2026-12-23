//! Share folders, and review and write back safe copies.

use super::*;

/// Apply approved sharing now. Running work is stopped only after a typed `yes`;
/// otherwise the change waits for the next `reload`. `done` is said only once true.
pub(super) fn apply_sharing(env: &Env, done: &str) -> Result<()> {
    let pending = || {
        ui::warn(&format!(
            "Saved, but not applied: the running dungeon keeps its old folders and access. Apply it with {}.",
            hint(&env.name, "reload")
        ));
    };
    let guest = Guest::new(env);
    if guest.state()?.0 == State::Absent {
        ui::ok(done);
        ui::note(&format!("{} starts the dungeon.", hint(&env.name, "")));
        return Ok(());
    }
    let sessions = guest.sessions()?;
    let now = if sessions.is_empty() {
        true
    } else {
        interactive()
            && approve_stop(
                true,
                &sessions,
                "Type yes to stop them and restart the dungeon now: ",
            )?
    };
    if now {
        restart(&guest).inspect_err(|_| pending())?;
        ui::ok(done);
        ui::ok(&format!(
            "Restarted dungeon {:?}. Open connections need to reconnect.",
            env.name
        ));
    } else {
        pending();
    }
    Ok(())
}

pub(super) fn share(
    name: &str,
    path: &Path,
    folder: Option<&str>,
    readonly: bool,
    yes: bool,
) -> Result<i32> {
    let path =
        std::fs::canonicalize(path).map_err(|e| Error::new(format!("{}: {e}", path.display())))?;
    let mode = if readonly { Mode::Readonly } else { Mode::Live };
    let existed = exists(name)?;
    let mut env = if existed {
        Env::load(name)?
    } else {
        let image = Defaults::load()?.resolve(Some(&path)).image;
        new_env(name, None, image, None)?
    };
    let shown = crate::env::tilde(&path);
    if env.shared_mode(&path) == Some(mode) {
        ui::ok(&format!(
            "{shown} is already shared with dungeon {name:?} ({}).",
            mode.access()
        ));
        note_unapplied(&env)?;
        return Ok(0);
    }
    let same = |p: &&mut crate::env::Project| p.path == path && p.mode != Mode::Copy;
    let project = if let Some(project) = env.config.projects.iter_mut().find(same) {
        project.mode = mode;
        project.clone()
    } else {
        env.add_project(&path, folder, mode)?.clone()
    };
    eprintln!("Share {shown} with dungeon {name:?} ({}).", mode.access());
    if mode == Mode::Live {
        ui::warn("Its agents can change these files immediately.");
    }
    settings_warning(&env, &project);
    let guest = Guest::new(&env);
    if existed && guest.state()?.0 != State::Absent {
        eprintln!("This restarts the dungeon. Logins, sessions and agents are kept.");
    }
    if !yes && !import::confirm("Type yes to share it: ")? {
        return Err(Error::new("not approved; nothing changed"));
    }
    env.save()?;
    if !existed {
        created(&env);
    }
    apply_sharing(&env, &format!("Shared {shown} ({}).", mode.access()))?;
    Ok(0)
}

pub(super) fn unshare(name: &str, target: &str) -> Result<i32> {
    let mut env = Env::load(name)?;
    let index = match env.find_project(target) {
        Ok(index) => index,
        Err(e) => {
            // A folder below a shared one cannot be taken out of it.
            let parent = std::fs::canonicalize(target)
                .ok()
                .and_then(|path| env.sharing(&path).map(|p| crate::env::tilde(&p.path)));
            return Err(match parent {
                Some(parent) => Error::new(format!(
                    "{target} is part of {parent}, which is shared as a whole. Unshare that folder, or cover this one with {}",
                    hint(name, "share PATH --read-only")
                )),
                None => {
                    note_unapplied(&env)?;
                    e
                }
            });
        }
    };
    let found = &env.config.projects[index];
    if found.mode == Mode::Copy {
        return Err(Error::new(format!(
            "{} is a safe copy, not a shared folder. Review it with {} and delete it with {}",
            found.name,
            hint(name, &format!("diff {}", found.name)),
            hint(name, &format!("discard {}", found.name))
        )));
    }
    let removed = env.config.projects.remove(index);
    env.save()?;
    let done = format!(
        "Stopped sharing {}. Its files are not touched.",
        crate::env::tilde(&removed.path)
    );
    apply_sharing(&env, &done)?;
    Ok(0)
}

pub(super) fn project(name: &str, cmd: ProjectCmd) -> Result<i32> {
    let mut env = Env::load(name)?;
    match cmd {
        ProjectCmd::Add {
            path,
            name,
            copy,
            readonly,
        } => {
            let mode = match (copy, readonly) {
                (true, _) => Mode::Copy,
                (_, true) => Mode::Readonly,
                _ => Mode::Live,
            };
            let project = env.add_project(&path, name.as_deref(), mode)?.clone();
            if mode == Mode::Copy {
                let target = env.copy_dir(&project);
                let report = copy::copy_project(&project.path, &target)?;
                let saved =
                    save_baseline(&env, &project, &report.baseline).and_then(|()| env.save());
                if let Err(e) = saved {
                    let _ = std::fs::remove_dir_all(&target);
                    return Err(e);
                }
                eprintln!(
                    "Copied {} file(s), {} bytes, from {} to {}.",
                    report.files,
                    report.bytes,
                    project.path.display(),
                    target.display()
                );
                for skipped in report.skipped.iter().take(20) {
                    eprintln!("  skipped {skipped}");
                }
                if report.skipped.len() > 20 {
                    eprintln!("  ... and {} more skipped", report.skipped.len() - 20);
                }
                eprintln!(
                    "This is a safe copy: review changes with {} and write them back with {}.",
                    hint(&env.name, &format!("diff {}", project.name)),
                    hint(&env.name, &format!("apply {}", project.name))
                );
            } else {
                env.save()?;
                settings_warning(&env, &project);
            }
            eprintln!(
                "Added {} ({}) -> {}. Run {} to mount it (home is kept).",
                project.path.display(),
                mode.describe(),
                env.guest_path(&project),
                hint(&env.name, "reload")
            );
        }
        ProjectCmd::Remove {
            project,
            delete_copy,
        } => {
            let index = env.find_project(&project)?;
            let found = &env.config.projects[index];
            match (found.mode, delete_copy) {
                (Mode::Copy, false) => {
                    return Err(Error::new(format!(
                        "{} is a safe copy; changes in {} exist nowhere else. Write them back with {}, then delete it with {}",
                        found.name,
                        env.copy_dir(found).display(),
                        hint(&env.name, &format!("apply {}", found.name)),
                        hint(&env.name, &format!("discard {}", found.name))
                    )));
                }
                (Mode::Live | Mode::Readonly, true) => {
                    return Err(Error::new("--delete-copy applies only to copied projects"));
                }
                _ => {}
            }
            let removed = env.config.projects.remove(index);
            env.save()?;
            if removed.mode == Mode::Copy {
                let _ = std::fs::remove_file(baseline_path(&env, &removed));
                match std::fs::remove_dir_all(env.copy_dir(&removed)) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
                    _ => {}
                }
                eprintln!(
                    "Removed copy {} and deleted its data. Run {} to unmount it; {} is untouched.",
                    removed.name,
                    hint(&env.name, "reload"),
                    removed.path.display()
                );
            } else {
                eprintln!(
                    "Removed {}. Run {} to unmount it; host files are untouched.",
                    removed.path.display(),
                    hint(&env.name, "reload")
                );
            }
        }
        ProjectCmd::List => {
            for project in &env.config.projects {
                println!(
                    "{}\t{}\t{}",
                    env.guest_path(project),
                    project.mode.label(),
                    project.path.display()
                );
            }
        }
    }
    Ok(0)
}

/// The copy `diff` and `apply` mean when none is named: the one made from
/// this directory, otherwise the only one.
pub(super) fn pick_copy(env: &Env, named: Option<String>) -> Result<String> {
    if let Some(named) = named {
        return Ok(named);
    }
    let here = std::env::current_dir()
        .ok()
        .and_then(|p| std::fs::canonicalize(p).ok())
        .and_then(|cwd| env.copied(&cwd));
    if let Some((project, _)) = here {
        return Ok(project.name);
    }
    let copies: Vec<&str> = env
        .config
        .projects
        .iter()
        .filter(|p| p.mode == Mode::Copy)
        .map(|p| p.name.as_str())
        .collect();
    match copies.as_slice() {
        [only] => Ok(only.to_string()),
        [] => Err(Error::new(format!(
            "dungeon {:?} has no safe copies; start one with {}",
            env.name,
            hint(&env.name, "--safe PATH")
        ))),
        _ => Err(Error::new(format!("name the copy: {}", copies.join(", ")))),
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Review {
    Diff,
    Apply {
        yes: bool,
    },
    /// After a safe session: ask on a terminal, and a refusal is not an error.
    Offer,
}

pub(super) fn baseline_path(env: &Env, project: &crate::env::Project) -> PathBuf {
    env.dir
        .join("baselines")
        .join(format!("{}.json", project.name))
}

pub(super) fn save_baseline(
    env: &Env,
    project: &crate::env::Project,
    baseline: &copy::Manifest,
) -> Result<()> {
    let path = baseline_path(env, project);
    crate::env::private_dir(path.parent().expect("baseline has a parent"))?;
    crate::env::write_private(&path, &serde_json::to_vec(baseline)?)
}

/// `diff`, `apply` and the offer after a safe session. The copy is guest
/// content: names are cleaned for display and only reviewed bytes are written.
/// How many guest changes a safe copy holds that are not on the host.
pub(super) fn pending(env: &Env, project: &crate::env::Project) -> Option<usize> {
    let baseline = load_baseline(env, project).ok()??;
    let (changes, _) = copy::changes(&project.path, &env.copy_dir(project), &baseline).ok()?;
    Some(changes.len())
}

pub(super) fn load_baseline(
    env: &Env,
    project: &crate::env::Project,
) -> Result<Option<copy::Manifest>> {
    match std::fs::read(baseline_path(env, project)) {
        Ok(bytes) => Ok(Some(serde_json::from_slice(&bytes)?)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// Before reopening a safe copy, bring in host changes to files the guest left alone.
pub(super) fn refresh_copy(env: &Env, project: &crate::env::Project) -> Result<()> {
    let Some(mut baseline) = load_baseline(env, project)? else {
        return Ok(());
    };
    let done = copy::refresh(&project.path, &env.copy_dir(project), &mut baseline)?;
    save_baseline(env, project, &baseline)?;
    if done.updated + done.removed > 0 {
        ui::note(&format!(
            "safe copy {}: took {} updated and {} removed file(s) from {}",
            project.name,
            done.updated,
            done.removed,
            project.path.display()
        ));
    }
    if done.differing > 0 {
        ui::note(&format!(
            "{} file(s) differ on both sides and were left alone; see {}",
            done.differing,
            hint(&env.name, &format!("diff {}", project.name))
        ));
    }
    Ok(())
}

pub(super) fn write_back(env: &Env, target: &str, review: Review) -> Result<i32> {
    use std::io::IsTerminal;
    let project = &env.config.projects[env.find_project(target)?];
    if project.mode != Mode::Copy {
        return Err(Error::new(format!(
            "{} is mounted {}; only safe copies have changes to write back",
            project.name,
            project.mode.describe()
        )));
    }
    let (source, copied) = (&project.path, env.copy_dir(project));
    let path = baseline_path(env, project);
    let Some(mut baseline) = load_baseline(env, project)? else {
        let text = format!(
            "{} was copied before write-back existed, so its starting point is unknown. Compare it yourself: git diff --no-index {} {}",
            project.name,
            shell_word(&source.display().to_string()),
            shell_word(&copied.display().to_string())
        );
        if review == Review::Offer {
            ui::note(&text);
            return Ok(0);
        }
        return Err(Error::new(text));
    };
    let (changes, scan) = copy::changes(source, &copied, &baseline)?;
    let apply_hint = hint(&env.name, &format!("apply {}", project.name));
    if review == Review::Offer {
        if changes.is_empty() {
            ui::note(&format!(
                "safe copy {}: nothing to write back",
                project.name
            ));
            return Ok(0);
        }
        ui::section(&format!("Safe copy {}", project.name));
    }
    for change in &changes {
        let letter = match (change.conflict, change.kind) {
            (Some(_), _) => 'C',
            (_, copy::Kind::Added) => 'A',
            (_, copy::Kind::Modified) => 'M',
            (_, copy::Kind::Deleted) => 'D',
        };
        let reason = change
            .conflict
            .map(|c| format!("\t({c})"))
            .unwrap_or_default();
        println!("{letter}\t{}{reason}", ui::clean(&change.rel));
    }
    for (rel, reason) in scan.skipped.iter().filter(|(_, r)| *r != "repository data") {
        eprintln!("  not written back: {} ({reason})", ui::clean(rel));
    }
    let conflicts = changes.iter().filter(|c| c.conflict.is_some()).count();
    let ready = changes.len() - conflicts;
    if conflicts > 0 {
        ui::warn(&format!(
            "{conflicts} conflict(s) marked C are never written: the host file changed too.\n\
             Resolve them by hand. `.git` and credential-like names are never written back."
        ));
    }
    eprintln!(
        "{ready} change(s) ready for {}. Inspect contents: git diff --no-index {} {}",
        source.display(),
        shell_word(&source.display().to_string()),
        shell_word(&copied.display().to_string())
    );
    let yes = match review {
        Review::Diff => {
            if ready > 0 {
                eprintln!("Write them with {apply_hint}.");
            }
            return Ok(0);
        }
        Review::Apply { yes } => yes,
        Review::Offer => false,
    };
    if ready == 0 {
        return Ok(i32::from(conflicts > 0 && review != Review::Offer));
    }
    if review == Review::Offer && !std::io::stdin().is_terminal() {
        eprintln!("Write them with {apply_hint}.");
        return Ok(0);
    }
    if !yes
        && !import::confirm(&format!(
            "Type yes to write {ready} change(s) to {}: ",
            source.display()
        ))?
    {
        if review == Review::Offer {
            eprintln!("Nothing written. The copy keeps them; write them later with {apply_hint}.");
            return Ok(0);
        }
        return Err(Error::new("not approved; nothing changed"));
    }
    let applied = copy::apply(source, &copied, &changes, &mut baseline);
    crate::env::write_private(&path, &serde_json::to_vec(&baseline)?)?;
    for failure in &applied.failed {
        ui::failed(&ui::clean(failure));
    }
    ui::ok(&format!(
        "Wrote {} file(s) and deleted {} in {}.",
        applied.written,
        applied.deleted,
        source.display()
    ));
    Ok(i32::from(conflicts > 0 || !applied.failed.is_empty()))
}
