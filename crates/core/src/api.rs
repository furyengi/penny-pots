//! One entry point for every screen action, used both by the phone app
//! (Tauri) and by the browser preview (`pennypots serve`), so they behave the
//! same. Each call first brings pots up to date (`tick`), then does the
//! action, saves, and returns the fresh state for the screen.

use std::collections::BTreeMap;

use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, Timelike};
use serde_json::{json, Value};

use crate::ledger::{Every, Kind, Ledger, PotFields};
use crate::money::{parse_amount, Minor};
use crate::plan::plan;
use crate::store::Store;
use crate::Error;

/// Handles one command. Errors come back as a sentence for the screen; a
/// refused action leaves the account exactly as it was.
pub fn call(
    ledger: &mut Ledger,
    store: &mut Store,
    cmd: &str,
    args: &Value,
    now: NaiveDateTime,
) -> Result<Value, String> {
    let now = now.with_nanosecond(0).unwrap_or(now);
    ledger.tick(now);
    let before = ledger.clone();
    let outcome = apply(ledger, cmd, args, now);
    if outcome.is_err() {
        *ledger = before;
    }
    store.save(ledger).map_err(|e| e.to_string())?;
    let extra = outcome.map_err(|e| e.to_string())?;
    if cmd == "export" {
        return serde_json::to_value(&*ledger).map_err(|e| e.to_string());
    }
    let mut out = state(ledger, now.date());
    if let Some(extra) = extra {
        out["message"] = Value::String(extra);
    }
    Ok(out)
}

fn s<'a>(args: &'a Value, key: &str) -> &'a str {
    args.get(key).and_then(Value::as_str).unwrap_or("")
}

fn amount(args: &Value, key: &str) -> Result<Minor, Error> {
    match args.get(key) {
        Some(Value::Number(n)) => parse_amount(&n.to_string()),
        Some(Value::String(t)) => parse_amount(t),
        _ => Err(Error::Invalid("Enter an amount".into())),
    }
}

fn optional_amount(args: &Value, key: &str) -> Result<Minor, Error> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(0),
        Some(Value::String(t)) if t.trim().is_empty() => Ok(0),
        _ => amount(args, key),
    }
}

fn id(args: &Value) -> Result<i64, Error> {
    args.get("id")
        .and_then(Value::as_i64)
        .ok_or_else(|| Error::Invalid("Which pot?".into()))
}

fn date(args: &Value, key: &str) -> Result<Option<NaiveDate>, Error> {
    let t = s(args, key).trim();
    if t.is_empty() {
        return Ok(None);
    }
    t.parse()
        .map(Some)
        .map_err(|_| Error::Invalid(format!("'{t}' isn't a date (use YYYY-MM-DD)")))
}

/// "12.5" (percent a year) → 1250 basis points.
fn rate(args: &Value) -> Result<u32, Error> {
    let text = match args.get("rate") {
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::String(t)) => t.trim().trim_end_matches('%').to_string(),
        _ => String::new(),
    };
    if text.is_empty() {
        return Ok(0);
    }
    let pct: f64 = text
        .parse()
        .map_err(|_| Error::Invalid("Interest should be a number like 10".into()))?;
    if !(0.0..=30.0).contains(&pct) {
        return Err(Error::Invalid(
            "Demo interest can be 0 to 30% a year".into(),
        ));
    }
    Ok((pct * 100.0).round() as u32)
}

fn fields(args: &Value) -> Result<PotFields, Error> {
    Ok(PotFields {
        name: s(args, "name").into(),
        emoji: s(args, "emoji").into(),
        color: s(args, "color").into(),
        target: optional_amount(args, "target")?,
        target_date: date(args, "target_date")?,
        locked_until: date(args, "locked_until")?,
        rate_bps: rate(args)?,
    })
}

