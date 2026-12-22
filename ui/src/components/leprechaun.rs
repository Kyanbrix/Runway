//! A 3D leprechaun on the Overview, for luck at work. She sits on the edge of
//! the card below with her legs crossed, sways to a tune now and then, and does
//! a trick with a wish when she's tapped: a cheer with clovers, a tip of the
//! hat, or a coin toss while her pot spills over.
//!
//! Her moves are sprite sheets rendered from the model in `ui/art`.

use std::sync::atomic::{AtomicBool, Ordering};

use chrono::{Datelike, NaiveDate};
use dioxus::prelude::*;
use gloo_timers::future::TimeoutFuture;

const WISHES: [&str; 8] = [
    "Good luck with your career today!",
    "A raise is out looking for you.",
    "Your hard work is about to pay off.",
    "Big chances are coming your way.",
    "The right people are noticing you.",
    "Promotion? It'd suit you.",
    "Go get it. I've got your luck covered.",
    "Today's a good day to shine at work.",
];

/// How long she rests between songs.
const REST_MS: u32 = 14_000;
/// How long a wish stays up (the CSS animation takes as long).
const WISH_MS: u32 = 4_200;

/// She says her wish without being tapped once each time the app is opened.
static GREETED: AtomicBool = AtomicBool::new(false);

// WebP pictures under another extension: `dx` saves every .webp again without
// loss, five times the size, and copies files it doesn't know as they are.
const IDLE: Asset = asset!("/assets/leprechaun/idle.sheet");
const SWAY: Asset = asset!("/assets/leprechaun/sway.sheet");
const CHEER: Asset = asset!("/assets/leprechaun/cheer.sheet");
const HAT: Asset = asset!("/assets/leprechaun/hat.sheet");
const TOSS: Asset = asset!("/assets/leprechaun/toss.sheet");
const CLOVER: Asset = asset!("/assets/leprechaun/clover.webp");
const COIN: Asset = asset!("/assets/leprechaun/coin.webp");

/// Where each clover and coin flies: across and up, then how far the clover
/// turns or how long the coin waits.
const CLOVERS: [(i32, i32, i32); 7] =
    [(-44, -14, -200), (-34, -34, 160), (-12, -44, -120), (16, -42, 220), (36, -32, -180), (48, -12, 140), (3, -28, 90)];
const COINS: [(i32, i32, i32); 6] = [(-16, -26, 0), (-8, -38, 80), (2, -44, 160), (10, -36, 240), (16, -24, 320), (-3, -30, 400)];

#[derive(Clone, Copy, PartialEq)]
enum Move {
    Rest,
    Sway,
    Cheer,
    HatTip,
    CoinToss,
}

impl Move {
    /// The CSS class with its timing, and its sheet.
    fn sheet(self) -> (&'static str, Asset) {
        match self {
            Move::Rest => ("idle", IDLE),
            Move::Sway => ("sway", SWAY),
            Move::Cheer => ("cheer", CHEER),
            Move::HatTip => ("hat", HAT),
            Move::CoinToss => ("toss", TOSS),
        }
    }
}

#[component]
pub fn Leprechaun(today: NaiveDate) -> Element {
    // Counts her moves; a new number redraws her, so any move can start over.
    let mut plays = use_signal(|| 0u32);
    let mut doing = use_signal(|| Move::Rest);
    let mut says = use_signal(|| None::<&'static str>);
    // A different wish to start with every day.
    let mut wish = use_signal(|| today.ordinal() as usize);
    let mut taps = use_signal(|| 0usize);

    // Clears the wish when it has been up long enough, unless a newer one is.
    let wish_ends = move || {
        let now = *plays.peek();
        spawn(async move {
            TimeoutFuture::new(WISH_MS).await;
            if *plays.peek() == now {
                says.set(None);
            }
        });
    };

    use_future(move || async move {
        TimeoutFuture::new(900).await;
        if *taps.peek() == 0 {
            if !GREETED.swap(true, Ordering::Relaxed) {
                says.set(Some(WISHES[*wish.peek() % WISHES.len()]));
                wish += 1;
            }
            doing.set(Move::Sway);
            plays += 1;
            wish_ends();
        }
        loop {
            let before = *taps.peek();
            TimeoutFuture::new(REST_MS).await;
            // Not in the middle of a trick.
            if *taps.peek() == before {
                says.set(None);
                doing.set(Move::Sway);
                plays += 1;
            }
        }
    });

    let tap = move |_| {
        doing.set([Move::Cheer, Move::HatTip, Move::CoinToss][taps() % 3]);
        says.set(Some(WISHES[wish() % WISHES.len()]));
        wish += 1;
        taps += 1;
        plays += 1;
        wish_ends();
    };

    rsx! {
        div { class: "lep",
            span { class: "sr-only", role: "status", {says().unwrap_or_default()} }
            // A list of one, so a new number replaces what's in it.
            for n in [plays()] {
                if let Some(text) = says() {
                    span { key: "{n}", class: "lep-says", "aria-hidden": "true", "{text}" }
                }
            }
            button { class: "lep-btn", "aria-label": "Leprechaun. Tap for good luck.", onclick: tap,
                for n in [plays()] {
                    span { key: "{n}", class: "lep-act", "aria-hidden": "true",
                        // Behind her: clovers fly up when she cheers, coins from the pot when she tosses one.
                        if doing() == Move::Cheer {
                            for (i, (x, y, turn)) in CLOVERS.into_iter().enumerate() {
                                img { key: "{i}", class: "lep-clover", src: CLOVER, alt: "", style: "--x: {x}px; --y: {y}px; --turn: {turn}deg" }
                            }
                        }
                        if doing() == Move::CoinToss {
                            for (i, (x, y, wait)) in COINS.into_iter().enumerate() {
                                img { key: "{i}", class: "lep-coin", src: COIN, alt: "", style: "--x: {x}px; --y: {y}px; --wait: {wait}ms" }
                            }
                        }
                        span {
                            class: "lep-move {doing().sheet().0}",
                            style: "background-image: url({doing().sheet().1})",
                            onanimationend: move |_| doing.set(Move::Rest),
                        }
                    }
                }
            }
            // Drawn a pixel wide, so a sheet is ready before its first use.
            for sheet in [SWAY, CHEER, HAT, TOSS] {
                span { key: "{sheet}", class: "lep-ready", "aria-hidden": "true", style: "background-image: url({sheet})" }
            }
        }
    }
}
