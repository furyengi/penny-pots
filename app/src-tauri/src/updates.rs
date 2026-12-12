//! Screen updates over the internet, so changes reach the app without a new
//! APK.
//!
//! The screens (index.html, app.js, style.css) are published as one JSON file,
//! `ui.json`, on the repo's `ui-updates` branch by the "Screens update" GitHub
//! workflow. The app downloads it, keeps it next to its data, and boot.js loads
//! it instead of the built-in screens. Only the screens update this way: a
//! change to the Rust logic still needs a new APK.
//!
//! Safety nets:
//! - An update must be newer than the screens built into the app, and must not
//!   need commands this app doesn't have (`api` above `API_VERSION`).
//! - The first time an update runs it is "on trial". If the screens don't start
//!   (boot.js reports it, or the app is closed before they report in), the next
//!   launch drops that update and goes back to the built-in screens.

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use pennypots_core::API_VERSION;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// Where the published screens live. The repo has to stay public for this
/// address to work without a sign-in.
pub const UPDATE_URL: &str =
    "https://raw.githubusercontent.com/furyengi/penny-pots/ui-updates/ui.json";
const MAX_BYTES: u64 = 3_000_000;
const FILES: [&str; 3] = ["index.html", "app.js", "style.css"];
const BUNDLE_FILE: &str = "ui-update.json";
const STATUS_FILE: &str = "ui-status.json";

