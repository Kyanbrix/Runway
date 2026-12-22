//! Savings accounts as piggy banks on a shelf. The details, menu and forms are
//! the ones the Cards page uses.

use dioxus::prelude::*;
use finance_core::wallet::piggy_banks;
use finance_core::{PESO, savings_statuses};

use crate::components::icons::{Icon, Svg};
use crate::components::piggy::PiggyBank;
use crate::pages::accounts::{AccountDetails, AccountMenu, DebitBalanceDialog, Dialog, Face, SavingsDialog, Slot};
use crate::store::use_store;

/// The emptiest piggy bank's size next to the fullest one's.
const SMALLEST: f64 = 0.74;

#[component]
pub fn Savings() -> Element {
    let store = use_store();
    let mut dialog = use_signal(|| None::<Dialog>);
    let mut selected = use_signal(|| None::<u64>);
    let today = (store.today)();
    let slots: Vec<(Slot, i64)> = {
        let data = store.data.read();
        let statuses = savings_statuses(&data, (store.month)());
        piggy_banks(&data)
            .into_iter()
            .filter_map(|entry| {
                let status = statuses.iter().find(|s| s.account_id == entry.id)?.clone();
                let balance = status.balance;
                Some((Slot { entry, face: Face::Savings(status), inside: vec![] }, balance))
            })
            .collect()
    };
    let known = slots.iter().map(|s| s.0.entry.id).max();
    let total: i64 = slots.iter().map(|s| s.1).sum();
    let fullest = slots.iter().map(|s| s.1).max().unwrap_or(0).max(1) as f64;
    let current = selected().and_then(|id| slots.iter().find(|s| s.0.entry.id == id)).or(slots.first()).map(|s| s.0.clone());
    let current_id = current.as_ref().map(|s| s.entry.id);

    rsx! {
        div { class: "page savings-page",
            header { class: "page-head",
                div {
                    h1 { class: "page-title", "Savings" }
                    if slots.len() > 1 {
                        p { class: "pig-total", "{PESO.format(total)} in {slots.len()} piggy banks" }
                    }
                }
                if let Some(slot) = current.clone() {
                    AccountMenu { key: "{slot.entry.id}", slot, on_dialog: move |d| dialog.set(Some(d)) }
                }
            }
            if slots.is_empty() {
                section { class: "panel wallet-empty",
                    div { class: "pig-alone",
                        PiggyBank { color: 2, balance: 0, on_tap: |_| {}, span { class: "sr-only", "Piggy bank" } }
                    }
                    h2 { "No savings yet" }
                    p { "Add a savings account and it gets its own piggy bank here. Money you put in isn't counted as spending." }
                    button { class: "btn primary", onclick: move |_| dialog.set(Some(Dialog::Savings(None))),
                        Svg { icon: Icon::Plus, size: 18 } "Add savings account"
                    }
                }
            } else {
                div { class: "pig-shelf", role: "group", "aria-label": "Your piggy banks",
                    for (slot, balance) in slots.iter().cloned() {
                        PiggyBank {
                            key: "{slot.entry.id}",
                            color: slot.entry.color,
                            balance,
                            size: SMALLEST + (1.0 - SMALLEST) * (balance.max(0) as f64 / fullest).sqrt(),
                            selected: Some(slot.entry.id) == current_id,
                            on_tap: move |_| selected.set(Some(slot.entry.id)),
                            span { class: "pig-label",
                                span { class: "pig-name", "{slot.entry.name}" }
                                span { class: "pig-amount", "{PESO.format(balance)}" }
                            }
                        }
                    }
                }
                button { class: "btn ghost pig-add", onclick: move |_| dialog.set(Some(Dialog::Savings(None))),
                    Svg { icon: Icon::Plus, size: 18 } "Add savings account"
                }
                if let Some(slot) = current {
                    AccountDetails { key: "{slot.entry.id}", slot, today, on_dialog: move |d| dialog.set(Some(d)) }
                }
            }
        }
        match dialog() {
            Some(Dialog::Savings(id)) => rsx! {
                SavingsDialog {
                    id,
                    on_close: move |_| {
                        dialog.set(None);
                        // A new account has the highest id: show it.
                        let newest = piggy_banks(&store.data.peek()).iter().map(|e| e.id).max();
                        if id.is_none() && newest > known {
                            selected.set(newest);
                        }
                    },
                }
            },
            Some(Dialog::DebitBalance(id)) => rsx! { DebitBalanceDialog { id, on_close: move |_| dialog.set(None) } },
            _ => rsx! {},
        }
    }
}
