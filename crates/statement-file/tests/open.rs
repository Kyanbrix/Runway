//! Made-up statements only: never add a real one here.

use finance_core::BalanceCheck;
use lopdf::content::{Content, Operation};
use lopdf::encryption::{EncryptionState, EncryptionVersion, Permissions};
use lopdf::{Document, Object, Stream, dictionary};
use statement_file::{OpenError, open};

const HEADER: [(f32, &str); 6] =
    [(34.0, "Date"), (134.0, "Ref. No."), (189.0, "Description"), (349.0, "Debit"), (399.0, "Credit"), (525.5, "Balance")];

/// A statement laid out like UnionBank's, locked when given a password.
fn pdf(lines: &[[(f32, &str); 6]], password: Option<&str>) -> Vec<u8> {
    let mut doc = Document::with_version("1.4");
    let pages = doc.new_object_id();
    let font = doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica", "Encoding" => "WinAnsiEncoding",
    });
    let mut ops = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        for (x, text) in line {
            ops.extend([
                Operation::new("BT", vec![]),
                Operation::new("Tf", vec!["F1".into(), 9.into()]),
                Operation::new("Td", vec![(*x).into(), (700.0 - i as f32 * 30.0).into()]),
                Operation::new("Tj", vec![Object::string_literal(*text)]),
                Operation::new("ET", vec![]),
            ]);
        }
    }
    let content = doc.add_object(Stream::new(dictionary! {}, Content { operations: ops }.encode().unwrap()));
    let page = doc.add_object(dictionary! {
        "Type" => "Page", "Parent" => pages, "Contents" => content,
        "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } },
        "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()],
    });
    doc.objects.insert(pages, dictionary! { "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1 }.into());
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
    doc.trailer.set("Root", catalog);
    doc.trailer.set("ID", vec![Object::string_literal("0123456789abcdef"), Object::string_literal("0123456789abcdef")]);
    if let Some(password) = password {
        let state = EncryptionState::try_from(EncryptionVersion::V2 {
            document: &doc,
            owner_password: "owner",
            user_password: password,
            key_length: 128,
            permissions: Permissions::all(),
        })
        .unwrap();
        doc.encrypt(&state).unwrap();
    }
    let mut out = Vec::new();
    doc.save_to(&mut out).unwrap();
    out
}

fn statement() -> Vec<[(f32, &'static str); 6]> {
    let row = |date, reference, text, debit, credit, balance| {
        [(34.0, date), (134.0, reference), (189.0, text), (349.0, debit), (399.0, credit), (497.0, balance)]
    };
    vec![
        HEADER,
        row("11/30/26", "UB2", "INREM VIA PCHC", "", "PHP 14,687.50", "PHP 24,442.00"),
        row("11/29/26", "UB1", "GRAB FOOD", "PHP 245.50", "", "PHP 9,754.50"),
    ]
}

#[test]
fn locked_pdf() {
    let file = pdf(&statement(), Some("test-only"));
    assert_eq!(open(&file, None), Err(OpenError::NeedsPassword));
    assert_eq!(open(&file, Some("nope")), Err(OpenError::WrongPassword));
    assert_eq!(open(&file, Some("")), Err(OpenError::WrongPassword));
    let s = open(&file, Some("test-only")).unwrap();
    assert_eq!(s.rows.iter().map(|r| r.amount).collect::<Vec<_>>(), [1_468_750, -24_550]);
    assert_eq!(s.rows[1].description, "GRAB FOOD");
    assert_eq!(s.check, BalanceCheck::Matches);
}

#[test]
fn open_pdf_needs_no_password() {
    let file = pdf(&statement(), None);
    assert_eq!(open(&file, None).unwrap().rows.len(), 2);
    assert_eq!(open(&file, Some("ignored")).unwrap().rows.len(), 2);
}

#[test]
fn locked_excel() {
    let file = include_bytes!("data/locked.xlsx");
    assert_eq!(open(file, None), Err(OpenError::NeedsPassword));
    assert_eq!(open(file, Some("nope")), Err(OpenError::WrongPassword));
    let s = open(file, Some("test-only")).unwrap();
    assert_eq!(s.rows.iter().map(|r| r.amount).collect::<Vec<_>>(), [-24_550, 100_000]);
    assert_eq!(s.check, BalanceCheck::Matches);
    assert_eq!(open(include_bytes!("data/plain.xlsx"), None).unwrap(), s);
}

#[test]
fn files_that_cant_be_read_say_why() {
    assert_eq!(open(b"", None), Err(OpenError::WrongType));
    assert_eq!(open(b"Date,Description,Debit", None), Err(OpenError::WrongType));
    assert_eq!(open(b"%PDF-1.4 cut off", None), Err(OpenError::Damaged));
    assert_eq!(open(b"PK\x03\x04 a zip of something", None), Err(OpenError::WrongType));
    assert_eq!(open(b"\xD0\xCF\x11\xE0 an old workbook", None), Err(OpenError::OldExcel));
    assert_eq!(open(&pdf(&[], None), None), Err(OpenError::NoText));
    assert_eq!(open(&pdf(&[HEADER], None), None), Err(OpenError::NoTransactions));
}
