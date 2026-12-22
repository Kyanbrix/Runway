//! Adding a bank statement's rows to Runway: what each row most likely is,
//! which ones Runway already has, and recording the ones the user keeps.

use std::collections::{HashMap, HashSet};

use chrono::NaiveDate;

use crate::model::{AppData, DataError, OTHER_CATEGORY_ID, Transaction, TxInput, TxKind};
use crate::month::YearMonth;
use crate::salary::ExpectedSalary;
use crate::send::same_person;
use crate::statement::{Statement, StatementRow};

/// Banks may post a purchase a few days after it was made.
const SAME_WITHIN_DAYS: i64 = 3;
/// The same bank entry read from a screenshot and from a file, or from two
/// screenshots: both carry the bank's own date.
const SAME_ENTRY_WITHIN_DAYS: i64 = 1;
/// Starts the `bank_ref` of rows read from screenshots.
const FROM_SCREENSHOT: &str = "shot:";
/// Salary is paid early when payday falls on a weekend or holiday.
const PAYDAY_WITHIN_DAYS: i64 = 5;

/// What a row is recorded as. Accounts are the *other* side; `None` is cash.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    /// Spending in this category.
    Spend(u64),
    Income,
    /// To (money out) or from (money in) another of the user's accounts.
    Move(Option<u64>),
    PayCard(u64),
    /// Into (money out) or out of (money in) a savings account.
    Savings(u64),
    /// Paying a loan back (money out) or getting its cash (money in).
    Loan(u64),
    /// A payment received by the credit card being imported, from this account.
    CardPaid(Option<u64>),
}

/// Whether Runway already has a row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    New,
    /// Added by an earlier import.
    Imported,
    /// Something recorded with the same amount around the same day.
    Similar { name: String, date: NaiveDate },
    /// Looks like the salary, which Runway counts without a transaction.
    Salary,
}

/// One statement row as shown for review.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportRow {
    pub date: NaiveDate,
    /// See [`StatementRow::date_guessed`].
    pub date_guessed: bool,
    pub description: String,
    /// Who it was sent to, for "Sent to ..." rows.
    pub recipient: Option<String>,
    /// Sent to the account holder's own name: their account somewhere else.
    pub to_self: bool,
    pub money_in: bool,
    /// Always positive, in cents.
    pub amount: i64,
    pub found: Found,
    pub choice: Choice,
    /// Ticked: will be recorded.
    pub include: bool,
    bank_ref: String,
    /// The payday this salary answers, when it isn't confirmed yet.
    salary: Option<ExpectedSalary>,
}

impl ImportRow {
    /// Importing will mark the salary as arrived with this row.
    pub fn confirms_salary(&self) -> bool {
        self.salary.is_some() && !self.include
    }
}

/// Lowercase words, without the ones that change every time (references, dates).
pub(crate) fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty() && !w.chars().any(|c| c.is_ascii_digit()))
        .map(str::to_string)
        .collect()
}

/// "Sent to Maria Cruz BPI 123456" -> "Maria Cruz".
fn sent_to(description: &str) -> Option<String> {
    let mut name: Vec<&str> = description.strip_prefix("Sent to ")?.split_whitespace().collect();
    if name.len() > 1 && name.last()?.chars().all(|c| c.is_ascii_digit()) {
        name.pop();
        // The receiving bank's code.
        if name.len() > 1 && name.last()?.len() == 3 && name.last()?.chars().all(|c| c.is_ascii_uppercase()) {
            name.pop();
        }
    }
    (!name.is_empty()).then(|| name.join(" "))
}

/// What a transaction did to an account: + for money in, - for money out.
fn flow(data: &AppData, account: u64, t: &Transaction) -> i64 {
    if let Some(a) = data.debit_account(account) {
        return a.flow(t);
    }
    match t.kind {
        TxKind::Expense if t.account == Some(account) => -t.amount,
        TxKind::CardPayment if t.account == Some(account) => t.amount,
        _ => 0,
    }
}

/// How an existing transaction would be chosen for a row on `account`.
fn choice_of(account: u64, t: &Transaction, money_in: bool) -> Option<Choice> {
    match (t.kind, money_in) {
        (TxKind::Expense, false) => Some(Choice::Spend(t.category_id)),
        (TxKind::Income, true) => Some(Choice::Income),
        (TxKind::Move, false) if t.debit == Some(account) => Some(Choice::Move(t.account)),
        (TxKind::Move, true) if t.account == Some(account) => Some(Choice::Move(t.debit)),
        (TxKind::CardPayment, false) => t.account.map(Choice::PayCard),
        (TxKind::CardPayment, true) => Some(Choice::CardPaid(t.debit)),
        (TxKind::SavingsDeposit, false) | (TxKind::SavingsWithdrawal, true) => t.account.map(Choice::Savings),
        (TxKind::LoanPayment, false) | (TxKind::LoanReceived, true) => t.account.map(Choice::Loan),
        _ => None,
    }
}

