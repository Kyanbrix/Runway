//! Reading a bank or e-wallet statement: from text placed on PDF pages, or
//! spreadsheet cells, to a list of transactions. Unlocking the file and pulling
//! that text out happens in the `statement-file` crate.
//!
//! The table is found by its header row (Date, Description, Debit, Credit...),
//! so any statement laid out that way can be read. When it has a running
//! balance, every row is checked against it.

use chrono::NaiveDate;

/// A piece of text on a PDF page. `y` grows upwards, as in PDF.
#[derive(Debug, Clone, PartialEq)]
pub struct TextRun {
    pub x0: f32,
    pub x1: f32,
    pub y: f32,
    pub size: f32,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatementRow {
    pub date: NaiveDate,
    pub description: String,
    /// The bank's reference number, empty if it gives none.
    pub reference: String,
    /// In cents: positive is money in, negative is money out.
    pub amount: i64,
    pub balance: Option<i64>,
    /// From a single "Amount" column without CR/DR. Credit cards list purchases
    /// as plain amounts there, so on a card the sign means the opposite.
    pub plain_amount: bool,
    /// No date was in view; this one comes from the screenshot before.
    pub date_guessed: bool,
}

/// How the rows compare with the statement's running balance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BalanceCheck {
    Matches,
    /// This many rows don't follow from the one next to them.
    Off(usize),
    /// The statement has no running balance to check against.
    NoBalance,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Statement {
    /// As listed in the file (banks differ on newest or oldest first).
    pub rows: Vec<StatementRow>,
    /// Text above the table, where the account holder's name is.
    pub intro: Vec<String>,
    pub check: BalanceCheck,
    /// Dated lines whose amount couldn't be read.
    pub unread: usize,
    /// Read by AI from pictures (see `screenshots.rs`), so wording may differ
    /// from one reading to the next.
    pub from_screenshots: bool,
    /// Rows seen on more than one screenshot, listed once.
    pub repeats: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
    Date,
    Description,
    Reference,
    Debit,
    Credit,
    Amount,
    Balance,
    Other,
}

impl Field {
    fn is_money(self) -> bool {
        matches!(self, Field::Debit | Field::Credit | Field::Amount | Field::Balance)
    }

    fn of(label: &str) -> Field {
        let words: Vec<String> = label
            .to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty() && !matches!(*w, "php" | "peso" | "pesos"))
            .map(str::to_string)
            .collect();
        match words.join(" ").as_str() {
            "date" | "transaction date" | "trans date" | "tran date" | "txn date" | "posting date" | "post date"
            | "date posted" | "value date" | "date and time" | "date time" | "transaction date and time" => Field::Date,
            "description" | "transaction description" | "particulars" | "details" | "transaction details" | "transaction"
            | "transactions" | "remarks" | "merchant" | "narrative" => Field::Description,
            "ref" | "ref no" | "ref number" | "reference" | "reference no" | "reference number" | "transaction id"
            | "transaction reference" => Field::Reference,
            "debit" | "debits" | "debit amount" | "withdrawal" | "withdrawals" | "money out" | "paid out" => Field::Debit,
            "credit" | "credits" | "credit amount" | "deposit" | "deposits" | "money in" | "paid in" => Field::Credit,
            "amount" | "amount in" | "transaction amount" | "total amount" => Field::Amount,
            "balance" | "running balance" | "ending balance" | "available balance" | "account balance" => Field::Balance,
            _ => Field::Other,
        }
    }
}

struct Column {
    field: Field,
    x0: f32,
    x1: f32,
}

/// Text of one table line, before dates and amounts are understood.
#[derive(Default)]
struct RawRow {
    date: String,
    description: String,
    reference: String,
    debit: String,
    credit: String,
    amount: String,
    balance: String,
}

impl RawRow {
    fn from_cells(cells: impl IntoIterator<Item = (Field, String)>) -> RawRow {
        let mut row = RawRow::default();
        for (field, text) in cells {
            let slot = match field {
                Field::Date => &mut row.date,
                Field::Description => &mut row.description,
                Field::Reference => &mut row.reference,
                Field::Debit => &mut row.debit,
                Field::Credit => &mut row.credit,
                Field::Amount => &mut row.amount,
                Field::Balance => &mut row.balance,
                Field::Other => continue,
            };
            // With two date columns (transaction and posting) the first counts.
            if field == Field::Date && !slot.is_empty() {
                continue;
            }
            join(slot, &text);
        }
        row
    }

