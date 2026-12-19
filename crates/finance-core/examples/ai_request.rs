//! Try the AI review on sample data (for tuning the instructions).
//!
//! cargo run -p finance-core --example ai_request -- body > body.json
//! curl -s https://api.openai.com/v1/responses -H "Authorization: Bearer $OPENAI_API_KEY" \
//!   -H "Content-Type: application/json" -d @body.json \
//!   | cargo run -p finance-core --example ai_request -- parse

use std::io::Read;

use chrono::NaiveDate;
use finance_core::ai::{DEFAULT_MODEL, parse_response, request_body};
use finance_core::sample::sample_data;

fn main() {
    let today = NaiveDate::from_ymd_opt(2026, 12, 19).unwrap();
    let data = sample_data(today);
    match std::env::args().nth(1).as_deref() {
        Some("parse") => {
            let mut raw = String::new();
            std::io::stdin().read_to_string(&mut raw).expect("read stdin");
            match parse_response(&raw, today) {
                Ok(review) => {
                    println!("{} ({})\n", review.summary, review.model);
                    for s in &review.suggestions {
                        let i = s.to_insight(&data);
                        println!("[{:?}] {}\n    {}\n    action: {:?}\n", i.severity, i.title, i.detail, i.action);
                    }
                }
                Err(e) => eprintln!("error: {e}"),
            }
        }
        _ => println!("{}", request_body(&data, today, DEFAULT_MODEL)),
    }
}