/// Everything a row on `account` can be recorded as, with its label.
pub fn choices(data: &AppData, account: u64, money_in: bool) -> Vec<(Choice, String)> {
    let mut list = Vec::new();
    let others = || data.debit_accounts.iter().filter(|a| a.id != account);
    if !money_in {
        list.extend(data.categories.iter().map(|c| (Choice::Spend(c.id), c.name.clone())));
    }
    if data.card(account).is_some() {
        if money_in {
            let payment = if data.is_pay_later(Some(account)) { "Payment" } else { "Card payment" };
            list.push((Choice::CardPaid(None), format!("{payment}, cash or other")));
            list.extend(others().map(|a| (Choice::CardPaid(Some(a.id)), format!("{payment} from {}", a.name))));
        }
        return list;
    }
    let (way, saving, deposit) = if money_in {
        ("Moved from", "From savings:", "Security deposit returned:")
    } else {
        ("Moved to", "To savings:", "Security deposit:")
    };
    if money_in {
        list.push((Choice::Income, "Income".into()));
    }
    list.push((Choice::Move(None), format!("{way} cash")));
    list.extend(others().map(|a| (Choice::Move(Some(a.id)), format!("{way} {}", a.name))));
    if !money_in {
        list.extend(data.cards.iter().map(|c| (Choice::PayCard(c.id), format!("Paid {}", c.name))));
    }
    // A security deposit is only at the bank it belongs to.
    list.extend(data.savings.iter().filter(|a| data.same_bank(Some(a.id), account)).map(|a| {
        (Choice::Savings(a.id), format!("{} {}", if a.security_deposit { deposit } else { saving }, a.name))
    }));
    let loan = if money_in { "Borrowed:" } else { "Loan payment:" };
    list.extend(data.loans.iter().map(|l| (Choice::Loan(l.id), format!("{loan} {}", l.name))));
    list
}

/// How the user last filed the same shop or person.
fn learned(data: &AppData, account: u64, row: &ImportRow) -> Option<Choice> {
    let row_words = words(&row.description);
    let latest = |matches: &dyn Fn(&Transaction) -> bool| {
        data.transactions
            .iter()
            .filter(|t| matches(t))
            .filter_map(|t| Some((t.date, t.id, choice_of(account, t, row.money_in)?)))
            .max_by_key(|(date, id, _)| (*date, *id))
            .map(|(_, _, c)| c)
    };
    latest(&|t| !row_words.is_empty() && words(&t.note) == row_words)
        .or_else(|| {
            let to = row.recipient.as_deref()?;
            latest(&|t| t.recipient.as_deref().is_some_and(|r| same_person(r, to)))
        })
        // "Spotify" typed by hand, "VISA-Spotify Stockholm" at the bank.
        .or_else(|| {
            latest(&|t| {
                let note = words(&t.note);
                note.iter().any(|w| w.chars().count() >= 4) && note.iter().all(|w| row_words.contains(w))
            })
        })
}

fn suggest(data: &AppData, account: u64, row: &ImportRow) -> Choice {
    if let Some(c) = learned(data, account, row)
        && !matches!(c, Choice::Savings(s) if !data.same_bank(Some(s), account))
    {
        return c;
    }
    let on_card = data.card(account).is_some();
    let words = words(&row.description);
    let has = |w: &str| words.iter().any(|x| x == w);
    if row.money_in {
        return if on_card { Choice::CardPaid(None) } else { Choice::Income };
    }
    let fee = has("fee") || has("fees") || has("charge") || has("tax");
    if !on_card {
        if row.to_self {
            return Choice::Move(None);
        }
        if has("atm") && !fee {
            // Cash is seldom listed purchase by purchase.
            return Choice::Spend(OTHER_CATEGORY_ID);
        }
        let named = |name: &str| {
            let name: Vec<String> = self::words(name)
                .into_iter()
                .filter(|w| !matches!(w.as_str(), "card" | "credit" | "bank" | "loan" | "cash"))
                .collect();
            !name.is_empty() && name.iter().all(|w| words.contains(w))
        };
        // One lender can have both: a loan's payment is always the same amount.
        if let Some(loan) = data.loans.iter().find(|l| l.payment == row.amount && named(&l.name)) {
            return Choice::Loan(loan.id);
        }
        let card = data.cards.iter().find(|c| named(&c.name));
        if let Some(card) = card {
            return Choice::PayCard(card.id);
        }
    }
    Choice::Spend(if fee || has("bills") || has("bill") { data.fee_category() } else { OTHER_CATEGORY_ID })
}

