//! Exchange rates for the Currency page: fetching them straight from the two
//! rate sources (both allow it, and the CSP lists them), the cache kept in
//! `localStorage`, and the flag images.

use dioxus::prelude::*;
use finance_core::fx::{FxCache, currency, load_cache};
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;

/// Where the cache lives. Per device, never synced.
const CACHE_KEY: &str = "runway-fx";

/// GETs `url` and returns the body.
pub async fn fetch_text(url: &str) -> Result<String, String> {
    let window = web_sys::window().ok_or("No window")?;
    let response = JsFuture::from(window.fetch_with_str(url)).await.map_err(|e| format!("{e:?}"))?;
    let response: web_sys::Response = response.dyn_into().map_err(|_| "Not a response".to_string())?;
    if !response.ok() {
        return Err(format!("HTTP {}", response.status()));
    }
    let text = JsFuture::from(response.text().map_err(|e| format!("{e:?}"))?).await.map_err(|e| format!("{e:?}"))?;
    text.as_string().ok_or_else(|| "Empty response".to_string())
}

fn storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

pub fn read_cache() -> FxCache {
    let saved = storage().and_then(|s| s.get_item(CACHE_KEY).ok().flatten());
    load_cache(saved.as_deref())
}

pub fn write_cache(cache: &FxCache) {
    if let (Some(s), Ok(json)) = (storage(), serde_json::to_string(cache)) {
        let _ = s.set_item(CACHE_KEY, &json);
    }
}

/// The flag image for a currency, if Runway has one.
pub fn flag_src(code: &str) -> Option<Asset> {
    let asset = match currency(code)?.flag? {
        "ae" => asset!("/assets/flags/ae.svg"),
        "au" => asset!("/assets/flags/au.svg"),
        "bh" => asset!("/assets/flags/bh.svg"),
        "bn" => asset!("/assets/flags/bn.svg"),
        "br" => asset!("/assets/flags/br.svg"),
        "ca" => asset!("/assets/flags/ca.svg"),
        "ch" => asset!("/assets/flags/ch.svg"),
        "cn" => asset!("/assets/flags/cn.svg"),
        "cz" => asset!("/assets/flags/cz.svg"),
        "dk" => asset!("/assets/flags/dk.svg"),
        "eu" => asset!("/assets/flags/eu.svg"),
        "gb" => asset!("/assets/flags/gb.svg"),
        "hk" => asset!("/assets/flags/hk.svg"),
        "hu" => asset!("/assets/flags/hu.svg"),
        "id" => asset!("/assets/flags/id.svg"),
        "il" => asset!("/assets/flags/il.svg"),
        "in" => asset!("/assets/flags/in.svg"),
        "is" => asset!("/assets/flags/is.svg"),
        "jp" => asset!("/assets/flags/jp.svg"),
        "kr" => asset!("/assets/flags/kr.svg"),
        "kw" => asset!("/assets/flags/kw.svg"),
        "mo" => asset!("/assets/flags/mo.svg"),
        "mx" => asset!("/assets/flags/mx.svg"),
        "my" => asset!("/assets/flags/my.svg"),
        "no" => asset!("/assets/flags/no.svg"),
        "nz" => asset!("/assets/flags/nz.svg"),
        "om" => asset!("/assets/flags/om.svg"),
        "ph" => asset!("/assets/flags/ph.svg"),
        "pl" => asset!("/assets/flags/pl.svg"),
        "qa" => asset!("/assets/flags/qa.svg"),
        "ro" => asset!("/assets/flags/ro.svg"),
        "sa" => asset!("/assets/flags/sa.svg"),
        "se" => asset!("/assets/flags/se.svg"),
        "sg" => asset!("/assets/flags/sg.svg"),
        "th" => asset!("/assets/flags/th.svg"),
        "tr" => asset!("/assets/flags/tr.svg"),
        "tw" => asset!("/assets/flags/tw.svg"),
        "us" => asset!("/assets/flags/us.svg"),
        "vn" => asset!("/assets/flags/vn.svg"),
        "za" => asset!("/assets/flags/za.svg"),
        _ => return None,
    };
    Some(asset)
}
