//! `usage`: what dungeons use of this computer. docs/architecture.md describes the JSON.

use super::*;
use crate::usage::{Computer, Live, allocated_within, computer, group, live};
use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::OnceLock;
use std::time::{Duration, SystemTime};

/// How long measuring a folder, or asking Docker to, may take.
const MEASURE: Duration = Duration::from_secs(60);
/// Between the two looks that tell how busy a dungeon is.
const PAUSE: Duration = Duration::from_millis(500);

#[derive(Serialize)]
struct Usage {
    format: u8,
    /// When `cpu_seconds` was read, in seconds since 1970.
    time: f64,
    computer: Computer,
    dungeons: Vec<Used>,
}

/// What could not be found out is null; `error` says why the dungeon's state is.
#[derive(Default, Serialize)]
struct Used {
    name: String,
    state: Option<String>,
    #[serde(flatten)]
    live: Live,
    disk: Option<Disk>,
    error: Option<String>,
    #[serde(skip)]
    found: Option<Found>,
}

/// How to look at a dungeon again without asking its engine.
struct Found {
    env: Env,
    spec: String,
    group: Option<PathBuf>,
}

#[derive(Serialize)]
struct Disk {
    home: Option<u64>,
    copies: Option<u64>,
    image: Option<u64>,
}

pub(super) fn usage(only: Option<&str>, disk: bool, json: bool) -> Result<i32> {
    let names = match only {
        Some(name) => vec![name.to_string()],
        None => crate::env::list()?,
    };
    if !json && names.is_empty() {
        ui::say("There are no dungeons yet. Create one with `dungeon`.");
        return Ok(0);
    }
    let mut dungeons = each(&names, |name| Used::find(name));
    let mut time = look(&mut dungeons);
    let mut busy = vec![None; dungeons.len()];
    if !json && dungeons.iter().any(|d| d.live.cpu_seconds.is_some()) {
        let before: Vec<Live> = dungeons.iter().map(|d| d.live).collect();
        std::thread::sleep(PAUSE);
        let start = std::mem::replace(&mut time, look(&mut dungeons));
        for ((busy, before), now) in busy.iter_mut().zip(before).zip(&dungeons) {
            *busy = percent(before, now.live, time - start);
        }
    }
    if disk {
        if !json {
            eprintln!("{}", ui::dim("Measuring disk space ..."));
        }
        // Once for all: it measures every volume each time.
        let docker = OnceLock::new();
        let disks = each(&dungeons, |d| Some(d.found.as_ref()?.disk(&docker)));
        for (dungeon, disk) in dungeons.iter_mut().zip(disks) {
            dungeon.disk = disk;
        }
    }
    if json {
        let usage = Usage {
            format: 1,
            time,
            computer: computer(),
            dungeons,
        };
        println!("{}", serde_json::to_string(&usage)?);
    } else {
        print(&dungeons, &busy, disk);
    }
    Ok(0)
}

/// Read the live numbers of every running dungeon at once, and return the time.
fn look(dungeons: &mut [Used]) -> f64 {
    let time = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    for dungeon in dungeons {
        let group = dungeon.found.as_ref().and_then(|f| f.group.as_deref());
        dungeon.live = group.map(live).unwrap_or_default();
    }
    time.unwrap_or_default().as_secs_f64()
}

/// Of one processor.
fn percent(before: Live, now: Live, seconds: f64) -> Option<f64> {
    let used = now.cpu_seconds? - before.cpu_seconds?;
    // Less than before: it was restarted meanwhile. The clock may have been set, too.
    (used >= 0.0 && seconds > 0.0).then(|| 100.0 * used / seconds)
}

impl Used {
    fn find(name: &str) -> Self {
        let mut used = Self {
            name: name.into(),
            ..Self::default()
        };
        used.error = used.fill().err().map(|e| e.to_string());
        used
    }

    fn fill(&mut self) -> Result<()> {
        let env = Env::load(&self.name)?;
        let guest = Guest::new(&env);
        let (state, spec) = guest.state()?;
        self.state = Some(state.describe().into());
        let process = (state == State::Running).then(|| guest.process()).flatten();
        let group = process.and_then(|(pid, id)| group(pid, &id));
        self.found = Some(Found { env, spec, group });
        Ok(())
    }