/// Whether money in is probably the salary set in Settings.
fn looks_like_salary(data: &AppData, account: u64, row: &ImportRow) -> bool {
    let salary = data.settings.salary;
    if salary <= 0 || !row.money_in || row.choice != Choice::Income {
        return false;
    }
    let near = |pay: i64| row.amount >= pay / 2 && row.amount <= pay * 3 / 2;
    match data.payday_account() {
        Some(a) if a.id == account => {
            let month = YearMonth::of(row.date);
            near(salary / a.paydays.len() as i64)
                && [month.prev(), month, month.next()]
                    .into_iter()
                    .flat_map(|m| a.payday_days(m))
                    .any(|d| (d - row.date).num_days().abs() <= PAYDAY_WITHIN_DAYS)
        }
        Some(_) => false,
        // No paydays set: it may come in once or twice a month.
        None => data.debit_account(account).is_some() && (near(salary) || near(salary / 2)),
    }
}

/// What to call something already recorded.
fn name_of(data: &AppData, t: &Transaction) -> String {
    match &t.recipient {
        Some(r) => format!("Sent to {r}"),
        None if !t.note.is_empty() => t.note.clone(),
        None if t.kind == TxKind::Expense => {
            data.category(t.category_id).map(|c| c.name.clone()).unwrap_or_else(|| "Other".into())
        }
        None => t.kind.label().into(),
    }
}

/// The statement's rows for `account` (a bank account, e-wallet or credit
/// card), newest first, each with a suggestion and ticked unless Runway
/// already counts it.
pub fn review(data: &AppData, account: u64, statement: &Statement) -> Vec<ImportRow> {
    let on_card = data.card(account).is_some();
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut rows: Vec<ImportRow> = statement
        .rows
        .iter()
        .map(|r| {
            let signed = if on_card && r.plain_amount { -r.amount } else { r.amount };
            let description = r.description.strip_prefix("VISA-").unwrap_or(&r.description).to_string();
            let mut row = ImportRow {
                date: r.date,
                date_guessed: r.date_guessed,
                recipient: if signed < 0 { sent_to(&description) } else { None },
                description,
                to_self: false,
                money_in: signed > 0,
                amount: signed.abs(),
                found: Found::New,
                choice: Choice::Income,
                include: true,
                bank_ref: bank_ref(r, statement.from_screenshots, &mut seen),
                salary: None,
            };
            row.to_self =
                row.recipient.as_ref().is_some_and(|name| statement.intro.iter().any(|line| same_person(line, name)));
            row.choice = suggest(data, account, &row);
            let allowed = choices(data, account, row.money_in);
            if !allowed.iter().any(|(c, _)| *c == row.choice)
                && let Some((first, _)) = allowed.first()
            {
                row.choice = *first;
            }
            row
        })
        .collect();

    let imported: HashMap<&str, u64> =
        data.transactions.iter().filter_map(|t| Some((t.bank_ref.as_deref()?, t.id))).collect();
    // Each recorded transaction explains one row at most.
    let mut used: HashSet<u64> = HashSet::new();
    for row in &mut rows {
        if let Some(id) = imported.get(row.bank_ref.as_str()) {
            used.insert(*id);
            row.found = Found::Imported;
        }
    }
    for row in rows.iter_mut().filter(|r| r.found == Found::New) {
        let signed = if row.money_in { row.amount } else { -row.amount };
        let twin = data
            .transactions
            .iter()
            .filter(|t| !used.contains(&t.id))
            .filter(|t| {
                let days = (t.date - row.date).num_days().abs();
                match &t.bank_ref {
                    None => days <= SAME_WITHIN_DAYS,
                    // A move seen from the other account's statement.
                    Some(_) if t.kind.is_transfer() && t.account.is_some() && t.debit.is_some() => days <= SAME_WITHIN_DAYS,
                    // References are only comparable between files.
                    Some(r) if statement.from_screenshots || r.starts_with(FROM_SCREENSHOT) => days <= SAME_ENTRY_WITHIN_DAYS,
                    // Another entry, with a reference of its own.
                    Some(_) => false,
                }
            })
            .filter(|t| flow(data, account, t) == signed || recorded_as_cash(t, row))
            .min_by_key(|t| ((t.date - row.date).num_days().abs(), t.id));
        if let Some(t) = twin {
            used.insert(t.id);
            row.found = Found::Similar { name: name_of(data, t), date: t.date };
        } else if looks_like_salary(data, account, row) {
            row.found = Found::Salary;
        }
    }
    for row in &mut rows {
        row.include = row.found == Found::New;
    }
    // Each unconfirmed payday is answered by the salary row closest to it.
    let last = rows.iter().map(|r| YearMonth::of(r.date)).max();
    for pay in last.map(|m| data.unconfirmed_salaries(m.next())).unwrap_or_default() {
        let days = |r: &ImportRow| (pay.latest - r.date).num_days().abs();
        if let Some(row) = rows
            .iter_mut()
            .filter(|r| r.found == Found::Salary && r.salary.is_none() && pay.account == account)
            .filter(|r| days(r) <= PAYDAY_WITHIN_DAYS)
            .min_by_key(|r| days(r))
        {
            row.salary = Some(pay);
        }
    }
    rows.sort_by_key(|r| std::cmp::Reverse(r.date));
    rows
}

