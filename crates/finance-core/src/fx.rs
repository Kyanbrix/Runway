//! Exchange rates for the Currency page: the currencies it offers, reading the
//! two free rate sources, cross rates, a bank's markup, formatting, and the
//! cache kept on the device.
//!
//! Frankfurter (European Central Bank reference rates, business days) covers
//! 30 currencies with history, so pairs of those use it for the rate, the date
//! picker and the chart. Everything else comes from open.er-api (daily, ~160
//! currencies, today's rate only), as cross rates through the peso.

use std::collections::BTreeMap;

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const FRANKFURTER: &str = "https://api.frankfurter.dev/v1";
/// Every rate against the peso.
pub const ERAPI_URL: &str = "https://open.er-api.com/v6/latest/PHP";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CurrencyInfo {
    pub code: &'static str,
    pub name: &'static str,
    /// Decimal places amounts are shown with (ISO 4217 minor units).
    pub minor: u8,
    pub symbol: Option<&'static str>,
    /// Flag image name (`assets/flags/{flag}.svg`), a lowercase country code.
    pub flag: Option<&'static str>,
    /// Frankfurter has it, with history.
    pub frankfurter: bool,
}

const fn c(
    code: &'static str,
    name: &'static str,
    minor: u8,
    symbol: Option<&'static str>,
    flag: &'static str,
    frankfurter: bool,
) -> CurrencyInfo {
    CurrencyInfo { code, name, minor, symbol, flag: Some(flag), frankfurter }
}

/// The currencies the page offers: the peso and the most used first, then the
/// rest of Frankfurter's, then ones only open.er-api has.
pub static CURRENCIES: &[CurrencyInfo] = &[
    c("PHP", "Philippine peso", 2, Some("₱"), "ph", true),
    c("USD", "US dollar", 2, Some("$"), "us", true),
    c("EUR", "Euro", 2, Some("€"), "eu", true),
    c("JPY", "Japanese yen", 0, Some("¥"), "jp", true),
    c("GBP", "British pound", 2, Some("£"), "gb", true),
    c("SGD", "Singapore dollar", 2, None, "sg", true),
    c("HKD", "Hong Kong dollar", 2, None, "hk", true),
    c("KRW", "South Korean won", 0, Some("₩"), "kr", true),
    c("AUD", "Australian dollar", 2, None, "au", true),
    c("CAD", "Canadian dollar", 2, None, "ca", true),
    c("CNY", "Chinese yuan", 2, None, "cn", true),
    c("CHF", "Swiss franc", 2, None, "ch", true),
    c("NZD", "New Zealand dollar", 2, None, "nz", true),
    c("THB", "Thai baht", 2, Some("฿"), "th", true),
    c("MYR", "Malaysian ringgit", 2, None, "my", true),
    c("IDR", "Indonesian rupiah", 0, None, "id", true),
    c("INR", "Indian rupee", 2, Some("₹"), "in", true),
    c("BRL", "Brazilian real", 2, None, "br", true),
    c("CZK", "Czech koruna", 2, None, "cz", true),
    c("DKK", "Danish krone", 2, None, "dk", true),
    c("HUF", "Hungarian forint", 0, None, "hu", true),
    c("ILS", "Israeli shekel", 2, None, "il", true),
    c("ISK", "Icelandic króna", 0, None, "is", true),
    c("MXN", "Mexican peso", 2, None, "mx", true),
    c("NOK", "Norwegian krone", 2, None, "no", true),
    c("PLN", "Polish złoty", 2, None, "pl", true),
    c("RON", "Romanian leu", 2, None, "ro", true),
    c("SEK", "Swedish krona", 2, None, "se", true),
    c("TRY", "Turkish lira", 2, None, "tr", true),
    c("ZAR", "South African rand", 2, None, "za", true),
    c("AED", "UAE dirham", 2, None, "ae", false),
    c("SAR", "Saudi riyal", 2, None, "sa", false),
    c("QAR", "Qatari riyal", 2, None, "qa", false),
    c("KWD", "Kuwaiti dinar", 3, None, "kw", false),
    c("BHD", "Bahraini dinar", 3, None, "bh", false),
    c("OMR", "Omani rial", 3, None, "om", false),
    c("TWD", "New Taiwan dollar", 2, None, "tw", false),
    c("VND", "Vietnamese dong", 0, None, "vn", false),
    c("MOP", "Macanese pataca", 2, None, "mo", false),
    c("BND", "Brunei dollar", 2, None, "bn", false),
];

