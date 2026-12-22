//! App-wide state shared through Dioxus context. Every change to the user's
//! data goes through [`Store::update`], which also saves it.

use chrono::NaiveDate;
use dioxus::core::spawn_forever;
use dioxus::prelude::*;
use finance_core::ai::{self, DailyAdvice};
use finance_core::auth::{SESSION_ENDED, must_ask_first};
use finance_core::screenshots::{self, Shot};
use finance_core::{AppData, ChatMessage, ChatRole, SpendToday, Transaction, TxKind, YearMonth};

use crate::bridge;

/// What every turn of an AI chat starts with, fixed when the chat begins so
/// each request repeats the same prefix and OpenAI can reuse its cache.
#[derive(Debug, Clone, PartialEq)]
struct ChatContext {
    snapshot: serde_json::Value,
    /// Random per chat; also tells a late reply whether its chat still exists.
    cache_key: String,
}

fn new_chat_key() -> String {
    let part = || (js_sys::Math::random() * 4_294_967_296.0) as u32;
    format!("runway-chat-{:08x}{:08x}", part(), part())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Overview,
    Transactions,
    Budgets,
    Subscriptions,
    Accounts,
    Savings,
    Goals,
    Year,
    Currency,
    Stocks,
    Assistant,
    Settings,
}

impl Page {
    pub const ALL: [Page; 12] = [
        Page::Overview,
        Page::Transactions,
        Page::Budgets,
        Page::Subscriptions,
        Page::Accounts,
        Page::Savings,
        Page::Goals,
        Page::Year,
        Page::Currency,
        Page::Stocks,
        Page::Assistant,
        Page::Settings,
    ];

