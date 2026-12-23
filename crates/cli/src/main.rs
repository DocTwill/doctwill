use clap::{Parser, ValueEnum};
use doctwill::{Document, Error, Loader, Math, PathError, Result};
use std::{
    io::{self, Write},
    path::PathBuf,
    process::ExitCode,
};

/// A document becomes millions of short texts, and a fifth of the time went
/// into the allocator of the system.
#[global_allocator]
static MEMORY: mimalloc::MiMalloc = mimalloc::MiMalloc;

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
    about = "Convert local documents, stream rows or JSON Lines, or read a directory or archive"
)]
struct Args {
    /// Input file, or a directory or archive with --format batch.
    path: PathBuf,
    /// Render one document as markdown (md), text (txt), html, xml or json.
    /// XML requests formulas. JSON also requests table cells and workbook workflows.
    #[arg(long, short = 't', value_parser = to, conflicts_with = "format")]
    to: Option<doctwill::Output>,
    /// Choose document output or stream one JSON value per CSV/TSV row, JSON Lines record
    /// or batch item. Use --to json to request all workbook inventories automatically.
    #[arg(long, short, value_enum, default_value = "markdown")]
    format: Output,
    /// Concurrent batch readers, from 1 through 64.
    #[arg(long, short, default_value_t = 1)]
    workers: usize,
    /// Budget for inputs and results waiting in order (default 256 MiB).
    #[arg(long)]
    max_batch_bytes: Option<usize>,
    /// Select a visible Power BI table for --format rows.
    #[arg(long)]
    table: Option<String>,
    /// Override CSV delimiter. TSV always uses tab.
    #[arg(long)]
    delimiter: Option<char>,
    /// Override the text encoding. Row and record streams require UTF-8.
    #[arg(long)]
    encoding: Option<String>,
    /// Choose how to render tables with merged cells.
    #[arg(long,default_value="minimal_html",value_parser=["minimal_html","markdown_grid","styled_html"])]
    table_style: String,
    /// Write the formulas of a PDF as LaTeX where the reader is sure of them. Needs Markdown
    /// output.
    #[arg(long, default_value = "text", value_parser = ["text", "latex"])]
    math: String,
    /// Fail on a malformed JSON Lines record during document conversion.
    #[arg(long)]
    strict_jsonl: bool,
    /// Run local Tesseract on images and scanned pages.
    #[arg(long)]
    ocr: bool,
    /// Tesseract language codes joined with +. Install the matching language data.
    #[arg(long, default_value = "eng")]
    languages: String,
    /// Include text-bearing PDF pages and small pictures within the OCR scope.
    #[arg(long, requires = "ocr")]
    force_ocr: bool,
    /// Select PDF pages needing OCR and eligible pictures (auto), just those pages,
    /// just pictures, or all pages and pictures.
    #[arg(long, requires = "ocr", default_value = "auto", value_parser = ["auto", "pages", "pictures", "all"])]
    ocr_scope: String,
    /// Include base64 PNG data in document JSON. Agent output gives image metadata.
    #[arg(long)]
    extract_images: bool,
    /// Include visible workbook formulas in JSON. Agent output requests them by default.
    #[arg(long)]
    include_formulas: bool,
    /// Add a static workflow inventory to workbook JSON. Never run macros.
    #[arg(long)]
    include_workflows: bool,
    /// Add the source code of macros to the workflow metadata. Code can hold passwords and paths.
    #[arg(long)]
    include_macro_source: bool,
    /// Include sparse table cells with one-based coordinates in JSON.
    #[arg(long)]
    include_table_cells: bool,
    /// Cache documents and OCR results in a private directory. Off by default.
    #[arg(long)]
    cache_dir: Option<PathBuf>,
    /// Limit each input in bytes (default 64 MiB).
    #[arg(long)]
    max_input_bytes: Option<usize>,
    /// Limit document text and --to output in bytes (default 128 MiB).
    #[arg(long)]
    max_output_bytes: Option<usize>,
    /// Limit expanded archive data in bytes (default 512 MiB).
    #[arg(long)]
    max_archive_bytes: Option<usize>,
    /// Limit archive members in a batch, media placements and OCR readings (default 4,096).
    /// The files of a folder do not count. An explicit value also limits Office and
    /// OpenDocument package parts (otherwise 100,000).
    #[arg(long)]
    max_entries: Option<usize>,
    /// Limit the blocks of a document. Each row of a table is one (default 1,000,000).
    #[arg(long)]
    max_blocks: Option<usize>,
    /// Limit the cells of its tables (default 10,000,000).
    #[arg(long)]
    max_cells: Option<usize>,
}