/// When the built-in screens were last changed (unix seconds), set at build
/// time; 0 in local builds.
pub fn builtin_version() -> u64 {
    option_env!("PENNY_UI_VERSION")
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(0)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Bundle {
    pub version: u64,
    pub api: u32,
    pub files: BTreeMap<String, String>,
}

impl Bundle {
    fn check(&self) -> Result<(), String> {
        for f in FILES {
            match self.files.get(f) {
                Some(text) if !text.trim().is_empty() => {}
                _ => return Err(format!("The update is missing {f}")),
            }
        }
        if self.files.len() != FILES.len() {
            return Err("The update has unexpected files".into());
        }
        Ok(())
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Status {
    /// Version handed to the screens and not yet confirmed working.
    trial: Option<u64>,
    /// Versions that failed to start; never used again.
    bad: Vec<u64>,
}

pub struct Updates {
    dir: PathBuf,
    lock: Mutex<()>,
}

impl Updates {
    pub fn new(dir: &Path) -> Self {
        Updates {
            dir: dir.to_path_buf(),
            lock: Mutex::new(()),
        }
    }

    fn read_status(&self) -> Status {
        fs::read_to_string(self.dir.join(STATUS_FILE))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    fn write_status(&self, s: &Status) {
        let _ = write_atomic(
            &self.dir.join(STATUS_FILE),
            &serde_json::to_vec(s).unwrap_or_default(),
        );
    }

    fn saved(&self) -> Option<Bundle> {
        let text = fs::read_to_string(self.dir.join(BUNDLE_FILE)).ok()?;
        let b: Bundle = serde_json::from_str(&text).ok()?;
        b.check().ok()?;
        Some(b)
    }

    fn drop_saved(&self) {
        let _ = fs::remove_file(self.dir.join(BUNDLE_FILE));
    }

    /// Whether a downloaded update can be used by this app.
    fn usable(&self, b: &Bundle, status: &Status) -> bool {
        b.version > builtin_version() && b.api <= API_VERSION && !status.bad.contains(&b.version)
    }

    /// The screens to run, if a usable update is saved. Called by boot.js at
    /// every start.
    pub fn bundle(&self) -> Value {
        let _g = self.lock.lock();
        let mut status = self.read_status();
        let Some(b) = self.saved() else {
            return json!({ "builtin": builtin_version(), "update": null });
        };
        // Last launch handed out this update and it never reported in.
        if status.trial == Some(b.version) {
            status.bad.push(b.version);
            status.trial = None;
            self.write_status(&status);
            self.drop_saved();
            return json!({ "builtin": builtin_version(), "update": null, "rolled_back": b.version });
        }
        if !self.usable(&b, &status) {
            self.drop_saved();
            return json!({ "builtin": builtin_version(), "update": null });
        }
        let confirmed = self.confirmed(&b);
        if !confirmed {
            status.trial = Some(b.version);
            self.write_status(&status);
        }
        json!({ "builtin": builtin_version(), "update": b, "trial": !confirmed })
    }

    fn confirmed(&self, b: &Bundle) -> bool {
        fs::read_to_string(self.dir.join("ui-ok"))
            .ok()
            .and_then(|t| t.trim().parse::<u64>().ok())
            == Some(b.version)
    }

    /// The screens of `version` started fine.
    pub fn good(&self, version: u64) {
        let _g = self.lock.lock();
        let mut status = self.read_status();
        if status.trial == Some(version) {
            status.trial = None;
            self.write_status(&status);
        }
        let _ = write_atomic(&self.dir.join("ui-ok"), version.to_string().as_bytes());
    }

    /// The screens of `version` failed to start: never use them again.
    pub fn bad(&self, version: u64) {
        let _g = self.lock.lock();
        let mut status = self.read_status();
        if !status.bad.contains(&version) {
            status.bad.push(version);
        }
        status.trial = None;
        self.write_status(&status);
        if self.saved().map(|b| b.version) == Some(version) {
            self.drop_saved();
        }
    }

    /// Download the published screens and keep them if they are newer than
    /// what the app has. Blocking: run off the main thread.
    pub fn check(&self) -> Result<Value, String> {
        let fetched = download()?;
        fetched.check()?;
        let _g = self.lock.lock();
        let status = self.read_status();
        let current = self
            .saved()
            .filter(|b| self.usable(b, &status))
            .map(|b| b.version)
            .unwrap_or(builtin_version());
        if fetched.api > API_VERSION && fetched.version > current {
            return Ok(json!({ "updated": false, "needs_new_app": true, "version": current }));
        }
        if fetched.version <= current || !self.usable(&fetched, &status) {
            return Ok(json!({ "updated": false, "version": current }));
        }
        let bytes = serde_json::to_vec(&fetched).map_err(|e| e.to_string())?;
        write_atomic(&self.dir.join(BUNDLE_FILE), &bytes)
            .map_err(|e| format!("Couldn't save the update: {e}"))?;
        Ok(json!({ "updated": true, "version": fetched.version }))
    }
}

fn download() -> Result<Bundle, String> {
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(20))
        .user_agent("penny-pots-app")
        .build();
    // Debug builds can point at a local test server.
    #[cfg(debug_assertions)]
    let url = std::env::var("PENNY_UPDATE_URL").unwrap_or_else(|_| UPDATE_URL.to_string());
    #[cfg(not(debug_assertions))]
    let url = UPDATE_URL.to_string();
    let resp = agent.get(&url).call().map_err(|e| match e {
        ureq::Error::Status(404, _) => "No screen updates have been published yet".to_string(),
        ureq::Error::Status(code, _) => format!("The update server answered {code}"),
        ureq::Error::Transport(_) => {
            "Couldn't reach the update server. Check your internet".to_string()
        }
    })?;
    let mut text = String::new();
    resp.into_reader()
        .take(MAX_BYTES)
        .read_to_string(&mut text)
        .map_err(|e| format!("The download broke off: {e}"))?;
    serde_json::from_str(&text).map_err(|_| "The update file isn't valid".to_string())
}

fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, bytes)?;
    fs::rename(tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bundle(version: u64, api: u32) -> Bundle {
        let files = FILES
            .iter()
            .map(|f| (f.to_string(), format!("/* {f} */ x")))
            .collect();
        Bundle {
            version,
            api,
            files,
        }
    }

    fn save(u: &Updates, b: &Bundle) {
        write_atomic(&u.dir.join(BUNDLE_FILE), &serde_json::to_vec(b).unwrap()).unwrap();
    }

    fn tmpdir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("pp-upd-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn trial_then_confirmed() {
        let u = Updates::new(&tmpdir("ok"));
        assert!(u.bundle()["update"].is_null());
        save(&u, &bundle(5, API_VERSION));
        let first = u.bundle();
        assert_eq!(first["update"]["version"], 5);
        assert_eq!(first["trial"], true);
        u.good(5);
        let again = u.bundle();
        assert_eq!(again["update"]["version"], 5);
        assert_eq!(again["trial"], false);
    }

    #[test]
    fn never_reported_rolls_back() {
        let u = Updates::new(&tmpdir("crash"));
        save(&u, &bundle(7, API_VERSION));
        assert_eq!(u.bundle()["trial"], true);
        // App closed or crashed without calling good(): next start drops it.
        let next = u.bundle();
        assert!(next["update"].is_null());
        assert_eq!(next["rolled_back"], 7);
        // And the same version isn't taken again.
        save(&u, &bundle(7, API_VERSION));
        assert!(u.bundle()["update"].is_null());
    }

    #[test]
    fn bad_and_incompatible_are_skipped() {
        let u = Updates::new(&tmpdir("bad"));
        save(&u, &bundle(9, API_VERSION));
        u.bad(9);
        assert!(u.bundle()["update"].is_null());
        save(&u, &bundle(10, API_VERSION + 1));
        assert!(u.bundle()["update"].is_null());
        let mut b = bundle(11, API_VERSION);
        b.files.remove("app.js");
        assert!(b.check().is_err());
    }
}
