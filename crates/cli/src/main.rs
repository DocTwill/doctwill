use clap::{Parser, ValueEnum};
use doctwill::{Error, Loader, Result};
use std::{
    io::{self, Write},
    path::PathBuf,
    process::ExitCode,
};

#[derive(Clone, Copy, ValueEnum)]
enum Output {
    Markdown,
    Json,
    Rows,
    Records,
    Batch,
}

#[derive(Parser)]
#[command(
    version,
    about = "Convert local documents, stream CSV rows or process a directory or archive"
)]
struct Args {
    path: PathBuf,
    #[arg(long, short, value_enum, default_value = "markdown")]
    format: Output,
    /// Number of concurrent batch conversions.
    #[arg(long, short, default_value_t = 1)]
    workers: usize,
    /// Override CSV delimiter. TSV always uses tab.
    #[arg(long)]
    delimiter: Option<char>,
    #[arg(long)]
    strict_jsonl: bool,
    #[arg(long)]
    max_input_bytes: Option<usize>,
    #[arg(long)]
    max_output_bytes: Option<usize>,
    #[arg(long)]
    max_archive_bytes: Option<usize>,
    #[arg(long)]
    max_entries: Option<usize>,
}

fn run(args: Args) -> Result<bool> {
    let mut loader = Loader::default();
    let limits = &mut loader.options.limits;
    if let Some(value) = args.max_input_bytes {
        limits.max_input_bytes = value;
    }
    if let Some(value) = args.max_output_bytes {
        limits.max_output_bytes = value;
    }
    if let Some(value) = args.max_archive_bytes {
        limits.max_archive_bytes = value;
    }
    if let Some(value) = args.max_entries {
        limits.max_entries = value;
    }
    loader.options.strict_jsonl = args.strict_jsonl;
    if let Some(c) = args.delimiter {
        if !c.is_ascii() {
            return Err(Error::Option("expected ASCII delimiter".into()));
        }
        loader.options.delimiter = Some(c as u8);
    }
    let mut out = io::BufWriter::new(io::stdout().lock());
    let mut success = true;
    match args.format {
        Output::Batch => {
            for item in loader.batch(args.path, args.workers)? {
                let item = item?;
                write!(out, "{{\"path\":{},", serde_json::json!(item.path))?;
                match item.result {
                    Ok(doc) => {
                        write!(out, "\"document\":")?;
                        serde_json::to_writer(&mut out, &doc).map_err(io::Error::other)?;
                    }
                    Err(e) => {
                        success = false;
                        write!(out, "\"error\":{}", serde_json::json!(e.to_string()))?;
                    }
                }
                writeln!(out, "}}")?;
                out.flush()?;
            }
        }
        Output::Records => {
            for record in loader.records(args.path)? {
                let (line, value) = record?;
                serde_json::to_writer(&mut out, &serde_json::json!({"line":line,"value":value}))
                    .map_err(io::Error::other)?;
                writeln!(out)?;
            }
        }
        Output::Rows => {
            for row in loader.rows(args.path)? {
                serde_json::to_writer(&mut out, &row?).map_err(io::Error::other)?;
                writeln!(out)?;
            }
        }
        output => {
            let doc = loader.load(args.path)?;
            match output {
                Output::Json => serde_json::to_writer(&mut out, &doc).map_err(io::Error::other)?,
                _ => {
                    for warning in &doc.warnings {
                        eprintln!("warning: {warning}");
                    }
                    out.write_all(doc.content.as_bytes())?;
                }
            }
        }
    }
    out.flush()?;
    Ok(success)
}
fn main() -> ExitCode {
    match run(Args::parse()) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(Error::Io(e)) if e.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("doctwill: {e}");
            ExitCode::from(2)
        }
    }
}
