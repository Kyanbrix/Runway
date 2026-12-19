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
//! collapsed into one, so a charge is never counted twice.

use std::collections::{BTreeMap, BTreeSet, HashMap};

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
    crate::debit::DebitAccount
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
    add!(categories, transactions, cards, savings, goals, subscriptions, debit_accounts);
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
    data.savings.iter_mut().for_each(|x| swap(&mut x.id));
    data.goals.iter_mut().for_each(|x| swap(&mut x.id));
    data.debit_accounts.iter_mut().for_each(|x| swap(&mut x.id));
    for t in &mut data.transactions {
        swap(&mut t.id);
        swap(&mut t.category_id);
        swap_opt(&mut t.account);
        swap_opt(&mut t.goal);
        swap_opt(&mut t.subscription);
        swap_opt(&mut t.debit);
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
        ai_review: merge_value(b.map(|x| &x.ai_review), &local.ai_review, &remote.ai_review),
        next_id: next,
    };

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
        phone.delete_transaction(first).unwrap();
        laptop.transactions.iter_mut().find(|t| t.id == second).unwrap().amount = 250;
        laptop.settings.salary = 4_500_000;
        let merged = merge(Some(&base), &laptop, &phone);
        assert_eq!(amounts(&merged), vec![250]);
        assert_eq!(merged.settings.salary, 4_500_000);
        // An item edited here but deleted there is kept.
        let mut phone = base.clone();
        phone.delete_transaction(second).unwrap();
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

    #[test]
    fn without_a_common_base_nothing_is_lost() {
        let base = base();
        let (mut phone, mut laptop) = (base.clone(), base.clone());
        expense(&mut phone, 300, 3);
        laptop.delete_transaction(base.transactions[0].id).unwrap();
        let merged = merge(None, &laptop, &phone);
        // No base: a deletion can't be told apart from an addition, so it's kept.
        assert_eq!(amounts(&merged), vec![100, 200, 300]);
    }
}
