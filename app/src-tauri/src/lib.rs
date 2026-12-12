//! The phone (and desktop) app: one Tauri command, `call`, that the screens
//! use for every action, plus three for screen updates (see `updates.rs`).
//! All logic lives in `pennypots-core`; this file only finds where to keep the
//! data file and holds the account in memory.

use std::sync::Mutex;

use chrono::Local;
use pennypots_core::{api, Ledger, Store};
use serde_json::Value;
use tauri::Manager;

mod updates;
use updates::Updates;

struct Account {
    store: Store,
    ledger: Ledger,
}

#[tauri::command]
fn call(
    state: tauri::State<'_, Mutex<Account>>,
    cmd: String,
    args: Option<Value>,
) -> Result<Value, String> {
    let mut acc = state
        .lock()
        .map_err(|_| "The app hit an error; please restart it".to_string())?;
    let Account { store, ledger } = &mut *acc;
    api::call(
        ledger,
        store,
        &cmd,
        &args.unwrap_or(Value::Null),
        Local::now().naive_local(),
    )
}

/// Screens to run: a downloaded update, or null for the built-in ones.
#[tauri::command]
fn ui_bundle(up: tauri::State<'_, Updates>) -> Value {
    up.bundle()
}

/// The screens reported that they started (`ok`) or failed to.
#[tauri::command]
fn ui_report(up: tauri::State<'_, Updates>, version: u64, ok: bool) {
    if ok {
        up.good(version)
    } else {
        up.bad(version)
    }
}

/// Look for newer screens online and download them.
#[tauri::command]
async fn ui_check(app: tauri::AppHandle) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || app.state::<Updates>().check())
        .await
        .map_err(|e| e.to_string())?
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let dir = app.path().app_data_dir()?;
            let store = Store::open(&dir.join("pennypots.db")).map_err(|e| e.to_string())?;
            let ledger = store
                .load(Local::now().naive_local())
                .map_err(|e| e.to_string())?;
            app.manage(Mutex::new(Account { store, ledger }));
            app.manage(Updates::new(&dir.join("updates")));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            call, ui_bundle, ui_report, ui_check
        ])
        .run(tauri::generate_context!())
        .expect("error while running Penny Pots");
}
