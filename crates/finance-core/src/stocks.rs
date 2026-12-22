//! The Stocks page: every Philippine Stock Exchange stock with its latest
//! price, the day's change and volume, from Phisix (a free community feed
//! scraped from the PSE site). Prices are kept per device and never synced;
//! nothing here touches `AppData`.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::fx::DayRate;

/// Every listed stock's latest price. Tried in order: the second is a
/// mirror for when the first is down.
pub const PHISIX_URLS: [&str; 2] =
    ["https://phisix-api3.appspot.com/stocks.json", "https://phisix-api4.appspot.com/stocks.json"];

/// One listed stock's latest price.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Quote {
    pub symbol: String,
    pub name: String,
    /// Pesos per share (can be as small as ₱0.0010).
    pub price: f64,
    /// Change since the previous close, in percent.
    pub change_pct: f64,
    /// Shares traded today.
    #[serde(default)]
    pub volume: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StockError {
    Network(String),
    BadResponse,
}

impl std::fmt::Display for StockError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Can't get stock prices right now.")
    }
}

/// The latest prices, as the Stocks page keeps them on the device.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct StockCache {
    /// `CACHE_FORMAT` when saved by this build; older saves are refetched.
    pub format: u32,
    /// The trading day the feed says the prices are for.
    pub as_of: Option<NaiveDate>,
    /// When they were fetched (unix seconds).
    pub fetched: i64,
    pub quotes: BTreeMap<String, Quote>,
}

/// Bumped when `StockCache` gains data older saves lack (1: volumes).
pub const CACHE_FORMAT: u32 = 1;

/// Prices older than this are fetched again when the page opens.
pub const REFRESH_SECS: i64 = 15 * 60;

impl StockCache {
    pub fn is_stale(&self, now: i64) -> bool {
        self.format != CACHE_FORMAT || self.quotes.is_empty() || now - self.fetched >= REFRESH_SECS
    }
}

/// Reads the saved prices; anything unreadable gives an empty cache.
pub fn load_stock_cache(json: Option<&str>) -> StockCache {
    json.and_then(|j| serde_json::from_str(j).ok()).unwrap_or_default()
}

/// Reads Phisix's `stocks.json`.
pub fn parse_phisix(json: &str, fetched: i64) -> Result<StockCache, StockError> {
    let v: Value = serde_json::from_str(json).map_err(|_| StockError::BadResponse)?;
    let quotes: BTreeMap<String, Quote> = v["stocks"]
        .as_array()
        .ok_or(StockError::BadResponse)?
        .iter()
        .filter_map(|s| {
            let symbol = s["symbol"].as_str()?.trim().to_ascii_uppercase();
            let price = s["price"]["amount"].as_f64().filter(|p| p.is_finite() && *p >= 0.0)?;
            let quote = Quote {
                name: s["name"].as_str().unwrap_or(&symbol).trim().to_string(),
                price,
                change_pct: s["percentChange"].as_f64().filter(|c| c.is_finite()).unwrap_or(0.0),
                volume: s["volume"].as_u64().unwrap_or(0),
                symbol: symbol.clone(),
            };
            (!symbol.is_empty()).then_some((symbol, quote))
        })
        .collect();
    if quotes.is_empty() {
        return Err(StockError::BadResponse);
    }
    // "2026-12-18T00:00:00+08:00": the date part is the PSE (Manila) day.
    let as_of = v["as_of"].as_str().and_then(|d| d.get(..10)).and_then(|d| d.parse().ok());
    Ok(StockCache { format: CACHE_FORMAT, as_of, fetched, quotes })
}

/// "₱144.00", or four decimals under a peso ("₱0.0350").
pub fn format_price(price: f64) -> String {
    if price < 1.0 { format!("₱{price:.4}") } else { crate::fx::format_amount("PHP", price) }
}

/// "+1.41%", "−1.96%", "0.00%".
pub fn format_change(pct: f64) -> String {
    let sign = match direction(pct) {
        Ordering::Greater => "+",
        Ordering::Less => "−",
        Ordering::Equal => "",
    };
    format!("{sign}{:.2}%", pct.abs())
}

