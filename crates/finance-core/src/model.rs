use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use crate::debit::DebitAccount;
use crate::moves::MoveInput;
use crate::installments::{Installment, InstallmentPart};
use crate::loans::Loan;
use crate::month::YearMonth;
use crate::salary::SalaryReceipt;
use crate::subscriptions::Subscription;


pub const SCHEMA_VERSION: u32 = 2;
/// The catch-all category. It can't be deleted; deleted categories' entries move here.
pub const OTHER_CATEGORY_ID: u64 = 9;
/// Number of categorical colour slots the UI palette provides.
pub const COLOR_SLOTS: u8 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemePref {
    #[default]
    System,
    Light,
    Dark,
}

/// Needs are costs you'd struggle to avoid; wants are choices. Category limits
/// of each kind make up the user's own income plan (`budget::IncomePlan`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CategoryKind {
    Need,
    Want,
}

impl CategoryKind {
    pub fn label(self) -> &'static str {
        match self {
            CategoryKind::Need => "Need",
            CategoryKind::Want => "Want",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Category {
    pub id: u64,
    pub name: String,
    pub kind: CategoryKind,
    /// Index into the categorical palette; `None` draws in the neutral "other" grey.
    pub color_slot: Option<u8>,
    /// Monthly limit in cents. Zero means no limit set.
    pub budget: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TxKind {
    /// Spending. Counts against the budget whether paid by cash, debit or card.
    Expense,
    Income,
    /// Paying off a credit card. Not spending: the purchases already counted.
    CardPayment,
    /// Moving money into a savings account.
    SavingsDeposit,
    /// Taking money out of a savings account.
    SavingsWithdrawal,
    /// Moving money between your own cash, bank accounts and e-wallets
    /// (`debit` = from, `account` = to, `None` = cash). See `moves.rs`.
    Move,
    /// Cash borrowed (`account` = the loan). Not income. See `loans.rs`.
    LoanReceived,
    /// Paying a loan back. Not spending: what it bought already counted.
    LoanPayment,
}

impl TxKind {
    /// Money moving between your own accounts rather than in or out.
    pub fn is_transfer(self) -> bool {
        !matches!(self, TxKind::Expense | TxKind::Income)
    }

    /// Money put into or taken out of a savings account.
    pub fn is_savings(self) -> bool {
        matches!(self, TxKind::SavingsDeposit | TxKind::SavingsWithdrawal)
    }

    /// Money borrowed or paid back.
    pub fn is_loan(self) -> bool {
        matches!(self, TxKind::LoanReceived | TxKind::LoanPayment)
    }

    pub fn label(self) -> &'static str {
        match self {
            TxKind::LoanReceived => "Borrowed",
            TxKind::LoanPayment => "Loan payment",
            TxKind::Expense => "Expense",
            TxKind::Income => "Income",
            TxKind::CardPayment => "Card payment",
            TxKind::SavingsDeposit => "Move to savings",
            TxKind::SavingsWithdrawal => "Take from savings",
            TxKind::Move => "Move",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transaction {
    pub id: u64,
    pub kind: TxKind,
    /// Always positive, in cents.
    pub amount: i64,
    /// Category for expenses; ignored for everything else.
    pub category_id: u64,
    pub date: NaiveDate,
    #[serde(default)]
    pub note: String,
    /// Expenses: the credit card used (`None` = cash or debit).
    /// Card payments: the card paid. Savings moves: the savings account.
    #[serde(default)]
    pub account: Option<u64>,
    /// Savings moves only: the goal the money is for.
    #[serde(default)]
    pub goal: Option<u64>,
    /// Set when the expense was recorded automatically for a subscription.
    #[serde(default)]
    pub subscription: Option<u64>,
    /// The debit card the money came out of (expenses, card payments, savings
    /// deposits) or went into (income, savings withdrawals). `None` = cash, or
    /// for expenses, possibly a credit card in `account`.
    #[serde(default)]
    pub debit: Option<u64>,
    /// Expenses only: the person the money was sent to (a send). `None` for
    /// ordinary spending.
    #[serde(default)]
    pub recipient: Option<String>,
    /// Expenses only: the move this is the transfer fee of.
    #[serde(default)]
    pub fee_of: Option<u64>,
    /// Expenses only: the installment plan this portion (or payoff) belongs to.
    #[serde(default)]
    pub installment: Option<u64>,
    /// Which part of the plan it is, when `installment` is set.
    #[serde(default)]
    pub installment_part: Option<InstallmentPart>,
    /// Added from a bank statement: the bank's reference for it, so importing
    /// it again is noticed whatever was edited since. See `import.rs`.
    #[serde(default)]
    pub bank_ref: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreditCard {
    pub id: u64,
    pub name: String,
    /// Credit limit in cents.
    pub limit: i64,
    /// Day of the month the payment is due (1..=31, clamped to short months).
    pub due_day: u8,
    /// Day the statement closes, if known. Without it the whole balance is treated as due.
    #[serde(default)]
    pub statement_day: Option<u8>,
    /// Yearly interest rate in hundredths of a percent (2400 = 24.00%). Zero if unknown.
    #[serde(default)]
    pub apr_bps: u32,
    /// What was owed when the card was added to Runway.
    #[serde(default)]
    pub opening_balance: i64,
    pub opening_date: NaiveDate,
    /// When the card was added after a billing date but before that bill's due
    /// date: how much of `opening_balance` was on that bill and still unpaid.
    /// The rest goes on the next bill. `None` = all of it (older data).
    #[serde(default)]
    pub opening_billed: Option<i64>,
    /// Payments dated `opening_date` count from this id on: earlier ones were
    /// in `opening_balance` when it was set.
    #[serde(default)]
    pub opening_from_id: u64,
    /// Card colour on the wallet, 0..`wallet::WALLET_COLORS`. Filled in on
    /// load for accounts saved before colours existed.
    #[serde(default)]
    pub color_slot: Option<u8>,
    /// Shown in its colour instead of as the bank's real card (`card_design`).
    #[serde(default)]
    pub plain_card: bool,
    /// Buy now, pay later (SPayLater, Atome) instead of a credit card. Limit,
    /// bills and installments work the same; wording and tips differ.
    #[serde(default)]
    pub pay_later: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavingsAccount {
    pub id: u64,
    pub name: String,
    /// The balance as of `balance_date`, as the bank showed it.
    #[serde(default)]
    pub opening_balance: i64,
    /// `None` in older data: every deposit and withdrawal counts on top.
    #[serde(default)]
    pub balance_date: Option<NaiveDate>,
    /// Transactions dated `balance_date` count from this id on.
    #[serde(default)]
    pub balance_from_id: u64,
    /// Card colour on the wallet, 0..`wallet::WALLET_COLORS`. Filled in on
    /// load for accounts saved before colours existed.
    #[serde(default)]
    pub color_slot: Option<u8>,
    /// Money the bank holds for a secured credit card. Still the user's, but
    /// not savings: it can't be used and isn't counted as saved.
    #[serde(default)]
    pub security_deposit: bool,
    /// The debit card at the same bank, which shows this account inside it.
    /// For a security deposit, also the only one it's paid from and returned
    /// to. `None`: found by name (`deposit.rs`).
    #[serde(default)]
    pub debit: Option<u64>,
    /// Keeps its own card in the wallet even when a debit card's name matches.
    /// Never set for a security deposit.
    #[serde(default)]
    pub own_card: bool,
}

/// Something to save up for. Progress comes from savings deposits tagged with it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Goal {
    pub id: u64,
    pub name: String,
    pub target: i64,
    /// Optional date to reach it by.
    #[serde(default)]
    pub deadline: Option<NaiveDate>,
    /// Already put aside before the goal was added.
    #[serde(default)]
    pub starting_amount: i64,
    pub created: NaiveDate,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    /// Monthly take-home pay, in cents.
    pub salary: i64,
    /// Share of income to keep, 0..=90.
    pub savings_goal_pct: u8,
    pub theme: ThemePref,
    /// True once the first-run setup has been completed.
    pub onboarded: bool,
    /// Phone notifications a few days before each subscription renews.
    #[serde(default = "yes")]
    pub sub_reminders: bool,
    /// Set while transactions don't change balances (see `balances`): the
    /// first id that doesn't. Saved under a new name because a short-lived
    /// version turned it on for everyone as `balances_fixed_from`; that one is
    /// ignored, so those files are automatic again.
    #[serde(default, rename = "balances_held_from")]
    pub balances_fixed_from: Option<u64>,
}

fn yes() -> bool {
    true
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            salary: 0,
            savings_goal_pct: 20,
            theme: ThemePref::System,
            onboarded: false,
            sub_reminders: true,
            balances_fixed_from: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppData {
    pub version: u32,
    pub settings: Settings,
    pub categories: Vec<Category>,
    pub transactions: Vec<Transaction>,
    #[serde(default)]
    pub cards: Vec<CreditCard>,
    #[serde(default)]
    pub savings: Vec<SavingsAccount>,
    #[serde(default)]
    pub goals: Vec<Goal>,
    #[serde(default)]
    pub subscriptions: Vec<Subscription>,
    #[serde(default)]
    pub debit_accounts: Vec<DebitAccount>,
    #[serde(default)]
    pub installments: Vec<Installment>,
    /// Salaries that arrived (see `salary`).
    #[serde(default)]
    pub salary_receipts: Vec<SalaryReceipt>,
    /// Cash borrowed and paid back monthly (see `loans`).
    #[serde(default)]
    pub loans: Vec<Loan>,
    pub next_id: u64,
}

impl Default for AppData {
    fn default() -> Self {
        let categories = default_categories();
        let next_id = categories.iter().map(|c| c.id).max().unwrap_or(0) + 1;
        Self {
            version: SCHEMA_VERSION,
            settings: Settings::default(),
            categories,
            transactions: Vec::new(),
            cards: Vec::new(),
            savings: Vec::new(),
            goals: Vec::new(),
            subscriptions: Vec::new(),
            debit_accounts: Vec::new(),
            installments: Vec::new(),
            salary_receipts: Vec::new(),
            loans: Vec::new(),
            next_id,
        }
    }
}

pub fn default_categories() -> Vec<Category> {
    use CategoryKind::*;
    let defs: [(&str, CategoryKind); 9] = [
        ("Housing", Need),
        ("Groceries", Need),
        ("Transport", Need),
        ("Bills & utilities", Need),
        ("Eating out", Want),
        ("Shopping", Want),
        ("Fun & hobbies", Want),
        ("Health", Need),
        ("Other", Want),
    ];
    defs.iter()
        .enumerate()
        .map(|(i, (name, kind))| Category {
            id: i as u64 + 1,
            name: (*name).to_string(),
            kind: *kind,
            color_slot: if (i as u8) < COLOR_SLOTS {
                Some(i as u8)
            } else {
                None
            },
            budget: 0,
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DataError {
    /// A security deposit and a debit card at different banks.
    OtherBank,
    MissingLoan,
    /// The payments add up to less than was borrowed.
    LoanTooSmall,
    EmptyName,
    DuplicateName,
    NotFound,
    Protected,
    InvalidAmount,
    MissingCard,
    MissingSavings,
    InvalidDay,
    PastDeadline,
    MissingDebit,
    SameAccount,
    InvalidMonths,
    FewerMonthsThanBilled,
}

impl std::fmt::Display for DataError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            DataError::EmptyName => "Give it a name.",
            DataError::DuplicateName => "That name is already in use.",
            DataError::NotFound => "That item no longer exists.",
            DataError::Protected => "The Other category can't be removed.",
            DataError::InvalidAmount => "Amounts must be above zero.",
            DataError::OtherBank => "A security deposit only moves to and from the debit card at the same bank.",
            DataError::MissingLoan => "Choose which loan this is for.",
            DataError::LoanTooSmall => "The payments add up to less than you borrowed. Check the amount and how many there are.",
            DataError::MissingCard => "Choose which card or pay later account this is for.",
            DataError::MissingSavings => "Choose a savings account.",
            DataError::InvalidDay => "Days must be between 1 and 31.",
            DataError::PastDeadline => "Pick a date in the future.",
            DataError::MissingDebit => "That account no longer exists.",
            DataError::SameAccount => "Pick two different places.",
            DataError::InvalidMonths => "Months must be between 1 and 60.",
            DataError::FewerMonthsThanBilled => "That's fewer months than have already been billed.",
        })
    }
}

/// Fields for a new or edited transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TxInput {
    pub kind: TxKind,
    pub amount: i64,
    pub category_id: u64,
    pub date: NaiveDate,
    pub note: String,
    /// See [`Transaction::account`].
    pub account: Option<u64>,
    /// See [`Transaction::goal`].
    pub goal: Option<u64>,
    /// See [`Transaction::debit`].
    pub debit: Option<u64>,
    /// See [`Transaction::recipient`].
    pub recipient: Option<String>,
}

/// Fields for a new or edited goal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoalInput {
    pub name: String,
    pub target: i64,
    pub deadline: Option<NaiveDate>,
    pub starting_amount: i64,
}

/// Fields for a new or edited credit card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardInput {
    pub name: String,
    pub limit: i64,
    pub due_day: u8,
    pub statement_day: Option<u8>,
    pub apr_bps: u32,
    pub opening_balance: i64,
    pub opening_date: NaiveDate,
    /// See [`CreditCard::opening_billed`].
    pub opening_billed: Option<i64>,
}

impl AppData {
    pub(crate) fn take_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    pub fn category(&self, id: u64) -> Option<&Category> {
        self.categories.iter().find(|c| c.id == id)
    }

    pub(crate) fn valid_category(&self, id: u64) -> u64 {
        if self.category(id).is_some() {
            id
        } else {
            OTHER_CATEGORY_ID
        }
    }

    pub fn card(&self, id: u64) -> Option<&CreditCard> {
        self.cards.iter().find(|c| c.id == id)
    }

    /// The user has somewhere to save (security deposits don't count).
    pub fn has_savings(&self) -> bool {
        self.savings.iter().any(|a| !a.security_deposit)
    }

    pub fn is_security_deposit(&self, account: Option<u64>) -> bool {
        account.and_then(|id| self.savings_account(id)).is_some_and(|a| a.security_deposit)
    }

    pub fn savings_account(&self, id: u64) -> Option<&SavingsAccount> {
        self.savings.iter().find(|a| a.id == id)
    }

    pub fn goal(&self, id: u64) -> Option<&Goal> {
        self.goals.iter().find(|g| g.id == id)
    }

    fn valid_goal(&self, kind: TxKind, goal: Option<u64>) -> Option<u64> {
        match kind {
            TxKind::SavingsDeposit | TxKind::SavingsWithdrawal => goal.filter(|id| self.goal(*id).is_some()),
            _ => None,
        }
    }

    /// Checks the account a transaction points at and returns the value to store.
    fn valid_account(&self, kind: TxKind, account: Option<u64>) -> Result<Option<u64>, DataError> {
        match kind {
            TxKind::Income => Ok(None),
            // An unknown card on an expense falls back to cash/debit.
            TxKind::Expense => Ok(account.filter(|id| self.card(*id).is_some())),
            TxKind::CardPayment => match account {
                Some(id) if self.card(id).is_some() => Ok(Some(id)),
                _ => Err(DataError::MissingCard),
            },
            TxKind::SavingsDeposit | TxKind::SavingsWithdrawal => match account {
                Some(id) if self.savings_account(id).is_some() => Ok(Some(id)),
                _ => Err(DataError::MissingSavings),
            },
            TxKind::LoanReceived | TxKind::LoanPayment => match account {
                Some(id) if self.loan(id).is_some() => Ok(Some(id)),
                _ => Err(DataError::MissingLoan),
            },
            // Moves are checked by `check_move` (see moves.rs).
            TxKind::Move => Ok(account),
        }
    }

    /// A credit card on an expense wins over a debit card: it's paid one way.
    pub(crate) fn valid_debit(&self, kind: TxKind, account: Option<u64>, debit: Option<u64>) -> Result<Option<u64>, DataError> {
        if kind == TxKind::Expense && account.is_some() {
            return Ok(None);
        }
        match debit {
            Some(id) if self.debit_account(id).is_none() => Err(DataError::MissingDebit),
            Some(id) if kind.is_savings() && !self.same_bank(account, id) => Err(DataError::OtherBank),
            other => Ok(other),
        }
    }

    pub fn add_transaction(&mut self, input: TxInput) -> Result<u64, DataError> {
        if input.kind == TxKind::Move {
            return self.record_move(MoveInput::from_tx(input, 0));
        }
        if input.amount <= 0 {
            return Err(DataError::InvalidAmount);
        }
        let account = self.valid_account(input.kind, input.account)?;
        let debit = self.valid_debit(input.kind, account, input.debit)?;
        let goal = self.valid_goal(input.kind, input.goal);
        let category_id = self.valid_category(input.category_id);
        let id = self.take_id();
        self.transactions.push(Transaction {
            id,
            kind: input.kind,
            amount: input.amount,
            category_id,
            date: input.date,
            note: input.note.trim().to_string(),
            account,
            goal,
            subscription: None,
            debit,
            recipient: valid_recipient(input.kind, input.recipient.as_deref()),
            fee_of: None,
            installment: None,
            installment_part: None,
            bank_ref: None,
        });
        Ok(id)
    }

    pub fn update_transaction(&mut self, id: u64, input: TxInput) -> Result<(), DataError> {
        if input.kind == TxKind::Move {
            let fee = self.move_fee(id);
            return self.update_move(id, MoveInput::from_tx(input, fee));
        }
        if input.amount <= 0 {
            return Err(DataError::InvalidAmount);
        }
        let account = self.valid_account(input.kind, input.account)?;
        // A deposit's own card may have changed since: what was recorded stays.
        let kept = input.kind.is_savings()
            && self.transactions.iter().any(|t| {
                t.id == id && t.kind.is_savings() && t.account == account && t.debit == input.debit
            });
        let debit = if kept { input.debit } else { self.valid_debit(input.kind, account, input.debit)? };
        let goal = self.valid_goal(input.kind, input.goal);
        let category_id = self.valid_category(input.category_id);
        let tx = self
            .transactions
            .iter_mut()
            .find(|t| t.id == id)
            .ok_or(DataError::NotFound)?;
        tx.kind = input.kind;
        tx.amount = input.amount;
        tx.category_id = category_id;
        tx.date = input.date;
        tx.note = input.note.trim().to_string();
        tx.account = account;
        tx.goal = goal;
        tx.debit = debit;
        tx.recipient = valid_recipient(input.kind, input.recipient.as_deref());
        if tx.kind != TxKind::Expense {
            tx.fee_of = None;
        }
        // No longer a move: its fee stays, as ordinary spending.
        for t in self.transactions.iter_mut().filter(|t| t.fee_of == Some(id)) {
            t.fee_of = None;
        }
        Ok(())
    }

    pub(crate) fn name_taken(&self, name: &str, except: u64) -> bool {
        self.cards.iter().any(|c| c.id != except && c.name.eq_ignore_ascii_case(name))
            || self.savings.iter().any(|a| a.id != except && a.name.eq_ignore_ascii_case(name))
            || self.debit_accounts.iter().any(|a| a.id != except && a.name.eq_ignore_ascii_case(name))
            || self.loans.iter().any(|l| l.id != except && l.name.eq_ignore_ascii_case(name))
    }

    fn check_goal(&self, input: &GoalInput, except: u64, today: NaiveDate) -> Result<String, DataError> {
        let name = input.name.trim();
        if name.is_empty() {
            return Err(DataError::EmptyName);
        }
        if self.goals.iter().any(|g| g.id != except && g.name.eq_ignore_ascii_case(name)) {
            return Err(DataError::DuplicateName);
        }
        if input.target <= 0 || input.starting_amount < 0 {
            return Err(DataError::InvalidAmount);
        }
        if except == 0 && input.deadline.is_some_and(|d| d <= today) {
            return Err(DataError::PastDeadline);
        }
        Ok(name.to_string())
    }

    pub fn add_goal(&mut self, input: GoalInput, today: NaiveDate) -> Result<u64, DataError> {
        let name = self.check_goal(&input, 0, today)?;
        let id = self.take_id();
        self.goals.push(Goal {
            id,
            name,
            target: input.target,
            deadline: input.deadline,
            starting_amount: input.starting_amount,
            created: today,
        });
        Ok(id)
    }

    pub fn update_goal(&mut self, id: u64, input: GoalInput, today: NaiveDate) -> Result<(), DataError> {
        let name = self.check_goal(&input, id, today)?;
        let goal = self.goals.iter_mut().find(|g| g.id == id).ok_or(DataError::NotFound)?;
        goal.name = name;
        goal.target = input.target;
        goal.deadline = input.deadline;
        goal.starting_amount = input.starting_amount;
        Ok(())
    }

    /// Removes a goal. Money saved for it stays in savings, just untagged.
    pub fn delete_goal(&mut self, id: u64) -> Result<(), DataError> {
        let idx = self.goals.iter().position(|g| g.id == id).ok_or(DataError::NotFound)?;
        self.goals.remove(idx);
        for t in self.transactions.iter_mut().filter(|t| t.goal == Some(id)) {
            t.goal = None;
        }
        Ok(())
    }

    fn check_card(&self, input: &CardInput, except: u64) -> Result<String, DataError> {
        let name = input.name.trim();
        if name.is_empty() {
            return Err(DataError::EmptyName);
        }
        if self.name_taken(name, except) {
            return Err(DataError::DuplicateName);
        }
        if input.limit <= 0 || input.opening_balance < 0 {
            return Err(DataError::InvalidAmount);
        }
        let day_ok = |d: u8| (1..=31).contains(&d);
        if !day_ok(input.due_day) || input.statement_day.is_some_and(|d| !day_ok(d)) {
            return Err(DataError::InvalidDay);
        }
        Ok(name.to_string())
    }

    pub fn add_card(&mut self, input: CardInput) -> Result<u64, DataError> {
        let name = self.check_card(&input, 0)?;
        let id = self.take_id();
        self.cards.push(CreditCard {
            id,
            name,
            limit: input.limit,
            due_day: input.due_day,
            statement_day: input.statement_day,
            apr_bps: input.apr_bps,
            opening_balance: input.opening_balance,
            opening_date: input.opening_date,
            opening_billed: input.opening_billed.map(|b| b.clamp(0, input.opening_balance.max(0))),
            opening_from_id: 0,
            color_slot: None,
            plain_card: false,
            pay_later: false,
        });
        self.assign_wallet_colors();
        Ok(id)
    }

    /// Marks a card as buy now, pay later, or as a credit card again.
    pub fn set_pay_later(&mut self, id: u64, pay_later: bool) -> Result<(), DataError> {
        self.cards.iter_mut().find(|c| c.id == id).ok_or(DataError::NotFound)?.pay_later = pay_later;
        Ok(())
    }

    pub fn is_pay_later(&self, account: Option<u64>) -> bool {
        account.and_then(|id| self.card(id)).is_some_and(|c| c.pay_later)
    }

    pub fn update_card(&mut self, id: u64, input: CardInput) -> Result<(), DataError> {
        let name = self.check_card(&input, id)?;
        let next_id = self.next_id;
        let card = self.cards.iter_mut().find(|c| c.id == id).ok_or(DataError::NotFound)?;
        card.name = name;
        card.limit = input.limit;
        card.due_day = input.due_day;
        card.statement_day = input.statement_day;
        card.apr_bps = input.apr_bps;
        if card.opening_date != input.opening_date || card.opening_balance != input.opening_balance {
            card.opening_from_id = next_id;
        }
        card.opening_balance = input.opening_balance;
        card.opening_date = input.opening_date;
        card.opening_billed = input.opening_billed.map(|b| b.clamp(0, input.opening_balance.max(0)));
        Ok(())
    }

    /// Removes a card. Its purchases stay as spending (now cash/debit); its payments go.
    pub fn delete_card(&mut self, id: u64) -> Result<(), DataError> {
        let idx = self.cards.iter().position(|c| c.id == id).ok_or(DataError::NotFound)?;
        self.cards.remove(idx);
        self.transactions.retain(|t| !(t.kind == TxKind::CardPayment && t.account == Some(id)));
        for t in self.transactions.iter_mut().filter(|t| t.account == Some(id)) {
            t.account = None;
        }
        for s in self.subscriptions.iter_mut().filter(|s| s.account == Some(id)) {
            s.account = None;
        }
        self.installments.retain(|p| p.card != id);
        for t in self.transactions.iter_mut() {
            if t.installment.is_some_and(|p| !self.installments.iter().any(|x| x.id == p)) {
                t.installment = None;
            }
        }
        Ok(())
    }

    pub fn add_savings(&mut self, name: &str, opening_balance: i64) -> Result<u64, DataError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(DataError::EmptyName);
        }
        if self.name_taken(name, 0) {
            return Err(DataError::DuplicateName);
        }
        if opening_balance < 0 {
            return Err(DataError::InvalidAmount);
        }
        let id = self.take_id();
        self.savings.push(SavingsAccount { id, name: name.to_string(), opening_balance, balance_date: None, balance_from_id: 0, color_slot: None, security_deposit: false, debit: None, own_card: false });
        self.assign_wallet_colors();
        Ok(id)
    }

    /// Renames it. Its balance changes with [`AppData::set_savings_balance`].
    pub fn update_savings(&mut self, id: u64, name: &str) -> Result<(), DataError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(DataError::EmptyName);
        }
        if self.name_taken(name, id) {
            return Err(DataError::DuplicateName);
        }
        let acct = self.savings.iter_mut().find(|a| a.id == id).ok_or(DataError::NotFound)?;
        acct.name = name.to_string();
        Ok(())
    }

    /// Marks an account as a security deposit, or as savings again.
    pub fn set_security_deposit(&mut self, id: u64, held: bool) -> Result<(), DataError> {
        let acct = self.savings.iter_mut().find(|a| a.id == id).ok_or(DataError::NotFound)?;
        acct.security_deposit = held;
        // Money the bank holds isn't put toward a goal.
        if held {
            acct.own_card = false;
            for t in self.transactions.iter_mut().filter(|t| t.kind.is_savings() && t.account == Some(id)) {
                t.goal = None;
            }
        }
        Ok(())
    }

    /// Removes a savings account and its deposits and withdrawals.
    pub fn delete_savings(&mut self, id: u64) -> Result<(), DataError> {
        let idx = self.savings.iter().position(|a| a.id == id).ok_or(DataError::NotFound)?;
        self.savings.remove(idx);
        self.transactions.retain(|t| {
            !(matches!(t.kind, TxKind::SavingsDeposit | TxKind::SavingsWithdrawal) && t.account == Some(id))
        });
        Ok(())
    }

    /// Removes a transaction, and a move's fee with it. Returns what was
    /// removed (empty if nothing), so it can be put back.
    pub fn delete_transaction(&mut self, id: u64) -> Vec<Transaction> {
        let (removed, kept) = std::mem::take(&mut self.transactions)
            .into_iter()
            .partition(|t| t.id == id || t.fee_of == Some(id));
        self.transactions = kept;
        removed
    }

    /// Removes every transaction dated in `month`, and the fees of its moves.
    /// Returns them so they can be put back. Subscription charges and
    /// installment portions of that month aren't recorded again.
    pub fn delete_month(&mut self, month: YearMonth) -> Vec<Transaction> {
        let moves: Vec<u64> =
            self.transactions.iter().filter(|t| month.contains(t.date) && t.kind == TxKind::Move).map(|t| t.id).collect();
        let (removed, kept) = std::mem::take(&mut self.transactions)
            .into_iter()
            .partition(|t| month.contains(t.date) || t.fee_of.is_some_and(|m| moves.contains(&m)));
        self.transactions = kept;
        removed
    }

    pub fn add_category(&mut self, name: &str, kind: CategoryKind) -> Result<u64, DataError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(DataError::EmptyName);
        }
        if self
            .categories
            .iter()
            .any(|c| c.name.eq_ignore_ascii_case(name))
        {
            return Err(DataError::DuplicateName);
        }
        let used: Vec<u8> = self
            .categories
            .iter()
            .filter_map(|c| c.color_slot)
            .collect();
        let color_slot = (0..COLOR_SLOTS).find(|s| !used.contains(s));
        let id = self.take_id();
        self.categories.push(Category {
            id,
            name: name.to_string(),
            kind,
            color_slot,
            budget: 0,
        });
        Ok(id)
    }

    pub fn update_category(
        &mut self,
        id: u64,
        name: &str,
        kind: CategoryKind,
        budget: i64,
    ) -> Result<(), DataError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(DataError::EmptyName);
        }
        if self
            .categories
            .iter()
            .any(|c| c.id != id && c.name.eq_ignore_ascii_case(name))
        {
            return Err(DataError::DuplicateName);
        }
        let cat = self
            .categories
            .iter_mut()
            .find(|c| c.id == id)
            .ok_or(DataError::NotFound)?;
        cat.name = name.to_string();
        cat.kind = kind;
        cat.budget = budget.max(0);
        Ok(())
    }

    /// Removes a category and moves its transactions to Other.
    pub fn delete_category(&mut self, id: u64) -> Result<(), DataError> {
        if id == OTHER_CATEGORY_ID {
            return Err(DataError::Protected);
        }
        let idx = self
            .categories
            .iter()
            .position(|c| c.id == id)
            .ok_or(DataError::NotFound)?;
        self.categories.remove(idx);
        for tx in self.transactions.iter_mut().filter(|t| t.category_id == id) {
            tx.category_id = OTHER_CATEGORY_ID;
        }
        for s in self.subscriptions.iter_mut().filter(|s| s.category_id == id) {
            s.category_id = OTHER_CATEGORY_ID;
        }
        Ok(())
    }

    /// Anything the user entered that would be lost by replacing this data.
    pub fn has_user_data(&self) -> bool {
        !self.transactions.is_empty()
            || !self.cards.is_empty()
            || !self.debit_accounts.is_empty()
            || !self.savings.is_empty()
            || !self.goals.is_empty()
            || !self.subscriptions.is_empty()
            || !self.loans.is_empty()
    }

    /// Repairs data loaded from disk so the rest of the app can rely on its invariants.
    pub fn normalize(mut self) -> Self {
        self.assign_wallet_colors();
        if !self.categories.iter().any(|c| c.id == OTHER_CATEGORY_ID) {
            self.categories.push(Category {
                id: OTHER_CATEGORY_ID,
                name: "Other".into(),
                kind: CategoryKind::Want,
                color_slot: None,
                budget: 0,
            });
        }
        let max_id = self
            .categories
            .iter()
            .map(|c| c.id)
            .chain(self.transactions.iter().map(|t| t.id))
            .chain(self.cards.iter().map(|c| c.id))
            .chain(self.savings.iter().map(|a| a.id))
            .chain(self.goals.iter().map(|g| g.id))
            .chain(self.subscriptions.iter().map(|s| s.id))
            .chain(self.debit_accounts.iter().map(|a| a.id))
            .chain(self.installments.iter().map(|p| p.id))
            .chain(self.salary_receipts.iter().map(|r| r.id))
            .chain(self.loans.iter().map(|l| l.id))
            .max()
            .unwrap_or(0);
        self.next_id = self.next_id.max(max_id + 1);
        let ids: Vec<u64> = self.categories.iter().map(|c| c.id).collect();
        let card_ids: Vec<u64> = self.cards.iter().map(|c| c.id).collect();
        let savings_ids: Vec<u64> = self.savings.iter().map(|a| a.id).collect();
        for l in self.loans.iter_mut() {
            l.months = l.months.clamp(1, crate::loans::MAX_LOAN_MONTHS);
            l.paid_before = l.paid_before.min(l.months);
            l.payment = l.payment.max(1);
        }
        let loan_ids: Vec<u64> = self.loans.iter().map(|l| l.id).collect();
        let goal_ids: Vec<u64> = self.goals.iter().map(|g| g.id).collect();
        let sub_ids: Vec<u64> = self.subscriptions.iter().map(|s| s.id).collect();
        let debit_ids: Vec<u64> = self.debit_accounts.iter().map(|a| a.id).collect();
        for a in self.savings.iter_mut().filter(|a| a.debit.is_some_and(|d| !debit_ids.contains(&d))) {
            a.debit = None;
        }
        // A plan is billed to its card: without the card it goes.
        self.installments.retain(|p| card_ids.contains(&p.card));
        for p in self.installments.iter_mut() {
            if !ids.contains(&p.category_id) {
                p.category_id = OTHER_CATEGORY_ID;
            }
            p.months = p.months.clamp(1, crate::installments::MAX_MONTHS);
            p.billed = p.billed.min(p.months);
        }
        let plan_ids: Vec<u64> = self.installments.iter().map(|p| p.id).collect();
        // Transfers pointing at an account that no longer exists can't be shown meaningfully.
        self.transactions.retain(|t| match t.kind {
            TxKind::CardPayment => t.account.is_some_and(|a| card_ids.contains(&a)),
            TxKind::SavingsDeposit | TxKind::SavingsWithdrawal => t.account.is_some_and(|a| savings_ids.contains(&a)),
            TxKind::LoanReceived | TxKind::LoanPayment => t.account.is_some_and(|a| loan_ids.contains(&a)),
            _ => true,
        });
        let move_ids: Vec<u64> = self.transactions.iter().filter(|t| t.kind == TxKind::Move).map(|t| t.id).collect();
        for tx in self.transactions.iter_mut() {
            if !ids.contains(&tx.category_id) {
                tx.category_id = OTHER_CATEGORY_ID;
            }
            match tx.kind {
                TxKind::Expense if tx.account.is_some_and(|a| !card_ids.contains(&a)) => tx.account = None,
                TxKind::Income => tx.account = None,
                TxKind::Move if tx.account.is_some_and(|a| !debit_ids.contains(&a)) => tx.account = None,
                _ => {}
            }
            if tx.kind != TxKind::Expense || tx.fee_of.is_some_and(|m| !move_ids.contains(&m)) {
                tx.fee_of = None;
            }
            if !matches!(tx.kind, TxKind::SavingsDeposit | TxKind::SavingsWithdrawal)
                || tx.goal.is_some_and(|g| !goal_ids.contains(&g))
            {
                tx.goal = None;
            }
            tx.recipient = valid_recipient(tx.kind, tx.recipient.as_deref());
            if tx.kind != TxKind::Expense || tx.subscription.is_some_and(|s| !sub_ids.contains(&s)) {
                tx.subscription = None;
            }
            if tx.kind != TxKind::Expense || tx.installment.is_some_and(|p| !plan_ids.contains(&p)) {
                tx.installment = None;
            }
            if tx.installment.is_none() {
                tx.installment_part = None;
            }
            if tx.debit.is_some_and(|d| !debit_ids.contains(&d)) || (tx.kind == TxKind::Expense && tx.account.is_some()) {
                tx.debit = None;
            }
        }
        self.drop_empty_moves();
        // A move has one fee. Two devices adding one while apart leaves two
        // after a sync: keep the first.
        let mut seen = std::collections::HashSet::new();
        self.transactions.retain(|t| t.fee_of.is_none_or(|m| seen.insert(m)));
        for s in self.subscriptions.iter_mut() {
            if !ids.contains(&s.category_id) {
                s.category_id = OTHER_CATEGORY_ID;
            }
            if s.account.is_some_and(|a| !card_ids.contains(&a)) {
                s.account = None;
            }
            if s.debit.is_some_and(|d| !debit_ids.contains(&d)) || s.account.is_some() {
                s.debit = None;
            }
            s.billing_day = s.billing_day.clamp(1, 31);
        }
        self.settings.savings_goal_pct = self.settings.savings_goal_pct.min(90);
        self.version = SCHEMA_VERSION;
        self
    }
}