    fn cells(&self, busy: Option<f64>, disk: bool) -> Vec<String> {
        let size = |bytes: Option<u64>| bytes.map_or("-".into(), ui::amount);
        let mut cells = vec![
            busy.map_or("-".into(), |percent| format!("{percent:.0}%")),
            size(self.live.memory),
            self.live.processes.map_or("-".into(), |n| n.to_string()),
        ];
        if disk {
            let disk = self.disk.as_ref();
            cells.push(size(disk.and_then(|d| d.home)));
            cells.push(size(disk.and_then(|d| d.copies)));
            cells.push(size(disk.and_then(|d| d.image)));
        }
        cells
    }
}

impl Found {
    fn disk(&self, docker: &OnceLock<BTreeMap<String, u64>>) -> Disk {
        let guest = Guest::new(&self.env);
        let copies = self.env.config.projects.iter();
        let copies = copies
            .filter(|p| p.mode == Mode::Copy)
            .map(|p| self.env.copy_dir(p))
            .filter(|dir| dir.exists())
            .collect();
        std::thread::scope(|s| {
            let image = s.spawn(|| guest.image_size(&self.spec));
            let copies = s.spawn(|| allocated_within(MEASURE, copies));
            Disk {
                home: home_size(&guest, docker),
                copies: finished(copies),
                image: finished(image),
            }
        })
    }
}

/// A dungeon that was never started has no home yet.
fn home_size(guest: &Guest<'_>, docker: &OnceLock<BTreeMap<String, u64>>) -> Option<u64> {
    if !guest.volume_present().ok()? {
        return Some(0);
    }
    let path = guest.volume_path()?;
    if guest.engine == Engine::Docker && std::fs::read_dir(&path).is_err() {
        let sizes = docker.get_or_init(|| crate::engine::docker_volumes(MEASURE.as_secs()));
        return sizes.get(&guest.volume()).copied();
    }
    allocated_within(MEASURE, vec![path])
}

/// One line for each dungeon, with its numbers below each other.
fn print(dungeons: &[Used], busy: &[Option<f64>], disk: bool) {
    let mut titles = vec!["Processor", "Memory", "Processes"];
    if disk {
        titles.extend(["Home", "Safe copies", "System image"]);
    }
    let width = |texts: &mut dyn Iterator<Item = &str>| texts.map(str::len).max().unwrap_or(0);
    let names = width(&mut dungeons.iter().map(|d| d.name.as_str()));
    let states = width(&mut dungeons.iter().filter_map(|d| d.state.as_deref()));
    if states > 0 {
        let titles = titles.join("  ");
        let titles = format!("{:names$}  {:states$}  {titles}", "", "");
        println!("{}", ui::columns(&titles));
    }
    for (dungeon, busy) in dungeons.iter().zip(busy) {
        let name = ui::name(&format!("{:names$}", dungeon.name));
        let Some(state) = &dungeon.state else {
            let error = dungeon.error.as_deref().unwrap_or_default();
            println!("{name}  not usable: {}", ui::clean_text(error));
            continue;
        };
        let space = " ".repeat(states - state.len());
        let cells = dungeon.cells(*busy, disk);
        let cells = cells.iter().zip(&titles);
        let cells: Vec<String> = cells
            .map(|(cell, title)| format!("{cell:>0$}", title.len()))
            .collect();
        println!("{name}  {}{space}  {}", ui::state(state), cells.join("  "));
    }
    let known = |d: &Used| d.live.cpu_seconds.is_some() && d.live.memory.is_some();
    if (dungeons.iter()).any(|d| d.state.as_deref() == Some("running") && !known(d)) {
        ui::note(
            "some numbers of running dungeons cannot be read here. That needs a Linux with cgroup v2.",
        );
    }
    let images = dungeons.iter().filter_map(|d| d.disk.as_ref()?.image);
    if images.count() > 1 {
        ui::note("dungeons with the same system image share it, so it takes up its space once.");
    }
}
