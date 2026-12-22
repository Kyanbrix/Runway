//! Opens a statement file the user picked: unlocks it with their password,
//! pulls the text out and hands it to `finance_core::statement`. Everything
//! happens in memory; neither the file nor the password is kept or logged.

mod pdf;
mod sheet;

use finance_core::Statement;
use finance_core::statement::{from_pages, from_sheets};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenError {
    NeedsPassword,
    WrongPassword,
    /// Not a PDF or .xlsx.
    WrongType,
    /// The older .xls format.
    OldExcel,
    Damaged,
    /// A PDF of pictures (a scan or photo).
    NoText,
    /// Readable, but without a table of transactions Runway understands.
    NoTransactions,
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            OpenError::NeedsPassword => "This file is locked. Enter its password.",
            OpenError::WrongPassword => "That password didn't open the file. Check it and try again.",
            OpenError::WrongType => "Choose a PDF or an Excel (.xlsx) file.",
            OpenError::OldExcel => "This is an older Excel file (.xls). Open it in Excel, save it as .xlsx, and choose that one.",
            OpenError::Damaged => "This file couldn't be read. Try downloading it again.",
            OpenError::NoText => "This PDF is a scan or picture, so there's no text to read. Download the statement from your bank instead.",
            OpenError::NoTransactions => "No list of transactions was found in this file, or it's laid out in a way Runway can't read yet.",
        })
    }
}

/// Reads a statement. Without a password, a locked file gives
/// `NeedsPassword`; a password for a file that isn't locked is ignored.
pub fn open(bytes: &[u8], password: Option<&str>) -> Result<Statement, OpenError> {
    // Some PDFs have a few stray bytes before the header.
    if bytes[..bytes.len().min(1024)].windows(5).any(|w| w == b"%PDF-") {
        let pages = pdf::read(bytes, password)?;
        if pages.iter().all(|p| p.iter().all(|r| r.text.trim().is_empty())) {
            return Err(OpenError::NoText);
        }
        return from_pages(&pages).ok_or(OpenError::NoTransactions);
    }
    from_sheets(&sheet::read(bytes, password)?).ok_or(OpenError::NoTransactions)
}