/// A send's recipient: trimmed, and only on expenses.
fn valid_recipient(kind: TxKind, name: Option<&str>) -> Option<String> {
    let name = name?.trim();
    (kind == TxKind::Expense && !name.is_empty()).then(|| name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    fn expense(amount: i64, cat: u64) -> TxInput {
        TxInput {
            kind: TxKind::Expense,
            amount,
            category_id: cat,
            date: d(2026, 12, 3),
            note: " coffee ".into(),
            account: None,
            goal: None,
            debit: None,
            recipient: None,
        }
    }

    fn card_input(name: &str) -> CardInput {
        CardInput {
            name: name.into(),
            limit: 5_000_000,
            due_day: 15,
            statement_day: Some(25),
            apr_bps: 2400,
            opening_balance: 0,
            opening_date: d(2026, 12, 1),
            opening_billed: None,
        }
    }

    #[test]
    fn has_user_data_counts_transactions_cards_and_debit() {
        let mut data = AppData::default();
        assert!(!data.has_user_data());
        data.add_card(card_input("Visa")).unwrap();
        assert!(data.has_user_data());
    }

    #[test]
    fn has_user_data_counts_savings_and_goals() {
        let mut savings = AppData::default();
        savings.add_savings("Emergency fund", 0).unwrap();
        assert!(savings.has_user_data());
        let mut goal = AppData::default();
        let input = GoalInput { name: "Trip".into(), target: 1_000_000, deadline: None, starting_amount: 0 };
        goal.add_goal(input, d(2026, 12, 1)).unwrap();
        assert!(goal.has_user_data());
    }

    #[test]
    fn card_and_savings_lifecycle() {
        let mut data = AppData::default();
        let visa = data.add_card(card_input("Visa")).unwrap();
        assert_eq!(data.add_card(card_input("visa")), Err(DataError::DuplicateName));
        assert_eq!(
            data.add_card(CardInput { due_day: 0, ..card_input("Amex") }),
            Err(DataError::InvalidDay)
        );
        let fund = data.add_savings("Emergency fund", 100_000).unwrap();
        assert_eq!(data.add_savings("VISA", 0), Err(DataError::DuplicateName));

        let on_card = data.add_transaction(TxInput { account: Some(visa), ..expense(500, 2) }).unwrap();
        data.add_transaction(TxInput { kind: TxKind::CardPayment, account: Some(visa), ..expense(500, 0) }).unwrap();
        data.add_transaction(TxInput { kind: TxKind::SavingsDeposit, account: Some(fund), ..expense(900, 0) }).unwrap();
        assert_eq!(
            data.add_transaction(TxInput { kind: TxKind::CardPayment, account: None, ..expense(1, 0) }),
            Err(DataError::MissingCard)
        );
        assert_eq!(
            data.add_transaction(TxInput { kind: TxKind::SavingsDeposit, account: Some(visa), ..expense(1, 0) }),
            Err(DataError::MissingSavings)
        );

        data.delete_card(visa).unwrap();
        assert_eq!(data.transactions.len(), 2, "card payment removed, purchase kept");
        assert_eq!(data.transactions.iter().find(|t| t.id == on_card).unwrap().account, None);
        data.delete_savings(fund).unwrap();
        assert_eq!(data.transactions.len(), 1);
    }

    #[test]
    fn goals_tag_savings_moves() {
        let mut data = AppData::default();
        let today = d(2026, 12, 1);
        let fund = data.add_savings("Savings", 0).unwrap();
        let goal_input = |name: &str| GoalInput {
            name: name.into(),
            target: 6_000_000,
            deadline: Some(d(2027, 6, 1)),
            starting_amount: 0,
        };
        let laptop = data.add_goal(goal_input("Laptop"), today).unwrap();
        assert_eq!(data.add_goal(goal_input("laptop"), today), Err(DataError::DuplicateName));
        assert_eq!(
            data.add_goal(GoalInput { deadline: Some(today), ..goal_input("Trip") }, today),
            Err(DataError::PastDeadline)
        );
        let deposit = TxInput {
            kind: TxKind::SavingsDeposit,
            account: Some(fund),
            goal: Some(laptop),
            ..expense(500_000, 0)
        };
        let id = data.add_transaction(deposit.clone()).unwrap();
        // Goals only stick to savings moves.
        let spent = data.add_transaction(TxInput { goal: Some(laptop), ..expense(10, 2) }).unwrap();
        assert_eq!(data.transactions.iter().find(|t| t.id == spent).unwrap().goal, None);
        data.delete_goal(laptop).unwrap();
        let t = data.transactions.iter().find(|t| t.id == id).unwrap();
        assert_eq!((t.goal, t.account), (None, Some(fund)));
    }

    #[test]
    fn old_files_without_accounts_still_load() {
        let json = r#"{"version":1,"settings":{"salary":100,"currency":"USD","savings_goal_pct":20,"theme":"system","onboarded":true},
            "categories":[],"transactions":[{"id":20,"kind":"expense","amount":5,"category_id":1,"date":"2026-12-01","note":""}],"next_id":21}"#;
        let data: AppData = serde_json::from_str(json).unwrap();
        let data = data.normalize();
        assert!(data.cards.is_empty());
        assert_eq!(data.transactions[0].account, None);
        assert_eq!(data.version, SCHEMA_VERSION);
        // Subscription reminders are on unless turned off.
        assert!(data.settings.sub_reminders);
        assert!(AppData::default().settings.sub_reminders);
    }

    #[test]
    fn old_files_without_installments_load() {
        let json = r#"{"version":1,"settings":{"salary":100,"savings_goal_pct":20,"theme":"system","onboarded":true},
            "categories":[],"transactions":[{"id":20,"kind":"expense","amount":5,"category_id":1,"date":"2026-12-01","note":""}],"next_id":21}"#;
        let data: AppData = serde_json::from_str(json).unwrap();
        let data = data.normalize();
        assert!(data.installments.is_empty());
        assert_eq!(data.transactions[0].installment, None);
    }

    #[test]
    fn send_keeps_a_trimmed_recipient() {
        let mut data = AppData::default();
        let id = data.add_transaction(TxInput { recipient: Some("  Mama ".into()), ..expense(500, 2) }).unwrap();
        let tx = data.transactions.iter().find(|t| t.id == id).unwrap();
        assert_eq!(tx.recipient.as_deref(), Some("Mama"));
        assert_eq!(tx.kind, TxKind::Expense);
    }

    #[test]
    fn recipient_only_on_expenses() {
        let mut data = AppData::default();
        let income = data
            .add_transaction(TxInput { kind: TxKind::Income, recipient: Some("Mama".into()), ..expense(500, 0) })
            .unwrap();
        let blank = data.add_transaction(TxInput { recipient: Some("   ".into()), ..expense(500, 2) }).unwrap();
        let send = data.add_transaction(TxInput { recipient: Some("Mama".into()), ..expense(500, 2) }).unwrap();
        data.update_transaction(send, TxInput { kind: TxKind::Income, recipient: Some("Mama".into()), ..expense(500, 0) })
            .unwrap();
        let recipient = |id: u64| data.transactions.iter().find(|t| t.id == id).unwrap().recipient.clone();
        assert_eq!(recipient(income), None);
        assert_eq!(recipient(blank), None);
        assert_eq!(recipient(send), None);
    }

    #[test]
    fn old_transactions_without_recipient_load() {
        let json = r#"{"id":20,"kind":"expense","amount":5,"category_id":1,"date":"2026-12-01","note":""}"#;
        let tx: Transaction = serde_json::from_str(json).unwrap();
        assert_eq!(tx.recipient, None);
    }

    #[test]
    fn normalize_drops_recipient_on_non_expenses() {
        let mut data = AppData::default();
        let visa = data.add_card(card_input("Visa")).unwrap();
        let paid = data
            .add_transaction(TxInput { kind: TxKind::CardPayment, account: Some(visa), ..expense(500, 0) })
            .unwrap();
        data.transactions.iter_mut().find(|t| t.id == paid).unwrap().recipient = Some("Mama".into());
        let data = data.normalize();
        assert_eq!(data.transactions.iter().find(|t| t.id == paid).unwrap().recipient, None);
    }

    #[test]
    fn old_files_with_an_ai_review_still_load() {
        // Earlier versions saved the last AI review; it's no longer kept.
        let json = r#"{"version":2,"settings":{"salary":100,"currency":"PHP","savings_goal_pct":20,"theme":"system","onboarded":true},
            "categories":[],"transactions":[],"next_id":21,
            "ai_review":{"month":"2026-12","created":"2026-12-19","model":"gpt-6.2-sol","summary":"Fine.",
                "suggestions":[{"severity":"tip","title":"Trim eating out","detail":"Keep it to 300 a day.","action":"review_budgets","card":""}]}}"#;
        let data: AppData = serde_json::from_str(json).unwrap();
        let data = data.normalize();
        assert_eq!(data.settings.salary, 100);
        assert!(!serde_json::to_string(&data).unwrap().contains("ai_review"));
    }

    #[test]
    fn defaults_include_other() {
        let data = AppData::default();
        assert!(data.category(OTHER_CATEGORY_ID).is_some());
        assert!(data.next_id > OTHER_CATEGORY_ID);
    }

    #[test]
    fn add_update_delete_transaction() {
        let mut data = AppData::default();
        let id = data.add_transaction(expense(500, 2)).unwrap();
        assert_eq!(data.transactions[0].note, "coffee");
        data.update_transaction(id, expense(700, 3)).unwrap();
        assert_eq!(data.transactions[0].amount, 700);
        assert_eq!(data.transactions[0].category_id, 3);
        assert_eq!(data.delete_transaction(id).len(), 1);
        assert!(data.transactions.is_empty());
    }

    #[test]
    fn deleting_a_month_leaves_the_others_and_can_be_undone() {
        let today = d(2026, 12, 19);
        let mut data = crate::sample::sample_data(today).normalize();
        let before = data.clone();
        let october = YearMonth::new(2026, 10);
        let in_october = data.transactions.iter().filter(|t| october.contains(t.date)).count();
        let removed = data.delete_month(october);
        assert!(in_october > 0 && removed.len() >= in_october);
        assert!(!data.transactions.iter().any(|t| october.contains(t.date)));
        assert_eq!(data.transactions.len() + removed.len(), before.transactions.len());
        // October's subscriptions and portions don't come back by themselves.
        data.sync_subscriptions(today);
        data.sync_installments(today);
        assert!(!data.transactions.iter().any(|t| october.contains(t.date)));
        assert!(data.delete_month(october).is_empty());
        data.restore_transactions(removed);
        let sorted = |d: &AppData| { let mut t = d.transactions.clone(); t.sort_by_key(|t| t.id); t };
        assert_eq!(sorted(&data), sorted(&before));
    }

    #[test]
    fn rejects_zero_amount_and_unknown_category_falls_back() {
        let mut data = AppData::default();
        assert_eq!(
            data.add_transaction(expense(0, 2)),
            Err(DataError::InvalidAmount)
        );
        data.add_transaction(expense(100, 999)).unwrap();
        assert_eq!(data.transactions[0].category_id, OTHER_CATEGORY_ID);
    }

    #[test]
    fn category_lifecycle() {
        let mut data = AppData::default();
        assert_eq!(
            data.add_category("  ", CategoryKind::Want),
            Err(DataError::EmptyName)
        );
        assert_eq!(
            data.add_category("groceries", CategoryKind::Need),
            Err(DataError::DuplicateName)
        );
        let pets = data.add_category("Pets", CategoryKind::Need).unwrap();
        // All eight colour slots are taken by defaults, so new ones draw neutral.
        assert_eq!(data.category(pets).unwrap().color_slot, None);
        data.add_transaction(expense(100, pets)).unwrap();
        data.delete_category(pets).unwrap();
        assert_eq!(data.transactions[0].category_id, OTHER_CATEGORY_ID);
        assert_eq!(
            data.delete_category(OTHER_CATEGORY_ID),
            Err(DataError::Protected)
        );
    }

    #[test]
    fn deleting_a_category_frees_its_colour() {
        let mut data = AppData::default();
        data.delete_category(6).unwrap();
        let id = data.add_category("Travel", CategoryKind::Want).unwrap();
        assert_eq!(data.category(id).unwrap().color_slot, Some(5));
    }

    #[test]
    fn normalize_repairs_loaded_data() {
        let mut data = AppData::default();
        data.add_transaction(expense(100, 2)).unwrap();
        data.categories
            .retain(|c| c.id != OTHER_CATEGORY_ID && c.id != 2);
        data.next_id = 1;
        data.settings.savings_goal_pct = 200;
        let data = data.normalize();
        assert!(data.category(OTHER_CATEGORY_ID).is_some());
        assert_eq!(data.transactions[0].category_id, OTHER_CATEGORY_ID);
        assert!(data.next_id > data.transactions[0].id);
        assert_eq!(data.settings.savings_goal_pct, 90);
    }

    #[test]
    fn json_round_trip() {
        let mut data = AppData::default();
        data.add_transaction(expense(1234, 1)).unwrap();
        let json = serde_json::to_string(&data).unwrap();
        let back: AppData = serde_json::from_str(&json).unwrap();
        assert_eq!(back, data);
    }
}
