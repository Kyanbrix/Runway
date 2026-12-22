//! The banks' real cards, redrawn (`ui/assets/cards/`, 300x189): the bank's
//! colours, logo, chip and network mark, without a number or name. The figures
//! go on top, in the lower left.

use dioxus::prelude::*;
use finance_core::CardDesign;

/// A card's drawing and the class for text on it: `dark` where white can't be
/// read.
pub fn card_art(design: CardDesign) -> (Asset, &'static str) {
    match design {
        CardDesign::UnionBankDebit => (asset!("/assets/cards/unionbank-debit.svg"), "dark"),
        CardDesign::UnionBankCredit => (asset!("/assets/cards/unionbank-rewards.svg"), ""),
        CardDesign::MariBank => (asset!("/assets/cards/maribank.svg"), "dark"),
        CardDesign::GoTyme => (asset!("/assets/cards/gotyme.svg"), "dark"),
        CardDesign::Bdo => (asset!("/assets/cards/bdo.svg"), ""),
        CardDesign::Bpi => (asset!("/assets/cards/bpi.svg"), ""),
        CardDesign::Metrobank => (asset!("/assets/cards/metrobank.svg"), "dark"),
        CardDesign::Rcbc => (asset!("/assets/cards/rcbc.svg"), ""),
        CardDesign::EastWest => (asset!("/assets/cards/eastwest.svg"), "dark"),
        CardDesign::PsBank => (asset!("/assets/cards/psbank.svg"), "dark"),
        CardDesign::GCash => (asset!("/assets/cards/gcash.svg"), ""),
        CardDesign::Maya => (asset!("/assets/cards/maya.svg"), ""),
        CardDesign::Tonik => (asset!("/assets/cards/tonik.svg"), ""),
        CardDesign::Atome => (asset!("/assets/cards/atome.svg"), ""),
        CardDesign::SPayLater => (asset!("/assets/cards/spaylater.svg"), ""),
        CardDesign::HomeCredit => (asset!("/assets/cards/home-credit.svg"), ""),
        CardDesign::LandBank => (asset!("/assets/cards/landbank.svg"), ""),
        CardDesign::Pnb => (asset!("/assets/cards/pnb.svg"), ""),
        CardDesign::SecurityBank => (asset!("/assets/cards/security-bank.svg"), ""),
        CardDesign::ChinaBank => (asset!("/assets/cards/chinabank.svg"), ""),
        CardDesign::Uno => (asset!("/assets/cards/uno.svg"), ""),
        CardDesign::Cimb => (asset!("/assets/cards/cimb.svg"), ""),
        CardDesign::BanKo => (asset!("/assets/cards/banko.svg"), ""),
        CardDesign::BillEase => (asset!("/assets/cards/billease.svg"), ""),
    }
}
