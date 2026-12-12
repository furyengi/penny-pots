//! Money is kept as whole minor units (kobo, cents…) in an `i64`, never as a
//! float, so sums are exact. 1 unit of the currency = 100 minor units.

use crate::Error;

/// An amount in minor units (for naira: kobo).
pub type Minor = i64;

/// Largest single amount the demo accepts: 100,000,000.00.
pub const MAX_AMOUNT: Minor = 100_000_000 * 100;

/// Reads what a person types: "2500", "2,500.5", "₦ 2,500.50", "1e3" is refused.
pub fn parse_amount(input: &str) -> Result<Minor, Error> {
    let cleaned: String = input
        .chars()
        .filter(|c| !c.is_whitespace() && *c != ',' && *c != '_')
        .skip_while(|c| !c.is_ascii_digit() && *c != '.' && *c != '-')
        .collect();
    if cleaned.is_empty() {
        return Err(Error::BadAmount(input.trim().to_string()));
    }
    if cleaned.starts_with('-') {
        return Err(Error::NotPositive);
    }
    let (whole, frac) = match cleaned.split_once('.') {
        Some((w, f)) => (w, f),
        None => (cleaned.as_str(), ""),
    };
    let digits_ok = |s: &str| s.chars().all(|c| c.is_ascii_digit());
    if !digits_ok(whole)
        || !digits_ok(frac)
        || frac.len() > 2
        || (whole.is_empty() && frac.is_empty())
    {
        return Err(Error::BadAmount(input.trim().to_string()));
    }
    if whole.len() > 12 {
        return Err(Error::TooLarge);
    }
    let whole: i64 = if whole.is_empty() {
        0
    } else {
        whole.parse().map_err(|_| Error::TooLarge)?
    };
    let frac: i64 = match frac.len() {
        0 => 0,
        1 => frac.parse::<i64>().unwrap() * 10,
        _ => frac.parse().unwrap(),
    };
    let amount = whole * 100 + frac;
    check_amount(amount)?;
    Ok(amount)
}

/// Every money move goes through this.
pub fn check_amount(amount: Minor) -> Result<(), Error> {
    if amount <= 0 {
        Err(Error::NotPositive)
    } else if amount > MAX_AMOUNT {
        Err(Error::TooLarge)
    } else {
        Ok(())
    }
}

/// "₦1,234,567.89"; whole amounts drop the ".00".
pub fn format(amount: Minor, symbol: &str) -> String {
    let sign = if amount < 0 { "-" } else { "" };
    let abs = amount.unsigned_abs();
    let whole = (abs / 100).to_string();
    let mut grouped = String::new();
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(c);
    }
    let frac = abs % 100;
    if frac == 0 {
        format!("{sign}{symbol}{grouped}")
    } else {
        format!("{sign}{symbol}{grouped}.{frac:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_what_people_type() {
        assert_eq!(parse_amount("2500").unwrap(), 250_000);
        assert_eq!(parse_amount("2,500.5").unwrap(), 250_050);
        assert_eq!(parse_amount("₦ 2,500.50").unwrap(), 250_050);
        assert_eq!(parse_amount(".75").unwrap(), 75);
        assert_eq!(parse_amount("-5"), Err(Error::NotPositive));
        assert_eq!(parse_amount("0"), Err(Error::NotPositive));
        assert!(matches!(parse_amount("12.345"), Err(Error::BadAmount(_))));
        assert!(matches!(parse_amount("abc"), Err(Error::BadAmount(_))));
        assert!(matches!(parse_amount("1e3"), Err(Error::BadAmount(_))));
        assert_eq!(parse_amount("999999999999999"), Err(Error::TooLarge));
    }

    #[test]
    fn formats_with_commas() {
        assert_eq!(format(123_456_789, "₦"), "₦1,234,567.89");
        assert_eq!(format(100_000, "₦"), "₦1,000");
        assert_eq!(format(5, "$"), "$0.05");
        assert_eq!(format(-250_000, "₦"), "-₦2,500");
    }
}
