//! Compatibility adapters for early drawing formats. Normalized coordinates
//! are usable for inspection, but handles in this intermediate DXF are local.
mod records;

use crate::programs::ChildExt;
use doctwill_core::{Error, Result, invalid};
use std::{
    fmt::Write,
    fs,
    io::Read,
    path::PathBuf,
    process::{Command, Stdio},
    time::Duration,
};

const CONVERTER: &str = "DOCTWILL_DWG2DXF";

/// Version codes from before Release 10, the AutoCAD release behind them and
/// whether the reader for their records takes them.
const EARLY: [(&str, &str, bool); 11] = [
    ("MC0.0", "1.0", false),
    ("AC1.2", "1.2", false),
    ("AC1.40", "1.4", false),
    ("AC1.50", "2.0", true),
    ("AC2.10", "2.1", true),
    ("AC2.21", "2.2", true),
    ("AC2.22", "2.2", true),
    ("AC1001", "2.2", true),
    ("AC1002", "2.5", true),
    ("AC1003", "2.6", true),
    ("AC1004", "Release 9", true),
];

/// An early drawing as R12 DXF text.
pub(super) struct Normalized {
    pub dxf: Vec<u8>,
    pub method: &'static str,
    pub partial: bool,
    /// Each handle is the position of the record in the original file.
    pub positions: bool,
    pub warnings: Vec<String>,
}

impl Normalized {
    fn partial(dxf: Vec<u8>, method: &'static str) -> Self {
        Self {
            dxf,
            method,
            partial: true,
            positions: false,
            warnings: vec![format!(
                "Partial legacy CAD read via {method}. Handles are local to the normalized DXF. Check unsupported records and placements against the original."
            )],
        }
    }
}

/// The version code a DWG file opens with.
pub(super) fn version(bytes: &[u8]) -> String {
    let code = bytes.iter().take(6).take_while(|b| b.is_ascii_graphic());
    code.copied().map(char::from).collect()
}

fn early(bytes: &[u8]) -> Option<(&'static str, &'static str, bool)> {
    let version = version(bytes);
    EARLY.into_iter().find(|(code, ..)| *code == version)
}

pub(super) fn pre_r10(bytes: &[u8]) -> bool {
    early(bytes).is_some()
}

/// Why no reader takes this DWG file. The version it states is always named.
pub(super) fn unreadable(bytes: &[u8]) -> Error {
    let version = version(bytes);
    let digits = version.strip_prefix("AC").unwrap_or_default();
    Error::Unsupported(match early(bytes) {
        Some((_, release, readable)) => {
            let reason = if readable {
                "has a header that does not describe the file"
            } else {
                "has no reader"
            };
            format!(
                "DWG version {version} (AutoCAD {release}) {reason}. Save the drawing as DXF, or set {CONVERTER} to an external converter"
            )
        }
        None if digits.len() == 4 && digits.bytes().all(|b| b.is_ascii_digit()) => format!(
            "DWG version {version} is unknown. AC1.50 (AutoCAD 2.0) to AC1032 (AutoCAD 2018) can be read. Save the drawing as one of them or as DXF"
        ),
        None => "the file does not start with a DWG version code".into(),
    })
}

/// Turn a drawing from before Release 10 into DXF. An external converter that
/// the operator configured has priority over the reader in this crate.
pub(super) fn normalize(bytes: &[u8], encoding: Option<&str>, max: usize) -> Result<Normalized> {
    if std::env::var_os(CONVERTER).is_some() {
        return Ok(Normalized::partial(
            convert(bytes, max)?,
            "external dwg2dxf",
        ));
    }
    let drawing = match early(bytes) {
        Some((.., true)) => records::normalize(bytes, encoding, max)?,
        _ => None,
    };
    drawing.ok_or_else(|| unreadable(bytes))
}

// Only an explicit, absolute executable path enables the external converter.
// No user-supplied filenames, environment expansion or shell command lines.
fn convert(bytes: &[u8], max: usize) -> Result<Vec<u8>> {
    // Some converters return a valid but empty DXF even for a signature
    // followed by padding. Never treat a missing drawing header as a read.
    if bytes.len() < 64 || bytes[6..64].iter().all(|b| *b == 0) {
        return Err(Error::Unsupported("missing legacy DWG header".into()));
    }
    let tool = std::env::var_os(CONVERTER)
        .map(PathBuf::from)
        .ok_or_else(|| unreadable(bytes))?;
    if !tool.is_absolute() {
        return Err(Error::Option(format!(
            "{CONVERTER} requires an absolute path"
        )));
    }
    let temp = tempfile::tempdir()?;
    fs::write(temp.path().join("input.dwg"), bytes)?;
    let path = temp.path().join("output.dxf");
    let mut child = Command::new(tool)
        .current_dir(temp.path())
        .args(["-a", "r12", "-o", "output.dxf", "input.dwg"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let Some(status) = child.wait_timeout(Duration::from_secs(30))? else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(invalid("pre-R10 DWG converter timed out"));
    };
    if !status.success() {
        return Err(invalid("pre-R10 DWG conversion failed"));
    }
    let mut result = Vec::new();
    fs::File::open(path)?
        .take((max as u64).saturating_add(1))
        .read_to_end(&mut result)?;
    if result.len() > max {
        return Err(Error::Limit("max_archive_bytes", max));
    }
    if !result.windows(7).any(|w| w == b"SECTION") || !result.windows(3).any(|w| w == b"EOF") {
        return Err(invalid("unexpected DWG converter output"));
    }
    Ok(result)
}

fn line<'a>(rows: &mut impl Iterator<Item = &'a str>) -> Result<&'a str> {
    rows.next()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| invalid("missing early DXF field"))
}

