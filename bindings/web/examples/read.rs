//! What a page gets for each file, as one line of JSON for each: the native partner of `tests/read.mjs`.
//!
//!     cargo run --release -p doctwill-web --example read -- FILE...
use serde_json::{Value, json};
use std::{env, fs, path::Path};

fn main() -> std::io::Result<()> {
    let settings = doctwill_web::Settings {
        json: true,
        explain: true,
        ..Default::default()
    };
    for path in env::args().skip(1) {
        let name = Path::new(&path).file_name().unwrap_or_default();
        let name = name.to_string_lossy();
        let parsed = |text: &str| serde_json::from_str::<Value>(text).expect("JSON");
        let line = match doctwill_web::read(&name, fs::read(&path)?, &settings) {
            Ok(answer) => json!({
                "name": name,
                "markdown": answer.markdown,
                "passages": parsed(&answer.passages),
                "json": answer.json,
                "explain": answer.explain,
                "facts": parsed(&answer.facts),
            }),
            Err(error) => json!({"name": name, "error": error.to_string()}),
        };
        println!("{line}");
    }
    Ok(())
}