pub fn currency(code: &str) -> Option<&'static CurrencyInfo> {
    CURRENCIES.iter().find(|c| c.code == code)
}

/// The currency's name, or its code when Runway doesn't know it.
pub fn display_name(code: &str) -> String {
    currency(code).map_or_else(|| code.to_string(), |c| c.name.to_string())
}

/// Where a pair's rate comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// Both currencies have ECB rates: history and past dates too.
    Frankfurter,
    /// Today's rate only, through the peso.
    ErApi,
}

pub fn source_for(from: &str, to: &str) -> Source {
    let ecb = |code: &str| currency(code).is_some_and(|c| c.frankfurter);
    if ecb(from) && ecb(to) { Source::Frankfurter } else { Source::ErApi }
}

/// One day's rate: 1 unit of the base currency in the other.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DayRate {
    pub date: NaiveDate,
    pub rate: f64,
}

/// open.er-api's rates, every one against the peso (PHP = 1).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ErApiRates {
    /// Unix seconds.
    pub updated: i64,
    /// When the source publishes new rates (unix seconds).
    pub next_update: i64,
    pub rates: BTreeMap<String, f64>,
}

impl ErApiRates {
    /// 1 `from` in `to`.
    pub fn rate(&self, from: &str, to: &str) -> Option<f64> {
        let against_peso = |code: &str| if code == "PHP" { Some(1.0) } else { self.rates.get(code).copied() };
        let (f, t) = (against_peso(from)?, against_peso(to)?);
        (f > 0.0).then(|| t / f)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FxError {
    Network(String),
    BadResponse,
}

impl std::fmt::Display for FxError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Can't get rates right now.")
    }
}

pub fn parse_erapi(json: &str) -> Result<ErApiRates, FxError> {
    let v: Value = serde_json::from_str(json).map_err(|_| FxError::BadResponse)?;
    if v["result"] != "success" {
        return Err(FxError::BadResponse);
    }
    let rates: BTreeMap<String, f64> = v["rates"]
        .as_object()
        .ok_or(FxError::BadResponse)?
        .iter()
        .filter_map(|(k, r)| Some((k.clone(), r.as_f64().filter(|r| r.is_finite() && *r > 0.0)?)))
        .collect();
    Ok(ErApiRates {
        updated: v["time_last_update_unix"].as_i64().ok_or(FxError::BadResponse)?,
        next_update: v["time_next_update_unix"].as_i64().ok_or(FxError::BadResponse)?,
        rates,
    })
}

fn rate_in(v: &Value, to: &str) -> Option<f64> {
    v.get(to)?.as_f64().filter(|r| r.is_finite() && *r > 0.0)
}

/// A latest or dated Frankfurter reply, for the rate into `to`.
pub fn parse_frankfurter_day(json: &str, to: &str) -> Result<DayRate, FxError> {
    let v: Value = serde_json::from_str(json).map_err(|_| FxError::BadResponse)?;
    let date = v["date"].as_str().and_then(|d| d.parse().ok()).ok_or(FxError::BadResponse)?;
    let rate = rate_in(&v["rates"], to).ok_or(FxError::BadResponse)?;
    Ok(DayRate { date, rate })
}

/// A Frankfurter time series, oldest first.
pub fn parse_frankfurter_series(json: &str, to: &str) -> Result<Vec<DayRate>, FxError> {
    let v: Value = serde_json::from_str(json).map_err(|_| FxError::BadResponse)?;
    let days = v["rates"].as_object().ok_or(FxError::BadResponse)?;
    let mut points: Vec<DayRate> = days
        .iter()
        .filter_map(|(date, rates)| Some(DayRate { date: date.parse().ok()?, rate: rate_in(rates, to)? }))
        .collect();
    points.sort_by_key(|p| p.date);
    Ok(points)
}

pub fn frankfurter_latest_url(from: &str, to: &str) -> String {
    format!("{FRANKFURTER}/latest?base={from}&symbols={to}")
}

pub fn frankfurter_day_url(from: &str, to: &str, date: NaiveDate) -> String {
    format!("{FRANKFURTER}/{date}?base={from}&symbols={to}")
}

pub fn frankfurter_series_url(from: &str, to: &str, start: NaiveDate, end: NaiveDate) -> String {
    format!("{FRANKFURTER}/{start}..{end}?base={from}&symbols={to}")
}