fn values<const N: usize>(raw: &str) -> Result<[f64; N]> {
    let mut parts = raw.split(',');
    let mut nums = [0.; N];
    for n in &mut nums {
        *n = parts
            .next()
            .and_then(|s| s.trim().parse::<f64>().ok())
            .filter(|v| v.is_finite())
            .ok_or_else(|| invalid("invalid early DXF number"))?;
    }
    if parts.next().is_some() {
        return Err(invalid("unexpected early DXF fields"));
    }
    Ok(nums)
}

// Early text DXF uses a keyword/layer line followed by coordinate tuples.
// Retain block definitions separately and route the normalized entities through
// the normal placement code. Unsupported instructions are never executed.
pub(super) fn early_dxf(bytes: &[u8], max: usize) -> Result<Normalized> {
    let source = std::str::from_utf8(bytes.split(|b| *b == 0x1a).next().unwrap_or_default())
        .map_err(invalid)?;
    let mut rows = source.lines();
    let mut entities = String::new();
    let mut blocks = String::new();
    let mut block = false;
    let mut repeat = false;
    let mut count = 0;
    while let Some(raw) = rows.next() {
        let Some((tag, layer)) = raw.trim().split_once(',') else {
            continue;
        };
        let layer = layer.trim();
        if layer.parse::<u16>().is_err() {
            continue;
        }
        let tag = tag.trim();
        if tag == "REPEAT" {
            repeat = true;
            continue;
        }
        if tag == "ENDREP" {
            repeat = false;
            continue;
        }
        // The repeat count and offsets follow the end marker. Do not guess
        // base placements for repeated groups in this subset reader.
        if repeat {
            continue;
        }
        if tag == "BLOCK" {
            if block {
                return Err(invalid("nested early DXF block"));
            }
            let [x, y] = values(line(&mut rows)?)?;
            let name = line(&mut rows)?;
            writeln!(
                blocks,
                "0\nBLOCK\n8\n{layer}\n2\n{name}\n70\n0\n10\n{x}\n20\n{y}\n30\n0"
            )
            .unwrap();
            block = true;
        } else if tag == "ENDBLK" {
            if !block {
                return Err(invalid("unexpected early DXF block end"));
            }
            blocks.push_str("0\nENDBLK\n8\n0\n");
            block = false;
        } else {
            let out = if block { &mut blocks } else { &mut entities };
            let extra = match tag {
                "POINT" => {
                    let [x, y] = values(line(&mut rows)?)?;
                    format!("10\n{x}\n20\n{y}")
                }
                "LINE" => {
                    let [x, y, u, v] = values(line(&mut rows)?)?;
                    format!("10\n{x}\n20\n{y}\n11\n{u}\n21\n{v}")
                }
                "CIRCLE" => {
                    let [x, y, r] = values(line(&mut rows)?)?;
                    format!("10\n{x}\n20\n{y}\n40\n{r}")
                }
                "ARC" => {
                    let [x, y, r, a, b] = values(line(&mut rows)?)?;
                    format!("10\n{x}\n20\n{y}\n40\n{r}\n50\n{a}\n51\n{b}")
                }
                "TRACE" | "SOLID" => {
                    let [x, y, u, v] = values(line(&mut rows)?)?;
                    let [a, b, c, d] = values(line(&mut rows)?)?;
                    format!(
                        "10\n{x}\n20\n{y}\n11\n{u}\n21\n{v}\n12\n{a}\n22\n{b}\n13\n{c}\n23\n{d}"
                    )
                }
                "TEXT" => {
                    let [x, y, h, r] = values(line(&mut rows)?)?;
                    let label = line(&mut rows)?;
                    format!("10\n{x}\n20\n{y}\n40\n{h}\n50\n{r}\n1\n{label}")
                }
                "INSERT" => {
                    let [x, y, s, t, r] = values(line(&mut rows)?)?;
                    let name = line(&mut rows)?;
                    format!("10\n{x}\n20\n{y}\n41\n{s}\n42\n{t}\n50\n{r}\n2\n{name}")
                }
                _ => continue,
            };
            writeln!(out, "0\n{tag}\n8\n{layer}\n{extra}").unwrap();
            count += 1;
        }
        if entities.len() + blocks.len() > max {
            return Err(Error::Limit("max_archive_bytes", max));
        }
    }
    if count == 0 || block || repeat {
        return Err(invalid("incomplete early DXF record stream"));
    }
    let text = format!(
        "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1009\n0\nENDSEC\n0\nSECTION\n2\nBLOCKS\n{blocks}0\nENDSEC\n0\nSECTION\n2\nENTITIES\n{entities}0\nENDSEC\n0\nEOF\n"
    );
    if text.len() > max {
        return Err(Error::Limit("max_archive_bytes", max));
    }
    Ok(Normalized::partial(text.into_bytes(), "early DXF subset"))
}

#[cfg(test)]
mod records_tests;
