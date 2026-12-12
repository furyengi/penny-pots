//! The whole demo bank in memory: one wallet, any number of savings pots, and
//! an append-only list of transactions. Every operation checks everything
//! first and only then changes state, so a refused action changes nothing.
//!
//! Invariant (tested): wallet + all pot balances == sum of every
//! transaction's (wallet_delta + pot_delta). Money only enters through demo
//! top-ups and demo interest, and only leaves through demo spending.

use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime};
use serde::{Deserialize, Serialize};

use crate::money::{check_amount, Minor, MAX_AMOUNT};
use crate::Error;

/// Highest demo interest rate a pot may have: 30% a year.
pub const MAX_RATE_BPS: u32 = 3_000;
/// Most demo money one top-up may add.
pub const MAX_TOP_UP: Minor = 5_000_000 * 100;
/// The welcome money a new demo account starts with.
pub const WELCOME_MONEY: Minor = 250_000 * 100;
/// How far back `tick` will catch up (the app was closed for longer than this).
const MAX_CATCH_UP_DAYS: i64 = 400;
/// Interest is worked out per day; leftovers smaller than one kobo are kept
/// in `interest_carry`, in units of 1 / (10_000 * 365) kobo.
const CARRY_UNIT: i64 = 10_000 * 365;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Every {
    Daily,
    Weekly,
    Monthly,
}

impl Every {
    pub fn parse(s: &str) -> Result<Self, Error> {
        match s.trim().to_ascii_lowercase().as_str() {
            "daily" | "day" => Ok(Every::Daily),
            "weekly" | "week" => Ok(Every::Weekly),
            "monthly" | "month" => Ok(Every::Monthly),
            other => Err(Error::Invalid(format!(
                "'{other}' isn't daily, weekly or monthly"
            ))),
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Every::Daily => "daily",
            Every::Weekly => "weekly",
            Every::Monthly => "monthly",
        }
    }
}

/// Moves `amount` from the wallet into the pot on a schedule.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AutoSave {
    pub amount: Minor,
    pub every: Every,
    /// The next day it runs.
    pub next_on: NaiveDate,
    /// For monthly saves: the day of the month asked for (31 runs on the
    /// last day of shorter months, then goes back to 31).
    pub anchor_day: u32,
}

impl AutoSave {
    fn advance(&mut self) {
        self.next_on = match self.every {
            Every::Daily => self.next_on + Duration::days(1),
            Every::Weekly => self.next_on + Duration::days(7),
            Every::Monthly => {
                let (y, m) = if self.next_on.month() == 12 {
                    (self.next_on.year() + 1, 1)
                } else {
                    (self.next_on.year(), self.next_on.month() + 1)
                };
                day_in_month(y, m, self.anchor_day)
            }
        };
    }
}

