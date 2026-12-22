//! Money sent to other people: expenses with a `recipient`. Names typed
//! before are suggested again, and a send to someone defaults to the category
//! last used for them.

use crate::model::{AppData, Transaction};

/// Sends, newest first (by date, then entry order).
fn sends(data: &AppData) -> Vec<(&Transaction, &str)> {
    let mut sends: Vec<(&Transaction, &str)> =
        data.transactions.iter().filter_map(|t| Some((t, t.recipient.as_deref()?))).collect();
    sends.sort_by_key(|(t, _)| std::cmp::Reverse((t.date, t.id)));
    sends
}

/// The same person whatever the case (ñ and Ñ included) or spacing.
pub(crate) fn same_person(a: &str, b: &str) -> bool {
    let key = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    key(a) == key(b)
}

/// Everyone money was sent to, most recent first. Names that differ only in
/// case or spacing are one person, shown with the latest spelling.
pub fn recent_recipients(data: &AppData) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for (_, name) in sends(data) {
        if !names.iter().any(|n| same_person(n, name)) {
            names.push(name.trim().to_string());
        }
    }
    names
}

/// The category for a new send to `name`: the one last used for them, else the
/// one last used for any send. `None` before the first send.
pub fn send_category(data: &AppData, name: &str) -> Option<u64> {
    let sends: Vec<&Transaction> =
        sends(data).into_iter().map(|(t, _)| t).filter(|t| data.category(t.category_id).is_some()).collect();
    let for_them = sends.iter().find(|t| t.recipient.as_deref().is_some_and(|r| same_person(r, name)));
    for_them.or(sends.first()).map(|t| t.category_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{TxInput, TxKind};
    use chrono::NaiveDate;

    fn send(data: &mut AppData, name: &str, cat: u64, day: u32) {
        data.add_transaction(TxInput {
            kind: TxKind::Expense,
            amount: 100_000,
            category_id: cat,
            date: NaiveDate::from_ymd_opt(2026, 12, day).unwrap(),
            note: String::new(),
            account: None,
            goal: None,
            debit: None,
            recipient: Some(name.into()),
        })
        .unwrap();
    }

    fn data() -> AppData {
        crate::sample::sample_data(NaiveDate::from_ymd_opt(2026, 12, 20).unwrap())
    }

    #[test]
    fn recipients_are_distinct_and_newest_first() {
        let mut d = data();
        send(&mut d, "Mama", 3, 1);
        send(&mut d, "Kuya", 3, 3);
        send(&mut d, "mama ", 3, 5);
        assert_eq!(recent_recipients(&d), vec!["mama".to_string(), "Kuya".to_string()]);
    }

    #[test]
    fn accents_and_inner_spaces_are_the_same_person() {
        let mut d = data();
        send(&mut d, "Niño", 3, 1);
        send(&mut d, "Tita  Baby", 3, 2);
        send(&mut d, "NIÑO", 5, 3);
        send(&mut d, "Tita Baby", 5, 4);
        assert_eq!(recent_recipients(&d), vec!["Tita Baby".to_string(), "NIÑO".to_string()]);
        send(&mut d, "Kuya", 7, 5);
        assert_eq!(send_category(&d, "niño"), Some(5));
    }

    #[test]
    fn ordinary_expenses_are_not_recipients() {
        assert!(recent_recipients(&data()).is_empty());
    }

    #[test]
    fn category_follows_the_person_then_any_send() {
        let mut d = data();
        assert_eq!(send_category(&d, "Mama"), None);
        send(&mut d, "Mama", 3, 1);
        send(&mut d, "Kuya", 5, 3);
        assert_eq!(send_category(&d, " MAMA "), Some(3));
        assert_eq!(send_category(&d, "Ate"), Some(5));
    }

    #[test]
    fn deleted_categories_are_skipped() {
        let mut d = data();
        send(&mut d, "Mama", 3, 1);
        d.transactions.iter_mut().for_each(|t| if t.recipient.is_some() { t.category_id = 9_999 });
        assert_eq!(send_category(&d, "Mama"), None);
    }
}
