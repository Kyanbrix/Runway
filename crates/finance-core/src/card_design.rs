//! Which bank's real card an account looks like, found by the bank's name:
//! "GoTyme Debit" is drawn as GoTyme's card. The drawings are in the UI
//! (`ui/assets/cards/`). An account can use a plain colour instead
//! (`plain_card`).

use crate::model::{AppData, DataError};
use crate::wallet::WalletKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardDesign {
    UnionBankDebit,
    /// The navy credit card.
    UnionBankCredit,
    MariBank,
    GoTyme,
    Bdo,
    Bpi,
    Metrobank,
    Rcbc,
    EastWest,
    PsBank,
    GCash,
    Maya,
    Tonik,
    Atome,
    SPayLater,
    HomeCredit,
    LandBank,
    Pnb,
    SecurityBank,
    ChinaBank,
    Uno,
    Cimb,
    BanKo,
    BillEase,
}

/// The design for an account with this name. Only debit cards, e-wallets,
/// credit cards and pay later accounts are cards.
pub fn card_design(name: &str, kind: WalletKind) -> Option<CardDesign> {
    use CardDesign::*;
    if !matches!(kind, WalletKind::Debit | WalletKind::Credit | WalletKind::PayLater) {
        return None;
    }
    let name = name.to_lowercase();
    let words: Vec<&str> = name.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    // Names people split or join: "Union Bank", "GoTyme", "Home Credit".
    let joined = words.concat();
    let has = |part: &str| joined.contains(part);
    // Short names could be inside another word, so they must stand alone.
    let word = |w: &str| words.contains(&w);
    let design = if has("unionbank") {
        if kind == WalletKind::Debit { UnionBankDebit } else { UnionBankCredit }
    } else if has("maribank") || has("seabank") {
        MariBank
    } else if has("gotyme") {
        GoTyme
    } else if word("banko") {
        BanKo
    } else if word("bdo") {
        Bdo
    } else if word("bpi") {
        Bpi
    } else if has("metrobank") {
        Metrobank
    } else if word("rcbc") {
        Rcbc
    } else if has("eastwest") {
        EastWest
    } else if has("psbank") {
        PsBank
    } else if has("gcash") {
        GCash
    } else if word("maya") || has("paymaya") {
        Maya
    } else if word("tonik") {
        Tonik
    } else if word("atome") {
        Atome
    } else if has("spaylater") || word("shopee") {
        SPayLater
    } else if has("homecredit") {
        HomeCredit
    } else if has("landbank") {
        LandBank
    } else if word("pnb") {
        Pnb
    } else if has("securitybank") {
        SecurityBank
    } else if has("chinabank") {
        ChinaBank
    } else if word("uno") {
        Uno
    } else if word("cimb") {
        Cimb
    } else if has("billease") {
        BillEase
    } else {
        return None;
    };
    Some(design)
}

impl AppData {
    /// Shows a card in its plain colour (`true`) or as the bank's real card.
    pub fn set_plain_card(&mut self, id: u64, plain: bool) -> Result<(), DataError> {
        let debit = self.debit_accounts.iter_mut().map(|a| (a.id, &mut a.plain_card));
        let cards = self.cards.iter_mut().map(|c| (c.id, &mut c.plain_card));
        let (_, slot) = debit.chain(cards).find(|(a, _)| *a == id).ok_or(DataError::NotFound)?;
        *slot = plain;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::debit::{AccountKind, DebitInput};
    use crate::wallet::wallet;
    use chrono::NaiveDate;

    #[test]
    fn finds_the_bank_in_a_name() {
        use CardDesign::*;
        for (name, kind, want) in [
            ("UnionBank Debit", WalletKind::Debit, UnionBankDebit),
            ("Union Bank payroll", WalletKind::Debit, UnionBankDebit),
            ("UnionBank Rewards", WalletKind::Credit, UnionBankCredit),
            ("Maribank Debit", WalletKind::Debit, MariBank),
            ("Go Tyme", WalletKind::Debit, GoTyme),
            ("BDO Deposit Account", WalletKind::Debit, Bdo),
            ("BPI", WalletKind::Credit, Bpi),
            ("BPI BanKo", WalletKind::Debit, BanKo),
            ("PayMaya", WalletKind::Debit, Maya),
            ("my gcash", WalletKind::Debit, GCash),
            ("Security Bank", WalletKind::Debit, SecurityBank),
            ("Atome", WalletKind::PayLater, Atome),
            ("SPayLater", WalletKind::PayLater, SPayLater),
            ("Shopee PayLater", WalletKind::PayLater, SPayLater),
        ] {
            assert_eq!(card_design(name, kind), Some(want), "{name}");
        }
    }

    #[test]
    fn other_names_and_kinds_have_no_design() {
        // "bank ko" isn't BanKo, "Mayang" isn't Maya, "Bruno" isn't UNO.
        for name in ["Payroll", "Bank ko", "Mayang store", "Bruno", "", "Bank"] {
            assert_eq!(card_design(name, WalletKind::Debit), None, "{name}");
        }
        for kind in [WalletKind::Savings, WalletKind::Deposit, WalletKind::Loan] {
            assert_eq!(card_design("UnionBank", kind), None);
        }
    }

    #[test]
    fn a_plain_colour_replaces_the_design() {
        let mut data = AppData::default();
        let today = NaiveDate::from_ymd_opt(2026, 12, 22).unwrap();
        let id = data
            .add_debit(DebitInput { name: "GoTyme".into(), paydays: vec![], kind: AccountKind::Bank }, 0, today)
            .unwrap();
        assert_eq!(wallet(&data)[0].design, Some(CardDesign::GoTyme));
        data.set_plain_card(id, true).unwrap();
        assert_eq!(wallet(&data)[0].design, None);
        data.set_plain_card(id, false).unwrap();
        assert_eq!(wallet(&data)[0].design, Some(CardDesign::GoTyme));
        assert_eq!(data.set_plain_card(999, true), Err(DataError::NotFound));
    }

    #[test]
    fn cards_saved_before_designs_use_the_banks() {
        let mut data = AppData::default();
        let today = NaiveDate::from_ymd_opt(2026, 12, 22).unwrap();
        data.add_debit(DebitInput { name: "BDO".into(), paydays: vec![], kind: AccountKind::Bank }, 0, today).unwrap();
        let mut json = serde_json::to_value(&data).unwrap();
        json["debit_accounts"][0].as_object_mut().unwrap().remove("plain_card").unwrap();
        let old: AppData = serde_json::from_value(json).unwrap();
        assert_eq!(wallet(&old)[0].design, Some(CardDesign::Bdo));
    }
}