/// Whether a change is up, down or flat (to the feed's two decimals).
pub fn direction(pct: f64) -> Ordering {
    if pct >= 0.005 {
        Ordering::Greater
    } else if pct <= -0.005 {
        Ordering::Less
    } else {
        Ordering::Equal
    }
}

/// "546,030".
pub fn format_volume(volume: u64) -> String {
    crate::fx::format_grouped("JPY", volume as f64)
}

/// Which stocks the list shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MarketFilter {
    #[default]
    All,
    Gainers,
    Losers,
    Unchanged,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MarketSort {
    /// Highest volume first.
    #[default]
    MostActive,
    /// Biggest rise first.
    Gainers,
    /// Biggest fall first.
    Losers,
    /// Highest price first.
    Price,
    /// A to Z by symbol.
    Symbol,
}

/// How many stocks rose, fell and didn't move.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Breadth {
    pub gainers: usize,
    pub losers: usize,
    pub unchanged: usize,
}

pub fn breadth(quotes: &BTreeMap<String, Quote>) -> Breadth {
    quotes.values().fold(Breadth::default(), |mut b, q| {
        match direction(q.change_pct) {
            Ordering::Greater => b.gainers += 1,
            Ordering::Less => b.losers += 1,
            Ordering::Equal => b.unchanged += 1,
        }
        b
    })
}

/// The stocks to list: matching `query` (symbol or name, any case) and
/// `filter`, in `sort` order (ties by symbol).
pub fn market_view(quotes: &BTreeMap<String, Quote>, query: &str, filter: MarketFilter, sort: MarketSort) -> Vec<Quote> {
    let query = query.trim().to_lowercase();
    let mut out: Vec<Quote> = quotes
        .values()
        .filter(|q| match filter {
            MarketFilter::All => true,
            MarketFilter::Gainers => direction(q.change_pct) == Ordering::Greater,
            MarketFilter::Losers => direction(q.change_pct) == Ordering::Less,
            MarketFilter::Unchanged => direction(q.change_pct) == Ordering::Equal,
        })
        .filter(|q| query.is_empty() || q.symbol.to_lowercase().contains(&query) || q.name.to_lowercase().contains(&query))
        .cloned()
        .collect();
    let by_f64 = |a: f64, b: f64| a.partial_cmp(&b).unwrap_or(Ordering::Equal);
    out.sort_by(|a, b| {
        let first = match sort {
            MarketSort::MostActive => b.volume.cmp(&a.volume),
            MarketSort::Gainers => by_f64(b.change_pct, a.change_pct),
            MarketSort::Losers => by_f64(a.change_pct, b.change_pct),
            MarketSort::Price => by_f64(b.price, a.price),
            MarketSort::Symbol => Ordering::Equal,
        };
        first.then_with(|| a.symbol.cmp(&b.symbol))
    });
    out
}

// ---------------------------------------------------------------------------
// One stock's history, for the details chart. Phisix answers one closing
// price per stock per trading day (`stocks/JFC.2026-12-17.json`), and an
// error for weekends and holidays. Past closes never change, so they're kept.
// ---------------------------------------------------------------------------

/// The chart's periods: calendar days, chip label, and how it reads in a
/// sentence ("Over 1 year").
pub const HISTORY_RANGES: [(i64, &str, &str); 4] =
    [(30, "1M", "1 month"), (90, "3M", "3 months"), (365, "1Y", "1 year"), (1826, "5Y", "5 years")];

/// Ranges longer than a year chart one close a week (the week's last known
/// close; Fridays are what's fetched): five years of every day would be
/// ~1,300 requests per stock, and too many points to tell apart anyway.
pub fn is_weekly(days: i64) -> bool {
    days > 366
}

/// The Monday of `date`'s week.
fn week_of(date: NaiveDate) -> NaiveDate {
    use chrono::Datelike;
    date - chrono::Duration::days(date.weekday().num_days_from_monday() as i64)
}

const PHISIX_DAY: &str = "https://phisix-api3.appspot.com/stocks";

pub fn history_url(symbol: &str, date: NaiveDate) -> String {
    format!("{PHISIX_DAY}/{symbol}.{date}.json")
}

