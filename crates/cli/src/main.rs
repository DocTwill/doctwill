mod ocr;
use clap::{Parser, ValueEnum};
use doctwill::{Document, Error, Loader, Math, PathError, Result};
use std::{
    borrow::Cow,
    fmt::Write as _,
    io::{self, Write},
    path::PathBuf,
    process::ExitCode,
    time::Duration,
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
    name = "doctwill",
    version,
    about = "Convert local documents, stream rows or JSON Lines, or read a directory or archive"
)]
struct Args {
    /// Input file, or a directory or archive with --format batch.
    path: PathBuf,
    /// Read one file as short cited passages, including formulas and macros in words.
    #[arg(long, conflicts_with_all=["to","format","include_macro_source"])]
    explain: bool,
    /// Render one document as markdown (md), text (txt), html, xml, json or explain.
    /// XML requests formulas. JSON also requests table cells and workbook workflows.
    #[arg(long, short = 't', value_parser = to, conflicts_with = "format")]
    to: Option<Destination>,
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
    #[command(flatten)]
    pictures: ocr::Options,
    /// No notes and no warnings. Errors are still told.
    #[arg(long, short)]
    quiet: bool,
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
    /// Take nothing from the cache that is older than so many seconds.
    #[arg(long, value_name = "SECONDS")]
    cache_ttl: Option<u64>,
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

#[derive(Clone, Copy)]
enum Destination {
    Render(doctwill::Output),
    Explain,
}

fn to(name: &str) -> std::result::Result<Destination, String> {
    if name.trim().eq_ignore_ascii_case("explain") {
        return Ok(Destination::Explain);
    }
    name.parse()
        .map(Destination::Render)
        .map_err(|e: Error| e.to_string())
}

fn omitted(doc: &Document, view: &str) {
    if let Some(note) = doc.program_notice(view) {
        say(&format!("warning: {}: {note}", doc.metadata.filename));
    }
}

/// Signs that move the cursor of a terminal, hide a line or turn the order of its letters are shown as numbers: the
/// names in an archive come from strangers.
fn still(text: &str) -> Cow<'_, str> {
    let moves =
        |c: char| c.is_control() || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    if !text.contains(moves) {
        return text.into();
    }
    let mut shown = String::with_capacity(text.len() + 16);
    for c in text.chars() {
        let written = match c {
            '\n' => shown.write_str("\\n"),
            '\r' => shown.write_str("\\r"),
            '\t' => shown.write_str("\\t"),
            c if !moves(c) => shown.write_char(c),
            c if u32::from(c) < 0x100 => write!(shown, "\\x{:02x}", u32::from(c)),
            c => write!(shown, "\\u{:04x}", u32::from(c)),
        };
        written.expect("a String takes everything");
    }
    shown.into()
}

/// One line on standard error.
fn say(text: &str) {
    eprintln!("{}", still(text));
}

/// Reader notes go to standard error, with a hint where OCR would read more.
fn warn(doc: &Document, ocr: bool) {
    for warning in &doc.warnings {
        if !ocr && warning.contains("OCR") {
            say(&format!(
                "warning: {warning} Run again with --ocr to read text in pictures."
            ));
        } else {
            say(&format!("warning: {warning}"));
        }
    }
}

