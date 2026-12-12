//! `pennypots` — the same demo account as the phone app, from a terminal, and
//! `pennypots serve`, which runs the app's screens in any web browser.
//!
//! Everything is demo money. Examples:
//!   pennypots sample                          # add 3 example pots with history
//!   pennypots status
//!   pennypots new "New laptop" --target 650000 --date 2027-06-01 --emoji 💻
//!   pennypots save laptop 20000
//!   pennypots take laptop 5000
//!   pennypots autosave laptop 15000 weekly
//!   pennypots roundup rainy --to 100
//!   pennypots spend 2730 "Lunch"
//!   pennypots history
//!   pennypots serve                           # then open http://localhost:8080

use std::path::PathBuf;
use std::process::ExitCode;

use chrono::{Local, NaiveDateTime};
use clap::{Parser, Subcommand};
use pennypots_core::api;
use pennypots_core::money::format;
use pennypots_core::{Ledger, Store};
use serde_json::{json, Value};

#[derive(Parser)]
#[command(
    name = "pennypots",
    about = "Penny Pots: a savings app with demo money only"
)]
struct Cli {
    /// Where the demo account is kept (default: ~/.local/share/pennypots/pennypots.db,
    /// or $PENNYPOTS_DB).
    #[arg(long, global = true)]
    db: Option<PathBuf>,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Wallet, pots and this month at a glance.
    Status,
    /// Add demo money to the wallet.
    TopUp { amount: String },
    /// Make a new pot.
    New {
        name: String,
        #[arg(long)]
        target: Option<String>,
        /// Target date, YYYY-MM-DD.
        #[arg(long)]
        date: Option<String>,
        /// Demo interest, percent a year.
        #[arg(long)]
        rate: Option<String>,
        /// No withdrawals before this day, YYYY-MM-DD.
        #[arg(long)]
        lock: Option<String>,
        #[arg(long)]
        emoji: Option<String>,
    },
    /// Move money from the wallet into a pot (pot = its id or a word of its name).
    Save { pot: String, amount: String },
    /// Move money from a pot back to the wallet.
    Take { pot: String, amount: String },
    /// Turn auto-save on (`autosave laptop 5000 weekly`) or off (`autosave laptop off`).
    Autosave {
        pot: String,
        amount: String,
        every: Option<String>,
    },
    /// Send spare change from demo spending to a pot (`roundup off` to stop).
    Roundup {
        pot: String,
        #[arg(long)]
        to: Option<String>,
    },
    /// Pretend card spending from the wallet.
    Spend {
        amount: String,
        merchant: Option<String>,
    },
    /// Close a pot; its money goes back to the wallet.
    Close { pot: String },
    /// Recent transactions.
    History {
        #[arg(default_value_t = 20)]
        n: usize,
    },
    /// Add three example pots with two months of history.
    Sample,
    /// Start again with a fresh demo account.
    Reset,
    /// Run the app's screens in a web browser.
    Serve {
        #[arg(long, default_value_t = 8080)]
        port: u16,
        /// 0.0.0.0 lets a phone on the same Wi-Fi open it (no sign-in; demo data only).
        #[arg(long, default_value = "127.0.0.1")]
        host: String,
    },
}

