//! Screenshots made ready to send: small enough to upload quickly, large
//! enough that the AI reads the text without them being shrunk again.

use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{Blob, CanvasRenderingContext2d, HtmlCanvasElement, ImageBitmap};

/// The largest size read without shrinking.
const MAX_WIDTH: f64 = 1080.0;
const MAX_HEIGHT: f64 = 2048.0;
/// Taller than any phone screen: a scrolling screenshot, cut into parts.
const LONG: f64 = 2.5;
const PART_WIDTH: f64 = 900.0;
/// Repeated between parts so no row is cut in both.
const OVERLAP: f64 = 320.0;
const MAX_PARTS: usize = 12;

/// The picture as JPEG data URLs, top to bottom: one, or more for a long one.
pub async fn prepare(bytes: &[u8]) -> Option<Vec<String>> {
    let parts = js_sys::Array::of1(&js_sys::Uint8Array::from(bytes));
    let blob = Blob::new_with_u8_array_sequence(&parts).ok()?;
    let promise = web_sys::window()?.create_image_bitmap_with_blob(&blob).ok()?;
    let image: ImageBitmap = JsFuture::from(promise).await.ok()?.dyn_into().ok()?;
    let (w, h) = (image.width() as f64, image.height() as f64);
    if w < 1.0 || h < 1.0 {
        return None;
    }
    let mut urls = Vec::new();
    if h / w <= LONG {
        let scale = (MAX_WIDTH / w).min(MAX_HEIGHT / h).min(1.0);
        urls.push(draw(&image, 0.0, h, scale)?);
    } else {
        let scale = (PART_WIDTH / w).min(1.0);
        let (part, step) = (MAX_HEIGHT / scale, (MAX_HEIGHT - OVERLAP) / scale);
        let mut top = 0.0;
        loop {
            urls.push(draw(&image, top, part.min(h - top), scale)?);
            if top + part >= h {
                break;
            }
            if urls.len() == MAX_PARTS {
                return None;
            }
            top += step;
        }
    }
    image.close();
    Some(urls)
}

/// The strip of `image` from `top`, `height` tall, as a JPEG.
fn draw(image: &ImageBitmap, top: f64, height: f64, scale: f64) -> Option<String> {
    let width = image.width() as f64;
    let canvas: HtmlCanvasElement = web_sys::window()?.document()?.create_element("canvas").ok()?.dyn_into().ok()?;
    let (w, h) = ((width * scale).round().max(1.0), (height * scale).round().max(1.0));
    canvas.set_width(w as u32);
    canvas.set_height(h as u32);
    let context: CanvasRenderingContext2d = canvas.get_context("2d").ok()??.dyn_into().ok()?;
    context
        .draw_image_with_image_bitmap_and_sw_and_sh_and_dx_and_dy_and_dw_and_dh(image, 0.0, top, width, height, 0.0, 0.0, w, h)
        .ok()?;
    let url = canvas.to_data_url_with_type_and_encoder_options("image/jpeg", &JsValue::from_f64(0.85)).ok()?;
    url.starts_with("data:image/jpeg").then_some(url)
}
