//! Finds newer releases on GitHub and swaps the running game for them.
//!
//! Downloads go through `curl`, `tar` and `sha256sum`, the same tools as `install.sh`.
//! If any is missing the game simply never offers an update, or says why it failed.

use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, Receiver};

const REPO: &str = "https://github.com/Maxogravo/crux-buddies";

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Version([u32; 3]);

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let [a, b, c] = self.0;
        write!(f, "{a}.{b}.{c}")
    }
}

impl Version {
    /// Reads "1.0.2". Anything else, such as "1.1.0-beta", is not a version we'd offer.
    fn parse(s: &str) -> Option<Self> {
        let parts: Vec<u32> = s.split('.').map(|p| p.parse().ok()).collect::<Option<_>>()?;
        Some(Version(parts.try_into().ok()?))
    }

    pub fn current() -> Self {
        Self::parse(env!("CARGO_PKG_VERSION")).expect("Cargo.toml has a plain version")
    }
}

/// The version a release page's address is for.
fn version_in(url: &str) -> Option<Version> {
    Version::parse(url.trim().strip_prefix(REPO)?.strip_prefix("/releases/tag/v")?)
}

/// Looks for a newer release in the background. Sends nothing if there is none, or no internet.
pub fn check() -> Receiver<Version> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        // GitHub redirects "latest" to the newest release's own page.
        let out = Command::new("curl")
            .args(["-fsSIL", "--proto", "=https", "--max-time", "15", "-o", "/dev/null", "-w", "%{url_effective}"])
            .arg(format!("{REPO}/releases/latest"))
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output();
        let latest = out.ok().filter(|o| o.status.success()).and_then(|o| version_in(&String::from_utf8_lossy(&o.stdout)));
        if let Some(v) = latest.filter(|v| *v > Version::current()) {
            let _ = tx.send(v);
        }
    });
    rx
}

/// Downloads and installs a release in the background. Sends the path to restart, or what went wrong.
pub fn install(version: Version) -> Receiver<Result<PathBuf, String>> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let done = std::env::current_exe()
            .map_err(|_| "CAN'T FIND THE GAME'S OWN FILE".to_string())
            .and_then(|exe| replace(&exe, version).map(|()| exe));
        let _ = tx.send(done);
    });
    rx
}

fn replace(exe: &Path, version: Version) -> Result<(), String> {
    // Work beside the game, so the last step is a rename that can't stop halfway.
    let dir = exe.with_file_name(".crux-buddies-update");
    let _ = std::fs::remove_dir_all(&dir); // left by an update that was interrupted
    std::fs::create_dir(&dir).map_err(|_| "NO PERMISSION TO CHANGE THE GAME'S FOLDER")?;
    let done = fetch(&dir, version).and_then(|new| std::fs::rename(new, exe).map_err(|_| "COULD NOT REPLACE THE GAME".into()));
    let _ = std::fs::remove_dir_all(&dir);
    done
}

/// Downloads a release into `dir` and checks it. Returns the new game.
fn fetch(dir: &Path, version: Version) -> Result<PathBuf, String> {
    let file = format!("crux-buddies-{}-linux.tar.gz", std::env::consts::ARCH);
    let sum = format!("{file}.sha256");
    for name in [&file, &sum] {
        let url = format!("{REPO}/releases/download/v{version}/{name}");
        let limits = ["--connect-timeout", "15", "--speed-limit", "500", "--speed-time", "20"];
        run(
            Command::new("curl").args(["-fsSL", "--proto", "=https"]).args(limits).args(["-o", name, &url]).current_dir(dir),
            "DOWNLOAD FAILED. CHECK YOUR INTERNET",
        )?;
    }
    run(Command::new("sha256sum").args(["-c", &sum]).current_dir(dir), "THE DOWNLOAD WAS DAMAGED")?;
    run(Command::new("tar").args(["-xzf", &file]).current_dir(dir), "COULD NOT UNPACK THE DOWNLOAD")?;
    let new = dir.join("crux-buddies").join("crux-buddies");
    // Better to find out now than after the old one is gone.
    run(Command::new(&new).arg("--help"), "THE NEW VERSION DOESN'T RUN ON THIS COMPUTER")?;
    Ok(new)
}

fn run(cmd: &mut Command, problem: &str) -> Result<(), String> {
    let status = cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    if status.is_ok_and(|s| s.success()) { Ok(()) } else { Err(problem.into()) }
}

/// Becomes the game at `exe`, with the same arguments. Only returns if that fails.
pub fn restart(exe: &Path) -> std::io::Error {
    Command::new(exe).args(std::env::args_os().skip(1)).exec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_as_numbers() {
        let v = |s| Version::parse(s).unwrap();
        assert!(v("1.0.10") > v("1.0.9") && v("1.1.0") > v("1.0.10") && v("2.0.0") > v("1.9.9"));
        assert_eq!(v("1.0.2").to_string(), "1.0.2");
        for bad in ["", "1.0", "1.0.0.0", "1.1.0-beta", "a.b.c"] {
            assert_eq!(Version::parse(bad), None);
        }
        Version::current();
    }

    #[test]
    fn release_pages_name_their_version() {
        let page = |end: &str| version_in(&format!("{REPO}{end}"));
        assert_eq!(page("/releases/tag/v1.2.3"), Some(Version([1, 2, 3])));
        assert_eq!(page("/releases"), None); // no releases yet
        assert_eq!(version_in("https://example.com/releases/tag/v9.9.9"), None);
    }
}
