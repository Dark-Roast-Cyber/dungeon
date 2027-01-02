//! What a container uses of this computer, read from the kernel and the disk here. What the
//! container or its engine say about it is not needed, so a guest cannot make it up.

use serde::Serialize;
use std::collections::HashSet;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

const CGROUPS: &str = "/sys/fs/cgroup";

/// What could not be read is null, as on a system without cgroup v2.
#[derive(Debug, Default, Clone, Copy, PartialEq, Serialize)]
pub(crate) struct Live {
    /// Processor time since the container started.
    pub(crate) cpu_seconds: Option<f64>,
    pub(crate) memory: Option<u64>,
    pub(crate) processes: Option<u64>,
}

#[derive(Serialize)]
pub(crate) struct Computer {
    processors: Option<usize>,
    memory: Option<u64>,
}

pub(crate) fn computer() -> Computer {
    let meminfo = fs::read_to_string("/proc/meminfo").unwrap_or_default();
    Computer {
        processors: std::thread::available_parallelism().ok().map(Into::into),
        memory: field(&meminfo, "MemTotal:").map(|kib| kib * 1024),
    }
}

/// Where the kernel counts for container `id`, whose first process is `pid`.
pub(crate) fn group(pid: u32, id: &str) -> Option<PathBuf> {
    let text = fs::read_to_string(format!("/proc/{pid}/cgroup")).ok()?;
    Some(Path::new(CGROUPS).join(container_group(&text, id)?))
}

/// The container's own cgroup in `/proc/PID/cgroup`, relative to the top. Below it the
/// engine or the guest may have put the process in another, which counts only a part.
fn container_group(text: &str, id: &str) -> Option<String> {
    if id.len() != 64 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let path = text.lines().find_map(|line| line.strip_prefix("0::/"))?;
    let mut parts = vec![];
    for part in path.split('/') {
        if matches!(part, "" | "." | "..") {
            return None;
        }
        parts.push(part);
        let name = part.strip_suffix(".scope").unwrap_or(part);
        let name = ["libpod-", "docker-"]
            .iter()
            .find_map(|engine| name.strip_prefix(engine))
            .unwrap_or(name);
        if name == id {
            return Some(parts.join("/"));
        }
    }
    None
}

pub(crate) fn live(group: &Path) -> Live {
    let read = |file: &str| fs::read_to_string(group.join(file)).ok();
    let number = |file: &str| read(file)?.trim().parse::<u64>().ok();
    let cpu = read("cpu.stat").and_then(|text| field(&text, "usage_usec"));
    // Files read once and not needed since do not count, as in `docker stats`.
    let unused = read("memory.stat").and_then(|text| field(&text, "inactive_file"));
    Live {
        cpu_seconds: cpu.map(|micros| micros as f64 / 1e6),
        memory: number("memory.current").map(|all| all.saturating_sub(unused.unwrap_or(0))),
        processes: number("pids.current"),
    }
}

/// The number after `name` in lines such as `usage_usec 1200`.
fn field(text: &str, name: &str) -> Option<u64> {
    text.lines().find_map(|line| {
        let mut words = line.split_whitespace();
        (words.next() == Some(name)).then(|| words.next()?.parse().ok())?
    })
}

/// `allocated`, or `None` if it takes longer than `limit`. The program does not wait for
/// the rest when it ends: a guest decides how many files there are.
pub(crate) fn allocated_within(limit: Duration, roots: Vec<PathBuf>) -> Option<u64> {
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || sender.send(allocated(&roots)));
    receiver.recv_timeout(limit).ok().flatten()
}

/// The bytes that `roots` take up, counted like `du -x`, or `None` if one cannot be opened.
/// Files that vanish or cannot be read are left out. A guest could swap a folder for a link
/// meanwhile; that only makes the number wrong, as it can by writing files.
fn allocated(roots: &[PathBuf]) -> Option<u64> {
    let mut blocks = 0;
    let mut linked = HashSet::new();
    for root in roots {
        let top = fs::symlink_metadata(root).ok()?;
        fs::read_dir(root).ok()?;
        blocks += top.blocks();
        let mut folders = vec![root.clone()];
        while let Some(folder) = folders.pop() {
            let Ok(entries) = fs::read_dir(folder) else {
                continue;
            };
            for entry in entries.map_while(Result::ok) {
                // Does not follow a link.
                let Ok(found) = entry.metadata() else {
                    continue;
                };
                if found.dev() != top.dev() {
                    continue;
                }
                if found.is_dir() {
                    folders.push(entry.path());
                } else if found.nlink() > 1 && !linked.insert((found.dev(), found.ino())) {
                    continue;
                }
                blocks += found.blocks();
            }
        }
    }
    Some(blocks * 512)
}

