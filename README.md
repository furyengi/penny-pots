# Penny Pots (demo money only)

A mobile banking-style savings app that runs entirely on **pretend money**.
You get a demo wallet with welcome money, put it into savings pots, set
targets, auto-save on a schedule, lock pots, earn demo interest, and round up
pretend card spending into a pot. Written in Rust, runs on Android through
Tauri 2, and in any web browser for a quick demo.

![Home](docs/home.png) ![Pot](docs/pot.png) ![Number pad](docs/pad.png) ![Activity](docs/activity.png) ![New pot](docs/new-pot.png)

(Screenshots are the browser preview with sample data, at phone size.)

The look is deliberately light: a white screen, one big balance, two large
buttons, a floating nav bar and a full-screen number pad for amounts. Everything else (auto-save,
round-ups, editing, settings) sits one tap away in a bottom sheet.

**It's a demo.** "Penny Pots" is an invented name. The app isn't connected to
any bank, card or payment service, never asks for account or card details,
has no sign-in, and keeps its data in one SQLite file on the device. A yellow
DEMO badge is on every screen.

## What it does

- **Wallet**: starts with ₦250,000 of welcome money; add more demo money any time.
- **Pots**: name, icon, colour, optional target and target date. Save into a pot
  or take money back out to the wallet. Closing a pot returns its money.
- **Plan**: each pot says how much a week it takes to make the target date,
  whether you're on track, and when auto-save alone gets you there.
- **Auto-save**: daily, weekly or monthly from the wallet. If the app was closed,
  missed days are caught up when it opens; if the wallet is short, that run is
  skipped and shown in history. Monthly saves on the 31st run on the last day of
  shorter months.
- **Locks**: a locked pot accepts money but refuses withdrawals (and closing)
  until its date. A lock can be extended, never shortened.
- **Demo interest**: 0–30% a year per pot, worked out daily and compounded.
  Fractions of a kobo are carried over, so nothing is lost to rounding.
- **Round-ups**: pretend card spends are rounded up (to ₦10/50/100/500/1,000) and
  the spare change goes into the pot you pick.
- **Activity**: every transaction, grouped by day.
- **Settings** (gear button): add demo money, pretend card spend, round-ups, currency symbol (₦, $, €, KSh…; display only), sample data, JSON
  export, reset.

## How it's built

```
crates/core/     all logic and storage (pure Rust, 23 tests)
  money.rs       amounts as whole kobo (i64), parsing "2,500.50", formatting
  ledger.rs      wallet, pots, transactions, auto-save, interest, locks, round-ups
  plan.rs        progress, weekly amount needed, on-track, auto-save finish date
  store.rs       SQLite file; every save is one transaction
  api.rs         one `call(cmd, args)` used by both the app and the browser preview
crates/cli/      `pennypots`: the same account from a terminal, plus `serve`
app/ui/          the screens (plain HTML/CSS/JS, no build step)
  boot.js        starts the screens; runs a downloaded update if there is one
app/src-tauri/   Tauri 2 app: one command that hands each action to the core
  updates.rs     downloads screen updates, with trial and rollback (3 tests)
scripts/         make_ui_update.py packs app/ui into ui.json
.github/         workflows: build the APK, publish screen updates
```

Money never uses floats. Every action is checked in full before anything
changes, so a refused action (not enough in the wallet, pot locked…) leaves
the account exactly as it was. A test checks after every scenario that the
wallet plus all pots equals the sum of every transaction.

## Try it on a computer

Needs Rust (1.87 or newer).

```sh
cargo test                                   # 23 tests
cargo run -p pennypots-cli -- sample         # three example pots with 2 months of history
cargo run -p pennypots-cli -- status
cargo run -p pennypots-cli -- serve          # open http://localhost:8080
```

`serve` runs the real screens in a browser against the same Rust code. To open
it on your phone without building an app, run
`cargo run -p pennypots-cli -- serve --host 0.0.0.0`, then on a phone on the same
Wi-Fi open `http://<your computer's IP>:8080`. There's no sign-in, so only do this
on a network you trust; it only ever holds demo data.

More CLI examples:

```sh
pennypots new "New laptop" --target 650000 --date 2027-06-01 --emoji 💻
pennypots save laptop 20000           # pot by id or a word of its name
pennypots take laptop 5000
pennypots autosave laptop 15000 weekly
pennypots roundup laptop --to 100
pennypots spend 2730 "Lunch"
pennypots history 30
pennypots reset
```

The desktop app window (handy for working on the screens):

```sh
cargo run -p penny-pots
```

On Linux this needs the WebKitGTK dev packages (`libwebkit2gtk-4.1-dev` and
friends, see tauri.app's prerequisites).

## Get the APK (no setup)

Every push to `main` builds an installable APK on GitHub (see
`.github/workflows/android.yml`). It runs on 64-bit and 32-bit ARM phones,
Android 7 or newer.

1. Open the repo's **Actions** tab, pick the newest **Android APK** run, and
   download **PennyPots-demo-apk** under Artifacts (you need to be signed in).
2. Unzip it to get `PennyPots-demo.apk`.
3. Tap the APK on your phone. Android asks you to allow installs from that app
   (your browser or Files); allow it, then tap **Install**.

Each build is signed with a fresh throwaway key unless the repo has the secrets
`ANDROID_KEYSTORE_B64` and `ANDROID_KEYSTORE_PASSWORD`, so uninstall the old
copy before installing a newer build.

## Updates without a new APK

The screens (everything in `app/ui`) update over the internet, so most changes
reach installed apps without installing a new APK:

1. Change files in `app/ui` and push to `main`.
2. The **Screens update** workflow packs them into `ui.json` on the
   `ui-updates` branch.
3. A few seconds after the app opens, it downloads `ui.json` if it's newer and
   says "An update is ready". The new screens load the next time the app
   opens. **Settings → Check for updates** fetches and loads it straight away.

Safety nets: an update is only used if it's newer than the screens built into
the app and doesn't need commands the app lacks (`API_VERSION` in
`crates/core/src/lib.rs`; raise it when the screens start using a new
command). The first run of an update is a trial: if the screens don't start
within 8 seconds, the app goes back to its built-in screens and never loads
that update again.

What still needs a new APK: changes to the Rust code (savings logic, storage,
the updater itself). Those push to `main` and build a new APK as above.

The app downloads from `raw.githubusercontent.com`, which only works while the
repo is **public**. Anyone who can push to the repo can change what installed
apps run, so keep push access to people you trust. The address is
`UPDATE_URL` in `app/src-tauri/src/updates.rs`.

## Build it for Android yourself

One-time setup on your computer:

1. Install Android Studio. In its SDK Manager add an Android SDK Platform
   (34 is fine), "NDK (Side by side)" and "Android SDK Command-line Tools".
2. Point your shell at them, for example on Linux:
   ```sh
   export JAVA_HOME=/opt/android-studio/jbr
   export ANDROID_HOME=$HOME/Android/Sdk
   export NDK_HOME=$ANDROID_HOME/ndk/$(ls $ANDROID_HOME/ndk)
   ```
3. Add the Android targets and the Tauri CLI:
   ```sh
   rustup target add aarch64-linux-android armv7-linux-androideabi i686-linux-android x86_64-linux-android
   cargo install tauri-cli --version "^2" --locked
   ```
4. From `app/src-tauri`, make the app icons and the Android project:
   ```sh
   cargo tauri icon icons/icon.png
   cargo tauri android init
   ```

Then, with the phone plugged in (Developer options and USB debugging on):

```sh
cargo tauri android dev                                   # runs it on the phone with live reload
# or build an APK to keep or share:
cargo tauri android build --debug --apk --target aarch64
adb install -r <the .apk path the build prints at the end>
```

The app needs no Android permissions at all.

## Changing things

- Name and app id (`com.furyengi.pennypots`): `app/src-tauri/tauri.conf.json`.
- Icon: replace `app/src-tauri/icons/icon.png` (512×512) and rerun `cargo tauri icon`.
- Colours: the variables at the top of `app/ui/style.css`.
- Welcome money, interest cap, top-up limit: constants at the top of
  `crates/core/src/ledger.rs`.

## Ideas for next

- A small chart per pot, and a "savings streak".
- Notifications when an auto-save runs (needs a background job on Android).
- Shared pots between two demo users, to show off a sync backend.
