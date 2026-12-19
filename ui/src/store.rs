//! App-wide state shared through Dioxus context. Every change to the user's
//! data goes through [`Store::update`], which also saves it.

use chrono::NaiveDate;
use dioxus::core::spawn_forever;
use dioxus::prelude::*;
use finance_core::{AppData, Transaction, TxKind, YearMonth};

use crate::bridge;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Overview,
    Transactions,
    Budgets,
    Subscriptions,
    Accounts,
    Goals,
    Suggestions,
    Settings,
}

impl Page {
    pub const ALL: [Page; 8] = [
        Page::Overview,
        Page::Transactions,
        Page::Budgets,
        Page::Subscriptions,
        Page::Accounts,
        Page::Goals,
        Page::Suggestions,
        Page::Settings,
    ];

    /// Label for the narrow bottom tab bar.
    pub fn short_label(self) -> &'static str {
        match self {
            Page::Transactions => "Activity",
            Page::Accounts => "Cards",
            Page::Subscriptions => "Subs",
            Page::Suggestions => "Tips",
            other => other.label(),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Page::Overview => "Overview",
            Page::Transactions => "Transactions",
            Page::Budgets => "Budgets",
            Page::Subscriptions => "Subscriptions",
            Page::Accounts => "Cards & savings",
            Page::Goals => "Goals",
            Page::Suggestions => "Suggestions",
            Page::Settings => "Settings",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum LoadState {
    Loading,
    Ready,
    Failed(String),
}

/// The add/edit transaction sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Editor {
    New(TxKind),
    /// A card payment or savings move with the account (and goal) picked up front.
    Transfer {
        kind: TxKind,
        account: Option<u64>,
        goal: Option<u64>,
    },
    Edit(u64),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Toast {
    pub id: u64,
    pub message: String,
    pub undo: Option<Transaction>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfirmAction {
    DeleteCategory(u64),
    DeleteCard(u64),
    DeleteSavings(u64),
    DeleteGoal(u64),
    DeleteSubscription(u64),
    DeleteDebit(u64),
    LoadSample,
    EraseAll,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ConfirmRequest {
    pub title: String,
    pub body: String,
    pub confirm_label: String,
    pub action: ConfirmAction,
}

#[derive(Clone, Copy)]
pub struct Store {
    pub data: Signal<AppData>,
    pub load: Signal<LoadState>,
    pub save_error: Signal<Option<String>>,
    pub page: Signal<Page>,
    pub month: Signal<YearMonth>,
    pub today: Signal<NaiveDate>,
    pub editor: Signal<Option<Editor>>,
    pub toast: Signal<Option<Toast>>,
    pub confirm: Signal<Option<ConfirmRequest>>,
    /// Category preselected on the Transactions page (set from other pages).
    pub category_filter: Signal<Option<u64>>,
    /// AI review availability (`None` until checked, or outside the desktop app).
    pub ai_status: Signal<Option<bridge::AiStatus>>,
    /// An AI review is being prepared.
    pub ai_busy: Signal<bool>,
    pub ai_error: Signal<Option<String>>,
    toast_seq: Signal<u64>,
}

impl Store {
    pub fn new() -> Self {
        let today = bridge::today();
        Self {
            data: Signal::new(AppData::default()),
            load: Signal::new(LoadState::Loading),
            save_error: Signal::new(None),
            page: Signal::new(Page::Overview),
            month: Signal::new(YearMonth::of(today)),
            today: Signal::new(today),
            editor: Signal::new(None),
            toast: Signal::new(None),
            confirm: Signal::new(None),
            category_filter: Signal::new(None),
            ai_status: Signal::new(None),
            ai_busy: Signal::new(false),
            ai_error: Signal::new(None),
            toast_seq: Signal::new(0),
        }
    }

    /// Applies a change to the user's data and saves it.
    pub fn update(mut self, f: impl FnOnce(&mut AppData)) {
        f(&mut self.data.write());
        self.persist();
    }

    /// Replaces all data at once (sample data, erase) and saves it.
    pub fn replace(mut self, data: AppData) {
        self.data.set(data);
        self.persist();
    }

    fn persist(mut self) {
        let snapshot = self.data.peek().clone();
        // Not tied to the calling component: the screen that made the change
        // may unmount right away (e.g. finishing first-run setup).
        spawn_forever(async move {
            match bridge::save(&snapshot).await {
                Ok(()) => self.save_error.set(None),
                Err(e) => self.save_error.set(Some(e)),
            }
        });
    }

    /// Asks the AI to review the current month and saves the result. Runs
    /// outside any screen so leaving the page doesn't throw away a paid answer.
    pub fn request_ai_review(mut self) {
        if *self.ai_busy.peek() {
            return;
        }
        let today = *self.today.peek();
        let model = self.ai_status.peek().as_ref().map(|s| s.model.clone()).unwrap_or_else(|| finance_core::ai::DEFAULT_MODEL.into());
        let body = finance_core::ai::request_body(&self.data.peek(), today, &model).to_string();
        self.ai_busy.set(true);
        self.ai_error.set(None);
        spawn_forever(async move {
            let result = bridge::ai_review(&body).await.and_then(|raw| finance_core::ai::parse_response(&raw, today));
            match result {
                Ok(review) => {
                    self.update(|d| d.ai_review = Some(review));
                    if *self.page.peek() != Page::Suggestions {
                        self.notify("Your AI review is ready in Suggestions.", None);
                    }
                }
                Err(e) => self.ai_error.set(Some(e)),
            }
            self.ai_busy.set(false);
        });
    }

    pub fn notify(mut self, message: impl Into<String>, undo: Option<Transaction>) {
        let id = *self.toast_seq.peek() + 1;
        self.toast_seq.set(id);
        self.toast.set(Some(Toast {
            id,
            message: message.into(),
            undo,
        }));
        spawn_forever(async move {
            gloo_timers::future::TimeoutFuture::new(6000).await;
            if self.toast.peek().as_ref().is_some_and(|t| t.id == id) {
                self.toast.set(None);
            }
        });
    }

    pub fn go(mut self, page: Page) {
        self.page.set(page);
    }

    pub fn show_category(mut self, id: u64) {
        self.category_filter.set(Some(id));
        self.page.set(Page::Transactions);
    }

    pub fn ask(mut self, title: &str, body: &str, confirm_label: &str, action: ConfirmAction) {
        self.confirm.set(Some(ConfirmRequest {
            title: title.into(),
            body: body.into(),
            confirm_label: confirm_label.into(),
            action,
        }));
    }
}

pub fn use_store() -> Store {
    use_context::<Store>()
}
