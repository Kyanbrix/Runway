//! Text of a PDF with where it sits on the page. Only what a statement's table
//! needs: positions and rough widths, not a full PDF renderer.

use std::collections::{BTreeMap, HashMap};

use finance_core::statement::TextRun;
use lopdf::content::Content;
use lopdf::{Dictionary, Document, Encoding, Error, LoadOptions, Object};

use crate::OpenError;

pub fn read(bytes: &[u8], password: Option<&str>) -> Result<Vec<Vec<TextRun>>, OpenError> {
    let options = password.map(LoadOptions::with_password).unwrap_or_default();
    let doc = Document::load_mem_with_options(bytes, options).map_err(|e| match e {
        Error::InvalidPassword if password.is_none() => OpenError::NeedsPassword,
        Error::InvalidPassword => OpenError::WrongPassword,
        _ => OpenError::Damaged,
    })?;
    let pages = doc.get_pages();
    if pages.is_empty() {
        // Without the password, a locked file loads with nothing in it.
        return Err(match (doc.is_encrypted(), password) {
            (true, None) => OpenError::NeedsPassword,
            (true, Some(_)) => OpenError::WrongPassword,
            _ => OpenError::Damaged,
        });
    }
    pages.values().map(|id| page_text(&doc, *id)).collect()
}

/// Affine transform `[a b c d e f]`, as in the PDF spec.
type Matrix = [f32; 6];
const IDENTITY: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// `m` applied first, then `n`.
fn mul(m: Matrix, n: Matrix) -> Matrix {
    [
        m[0] * n[0] + m[1] * n[2],
        m[0] * n[1] + m[1] * n[3],
        m[2] * n[0] + m[3] * n[2],
        m[2] * n[1] + m[3] * n[3],
        m[4] * n[0] + m[5] * n[2] + n[4],
        m[4] * n[1] + m[5] * n[3] + n[5],
    ]
}

struct Font<'a> {
    encoding: Option<Encoding<'a>>,
    /// Width by character code, in thousandths of the font size.
    widths: HashMap<u32, f32>,
    default_width: Option<f32>,
    two_byte: bool,
}

impl<'a> Font<'a> {
    fn new(doc: &'a Document, dict: &'a Dictionary) -> Font<'a> {
        let mut font =
            Font { encoding: dict.get_font_encoding(doc).ok(), widths: HashMap::new(), default_width: None, two_byte: false };
        let number = |o: &Object| resolve(doc, o).as_float().ok();
        if let Ok(Ok(list)) = dict.get(b"Widths").map(|w| resolve(doc, w).as_array()) {
            let first = dict.get(b"FirstChar").ok().and_then(number).unwrap_or(0.0) as u32;
            font.widths.extend(list.iter().enumerate().filter_map(|(i, w)| Some((first + i as u32, number(w)?))));
        }
        let inner = dict
            .get(b"DescendantFonts")
            .ok()
            .and_then(|d| resolve(doc, d).as_array().ok()?.first())
            .and_then(|d| resolve(doc, d).as_dict().ok());
        if let Some(inner) = inner {
            font.two_byte = true;
            font.default_width = Some(inner.get(b"DW").ok().and_then(number).unwrap_or(1000.0));
            if let Ok(Ok(w)) = inner.get(b"W").map(|w| resolve(doc, w).as_array()) {
                font.read_cid_widths(doc, w);
            }
        }
        font
    }

    /// `[first [w w w] first last w ...]`
    fn read_cid_widths(&mut self, doc: &Document, list: &[Object]) {
        let number = |o: &Object| resolve(doc, o).as_float().ok();
        let mut i = 0;
        while i + 1 < list.len() {
            let Some(first) = number(&list[i]) else { return };
            let first = first as u32;
            if let Ok(each) = resolve(doc, &list[i + 1]).as_array() {
                self.widths.extend(each.iter().enumerate().filter_map(|(k, w)| Some((first + k as u32, number(w)?))));
                i += 2;
            } else {
                let (Some(last), Some(w)) = (number(&list[i + 1]), list.get(i + 2).and_then(number)) else { return };
                self.widths.extend((first..=(last as u32).min(first.saturating_add(0xFFFF))).map(|c| (c, w)));
                i += 3;
            }
        }
    }

    fn text(&self, bytes: &[u8]) -> String {
        self.encoding
            .as_ref()
            .and_then(|e| Document::decode_text(e, bytes).ok())
            .unwrap_or_else(|| bytes.iter().map(|b| *b as char).collect())
    }

    /// `(total width in font-size units, characters, spaces)`
    fn measure(&self, bytes: &[u8]) -> (f32, usize, usize) {
        let codes: Vec<u32> = if self.two_byte {
            bytes.chunks(2).map(|c| c.iter().fold(0, |acc, b| acc << 8 | *b as u32)).collect()
        } else {
            bytes.iter().map(|b| *b as u32).collect()
        };
        let width = codes
            .iter()
            .map(|c| self.widths.get(c).copied().or(self.default_width).unwrap_or_else(|| helvetica_width(*c)))
            .sum::<f32>();
        let spaces = if self.two_byte { 0 } else { codes.iter().filter(|c| **c == 32).count() };
        (width / 1000.0, codes.len(), spaces)
    }
}