    /// The rest of a description too long for one line.
    fn is_wrapped_text(&self) -> bool {
        !(self.description.is_empty() && self.reference.is_empty())
            && [&self.date, &self.debit, &self.credit, &self.amount, &self.balance].iter().all(|s| s.is_empty())
    }
}

fn join(into: &mut String, text: &str) {
    for word in text.split_whitespace() {
        if !into.is_empty() {
            into.push(' ');
        }
        into.push_str(word);
    }
}

fn is_header(fields: &[Field]) -> bool {
    let has = |f| fields.contains(&f);
    has(Field::Date) && has(Field::Description) && (has(Field::Debit) || has(Field::Credit) || has(Field::Amount))
}

/// Reads the pages of a PDF. `None` if no table of transactions was found.
pub fn from_pages(pages: &[Vec<TextRun>]) -> Option<Statement> {
    let mut columns: Vec<Column> = Vec::new();
    let mut rows: Vec<RawRow> = Vec::new();
    let mut intro = Vec::new();
    for page in pages {
        // Where the last table line was, while the next may still belong to it.
        let mut open: Option<f32> = None;
        for line in lines(page) {
            if let Some(header) = header_columns(&line) {
                columns = header;
                open = None;
                continue;
            }
            if columns.is_empty() {
                intro.push(line.iter().map(|r| r.text.trim()).collect::<Vec<_>>().join(" "));
                // The name may share its line with a box beside it.
                intro.extend(line.iter().map(|r| r.text.trim().to_string()));
                continue;
            }
            let (y, size) = (line[0].y, line[0].size);
            let mut row = RawRow::from_cells(cells(line, &columns));
            if looks_like_date(&row.date) {
                rows.push(row);
                open = Some(y);
            } else if row.is_wrapped_text()
                && open.is_some_and(|last| last - y <= size * 2.2)
                && let Some(last) = rows.last_mut()
            {
                join(&mut last.description, &std::mem::take(&mut row.description));
                join(&mut last.reference, &row.reference);
                open = Some(y);
            } else {
                open = None;
            }
        }
    }
    finish(rows, intro)
}

/// Reads spreadsheet sheets (rows of cells as text); the first with a table of
/// transactions wins.
pub fn from_sheets(sheets: &[Vec<Vec<String>>]) -> Option<Statement> {
    sheets.iter().find_map(|sheet| {
        let mut fields: Vec<Field> = Vec::new();
        let mut rows: Vec<RawRow> = Vec::new();
        let mut intro = Vec::new();
        let mut open = false;
        for line in sheet {
            let labels: Vec<Field> = line.iter().map(|c| Field::of(c)).collect();
            if is_header(&labels) {
                fields = labels;
                open = false;
                continue;
            }
            if fields.is_empty() {
                intro.extend(line.iter().map(|c| c.trim().to_string()).filter(|c| !c.is_empty()));
                continue;
            }
            let row = RawRow::from_cells(fields.iter().copied().zip(line.iter().cloned()));
            if looks_like_date(&row.date) {
                rows.push(row);
                open = true;
            } else if open
                && row.is_wrapped_text()
                && let Some(last) = rows.last_mut()
            {
                join(&mut last.description, &row.description);
                join(&mut last.reference, &row.reference);
            } else {
                open = false;
            }
        }
        finish(rows, intro)
    })
}

/// Text grouped into lines, top to bottom, each left to right.
fn lines(page: &[TextRun]) -> Vec<Vec<TextRun>> {
    let mut runs: Vec<TextRun> = page.iter().filter(|r| !r.text.trim().is_empty()).cloned().collect();
    runs.sort_by(|a, b| b.y.total_cmp(&a.y));
    let mut lines: Vec<Vec<TextRun>> = Vec::new();
    for run in runs {
        match lines.last_mut() {
            Some(line) if line[0].y - run.y <= 2.5 => line.push(run),
            _ => lines.push(vec![run]),
        }
    }
    for line in &mut lines {
        line.sort_by(|a, b| a.x0.total_cmp(&b.x0));
    }
    lines
}