/// One day's closing price from a dated reply. The reply's own `as_of` isn't
/// trusted (it can be today's date), so the requested date is used.
pub fn parse_day_close(json: &str, symbol: &str, date: NaiveDate) -> Option<DayRate> {
    let day = parse_phisix(json, 0).ok()?;
    let rate = day.quotes.get(symbol)?.price;
    (rate > 0.0).then_some(DayRate { date, rate })
}

/// Closing prices kept on the device, per symbol and day. `None` means the
/// market had no price that day (weekend, holiday), so it isn't asked again.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct HistoryCache {
    pub closes: BTreeMap<String, BTreeMap<NaiveDate, Option<f64>>>,
}

/// Days to keep: enough for the longest range, plus a margin.
pub const HISTORY_KEEP_DAYS: i64 = 1840;

impl HistoryCache {
    /// Weekdays in the `days` before `today` (today itself comes from the
    /// latest price) that aren't known yet, newest first.
    pub fn missing_days(&self, symbol: &str, today: NaiveDate, days: i64) -> Vec<NaiveDate> {
        use chrono::Datelike;
        let known = self.closes.get(symbol);
        if is_weekly(days) {
            // Each week's Friday, unless the week already has a close.
            let start = today - chrono::Duration::days(days);
            let mut friday = week_of(today) + chrono::Duration::days(4);
            if friday >= today {
                friday -= chrono::Duration::days(7);
            }
            let mut out = Vec::new();
            while friday > start {
                let monday = friday - chrono::Duration::days(4);
                let has_close = known.is_some_and(|k| k.range(monday..=friday).any(|(_, c)| c.is_some()));
                if !has_close && known.is_none_or(|k| !k.contains_key(&friday)) {
                    out.push(friday);
                }
                friday -= chrono::Duration::days(7);
            }
            return out;
        }
        (1..=days)
            .map(|n| today - chrono::Duration::days(n))
            .filter(|d| d.weekday().number_from_monday() <= 5)
            .filter(|d| known.is_none_or(|k| !k.contains_key(d)))
            .collect()
    }

    pub fn record(&mut self, symbol: &str, date: NaiveDate, close: Option<f64>) {
        self.closes.entry(symbol.to_string()).or_default().insert(date, close);
    }

    /// Drops days older than `HISTORY_KEEP_DAYS` before `today`, and symbols
    /// left with none.
    pub fn prune(&mut self, today: NaiveDate) {
        let oldest = today - chrono::Duration::days(HISTORY_KEEP_DAYS);
        for days in self.closes.values_mut() {
            days.retain(|d, _| *d >= oldest);
        }
        self.closes.retain(|_, days| !days.is_empty());
    }

    /// The chart: known closes in the `days` before `today`, oldest first,
    /// then `latest` (the current price) when its day isn't there yet.
    pub fn points(&self, symbol: &str, today: NaiveDate, days: i64, latest: Option<DayRate>) -> Vec<DayRate> {
        let start = today - chrono::Duration::days(days);
        let mut out: Vec<DayRate> = self
            .closes
            .get(symbol)
            .into_iter()
            .flat_map(|k| k.range(start..today))
            .filter_map(|(d, c)| c.map(|rate| DayRate { date: *d, rate }))
            .collect();
        if is_weekly(days) {
            // The last close of each week.
            let by_week: BTreeMap<NaiveDate, DayRate> = out.into_iter().map(|p| (week_of(p.date), p)).collect();
            out = by_week.into_values().collect();
        }
        if let Some(l) = latest
            && out.last().is_none_or(|p| p.date < l.date)
        {
            out.push(l);
        }
        out
    }
}

pub fn load_history_cache(json: Option<&str>) -> HistoryCache {
    json.and_then(|j| serde_json::from_str(j).ok()).unwrap_or_default()
}

