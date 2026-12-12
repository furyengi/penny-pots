//! Penny Pots: a savings app that runs on demo money only. Nothing here
//! talks to a bank, a card network or the internet; every balance is pretend.

// Tests write amounts as naira_kobo (50_000_00 = ₦50,000.00).
#![cfg_attr(test, allow(clippy::inconsistent_digit_grouping))]

/// Version of the commands the screens can call (see `api`). Raise it when a
/// screen update starts using a command that older apps don't have, so those
/// apps keep their current screens instead of loading ones they can't run.
pub const API_VERSION: u32 = 1;

pub mod api;
pub mod ledger;
pub mod money;
pub mod plan;
pub mod store;

pub use ledger::{Every, Kind, Ledger, Pot, PotFields, Txn};
pub use money::Minor;
pub use store::Store;

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum Error {
    #[error("Enter an amount more than zero")]
    NotPositive,
    #[error("That amount is too large for the demo")]
    TooLarge,
    #[error("'{0}' isn't an amount")]
    BadAmount(String),
    #[error("Not enough demo money in your wallet")]
    WalletShort,
    #[error("There isn't that much in this pot")]
    PotShort,
    #[error("This pot is locked until {0}")]
    Locked(chrono::NaiveDate),
    #[error("That pot doesn't exist")]
    NoSuchPot(i64),
    #[error("{0}")]
    Invalid(String),
    #[error("Couldn't save: {0}")]
    Storage(String),
}
