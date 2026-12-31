//! Share folders, and review and write back safe copies.

use super::*;

/// Apply approved sharing now. Running work is stopped only after a typed `yes`;
/// otherwise the change waits for the next `reload`. `done` is said only once true;
/// None if the caller said it.
/// If the dungeon had `drifted` before, the other changes are shown and asked about.
pub(super) fn apply_sharing(env: &Env, drifted: bool, done: Option<&str>) -> Result<()> {
    let pending = || {
        ui::warn(&format!(
            "Not in effect yet: the dungeon keeps its old access until it restarts. Restart it with {}.",
            hint(&env.name, "reload")
        ));
    };
    let guest = Guest::new(env);
    let (state, spec) = guest.state()?;
    if state == State::Absent {
        if let Some(done) = done {
            ui::ok(done);
            ui::note(&format!("start the dungeon with {}.", hint(&env.name, "")));
        }
        return Ok(());
    }
    let now = if drifted {
        ui::warn("Other changes are waiting for a restart too.");
        approve_drift(&guest, &spec, false)?
    } else {
        let sessions = guest.sessions()?;
        sessions.is_empty()
            || interactive() && approve_stop(true, &sessions, "restart the dungeon")?
    };
    if now {
        restart(&guest).inspect_err(|_| pending())?;
        if let Some(done) = done {
            ui::ok(done);
        }
        ui::ok(&format!(
            "Restarted dungeon {:?}. Reconnect any open apps.",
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
    let path = crate::paths::real_folder(path)?;
    let mode = if readonly { Mode::Readonly } else { Mode::Live };
    let existed = exists(name)?;
    let mut env = if existed {
        Env::load(name)?
    } else {
        let image = Settings::load()?.at(Some(&path)).image;
        new_env(name, None, image, None)?
    };
    env.check_network()?;
    let drifted = drifted(&env)?;
    let shown = crate::paths::tilde(&path);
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
    eprintln!("Share {shown} ({}) with dungeon {name:?}.", mode.access());
    if mode == Mode::Live {
        ui::warn(EDITS_REAL_FILES);
    }
    folder_warnings(&env, &project);
    let guest = Guest::new(&env);
    if existed && guest.state()?.0 != State::Absent {
        eprintln!("{RESTARTS}");
    }
    if !yes && !import::confirm("Type y to share it: ")? {
        return Err(Error::new("cancelled; nothing changed"));
    }
    env.save()?;
    let drifted = drifted || env.saved.merged;
    if !existed {
        created(&env);
    }
    apply_sharing(
        &env,
        drifted,
        Some(&format!("Shared {shown} ({}).", mode.access())),
    )?;
    Ok(0)
}

pub(super) fn unshare(name: &str, target: &str) -> Result<i32> {
    let mut env = Env::load(name)?;
    let index = match env.find_project(target, false) {
        Ok(index) => index,
        Err(e) => {
            // A folder below a shared one cannot be taken out of it.
            let parent = std::fs::canonicalize(target)
                .ok()
                .and_then(|path| env.sharing(&path).filter(|p| p.path != path))
                .map(|p| crate::paths::tilde(&p.path));
            return Err(match parent {
                Some(parent) => Error::new(format!(
                    "{target} is inside {parent}, which is shared as a whole. Stop sharing {parent}, or keep agents from changing this part with {}",
                    hint(name, &format!("share {} --read-only", shell_word(target)))
                )),
                None => {
                    let _ = note_unapplied(&env);
                    e
                }
            });
        }
    };
    let found = &env.config.projects[index];
    if found.mode == Mode::Copy {
        return Err(Error::new(format!(
            "{} is a safe copy, not a shared folder. See its changes with {}, or delete it with {}",
            found.name,
            hint(name, &format!("diff {}", found.name)),
            hint(name, &format!("discard {}", found.name))
        )));
    }
    let drifted = drifted(&env)?;
    let removed = env.config.projects.remove(index);
    env.save()?;
    let drifted = drifted || env.saved.merged;
    let done = format!(
        "Stopped sharing {}. Your files stay as they are.",
        crate::paths::tilde(&removed.path)
    );
    apply_sharing(&env, drifted, Some(&done))?;
    Ok(0)
}

/// The safe copy `target` names, for `discard`.
pub(super) fn find_copy(env: &Env, target: &str) -> Result<usize> {
    let index = env.find_project(target, true)?;
    let found = &env.config.projects[index];
    if found.mode != Mode::Copy {
        return Err(Error::new(format!(
            "{} is shared directly ({}), so there is no copy to delete. Stop sharing it with {}",
            found.name,
            found.mode.access(),
            hint(
                &env.name,
                &format!("unshare {}", shell_word(&crate::paths::tilde(&found.path)))
            )
        )));
    }
    Ok(index)
}

/// Differs once a copy was made again or its state was saved, so that an answer
/// about one copy does not delete another of the same name.
pub(super) fn copy_version(
    env: &Env,
    project: &crate::env::Project,
) -> (Option<u64>, Option<std::time::SystemTime>) {
    use std::os::unix::fs::MetadataExt;
    let dir = std::fs::metadata(env.copy_dir(project)).ok();
    let baseline = std::fs::metadata(baseline_path(env, project)).ok();
    (
        dir.map(|meta| meta.ino()),
        baseline.and_then(|meta| meta.modified().ok()),
    )
}

/// Delete a safe copy and whatever was not applied from it.
pub(super) fn discard(env: &mut Env, index: usize) -> Result<()> {
    let drifted = drifted(env);
    let removed = env.config.projects.remove(index);
    env.save()?;
    let _ = std::fs::remove_file(baseline_path(env, &removed));
    let _ = std::fs::remove_file(start_path(env, &removed));
    match std::fs::remove_dir_all(env.copy_dir(&removed)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
        _ => {}
    }
    ui::ok(&format!(
        "Deleted the safe copy {}. Your files in {} stay as they are.",
        removed.name,
        crate::paths::tilde(&removed.path)
    ));
    // The container still has the folder. If the engine does not answer, `dungeon`
    // offers the restart the next time.
    match drifted {
        Ok(drifted) => apply_sharing(env, drifted || env.saved.merged, None),
        Err(_) => Ok(()),
    }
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
            "dungeon {:?} has no safe copies. Make one with {}",
            env.name,
            hint(&env.name, "--safe PATH")
        ))),
        _ => Err(Error::new(format!(
            "there are several safe copies. Name one: {}",
            copies.join(", ")
        ))),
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
    crate::paths::private_dir(path.parent().expect("baseline has a parent"))?;
    crate::paths::write_private(&path, &serde_json::to_vec(baseline)?)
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
            "the safe copy {} now has your latest changes from {} ({}).",
            project.name,
            crate::paths::tilde(&project.path),
            ui::count(done.updated + done.removed, "file")
        ));
    }
    if done.differing > 0 {
        ui::note(&format!(
            "{} changed both in the copy and in your folder, so the copy keeps its own version. See {}.",
            ui::count(done.differing, "file"),
            hint(&env.name, &format!("diff {}", project.name))
        ));
    }
    Ok(())
}

