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
    let plan = IncomePlan::of(&s);
    let [n, w, sv, u] = plan.shares();
    println!(
        "plan: income {} needs {} ({n}%) wants {} ({w}%) savings {} ({sv}%) left {} ({u}%)",
        plan.income / 100,
        plan.needs / 100,
        plan.wants / 100,
        plan.savings / 100,
        plan.unassigned() / 100
    );
    let p = MonthSummary::compute(&data, YearMonth::of(today).prev(), today);
    for a in debit_statuses(&data, today, YearMonth::of(today)) {
        println!("{}: balance {} in {} out {} next payday {:?}", a.name, a.balance / 100, a.month_in / 100, a.month_out / 100, a.next_payday);
    }
    for i in generate_insights(&data, &s, Some(&p)) {
        println!("[{:?}] {}", i.severity, i.title);
    }
}