fn apply(
    l: &mut Ledger,
    cmd: &str,
    args: &Value,
    now: NaiveDateTime,
) -> Result<Option<String>, Error> {
    let sym = l.currency.clone();
    let money = |m: Minor| crate::money::format(m, &sym);
    Ok(match cmd {
        "state" | "export" => None,
        "top_up" => {
            let a = amount(args, "amount")?;
            l.top_up(now, a)?;
            Some(format!("Added {} demo money", money(a)))
        }
        "create_pot" => {
            let id = l.create_pot(now, &fields(args)?)?;
            let first = optional_amount(args, "first_deposit")?;
            if first > 0 {
                l.deposit(now, id, first, "First save")?;
            }
            Some("Pot created".into())
        }
        "update_pot" => {
            l.update_pot(now, id(args)?, &fields(args)?)?;
            Some("Pot updated".into())
        }
        "delete_pot" => {
            l.delete_pot(now, id(args)?)?;
            Some("Pot closed, its money is back in your wallet".into())
        }
        "deposit" => {
            let a = amount(args, "amount")?;
            l.deposit(now, id(args)?, a, s(args, "note"))?;
            Some(format!("Saved {}", money(a)))
        }
        "withdraw" => {
            let a = amount(args, "amount")?;
            l.withdraw(now, id(args)?, a, s(args, "note"))?;
            Some(format!("Moved {} to your wallet", money(a)))
        }
        "set_autosave" => {
            let pot = id(args)?;
            if args.get("on").and_then(Value::as_bool) == Some(false) {
                l.set_autosave(now, pot, None)?;
                Some("Auto-save off".into())
            } else {
                let a = amount(args, "amount")?;
                let every = Every::parse(s(args, "every"))?;
                let start = date(args, "start")?.unwrap_or(now.date());
                l.set_autosave(now, pot, Some((a, every, start)))?;
                Some(format!("Auto-save on: {} {}", money(a), every.as_str()))
            }
        }
        "spend" => {
            let a = amount(args, "amount")?;
            let spare = l.spend(now, a, s(args, "merchant"))?;
            Some(if spare > 0 {
                format!("Spent {} (demo). {} round-up saved", money(a), money(spare))
            } else {
                format!("Spent {} (demo)", money(a))
            })
        }
        "set_roundup" => {
            let pot = args.get("id").and_then(Value::as_i64);
            let to = match args.get("to") {
                None | Some(Value::Null) => l.roundup_to,
                _ => amount(args, "to")?,
            };
            l.set_roundup(pot, to)?;
            Some(if pot.is_some() {
                "Round-ups on".into()
            } else {
                "Round-ups off".into()
            })
        }
        "set_currency" => {
            l.set_currency(s(args, "symbol"))?;
            Some("Currency symbol changed".into())
        }
        "seed_sample" => {
            l.seed_sample(now)?;
            Some("Sample pots added".into())
        }
        "reset" => {
            let currency = l.currency.clone();
            *l = Ledger::new(now);
            l.currency = currency;
            Some("Demo account reset".into())
        }
        other => return Err(Error::Invalid(format!("unknown command {other}"))),
    })
}