/// Typed in without saying which account it was.
fn recorded_as_cash(t: &Transaction, row: &ImportRow) -> bool {
    let kind = match row.choice {
        Choice::Spend(_) => TxKind::Expense,
        Choice::Income => TxKind::Income,
        _ => return false,
    };
    t.kind == kind && t.amount == row.amount && t.account.is_none() && t.debit.is_none()
}

/// Identifies a row across imports. Banks reuse one reference for a purchase
/// and its fee, so the amount is part of it; rows still equal are numbered.
fn bank_ref(r: &StatementRow, from_screenshot: bool, seen: &mut HashMap<String, usize>) -> String {
    let id = if r.reference.is_empty() {
        format!("{} {} {}", r.date, r.description.to_lowercase(), r.balance.unwrap_or(0))
    } else {
        r.reference.clone()
    };
    let source = if from_screenshot { FROM_SCREENSHOT } else { "" };
    let key = format!("{source}{id}#{}", r.amount);
    let n = seen.entry(key.clone()).or_insert(0);
    *n += 1;
    if *n == 1 { key } else { format!("{key}~{n}") }
}

impl AppData {
    /// Records the ticked rows on `account`, all or none. Returns the new ids.
    pub fn import_rows(&mut self, account: u64, rows: &[ImportRow]) -> Result<Vec<u64>, DataError> {
        if self.debit_account(account).is_none() && self.card(account).is_none() {
            return Err(DataError::NotFound);
        }
        let on_card = self.card(account).is_some();
        let mut next = self.clone();
        let mut ids = Vec::new();
        for row in rows.iter().filter(|r| r.include) {
            let mut input = TxInput {
                kind: TxKind::Expense,
                amount: row.amount,
                category_id: OTHER_CATEGORY_ID,
                date: row.date,
                note: row.description.clone(),
                account: None,
                goal: None,
                debit: Some(account),
                recipient: None,
            };
            match (row.choice, row.money_in) {
                (Choice::Spend(category), false) => {
                    input.category_id = category;
                    if on_card {
                        (input.account, input.debit) = (Some(account), None);
                    }
                    if let Some(name) = &row.recipient {
                        input.note = String::new();
                        input.recipient = Some(name.clone());
                    }
                }
                (Choice::Income, true) if !on_card => input.kind = TxKind::Income,
                (Choice::Move(other), money_in) if !on_card => {
                    input.kind = TxKind::Move;
                    (input.debit, input.account) = if money_in { (other, Some(account)) } else { (Some(account), other) };
                }
                (Choice::PayCard(card), false) if !on_card => {
                    input.kind = TxKind::CardPayment;
                    input.account = Some(card);
                }
                (Choice::Savings(savings), money_in) if !on_card => {
                    input.kind = if money_in { TxKind::SavingsWithdrawal } else { TxKind::SavingsDeposit };
                    input.account = Some(savings);
                }
                (Choice::Loan(loan), money_in) if !on_card => {
                    input.kind = if money_in { TxKind::LoanReceived } else { TxKind::LoanPayment };
                    input.account = Some(loan);
                }
                (Choice::CardPaid(from), true) if on_card => {
                    input.kind = TxKind::CardPayment;
                    (input.account, input.debit) = (Some(account), from);
                }
                _ => return Err(DataError::NotFound),
            }
            let id = next.add_transaction(input)?;
            // Added again on purpose: a second entry, not the same one.
            if row.found != Found::Imported
                && let Some(t) = next.transactions.iter_mut().find(|t| t.id == id)
            {
                t.bank_ref = Some(row.bank_ref.clone());
            }
            ids.push(id);
        }
        for row in rows.iter().filter(|r| r.confirms_salary()) {
            if let Some(pay) = row.salary {
                // Like the other rows: one from the day the balance was copied is in it.
                let in_balance = next.debit_account(account).is_some_and(|a| row.date <= a.balance_date);
                ids.push(next.salary_arrived(pay, row.date, row.amount, in_balance)?);
            }
        }
        *self = next;
        Ok(ids)
    }

