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
    Agent,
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
    encoding: Option<String>,
    #[arg(long,default_value="minimal_html",value_parser=["minimal_html","markdown_grid","styled_html"])]
    table_style: String,
    #[arg(long)]
    strict_jsonl: bool,
    /// Run local Tesseract on images and scanned pages.
    #[arg(long)]
    ocr: bool,
    #[arg(long, default_value = "eng")]
    languages: String,
    #[arg(long, requires = "ocr")]
    force_ocr: bool,
    /// Include extracted images as base64 PNGs in structured output.
    #[arg(long)]
    extract_images: bool,
    #[arg(long)]
    include_formulas: bool,
    /// Add a static workflow inventory to workbook JSON. Never run macros.
    #[arg(long)]
    include_workflows: bool,
    /// Include sparse table cells with one-based coordinates in JSON.
    #[arg(long)]
    include_table_cells: bool,
    #[arg(long)]
    cache_dir: Option<PathBuf>,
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
    if args.ocr {
        loader.services.ocr = Some(std::sync::Arc::new(doctwill::Tesseract {
            languages: args.languages,
            ..Default::default()
        }));
    }
    loader.services.cache_dir = args.cache_dir;
    loader.services.encoding = args.encoding;
    loader.options.table_style = args.table_style.parse()?;
    loader.options.extract_images = args.extract_images;
    loader.options.include_formulas = args.include_formulas || matches!(args.format, Output::Agent);
    loader.options.include_workflows = args.include_workflows;
    loader.options.include_table_cells =
        args.include_table_cells || matches!(args.format, Output::Agent);
    loader.options.force_ocr = args.force_ocr;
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
                Output::Agent => {
                    serde_json::to_writer(&mut out, &doc.to_agent()).map_err(io::Error::other)?
                }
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