/// JSON for whoever reads the output. A reader that has gone is known by the kind of the error.
fn json(out: &mut impl Write, value: &impl serde::Serialize) -> io::Result<()> {
    serde_json::to_writer(out, value).map_err(io::Error::from)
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
    let reader = args
        .pictures
        .recognizer(args.cache_dir.is_some(), args.quiet)?;
    let ocr = reader.is_some();
    let hosted = reader.as_ref().is_some_and(|(_, hosted)| *hosted);
    if let Some((reader, _)) = reader {
        loader.services.ocr = Some(reader);
        loader.services.scope = args.pictures.ocr_scope.parse()?;
    }
    let mut tally = ocr::Tally::default();
    loader.services.context_pages = args.pictures.context_pages;
    loader.options.estimate_ocr = args.pictures.estimate_ocr;
    loader.services.cache_dir = args.cache_dir;
    loader.services.cache_ttl = args.cache_ttl.map(Duration::from_secs);
    loader.services.encoding = args.encoding;
    loader.options.table_style = args.table_style.parse()?;
    let short = args.explain || matches!(args.to, Some(Destination::Explain));
    let output = match args.to {
        Some(Destination::Render(to)) => Some(to),
        _ => None,
    };
    let markdown = match output {
        Some(to) => to == doctwill::Output::Markdown,
        None => !short && matches!(args.format, Output::Markdown),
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
    loader.options.force_ocr = args.pictures.force_ocr;
    if let Some(to) = output {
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
    if short {
        if args.include_macro_source {
            return Err(Error::Option(
                "--explain cannot include macro source".into(),
            ));
        }
        let shown = loader.explain(args.path)?;
        if !args.quiet {
            warn(&shown.document, ocr);
        }
        out.write_all(shown.text.as_bytes())?;
        out.flush()?;
        if hosted {
            tally.look(&shown.document.readings);
        }
        return Ok(!tally.nothing());
    }
    if let Some(to) = output {
        let limit = loader.options.limits.max_output_bytes;
        let doc = loader.load(args.path)?;
        if !args.quiet {
            omitted(&doc, to.name());
            warn(&doc, ocr);
        }
        out.write_all(doctwill::render(&doc, to, limit)?.as_bytes())?;
        out.flush()?;
        if hosted {
            tally.look(&doc.readings);
        }
        return Ok(!tally.nothing());
    }
    match args.format {
        Output::Batch => {
            let mut options = doctwill::BatchOptions::from(args.workers);
            if let Some(bytes) = args.max_batch_bytes {
                options.max_batch_bytes = bytes;
            }
            for item in loader.batch(args.path, options)? {
                let item = item?;
                let result = match item.result {
                    // A wrong key or an address without a server: the next file would meet it too.
                    Err(e @ Error::Option(_)) if hosted => return Err(e),
                    result => result,
                };
                write!(out, "{{\"path\":{},", serde_json::json!(item.path))?;
                match result {
                    Ok(doc) => {
                        if !args.quiet {
                            omitted(&doc, "json");
                        }
                        write!(out, "\"document\":")?;
                        json(&mut out, &doc)?;
                        if hosted {
                            tally.look(&doc.readings);
                        }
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
                json(&mut out, &serde_json::json!({"line":line,"value":value}))?;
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
            for warning in rows.warnings.iter().filter(|_| !args.quiet) {
                say(warning);
            }
            for row in rows {
                json(&mut out, &row?)?;
                writeln!(out)?;
            }
        }
        Output::Rows => {
            for row in loader.rows(args.path)? {
                json(&mut out, &row?)?;
                writeln!(out)?;
            }
        }
        output => {
            let doc = loader.load(args.path)?;
            if !args.quiet {
                omitted(
                    &doc,
                    match output {
                        Output::Agent => "agent",
                        Output::Json => "json",
                        _ => "markdown",
                    },
                );
            }
            match output {
                Output::Agent => json(&mut out, &doc.to_agent())?,
                Output::Json => json(&mut out, &doc)?,
                _ => {
                    if !args.quiet {
                        warn(&doc, ocr);
                    }
                    out.write_all(doc.content.as_bytes())?;
                }
            }
            if hosted {
                tally.look(&doc.readings);
            }
        }
    }
    out.flush()?;
    Ok(!tally.nothing() && success)
}

/// The line of a user. One that cannot be taken ends the program with 2.
fn args() -> std::result::Result<Args, ocr::Wrong> {
    let (words, doubt) = ocr::joined(std::env::args_os())?;
    let args = match Args::try_parse_from(&words) {
        Ok(args) => args,
        Err(error) => {
            if !error.use_stderr() {
                error.exit();
            }
            if let Some(wrong) = ocr::doubted(doubt) {
                return Err(wrong);
            }
            // The same line once more, with what moves the cursor written as numbers: the error repeats its words.
            let shown = words
                .iter()
                .map(|word| still(&word.to_string_lossy()).into_owned());
            Args::try_parse_from(shown).err().unwrap_or(error).exit();
        }
    };
    args.pictures.check().map(|()| args)
}

fn main() -> ExitCode {
    let args = match args() {
        Ok(args) => args,
        Err(ocr::Wrong(why)) => {
            say(&format!("error: {why}"));
            return ExitCode::from(2);
        }
    };
    match run(args) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(Error::Io(e)) if e.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(e) => {
            say(&format!("doctwill: {}", explain(&e)));
            ExitCode::from(2)
        }
    }
}