/// Whether two runs are words of the same phrase.
fn adjacent(a: &TextRun, b: &TextRun) -> bool {
    b.x0 - a.x1 < a.size * 0.45
}

fn append(a: &mut TextRun, b: &TextRun) {
    // Some PDFs place every letter separately.
    if b.x0 - a.x1 > a.size * 0.12 && !a.text.ends_with(' ') {
        a.text.push(' ');
    }
    a.text.push_str(&b.text);
    a.x1 = a.x1.max(b.x1);
}

fn header_columns(line: &[TextRun]) -> Option<Vec<Column>> {
    let mut labels: Vec<TextRun> = Vec::new();
    for run in line {
        match labels.last_mut() {
            Some(last) if adjacent(last, run) => append(last, run),
            _ => labels.push(run.clone()),
        }
    }
    let columns: Vec<Column> =
        labels.iter().map(|r| Column { field: Field::of(&r.text), x0: r.x0, x1: r.x1 }).collect();
    let fields: Vec<Field> = columns.iter().map(|c| c.field).collect();
    is_header(&fields).then_some(columns)
}

fn is_currency_mark(text: &str) -> bool {
    matches!(text.trim(), "PHP" | "Php" | "₱" | "P" | "-" | "+")
}

/// An amount as statements print them, with centavos. Reference numbers
/// have none.
fn looks_like_money(text: &str) -> bool {
    parse_money(text).is_some() && text.contains('.')
}

fn cells(line: Vec<TextRun>, columns: &[Column]) -> Vec<(Field, String)> {
    let starts_column = |r: &TextRun| columns.iter().any(|c| (c.x0 - r.x0).abs() < 1.5);
    let mut merged: Vec<TextRun> = Vec::new();
    for run in line {
        match merged.last_mut() {
            Some(last)
                if adjacent(last, &run)
                    && (is_currency_mark(&last.text) || !(looks_like_money(&run.text) || starts_column(&run))) =>
            {
                append(last, &run)
            }
            _ => merged.push(run),
        }
    }
    merged
        .into_iter()
        .filter_map(|run| {
            let money = looks_like_money(&run.text);
            // Banks line a column up with its heading on the left, the right
            // or the middle, and wide amounts reach under the next heading.
            let distance = |c: &Column| {
                let middle = ((run.x0 + run.x1) - (c.x0 + c.x1)).abs() / 2.0;
                (run.x0 - c.x0).abs().min((run.x1 - c.x1).abs()).min(middle)
            };
            columns
                .iter()
                .filter(|c| c.field.is_money() == money)
                .min_by(|a, b| distance(a).total_cmp(&distance(b)))
                .map(|c| (c.field, run.text))
        })
        .collect()
}

/// `(cents, had a CR/DR mark)`. Money out is negative: "-5.00", "(5.00)",
/// "5.00-" and "5.00 DR".
pub(crate) fn parse_money(text: &str) -> Option<(i64, bool)> {
    let mut s: String = text.to_uppercase().chars().filter(|c| !c.is_whitespace() && *c != ',').collect();
    s = s.replace("PHP", "").replace('₱', "").replace('−', "-");
    let mut negative = false;
    let mut marked = false;
    if let Some(rest) = s.strip_suffix("CR") {
        s = rest.to_string();
        marked = true;
    } else if let Some(rest) = s.strip_suffix("DR") {
        s = rest.to_string();
        (marked, negative) = (true, true);
    }
    if let Some(inner) = s.strip_prefix('(').and_then(|r| r.strip_suffix(')')) {
        s = inner.to_string();
        negative = true;
    }
    if let Some(rest) = s.strip_prefix('-').or_else(|| s.strip_suffix('-')) {
        s = rest.to_string();
        negative = true;
    }
    let s = s.strip_prefix('+').unwrap_or(&s);
    let (whole, cents) = s.split_once('.').unwrap_or((s, ""));
    let digits = |t: &str| t.chars().all(|c| c.is_ascii_digit());
    if whole.is_empty() || !digits(whole) || !digits(cents) || cents.len() > 2 || whole.len() > 12 {
        return None;
    }
    let value = whole.parse::<i64>().ok()? * 100 + format!("{cents:0<2}").parse::<i64>().ok()?;
    Some((if negative { -value } else { value }, marked))
}