/// Everything the screens show, in one object. Amounts are in minor units.
pub fn state(l: &Ledger, today: NaiveDate) -> Value {
    let month_start = today.with_day(1).unwrap();
    let (mut saved_in, mut taken_out, mut interest, mut spent) = (0, 0, 0, 0);
    for t in l.txns.iter().filter(|t| t.at.date() >= month_start) {
        match t.kind {
            Kind::Deposit | Kind::AutoSave | Kind::RoundUp => saved_in += t.pot_delta,
            Kind::Withdraw | Kind::PotClosed => taken_out -= t.pot_delta,
            Kind::Interest => interest += t.pot_delta,
            Kind::Spend => spent -= t.wallet_delta,
            _ => {}
        }
    }
    // Total in pots at the end of each of the last 60 days.
    let from = today - Duration::days(59);
    let mut by_day: BTreeMap<NaiveDate, Minor> = BTreeMap::new();
    let mut before = 0;
    for t in &l.txns {
        if t.at.date() < from {
            before += t.pot_delta;
        } else {
            *by_day.entry(t.at.date()).or_default() += t.pot_delta;
        }
    }
    let mut running = before;
    let series: Vec<Value> = (0..60)
        .map(|i| {
            let d = from + Duration::days(i);
            running += by_day.get(&d).copied().unwrap_or(0);
            json!([d.to_string(), running])
        })
        .collect();
    let pots: Vec<Value> = l
        .pots
        .iter()
        .map(|p| {
            let mut v = serde_json::to_value(p).unwrap();
            v["locked"] = json!(p.is_locked(today));
            v["plan"] = serde_json::to_value(plan(p, today, &l.currency)).unwrap();
            v
        })
        .collect();
    let recent: Vec<&crate::ledger::Txn> = l.txns.iter().rev().take(300).collect();
    json!({
        "demo": true,
        "today": today.to_string(),
        "currency": l.currency,
        "wallet": l.wallet,
        "total_saved": l.total_saved(),
        "interest_total": l.pots.iter().map(|p| p.interest_earned).sum::<Minor>(),
        "roundup": { "pot_id": l.roundup_pot, "to": l.roundup_to },
        "month": { "saved_in": saved_in, "taken_out": taken_out, "interest": interest, "spent": spent },
        "series": series,
        "pots": pots,
        "txns": recent,
        "started_on": l.started_on.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, 12)
            .unwrap()
            .and_hms_opt(10, 0, 0)
            .unwrap()
    }

    #[test]
    fn a_session_through_the_api() {
        let mut store = Store::open_in_memory().unwrap();
        let mut l = store.load(now()).unwrap();
        let st = call(&mut l, &mut store, "create_pot", &json!({"name": "Laptop", "emoji": "💻", "target": "650,000", "target_date": "2027-05-01", "rate": "10", "first_deposit": "50000"}), now()).unwrap();
        assert_eq!(st["pots"][0]["balance"], 5_000_000);
        assert_eq!(st["pots"][0]["rate_bps"], 1000);
        assert_eq!(st["message"], "Pot created");
        let id = st["pots"][0]["id"].as_i64().unwrap();
        let err = call(
            &mut l,
            &mut store,
            "withdraw",
            &json!({"id": id, "amount": "999999"}),
            now(),
        )
        .unwrap_err();
        assert_eq!(err, "There isn't that much in this pot");
        let st = call(
            &mut l,
            &mut store,
            "set_autosave",
            &json!({"id": id, "amount": 5000, "every": "weekly"}),
            now(),
        )
        .unwrap();
        assert_eq!(st["pots"][0]["balance"], 5_500_000); // starts today, so first save is now
        call(
            &mut l,
            &mut store,
            "set_roundup",
            &json!({"id": id, "to": "100"}),
            now(),
        )
        .unwrap();
        let st = call(
            &mut l,
            &mut store,
            "spend",
            &json!({"amount": "1,250", "merchant": "Lunch"}),
            now(),
        )
        .unwrap();
        assert_eq!(st["message"], "Spent ₦1,250 (demo). ₦50 round-up saved");
        assert_eq!(st["month"]["spent"], 125_000);
        // The saved file matches memory.
        assert_eq!(store.load(now()).unwrap(), l);
        let a_week_later = now() + Duration::days(7);
        let st = call(&mut l, &mut store, "state", &json!({}), a_week_later).unwrap();
        assert!(st["pots"][0]["balance"].as_i64().unwrap() > 6_005_000); // second auto-save + interest
        assert_eq!(st["series"].as_array().unwrap().len(), 60);
    }

    #[test]
    fn unknown_command_and_reset() {
        let mut store = Store::open_in_memory().unwrap();
        let mut l = store.load(now()).unwrap();
        assert!(call(&mut l, &mut store, "steal", &json!({}), now()).is_err());
        call(&mut l, &mut store, "seed_sample", &json!({}), now()).unwrap();
        call(
            &mut l,
            &mut store,
            "set_currency",
            &json!({"symbol": "$"}),
            now(),
        )
        .unwrap();
        let st = call(&mut l, &mut store, "reset", &json!({}), now()).unwrap();
        assert_eq!(st["pots"].as_array().unwrap().len(), 0);
        assert_eq!(st["currency"], "$");
    }
}