/// What's typed in an amount box: commas and spaces are ignored. `None` for
/// anything that isn't a plain non-negative number.
pub fn parse_amount_input(s: &str) -> Option<f64> {
    let clean: String = s.chars().filter(|c| *c != ',' && !c.is_whitespace()).collect();
    if !clean.chars().all(|c| c.is_ascii_digit() || c == '.') {
        return None;
    }
    clean.parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0.0)
}

fn minor_units(code: &str) -> usize {
    currency(code).map_or(2, |c| c.minor as usize)
}

/// "1234567.89" → "1,234,567.89".
fn group_thousands(digits: &str) -> String {
    let (int, frac) = digits.split_once('.').map_or((digits, None), |(i, f)| (i, Some(f)));
    let mut out = String::new();
    for (i, ch) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    if let Some(frac) = frac {
        out.push('.');
        out.push_str(frac);
    }
    out
}

/// "₱3,143.06", "¥12,346", "AED 120.50".
pub fn format_amount(code: &str, amount: f64) -> String {
    let sign = if amount < 0.0 { "-" } else { "" };
    let digits = group_thousands(&format_input(code, amount.abs()));
    match currency(code).and_then(|c| c.symbol) {
        Some(symbol) => format!("{sign}{symbol}{digits}"),
        None => format!("{sign}{code} {digits}"),
    }
}

/// The digits to put back in an amount box: "1234.50", "12346".
pub fn format_input(code: &str, amount: f64) -> String {
    format!("{:.*}", minor_units(code), amount)
}

/// A converted amount for the other box: digits grouped, no symbol, and
/// still something `parse_amount_input` reads back ("641,440.00").
pub fn format_grouped(code: &str, amount: f64) -> String {
    group_thousands(&format_input(code, amount))
}

/// A rate with enough digits to be useful: "64.14", "1.0666", "0.01559".
pub fn format_rate(rate: f64) -> String {
    if !rate.is_finite() || rate <= 0.0 {
        return "0".into();
    }
    if rate >= 10.0 {
        format!("{rate:.2}")
    } else if rate >= 1.0 {
        format!("{rate:.4}")
    } else {
        // Four significant digits.
        let decimals = (3 - rate.log10().floor() as i32).max(0) as usize;
        format!("{rate:.decimals$}")
    }
}

/// What a card that adds `pct`% on foreign purchases makes of a conversion:
/// the peso side gets the markup.
pub fn with_markup(from: &str, to_amount: f64, pct: u8) -> f64 {
    let factor = 1.0 + pct as f64 / 100.0;
    if from == "PHP" { to_amount / factor } else { to_amount * factor }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SeriesStats {
    pub low: f64,
    pub avg: f64,
    pub high: f64,
}

/// The date under a rate chart: "Dec 7", or "Dec 22, 2025" when the chart's
/// points span more than one year, so the year is never ambiguous.
pub fn axis_date(points: &[DayRate], date: NaiveDate) -> String {
    use chrono::Datelike;
    let spans_years = points.first().zip(points.last()).is_some_and(|(a, b)| a.date.year() != b.date.year());
    date.format(if spans_years { "%b %-d, %Y" } else { "%b %-d" }).to_string()
}

pub fn series_stats(points: &[DayRate]) -> Option<SeriesStats> {
    if points.is_empty() {
        return None;
    }
    let low = points.iter().map(|p| p.rate).fold(f64::INFINITY, f64::min);
    let high = points.iter().map(|p| p.rate).fold(f64::NEG_INFINITY, f64::max);
    let avg = points.iter().map(|p| p.rate).sum::<f64>() / points.len() as f64;
    Some(SeriesStats { low, avg, high })
}

/// What the Currency page keeps on the device (never synced).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FxCache {
    pub erapi: Option<ErApiRates>,
    /// Frankfurter's latest rate per pair ("USD-PHP"), with the day it was fetched.
    pub latest: BTreeMap<String, (NaiveDate, DayRate)>,
    pub from: String,
    pub to: String,
    pub amount: String,
    pub markup: u8,
}

impl Default for FxCache {
    fn default() -> Self {
        Self {
            erapi: None,
            latest: BTreeMap::new(),
            from: "USD".into(),
            to: "PHP".into(),
            amount: "1".into(),
            markup: 0,
        }
    }
}