/// Philippine banks write month first; day first only when that can't be.
const DATE_FORMATS: [&str; 13] = [
    "%m/%d/%y", "%m/%d/%Y", "%Y-%m-%d", "%Y/%m/%d", "%m-%d-%Y", "%m-%d-%y", "%B %d, %Y", "%B %d %Y", "%d %B %Y",
    "%d-%B-%Y", "%d-%B-%y", "%d/%m/%Y", "%d/%m/%y",
];

fn parse_date(text: &str, format: &str) -> Option<NaiveDate> {
    let text = text.trim().replace('.', "");
    let (date, rest) = NaiveDate::parse_and_remainder(&text, format).ok()?;
    let year_ok = (2000..2100).contains(&chrono::Datelike::year(&date));
    // A time of day may follow.
    let ends = rest.is_empty() || rest.starts_with([' ', 'T', ',']);
    (year_ok && ends).then_some(date)
}

fn looks_like_date(text: &str) -> bool {
    DATE_FORMATS.iter().any(|f| parse_date(text, f).is_some())
}

fn finish(raw: Vec<RawRow>, intro: Vec<String>) -> Option<Statement> {
    // One file writes dates one way: take the format that fits most rows.
    let mut best = (0, DATE_FORMATS[0]);
    for f in DATE_FORMATS {
        let fits = raw.iter().filter(|r| parse_date(&r.date, f).is_some()).count();
        if fits > best.0 {
            best = (fits, f);
        }
    }
    let (_, format) = best;
    let mut rows = Vec::new();
    let mut unread = 0;
    for r in raw {
        let balance = parse_money(&r.balance).map(|(v, _)| v);
        let column = |text: &str| parse_money(text).map(|(v, _)| v.abs()).unwrap_or(0);
        let (amount, plain_amount) = match parse_money(&r.amount) {
            Some((v, marked)) => (v, !marked),
            None => (column(&r.credit) - column(&r.debit), false),
        };
        let date = parse_date(&r.date, format);
        match date {
            Some(date) if amount != 0 => rows.push(StatementRow {
                date,
                description: r.description,
                reference: r.reference,
                amount,
                balance,
                plain_amount,
                date_guessed: false,
            }),
            // "Beginning balance" and the like move no money.
            Some(_) if r.description.to_lowercase().contains("balance") => {}
            _ => unread += 1,
        }
    }
    if rows.is_empty() {
        return None;
    }
    let check = check_balance(&rows);
    Some(Statement { rows, intro, check, unread, from_screenshots: false, repeats: 0 })
}