    /// Label for the narrow bottom tab bar.
    pub fn short_label(self) -> &'static str {
        match self {
            Page::Transactions => "Activity",
            Page::Subscriptions => "Subs",
            Page::Assistant => "AI",
            Page::Year => "Year",
            other => other.label(),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Page::Overview => "Overview",
            Page::Transactions => "Transactions",
            Page::Budgets => "Budgets",
            Page::Subscriptions => "Subscriptions",
            Page::Accounts => "Cards",
            Page::Savings => "Savings",
            Page::Goals => "Goals",
            Page::Year => "Year in spending",
            Page::Currency => "Currency",
            Page::Stocks => "Stocks",
            Page::Assistant => "AI assistant",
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
    /// Cash taken out of this debit card: a move to cash.
    Atm(u64),
    Edit(u64),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Toast {
    pub id: u64,
    pub message: String,
    pub undo: Undo,
}

/// What a toast's Undo button does.
#[derive(Debug, Clone, PartialEq)]
pub enum Undo {
    None,
    /// Puts back a deleted transaction (with a move's fee).
    Restore(Vec<Transaction>),
    /// Takes out the transactions a statement import added.
    Import(Vec<u64>),
    /// The salary hasn't arrived after all.
    Salary(u64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfirmAction {
    DeleteCategory(u64),
    /// Every transaction in a month.
    DeleteMonth(YearMonth),
    DeleteCard(u64),
    DeleteSavings(u64),
    DeleteLoan(u64),
    DeleteGoal(u64),
    DeleteSubscription(u64),
    DeleteDebit(u64),
    DeleteInstallment(u64),
    PayOffInstallment(u64),
    LoadSample,
    EraseAll,
    SignOut,
    /// The final sync failed: sign out anyway and lose unsynced changes.
    SignOutUnsynced,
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
    /// Transactions shows every month instead of `month`.
    pub tx_all: Signal<bool>,
    pub today: Signal<NaiveDate>,
    pub editor: Signal<Option<Editor>>,
    pub toast: Signal<Option<Toast>>,
    pub confirm: Signal<Option<ConfirmRequest>>,
    /// Transactions page: only those that used this card or account.
    pub account_filter: Signal<Option<u64>>,
    /// Accounts whose balance is hidden on their card (this device only).
    pub hidden_balances: Signal<Vec<u64>>,
    /// "Not yet" to the salary question: don't ask again this day.
    pub salary_snoozed: Signal<Option<NaiveDate>>,
    /// Screenshots shared to the phone app, until the import dialog takes them.
    pub shared_images: Signal<Vec<Vec<u8>>>,
    /// The phone app can remind about subscriptions (see `reminders`).
    pub reminders_available: Signal<bool>,
    /// What was last handed to the phone to schedule.
    reminders_scheduled: Signal<Option<Vec<finance_core::subscriptions::Reminder>>>,
    /// The user turned notifications down in Android.
    pub reminders_blocked: Signal<bool>,
    /// The chat with the AI assistant. Memory only: never saved or synced, so
    /// it's gone when the app closes (and on sign-out).
    pub ai_chat: Signal<Vec<ChatMessage>>,
    ai_context: Signal<Option<ChatContext>>,
    /// Waiting for the assistant's reply.
    pub ai_busy: Signal<bool>,
    pub ai_error: Signal<Option<String>>,
    /// The Overview's daily advice from the AI (see `want_advice`).
    pub advice: Signal<Option<DailyAdvice>>,
    pub advice_busy: Signal<bool>,
    /// The day advice was last asked for by itself, and the figures last sent.
    advice_asked: Signal<Option<NaiveDate>>,
    advice_figures: Signal<Option<serde_json::Value>>,
    /// The page was pulled down: syncing and fetching again.
    pub refreshing: Signal<bool>,
    /// Goes up with every pull; pages with their own data watch it.
    pub refreshes: Signal<u32>,
    /// Who is signed in (`None` until checked, and always in the browser preview).
    pub auth: Signal<Option<bridge::AuthStatus>>,
    /// A sign-in with Google, Facebook or Discord is waiting for the browser.
    pub auth_waiting: Signal<bool>,
    /// The last sign-in attempt failed with this message.
    pub auth_error: Signal<Option<String>>,
    /// The account's data (JSON) while asking whether to combine it with this
    /// device's on first sign-in.
    pub pending_choice: Signal<Option<String>>,
    /// The last sync failed with this message.
    pub sync_error: Signal<Option<String>>,
    sync_busy: Signal<bool>,
    /// The user chose "Combine both": the next round may merge without a base.
    combine_chosen: Signal<bool>,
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
            tx_all: Signal::new(false),
            today: Signal::new(today),
            editor: Signal::new(None),
            toast: Signal::new(None),
            confirm: Signal::new(None),
            account_filter: Signal::new(None),
            salary_snoozed: Signal::new(None),
            shared_images: Signal::new(Vec::new()),
            reminders_available: Signal::new(false),
            reminders_scheduled: Signal::new(None),
            reminders_blocked: Signal::new(false),
            ai_chat: Signal::new(Vec::new()),
            ai_context: Signal::new(None),
            ai_busy: Signal::new(false),
            ai_error: Signal::new(None),
            advice: Signal::new(bridge::read_advice()),
            hidden_balances: Signal::new(bridge::read_hidden_balances()),
            advice_busy: Signal::new(false),
            advice_asked: Signal::new(None),
            advice_figures: Signal::new(None),
            refreshing: Signal::new(false),
            refreshes: Signal::new(0),
            auth: Signal::new(None),
            auth_waiting: Signal::new(false),
            auth_error: Signal::new(None),
            pending_choice: Signal::new(None),
            sync_error: Signal::new(None),
            sync_busy: Signal::new(false),
            combine_chosen: Signal::new(false),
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

    pub fn signed_in(&self) -> bool {
        self.auth.peek().as_ref().is_some_and(|s| s.signed_in)
    }

    /// The session ended (signed out elsewhere, or expired): back to sign-in.
    /// This device's data stays; signing back in as the same account resumes.
    fn session_ended(mut self) {
        self.auth.set(Some(bridge::AuthStatus { signed_in: false, user: None }));
        self.auth_error.set(Some(SESSION_ENDED.into()));
    }

    /// After any successful sign-in. The first sync round decides what to do
    /// with this device's data (see `sync_round`).
    pub fn after_sign_in(mut self, result: bridge::AuthResult) {
        if result.wiped {
            // The previous account's data file is already gone from disk.
            self.data.set(AppData::default());
            self.clear_ai_chat();
            self.forget_advice();
            self.forget_hidden_balances();
        }
        self.auth_error.set(None);
        self.auth_waiting.set(false);
        self.auth.set(Some(bridge::AuthStatus { signed_in: true, user: Some(result.user) }));
        self.sync_now();
    }

    /// Answers the first-sign-in question: combine both, or use only the account's data.
    pub fn choose_first_sync(mut self, combine: bool) {
        let Some(json) = self.pending_choice.take() else { return };
        if combine {
            self.combine_chosen.set(true);
            self.sync_now();
        } else if let Ok(remote) = serde_json::from_str::<AppData>(&json) {
            // If the account changed since, the next round asks again.
            self.replace(remote.normalize());
        }
    }

    /// Syncs one last time, then signs out and removes the data from this
    /// device. If that sync doesn't land, asks before throwing changes away.
    pub fn sign_out(mut self, force: bool) {
        spawn_forever(async move {
            // Hold the sync slot so no other round runs during sign-out.
            while *self.sync_busy.peek() {
                gloo_timers::future::TimeoutFuture::new(100).await;
            }
            self.sync_busy.set(true);
            if !force {
                let mut synced = Err("another device kept changing your data.".to_string());
                for _ in 0..3 {
                    match self.sync_round().await {
                        Ok(round) if !round.lost_race && !round.asked => {
                            synced = Ok(());
                            break;
                        }
                        Ok(_) => {}
                        Err(e) => {
                            synced = Err(e);
                            break;
                        }
                    }
                }
                if let Err(e) = synced {
                    self.sync_busy.set(false);
                    self.ask(
                        "Sign out without syncing?",
                        &format!("Your latest changes haven't reached your account ({e}) Sign out anyway and lose them?"),
                        "Sign out anyway",
                        ConfirmAction::SignOutUnsynced,
                    );
                    return;
                }
            }
            self.finish_sign_out().await;
            self.sync_again.set(false);
            self.sync_busy.set(false);
        });
    }

    async fn finish_sign_out(mut self) {
        if let Err(e) = bridge::auth_sign_out().await {
            self.notify(format!("Couldn't sign out: {e}"));
            return;
        }
        // The files are gone; don't save the empty data back.
        self.data.set(AppData::default());
        self.shared_images.set(Vec::new());
        self.pending_choice.set(None);
        self.combine_chosen.set(false);
        self.sync_error.set(None);
        self.clear_ai_chat();
        self.forget_advice();
        self.forget_hidden_balances();
        self.page.set(Page::Overview);
        self.auth.set(Some(bridge::AuthStatus { signed_in: false, user: None }));
    }

    /// Merges this device's data with the synced copy and stores the result.
    /// One round runs at a time; changes made meanwhile get another round, so
    /// a slow round can never overwrite a newer change.
    pub fn sync_now(mut self) {
        // Nothing to sync with, or waiting for the first-sign-in answer.
        if !self.signed_in() || self.pending_choice.peek().is_some() {
            return;
        }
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
                            self.notify("Updated with changes from your other device.");
                        }
                        if round.lost_race {
                            self.sync_again.set(true);
                        }
                    }
                    Err(e) if e == SESSION_ENDED => {
                        self.session_ended();
                        break;
                    }
                    // This device's data is already saved locally (see `persist`).
                    Err(e) => self.sync_error.set(Some(e)),
                }
                if !*self.sync_again.peek() || self.pending_choice.peek().is_some() || !self.signed_in() {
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
        // Signed out (or the session ended) while reading: change nothing.
        if !self.signed_in() {
            return Err(SESSION_ENDED.into());
        }
        // Read this device's data only now, and set the result before any
        // await: a change made meanwhile is never overwritten.
        let local = self.data.peek().clone();
        // First sync with this account and both sides hold different data:
        // the user decides (`FirstSyncChoice`) before anything is merged.
        if must_ask_first(base.is_some(), *self.combine_chosen.peek(), &local, remote.as_ref()) {
            self.pending_choice.set(shared.data);
            return Ok(SyncRound { from_other_device: false, lost_race: false, asked: true });
        }
        let merged = match &remote {
            // A device with nothing entered yet takes the account as it is
            // (settings included) instead of merging its defaults in.
            Some(remote) if base.is_none() && !local.has_user_data() => remote.clone(),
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
        if committed {
            // There is a base now; the choice has been carried out.
            self.combine_chosen.set(false);
        }
        Ok(SyncRound { from_other_device, lost_race: !committed, asked: false })
    }

    /// Saves on this device right away, then syncs when sync is on, so
    /// nothing waits for (or is lost to) a slow or missing connection.
    fn persist(self) {
        self.persist_local();
        if self.signed_in() && self.pending_choice.peek().is_none() {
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

    /// Adds the user's message to the AI chat and asks for a reply. The first
    /// message takes the snapshot of this month's figures the chat runs on.
    pub fn send_ai_message(mut self, text: &str) {
        let text = text.trim();
        if text.is_empty() || *self.ai_busy.peek() {
            return;
        }
        if self.ai_context.peek().is_none() {
            let snapshot = finance_core::ai::snapshot(&self.data.peek(), *self.today.peek());
            self.ai_context.set(Some(ChatContext { snapshot, cache_key: new_chat_key() }));
        }
        self.ai_chat.write().push(ChatMessage::user(text));
        self.ask_ai();
    }

    /// Asks again after a failed request (the last message is still unanswered).
    pub fn retry_ai(self) {
        let unanswered = self.ai_chat.peek().last().is_some_and(|m| m.role == ChatRole::User);
        if unanswered && !*self.ai_busy.peek() {
            self.ask_ai();
        }
    }

    /// Forgets the chat, including the figures it started with. A reply still
    /// on its way is dropped when it arrives.
    pub fn clear_ai_chat(mut self) {
        self.ai_chat.set(Vec::new());
        self.ai_context.set(None);
        self.ai_busy.set(false);
        self.ai_error.set(None);
    }

    /// Has the AI copy the transactions out of a few prepared screenshots.
    pub async fn read_screenshots(self, images: Vec<String>) -> Result<Vec<Shot>, String> {
        let body = screenshots::request(&images, *self.today.peek()).to_string();
        let result = bridge::ai_review(&body).await.and_then(|raw| screenshots::parse(&raw, images.len()));
        if result.as_ref().is_err_and(|e| e == SESSION_ENDED) {
            self.session_ended();
        }
        result
    }

    /// Sends the whole chat and adds the reply. Runs outside any screen so
    /// leaving the page doesn't throw away a paid answer.
    fn ask_ai(mut self) {
        let Some(context) = self.ai_context.peek().clone() else { return };
        // Runway's server picks the model; this one is only a placeholder.
        let body = finance_core::ai::chat_request(
            &context.snapshot,
            &self.ai_chat.peek(),
            finance_core::ai::DEFAULT_MODEL,
            &context.cache_key,
        )
        .to_string();
        self.ai_busy.set(true);
        self.ai_error.set(None);
        spawn_forever(async move {
            let result = bridge::ai_review(&body).await.and_then(|raw| finance_core::ai::parse_chat_response(&raw));
            let same_chat = self.ai_context.peek().as_ref().is_some_and(|c| c.cache_key == context.cache_key);
            if !same_chat {
                return;
            }
            match result {
                Ok(text) => {
                    self.ai_chat.write().push(ChatMessage::assistant(text));
                    if *self.page.peek() != Page::Assistant {
                        self.notify("The AI assistant replied.");
                    }
                }
                Err(e) if e == SESSION_ENDED => self.session_ended(),
                Err(e) => self.ai_error.set(Some(e)),
            }
            self.ai_busy.set(false);
        });
    }

    pub fn syncing(&self) -> bool {
        (self.sync_busy)()
    }

    /// Gets the Overview's advice from the AI: by itself once a day (after the
    /// first sync, so it's about current figures), or `again` when the user
    /// pulled the page down and something changed since the last time.
    pub fn want_advice(mut self, again: bool) {
        let today = *self.today.peek();
        if !self.signed_in() || self.pending_choice.peek().is_some() || *self.advice_busy.peek() || *self.sync_busy.peek() {
            return;
        }
        let (figures, spend) = {
            let data = self.data.peek();
            (ai::snapshot(&data, today), SpendToday::compute(&data, today))
        };
        let have = self.advice.peek().as_ref().is_some_and(|a| a.date == today);
        let skip = if again {
            // The same figures would only buy the same advice.
            have && self.advice_figures.peek().as_ref() == Some(&figures)
        } else {
            have || *self.advice_asked.peek() == Some(today)
        };
        if skip || !spend.has_plan {
            return;
        }
        self.advice_asked.set(Some(today));
        self.advice_figures.set(Some(figures.clone()));
        self.advice_busy.set(true);
        spawn_forever(async move {
            let body = ai::advice_request(&figures, ai::DEFAULT_MODEL).to_string();
            let result = bridge::ai_review(&body).await.and_then(|raw| ai::parse_chat_response(&raw));
            // Signed out, or erased, while waiting: this advice is about data that's gone.
            if self.advice_figures.peek().as_ref() != Some(&figures) {
                return;
            }
            self.advice_busy.set(false);
            match result {
                // One that quotes an amount Runway didn't work out isn't shown.
                Ok(text) => {
                    if let Some(advice) = DailyAdvice::new(&text, &figures, &spend, today) {
                        bridge::write_advice(Some(&advice));
                        self.advice.set(Some(advice));
                    }
                }
                Err(e) if e == SESSION_ENDED => self.session_ended(),
                // Runway's own advice stays; the next pull asks again.
                Err(_) => self.advice_figures.set(None),
            }
        });
    }

    /// The user hid this account's balance on its card.
    pub fn balance_hidden(self, id: u64) -> bool {
        self.hidden_balances.read().contains(&id)
    }

    pub fn toggle_balance(mut self, id: u64) {
        let mut ids = self.hidden_balances.write();
        match ids.iter().position(|x| *x == id) {
            Some(at) => drop(ids.remove(at)),
            None => ids.push(id),
        }
        bridge::write_hidden_balances(&ids);
    }

    /// Other data may use the same ids for other accounts.
    pub fn forget_hidden_balances(mut self) {
        bridge::write_hidden_balances(&[]);
        self.hidden_balances.set(vec![]);
    }

    pub fn forget_advice(mut self) {
        bridge::write_advice(None);
        self.advice.set(None);
        self.advice_asked.set(None);
        self.advice_figures.set(None);
        self.advice_busy.set(false);
    }

    /// The page was pulled down: syncs, then gets what the open page shows anew.
    pub fn refresh(mut self) {
        if *self.refreshing.peek() {
            return;
        }
        self.refreshing.set(true);
        let now = bridge::today();
        if *self.today.peek() != now {
            self.today.set(now);
        }
        self.sync_now();
        self.refreshes += 1;
        spawn_forever(async move {
            // Long enough to be seen, never stuck on a slow connection.
            let wait = async |busy: Signal<bool>, tries: u32| {
                for _ in 0..tries {
                    gloo_timers::future::TimeoutFuture::new(200).await;
                    if !*busy.peek() {
                        break;
                    }
                }
            };
            gloo_timers::future::TimeoutFuture::new(400).await;
            wait(self.sync_busy, 100).await;
            if *self.page.peek() == Page::Overview {
                self.want_advice(true);
                wait(self.advice_busy, 150).await;
            }
            self.refreshing.set(false);
            if self.signed_in()
                && let Some(e) = self.sync_error.peek().clone()
            {
                self.notify(format!("Couldn't sync: {e}"));
            }
        });
    }

    pub fn notify(self, message: impl Into<String>) {
        self.notify_undo(message, Undo::None);
    }

    /// A message with an Undo button.
    pub fn notify_undo(mut self, message: impl Into<String>, undo: Undo) {
        // An import, a salary or a deleted month takes a moment to look over before deciding.
        let takes_time = match &undo {
            Undo::Import(_) | Undo::Salary(_) => true,
            Undo::Restore(removed) => removed.len() > 2,
            Undo::None => false,
        };
        let shown_for = if takes_time { 20_000 } else { 6000 };
        let id = *self.toast_seq.peek() + 1;
        self.toast_seq.set(id);
        self.toast.set(Some(Toast {
            id,
            message: message.into(),
            undo,
        }));
        spawn_forever(async move {
            gloo_timers::future::TimeoutFuture::new(shown_for).await;
            if self.toast.peek().as_ref().is_some_and(|t| t.id == id) {
                self.toast.set(None);
            }
        });
    }

    pub fn go(mut self, page: Page) {
        self.page.set(page);
    }

    /// Schedules phone reminders for subscriptions renewing in the next 60
    /// days (none when turned off). Only talks to the phone when the list
    /// changed since last time.
    pub fn reschedule_reminders(mut self) {
        if !*self.reminders_available.peek() {
            return;
        }
        let list = {
            let data = self.data.peek();
            if data.settings.sub_reminders { data.subscription_reminders(bridge::now(), 60) } else { Vec::new() }
        };
        if self.reminders_scheduled.peek().as_ref() == Some(&list) {
            return;
        }
        self.reminders_scheduled.set(Some(list.clone()));
        spawn_forever(async move {
            match bridge::reminders_schedule(&list).await {
                Ok(allowed) => self.reminders_blocked.set(!allowed),
                Err(e) => {
                    // Try again on the next change.
                    self.reminders_scheduled.set(None);
                    self.notify(format!("Couldn't set subscription reminders: {e}"));
                }
            }
        });
    }

    /// Opens Transactions showing only what used this card or account.
    /// "See all" of one account: whichever months it was used in.
    pub fn show_account(mut self, id: u64) {
        self.tx_all.set(true);
        self.account_filter.set(Some(id));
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
    /// Stopped to ask the first-sign-in question; nothing was stored.
    asked: bool,
}
