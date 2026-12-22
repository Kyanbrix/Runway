//! Merging data from two devices that share one copy in the cloud.
//!
//! Each device remembers the *base*: the last shared version it saw. When the
//! shared copy has changed, [`merge`] compares this device's
//! data and the shared data against that base, item by item:
//!
//! - changed on one side only: that side's version wins;
//! - changed on both sides: this device's version wins;
//! - deleted on one side and untouched on the other: it stays deleted;
//! - added on either side: kept. Two new items that got the same id on
//!   different devices are both kept, and this device's one gets a new id.
//!
//! Subscription charges recorded by both devices for the same month are
//! collapsed into one, so a charge is never counted twice. The same goes for a
//! salary confirmed on both.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::installments::InstallmentPart;
use crate::model::AppData;
use crate::month::YearMonth;

/// Something stored in one of `AppData`'s lists, identified by `id`.
trait Item: Clone + PartialEq {
    fn id(&self) -> u64;
}

macro_rules! item {
    ($($t:ty),*) => { $(impl Item for $t { fn id(&self) -> u64 { self.id } })* };
}
item!(
    crate::model::Category,
    crate::model::Transaction,
    crate::model::CreditCard,
    crate::model::SavingsAccount,
    crate::model::Goal,
    crate::subscriptions::Subscription,
    crate::debit::DebitAccount,
    crate::installments::Installment,
    crate::salary::SalaryReceipt,
    crate::loans::Loan
);

/// Three-way merge of one list. `base` is `None` when there is no common
/// ancestor: then everything from both sides is kept, and this device wins
/// when both have the same id.
fn merge_list<T: Item>(base: Option<&[T]>, local: &[T], remote: &[T]) -> Vec<T> {
    let by_id = |v: &[T]| v.iter().map(|x| (x.id(), x.clone())).collect::<HashMap<_, _>>();
    let (l, r) = (by_id(local), by_id(remote));
    let b = base.map(by_id);
    let pick = |id: u64| -> Option<T> {
        let (lv, rv) = (l.get(&id), r.get(&id));
        let Some(b) = &b else { return lv.or(rv).cloned() };
        match (b.get(&id), lv, rv) {
            (Some(bv), Some(lv), Some(rv)) => Some(if lv == bv { rv.clone() } else { lv.clone() }),
            // Deleted on the other device: gone, unless this device changed it.
            (Some(bv), Some(lv), None) => (lv != bv).then(|| lv.clone()),
            (Some(bv), None, Some(rv)) => (rv != bv).then(|| rv.clone()),
            (_, lv, rv) => lv.or(rv).cloned(),
        }
    };
    // Shared order first, then items only this device has.
    let mut seen = BTreeSet::new();
    remote
        .iter()
        .chain(local.iter())
        .filter(|x| seen.insert(x.id()))
        .filter_map(|x| pick(x.id()))
        .collect()
}

fn merge_value<T: Clone + PartialEq>(base: Option<&T>, local: &T, remote: &T) -> T {
    match base {
        Some(b) if local == b => remote.clone(),
        _ => local.clone(),
    }
}

/// Every id used by any item.
fn all_ids(data: &AppData) -> BTreeSet<u64> {
    let mut ids = BTreeSet::new();
    ids.extend(data.categories.iter().map(|x| x.id));
    ids.extend(data.transactions.iter().map(|x| x.id));
    ids.extend(data.cards.iter().map(|x| x.id));
    ids.extend(data.savings.iter().map(|x| x.id));
    ids.extend(data.goals.iter().map(|x| x.id));
    ids.extend(data.subscriptions.iter().map(|x| x.id));
    ids.extend(data.debit_accounts.iter().map(|x| x.id));
    ids.extend(data.installments.iter().map(|x| x.id));
    ids.extend(data.salary_receipts.iter().map(|x| x.id));
    ids.extend(data.loans.iter().map(|x| x.id));
    ids
}

/// Items that are identified by `id`, as (id, its JSON) for comparison.
fn items(data: &AppData) -> HashMap<u64, serde_json::Value> {
    let mut out = HashMap::new();
    macro_rules! add {
        ($($list:ident),*) => {$(
            for x in &data.$list {
                out.insert(x.id, serde_json::to_value(x).unwrap_or_default());
            }
        )*};
    }
    add!(categories, transactions, cards, savings, goals, subscriptions, debit_accounts, installments, salary_receipts, loans);
    out
}

