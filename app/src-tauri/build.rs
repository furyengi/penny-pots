fn main() {
    // The release date of the screens built into this app (set by the APK
    // build); downloaded screen updates must be newer than this to be used.
    println!("cargo:rerun-if-env-changed=PENNY_UI_VERSION");
    tauri_build::build()
}