/// Close enough for the built-in fonts, which come without widths.
fn helvetica_width(code: u32) -> f32 {
    match char::from_u32(code).unwrap_or(' ') {
        ' ' | '.' | ',' | '/' | ':' | ';' | '!' | 'I' | 'f' | 't' | '\\' | '[' | ']' => 278.0,
        'i' | 'j' | 'l' | '\'' | '|' => 222.0,
        '-' | '(' | ')' | 'r' | '`' => 333.0,
        'c' | 'k' | 's' | 'v' | 'x' | 'y' | 'z' | 'J' => 500.0,
        'A' | 'B' | 'E' | 'K' | 'P' | 'S' | 'V' | 'X' | 'Y' | '&' => 667.0,
        'C' | 'D' | 'H' | 'N' | 'R' | 'U' | 'w' => 722.0,
        'G' | 'O' | 'Q' => 778.0,
        'M' | 'm' => 833.0,
        'W' => 944.0,
        'F' | 'T' | 'Z' => 611.0,
        _ => 556.0,
    }
}

fn resolve<'a>(doc: &'a Document, object: &'a Object) -> &'a Object {
    doc.dereference(object).map(|(_, o)| o).unwrap_or(object)
}

#[derive(Clone, Copy)]
struct TextState<'f> {
    ctm: Matrix,
    font: Option<&'f Font<'f>>,
    size: f32,
    leading: f32,
    char_space: f32,
    word_space: f32,
    /// Horizontal scaling, 1 = normal.
    stretch: f32,
}

fn page_text(doc: &Document, id: lopdf::ObjectId) -> Result<Vec<TextRun>, OpenError> {
    let content = Content::decode(&doc.get_page_content(id)).map_err(|_| OpenError::Damaged)?;
    let fonts: BTreeMap<Vec<u8>, Font> = doc
        .get_page_fonts(id)
        .map_err(|_| OpenError::Damaged)?
        .into_iter()
        .map(|(name, dict)| (name, Font::new(doc, dict)))
        .collect();

    let mut runs = Vec::new();
    let mut state = TextState {
        ctm: IDENTITY,
        font: None,
        size: 0.0,
        leading: 0.0,
        char_space: 0.0,
        word_space: 0.0,
        stretch: 1.0,
    };
    let mut saved = Vec::new();
    // Where the next text goes, and where its line starts.
    let (mut at, mut line) = (IDENTITY, IDENTITY);
    for op in &content.operations {
        let n = |i: usize| op.operands.get(i).and_then(|o| o.as_float().ok()).unwrap_or(0.0);
        let matrix = || [n(0), n(1), n(2), n(3), n(4), n(5)];
        let mut next_line = |at: &mut Matrix, x: f32, y: f32| {
            line = mul([1.0, 0.0, 0.0, 1.0, x, y], line);
            *at = line;
        };
        match op.operator.as_str() {
            "q" => saved.push(state),
            "Q" => state = saved.pop().unwrap_or(state),
            "cm" => state.ctm = mul(matrix(), state.ctm),
            "BT" => (at, line) = (IDENTITY, IDENTITY),
            "Tf" => {
                state.font = op.operands.first().and_then(|o| o.as_name().ok()).and_then(|name| fonts.get(name));
                state.size = n(1);
            }
            "TL" => state.leading = n(0),
            "Tc" => state.char_space = n(0),
            "Tw" => state.word_space = n(0),
            "Tz" => state.stretch = n(0) / 100.0,
            "Tm" => (at, line) = (matrix(), matrix()),
            "Td" => next_line(&mut at, n(0), n(1)),
            "TD" => {
                state.leading = -n(1);
                next_line(&mut at, n(0), n(1));
            }
            "T*" => next_line(&mut at, 0.0, -state.leading),
            "Tj" => show(&mut runs, &state, &mut at, &op.operands),
            "TJ" => {
                if let Some(Ok(parts)) = op.operands.first().map(|o| o.as_array()) {
                    show(&mut runs, &state, &mut at, parts);
                }
            }
            "'" => {
                next_line(&mut at, 0.0, -state.leading);
                show(&mut runs, &state, &mut at, &op.operands);
            }
            "\"" => {
                (state.word_space, state.char_space) = (n(0), n(1));
                next_line(&mut at, 0.0, -state.leading);
                show(&mut runs, &state, &mut at, op.operands.get(2..).unwrap_or_default());
            }
            _ => {}
        }
    }
    Ok(runs)
}

/// Adds the strings in `parts` (numbers between them are spacing) and moves on.
fn show(runs: &mut Vec<TextRun>, state: &TextState, at: &mut Matrix, parts: &[Object]) {
    let Some(font) = state.font else { return };
    let mut run: Option<TextRun> = None;
    for part in parts {
        if let Ok(shift) = part.as_float() {
            *at = mul([1.0, 0.0, 0.0, 1.0, -shift / 1000.0 * state.size * state.stretch, 0.0], *at);
            // A gap this wide is a space, or the next column.
            if shift < -200.0 {
                runs.extend(run.take());
            }
            continue;
        }
        let Ok(bytes) = part.as_str() else { continue };
        let (em, chars, spaces) = font.measure(bytes);
        let width = (em * state.size + chars as f32 * state.char_space + spaces as f32 * state.word_space) * state.stretch;
        let start = mul(*at, state.ctm);
        *at = mul([1.0, 0.0, 0.0, 1.0, width, 0.0], *at);
        let end = mul(*at, state.ctm);
        let text = font.text(bytes);
        match &mut run {
            Some(r) => {
                r.text.push_str(&text);
                r.x1 = end[4];
            }
            None => {
                let size = state.size * (start[2].powi(2) + start[3].powi(2)).sqrt();
                run = Some(TextRun { x0: start[4], x1: end[4], y: start[5], size, text });
            }
        }
    }
    runs.extend(run);
}