fn db_path(cli: &Option<PathBuf>) -> PathBuf {
    if let Some(p) = cli {
        return p.clone();
    }
    if let Ok(p) = std::env::var("PENNYPOTS_DB") {
        return PathBuf::from(p);
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
    PathBuf::from(home).join(".local/share/pennypots/pennypots.db")
}

fn now() -> NaiveDateTime {
    Local::now().naive_local()
}

struct App {
    store: Store,
    ledger: Ledger,
}

impl App {
    fn call(&mut self, cmd: &str, args: Value) -> Result<Value, String> {
        api::call(&mut self.ledger, &mut self.store, cmd, &args, now())
    }

    /// A pot by id, or by any word of its name (case doesn't matter).
    fn find(&self, key: &str) -> Result<i64, String> {
        if let Ok(id) = key.parse::<i64>() {
            return Ok(id);
        }
        let k = key.to_lowercase();
        let hits: Vec<_> = self
            .ledger
            .pots
            .iter()
            .filter(|p| {
                p.name
                    .to_lowercase()
                    .split_whitespace()
                    .any(|w| w.starts_with(&k))
                    || p.name.to_lowercase().starts_with(&k)
            })
            .collect();
        match hits.as_slice() {
            [one] => Ok(one.id),
            [] => Err(format!("No pot matches '{key}'")),
            _ => Err(format!("More than one pot matches '{key}'; use its id")),
        }
    }
}

fn print_status(st: &Value) {
    let sym = st["currency"].as_str().unwrap_or("₦");
    let m = |v: &Value| format(v.as_i64().unwrap_or(0), sym);
    println!("PENNY POTS · DEMO MONEY ONLY\n");
    println!("Wallet       {}", m(&st["wallet"]));
    println!("In pots      {}", m(&st["total_saved"]));
    println!("Interest     {} (demo, all time)", m(&st["interest_total"]));
    println!(
        "This month   saved {}, took out {}, spent {}\n",
        m(&st["month"]["saved_in"]),
        m(&st["month"]["taken_out"]),
        m(&st["month"]["spent"])
    );
    let pots = st["pots"].as_array().cloned().unwrap_or_default();
    if pots.is_empty() {
        println!("No pots yet. Try: pennypots new \"Rainy day\" --target 100000");
    }
    for p in pots {
        let pct = p["plan"]["progress"].as_f64().unwrap_or(0.0);
        let bar: String = (0..20)
            .map(|i| if (i as f64) < pct / 5.0 { '█' } else { '░' })
            .collect();
        let target = if p["target"].as_i64().unwrap_or(0) > 0 {
            format!(" of {}", m(&p["target"]))
        } else {
            String::new()
        };
        let lock = if p["locked"].as_bool() == Some(true) {
            format!("  🔒 until {}", p["locked_until"].as_str().unwrap_or(""))
        } else {
            String::new()
        };
        println!(
            "[{}] {} {}  {}{}{}",
            p["id"],
            p["emoji"].as_str().unwrap_or(""),
            p["name"].as_str().unwrap_or(""),
            m(&p["balance"]),
            target,
            lock
        );
        if p["target"].as_i64().unwrap_or(0) > 0 {
            println!("    {bar} {pct:.0}%");
        }
        println!("    {}", p["plan"]["summary"].as_str().unwrap_or(""));
    }
}

fn print_history(st: &Value, n: usize) {
    let sym = st["currency"].as_str().unwrap_or("₦");
    for t in st["txns"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .take(n)
    {
        let wd = t["wallet_delta"].as_i64().unwrap_or(0);
        let pd = t["pot_delta"].as_i64().unwrap_or(0);
        let amt = if pd != 0 { pd } else { wd };
        let pot = t["pot_name"]
            .as_str()
            .map(|p| format!(" · {p}"))
            .unwrap_or_default();
        let at = t["at"].as_str().unwrap_or("").replace('T', " ");
        println!(
            "{:16}  {:>14}  {}{}",
            &at[..at.len().min(16)],
            format(amt, sym),
            t["note"].as_str().unwrap_or(""),
            pot
        );
    }
}

fn serve(app: &mut App, host: &str, port: u16) -> Result<(), String> {
    let server = tiny_http::Server::http((host, port)).map_err(|e| e.to_string())?;
    println!(
        "Penny Pots (demo money only) at http://{}:{port}  — Ctrl+C to stop",
        if host == "0.0.0.0" {
            "<this computer's IP>"
        } else {
            host
        }
    );
    let files: [(&str, &str, &str); 4] = [
        (
            "/",
            include_str!("../../../app/ui/index.html"),
            "text/html; charset=utf-8",
        ),
        (
            "/app.js",
            include_str!("../../../app/ui/app.js"),
            "text/javascript; charset=utf-8",
        ),
        (
            "/boot.js",
            include_str!("../../../app/ui/boot.js"),
            "text/javascript; charset=utf-8",
        ),
        (
            "/style.css",
            include_str!("../../../app/ui/style.css"),
            "text/css; charset=utf-8",
        ),
    ];
    for mut req in server.incoming_requests() {
        let url = req.url().split('?').next().unwrap_or("/").to_string();
        let header = |v: &str| tiny_http::Header::from_bytes("Content-Type", v).unwrap();
        let response = if let Some(cmd) = url.strip_prefix("/api/") {
            let mut body = String::new();
            let _ = std::io::Read::take(req.as_reader(), 64 * 1024).read_to_string(&mut body);
            let args: Value = serde_json::from_str(&body).unwrap_or(json!({}));
            let out = match app.call(cmd, args) {
                Ok(v) => json!({ "ok": true, "data": v }),
                Err(e) => json!({ "ok": false, "error": e }),
            };
            tiny_http::Response::from_string(out.to_string())
                .with_header(header("application/json"))
        } else if let Some((_, body, ty)) = files
            .iter()
            .find(|(p, _, _)| *p == url || (url == "/index.html" && *p == "/"))
        {
            tiny_http::Response::from_string(*body).with_header(header(ty))
        } else {
            tiny_http::Response::from_string("not found").with_status_code(404)
        };
        let _ = req.respond(response);
    }
    Ok(())
}

use std::io::Read as _;

fn run(cli: Cli) -> Result<(), String> {
    let path = db_path(&cli.db);
    let store = Store::open(&path).map_err(|e| e.to_string())?;
    let ledger = store.load(now()).map_err(|e| e.to_string())?;
    let mut app = App { store, ledger };
    let result = match cli.cmd {
        Cmd::Status => app.call("state", json!({}))?,
        Cmd::TopUp { amount } => app.call("top_up", json!({ "amount": amount }))?,
        Cmd::New { name, target, date, rate, lock, emoji } => app.call(
            "create_pot",
            json!({ "name": name, "target": target, "target_date": date, "rate": rate, "locked_until": lock, "emoji": emoji }),
        )?,
        Cmd::Save { pot, amount } => {
            let id = app.find(&pot)?;
            app.call("deposit", json!({ "id": id, "amount": amount }))?
        }
        Cmd::Take { pot, amount } => {
            let id = app.find(&pot)?;
            app.call("withdraw", json!({ "id": id, "amount": amount }))?
        }
        Cmd::Autosave { pot, amount, every } => {
            let id = app.find(&pot)?;
            if amount == "off" {
                app.call("set_autosave", json!({ "id": id, "on": false }))?
            } else {
                app.call("set_autosave", json!({ "id": id, "amount": amount, "every": every.unwrap_or("weekly".into()) }))?
            }
        }
        Cmd::Roundup { pot, to } => {
            let id = if pot == "off" { None } else { Some(app.find(&pot)?) };
            app.call("set_roundup", json!({ "id": id, "to": to }))?
        }
        Cmd::Spend { amount, merchant } => app.call("spend", json!({ "amount": amount, "merchant": merchant }))?,
        Cmd::Close { pot } => {
            let id = app.find(&pot)?;
            app.call("delete_pot", json!({ "id": id }))?
        }
        Cmd::History { n } => {
            let st = app.call("state", json!({}))?;
            print_history(&st, n);
            return Ok(());
        }
        Cmd::Sample => app.call("seed_sample", json!({}))?,
        Cmd::Reset => app.call("reset", json!({}))?,
        Cmd::Serve { port, host } => return serve(&mut app, &host, port),
    };
    if let Some(msg) = result["message"].as_str() {
        println!("{msg}\n");
    }
    print_status(&result);
    Ok(())
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
