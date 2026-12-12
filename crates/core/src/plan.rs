//! "How am I doing?" for one pot: progress, what's left, how much a week it
//! takes to make the target date, and when auto-save alone gets there.

use chrono::{Duration, Months, NaiveDate};
use serde::Serialize;

use crate::ledger::{Every, Pot};
use crate::money::{format, Minor};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Plan {
    /// 0–100.
    pub progress: f64,
    pub remaining: Minor,
    pub reached: bool,
    pub days_left: Option<i64>,
    /// Needed each week from now to make the target date.
    pub per_week_needed: Option<Minor>,
    /// Compared with an even pace from the day the pot was made.
    pub on_track: Option<bool>,
    /// When auto-save alone reaches the target (interest not counted).
    pub autosave_finish: Option<NaiveDate>,
    /// One line for the screen.
    pub summary: String,
}

fn ceil_div(a: i64, b: i64) -> i64 {
    (a + b - 1) / b
}

pub fn plan(p: &Pot, today: NaiveDate, symbol: &str) -> Plan {
    let money = |m: Minor| format(m, symbol);
    let mut out = Plan {
        progress: 0.0,
        remaining: 0,
        reached: false,
        days_left: None,
        per_week_needed: None,
        on_track: None,
        autosave_finish: None,
        summary: String::new(),
    };
    if p.target <= 0 {
        out.summary = match &p.autosave {
            Some(a) => format!(
                "No target. Saving {} {}.",
                money(a.amount),
                a.every.as_str()
            ),
            None => "No target set, save whenever you like.".into(),
        };
        return out;
    }
    out.progress = (p.balance as f64 / p.target as f64 * 100.0).clamp(0.0, 100.0);
    out.remaining = (p.target - p.balance).max(0);
    if out.remaining == 0 {
        out.reached = true;
        out.progress = 100.0;
        out.summary = "Target reached. Well done!".into();
        return out;
    }
    if let Some(a) = &p.autosave {
        let runs = ceil_div(out.remaining, a.amount);
        out.autosave_finish = Some(match a.every {
            Every::Daily => a.next_on + Duration::days(runs - 1),
            Every::Weekly => a.next_on + Duration::days(7 * (runs - 1)),
            Every::Monthly => a
                .next_on
                .checked_add_months(Months::new((runs - 1).min(1200) as u32))
                .unwrap_or(a.next_on),
        });
    }
    if let Some(date) = p.target_date {
        let left = (date - today).num_days();
        out.days_left = Some(left);
        if left <= 0 {
            out.on_track = Some(false);
            out.summary = format!("Target date has passed, {} to go.", money(out.remaining));
            return out;
        }
        let total = (date - p.created_on).num_days().max(1);
        let elapsed = (today - p.created_on).num_days().clamp(0, total);
        let expected = (p.target as i128 * elapsed as i128 / total as i128) as i64;
        out.on_track = Some(p.balance * 100 >= expected * 95);
        let per_week = ceil_div(out.remaining * 7, left).max(1);
        out.per_week_needed = Some(per_week);
        let pace = match out.autosave_finish {
            Some(f) if f <= date => "Auto-save gets you there in time.".to_string(),
            _ if out.on_track == Some(true) => "You're on track.".to_string(),
            _ => "You're a little behind.".to_string(),
        };
        out.summary = format!(
            "Save {} a week to reach {} by {}. {}",
            money(round_up_to_unit(per_week)),
            money(p.target),
            date.format("%-d %b %Y"),
            pace
        );
    } else if let Some(f) = out.autosave_finish {
        out.summary = format!(
            "{} to go. At this auto-save you'll get there around {}.",
            money(out.remaining),
            f.format("%-d %b %Y")
        );
    } else {
        out.summary = format!("{} to go.", money(out.remaining));
    }
    out
}

/// Plans read better in whole units: ₦2,143 rather than ₦2,142.86.
fn round_up_to_unit(m: Minor) -> Minor {
    ceil_div(m, 100) * 100
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ledger::AutoSave;

    fn d(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    fn pot(balance: Minor, target: Minor) -> Pot {
        Pot {
            id: 1,
            name: "x".into(),
            emoji: "🐷".into(),
            color: "mint".into(),
            target,
            target_date: None,
            locked_until: None,
            rate_bps: 0,
            balance,
            interest_earned: 0,
            interest_carry: 0,
            autosave: None,
            created_on: d("2026-12-01"),
            last_tick: d("2026-12-01"),
        }
    }

    #[test]
    fn weekly_amount_to_make_the_date() {
        let mut p = pot(10_000_00, 80_000_00);
        p.target_date = Some(d("2027-01-12")); // 4 weeks from today
        let pl = plan(&p, d("2026-12-15"), "₦");
        assert_eq!(pl.remaining, 70_000_00);
        assert_eq!(pl.days_left, Some(28));
        assert_eq!(pl.per_week_needed, Some(17_500_00));
        assert!((pl.progress - 12.5).abs() < 1e-9);
        assert!(
            pl.summary
                .starts_with("Save ₦17,500 a week to reach ₦80,000 by 12 Jan 2027."),
            "{}",
            pl.summary
        );
    }

    #[test]
    fn autosave_finish_date() {
        let mut p = pot(0, 30_000_00);
        p.autosave = Some(AutoSave {
            amount: 10_000_00,
            every: Every::Weekly,
            next_on: d("2026-12-14"),
            anchor_day: 14,
        });
        let pl = plan(&p, d("2026-12-12"), "₦");
        assert_eq!(pl.autosave_finish, Some(d("2026-12-28")));
        p.autosave = Some(AutoSave {
            amount: 7_000_00,
            every: Every::Monthly,
            next_on: d("2027-01-31"),
            anchor_day: 31,
        });
        assert_eq!(
            plan(&p, d("2026-12-12"), "₦").autosave_finish,
            Some(d("2027-05-31"))
        );
    }

    #[test]
    fn reached_and_no_target() {
        assert!(plan(&pot(5, 5), d("2026-12-12"), "₦").reached);
        let none = plan(&pot(5, 0), d("2026-12-12"), "₦");
        assert!(!none.reached);
        assert_eq!(none.progress, 0.0);
    }

    #[test]
    fn behind_or_on_track() {
        let mut p = pot(10_000_00, 100_000_00);
        p.target_date = Some(d("2027-01-10")); // 40 days after creation
                                               // Half way through the time with only 10% saved: behind.
        assert_eq!(plan(&p, d("2026-12-21"), "₦").on_track, Some(false));
        p.balance = 60_000_00;
        assert_eq!(plan(&p, d("2026-12-21"), "₦").on_track, Some(true));
    }
}
