//! The phone (and desktop) app: one Tauri command, `call`, that the screens
//! use for every action. All logic lives in `pennypots-core`; this file only
//! finds where to keep the data file and holds the account in memory.

use std::sync::Mutex;

use chrono::Local;
use pennypots_core::{api, Ledger, Store};
use serde_json::Value;
use tauri::Manager;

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
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![call])
        .run(tauri::generate_context!())
        .expect("error while running Penny Pots");
}
