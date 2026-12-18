//! Prints a summary of the sample data: `cargo run -p finance-core --example sample_report`.
use chrono::NaiveDate;
use finance_core::*;

fn main() {
    let today = NaiveDate::from_ymd_opt(2026, 12, 19).unwrap();
    let data = sample_data(today);
    for m in YearMonth::of(today).trailing(4) {
        let s = MonthSummary::compute(&data, m, today);
        println!(
            "{}: spent {} plan {} projected {} pace {:?} wants {} needs {}",
            m.label(),
            s.spent / 100,
            s.spendable() / 100,
            s.projected_spend() / 100,
            s.pace(),
            s.wants / 100,
            s.needs / 100
        );
    }
    let s = MonthSummary::compute(&data, YearMonth::of(today), today);
    let p = MonthSummary::compute(&data, YearMonth::of(today).prev(), today);
    for i in generate_insights(&data, &s, Some(&p)) {
        println!("[{:?}] {}", i.severity, i.title);
    }
}