/// Reads the saved cache; anything unreadable gives the defaults.
pub fn load_cache(json: Option<&str>) -> FxCache {
    json.and_then(|j| serde_json::from_str(j).ok()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    fn close(a: f64, b: f64, eps: f64) -> bool {
        (a - b).abs() < eps
    }

    #[test]
    fn every_currency_is_well_formed() {
        let mut codes: Vec<&str> = CURRENCIES.iter().map(|c| c.code).collect();
        assert!(codes.iter().all(|c| c.len() == 3 && c.chars().all(|ch| ch.is_ascii_uppercase())));
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), CURRENCIES.len());
        assert_eq!(CURRENCIES.iter().filter(|c| c.frankfurter).count(), 30);
        assert!(CURRENCIES.iter().all(|c| c.flag.is_some_and(|f| f.len() == 2 && f.chars().all(|ch| ch.is_ascii_lowercase()))));
        assert_eq!(currency("PHP").unwrap().symbol, Some("₱"));
        assert_eq!(currency("XXX"), None);
        assert_eq!(display_name("AED"), "UAE dirham");
        assert_eq!(display_name("XYZ"), "XYZ");
    }

    #[test]
    fn source_needs_both_in_frankfurter() {
        assert_eq!(source_for("USD", "PHP"), Source::Frankfurter);
        assert_eq!(source_for("USD", "AED"), Source::ErApi);
        assert_eq!(source_for("SAR", "PHP"), Source::ErApi);
        assert_eq!(source_for("XYZ", "PHP"), Source::ErApi);
    }

    const ERAPI: &str = r#"{"result":"success","time_last_update_unix":1797724951,"time_next_update_unix":1797812941,"base_code":"PHP","rates":{"PHP":1,"USD":0.0156,"AED":0.0573}}"#;

    #[test]
    fn erapi_cross_rates() {
        let r = parse_erapi(ERAPI).unwrap();
        assert_eq!((r.updated, r.next_update), (1797724951, 1797812941));
        assert!(close(r.rate("PHP", "USD").unwrap(), 0.0156, 1e-12));
        assert!(close(r.rate("USD", "PHP").unwrap(), 64.1026, 1e-4));
        assert!(close(r.rate("USD", "AED").unwrap(), 3.6731, 1e-4));
        assert_eq!(r.rate("USD", "XXX"), None);
        assert_eq!(parse_erapi(r#"{"result":"error","error-type":"unsupported-code"}"#), Err(FxError::BadResponse));
        assert_eq!(parse_erapi("not json"), Err(FxError::BadResponse));
    }

    #[test]
    fn parses_frankfurter() {
        let day = r#"{"amount":1.0,"base":"USD","date":"2026-12-18","rates":{"PHP":64.144}}"#;
        assert_eq!(parse_frankfurter_day(day, "PHP"), Ok(DayRate { date: d(2026, 12, 18), rate: 64.144 }));
        assert_eq!(parse_frankfurter_day(day, "EUR"), Err(FxError::BadResponse));
        let series = r#"{"amount":1.0,"base":"USD","start_date":"2026-11-20","end_date":"2026-11-24",
            "rates":{"2026-11-24":{"PHP":63.786},"2026-11-20":{"PHP":63.777},"2026-11-23":{"PHP":63.855}}}"#;
        let points = parse_frankfurter_series(series, "PHP").unwrap();
        assert_eq!(points.len(), 3);
        assert_eq!(points[0], DayRate { date: d(2026, 11, 20), rate: 63.777 });
        assert_eq!(points[2].date, d(2026, 11, 24));
        assert_eq!(parse_frankfurter_series("{}", "PHP"), Err(FxError::BadResponse));
    }

    #[test]
    fn builds_urls() {
        assert_eq!(frankfurter_latest_url("USD", "PHP"), "https://api.frankfurter.dev/v1/latest?base=USD&symbols=PHP");
        assert_eq!(
            frankfurter_day_url("EUR", "PHP", d(2026, 12, 1)),
            "https://api.frankfurter.dev/v1/2026-12-01?base=EUR&symbols=PHP"
        );
        assert_eq!(
            frankfurter_series_url("USD", "PHP", d(2026, 9, 21), d(2026, 12, 20)),
            "https://api.frankfurter.dev/v1/2026-09-21..2026-12-20?base=USD&symbols=PHP"
        );
    }

    #[test]
    fn parses_amount_input() {
        assert_eq!(parse_amount_input("1,000"), Some(1000.0));
        assert_eq!(parse_amount_input(" 25.5 "), Some(25.5));
        assert_eq!(parse_amount_input("1 000.25"), Some(1000.25));
        assert_eq!(parse_amount_input("0"), Some(0.0));
        assert_eq!(parse_amount_input(""), None);
        assert_eq!(parse_amount_input("abc"), None);
        assert_eq!(parse_amount_input("-5"), None);
        assert_eq!(parse_amount_input("1e400"), None);
        assert_eq!(parse_amount_input("NaN"), None);
    }

    #[test]
    fn formats_by_minor_units() {
        assert_eq!(format_amount("PHP", 3143.064), "₱3,143.06");
        assert_eq!(format_amount("USD", 1234567.891), "$1,234,567.89");
        assert_eq!(format_amount("JPY", 12345.6), "¥12,346");
        assert_eq!(format_amount("KWD", 1.23456), "KWD 1.235");
        assert_eq!(format_amount("AED", 120.5), "AED 120.50");
        assert_eq!(format_amount("XYZ", 5.0), "XYZ 5.00");
        assert_eq!(format_amount("PHP", 0.999), "₱1.00");
        assert_eq!(format_input("JPY", 12345.6), "12346");
        assert_eq!(format_input("USD", 1234.5), "1234.50");
        assert_eq!(format_grouped("PHP", 641440.0), "641,440.00");
        assert_eq!(format_grouped("JPY", 1234567.4), "1,234,567");
        assert_eq!(parse_amount_input(&format_grouped("USD", 155.9)), Some(155.9));
    }

    #[test]
    fn formats_rates() {
        assert_eq!(format_rate(64.144), "64.14");
        assert_eq!(format_rate(1.066642), "1.0666");
        assert_eq!(format_rate(0.01559), "0.01559");
        assert_eq!(format_rate(0.000123456), "0.0001235");
    }

    #[test]
    fn markup_raises_the_peso_side() {
        assert!(close(with_markup("USD", 100.0, 2), 102.0, 1e-9));
        assert!(close(with_markup("PHP", 102.0, 2), 100.0, 1e-9));
        assert_eq!(with_markup("USD", 100.0, 0), 100.0);
    }

    #[test]
    fn axis_dates_show_the_year_across_years() {
        let pt = |date| DayRate { date, rate: 1.0 };
        let one_year = [pt(d(2026, 11, 23)), pt(d(2026, 12, 21))];
        assert_eq!(axis_date(&one_year, d(2026, 12, 7)), "Dec 7");
        let two_years = [pt(d(2025, 12, 22)), pt(d(2026, 6, 19)), pt(d(2026, 12, 21))];
        assert_eq!(axis_date(&two_years, d(2025, 12, 22)), "Dec 22, 2025");
        assert_eq!(axis_date(&two_years, d(2026, 6, 19)), "Jun 19, 2026");
        assert_eq!(axis_date(&[], d(2026, 1, 2)), "Jan 2");
    }

    #[test]
    fn series_stats_edge_cases() {
        assert_eq!(series_stats(&[]), None);
        let one = [DayRate { date: d(2026, 12, 1), rate: 64.0 }];
        assert_eq!(series_stats(&one), Some(SeriesStats { low: 64.0, avg: 64.0, high: 64.0 }));
        let three: Vec<DayRate> =
            [63.0, 65.0, 64.0].iter().enumerate().map(|(i, r)| DayRate { date: d(2026, 12, i as u32 + 1), rate: *r }).collect();
        let s = series_stats(&three).unwrap();
        assert_eq!((s.low, s.high), (63.0, 65.0));
        assert!(close(s.avg, 64.0, 1e-12));
    }

    #[test]
    fn cache_tolerates_garbage() {
        assert_eq!(load_cache(None), FxCache::default());
        assert_eq!(load_cache(Some("not json")), FxCache::default());
        let partial = load_cache(Some(r#"{"from":"EUR"}"#));
        assert_eq!((partial.from.as_str(), partial.to.as_str(), partial.amount.as_str()), ("EUR", "PHP", "1"));
        let mut full = FxCache { markup: 2, ..FxCache::default() };
        full.erapi = Some(parse_erapi(ERAPI).unwrap());
        full.latest.insert("USD-PHP".into(), (d(2026, 12, 21), DayRate { date: d(2026, 12, 18), rate: 64.144 }));
        let json = serde_json::to_string(&full).unwrap();
        assert_eq!(load_cache(Some(&json)), full);
    }
}