/// Gives a new id to an item, and updates everything in `data` that refers to it.
fn remap_id(data: &mut AppData, old: u64, new: u64) {
    let swap = |v: &mut u64| {
        if *v == old {
            *v = new;
        }
    };
    let swap_opt = |v: &mut Option<u64>| {
        if *v == Some(old) {
            *v = Some(new);
        }
    };
    data.categories.iter_mut().for_each(|x| swap(&mut x.id));
    data.cards.iter_mut().for_each(|x| swap(&mut x.id));
    for a in &mut data.savings {
        swap(&mut a.id);
        swap_opt(&mut a.debit);
    }
    data.goals.iter_mut().for_each(|x| swap(&mut x.id));
    data.debit_accounts.iter_mut().for_each(|x| swap(&mut x.id));
    data.loans.iter_mut().for_each(|x| swap(&mut x.id));
    for t in &mut data.transactions {
        swap(&mut t.id);
        swap(&mut t.category_id);
        swap_opt(&mut t.account);
        swap_opt(&mut t.goal);
        swap_opt(&mut t.subscription);
        swap_opt(&mut t.debit);
        swap_opt(&mut t.fee_of);
        swap_opt(&mut t.installment);
    }
    for r in &mut data.salary_receipts {
        swap(&mut r.id);
        swap(&mut r.account);
    }
    for p in &mut data.installments {
        swap(&mut p.id);
        swap(&mut p.card);
        swap(&mut p.category_id);
    }
    for s in &mut data.subscriptions {
        swap(&mut s.id);
        swap(&mut s.category_id);
        swap_opt(&mut s.account);
        swap_opt(&mut s.debit);
    }
}

