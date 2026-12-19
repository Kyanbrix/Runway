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
    /// Sync settings on this device (`None` until checked, or in the browser preview).
    pub sync: Signal<Option<bridge::SyncStatus>>,
    /// The last sync failed with this message.
    pub sync_error: Signal<Option<String>>,
    sync_busy: Signal<bool>,
    /// Data changed while a sync was running: run another one after it.
    sync_again: Signal<bool>,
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
            sync: Signal::new(None),
            sync_error: Signal::new(None),
            sync_busy: Signal::new(false),
            sync_again: Signal::new(false),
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

    pub fn sync_on(&self) -> bool {
        self.sync.peek().as_ref().is_some_and(|s| s.on)
    }

    /// Merges this device's data with the synced copy and stores the result.
    /// One round runs at a time; changes made meanwhile get another round, so
    /// a slow round can never overwrite a newer change.
    pub fn sync_now(mut self) {
        if *self.sync_busy.peek() {
            self.sync_again.set(true);
            return;
        }
        self.sync_busy.set(true);
        spawn_forever(async move {
            loop {
                self.sync_again.set(false);
                match self.sync_round().await {
                    Ok(round) => {
                        self.sync_error.set(None);
                        if round.from_other_device {
                            self.notify("Updated with changes from your other device.", None);
                        }
                        if round.lost_race {
                            self.sync_again.set(true);
                        }
                    }
                    // This device's data is already saved locally (see `persist`).
                    Err(e) => self.sync_error.set(Some(e)),
                }
                if !*self.sync_again.peek() {
                    break;
                }
            }
            self.sync_busy.set(false);
        });
    }

    /// One read, merge and write.
    async fn sync_round(mut self) -> Result<SyncRound, String> {
        let shared = bridge::sync_read().await?;
        let parse = |text: &str| serde_json::from_str::<AppData>(text).ok().map(AppData::normalize);
        let base = shared.base.as_deref().and_then(parse);
        let remote = match shared.data.as_deref() {
            Some(text) => Some(parse(text).ok_or("The synced data couldn't be read.")?),
            None => None,
        };
        // Read this device's data only now, and set the result before any
        // await: a change made meanwhile is never overwritten.
        let local = self.data.peek().clone();
        let merged = match &remote {
            Some(remote) => finance_core::sync::merge(base.as_ref(), &local, remote),
            None => local.clone(),
        };
        let from_other_device = merged != local;
        if from_other_device {
            self.data.set(merged.clone());
            self.persist_local();
        }
        let json = serde_json::to_string(&merged).map_err(|e| e.to_string())?;
        let write_shared = remote.as_ref() != Some(&merged);
        let committed = bridge::sync_commit(&json, write_shared, shared.rev).await?;
        Ok(SyncRound { from_other_device, lost_race: !committed })
    }

    /// Saves on this device right away, then syncs when sync is on, so
    /// nothing waits for (or is lost to) a slow or missing connection.
    fn persist(self) {
        self.persist_local();
        if self.sync_on() {
            self.sync_now();
        }
    }

    fn persist_local(mut self) {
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

struct SyncRound {
    /// The other device's changes were merged in.
    from_other_device: bool,
    /// The other device wrote first, so nothing was stored: go again.
    lost_race: bool,
}