    /// Takes an import back out.
    pub fn undo_import(&mut self, ids: &[u64]) {
        self.transactions.retain(|t| !ids.contains(&t.id));
        self.salary_receipts.retain(|r| !ids.contains(&r.id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::debit::{AccountKind, DebitInput, debit_balance_on};
    use crate::model::CardInput;
    use crate::statement::BalanceCheck;

    fn d(m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, m, day).unwrap()
    }

    fn row(date: NaiveDate, reference: &str, description: &str, amount: i64) -> StatementRow {
        StatementRow {
            date,
            description: description.into(),
            reference: reference.into(),
            amount,
            balance: None,
            plain_amount: false,
            date_guessed: false,
        }
    }

    fn statement(rows: Vec<StatementRow>) -> Statement {
        Statement {
            rows,
            intro: vec!["Juan Dela Cruz".into()],
            check: BalanceCheck::NoBalance,
            unread: 0,
            from_screenshots: false,
            repeats: 0,
        }
    }

    /// A bank account (paydays 15 and 30, salary 40,000) and an e-wallet.
    fn setup() -> (AppData, u64, u64) {
        let mut data = AppData::default();
        data.settings.salary = 4_000_000;
        let acct = |name: &str, paydays, kind| DebitInput { name: name.into(), paydays, kind };
        let bank = data.add_debit(acct("Union", vec![15, 30], AccountKind::Bank), 1_000_000, d(12, 1)).unwrap();
        let wallet = data.add_debit(acct("GCash", vec![], AccountKind::EWallet), 0, d(12, 1)).unwrap();
        (data, bank, wallet)
    }

    fn card(data: &mut AppData, name: &str) -> u64 {
        data.add_card(CardInput {
            name: name.into(),
            limit: 5_000_000,
            due_day: 10,
            statement_day: None,
            apr_bps: 0,
            opening_balance: 0,
            opening_date: d(10, 1),
            opening_billed: None,
        })
        .unwrap()
    }

    fn typed(data: &mut AppData, note: &str, amount: i64, category: u64, date: NaiveDate, debit: Option<u64>) -> u64 {
        data.add_transaction(TxInput {
            kind: TxKind::Expense,
            amount,
            category_id: category,
            date,
            note: note.into(),
            account: None,
            goal: None,
            debit,
            recipient: None,
        })
        .unwrap()
    }

    fn category(data: &AppData, name: &str) -> u64 {
        data.categories.iter().find(|c| c.name == name).unwrap().id
    }

    #[test]
    fn suggests_what_each_row_is() {
        let (mut data, bank, _) = setup();
        let atome = card(&mut data, "Atome");
        let fun = category(&data, "Fun & hobbies");
        let bills = category(&data, "Bills & utilities");
        typed(&mut data, "Spotify", 16_900, fun, d(9, 27), None);
        let rows = review(
            &data,
            bank,
            &statement(vec![
                row(d(11, 20), "1", "VISA-Spotify P49C Stockholm SE", -16_900),
                row(d(11, 19), "2", "Sent to JUAN DELA CRUZ GXI 166821", -200_000),
                row(d(11, 18), "3", "OFF-US ATM WITHDRAWAL", -100_000),
                row(d(11, 17), "3", "OFF-US FEE", -1_800),
                row(d(11, 16), "4", "Sent to Atome Card AUB 460839", -780_611),
                row(d(11, 9), "5", "Sent to M** JE*****R M. GXI 436775", -100_100),
                row(d(11, 8), "6", "Interest 11-01-2026", 228),
                row(d(11, 7), "7", "SOME SHOP", -5_000),
                row(d(11, 6), "8", "BILLS PAYMENT", -528_958),
            ]),
        );
        let got: Vec<Choice> = rows.iter().map(|r| r.choice).collect();
        assert_eq!(
            got,
            [
                Choice::Spend(fun),
                Choice::Move(None),
                Choice::Spend(OTHER_CATEGORY_ID),
                Choice::Spend(bills),
                Choice::PayCard(atome),
                Choice::Spend(OTHER_CATEGORY_ID),
                Choice::Income,
                Choice::Spend(OTHER_CATEGORY_ID),
                Choice::Spend(bills),
            ]
        );
        assert!(rows.iter().all(|r| r.include && r.found == Found::New));
        assert!(rows[1].to_self && !rows[5].to_self);
        assert_eq!(rows[5].recipient.as_deref(), Some("M** JE*****R M."));
    }

    #[test]
    fn salary_is_left_out() {
        let (mut data, bank, wallet) = setup();
        let s = statement(vec![
            row(d(11, 26), "1", "INREM VIA PCHC", 1_468_750),
            row(d(11, 12), "2", "INREM VIA PCHC", 2_241_911),
            row(d(11, 5), "3", "INREM VIA PCHC", 2_000_000),
            row(d(11, 14), "4", "Interest", 228),
        ]);
        let found = |data: &AppData, account| review(data, account, &s).into_iter().map(|r| r.found).collect::<Vec<_>>();
        assert_eq!(found(&data, bank), [Found::Salary, Found::New, Found::Salary, Found::New]);
        assert!(!review(&data, bank, &s)[0].include);
        // Salary goes to the other account, so this is something else.
        assert!(found(&data, wallet).iter().all(|f| *f == Found::New));
        // No paydays set: the amount decides.
        data.debit_accounts[0].paydays.clear();
        assert_eq!(found(&data, bank), [Found::Salary, Found::New, Found::Salary, Found::Salary]);
        data.settings.salary = 0;
        assert!(found(&data, bank).iter().all(|f| *f == Found::New));
    }

    #[test]
    fn income_can_be_corrected_to_the_users_own_savings() {
        use crate::accounts::savings_status;
        use crate::analysis::MonthSummary;
        let (mut data, _, wallet) = setup();
        data.settings.salary = 0;
        let savings = data.add_savings("Maribank", 5_000_000).unwrap();
        let s = statement(vec![row(d(12, 12), "1", "Others", 3_466_918)]);
        let id = data.import_rows(wallet, &review(&data, wallet, &s)).unwrap()[0];
        let month = YearMonth::new(2026, 12);
        let state = |data: &AppData| {
            (
                MonthSummary::compute(data, month, d(12, 20)).income(),
                savings_status(data, &data.savings[0], month).balance,
                debit_balance_on(data, data.debit_account(wallet).unwrap(), d(12, 20)),
            )
        };
        assert_eq!(state(&data), (3_466_918, 5_000_000, 3_466_918));
        let input = TxInput {
            kind: TxKind::SavingsWithdrawal,
            amount: 3_466_918,
            category_id: OTHER_CATEGORY_ID,
            date: d(12, 12),
            note: "Others".into(),
            account: Some(savings),
            goal: None,
            debit: Some(wallet),
            recipient: None,
        };
        data.update_transaction(id, input).unwrap();
        // Not income, off the savings, and the wallet still holds it.
        assert_eq!(state(&data), (0, 1_533_082, 3_466_918));
        // Still the same bank entry, and the next one like it is suggested right.
        assert_eq!(review(&data, wallet, &s)[0].found, Found::Imported);
        let next = statement(vec![row(d(12, 18), "2", "Others", 100_000)]);
        assert_eq!(review(&data, wallet, &next)[0].choice, Choice::Savings(savings));
    }

    #[test]
    fn loan_rows() {
        let (mut data, bank, _) = setup();
        let atome = card(&mut data, "Atome");
        let input = crate::loans::LoanInput {
            name: "Atome cash loan".into(),
            received: 500_000,
            payment: 190_000,
            months: 3,
            first_due: d(12, 15),
            paid_before: 0,
        };
        let loan = data.add_loan(input, None, NaiveDate::from_ymd_opt(2026, 1, 1).unwrap()).unwrap();
        let s = statement(vec![
            row(d(12, 15), "1", "Sent to Atome AUB 460839", -190_000),
            row(d(12, 14), "2", "Sent to Atome AUB 460839", -78_000),
            row(d(12, 2), "3", "Atome", 500_000),
        ]);
        let mut rows = review(&data, bank, &s);
        assert_eq!((rows[0].choice, rows[1].choice), (Choice::Loan(loan), Choice::PayCard(atome)));
        assert!(choices(&data, bank, true).iter().any(|(c, l)| *c == Choice::Loan(loan) && l == "Borrowed: Atome cash loan"));
        rows[2].choice = Choice::Loan(loan);
        data.import_rows(bank, &rows).unwrap();
        let kinds: Vec<TxKind> = data.transactions.iter().map(|t| t.kind).collect();
        assert_eq!(kinds, [TxKind::LoanPayment, TxKind::CardPayment, TxKind::LoanReceived]);
        assert_eq!(crate::loans::loan_statuses(&data, d(12, 20))[0].left, 380_000);
    }

    #[test]
    fn a_salary_row_confirms_its_payday() {
        let (mut data, bank, _) = setup();
        data.ask_for_salaries(d(12, 20));
        // Paydays 15 and 30: Dec 30 is a holiday, so it came on the 28th.
        let s = statement(vec![row(d(12, 28), "1", "Payroll", 2_100_000), row(d(12, 27), "2", "Coffee", -15_000)]);
        let rows = review(&data, bank, &s);
        assert!(rows[0].confirms_salary() && !rows[0].include && !rows[1].confirms_salary());
        let ids = data.import_rows(bank, &rows).unwrap();
        assert_eq!((ids.len(), data.transactions.len()), (2, 1));
        assert_eq!((data.salary_receipts[0].date, data.salary_receipts[0].amount), (d(12, 28), 2_100_000));
        assert!(!review(&data, bank, &s)[0].confirms_salary());
        data.undo_import(&ids);
        assert!(data.salary_receipts.is_empty() && data.transactions.is_empty());
        // Ticked: recorded as extra income instead.
        let mut rows = review(&data, bank, &s);
        rows[0].include = true;
        data.import_rows(bank, &rows).unwrap();
        assert!(data.salary_receipts.is_empty());
    }

    #[test]
    fn entries_already_typed_in_are_left_out_once() {
        let (mut data, bank, _) = setup();
        typed(&mut data, "Lunch", 24_500, 5, d(11, 3), Some(bank));
        typed(&mut data, "Netflix", 54_900, 7, d(11, 8), None);
        let on_card = card(&mut data, "Visa");
        let c = typed(&mut data, "Shoes", 99_900, 6, d(11, 8), None);
        data.transactions.iter_mut().find(|t| t.id == c).unwrap().account = Some(on_card);
        let rows = review(
            &data,
            bank,
            &statement(vec![
                row(d(11, 9), "1", "SHOE SHOP", -99_900),
                row(d(11, 7), "2", "NETFLIX", -54_900),
                row(d(11, 5), "3", "JOLLIBEE", -24_500),
                row(d(11, 4), "4", "JOLLIBEE", -24_500),
                row(d(11, 1), "5", "Refund", 24_500),
            ]),
        );
        let similar = |name: &str, date| Found::Similar { name: name.into(), date };
        let found: Vec<Found> = rows.iter().map(|r| r.found.clone()).collect();
        assert_eq!(
            found,
            [Found::New, similar("Netflix", d(11, 8)), similar("Lunch", d(11, 3)), Found::New, Found::New]
        );
        assert_eq!(rows.iter().filter(|r| r.include).count(), 3);
    }

    #[test]
    fn importing_again_adds_nothing() {
        let (mut data, bank, _) = setup();
        let s = statement(vec![
            row(d(11, 29), "S1", "ATM WITHDRAWAL", -100_000),
            row(d(11, 29), "S1", "OFF-US FEE", -1_800),
            // Two equal coffees, and no reference to tell them apart.
            row(d(11, 28), "", "COFFEE", -15_000),
            row(d(11, 28), "", "COFFEE", -15_000),
        ]);
        let rows = review(&data, bank, &s);
        assert_eq!(rows.iter().filter(|r| r.include).count(), 4);
        let ids = data.import_rows(bank, &rows).unwrap();
        assert_eq!(ids.len(), 4);
        // Edited since.
        let t = data.transactions.iter_mut().find(|t| t.id == ids[1]).unwrap();
        (t.note, t.category_id, t.amount) = ("Bank fee".into(), 1, 2_000);
        let again = review(&data, bank, &s);
        assert!(again.iter().all(|r| r.found == Found::Imported && !r.include));
        assert!(data.import_rows(bank, &again).unwrap().is_empty());
        // A new withdrawal like an imported one is still new.
        let later = statement(vec![row(d(11, 30), "S9", "ATM WITHDRAWAL", -100_000)]);
        assert_eq!(review(&data, bank, &later)[0].found, Found::New);
        data.undo_import(&ids);
        assert!(data.transactions.is_empty());
    }

    #[test]
    fn records_each_choice_and_learns_from_it() {
        let (mut data, bank, wallet) = setup();
        let visa = card(&mut data, "Visa");
        let fund = data.add_savings("Fund", 0).unwrap();
        let s = statement(vec![
            row(d(11, 9), "1", "Sent to Maria BPI 123456", -100),
            row(d(11, 8), "2", "Sent to JUAN DELA CRUZ GXI 1234", -200),
            row(d(11, 7), "3", "BILLS PAYMENT", -300),
            row(d(11, 6), "4", "AUTO SAVE", -400),
            row(d(11, 5), "5", "TOP UP", 500),
            row(d(11, 4), "6", "Interest", 600),
        ]);
        let mut rows = review(&data, bank, &s);
        rows[1].choice = Choice::Move(Some(wallet));
        rows[2].choice = Choice::PayCard(visa);
        rows[3].choice = Choice::Savings(fund);
        rows[4].choice = Choice::Move(Some(wallet));
        for r in &rows {
            assert!(choices(&data, bank, r.money_in).iter().any(|(c, _)| *c == r.choice), "{r:?}");
        }
        let ids = data.import_rows(bank, &rows).unwrap();
        let got: Vec<_> = ids
            .iter()
            .map(|id| data.transactions.iter().find(|t| t.id == *id).unwrap())
            .map(|t| (t.kind, t.amount, t.debit, t.account))
            .collect();
        assert_eq!(
            got,
            [
                (TxKind::Expense, 100, Some(bank), None),
                (TxKind::Move, 200, Some(bank), Some(wallet)),
                (TxKind::CardPayment, 300, Some(bank), Some(visa)),
                (TxKind::SavingsDeposit, 400, Some(bank), Some(fund)),
                (TxKind::Move, 500, Some(wallet), Some(bank)),
                (TxKind::Income, 600, Some(bank), None),
            ]
        );
        assert_eq!(data.transactions[0].recipient.as_deref(), Some("Maria"));
        // Next month's statement is filed the same way.
        let next: Vec<StatementRow> = s
            .rows
            .iter()
            .map(|r| StatementRow { date: r.date + chrono::Days::new(30), reference: format!("9{}", r.reference), ..r.clone() })
            .collect();
        let next = review(&data, bank, &statement(next));
        assert_eq!(next.iter().map(|r| r.choice).collect::<Vec<_>>(), rows.iter().map(|r| r.choice).collect::<Vec<_>>());
        // The wallet's own statement shows the same two moves.
        let other = statement(vec![
            row(d(11, 8), "G1", "Received from bank", 200),
            row(d(11, 5), "G2", "Sent to bank", -500),
        ]);
        assert!(review(&data, wallet, &other).iter().all(|r| matches!(r.found, Found::Similar { .. })));
    }

    #[test]
    fn credit_card_statement() {
        let (mut data, bank, _) = setup();
        let visa = card(&mut data, "Visa");
        let mut rows = vec![row(d(11, 9), "", "LAZADA", 125_000), row(d(11, 5), "", "PAYMENT THANK YOU", 500_000)];
        rows[0].plain_amount = true;
        let mut rows = review(&data, visa, &statement(rows));
        assert_eq!(rows[0].choice, Choice::Spend(OTHER_CATEGORY_ID));
        assert_eq!(rows[1].choice, Choice::CardPaid(None));
        rows[1].choice = Choice::CardPaid(Some(bank));
        data.import_rows(visa, &rows).unwrap();
        let got: Vec<_> = data.transactions.iter().map(|t| (t.kind, t.amount, t.account, t.debit)).collect();
        assert_eq!(
            got,
            [(TxKind::Expense, 125_000, Some(visa), None), (TxKind::CardPayment, 500_000, Some(visa), Some(bank))]
        );
    }

    #[test]
    fn rows_from_the_day_the_balance_was_set_are_in_it() {
        let (mut data, bank, _) = setup();
        let s = statement(vec![
            row(d(12, 2), "3", "SHOP", -30_000),
            row(d(12, 1), "2", "SHOP", -20_000),
            row(d(11, 30), "1", "SHOP", -10_000),
        ]);
        let rows = review(&data, bank, &s);
        data.import_rows(bank, &rows).unwrap();
        let account = data.debit_account(bank).unwrap().clone();
        assert_eq!(debit_balance_on(&data, &account, d(12, 2)), 1_000_000 - 30_000);
    }

    #[test]
    fn a_failed_import_changes_nothing() {
        let (mut data, bank, _) = setup();
        let mut rows = review(&data, bank, &statement(vec![row(d(11, 2), "1", "A", -1), row(d(11, 1), "2", "B", -1)]));
        rows[1].choice = Choice::PayCard(999);
        let before = data.clone();
        assert!(data.import_rows(bank, &rows).is_err());
        assert!(data.import_rows(999, &rows).is_err());
        assert_eq!(data, before);
    }

    #[test]
    fn same_statement_on_two_devices_counts_once() {
        let (base, bank, _) = setup();
        let s = statement(vec![row(d(11, 2), "1", "A", -100), row(d(11, 1), "2", "B", -200)]);
        let (mut phone, mut laptop) = (base.clone(), base.clone());
        phone.import_rows(bank, &review(&phone, bank, &s)).unwrap();
        typed(&mut laptop, "Other", 5, 1, d(11, 20), None);
        laptop.import_rows(bank, &review(&laptop, bank, &s)).unwrap();
        let merged = crate::sync::merge(Some(&base), &phone, &laptop);
        assert_eq!(merged.transactions.len(), 3);
    }

    #[test]
    fn screenshots_match_earlier_imports_despite_wording() {
        let (mut data, bank, _) = setup();
        let shots = |rows| Statement { from_screenshots: true, ..statement(rows) };
        let first = shots(vec![
            row(d(11, 28), "", "Coffee Shop", -15_000),
            row(d(11, 28), "", "Coffee Shop", -15_000),
            row(d(11, 20), "", "GRAB", -20_000),
        ]);
        let rows = review(&data, bank, &first);
        assert_eq!(data.import_rows(bank, &rows).unwrap().len(), 3);
        // Read again: one row worded differently, one coffee more than before.
        let again = shots(vec![
            row(d(11, 28), "", "Coffee Shop", -15_000),
            row(d(11, 28), "", "COFFEE SHOP MNL", -15_000),
            row(d(11, 28), "", "Coffee stand", -15_000),
            row(d(11, 20), "", "Grab Taxi", -20_000),
        ]);
        let found: Vec<bool> = review(&data, bank, &again).iter().map(|r| r.include).collect();
        assert_eq!(found, [false, false, true, false]);
        // The bank's own file, a day off, knows it too. Two days is another ride.
        let file = statement(vec![row(d(11, 21), "R1", "GRAB PH", -20_000), row(d(11, 18), "R2", "GRAB PH", -20_000)]);
        let found: Vec<bool> = review(&data, bank, &file).iter().map(|r| r.include).collect();
        assert_eq!(found, [false, true]);
    }

    #[test]
    fn older_data_has_no_bank_ref() {
        let json = r#"{"id":5,"kind":"expense","amount":100,"category_id":1,"date":"2026-12-01"}"#;
        let t: Transaction = serde_json::from_str(json).unwrap();
        assert_eq!(t.bank_ref, None);
    }
}
