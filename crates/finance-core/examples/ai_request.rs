//! Try the AI assistant on sample data (for tuning the instructions).
//!
//! cargo run -p finance-core --example ai_request -- body "Where can I cut back?" > body.json
//! curl -s https://api.openai.com/v1/responses -H "Authorization: Bearer $OPENAI_API_KEY" \
//!   -H "Content-Type: application/json" -d @body.json \
//!   | cargo run -p finance-core --example ai_request -- parse

use std::io::Read;

use chrono::NaiveDate;
use finance_core::ai::{ChatMessage, DEFAULT_MODEL, ReplyBlock, chat_request, parse_chat_response, reply_blocks, snapshot};
use finance_core::sample::sample_data;

fn main() {
    let today = NaiveDate::from_ymd_opt(2026, 12, 19).unwrap();
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("parse") => {
            let mut raw = String::new();
            std::io::stdin().read_to_string(&mut raw).expect("read stdin");
            match parse_chat_response(&raw) {
                Ok(text) => {
                    for block in reply_blocks(&text) {
                        match block {
                            ReplyBlock::Paragraph(lines) => println!("{}\n", lines.join("\n")),
                            ReplyBlock::Bullets(items) => println!("{}\n", items.iter().map(|i| format!("  • {i}")).collect::<Vec<_>>().join("\n")),
                        }
                    }
                }
                Err(e) => eprintln!("error: {e}"),
            }
        }
        _ => {
            let question = args.next().unwrap_or_else(|| "Review my month".into());
            let snap = snapshot(&sample_data(today), today);
            println!("{}", chat_request(&snap, &[ChatMessage::user(question)], DEFAULT_MODEL, "example"));
        }
    }
}
