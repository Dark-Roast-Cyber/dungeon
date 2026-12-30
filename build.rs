//! Records the commit a source checkout was built from, for `dungeon --version`.

use std::path::Path;
use std::process::Command;

fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).output().ok()?;
    let text = String::from_utf8(out.stdout).ok()?;
    out.status.success().then(|| text.trim().to_string())
}

fn main() {
    let version = env!("CARGO_PKG_VERSION");
    // An archive unpacked inside another repository must not take its commit.
    let own = git(&["rev-parse", "--show-toplevel"])
        .is_some_and(|top| Path::new(&top) == Path::new(env!("CARGO_MANIFEST_DIR")));
    let commit = own
        .then(|| git(&["rev-parse", "--short=8", "HEAD"]))
        .flatten();
    let text = match commit {
        Some(commit) => {
            let changed = git(&["status", "--porcelain", "--untracked-files=no"])
                .is_some_and(|files| !files.is_empty());
            format!(
                "{version} ({commit}{})",
                if changed { ", modified" } else { "" }
            )
        }
        None => version.to_string(),
    };
    println!("cargo::rustc-env=DUNGEON_VERSION={text}");
    for path in ["src", "image", "Cargo.toml", "Cargo.lock", "build.rs"] {
        println!("cargo::rerun-if-changed={path}");
    }
    if own {
        for name in ["HEAD", "logs/HEAD"] {
            if let Some(path) = git(&["rev-parse", "--git-path", name])
                && Path::new(&path).exists()
            {
                println!("cargo::rerun-if-changed={path}");
            }
        }
    }
}
