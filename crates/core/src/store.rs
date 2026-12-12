//! Keeps the ledger in one SQLite file on the device. Each save is one
//! SQLite transaction, so the file always holds a whole, balanced ledger.

use std::path::Path;

use chrono::{NaiveDate, NaiveDateTime};
use rusqlite::{params, Connection, OptionalExtension};

use crate::ledger::{AutoSave, Every, Kind, Ledger, Pot, Txn};
use crate::Error;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS pots (
    id INTEGER PRIMARY KEY,
    position INTEGER NOT NULL,
    name TEXT NOT NULL,
    emoji TEXT NOT NULL,
    color TEXT NOT NULL,
    target INTEGER NOT NULL,
    target_date TEXT,
    locked_until TEXT,
    rate_bps INTEGER NOT NULL,
    balance INTEGER NOT NULL,
    interest_earned INTEGER NOT NULL,
    interest_carry INTEGER NOT NULL,
    auto_amount INTEGER,
    auto_every TEXT,
    auto_next TEXT,
    auto_anchor INTEGER,
    created_on TEXT NOT NULL,
    last_tick TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS txns (
    id INTEGER PRIMARY KEY,
    at TEXT NOT NULL,
    kind TEXT NOT NULL,
    pot_id INTEGER,
    pot_name TEXT,
    wallet_delta INTEGER NOT NULL,
    pot_delta INTEGER NOT NULL,
    note TEXT NOT NULL,
    wallet_after INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS txns_at ON txns(at);
";

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        Error::Storage(e.to_string())
    }
}

pub struct Store {
    conn: Connection,
}

fn kind_str(k: Kind) -> String {
    serde_json::to_value(k)
        .unwrap()
        .as_str()
        .unwrap()
        .to_string()
}

fn kind_parse(s: &str) -> Result<Kind, Error> {
    serde_json::from_value(serde_json::Value::String(s.into()))
        .map_err(|_| Error::Storage(format!("unknown transaction kind {s}")))
}

fn date(s: Option<String>) -> Result<Option<NaiveDate>, Error> {
    s.map(|s| {
        s.parse()
            .map_err(|_| Error::Storage(format!("bad date {s}")))
    })
    .transpose()
}

