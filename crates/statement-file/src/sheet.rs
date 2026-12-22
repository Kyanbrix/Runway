//! Cells of an Excel workbook as text.

use std::io::Cursor;

use calamine::{Data, Reader, Xlsx};

use crate::OpenError;

const ZIP: &[u8] = b"PK\x03\x04";
/// The container of locked .xlsx files, and of every older .xls file.
const OLE: &[u8] = b"\xD0\xCF\x11\xE0";

pub fn read(bytes: &[u8], password: Option<&str>) -> Result<Vec<Vec<Vec<String>>>, OpenError> {
    if bytes.starts_with(ZIP) {
        return cells(bytes);
    }
    if !bytes.starts_with(OLE) {
        return Err(OpenError::WrongType);
    }
    // Stream names inside are UTF-16.
    let name: Vec<u8> = "EncryptedPackage".encode_utf16().flat_map(u16::to_le_bytes).collect();
    if !bytes.windows(name.len()).any(|w| w == name) {
        return Err(OpenError::OldExcel);
    }
    let password = password.ok_or(OpenError::NeedsPassword)?;
    // A wrong password can come back as garbage rather than an error.
    match office_crypto::decrypt_from_bytes(bytes.to_vec(), password) {
        Ok(open) if open.starts_with(ZIP) => cells(&open),
        _ => Err(OpenError::WrongPassword),
    }
}

fn cells(bytes: &[u8]) -> Result<Vec<Vec<Vec<String>>>, OpenError> {
    let mut book: Xlsx<_> = Xlsx::new(Cursor::new(bytes)).map_err(|_| OpenError::WrongType)?;
    let sheets = book.worksheets();
    Ok(sheets.iter().map(|(_, range)| range.rows().map(|row| row.iter().map(text).collect()).collect()).collect())
}

fn text(cell: &Data) -> String {
    match cell {
        Data::Empty | Data::Error(_) => String::new(),
        // Two decimals hide floating-point noise such as 245.49999999999997.
        Data::Float(v) if v.fract() != 0.0 => format!("{v:.2}"),
        Data::DateTime(t) if t.is_datetime() => {
            let (y, m, d, ..) = t.to_ymd_hms_milli();
            format!("{y:04}-{m:02}-{d:02}")
        }
        other => other.to_string(),
    }
}
