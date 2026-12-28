//! The host OpenCode terminal client attached over SSH.

use super::*;

#[cfg(unix)]
pub(super) const SERVE: &str = r#"umask 077
pid="$HOME/.dungeon/opencode-serve.pid"
echo $$ > "$pid"
exec opencode serve --hostname 127.0.0.1 --port "$1""#;
#[cfg(unix)]
pub(super) const STOP_SERVE: &str = r#"pid="$HOME/.dungeon/opencode-serve.pid"
[ -s "$pid" ] || exit 0
kill "$(cat "$pid")" 2>/dev/null || true
rm -f "$pid""#;

#[cfg(unix)]
pub(super) fn client_path() -> Result<PathBuf> {
    Ok(crate::env::root()?.join("client/bin/opencode"))
}

#[cfg(unix)]
pub(super) fn client_version(path: &Path) -> Option<String> {
    let out = std::process::Command::new(path)
        .arg("--version")
        .output()
        .ok()?;
    let version = version_number(std::str::from_utf8(&out.stdout).ok()?);
    (out.status.success() && !version.is_empty()).then(|| version.to_owned())
}

#[cfg(unix)]
pub(super) fn attach_client(guest_version: &str) -> Result<(PathBuf, String)> {
    let client = client_path()?;
    if let Some(version) = client_version(&client)
        && version == guest_version
    {
        return Ok((client, version));
    }
    if !on_path("npm") {
        let path = PathBuf::from("opencode");
        let version = client_version(&path).ok_or_else(|| {
            Error::new("attach needs npm, or OpenCode installed on this computer")
        })?;
        return Ok((path, version));
    }
    // Neither the package spec nor npm's working directory comes from the guest or project.
    let prefix = crate::env::root()?.join("client");
    crate::env::private_dir(&prefix)?;
    let package = format!("{}@latest", Harness::Opencode.package());
    ui::section("Launch");
    ui::note(&format!(
        "The dungeon runs OpenCode {guest_version}. Installing a matching client for Dungeon's own use; your OpenCode is not changed."
    ));
    let status = ui::run(
        std::process::Command::new("npm")
            .current_dir(&prefix)
            .args(["install", "--global", "--prefix"])
            .arg(&prefix)
            .args(["--no-fund", "--no-audit", &package]),
        ui::Task {
            running: "Installing a matching OpenCode client",
            done: "Installed a matching OpenCode client",
            failed: "Could not install a matching OpenCode client",
            output: "Install output:",
            build_steps: false,
        },
    )?;
    if !status.success() {
        return Err(Error::new(
            "could not install the OpenCode client; use `dungeon run opencode` instead",
        ));
    }
    let version = client_version(&client)
        .ok_or_else(|| Error::new("installed OpenCode client failed its version check"))?;
    Ok((client, version))
}

#[cfg(unix)]
pub(super) fn attach(guest: &Guest<'_>, port: u16, workdir: &str) -> Result<i32> {
    use std::io::Read;
    let env = guest.env;
    guest.up()?;
    let (_, guest_version) =
        guest.script("opencode --version 2>/dev/null | head -n 1", &[], None, 60)?;
    let guest_version = guest_version.trim();
    if guest_version.is_empty() {
        return Err(Error::new(format!(
            "OpenCode is not installed in the dungeon: run {} (or open it with {})",
            hint(&env.name, "update agent opencode"),
            hint(&env.name, "--agent opencode")
        )));
    }
    let (client, host_version) = attach_client(version_number(guest_version))?;
    if version_number(guest_version) != host_version {
        ui::warn(&format!(
            "OpenCode here ({host_version}) and in the dungeon ({guest_version}) differ; update one if attachment fails"
        ));
    }
    let mut random = [0u8; 24];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut random)?;
    let password = data_encoding::HEXLOWER.encode(&random);
    let port_text = port.to_string();
    let _ = guest.script(STOP_SERVE, &[], None, 30);
    guest.spawn_detached(
        SERVE,
        &[&port_text],
        &[("OPENCODE_SERVER_PASSWORD", &password)],
        workdir,
    )?;
    let local = std::net::TcpListener::bind(("127.0.0.1", 0))?
        .local_addr()?
        .port();
    let mut tunnel = ssh::command(env);
    tunnel
        .args([
            "-N",
            "-o",
            "ExitOnForwardFailure=yes",
            "-o",
            "BatchMode=yes",
            "-L",
        ])
        .arg(format!("127.0.0.1:{local}:127.0.0.1:{port}"))
        .arg(ssh::alias(env))
        .stderr(std::process::Stdio::null());
    std::os::unix::process::CommandExt::process_group(&mut tunnel, 0);
    let mut tunnel = tunnel.spawn()?;
    let url = format!("http://127.0.0.1:{local}");
    let result = (|| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while !server_ready(local, &password) {
            if tunnel.try_wait()?.is_some() {
                return Err(Error::new(format!(
                    "SSH tunnel exited; check {}",
                    hint(&env.name, "status")
                )));
            }
            if std::time::Instant::now() >= deadline {
                return Err(Error::new(
                    "the OpenCode server in the dungeon did not become ready",
                ));
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
        ui::ok(&format!("Attached to OpenCode in the dungeon at {url}"));
        eprintln!(
            "  {}",
            ui::dim("It needs a password and is closed to other computers.")
        );
        ignore_interrupts();
        let status = std::process::Command::new(&client)
            .args(["--server", &url])
            .env("OPENCODE_PASSWORD", &password)
            .status()?;
        Ok(crate::engine::exit_code(status))
    })();
    let _ = tunnel.kill();
    let _ = tunnel.wait();
    if guest.script(STOP_SERVE, &[], None, 30).is_err() {
        ui::warn(&format!(
            "could not confirm that the OpenCode server stopped; {} stops everything",
            hint(&env.name, "down")
        ));
    }
    result
}

/// `opencode v2.6.3` and `2.6.3` both compare as `2.6.3`.
#[cfg(unix)]
pub(super) fn version_number(text: &str) -> &str {
    text.split_whitespace()
        .last()
        .unwrap_or_default()
        .trim_start_matches('v')
}

#[cfg(not(unix))]
pub(super) fn attach(_: &Guest<'_>, _: u16, _: &str) -> Result<i32> {
    Err(Error::new("attach works on Linux only"))
}

/// True once the authenticated OpenCode API answers through the tunnel.
#[cfg(unix)]
pub(super) fn server_ready(port: u16, password: &str) -> bool {
    use std::io::{Read, Write};
    let Ok(mut stream) = std::net::TcpStream::connect(("127.0.0.1", port)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(2)));
    let auth = data_encoding::BASE64.encode(format!("opencode:{password}").as_bytes());
    let request = format!(
        "GET /api/info HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Basic {auth}\r\nConnection: close\r\n\r\n"
    );
    let mut head = [0u8; 12];
    stream.write_all(request.as_bytes()).is_ok()
        && stream.read_exact(&mut head).is_ok()
        && head.starts_with(b"HTTP/1.1 200")
}

/// Let the foreground client receive Ctrl-C while Dungeon survives to clean up.
#[cfg(unix)]
pub(super) fn ignore_interrupts() {
    extern "C" fn noop(_: libc::c_int) {}
    // SAFETY: installs an async-signal-safe empty handler; children reset it on exec.
    unsafe {
        libc::signal(libc::SIGINT, noop as *const () as libc::sighandler_t);
    }
}
