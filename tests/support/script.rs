//! Fake programs for tests, shared by the unit and the command tests.

use std::path::Path;
use std::process::Command;

/// Write an executable that can run at once. Another process creates the file: written
/// here, it stays open in whatever another test thread is just starting, and Linux
/// refuses to run a file that is open for writing ("Text file busy").
pub fn write_script(path: &Path, text: &str) {
    use std::os::unix::fs::PermissionsExt;
    let source = path.with_extension("source");
    std::fs::write(&source, text).unwrap();
    std::fs::set_permissions(&source, std::fs::Permissions::from_mode(0o755)).unwrap();
    // Replaced, not rewritten, in case the old one is running.
    let _ = std::fs::remove_file(path);
    let copied = Command::new("/bin/cp").arg(&source).arg(path).status();
    assert!(copied.unwrap().success());
    std::fs::remove_file(source).unwrap();
}
