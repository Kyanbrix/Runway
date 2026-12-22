//! Pull the page down from its top to refresh, on touch screens.

use dioxus::prelude::*;
use dioxus::web::WebEventExt;
use wasm_bindgen::JsCast;

use crate::components::icons::{Icon, Svg};
use crate::store::use_store;

/// How far the finger has to travel, in pixels: a firm pull, so ordinary
/// scrolling back to the top doesn't set it off.
const PULL: f64 = 150.0;
/// The badge follows the finger at this rate.
const FOLLOW: f64 = 0.5;

#[derive(Clone, Copy, PartialEq)]
pub struct Pull {
    /// Where the finger went down, while this touch could be a pull.
    start: Signal<Option<(f64, f64)>>,
    distance: Signal<f64>,
}

pub fn use_pull() -> Pull {
    Pull { start: use_signal(|| None), distance: use_signal(|| 0.0) }
}

/// Nothing above to scroll to, neither the page nor a list inside it, and no
/// dialog open.
fn at_top(e: &web_sys::TouchEvent) -> bool {
    let Some(window) = web_sys::window() else { return false };
    let dialog = window.document().and_then(|d| d.query_selector(".dialog").ok().flatten());
    if dialog.is_some() || window.scroll_y().unwrap_or(0.0) > 0.0 {
        return false;
    }
    let mut el = e.target().and_then(|t| t.dyn_into::<web_sys::Element>().ok());
    while let Some(e) = el {
        if e.scroll_top() > 0 {
            return false;
        }
        el = e.parent_element();
    }
    true
}

fn finger(e: &web_sys::TouchEvent) -> Option<(f64, f64)> {
    let touches = e.touches();
    let t = touches.item(0).filter(|_| touches.length() == 1)?;
    Some((t.client_x() as f64, t.client_y() as f64))
}

impl Pull {
    pub fn down(mut self, e: &TouchEvent) {
        let e = e.as_web_event();
        self.start.set(finger(&e).filter(|_| at_top(&e)));
    }

    pub fn moved(mut self, e: &TouchEvent) {
        let Some((x0, y0)) = *self.start.peek() else { return };
        let Some((x, y)) = finger(&e.as_web_event()) else { return self.cancel() };
        let (across, down) = ((x - x0).abs(), y - y0);
        // Sideways or upwards: a swipe or a scroll, not a pull.
        if *self.distance.peek() == 0.0 && (across > 8.0 || down < -4.0) && across >= down {
            return self.cancel();
        }
        self.distance.set(if down > 8.0 { down } else { 0.0 });
    }

    /// The finger lifted: whether it pulled far enough.
    pub fn up(mut self) -> bool {
        let far = self.start.peek().is_some() && *self.distance.peek() >= PULL;
        self.cancel();
        far
    }

    pub fn cancel(&mut self) {
        self.start.set(None);
        if *self.distance.peek() != 0.0 {
            self.distance.set(0.0);
        }
    }
}

/// The round badge that comes down with the finger and spins while refreshing.
#[component]
pub fn PullBadge(pull: Pull) -> Element {
    let refreshing = (use_store().refreshing)();
    let distance = (pull.distance)();
    let ready = distance >= PULL;
    let shown = if refreshing { 64.0 } else { (distance * FOLLOW).min(96.0) };
    let class = match (refreshing, ready, distance > 0.0) {
        (true, ..) => "pull-badge busy",
        (_, true, _) => "pull-badge ready held",
        (_, _, true) => "pull-badge held",
        _ => "pull-badge",
    };
    let turn = distance.min(PULL) / PULL * 270.0;
    rsx! {
        div { class, style: "transform: translate(-50%, {shown}px)", "aria-hidden": "true",
            if refreshing {
                span { class: "spinner" }
            } else {
                span { class: "pull-icon", style: "transform: rotate({turn}deg)", Svg { icon: Icon::Refresh, size: 20 } }
            }
        }
        span { class: "sr-only", role: "status", if refreshing { "Refreshing" } }
    }
}