/// The change from the first point to the last, in percent.
pub fn period_change(points: &[DayRate]) -> Option<f64> {
    let (first, last) = (points.first()?, points.last()?);
    (first.rate > 0.0).then(|| (last.rate - first.rate) / first.rate * 100.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Datelike;

    const FEED: &str = r#"{"stocks":[
        {"name":"Jollibee Foods Corporation","price":{"currency":"PHP","amount":144.00},"percentChange":1.41,"volume":546030,"symbol":"JFC"},
        {"name":"BDO Unibank, Inc.","price":{"currency":"PHP","amount":121.30},"percentChange":0.33,"volume":3996190,"symbol":"BDO"},
        {"name":"Apollo Global Capital, Inc.","price":{"currency":"PHP","amount":0.005},"percentChange":-1.96,"volume":43000000,"symbol":"APL"},
        {"name":"Ayala Land, Inc.","price":{"currency":"PHP","amount":13.80},"percentChange":0.0,"volume":0,"symbol":"ALI"},
        {"name":"Broken","price":{"currency":"PHP","amount":"x"},"symbol":"BRK"}
    ],"as_of":"2026-12-18T00:00:00+08:00"}"#;

    fn quotes() -> BTreeMap<String, Quote> {
        parse_phisix(FEED, 0).unwrap().quotes
    }

    fn symbols(v: &[Quote]) -> Vec<&str> {
        v.iter().map(|q| q.symbol.as_str()).collect()
    }

    #[test]
    fn parses_the_feed() {
        let c = parse_phisix(FEED, 1_000).unwrap();
        assert_eq!(c.as_of, NaiveDate::from_ymd_opt(2026, 12, 18));
        assert_eq!(c.fetched, 1_000);
        assert_eq!(c.quotes.len(), 4, "a stock without a usable price is skipped");
        let jfc = &c.quotes["JFC"];
        assert_eq!((jfc.name.as_str(), jfc.price, jfc.change_pct, jfc.volume), ("Jollibee Foods Corporation", 144.0, 1.41, 546_030));
        assert_eq!(c.quotes["APL"].price, 0.005);
        let bare = r#"{"stocks":[{"name":"Jollibee","price":{"currency":"PHP","amount":144.00},"symbol":"jfc"}],"as_of":"x"}"#;
        let bare = parse_phisix(bare, 0).unwrap();
        assert_eq!((bare.quotes["JFC"].change_pct, bare.quotes["JFC"].volume, bare.as_of), (0.0, 0, None));
        assert_eq!(parse_phisix("<html>503</html>", 0), Err(StockError::BadResponse));
        assert_eq!(parse_phisix(r#"{"stocks":[]}"#, 0), Err(StockError::BadResponse));
    }

    #[test]
    fn cache_goes_stale_and_tolerates_garbage() {
        let c = parse_phisix(FEED, 1_000).unwrap();
        assert!(!c.is_stale(1_000 + REFRESH_SECS - 1));
        assert!(c.is_stale(1_000 + REFRESH_SECS));
        assert!(StockCache::default().is_stale(0));
        assert_eq!(load_stock_cache(None), StockCache::default());
        assert_eq!(load_stock_cache(Some("nope")), StockCache::default());
        let json = serde_json::to_string(&c).unwrap();
        assert_eq!(load_stock_cache(Some(&json)), c);
        // Saved by an older build (no volumes): fetched again however recent.
        let old = r#"{"as_of":"2026-12-18","fetched":1000,"quotes":{"JFC":{"symbol":"JFC","name":"J","price":144.0,"change_pct":1.41}}}"#;
        assert!(load_stock_cache(Some(old)).is_stale(1_001));
    }

    #[test]
    fn formats_prices_changes_and_volume() {
        assert_eq!(format_price(144.0), "₱144.00");
        assert_eq!(format_price(1234.5), "₱1,234.50");
        assert_eq!(format_price(0.035), "₱0.0350");
        assert_eq!(format_price(0.005), "₱0.0050");
        assert_eq!(format_change(1.41), "+1.41%");
        assert_eq!(format_change(-1.96), "−1.96%");
        assert_eq!(format_change(0.0), "0.00%");
        assert_eq!(format_volume(546_030), "546,030");
        assert_eq!(format_volume(43_000_000), "43,000,000");
        assert_eq!(format_volume(0), "0");
    }

    #[test]
    fn counts_gainers_and_losers() {
        assert_eq!(breadth(&quotes()), Breadth { gainers: 2, losers: 1, unchanged: 1 });
        assert_eq!(breadth(&BTreeMap::new()), Breadth::default());
    }

    #[test]
    fn sorts_the_market() {
        let q = quotes();
        let all = MarketFilter::All;
        assert_eq!(symbols(&market_view(&q, "", all, MarketSort::MostActive)), ["APL", "BDO", "JFC", "ALI"]);
        assert_eq!(symbols(&market_view(&q, "", all, MarketSort::Gainers)), ["JFC", "BDO", "ALI", "APL"]);
        assert_eq!(symbols(&market_view(&q, "", all, MarketSort::Losers)), ["APL", "ALI", "BDO", "JFC"]);
        assert_eq!(symbols(&market_view(&q, "", all, MarketSort::Price)), ["JFC", "BDO", "ALI", "APL"]);
        assert_eq!(symbols(&market_view(&q, "", all, MarketSort::Symbol)), ["ALI", "APL", "BDO", "JFC"]);
    }

    #[test]
    fn filters_and_searches() {
        let q = quotes();
        let by = MarketSort::Symbol;
        assert_eq!(symbols(&market_view(&q, "", MarketFilter::Gainers, by)), ["BDO", "JFC"]);
        assert_eq!(symbols(&market_view(&q, "", MarketFilter::Losers, by)), ["APL"]);
        assert_eq!(symbols(&market_view(&q, "", MarketFilter::Unchanged, by)), ["ALI"]);
        assert_eq!(symbols(&market_view(&q, "jfc", MarketFilter::All, by)), ["JFC"]);
        assert_eq!(symbols(&market_view(&q, " ayala ", MarketFilter::All, by)), ["ALI"]);
        assert_eq!(symbols(&market_view(&q, "inc", MarketFilter::Gainers, by)), ["BDO"]);
        assert!(market_view(&q, "zzz", MarketFilter::All, by).is_empty());
    }

    fn day(m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, m, d).unwrap()
    }

    #[test]
    fn reads_one_days_close() {
        assert_eq!(history_url("JFC", day(12, 17)), "https://phisix-api3.appspot.com/stocks/JFC.2026-12-17.json");
        let json = r#"{"stocks":[{"name":"Jollibee","price":{"currency":"PHP","amount":142.00},"volume":312370,"symbol":"JFC"}],"as_of":"2026-12-21T00:00:00+08:00"}"#;
        assert_eq!(parse_day_close(json, "JFC", day(12, 17)), Some(DayRate { date: day(12, 17), rate: 142.0 }));
        assert_eq!(parse_day_close(json, "BDO", day(12, 17)), None);
        assert_eq!(parse_day_close(r#"{"error":"HTTP 404 Not Found"}"#, "JFC", day(12, 17)), None);
    }

    #[test]
    fn asks_only_for_unknown_weekdays() {
        let mut c = HistoryCache::default();
        // Monday Dec 21; the 7 days before it hold 5 weekdays.
        let today = day(12, 21);
        assert_eq!(c.missing_days("JFC", today, 7), [day(12, 18), day(12, 17), day(12, 16), day(12, 15), day(12, 14)]);
        c.record("JFC", day(12, 18), Some(144.0));
        c.record("JFC", day(12, 16), None);
        assert_eq!(c.missing_days("JFC", today, 7), [day(12, 17), day(12, 15), day(12, 14)]);
        assert_eq!(c.missing_days("BDO", today, 7).len(), 5, "per symbol");
    }

    #[test]
    fn builds_the_chart_points() {
        let mut c = HistoryCache::default();
        let today = day(12, 21);
        c.record("JFC", day(12, 17), Some(142.0));
        c.record("JFC", day(12, 16), None);
        c.record("JFC", day(12, 18), Some(144.0));
        c.record("JFC", day(11, 1), Some(150.0));
        let latest = Some(DayRate { date: today, rate: 145.0 });
        let pts = c.points("JFC", today, 7, latest);
        assert_eq!(pts, vec![
            DayRate { date: day(12, 17), rate: 142.0 },
            DayRate { date: day(12, 18), rate: 144.0 },
            DayRate { date: today, rate: 145.0 },
        ]);
        // The latest price's day already known: not added twice.
        let pts = c.points("JFC", today, 7, Some(DayRate { date: day(12, 18), rate: 144.0 }));
        assert_eq!(pts.len(), 2);
        assert!(c.points("BDO", today, 7, None).is_empty());
        assert!(close_to(period_change(&c.points("JFC", today, 7, latest)).unwrap(), (145.0 - 142.0) / 142.0 * 100.0));
        assert_eq!(period_change(&[]), None);
        assert_eq!(period_change(&[DayRate { date: today, rate: 0.0 }, DayRate { date: today, rate: 1.0 }]), None);
    }

    fn close_to(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn ranges_go_up_to_a_year_and_the_cache_keeps_them() {
        assert_eq!(HISTORY_RANGES.map(|(_, l, _)| l), ["1M", "3M", "1Y", "5Y"]);
        assert_eq!(HISTORY_RANGES[2], (365, "1Y", "1 year"));
        let longest = HISTORY_RANGES.iter().map(|(d, _, _)| *d).max().unwrap();
        let mut c = HistoryCache::default();
        let today = day(12, 21);
        let year_ago = today - chrono::Duration::days(longest);
        c.record("JFC", year_ago, Some(182.0));
        c.prune(today);
        assert_eq!(c.points("JFC", today, longest, None), vec![DayRate { date: year_ago, rate: 182.0 }]);
    }

    #[test]
    fn five_years_is_weekly() {
        assert_eq!(HISTORY_RANGES[3], (1826, "5Y", "5 years"));
        assert!(!is_weekly(365) && is_weekly(1826));
        let longest = HISTORY_RANGES.iter().map(|(d, _, _)| *d).max().unwrap();
        assert!(HISTORY_KEEP_DAYS > longest, "the cache keeps the longest range");
        let today = day(12, 21); // Monday
        let mut c = HistoryCache::default();
        let missing = c.missing_days("JFC", today, longest);
        // One Friday a week, newest first, none before the range.
        assert_eq!(&missing[..3], [day(12, 18), day(12, 11), day(12, 4)]);
        assert!(missing.iter().all(|d| d.weekday() == chrono::Weekday::Fri));
        assert!((259..=262).contains(&missing.len()), "{}", missing.len());
        assert!(*missing.last().unwrap() > today - chrono::Duration::days(longest));
        // A week that already has a close (from the 1Y chart) isn't asked
        // again; a Friday without trading counts as asked.
        c.record("JFC", day(12, 16), Some(143.0));
        c.record("JFC", day(12, 11), None);
        let missing = c.missing_days("JFC", today, longest);
        assert_eq!(&missing[..2], [day(12, 4), day(11, 27)]);
    }

    #[test]
    fn five_year_points_are_one_per_week() {
        let today = day(12, 21);
        let mut c = HistoryCache::default();
        for (d, p) in [(day(12, 14), 140.0), (day(12, 16), 141.0), (day(12, 18), 144.0), (day(12, 11), 139.0), (day(12, 9), 138.0)] {
            c.record("JFC", d, Some(p));
        }
        c.record("JFC", day(12, 10), None);
        let latest = Some(DayRate { date: today, rate: 145.0 });
        // The last close of each week, then today's price.
        assert_eq!(c.points("JFC", today, 1826, latest), vec![
            DayRate { date: day(12, 11), rate: 139.0 },
            DayRate { date: day(12, 18), rate: 144.0 },
            DayRate { date: today, rate: 145.0 },
        ]);
        // Shorter ranges keep every day.
        assert_eq!(c.points("JFC", today, 30, latest).len(), 6);
    }

    #[test]
    fn history_cache_prunes_and_tolerates_garbage() {
        let mut c = HistoryCache::default();
        let today = day(12, 21);
        c.record("JFC", today - chrono::Duration::days(HISTORY_KEEP_DAYS + 1), Some(1.0));
        c.record("JFC", day(12, 18), Some(144.0));
        c.record("OLD", NaiveDate::from_ymd_opt(2020, 11, 3).unwrap(), Some(2.0));
        c.prune(today);
        assert_eq!(c.closes.len(), 1);
        assert_eq!(c.closes["JFC"].len(), 1);
        let json = serde_json::to_string(&c).unwrap();
        assert_eq!(load_history_cache(Some(&json)), c);
        assert_eq!(load_history_cache(Some("[")), HistoryCache::default());
    }
}
