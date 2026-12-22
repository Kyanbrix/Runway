//! A ceramic piggy bank that reacts when it's touched: a coin drops in, then it
//! hops, then it wiggles and oinks. When its balance goes up, the money that
//! arrived drops in by itself.

use dioxus::prelude::*;
use finance_core::PESO;

#[derive(Clone, Copy, PartialEq)]
enum Trick {
    Coin,
    Hop,
    Wiggle,
}

#[component]
pub fn PiggyBank(
    /// The account's colour slot (`pig-N`).
    color: u8,
    balance: i64,
    /// How big it stands, up to 1.0: fuller piggy banks are bigger.
    #[props(default = 1.0)]
    size: f64,
    #[props(default)] selected: Option<bool>,
    on_tap: EventHandler<()>,
    /// The name and amount under it.
    children: Element,
) -> Element {
    // How many tricks it has done; a new number redraws it, so the same trick
    // can start over in the middle.
    let mut plays = use_signal(|| 0u32);
    let mut taps = use_signal(|| 0usize);
    let mut trick = use_signal(|| None::<Trick>);
    let mut says = use_signal(|| None::<String>);
    let mut seen = use_signal(|| balance);
    use_effect(use_reactive((&balance,), move |(balance,)| {
        let before = *seen.peek();
        if balance == before {
            return;
        }
        seen.set(balance);
        if balance > before {
            trick.set(Some(Trick::Coin));
            says.set(Some(format!("+{}", PESO.format(balance - before))));
            plays += 1;
        }
    }));
    let tap = move |_| {
        let next = [Trick::Coin, Trick::Hop, Trick::Wiggle][taps() % 3];
        taps += 1;
        trick.set(Some(next));
        says.set((next == Trick::Wiggle).then(|| "Oink!".to_string()));
        plays += 1;
        on_tap.call(());
    };
    let play = match trick() {
        None => "",
        Some(Trick::Coin) => "coin-in",
        Some(Trick::Hop) => "hop",
        Some(Trick::Wiggle) => "wiggle",
    };
    rsx! {
        button {
            class: if selected == Some(true) { "pig-spot on" } else { "pig-spot" },
            "aria-pressed": selected.map(|s| s.to_string()),
            onclick: tap,
            span { class: "pig-stand pig-{color}", style: "--size: {size:.3}",
                // A list of one, so a new number replaces the drawing.
                for n in [plays()] {
                    span { key: "{n}", class: "pig {play}", "aria-hidden": "true",
                        if let Some(text) = says() {
                            span { class: "pig-says", "{text}" }
                        }
                        PigDrawing {}
                    }
                }
            }
            {children}
        }
    }
}

#[component]
fn PigDrawing() -> Element {
    rsx! {
        svg { view_box: "0 0 200 164",
            ellipse { class: "pig-shadow", cx: "100", cy: "157", rx: "64", ry: "6" }
            // Behind the body, so it disappears into the slot.
            g { class: "pig-coin",
                circle { cx: "88", cy: "24", r: "14" }
                circle { class: "pig-coin-rim", cx: "88", cy: "24", r: "10.5" }
                text { x: "88", y: "29.5", text_anchor: "middle", "₱" }
            }
            g { class: "pig-body",
                path { class: "pig-tail", d: "M32 86C19 84 13 73 21 68C29 64 33 75 24 78C18 80 12 77 10 72" }
                rect { class: "pig-far", x: "70", y: "122", width: "22", height: "32", rx: "10" }
                rect { class: "pig-far", x: "126", y: "122", width: "22", height: "32", rx: "10" }
                rect { class: "pig-skin", x: "46", y: "124", width: "24", height: "33", rx: "11" }
                rect { class: "pig-skin", x: "104", y: "124", width: "24", height: "33", rx: "11" }
                ellipse { class: "pig-skin", cx: "100", cy: "92", rx: "74", ry: "56" }
                // Shade under the belly, then the glaze.
                path { class: "pig-shade", d: "M29 108C42 134 70 146 104 145C140 144 164 126 172 104C174 128 146 148 102 148C62 148 34 132 29 108Z" }
                path { class: "pig-glaze", d: "M40 74C46 58 58 50 68 47" }
                circle { class: "pig-glaze-dot", cx: "36.5", cy: "85", r: "3.2" }
                rect { class: "pig-slot", x: "70", y: "40", width: "36", height: "6.5", rx: "3.25" }
                g { class: "pig-ear left", path { class: "pig-skin", d: "M106 62C100 46 101 34 107 32C116 31 126 41 129 53Z" } path { class: "pig-inner", d: "M110 56C107 47 107 41 110 40C115 40 120 46 122 52Z" } }
                g { class: "pig-ear right", path { class: "pig-skin", d: "M146 54C150 41 160 33 167 37C172 41 170 54 163 66Z" } path { class: "pig-inner", d: "M151 55C154 48 160 42 164 44C166 47 164 55 160 60Z" } }
                g { class: "pig-eyes",
                    g { class: "pig-open",
                        circle { cx: "118", cy: "84", r: "5.6" }
                        circle { cx: "155", cy: "84", r: "5.6" }
                        circle { class: "pig-glint", cx: "120", cy: "82", r: "1.9" }
                        circle { class: "pig-glint", cx: "157", cy: "82", r: "1.9" }
                    }
                }
                g { class: "pig-happy",
                    path { d: "M111 86Q118 77 125 86" }
                    path { d: "M148 86Q155 77 162 86" }
                }
                ellipse { class: "pig-blush", cx: "110", cy: "98", rx: "7", ry: "4.5" }
                ellipse { class: "pig-blush", cx: "163", cy: "98", rx: "6", ry: "4.5" }
                g { class: "pig-snout",
                    ellipse { class: "pig-inner", cx: "137", cy: "99", rx: "17", ry: "12.5" }
                    ellipse { class: "pig-nostril", cx: "131", cy: "99", rx: "2.8", ry: "4" }
                    ellipse { class: "pig-nostril", cx: "143", cy: "99", rx: "2.8", ry: "4" }
                }
                path { class: "pig-smile", d: "M129 116Q137 123 145 116" }
            }
        }
    }
}