/// The limits above, by the names that an error gives them.
const LIMITS: [&str; 6] = [
    "max_input_bytes",
    "max_output_bytes",
    "max_archive_bytes",
    "max_entries",
    "max_blocks",
    "max_cells",
];

fn to(name: &str) -> std::result::Result<doctwill::Output, String> {
    name.parse().map_err(|e: Error| e.to_string())
}

/// Reader notes go to standard error, with a hint where OCR would read more.
fn warn(doc: &Document, ocr: bool) {
    for warning in &doc.warnings {
        if !ocr && warning.contains("OCR") {
            eprintln!("warning: {warning} Run again with --ocr to read text in pictures.");
        } else {
            eprintln!("warning: {warning}");
        }
    }
}

/// The sentence of an error. For a folder it says how to read the files in it,
/// for a limit which option takes a larger one.
fn explain(error: &Error) -> String {
    if let Error::Limit(name, _) = error
        && LIMITS.contains(name)
    {
        let option = name.replace('_', "-");
        return format!("{error}. Use --{option} to allow more.");
    }
    if let Error::Io(cause) = error
        && cause.kind() == io::ErrorKind::IsADirectory
        && let Some(PathError { path, .. }) = cause.get_ref().and_then(|e| e.downcast_ref())
    {
        let path = path.display();
        return format!(
            "{path} is a folder, not a file. Use --format batch (-f batch) to read every file in it."
        );
    }
    error.to_string()
}

fn run(args: Args) -> Result<bool> {
    let mut loader = Loader::default();
    if args.ocr {
        loader.services.ocr = Some(std::sync::Arc::new(doctwill::Tesseract {
            languages: args.languages,
            ..Default::default()
        }));
        loader.services.scope = args.ocr_scope.parse()?;
    }
    loader.services.cache_dir = args.cache_dir;
    loader.services.encoding = args.encoding;
    loader.options.table_style = args.table_style.parse()?;
    let markdown = match args.to {
        Some(to) => to == doctwill::Output::Markdown,
        None => matches!(args.format, Output::Markdown),
    };
    loader.options.math = match args.math.parse()? {
        Math::Latex if !markdown => {
            return Err(Error::Option("--math latex needs Markdown output".into()));
        }
        math => math,
    };
    loader.options.extract_images = args.extract_images;
    loader.options.include_formulas = args.include_formulas || matches!(args.format, Output::Agent);
    loader.options.include_workflows = args.include_workflows || args.include_macro_source;
    loader.options.include_macro_source = args.include_macro_source;
    loader.options.include_table_cells =
        args.include_table_cells || matches!(args.format, Output::Agent);
    loader.options.force_ocr = args.force_ocr;
    if let Some(to) = args.to {
        use doctwill::Output::{Json, Xml};
        // What each output can show is read: formulas for XML and JSON, cells and workflows for JSON.
        loader.options.include_formulas |= matches!(to, Xml | Json);
        loader.options.include_table_cells |= to == Json;
        loader.options.include_workflows |= to == Json;
    }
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
        limits.set_max_entries(value);
    }
    if let Some(value) = args.max_blocks {
        limits.max_blocks = value;
    }
    if let Some(value) = args.max_cells {
        limits.max_cells = value;
    }
    loader.options.strict_jsonl = args.strict_jsonl;
    if let Some(c) = args.delimiter {
        if !c.is_ascii() {
            return Err(Error::Option(
                "--delimiter takes one ASCII character".into(),
            ));
        }
        loader.options.delimiter = Some(c as u8);
    }
    let mut out = io::BufWriter::new(io::stdout().lock());
    let mut success = true;
    if let Some(to) = args.to {
        let limit = loader.options.limits.max_output_bytes;
        let doc = loader.load(args.path)?;
        warn(&doc, args.ocr);
        out.write_all(doctwill::render(&doc, to, limit)?.as_bytes())?;
        out.flush()?;
        return Ok(true);
    }
    match args.format {
        Output::Batch => {
            let mut options = doctwill::BatchOptions::from(args.workers);
            if let Some(bytes) = args.max_batch_bytes {
                options.max_batch_bytes = bytes;
            }
            for item in loader.batch(args.path, options)? {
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
        Output::Rows
            if args.table.is_some()
                || matches!(
                    doctwill::Format::detect(&args.path),
                    Ok(doctwill::Format::Pbix)
                ) =>
        {
            let rows = loader.model_rows(args.path, args.table.as_deref())?;
            for warning in &rows.warnings {
                eprintln!("{warning}");
            }
            for row in rows {
                serde_json::to_writer(&mut out, &row?).map_err(io::Error::other)?;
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
                    warn(&doc, args.ocr);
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
            eprintln!("doctwill: {}", explain(&e));
            ExitCode::from(2)
        }
    }
}