pub(super) fn write_back(env: &Env, target: &str, review: Review) -> Result<i32> {
    use std::io::IsTerminal;
    let project = &env.config.projects[env.find_project(target, true)?];
    if project.mode != Mode::Copy {
        return Err(Error::new(format!(
            "{} is shared directly ({}), so there is no copy to compare or apply",
            project.name,
            project.mode.access()
        )));
    }
    let (source, copied) = (&project.path, env.copy_dir(project));
    let path = baseline_path(env, project);
    let Some(mut baseline) = load_baseline(env, project)? else {
        let text = format!(
            "an older version of Dungeon made the safe copy {}, so it cannot tell what changed. Compare it yourself: git diff --no-index {} {}",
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
    if take_commits(env, project, review)? {
        return Ok(0);
    }
    let (changes, scan) = copy::changes(source, &copied, &baseline)?;
    let apply_hint = hint(&env.name, &format!("apply {}", project.name));
    if review == Review::Offer {
        if changes.is_empty() {
            ui::note(&format!(
                "the safe copy {} has no changes to apply.",
                project.name
            ));
            return Ok(0);
        }
        ui::section(&format!("Safe copy {}", project.name));
    }
    if review == Review::Diff {
        show_contents(source, &copied, &changes)?;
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
        eprintln!("  stays in the copy: {} ({reason})", ui::clean(rel));
    }
    let conflicts = changes.iter().filter(|c| c.conflict.is_some()).count();
    let ready = changes.len() - conflicts;
    if conflicts > 0 {
        ui::warn(&format!(
            "{} marked C also changed in your folder, so Dungeon leaves them alone.\n\
             Merge those yourself.",
            ui::count(conflicts, "file")
        ));
    }
    let can = format!(
        "{} can be applied to {}.",
        ui::count(ready, "change"),
        crate::paths::tilde(source)
    );
    if review == Review::Diff || changes.is_empty() {
        eprintln!("{can}");
    } else {
        let diff = hint(&env.name, &format!("diff {}", project.name));
        ui::say(&format!("{can} See what is in them with {diff}."));
    }
    let yes = match review {
        Review::Diff => {
            if ready > 0 {
                ui::say(&format!("Apply them with {apply_hint}."));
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
        ui::say(&format!("Apply them with {apply_hint}."));
        return Ok(0);
    }
    if !yes
        && !import::confirm(&format!(
            "Type y to apply {} to {}: ",
            ui::count(ready, "change"),
            crate::paths::tilde(source)
        ))?
    {
        if review == Review::Offer {
            ui::say(&format!(
                "Your folder is unchanged, and the copy keeps the changes. Apply them later with {apply_hint}."
            ));
            return Ok(0);
        }
        return Err(Error::new("cancelled; nothing changed"));
    }
    let applied = copy::apply(source, &copied, &changes, &mut baseline);
    crate::paths::write_private(&path, &serde_json::to_vec(&baseline)?)?;
    for failure in &applied.failed {
        ui::failed(&ui::clean(failure));
    }
    ui::ok(&format!(
        "Done: {} written and {} deleted in {}.",
        ui::count(applied.written, "file"),
        applied.deleted,
        crate::paths::tilde(source)
    ));
    Ok(i32::from(conflicts > 0 || !applied.failed.is_empty()))
}

/// The commit a safe copy was made at. Kept here, because the agent can change
/// anything in the copy.
fn start_path(env: &Env, project: &crate::env::Project) -> PathBuf {
    baseline_path(env, project).with_extension("start")
}

pub(super) fn save_start(
    env: &Env,
    project: &crate::env::Project,
    commit: Option<&str>,
) -> Result<()> {
    let path = start_path(env, project);
    crate::paths::write_private(&path, commit.unwrap_or_default().as_bytes())
}

/// The user's own Git in one of their folders. Never use it in a safe copy.
fn host_git(folder: &Path) -> std::process::Command {
    let mut git = std::process::Command::new("git");
    git.arg("-C").arg(folder);
    git.env_remove("GIT_DIR").env_remove("GIT_WORK_TREE");
    git.stdin(std::process::Stdio::null());
    git
}

fn host_says(folder: &Path, args: &[&str]) -> Option<String> {
    let out = host_git(folder).args(args).output().ok()?;
    let text = String::from_utf8(out.stdout).ok()?;
    out.status.success().then(|| text.trim().to_string())
}

/// The commit `name` stands for in the repository at `folder` itself, not one above it.
pub(super) fn host_commit(folder: &Path, name: &str) -> Option<String> {
    if !folder.join(".git").is_dir() {
        return None;
    }
    let commit = format!("{name}^{{commit}}");
    host_says(folder, &["rev-parse", "--quiet", "--verify", &commit])
        .filter(|id| crate::engine::commit_id(id))
}

/// Links and files that may hold credentials are not in a safe copy. Git there would
/// call them deleted, and agents would commit that. What the agent deleted was copied,
/// and what the user deleted is gone here too, so both still show. The list is made
/// here: asking the guest would tell it which files this computer has.
pub(super) fn ignore_left_out(env: &Env, project: &crate::env::Project) {
    let (source, copied) = (&project.path, env.copy_dir(project));
    if !copied.join(".git").is_dir() || !source.join(".git").is_dir() {
        return;
    }
    let run = || -> Result<bool> {
        let Some(baseline) = load_baseline(env, project)? else {
            return Ok(true);
        };
        let Some(tracked) = host_says(source, &["ls-files", "-z"]) else {
            return Ok(false);
        };
        let left_out: Vec<&str> = tracked
            .split_terminator('\0')
            .filter(|file| !baseline.contains_key(*file))
            .filter(|file| source.join(file).symlink_metadata().is_ok())
            .collect();
        if left_out.is_empty() {
            return Ok(true);
        }
        let dir = in_guest(env, &copied, &env.guest_path(project), Some(project))?;
        Guest::new(env).copy_ignore(&dir, &left_out)
    };
    if !run().unwrap_or(false) {
        ui::note(
            "Git in the safe copy may show files that were left out as deleted. Ask the agent not to commit that.",
        );
    }
}

/// Offer the commits made in a safe copy as a branch. True when it was added, which
/// leaves the files on this computer as they are.
fn take_commits(env: &Env, project: &crate::env::Project, review: Review) -> Result<bool> {
    use std::io::IsTerminal;
    let copied = env.copy_dir(project);
    if !copied.join(".git").is_dir() || !project.path.join(".git").is_dir() {
        return Ok(false);
    }
    let start = std::fs::read_to_string(start_path(env, project)).unwrap_or_default();
    if !crate::engine::commit_id(&start) {
        if matches!(review, Review::Apply { .. }) {
            ui::note(
                "commits in this copy cannot be offered as a branch, because Dungeon did not record where they start. New copies of a folder with commits do.",
            );
        }
        return Ok(false);
    }
    let branch = format!("dungeon/{}", project.name);
    let reference = format!("refs/heads/{branch}");
    let ask = !matches!(review, Review::Diff | Review::Apply { yes: true })
        && std::io::stdin().is_terminal();
    let guest = Guest::new(env);
    let find = || {
        if ask && guest.state()?.0 == State::Stopped {
            guest.up()?;
        }
        if guest.state()?.0 != State::Running {
            return Err(Error::new("the dungeon is not running"));
        }
        let dir = in_guest(env, &copied, &env.guest_path(project), Some(project))?;
        let known = host_commit(&project.path, &reference).unwrap_or_else(|| start.clone());
        guest
            .copy_commits(&dir, &start, &known)
            .map(|commits| (dir, commits))
    };
    let (dir, commits) = match find() {
        Ok(found) => found,
        Err(e) => {
            ui::note(&format!("did not look for commits in the copy: {e}."));
            return Ok(false);
        }
    };
    // Merged, and the branch deleted since.
    let contains = ["for-each-ref", "--count=1", "--contains", &commits.head];
    if commits.count == 0 || host_says(&project.path, &contains).is_some_and(|r| !r.is_empty()) {
        return Ok(false);
    }
    let shown = crate::paths::tilde(&project.path);
    let count = ui::count(commits.count, "commit");
    eprintln!("The safe copy {} has {count}:", project.name);
    for commit in &commits.newest {
        eprintln!("  {}", ui::clean(commit));
    }
    if commits.count > commits.newest.len() {
        eprintln!("  and {} older", commits.count - commits.newest.len());
    }
    if !ask {
        let apply = hint(&env.name, &format!("apply {}", project.name));
        ui::say(&format!(
            "To get them as branch {branch}, run {apply} in a terminal.\n"
        ));
        return Ok(false);
    }
    if !import::confirm(&format!(
        "Type y to add {count} to {shown} as branch {branch}. Your files stay as they are: "
    ))? {
        eprintln!();
        return Ok(false);
    }
    // One name, so that an interrupted one does not stay behind.
    let pack = env.dir.join("commits.pack");
    crate::paths::write_private(&pack, b"")?;
    let pack = tempfile::TempPath::try_from_path(pack)?;
    let file = std::fs::File::options()
        .read(true)
        .write(true)
        .open(&pack)?;
    guest.pack_commits(&dir, &start, &commits.head, file)?;
    // By its ID, so that only the commit shown above is taken.
    let fetched = host_git(&project.path)
        .args(["-c", "fetch.fsckObjects=true", "fetch", "--quiet"])
        .args([
            "--no-tags",
            "--no-write-fetch-head",
            "--no-recurse-submodules",
        ])
        .arg(&pack)
        .arg(format!("{}:{reference}", commits.head))
        .output()
        .map_err(|e| Error::new(format!("could not run Git on this computer: {e}")))?;
    if !fetched.status.success() {
        for line in String::from_utf8_lossy(&fetched.stderr).lines() {
            eprintln!("  {}", ui::clean(line));
        }
        return Err(Error::new(format!(
            "Git did not add the commits; nothing changed. If you are on branch {branch}, switch to another. If it has other commits, rename it. Then try again"
        )));
    }
    let range = format!("{start}..{reference}");
    let total = host_says(&project.path, &["rev-list", "--count", &range]);
    let total = total.and_then(|n| n.parse().ok()).unwrap_or(commits.count);
    ui::ok(&format!(
        "Branch {branch} in {shown} has {} from the safe copy.",
        ui::count(total, "commit")
    ));
    ui::say(&format!(
        "See what is in it with `git log -p ..{branch}`. Take it with `git merge {branch}`."
    ));
    if commits.uncommitted > 0 {
        ui::note(&format!(
            "{} in the copy also changed outside those commits. After the merge, {} offers the rest.",
            ui::count(commits.uncommitted, "file"),
            hint(&env.name, &format!("apply {}", project.name))
        ));
    }
    Ok(true)
}

/// Print what changed in each file. Agents wrote the copy, so control characters are
/// replaced, and Git runs outside any repository and without settings that could name
/// a program to run.
fn show_contents(source: &Path, copied: &Path, changes: &[copy::Change]) -> Result<()> {
    use std::io::BufRead;
    let nothing = || PathBuf::from("/dev/null");
    for change in changes {
        let (mut old, mut new) = (source.join(&change.rel), copied.join(&change.rel));
        let what = match change.kind {
            copy::Kind::Added => "added",
            copy::Kind::Modified => "modified",
            copy::Kind::Deleted => {
                new = nothing();
                "deleted"
            }
        };
        if !old.exists() {
            old = nothing();
        }
        let started = std::process::Command::new("git")
            .args(["diff", "--no-index", "--no-ext-diff", "--no-textconv"])
            .args(["--no-color", "--"])
            .args([&old, &new])
            .current_dir("/")
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .spawn();
        let Ok(mut git) = started else {
            ui::note("install Git on this computer to see what is in the files.");
            return Ok(());
        };
        println!("{}", ui::diff_heading(what, &change.rel));
        let mut lines = std::io::BufReader::new(git.stdout.take().expect("piped"));
        let (mut line, mut inside) = (Vec::new(), false);
        while lines.read_until(b'\n', &mut line)? > 0 {
            let text = String::from_utf8_lossy(&line);
            let text = text.trim_end_matches(['\r', '\n']);
            // Before the first change Git only repeats the two paths.
            inside |= text.starts_with("@@");
            if inside {
                println!("{}", ui::diff_line(text));
            } else if text.starts_with("Binary files ") {
                println!("not text");
            }
            line.clear();
        }
        git.wait()?;
        println!();
    }
    Ok(())
}
