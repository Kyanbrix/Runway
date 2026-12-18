//! Money is stored as `i64` hundredths of the currency unit ("cents") so sums
//! never pick up floating-point drift.

use std::fmt;

/// How money is shown. Runway works in Philippine pesos only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Currency {
    pub code: &'static str,
    pub symbol: &'static str,
    pub name: &'static str,
}

pub const PESO: Currency = Currency {
    code: "PHP",
    symbol: "₱",
    name: "Philippine peso",
};

impl Currency {
    /// Full amount with symbol and grouping, e.g. `₱12,345.60` or `-₱4.00`.
    pub fn format(&self, cents: i64) -> String {
        let sign = if cents < 0 { "-" } else { "" };
        let abs = cents.unsigned_abs();
        format!("{sign}{}{}.{:02}", self.symbol, group_thousands(abs / 100), abs % 100)
    }

    /// Whole units only (rounded), for headline figures and axis ticks.
    pub fn format_whole(&self, cents: i64) -> String {
        let sign = if cents < 0 { "-" } else { "" };
        let rounded = (cents.unsigned_abs() + 50) / 100;
        format!("{sign}{}{}", self.symbol, group_thousands(rounded))
    }

    /// Short form for tight spaces: `₱950`, `₱12.4K`, `₱1.2M`.
    pub fn format_compact(&self, cents: i64) -> String {
        let sign = if cents < 0 { "-" } else { "" };
        let units = cents.unsigned_abs() as f64 / 100.0;
        let body = if units >= 1_000_000.0 {
            trim_decimal(units / 1_000_000.0, "M")
        } else if units >= 10_000.0 {
            trim_decimal(units / 1_000.0, "K")
        } else {
            group_thousands(units.round() as u64)
        };
        format!("{sign}{}{body}", self.symbol)
    }
}

fn trim_decimal(v: f64, suffix: &str) -> String {
    let s = format!("{:.1}", v);
    let s = s.strip_suffix(".0").unwrap_or(&s);
    format!("{s}{suffix}")
}

fn group_thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AmountError {
    Empty,
    Invalid,
    Negative,
    TooManyDecimals,
    TooLarge,
}

impl fmt::Display for AmountError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            AmountError::Empty => "Enter an amount.",
            AmountError::Invalid => "Use numbers only, like 1250 or 1,250.50.",
            AmountError::Negative => "Amounts must be above zero.",
            AmountError::TooManyDecimals => "Use at most two decimal places.",
            AmountError::TooLarge => "That amount is too large.",
        })
    }
}

/// Parses user input such as `1,250.5`, `₱ 300`, or `.75` into cents.
pub fn parse_amount(input: &str) -> Result<i64, AmountError> {
    let cleaned: String = input
        .chars()
        .filter(|c| !c.is_whitespace() && *c != ',' && *c != '_')
        .skip_while(|c| !c.is_ascii_digit() && *c != '.' && *c != '-')
        .collect();
    if cleaned.is_empty() {
        return Err(if input.trim().is_empty() {
            AmountError::Empty
        } else {
            AmountError::Invalid
        });
    }
    if cleaned.starts_with('-') {
        return Err(AmountError::Negative);
    }
    let (whole, frac) = match cleaned.split_once('.') {
        Some((w, f)) => (w, f),
        None => (cleaned.as_str(), ""),
    };
    if whole.is_empty() && frac.is_empty() {
        return Err(AmountError::Invalid);
    }
    if !whole.chars().all(|c| c.is_ascii_digit()) || !frac.chars().all(|c| c.is_ascii_digit()) {
        return Err(AmountError::Invalid);
    }
    if frac.len() > 2 {
        return Err(AmountError::TooManyDecimals);
    }
    if whole.len() > 13 {
        return Err(AmountError::TooLarge);
    }
    let whole: i64 = if whole.is_empty() {
        0
    } else {
        whole.parse().map_err(|_| AmountError::Invalid)?
    };
    let frac: i64 = match frac.len() {
        0 => 0,
        1 => frac.parse::<i64>().map_err(|_| AmountError::Invalid)? * 10,
        _ => frac.parse().map_err(|_| AmountError::Invalid)?,
    };
    Ok(whole * 100 + frac)
}

/// Renders cents back into an editable string without symbol or grouping.
pub fn cents_to_input(cents: i64) -> String {
    if cents % 100 == 0 {
        format!("{}", cents / 100)
    } else {
        format!("{}.{:02}", cents / 100, (cents % 100).abs())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_common_inputs() {
        assert_eq!(parse_amount("1250"), Ok(125_000));
        assert_eq!(parse_amount("1,250.5"), Ok(125_050));
        assert_eq!(parse_amount(" ₱ 300.25 "), Ok(30_025));
        assert_eq!(parse_amount(".75"), Ok(75));
        assert_eq!(parse_amount("12."), Ok(1_200));
    }

    #[test]
    fn rejects_bad_inputs() {
        assert_eq!(parse_amount(""), Err(AmountError::Empty));
        assert_eq!(parse_amount("abc"), Err(AmountError::Invalid));
        assert_eq!(parse_amount("1.2.3"), Err(AmountError::Invalid));
        assert_eq!(parse_amount("-5"), Err(AmountError::Negative));
        assert_eq!(parse_amount("1.234"), Err(AmountError::TooManyDecimals));
        assert_eq!(parse_amount("."), Err(AmountError::Invalid));
    }

    #[test]
    fn formats_with_grouping() {
        assert_eq!(PESO.format(1_234_560), "₱12,345.60");
        assert_eq!(PESO.format(-400), "-₱4.00");
        assert_eq!(PESO.format(0), "₱0.00");
        assert_eq!(PESO.format_whole(1_234_560), "₱12,346");
    }

    #[test]
    fn formats_compact() {
        assert_eq!(PESO.format_compact(95_000), "₱950");
        assert_eq!(PESO.format_compact(1_240_000), "₱12.4K");
        assert_eq!(PESO.format_compact(2_000_000), "₱20K");
        assert_eq!(PESO.format_compact(120_000_000), "₱1.2M");
    }

    #[test]
    fn input_round_trip() {
        for c in [0, 5, 100, 12_345, 99_999_999] {
            assert_eq!(parse_amount(&cents_to_input(c)), Ok(c));
        }
    }
}