/// A size as Docker writes it, such as `3.457MB`.
pub(crate) fn docker_size(text: &str) -> Option<u64> {
    let unit = text.find(|c: char| c.is_ascii_alphabetic())?;
    let (number, unit) = text.split_at(unit);
    let power = ["B", "kB", "MB", "GB", "TB", "PB"]
        .iter()
        .position(|known| *known == unit)?;
    let number: f64 = number.trim().parse().ok()?;
    (number >= 0.0).then(|| (number * 1000f64.powi(power as i32)).round() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    #[test]
    fn a_container_is_counted_in_its_own_cgroup() {
        let user = "user.slice/user-1000.slice/user@1000.service/user.slice";
        for (path, own) in [
            // Podman with systemd; crun puts the process one further down.
            (
                format!("{user}/libpod-{ID}.scope/container"),
                format!("{user}/libpod-{ID}.scope"),
            ),
            (
                format!("{user}/libpod-{ID}.scope"),
                format!("{user}/libpod-{ID}.scope"),
            ),
            // Podman without.
            (
                format!("libpod_parent/libpod-{ID}"),
                format!("libpod_parent/libpod-{ID}"),
            ),
            // Docker with systemd, and without.
            (
                format!("system.slice/docker-{ID}.scope"),
                format!("system.slice/docker-{ID}.scope"),
            ),
            (format!("docker/{ID}"), format!("docker/{ID}")),
            // A guest may name its own, and only those below.
            (format!("docker/{ID}/../x/{ID}/a b"), format!("docker/{ID}")),
        ] {
            assert_eq!(container_group(&format!("0::/{path}\n"), ID), Some(own));
        }
    }

    #[test]
    fn other_cgroups_are_not_taken_for_the_container() {
        let other = ID.replace('0', "f");
        for text in [
            String::new(),
            "0::/\n".into(),
            // cgroup v1.
            format!("9:name=systemd:/docker/{ID}\n4:memory:/docker/{ID}\n"),
            format!("0::/docker/{other}\n"),
            format!("0::/user.slice/libpod-conmon-{ID}.scope\n"),
            format!("0::/user.slice/x{ID}\n"),
            format!("0::/../../docker/{ID}\n"),
            format!("0:://docker/{ID}\n"),
            format!("0::docker/{ID}\n"),
        ] {
            assert_eq!(container_group(&text, ID), None, "{text}");
        }
        for id in ["", "docker", &ID[..12], &"/".repeat(64)] {
            assert_eq!(container_group(&format!("0::/docker/{id}\n"), id), None);
        }
    }

    #[test]
    fn live_numbers_are_read_one_by_one() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(live(dir.path()), Live::default());
        let write = |file: &str, text: &str| fs::write(dir.path().join(file), text).unwrap();
        write(
            "cpu.stat",
            "usage_usec 1250000\nuser_usec 1000000\nsystem_usec 250000\n",
        );
        write("memory.current", "5000\n");
        let cpu_seconds = Some(1.25);
        let mut seen = Live {
            cpu_seconds,
            memory: Some(5000),
            processes: None,
        };
        assert_eq!(live(dir.path()), seen);
        write(
            "memory.stat",
            "anon 1\ninactive_file 2000\nactive_file 30\n",
        );
        write("pids.current", "7\n");
        seen.memory = Some(3000);
        seen.processes = Some(7);
        assert_eq!(live(dir.path()), seen);
        // Read a moment later, it can be more than all memory was.
        write("memory.stat", "inactive_file 9000\n");
        write("cpu.stat", "usage_usec max\n");
        seen.memory = Some(0);
        seen.cpu_seconds = None;
        assert_eq!(live(dir.path()), seen);
    }

    #[test]
    fn files_are_counted_as_they_take_up_space() {
        let dir = tempfile::tempdir().unwrap();
        let (home, other) = (dir.path().join("home"), dir.path().join("other"));
        fs::create_dir_all(home.join("a/b")).unwrap();
        fs::create_dir(&other).unwrap();
        fs::write(home.join("a/b/file"), vec![1; 100_000]).unwrap();
        fs::write(other.join("big"), vec![1; 5_000_000]).unwrap();
        let empty = allocated(&[home.join("a")]).unwrap();
        fs::hard_link(home.join("a/b/file"), home.join("a/again")).unwrap();
        std::os::unix::fs::symlink(&other, home.join("a/link")).unwrap();
        // Long, but nearly nothing on the disk.
        let sparse = fs::File::create(home.join("a/sparse")).unwrap();
        sparse.set_len(1 << 40).unwrap();
        let roots = vec![home.join("a")];
        let seen = allocated_within(Duration::from_secs(20), roots.clone()).unwrap();
        assert!((100_000..200_000).contains(&seen), "{seen}");
        assert!(seen - empty < 20_000, "{seen} {empty}");
        assert_eq!(allocated(&[]), Some(0));
        assert_eq!(allocated(&[home, dir.path().join("gone")]), None);
        assert_eq!(allocated_within(Duration::ZERO, roots), None);
    }

    #[test]
    fn sizes_of_docker_are_understood() {
        for (text, bytes) in [
            ("0B", 0),
            ("8.19kB", 8190),
            ("3.457MB", 3_457_000),
            ("1.2GB", 1_200_000_000),
        ] {
            assert_eq!(docker_size(text), Some(bytes));
        }
        for text in ["", "N/A", "12", "-1B", "1.2 apples", "NaNB"] {
            assert_eq!(docker_size(text), None, "{text}");
        }
    }
}