/// Merges this device's data with the shared copy. See the module docs.
pub fn merge(base: Option<&AppData>, local: &AppData, remote: &AppData) -> AppData {
    // New items on both devices that ended up with the same id: renumber ours.
    let mut local = local.clone();
    let base_ids = base.map(all_ids).unwrap_or_default();
    let remote_items = items(remote);
    let highest = all_ids(&local).into_iter().chain(all_ids(remote)).max().unwrap_or(0);
    let mut next = (highest + 1).max(local.next_id).max(remote.next_id);
    if base.is_some() {
        let local_items = items(&local);
        let mut clashes: Vec<u64> = local_items
            .iter()
            .filter(|(id, v)| !base_ids.contains(id) && remote_items.get(id).is_some_and(|rv| rv != *v))
            .map(|(id, _)| *id)
            .collect();
        clashes.sort_unstable();
        for old in clashes {
            remap_id(&mut local, old, next);
            next += 1;
        }
    }

    let b = base;
    let mut merged = AppData {
        version: local.version.max(remote.version),
        settings: merge_value(b.map(|x| &x.settings), &local.settings, &remote.settings),
        categories: merge_list(b.map(|x| x.categories.as_slice()), &local.categories, &remote.categories),
        transactions: merge_list(b.map(|x| x.transactions.as_slice()), &local.transactions, &remote.transactions),
        cards: merge_list(b.map(|x| x.cards.as_slice()), &local.cards, &remote.cards),
        savings: merge_list(b.map(|x| x.savings.as_slice()), &local.savings, &remote.savings),
        goals: merge_list(b.map(|x| x.goals.as_slice()), &local.goals, &remote.goals),
        subscriptions: merge_list(b.map(|x| x.subscriptions.as_slice()), &local.subscriptions, &remote.subscriptions),
        debit_accounts: merge_list(b.map(|x| x.debit_accounts.as_slice()), &local.debit_accounts, &remote.debit_accounts),
        installments: merge_list(b.map(|x| x.installments.as_slice()), &local.installments, &remote.installments),
        salary_receipts: merge_list(b.map(|x| x.salary_receipts.as_slice()), &local.salary_receipts, &remote.salary_receipts),
        loans: merge_list(b.map(|x| x.loans.as_slice()), &local.loans, &remote.loans),
        next_id: next,
    };
    // The same payday confirmed on both devices arrived once.
    merged.salary_receipts.sort_by_key(|r| (r.month, r.nth, r.id));
    merged.salary_receipts.dedup_by_key(|r| (r.month, r.nth));

    // A subscription charged on either device stays charged.
    let charged: HashMap<u64, YearMonth> = local
        .subscriptions
        .iter()
        .chain(&remote.subscriptions)
        .filter_map(|s| s.last_charged.map(|m| (s.id, m)))
        .fold(HashMap::new(), |mut acc, (id, m)| {
            let e = acc.entry(id).or_insert(m);
            *e = (*e).max(m);
            acc
        });
    for s in &mut merged.subscriptions {
        if let Some(m) = charged.get(&s.id) {
            s.last_charged = Some(s.last_charged.map_or(*m, |x| x.max(*m)));
        }
    }
    // Both devices recording the same month's charge: keep the first one.
    let mut kept: BTreeMap<(u64, YearMonth), u64> = BTreeMap::new();
    for t in &merged.transactions {
        if let Some(s) = t.subscription {
            let key = (s, YearMonth::of(t.date));
            let e = kept.entry(key).or_insert(t.id);
            *e = (*e).min(t.id);
        }
    }
    merged
        .transactions
        .retain(|t| t.subscription.is_none_or(|s| kept.get(&(s, YearMonth::of(t.date))) == Some(&t.id)));

    // A portion billed on either device stays billed.
    let billed: HashMap<u64, u8> = local.installments.iter().chain(&remote.installments).fold(HashMap::new(), |mut acc, p| {
        let e = acc.entry(p.id).or_insert(p.billed);
        *e = (*e).max(p.billed);
        acc
    });
    for p in &mut merged.installments {
        if let Some(b) = billed.get(&p.id) {
            p.billed = p.billed.max(*b);
        }
    }
    // A plan paid off on one device: its payoff covers portions the other
    // device may have recorded meanwhile. The earliest-starting payoff wins.
    let mut payoff: BTreeMap<u64, (u8, u64)> = BTreeMap::new();
    for t in &merged.transactions {
        if let (Some(p), Some(InstallmentPart::PayOff { from })) = (t.installment, t.installment_part) {
            let e = payoff.entry(p).or_insert((from, t.id));
            *e = (*e).min((from, t.id));
        }
    }
    merged.transactions.retain(|t| {
        let (Some(p), Some(part)) = (t.installment, t.installment_part) else { return true };
        let Some(&(from, payoff_id)) = payoff.get(&p) else { return true };
        match part {
            InstallmentPart::Portion(k) => k < from,
            InstallmentPart::PayOff { .. } => t.id == payoff_id,
        }
    });
    // Both devices recording the same portion: keep the first one.
    let mut kept: BTreeMap<(u64, InstallmentPart), u64> = BTreeMap::new();
    for t in &merged.transactions {
        if let (Some(p), Some(part)) = (t.installment, t.installment_part) {
            let e = kept.entry((p, part)).or_insert(t.id);
            *e = (*e).min(t.id);
        }
    }
    merged.transactions.retain(|t| match (t.installment, t.installment_part) {
        (Some(p), Some(part)) => kept.get(&(p, part)) == Some(&t.id),
        _ => true,
    });

    // The same statement imported on both devices: keep the first of each row.
    let mut kept: BTreeMap<String, u64> = BTreeMap::new();
    for t in &merged.transactions {
        if let Some(r) = &t.bank_ref {
            let e = kept.entry(r.clone()).or_insert(t.id);
            *e = (*e).min(t.id);
        }
    }
    merged.transactions.retain(|t| t.bank_ref.as_ref().is_none_or(|r| kept.get(r) == Some(&t.id)));

    merged.normalize()
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;

    use super::*;
    use crate::model::{CardInput, TxInput, TxKind};
    use crate::subscriptions::SubscriptionInput;

    fn d(day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, day).unwrap()
    }

    fn expense(data: &mut AppData, amount: i64, day: u32) -> u64 {
        data.add_transaction(TxInput {
            kind: TxKind::Expense,
            amount,
            category_id: 2,
            date: d(day),
            note: String::new(),
            account: None,
            goal: None,
            debit: None,
            recipient: None,
        })
        .unwrap()
    }

    fn base() -> AppData {
        let mut data = AppData::default();
        data.settings.salary = 4_000_000;
        expense(&mut data, 100, 1);
        expense(&mut data, 200, 2);
        data
    }

    fn amounts(data: &AppData) -> Vec<i64> {
        let mut v: Vec<i64> = data.transactions.iter().map(|t| t.amount).collect();
        v.sort_unstable();
        v
    }

    #[test]
    fn a_salary_confirmed_on_both_devices_counts_once() {
        let day = |d| chrono::NaiveDate::from_ymd_opt(2026, 12, d).unwrap();
        let mut base = AppData::default();
        base.settings.salary = 4_000_000;
        let input = crate::debit::DebitInput { name: "BPI".into(), paydays: vec![14, 29], kind: crate::debit::AccountKind::Bank };
        let id = base.add_debit(input, 0, day(20)).unwrap();
        base.ask_for_salaries(day(20));
        let pay = base.salary_to_confirm(day(28)).unwrap();
        let (mut laptop, mut phone) = (base.clone(), base.clone());
        laptop.salary_arrived(pay, day(28), 2_000_000, false).unwrap();
        phone.salary_arrived(pay, day(29), 2_000_000, false).unwrap();
        let merged = merge(Some(&base), &laptop, &phone);
        assert_eq!(merged.salary_receipts.len(), 1);
        assert_eq!(crate::debit::debit_balance_on(&merged, merged.debit_account(id).unwrap(), day(30)), 2_000_000);
        // Confirmed on one device only: the other gets it.
        assert_eq!(merge(Some(&base), &base, &phone).salary_receipts, phone.salary_receipts);
    }

    #[test]
    fn fee_added_on_both_devices_counts_once() {
        let date = NaiveDate::from_ymd_opt(2026, 12, 10).unwrap();
        let mut base = AppData::default().normalize();
        let bpi = base
            .add_debit(
                crate::debit::DebitInput { name: "BPI".into(), paydays: vec![], kind: crate::debit::AccountKind::Bank },
                0,
                date,
            )
            .unwrap();
        let input = crate::moves::MoveInput { from: Some(bpi), to: None, amount: 1_000, fee: 0, date, note: String::new() };
        let id = base.record_move(input.clone()).unwrap();
        let (mut phone, mut laptop) = (base.clone(), base.clone());
        phone.update_move(id, crate::moves::MoveInput { fee: 1_500, ..input.clone() }).unwrap();
        laptop.update_move(id, crate::moves::MoveInput { fee: 2_000, ..input }).unwrap();
        let merged = merge(Some(&base), &phone, &laptop);
        assert_eq!(merged.transactions.iter().filter(|t| t.fee_of == Some(id)).count(), 1);
        assert_eq!(merged.transactions.iter().filter(|t| t.note == "Transfer fee").count(), 1);
    }

    #[test]
    fn remap_id_updates_fee_of() {
        let mut data = AppData::default().normalize();
        let date = NaiveDate::from_ymd_opt(2026, 12, 10).unwrap();
        let input = crate::moves::MoveInput { from: None, to: None, amount: 1, fee: 0, date, note: String::new() };
        let bpi = data
            .add_debit(
                crate::debit::DebitInput { name: "BPI".into(), paydays: vec![], kind: crate::debit::AccountKind::Bank },
                0,
                date,
            )
            .unwrap();
        let id = data.record_move(crate::moves::MoveInput { from: Some(bpi), fee: 15, ..input }).unwrap();
        remap_id(&mut data, id, 9_000);
        assert!(data.transactions.iter().any(|t| t.id == 9_000 && t.kind == TxKind::Move));
        assert!(data.transactions.iter().any(|t| t.fee_of == Some(9_000)));
    }

    #[test]
    fn both_devices_add_purchases_offline() {
        let base = base();
        let (mut phone, mut laptop) = (base.clone(), base.clone());
        let p = expense(&mut phone, 300, 3);
        let l = expense(&mut laptop, 400, 3);
        assert_eq!(p, l, "both devices hand out the same next id");
        let merged = merge(Some(&base), &laptop, &phone);
        assert_eq!(amounts(&merged), vec![100, 200, 300, 400]);
        let ids: BTreeSet<u64> = merged.transactions.iter().map(|t| t.id).collect();
        assert_eq!(ids.len(), 4, "the clashing id was renumbered");
        assert!(merged.next_id > *ids.iter().max().unwrap());
        // Merging the result again changes nothing.
        assert_eq!(merge(Some(&merged), &merged, &merged), merged);
    }

    #[test]
    fn edits_and_deletes_carry_across() {
        let base = base();
        let first = base.transactions[0].id;
        let second = base.transactions[1].id;
        let (mut phone, mut laptop) = (base.clone(), base.clone());
        assert_eq!(phone.delete_transaction(first).len(), 1);
        laptop.transactions.iter_mut().find(|t| t.id == second).unwrap().amount = 250;
        laptop.settings.salary = 4_500_000;
        let merged = merge(Some(&base), &laptop, &phone);
        assert_eq!(amounts(&merged), vec![250]);
        assert_eq!(merged.settings.salary, 4_500_000);
        // An item edited here but deleted there is kept.
        let mut phone = base.clone();
        assert_eq!(phone.delete_transaction(second).len(), 1);
        let merged = merge(Some(&base), &laptop, &phone);
        assert_eq!(amounts(&merged), vec![100, 250]);
    }

    #[test]
    fn new_card_with_clashing_id_keeps_its_purchases() {
        let base = base();
        let (mut phone, mut laptop) = (base.clone(), base.clone());
        let card = CardInput {
            name: "Visa".into(),
            limit: 5_000_000,
            due_day: 15,
            statement_day: Some(25),
            apr_bps: 0,
            opening_balance: 0,
            opening_date: d(1),
            opening_billed: None,
        };
        let phone_card = phone.add_card(card.clone()).unwrap();
        let laptop_card = laptop.add_card(CardInput { name: "BPI".into(), ..card }).unwrap();
        assert_eq!(phone_card, laptop_card);
        let tx = expense(&mut laptop, 999, 4);
        laptop.transactions.iter_mut().find(|t| t.id == tx).unwrap().account = Some(laptop_card);
        let merged = merge(Some(&base), &laptop, &phone);
        assert_eq!(merged.cards.len(), 2);
        let bpi = merged.cards.iter().find(|c| c.name == "BPI").unwrap().id;
        assert_ne!(bpi, phone_card);
        let t = merged.transactions.iter().find(|t| t.amount == 999).unwrap();
        assert_eq!(t.account, Some(bpi), "the purchase followed its renumbered card");
    }

    #[test]
    fn subscription_charged_on_both_devices_counts_once() {
        let mut base = base();
        base.add_subscription(SubscriptionInput {
            name: "Netflix".into(),
            amount: 54_900,
            billing_day: 15,
            category_id: 7,
            account: None,
            debit: None,
            start: d(1),
        })
        .unwrap();
        let (mut phone, mut laptop) = (base.clone(), base.clone());
        phone.sync_subscriptions(d(16));
        expense(&mut phone, 300, 16);
        laptop.sync_subscriptions(d(17));
        let merged = merge(Some(&base), &laptop, &phone);
        let charges = merged.transactions.iter().filter(|t| t.subscription.is_some()).count();
        assert_eq!(charges, 1);
        assert_eq!(amounts(&merged), vec![100, 200, 300, 54_900]);
        assert_eq!(merged.subscriptions[0].last_charged, Some(YearMonth::new(2026, 12)));
    }

    fn base_with_card() -> (AppData, u64) {
        let mut data = base();
        let card = data
            .add_card(CardInput {
                name: "BPI".into(),
                limit: 10_000_000,
                due_day: 5,
                statement_day: Some(15),
                apr_bps: 0,
                opening_balance: 0,
                opening_date: NaiveDate::from_ymd_opt(2026, 9, 1).unwrap(),
                opening_billed: None,
            })
            .unwrap();
        (data, card)
    }

    fn plan(card: u64, name: &str) -> crate::installments::InstallmentInput {
        crate::installments::InstallmentInput {
            card,
            name: name.into(),
            category_id: 6,
            price: 3_600_000,
            months: 12,
            addon_bps: 0,
            bought: NaiveDate::from_ymd_opt(2026, 10, 1).unwrap(),
            already_billed: 0,
        }
    }

    #[test]
    fn installment_portion_on_both_devices_counts_once() {
        let (mut base, card) = base_with_card();
        let id = base.add_installment(plan(card, "Phone"), d(1)).unwrap();
        let (mut phone, mut laptop) = (base.clone(), base.clone());
        // The phone's ids shift, so its portions get other ids than the laptop's.
        expense(&mut phone, 300, 1);
        phone.sync_installments(d(16));
        laptop.sync_installments(NaiveDate::from_ymd_opt(2026, 11, 20).unwrap());
        let merged = merge(Some(&base), &laptop, &phone);
        let portions: Vec<_> = merged.transactions.iter().filter(|t| t.installment == Some(id)).collect();
        assert_eq!(portions.len(), 3);
        assert_eq!(merged.installment(id).unwrap().billed, 3);
        assert!(merged.clone().sync_installments(d(16)).is_empty());
    }

    fn plan_total(data: &AppData, id: u64) -> i64 {
        data.transactions.iter().filter(|t| t.installment == Some(id)).map(|t| t.amount).sum()
    }

    #[test]
    fn payoff_on_a_billing_day_survives_sync() {
        let (mut base, card) = base_with_card();
        let id = base.add_installment(plan(card, "Phone"), d(1)).unwrap();
        let mut phone = base.clone();
        phone.sync_installments(d(15)); // portion 3 dated Dec 15
        phone.pay_off_installment(id, d(15)).unwrap(); // payoff dated Dec 15 too
        assert_eq!(plan_total(&phone, id), 3_600_000);
        let merged = merge(Some(&base), &phone, &base);
        assert_eq!(plan_total(&merged, id), 3_600_000);
    }

    #[test]
    fn payoff_on_one_device_and_next_portion_on_another_bill_once() {
        let (mut base, card) = base_with_card();
        let id = base.add_installment(plan(card, "Phone"), d(1)).unwrap();
        base.sync_installments(d(21)); // portions 1-3
        let (mut phone, mut laptop) = (base.clone(), base.clone());
        phone.pay_off_installment(id, d(21)).unwrap(); // covers portions 4-12
        expense(&mut laptop, 300, 22); // shift the laptop's ids
        laptop.sync_installments(NaiveDate::from_ymd_opt(2027, 1, 16).unwrap()); // portion 4, Jan 15
        for merged in [merge(Some(&base), &laptop, &phone), merge(Some(&base), &phone, &laptop)] {
            assert_eq!(plan_total(&merged, id), 3_600_000);
            assert!(merged.installment(id).unwrap().done());
        }
    }

    #[test]
    fn installment_ids_are_remapped() {
        let (base, card) = base_with_card();
        let (mut phone, mut laptop) = (base.clone(), base.clone());
        let phone_plan = phone.add_installment(plan(card, "Phone"), d(1)).unwrap();
        let laptop_plan = laptop.add_installment(plan(card, "Laptop"), d(1)).unwrap();
        assert_eq!(phone_plan, laptop_plan);
        phone.sync_installments(d(16));
        laptop.sync_installments(d(16));
        let merged = merge(Some(&base), &laptop, &phone);
        assert_eq!(merged.installments.len(), 2);
        for p in &merged.installments {
            let portions: Vec<_> = merged.transactions.iter().filter(|t| t.installment == Some(p.id)).collect();
            assert_eq!(portions.len(), 3, "{}", p.name);
            assert!(portions.iter().all(|t| t.note.starts_with(&p.name)), "{}", p.name);
        }
    }

    #[test]
    fn without_a_common_base_nothing_is_lost() {
        let base = base();
        let (mut phone, mut laptop) = (base.clone(), base.clone());
        expense(&mut phone, 300, 3);
        assert_eq!(laptop.delete_transaction(base.transactions[0].id).len(), 1);
        let merged = merge(None, &laptop, &phone);
        // No base: a deletion can't be told apart from an addition, so it's kept.
        assert_eq!(amounts(&merged), vec![100, 200, 300]);
    }
}