fn day_in_month(year: i32, month: u32, day: u32) -> NaiveDate {
    let mut d = day.min(31);
    loop {
        if let Some(date) = NaiveDate::from_ymd_opt(year, month, d) {
            return date;
        }
        d -= 1;
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pot {
    pub id: i64,
    pub name: String,
    pub emoji: String,
    /// One of the colour names the UI knows (mint, sky, sun, rose, grape, slate).
    pub color: String,
    /// 0 means "no target".
    pub target: Minor,
    pub target_date: Option<NaiveDate>,
    /// Withdrawals are refused before this day.
    pub locked_until: Option<NaiveDate>,
    /// Demo interest a year, in basis points (1000 = 10%).
    pub rate_bps: u32,
    pub balance: Minor,
    pub interest_earned: Minor,
    pub interest_carry: i64,
    pub autosave: Option<AutoSave>,
    pub created_on: NaiveDate,
    /// The last day interest and auto-saves were worked out for.
    pub last_tick: NaiveDate,
}

impl Pot {
    pub fn is_locked(&self, today: NaiveDate) -> bool {
        self.locked_until.is_some_and(|d| d > today)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Demo money added to the wallet.
    TopUp,
    /// Wallet → pot, by hand.
    Deposit,
    /// Pot → wallet.
    Withdraw,
    /// Wallet → pot, on schedule.
    AutoSave,
    /// A scheduled save that didn't run because the wallet was short.
    AutoSaveMissed,
    /// Demo interest paid into a pot.
    Interest,
    /// Pretend card spending from the wallet.
    Spend,
    /// The spare change from a spend, wallet → pot.
    RoundUp,
    /// A pot was closed and its money went back to the wallet.
    PotClosed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Txn {
    pub id: i64,
    pub at: NaiveDateTime,
    pub kind: Kind,
    pub pot_id: Option<i64>,
    /// The pot's name at the time, so history still reads well after a rename
    /// or after the pot is closed.
    pub pot_name: Option<String>,
    pub wallet_delta: Minor,
    pub pot_delta: Minor,
    pub note: String,
    pub wallet_after: Minor,
}

/// What a person fills in for a new pot or a pot edit.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PotFields {
    pub name: String,
    pub emoji: String,
    pub color: String,
    pub target: Minor,
    pub target_date: Option<NaiveDate>,
    pub locked_until: Option<NaiveDate>,
    pub rate_bps: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ledger {
    pub wallet: Minor,
    pub pots: Vec<Pot>,
    pub txns: Vec<Txn>,
    pub next_pot_id: i64,
    pub next_txn_id: i64,
    /// Spare change from demo spending goes to this pot.
    pub roundup_pot: Option<i64>,
    /// Round spending up to a multiple of this (default 100.00).
    pub roundup_to: Minor,
    pub currency: String,
    pub started_on: NaiveDate,
}

pub const COLORS: [&str; 6] = ["mint", "sky", "sun", "rose", "grape", "slate"];

impl Ledger {
    /// A brand-new demo account, with welcome money already in the wallet.
    pub fn new(now: NaiveDateTime) -> Self {
        let mut l = Ledger {
            wallet: 0,
            pots: Vec::new(),
            txns: Vec::new(),
            next_pot_id: 1,
            next_txn_id: 1,
            roundup_pot: None,
            roundup_to: 100 * 100,
            currency: "₦".to_string(),
            started_on: now.date(),
        };
        l.post(
            now,
            Kind::TopUp,
            None,
            WELCOME_MONEY,
            0,
            "Welcome money (demo)",
        );
        l
    }

    pub fn pot(&self, id: i64) -> Result<&Pot, Error> {
        self.pots
            .iter()
            .find(|p| p.id == id)
            .ok_or(Error::NoSuchPot(id))
    }

    fn pot_index(&self, id: i64) -> Result<usize, Error> {
        self.pots
            .iter()
            .position(|p| p.id == id)
            .ok_or(Error::NoSuchPot(id))
    }

    pub fn total_saved(&self) -> Minor {
        self.pots.iter().map(|p| p.balance).sum()
    }

    /// Records a transaction and applies it. Callers have already checked it.
    fn post(
        &mut self,
        at: NaiveDateTime,
        kind: Kind,
        pot: Option<usize>,
        wallet_delta: Minor,
        pot_delta: Minor,
        note: &str,
    ) {
        self.wallet += wallet_delta;
        let (pot_id, pot_name) = match pot {
            Some(i) => {
                self.pots[i].balance += pot_delta;
                (Some(self.pots[i].id), Some(self.pots[i].name.clone()))
            }
            None => (None, None),
        };
        self.txns.push(Txn {
            id: self.next_txn_id,
            at,
            kind,
            pot_id,
            pot_name,
            wallet_delta,
            pot_delta,
            note: note.trim().chars().take(80).collect(),
            wallet_after: self.wallet,
        });
        self.next_txn_id += 1;
    }

    fn need_wallet(&self, amount: Minor) -> Result<(), Error> {
        if self.wallet < amount {
            Err(Error::WalletShort)
        } else {
            Ok(())
        }
    }

    pub fn top_up(&mut self, now: NaiveDateTime, amount: Minor) -> Result<(), Error> {
        check_amount(amount)?;
        if amount > MAX_TOP_UP {
            return Err(Error::Invalid(
                "A demo top-up can add at most 5,000,000 at a time".into(),
            ));
        }
        if self.wallet + amount > MAX_AMOUNT {
            return Err(Error::TooLarge);
        }
        self.post(now, Kind::TopUp, None, amount, 0, "Demo money added");
        Ok(())
    }

    fn check_fields(f: &PotFields, today: NaiveDate) -> Result<PotFields, Error> {
        let name: String = f.name.trim().chars().take(40).collect();
        if name.is_empty() {
            return Err(Error::Invalid("Give the pot a name".into()));
        }
        if f.target < 0 || f.target > MAX_AMOUNT {
            return Err(Error::Invalid("That target is out of range".into()));
        }
        if f.rate_bps > MAX_RATE_BPS {
            return Err(Error::Invalid(
                "Demo interest can be at most 30% a year".into(),
            ));
        }
        if f.target_date.is_some_and(|d| d <= today) {
            return Err(Error::Invalid(
                "The target date has to be in the future".into(),
            ));
        }
        if f.locked_until
            .is_some_and(|d| d > today + Duration::days(5 * 366))
        {
            return Err(Error::Invalid("A lock can be at most 5 years".into()));
        }
        let emoji = f.emoji.trim().chars().take(4).collect::<String>();
        let color = if COLORS.contains(&f.color.as_str()) {
            f.color.clone()
        } else {
            "mint".into()
        };
        Ok(PotFields {
            name,
            emoji: if emoji.is_empty() {
                "🐷".into()
            } else {
                emoji
            },
            color,
            target: f.target,
            // A lock in the past means "no lock".
            locked_until: f.locked_until.filter(|d| *d > today),
            target_date: f.target_date,
            rate_bps: f.rate_bps,
        })
    }

    pub fn create_pot(&mut self, now: NaiveDateTime, f: &PotFields) -> Result<i64, Error> {
        let today = now.date();
        if self.pots.len() >= 30 {
            return Err(Error::Invalid("The demo allows up to 30 pots".into()));
        }
        let f = Self::check_fields(f, today)?;
        let id = self.next_pot_id;
        self.next_pot_id += 1;
        self.pots.push(Pot {
            id,
            name: f.name,
            emoji: f.emoji,
            color: f.color,
            target: f.target,
            target_date: f.target_date,
            locked_until: f.locked_until,
            rate_bps: f.rate_bps,
            balance: 0,
            interest_earned: 0,
            interest_carry: 0,
            autosave: None,
            created_on: today,
            last_tick: today,
        });
        Ok(id)
    }

    pub fn update_pot(&mut self, now: NaiveDateTime, id: i64, f: &PotFields) -> Result<(), Error> {
        let today = now.date();
        let i = self.pot_index(id)?;
        let old = &self.pots[i];
        // A target date already set may stay even once it has passed.
        let mut f2 = f.clone();
        if f2.target_date.is_some() && f2.target_date == old.target_date {
            f2.target_date = None;
        }
        let mut checked = Self::check_fields(&f2, today)?;
        if f.target_date.is_some() && f.target_date == old.target_date {
            checked.target_date = old.target_date;
        }
        if let Some(current) = old.locked_until.filter(|d| *d > today) {
            if checked.locked_until.is_none_or(|d| d < current) {
                return Err(Error::Invalid(format!(
                    "This pot is locked until {current}; a lock can be made longer but not shorter"
                )));
            }
        }
        let p = &mut self.pots[i];
        p.name = checked.name;
        p.emoji = checked.emoji;
        p.color = checked.color;
        p.target = checked.target;
        p.target_date = checked.target_date;
        p.locked_until = checked.locked_until;
        p.rate_bps = checked.rate_bps;
        Ok(())
    }

    pub fn deposit(
        &mut self,
        now: NaiveDateTime,
        id: i64,
        amount: Minor,
        note: &str,
    ) -> Result<(), Error> {
        check_amount(amount)?;
        let i = self.pot_index(id)?;
        self.need_wallet(amount)?;
        if self.pots[i].balance + amount > MAX_AMOUNT {
            return Err(Error::TooLarge);
        }
        let note = if note.trim().is_empty() {
            "Saved"
        } else {
            note
        };
        self.post(now, Kind::Deposit, Some(i), -amount, amount, note);
        Ok(())
    }

    pub fn withdraw(
        &mut self,
        now: NaiveDateTime,
        id: i64,
        amount: Minor,
        note: &str,
    ) -> Result<(), Error> {
        check_amount(amount)?;
        let i = self.pot_index(id)?;
        let p = &self.pots[i];
        if p.is_locked(now.date()) {
            return Err(Error::Locked(p.locked_until.unwrap()));
        }
        if p.balance < amount {
            return Err(Error::PotShort);
        }
        let note = if note.trim().is_empty() {
            "Moved to wallet"
        } else {
            note
        };
        self.post(now, Kind::Withdraw, Some(i), amount, -amount, note);
        Ok(())
    }

    /// Closes a pot; whatever is in it goes back to the wallet.
    pub fn delete_pot(&mut self, now: NaiveDateTime, id: i64) -> Result<(), Error> {
        let i = self.pot_index(id)?;
        let p = &self.pots[i];
        if p.is_locked(now.date()) && p.balance > 0 {
            return Err(Error::Locked(p.locked_until.unwrap()));
        }
        let balance = p.balance;
        if balance > 0 {
            self.post(
                now,
                Kind::PotClosed,
                Some(i),
                balance,
                -balance,
                "Pot closed, money back to wallet",
            );
        }
        self.pots.remove(i);
        if self.roundup_pot == Some(id) {
            self.roundup_pot = None;
        }
        Ok(())
    }

    /// Turns auto-save on (with `Some`) or off (`None`). `start` is the first day it runs.
    pub fn set_autosave(
        &mut self,
        now: NaiveDateTime,
        id: i64,
        plan: Option<(Minor, Every, NaiveDate)>,
    ) -> Result<(), Error> {
        let i = self.pot_index(id)?;
        let auto = match plan {
            None => None,
            Some((amount, every, start)) => {
                check_amount(amount)?;
                if start < now.date() {
                    return Err(Error::Invalid("Auto-save can't start in the past".into()));
                }
                Some(AutoSave {
                    amount,
                    every,
                    next_on: start,
                    anchor_day: start.day(),
                })
            }
        };
        // A plan that starts today makes its first save right away.
        if let Some(mut a) = auto.clone().filter(|a| a.next_on == now.date()) {
            self.need_wallet(a.amount)?;
            let note = format!("Auto-save ({})", a.every.as_str());
            self.post(now, Kind::AutoSave, Some(i), -a.amount, a.amount, &note);
            a.advance();
            self.pots[i].autosave = Some(a);
        } else {
            self.pots[i].autosave = auto;
        }
        Ok(())
    }

    /// Where spare change goes, and what to round up to.
    pub fn set_roundup(&mut self, pot: Option<i64>, to: Minor) -> Result<(), Error> {
        if let Some(id) = pot {
            self.pot(id)?;
        }
        if ![1_000, 5_000, 10_000, 50_000, 100_000].contains(&to) {
            return Err(Error::Invalid(
                "Round up to 10, 50, 100, 500 or 1,000".into(),
            ));
        }
        self.roundup_pot = pot;
        self.roundup_to = to;
        Ok(())
    }

    /// Pretend card spending. Returns the spare change moved to the round-up
    /// pot (0 if none is set, the amount is already round, or the wallet can't
    /// cover it after the spend).
    pub fn spend(
        &mut self,
        now: NaiveDateTime,
        amount: Minor,
        merchant: &str,
    ) -> Result<Minor, Error> {
        check_amount(amount)?;
        self.need_wallet(amount)?;
        let merchant = if merchant.trim().is_empty() {
            "Demo purchase"
        } else {
            merchant
        };
        self.post(now, Kind::Spend, None, -amount, 0, merchant);
        let Some(pot_id) = self.roundup_pot else {
            return Ok(0);
        };
        let Ok(i) = self.pot_index(pot_id) else {
            return Ok(0);
        };
        let step = self.roundup_to;
        let spare = (step - amount % step) % step;
        if spare == 0 || self.wallet < spare {
            return Ok(0);
        }
        self.post(
            now,
            Kind::RoundUp,
            Some(i),
            -spare,
            spare,
            &format!("Round-up from {}", merchant.trim()),
        );
        Ok(spare)
    }

    pub fn set_currency(&mut self, symbol: &str) -> Result<(), Error> {
        let s: String = symbol.trim().chars().take(4).collect();
        if s.is_empty() {
            return Err(Error::Invalid("Currency symbol can't be empty".into()));
        }
        self.currency = s;
        Ok(())
    }

    /// Brings every pot up to date: runs auto-saves that fell due and pays
    /// each day's demo interest, for every day since the last tick. Safe to
    /// call as often as you like; a day is only ever worked out once.
    pub fn tick(&mut self, now: NaiveDateTime) {
        let today = now.date();
        let morning = NaiveTime::from_hms_opt(8, 0, 0).unwrap();
        for i in 0..self.pots.len() {
            let mut day = self.pots[i]
                .last_tick
                .max(today - Duration::days(MAX_CATCH_UP_DAYS));
            if day >= today {
                continue;
            }
            let mut interest_paid: Minor = 0;
            while day < today {
                day += Duration::days(1);
                // Auto-save first (it may run more than once if it is daily and we're catching up).
                while let Some(auto) = self.pots[i].autosave.clone().filter(|a| a.next_on <= day) {
                    let at = auto.next_on.and_time(morning);
                    if self.wallet >= auto.amount {
                        let note = format!("Auto-save ({})", auto.every.as_str());
                        self.post(
                            at,
                            Kind::AutoSave,
                            Some(i),
                            -auto.amount,
                            auto.amount,
                            &note,
                        );
                    } else {
                        self.post(
                            at,
                            Kind::AutoSaveMissed,
                            Some(i),
                            0,
                            0,
                            "Auto-save skipped: wallet was short",
                        );
                    }
                    self.pots[i].autosave.as_mut().unwrap().advance();
                }
                // Then that day's interest, compounding daily.
                let p = &mut self.pots[i];
                if p.rate_bps > 0 && p.balance > 0 {
                    p.interest_carry += p.balance * p.rate_bps as i64;
                    let whole = p.interest_carry / CARRY_UNIT;
                    p.interest_carry %= CARRY_UNIT;
                    p.balance += whole;
                    p.interest_earned += whole;
                    interest_paid += whole;
                }
            }
            self.pots[i].last_tick = today;
            if interest_paid > 0 {
                // The balance already includes it; record it without moving it twice.
                self.pots[i].balance -= interest_paid;
                let note = format!(
                    "Demo interest at {}% a year",
                    self.pots[i].rate_bps as f64 / 100.0
                );
                self.post(now, Kind::Interest, Some(i), 0, interest_paid, &note);
            }
        }
    }

    /// Fills the account with a few pots and two months of history, so the
    /// app has something to show straight away.
    pub fn seed_sample(&mut self, now: NaiveDateTime) -> Result<(), Error> {
        let today = now.date();
        let start = today - Duration::days(60);
        let at = |d: NaiveDate, h: u32| d.and_hms_opt(h, 0, 0).unwrap();
        // A fresh account: let the welcome money date from the start of the sample.
        if self.pots.is_empty() && self.txns.len() == 1 {
            self.txns[0].at = at(start, 8);
        }
        // Make sure the wallet can carry the sample.
        if self.wallet < 600_000 * 100 {
            self.post(
                at(start, 9),
                Kind::TopUp,
                None,
                600_000 * 100,
                0,
                "Demo money added",
            );
        }
        let mk = |name: &str,
                  emoji: &str,
                  color: &str,
                  target: Minor,
                  date: Option<NaiveDate>,
                  lock: Option<NaiveDate>,
                  rate: u32| PotFields {
            name: name.into(),
            emoji: emoji.into(),
            color: color.into(),
            target: target * 100,
            target_date: date,
            locked_until: lock,
            rate_bps: rate,
        };
        let pots = [
            mk("Rainy day fund", "☔", "sky", 300_000, None, None, 800),
            mk(
                "New laptop",
                "💻",
                "grape",
                650_000,
                Some(today + Duration::days(150)),
                None,
                0,
            ),
            mk(
                "Holiday",
                "✈️",
                "sun",
                400_000,
                Some(today + Duration::days(200)),
                Some(today + Duration::days(90)),
                1_200,
            ),
        ];
        let mut ids = Vec::new();
        for f in &pots {
            // Created in the past (the checks are run against that day).
            let id = self.create_pot(at(start, 9), f)?;
            ids.push(id);
        }
        self.deposit(at(start, 10), ids[0], 80_000 * 100, "First save")?;
        self.deposit(at(start, 10), ids[1], 120_000 * 100, "First save")?;
        self.deposit(
            at(start + Duration::days(3), 18),
            ids[2],
            50_000 * 100,
            "First save",
        )?;
        let next_monday =
            start + Duration::days((7 - start.weekday().num_days_from_monday() as i64) % 7);
        for (i, id) in ids.iter().enumerate() {
            let p = self.pot_index(*id)?;
            match i {
                1 => {
                    self.pots[p].autosave = Some(AutoSave {
                        amount: 15_000 * 100,
                        every: Every::Weekly,
                        next_on: next_monday,
                        anchor_day: next_monday.day(),
                    })
                }
                2 => {
                    let d = start + Duration::days(14);
                    self.pots[p].autosave = Some(AutoSave {
                        amount: 25_000 * 100,
                        every: Every::Monthly,
                        next_on: d,
                        anchor_day: d.day(),
                    })
                }
                _ => {}
            }
        }
        self.roundup_pot = Some(ids[0]);
        // Walk forward through the 60 days, with some spending on the way.
        let spends = [
            (5, 4_350, "Groceries"),
            (12, 1_200, "Bus fare"),
            (19, 7_850, "Phone data"),
            (26, 2_730, "Lunch"),
            (33, 15_499, "Shoes"),
            (41, 3_100, "Lunch"),
            (48, 9_960, "Groceries"),
            (55, 2_250, "Cinema"),
        ];
        for (day, naira, what) in spends {
            let d = start + Duration::days(day);
            self.tick(at(d, 12));
            self.spend(at(d, 13), naira * 100, what)?;
        }
        self.tick(now);
        // Keep history in time order, with the running wallet figure to match.
        self.txns.sort_by_key(|t| (t.at, t.id));
        let mut running = 0;
        for (i, t) in self.txns.iter_mut().enumerate() {
            running += t.wallet_delta;
            t.wallet_after = running;
            t.id = i as i64 + 1;
        }
        self.next_txn_id = self.txns.len() as i64 + 1;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(y: i32, m: u32, d: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(y, m, d)
            .unwrap()
            .and_hms_opt(12, 0, 0)
            .unwrap()
    }

    fn pot(name: &str) -> PotFields {
        PotFields {
            name: name.into(),
            target: 100_000_00,
            ..Default::default()
        }
    }

    fn balanced(l: &Ledger) -> bool {
        let from_txns: Minor = l.txns.iter().map(|t| t.wallet_delta + t.pot_delta).sum();
        from_txns == l.wallet + l.total_saved()
    }

    #[test]
    fn new_account_has_welcome_money() {
        let l = Ledger::new(t(2026, 12, 12));
        assert_eq!(l.wallet, WELCOME_MONEY);
        assert_eq!(l.txns.len(), 1);
        assert!(balanced(&l));
    }

    #[test]
    fn save_and_take_out() {
        let now = t(2026, 12, 12);
        let mut l = Ledger::new(now);
        let id = l.create_pot(now, &pot("Laptop")).unwrap();
        l.deposit(now, id, 50_000_00, "").unwrap();
        assert_eq!(l.wallet, WELCOME_MONEY - 50_000_00);
        assert_eq!(l.pot(id).unwrap().balance, 50_000_00);
        l.withdraw(now, id, 20_000_00, "").unwrap();
        assert_eq!(l.pot(id).unwrap().balance, 30_000_00);
        assert_eq!(l.withdraw(now, id, 40_000_00, ""), Err(Error::PotShort));
        assert_eq!(
            l.deposit(now, id, WELCOME_MONEY, ""),
            Err(Error::WalletShort)
        );
        assert_eq!(l.deposit(now, 99, 1, ""), Err(Error::NoSuchPot(99)));
        assert!(balanced(&l));
    }

    #[test]
    fn refused_actions_change_nothing() {
        let now = t(2026, 12, 12);
        let mut l = Ledger::new(now);
        let id = l.create_pot(now, &pot("Laptop")).unwrap();
        let before = l.clone();
        assert!(l.deposit(now, id, 0, "").is_err());
        assert!(l.deposit(now, id, -5, "").is_err());
        assert!(l.withdraw(now, id, 1, "").is_err());
        assert!(l.spend(now, WELCOME_MONEY + 1, "x").is_err());
        assert_eq!(l, before);
    }

    #[test]
    fn locked_pot_refuses_withdrawals_until_the_day() {
        let now = t(2026, 12, 12);
        let mut l = Ledger::new(now);
        let f = PotFields {
            locked_until: Some(now.date() + Duration::days(30)),
            ..pot("Rent")
        };
        let id = l.create_pot(now, &f).unwrap();
        l.deposit(now, id, 10_000_00, "").unwrap();
        assert!(matches!(
            l.withdraw(now, id, 1_00, ""),
            Err(Error::Locked(_))
        ));
        assert!(matches!(l.delete_pot(now, id), Err(Error::Locked(_))));
        // Shortening the lock is refused, extending is fine.
        let shorter = PotFields {
            locked_until: Some(now.date() + Duration::days(5)),
            ..f.clone()
        };
        assert!(l.update_pot(now, id, &shorter).is_err());
        let removed = PotFields {
            locked_until: None,
            ..f.clone()
        };
        assert!(l.update_pot(now, id, &removed).is_err());
        let longer = PotFields {
            locked_until: Some(now.date() + Duration::days(60)),
            ..f.clone()
        };
        l.update_pot(now, id, &longer).unwrap();
        let later = t(2027, 2, 11);
        l.withdraw(later, id, 1_00, "").unwrap();
    }

    #[test]
    fn closing_a_pot_returns_its_money() {
        let now = t(2026, 12, 12);
        let mut l = Ledger::new(now);
        let id = l.create_pot(now, &pot("Old")).unwrap();
        l.deposit(now, id, 12_345_67, "").unwrap();
        l.set_roundup(Some(id), 10_000).unwrap();
        l.delete_pot(now, id).unwrap();
        assert_eq!(l.wallet, WELCOME_MONEY);
        assert!(l.pots.is_empty());
        assert_eq!(l.roundup_pot, None);
        assert_eq!(l.txns.last().unwrap().kind, Kind::PotClosed);
        assert!(balanced(&l));
    }

    #[test]
    fn spending_rounds_up_into_a_pot() {
        let now = t(2026, 12, 12);
        let mut l = Ledger::new(now);
        let id = l.create_pot(now, &pot("Change jar")).unwrap();
        assert_eq!(l.spend(now, 2_730_00, "Lunch").unwrap(), 0); // no round-up pot yet
        l.set_roundup(Some(id), 10_000).unwrap();
        assert_eq!(l.spend(now, 2_730_00, "Lunch").unwrap(), 70_00);
        assert_eq!(l.spend(now, 2_800_00, "Lunch").unwrap(), 0); // already round
        assert_eq!(l.spend(now, 1_234_56, "Snack").unwrap(), 65_44);
        assert_eq!(l.pot(id).unwrap().balance, 135_44);
        assert!(l.set_roundup(Some(id), 7_00).is_err());
        assert!(balanced(&l));
    }

    #[test]
    fn weekly_autosave_catches_up_once() {
        let start = t(2026, 12, 1);
        let mut l = Ledger::new(start);
        let id = l.create_pot(start, &pot("Car")).unwrap();
        l.set_autosave(
            start,
            id,
            Some((5_000_00, Every::Weekly, start.date() + Duration::days(1))),
        )
        .unwrap();
        // App opened 3 weeks later: runs on Dec 2, 9, 16.
        let later = t(2026, 12, 21);
        l.tick(later);
        l.tick(later); // a second tick the same day changes nothing
        assert_eq!(l.pot(id).unwrap().balance, 15_000_00);
        let runs: Vec<_> = l
            .txns
            .iter()
            .filter(|t| t.kind == Kind::AutoSave)
            .map(|t| t.at.date())
            .collect();
        assert_eq!(
            runs,
            ["2026-12-02", "2026-12-09", "2026-12-16"].map(|s| s.parse::<NaiveDate>().unwrap())
        );
        assert_eq!(
            l.pot(id)
                .unwrap()
                .autosave
                .as_ref()
                .unwrap()
                .next_on
                .to_string(),
            "2026-12-23"
        );
        assert!(balanced(&l));
    }

    #[test]
    fn autosave_starting_today_runs_today() {
        let now = t(2026, 12, 12);
        let mut l = Ledger::new(now);
        let id = l.create_pot(now, &pot("Now")).unwrap();
        l.set_autosave(now, id, Some((1_000_00, Every::Daily, now.date())))
            .unwrap();
        l.tick(now);
        assert_eq!(l.pot(id).unwrap().balance, 1_000_00);
        l.tick(now);
        assert_eq!(l.pot(id).unwrap().balance, 1_000_00);
    }

    #[test]
    fn autosave_is_skipped_when_the_wallet_is_short() {
        let start = t(2026, 12, 1);
        let mut l = Ledger::new(start);
        let id = l.create_pot(start, &pot("Big")).unwrap();
        l.set_autosave(
            start,
            id,
            Some((200_000_00, Every::Daily, start.date() + Duration::days(1))),
        )
        .unwrap();
        l.tick(t(2026, 12, 3));
        assert_eq!(l.pot(id).unwrap().balance, 200_000_00);
        assert_eq!(
            l.txns
                .iter()
                .filter(|t| t.kind == Kind::AutoSaveMissed)
                .count(),
            1
        );
        assert!(balanced(&l));
    }

    #[test]
    fn monthly_autosave_keeps_its_day() {
        let mut a = AutoSave {
            amount: 1,
            every: Every::Monthly,
            next_on: "2027-01-31".parse().unwrap(),
            anchor_day: 31,
        };
        a.advance();
        assert_eq!(a.next_on.to_string(), "2027-02-28");
        a.advance();
        assert_eq!(a.next_on.to_string(), "2027-03-31");
        a.next_on = "2027-12-31".parse().unwrap();
        a.advance();
        assert_eq!(a.next_on.to_string(), "2028-01-31");
    }

    #[test]
    fn demo_interest_compounds_daily() {
        let start = t(2026, 1, 1);
        let mut l = Ledger::new(start);
        l.top_up(start, 1_000_000_00).unwrap();
        let f = PotFields {
            rate_bps: 1_000,
            ..pot("Grow")
        };
        let id = l.create_pot(start, &f).unwrap();
        l.deposit(start, id, 1_000_000_00, "").unwrap();
        l.tick(t(2027, 1, 1)); // 365 days at 10%
        let p = l.pot(id).unwrap();
        // 1,000,000 * (1 + 0.1/365)^365 ≈ 1,105,155.
        assert!(
            (1_105_100_00..1_105_200_00).contains(&p.balance),
            "{}",
            p.balance
        );
        assert_eq!(p.interest_earned, p.balance - 1_000_000_00);
        assert!(balanced(&l));
    }

    #[test]
    fn checks_new_pot_fields() {
        let now = t(2026, 12, 12);
        let mut l = Ledger::new(now);
        assert!(l.create_pot(now, &pot("  ")).is_err());
        assert!(l
            .create_pot(
                now,
                &PotFields {
                    rate_bps: 5_000,
                    ..pot("x")
                }
            )
            .is_err());
        assert!(l
            .create_pot(
                now,
                &PotFields {
                    target_date: Some(now.date()),
                    ..pot("x")
                }
            )
            .is_err());
        let id = l
            .create_pot(
                now,
                &PotFields {
                    color: "neon".into(),
                    ..pot("x")
                },
            )
            .unwrap();
        assert_eq!(l.pot(id).unwrap().color, "mint");
        assert_eq!(l.pot(id).unwrap().emoji, "🐷");
    }

    #[test]
    fn sample_data_is_consistent() {
        let now = t(2026, 12, 12);
        let mut l = Ledger::new(now);
        l.seed_sample(now).unwrap();
        assert_eq!(l.pots.len(), 3);
        assert!(l.txns.iter().any(|t| t.kind == Kind::AutoSave));
        assert!(l.txns.iter().any(|t| t.kind == Kind::RoundUp));
        assert!(l.txns.iter().any(|t| t.kind == Kind::Interest));
        assert!(l.txns.windows(2).all(|w| w[0].at <= w[1].at));
        assert!(l.wallet > 0);
        assert!(balanced(&l));
    }
}