/// Follows the running balance from row to row. Newest-first and oldest-first
/// lists both work, and so do credit cards, whose balance grows with spending.
pub(crate) fn check_balance(rows: &[StatementRow]) -> BalanceCheck {
    let steps: Vec<(&StatementRow, &StatementRow)> = rows
        .windows(2)
        .filter(|w| w[0].balance.is_some() && w[1].balance.is_some())
        .map(|w| (&w[0], &w[1]))
        .collect();
    if steps.is_empty() {
        return BalanceCheck::NoBalance;
    }
    let off = |newest_first: bool, sign: i64| {
        steps
            .iter()
            .filter(|(a, b)| {
                let (older, newer) = if newest_first { (b, a) } else { (a, b) };
                newer.balance != older.balance.map(|v| v + sign * newer.amount)
            })
            .count()
    };
    let fewest = [(true, 1), (false, 1), (true, -1), (false, -1)].map(|(n, s)| off(n, s)).into_iter().min();
    match fewest {
        Some(0) => BalanceCheck::Matches,
        Some(n) => BalanceCheck::Off(n),
        None => BalanceCheck::NoBalance,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, m, day).unwrap()
    }

    fn run(x0: f32, y: f32, text: &str) -> TextRun {
        TextRun { x0, x1: x0 + text.chars().count() as f32 * 4.6, y, size: 9.0, text: text.into() }
    }

    /// Right edge at 563, like the balance column.
    fn right(y: f32, text: &str) -> TextRun {
        let w = text.chars().count() as f32 * 4.6;
        TextRun { x0: 563.0 - w, x1: 563.0, y, size: 9.0, text: text.into() }
    }

    fn header(y: f32) -> Vec<TextRun> {
        vec![
            run(34.0, y, "Date"),
            run(79.0, y, "Check No."),
            run(134.0, y, "Ref. No."),
            run(189.0, y, "Description"),
            run(349.0, y, "Debit"),
            run(399.0, y, "Credit"),
            right(y, "Balance"),
        ]
    }

    fn line(y: f32, date: &str, reference: &str, text: &str, debit: &str, credit: &str, balance: &str) -> Vec<TextRun> {
        vec![
            run(34.0, y, date),
            run(79.0, y, ""),
            run(134.0, y, reference),
            run(189.0, y, text),
            run(349.0, y, debit),
            run(399.0, y, credit),
            right(y, balance),
        ]
    }

    /// A made-up statement in UnionBank's layout, newest first.
    fn pages() -> Vec<Vec<TextRun>> {
        let mut one = vec![
            run(30.0, 700.0, "Juan Dela Cruz"),
            run(312.0, 686.0, "Account Number"),
            run(30.0, 602.0, "TRANSACTION HISTORY AS OF DECEMBER 1, 2026"),
        ];
        one.extend(header(567.0));
        one.extend(line(537.0, "11/30/26", "UB100", "Sent to Maria BPI 123456", "PHP 3,300.00", "", "PHP 26,700.00"));
        one.extend(line(507.0, "11/29/26", "UB101", "INREM VIA PCHC", "", "PHP 14,687.50", "PHP 30,000.00"));
        one.extend(line(477.0, "11/28/26", "UB102", "Sent to JUAN DELA", "PHP 187.50", "", "PHP 15,312.50"));
        one.push(run(189.0, 467.0, "CRUZ GXI 654321"));
        one.push(run(30.0, 60.0, "For billing concerns, call us"));
        one.push(run(189.0, 50.0, "not part of the table"));
        let mut two = header(720.0);
        two.extend(line(690.0, "11/27/26", "UB103", "BILLS PAYMENT", "PHP 500.00", "", "PHP 15,500.00"));
        vec![one, two]
    }

    #[test]
    fn reads_a_pdf_table_across_pages() {
        let s = from_pages(&pages()).unwrap();
        let got: Vec<_> = s.rows.iter().map(|r| (r.date, r.reference.as_str(), r.description.as_str(), r.amount)).collect();
        assert_eq!(
            got,
            [
                (d(11, 30), "UB100", "Sent to Maria BPI 123456", -330_000),
                (d(11, 29), "UB101", "INREM VIA PCHC", 1_468_750),
                (d(11, 28), "UB102", "Sent to JUAN DELA CRUZ GXI 654321", -18_750),
                (d(11, 27), "UB103", "BILLS PAYMENT", -50_000),
            ]
        );
        assert_eq!(s.check, BalanceCheck::Matches);
        assert_eq!(s.unread, 0);
        assert!(s.intro.iter().any(|l| l == "Juan Dela Cruz"));
    }

    #[test]
    fn a_misread_row_shows_in_the_balance_check() {
        let mut p = pages();
        p[0].retain(|r| r.text != "INREM VIA PCHC" && r.text != "PHP 14,687.50");
        let s = from_pages(&p).unwrap();
        assert_eq!(s.unread, 1);
        assert_eq!(s.check, BalanceCheck::Off(1));
    }

    #[test]
    fn words_placed_one_by_one_are_joined() {
        let mut page = header(567.0);
        page.push(run(34.0, 537.0, "11/30/26"));
        let mut x = 189.0;
        for w in ["GRAB", "TAXI", "MANILA"] {
            let r = run(x, 537.0, w);
            x = r.x1 + 2.5;
            page.push(r);
        }
        page.push(run(349.0, 537.0, "120.00"));
        let s = from_pages(&[page]).unwrap();
        assert_eq!((s.rows[0].description.as_str(), s.rows[0].amount), ("GRAB TAXI MANILA", -12_000));
        assert_eq!(s.check, BalanceCheck::NoBalance);
    }

    #[test]
    fn a_long_description_next_to_the_amount_stays_apart() {
        let mut page = header(567.0);
        page.push(run(34.0, 537.0, "11/30/26"));
        page.push(TextRun { x0: 189.0, x1: 347.5, y: 537.0, size: 9.0, text: "VISA-Shop P49C36F788 Stockholm".into() });
        page.push(run(349.0, 537.0, "PHP 169.00"));
        let s = from_pages(&[page]).unwrap();
        assert_eq!((s.rows[0].description.as_str(), s.rows[0].amount), ("VISA-Shop P49C36F788 Stockholm", -16_900));
    }

    #[test]
    fn pages_without_a_table_are_none() {
        assert!(from_pages(&[vec![run(30.0, 700.0, "Dear customer")]]).is_none());
        assert!(from_pages(&[]).is_none());
        assert!(from_pages(&[header(500.0)]).is_none());
    }

    fn sheet(rows: &[&[&str]]) -> Vec<Vec<String>> {
        rows.iter().map(|r| r.iter().map(|c| c.to_string()).collect()).collect()
    }

    #[test]
    fn reads_a_spreadsheet_oldest_first() {
        let s = from_sheets(&[
            sheet(&[&["Summary"], &["Nothing here"]]),
            sheet(&[
                &["Juan Dela Cruz", ""],
                &["Date and Time", "Description", "Reference No.", "Debit", "Credit", "Balance"],
                &["2026-11-01", "BEGINNING BALANCE", "", "", "", "100"],
                &["2026-11-02 08:15 PM", "Load", "900", "50", "0", "50"],
                &["2026-11-03", "Cash in", "901", "", "1000.5", "1050.5"],
                &["Total", "", "", "50", "1000.5", ""],
            ]),
        ])
        .unwrap();
        let got: Vec<_> = s.rows.iter().map(|r| (r.date, r.amount)).collect();
        assert_eq!(got, [(d(11, 2), -5_000), (d(11, 3), 100_050)]);
        assert_eq!((s.check, s.unread), (BalanceCheck::Matches, 0));
    }

    #[test]
    fn single_amount_column() {
        let s = from_sheets(&[sheet(&[
            &["Transaction Date", "Posting Date", "Particulars", "Amount (PHP)"],
            &["11/02/2026", "11/04/2026", "LAZADA", "1,250.00"],
            &["11/05/2026", "11/05/2026", "PAYMENT", "5,000.00 CR"],
            &["11/06/2026", "11/06/2026", "REFUND", "-10.00"],
        ])])
        .unwrap();
        let got: Vec<_> = s.rows.iter().map(|r| (r.date, r.amount, r.plain_amount)).collect();
        assert_eq!(got, [(d(11, 2), 125_000, true), (d(11, 5), 500_000, false), (d(11, 6), -1_000, true)]);
    }

    #[test]
    fn dates_are_month_first_unless_impossible() {
        let read = |dates: &[&str]| {
            let mut rows: Vec<&[&str]> = vec![&["Date", "Details", "Debit"]];
            let lines: Vec<[&str; 3]> = dates.iter().map(|d| [*d, "x", "1.00"]).collect();
            rows.extend(lines.iter().map(|l| l.as_slice()));
            from_sheets(&[sheet(&rows)]).unwrap().rows.iter().map(|r| r.date).collect::<Vec<_>>()
        };
        assert_eq!(read(&["11/05/2026", "11/06/2026"]), [d(11, 5), d(11, 6)]);
        assert_eq!(read(&["05/11/2026", "30/11/2026"]), [d(11, 5), d(11, 30)]);
        assert_eq!(read(&["Nov. 5, 2026", "NOV 30, 2026"]), [d(11, 5), d(11, 30)]);
        assert_eq!(read(&["5 November 2026"]), [d(11, 5)]);
    }

    #[test]
    fn money_as_banks_write_it() {
        for (text, want) in [
            ("PHP 3,300.00", Some(330_000)),
            ("₱18.5", Some(1_850)),
            ("(1,000.00)", Some(-100_000)),
            ("1,000.00-", Some(-100_000)),
            ("1,000.00 DR", Some(-100_000)),
            ("+20", Some(2_000)),
            ("", None),
            ("UB1416640", None),
            ("1.234", None),
        ] {
            assert_eq!(parse_money(text).map(|(v, _)| v), want, "{text}");
        }
    }
}
