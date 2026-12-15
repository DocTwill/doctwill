//! Compatibility adapters for early drawing formats. Normalized coordinates
//! are usable for inspection, but handles in this intermediate DXF are local.
use doctwill_core::{Error, Result, invalid};
use std::{
    fmt::Write,
    fs,
    io::Read,
    path::PathBuf,
    process::{Command, Stdio},
    time::Duration,
};
use wait_timeout::ChildExt;

pub(super) fn pre_r10(bytes: &[u8]) -> bool {
    matches!(
        bytes.get(..6),
        Some(
            b"AC1.40"
                | b"AC2.10"
                | b"AC2.21"
                | b"AC2.22"
                | b"AC1001"
                | b"AC1002"
                | b"AC1003"
                | b"AC1004"
        )
    )
}

// Only an explicit, absolute executable path enables the external converter.
// No user-supplied filenames, environment expansion or shell command lines.
pub(super) fn convert(bytes: &[u8], max: usize) -> Result<Vec<u8>> {
    // Some converters return a valid but empty DXF even for a signature
    // followed by padding. Never treat a missing drawing header as a read.
    if bytes.len() < 64 || bytes[6..64].iter().all(|b| *b == 0) {
        return Err(Error::Unsupported("missing legacy DWG header".into()));
    }
    let tool = std::env::var_os("DOCTWILL_DWG2DXF")
        .map(PathBuf::from)
        .ok_or_else(|| {
            Error::Unsupported(
                "pre-R10 DWG requires an explicitly configured DOCTWILL_DWG2DXF".into(),
            )
        })?;
    if !tool.is_absolute() {
        return Err(Error::Option(
            "DOCTWILL_DWG2DXF requires an absolute path".into(),
        ));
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
pub(super) fn early_dxf(bytes: &[u8], max: usize) -> Result<Vec<u8>> {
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
    Ok(text.into_bytes())
}