impl Store {
    pub fn open(path: &Path) -> Result<Self, Error> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| Error::Storage(e.to_string()))?;
        }
        Self::init(Connection::open(path)?)
    }

    pub fn open_in_memory() -> Result<Self, Error> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self, Error> {
        conn.execute_batch(SCHEMA)?;
        Ok(Store { conn })
    }

    fn meta(&self, key: &str) -> Result<Option<String>, Error> {
        Ok(self
            .conn
            .query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
            .optional()?)
    }

    /// The saved ledger, or a new demo account if nothing is saved yet.
    pub fn load(&self, now: NaiveDateTime) -> Result<Ledger, Error> {
        let Some(wallet) = self.meta("wallet")? else {
            return Ok(Ledger::new(now));
        };
        let get = |k: &str| -> Result<String, Error> {
            self.meta(k)?
                .ok_or_else(|| Error::Storage(format!("missing {k}")))
        };
        let num = |s: String| s.parse::<i64>().map_err(|e| Error::Storage(e.to_string()));
        let mut stmt = self.conn.prepare(
            "SELECT id, name, emoji, color, target, target_date, locked_until, rate_bps, balance,
                    interest_earned, interest_carry, auto_amount, auto_every, auto_next, auto_anchor,
                    created_on, last_tick
             FROM pots ORDER BY position",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                (
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ),
                (
                    r.get::<_, i64>(4)?,
                    r.get::<_, Option<String>>(5)?,
                    r.get::<_, Option<String>>(6)?,
                    r.get::<_, u32>(7)?,
                ),
                (
                    r.get::<_, i64>(8)?,
                    r.get::<_, i64>(9)?,
                    r.get::<_, i64>(10)?,
                ),
                (
                    r.get::<_, Option<i64>>(11)?,
                    r.get::<_, Option<String>>(12)?,
                    r.get::<_, Option<String>>(13)?,
                    r.get::<_, Option<u32>>(14)?,
                ),
                (r.get::<_, String>(15)?, r.get::<_, String>(16)?),
            ))
        })?;
        let mut pots = Vec::new();
        for row in rows {
            let (
                (id, name, emoji, color),
                (target, target_date, locked_until, rate_bps),
                (balance, interest_earned, interest_carry),
                auto,
                (created_on, last_tick),
            ) = row?;
            let autosave = match auto {
                (Some(amount), Some(every), Some(next), Some(anchor)) => Some(AutoSave {
                    amount,
                    every: Every::parse(&every)?,
                    next_on: date(Some(next))?.unwrap(),
                    anchor_day: anchor,
                }),
                _ => None,
            };
            pots.push(Pot {
                id,
                name,
                emoji,
                color,
                target,
                target_date: date(target_date)?,
                locked_until: date(locked_until)?,
                rate_bps,
                balance,
                interest_earned,
                interest_carry,
                autosave,
                created_on: date(Some(created_on))?.unwrap(),
                last_tick: date(Some(last_tick))?.unwrap(),
            });
        }
        let mut stmt = self.conn.prepare(
            "SELECT id, at, kind, pot_id, pot_name, wallet_delta, pot_delta, note, wallet_after FROM txns ORDER BY id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Option<i64>>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, i64>(5)?,
                r.get::<_, i64>(6)?,
                r.get::<_, String>(7)?,
                r.get::<_, i64>(8)?,
            ))
        })?;
        let mut txns = Vec::new();
        for row in rows {
            let (id, at, kind, pot_id, pot_name, wallet_delta, pot_delta, note, wallet_after) =
                row?;
            txns.push(Txn {
                id,
                at: NaiveDateTime::parse_from_str(&at, "%Y-%m-%dT%H:%M:%S%.f")
                    .map_err(|_| Error::Storage(format!("bad time {at}")))?,
                kind: kind_parse(&kind)?,
                pot_id,
                pot_name,
                wallet_delta,
                pot_delta,
                note,
                wallet_after,
            });
        }
        Ok(Ledger {
            wallet: num(wallet)?,
            pots,
            txns,
            next_pot_id: num(get("next_pot_id")?)?,
            next_txn_id: num(get("next_txn_id")?)?,
            roundup_pot: self.meta("roundup_pot")?.map(num).transpose()?,
            roundup_to: num(get("roundup_to")?)?,
            currency: get("currency")?,
            started_on: date(Some(get("started_on")?))?.unwrap(),
        })
    }

    /// Writes the whole ledger. (A demo account holds at most a few thousand
    /// rows, so rewriting it in one transaction takes milliseconds and keeps
    /// the file exactly equal to what's in memory.)
    pub fn save(&mut self, l: &Ledger) -> Result<(), Error> {
        let tx = self.conn.transaction()?;
        tx.execute_batch("DELETE FROM meta; DELETE FROM pots; DELETE FROM txns;")?;
        {
            let mut m = tx.prepare("INSERT INTO meta (key, value) VALUES (?1, ?2)")?;
            m.execute(params!["wallet", l.wallet.to_string()])?;
            m.execute(params!["next_pot_id", l.next_pot_id.to_string()])?;
            m.execute(params!["next_txn_id", l.next_txn_id.to_string()])?;
            m.execute(params!["roundup_to", l.roundup_to.to_string()])?;
            m.execute(params!["currency", l.currency])?;
            m.execute(params!["started_on", l.started_on.to_string()])?;
            if let Some(p) = l.roundup_pot {
                m.execute(params!["roundup_pot", p.to_string()])?;
            }
            let mut p = tx.prepare(
                "INSERT INTO pots VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)",
            )?;
            for (i, pot) in l.pots.iter().enumerate() {
                let a = pot.autosave.as_ref();
                p.execute(params![
                    pot.id,
                    i as i64,
                    pot.name,
                    pot.emoji,
                    pot.color,
                    pot.target,
                    pot.target_date.map(|d| d.to_string()),
                    pot.locked_until.map(|d| d.to_string()),
                    pot.rate_bps,
                    pot.balance,
                    pot.interest_earned,
                    pot.interest_carry,
                    a.map(|a| a.amount),
                    a.map(|a| a.every.as_str()),
                    a.map(|a| a.next_on.to_string()),
                    a.map(|a| a.anchor_day),
                    pot.created_on.to_string(),
                    pot.last_tick.to_string(),
                ])?;
            }
            let mut t =
                tx.prepare("INSERT INTO txns VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)")?;
            for x in &l.txns {
                t.execute(params![
                    x.id,
                    x.at.format("%Y-%m-%dT%H:%M:%S").to_string(),
                    kind_str(x.kind),
                    x.pot_id,
                    x.pot_name,
                    x.wallet_delta,
                    x.pot_delta,
                    x.note,
                    x.wallet_after,
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_and_loads_the_same_ledger() {
        let now = NaiveDate::from_ymd_opt(2026, 12, 12)
            .unwrap()
            .and_hms_opt(10, 0, 0)
            .unwrap();
        let mut l = Ledger::new(now);
        l.seed_sample(now).unwrap();
        let mut s = Store::open_in_memory().unwrap();
        s.save(&l).unwrap();
        assert_eq!(s.load(now).unwrap(), l);
        // Saving again after more changes still round-trips.
        let id = l.pots[0].id;
        l.withdraw(now, id, 1_000_00, "").unwrap();
        l.set_currency("$").unwrap();
        s.save(&l).unwrap();
        assert_eq!(s.load(now).unwrap(), l);
    }

    #[test]
    fn empty_file_gives_a_new_account() {
        let now = NaiveDate::from_ymd_opt(2026, 12, 12)
            .unwrap()
            .and_hms_opt(10, 0, 0)
            .unwrap();
        let s = Store::open_in_memory().unwrap();
        let l = s.load(now).unwrap();
        assert_eq!(l.txns.len(), 1);
        assert!(l.pots.is_empty());
    }
}
