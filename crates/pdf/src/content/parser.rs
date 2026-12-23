// Modified by DocTwill from pdf_oxide 0.3.78 for read-only document extraction.
//! Content stream parser.
//!
//! This module parses PDF content streams into a sequence of operators.
//! Content streams are fundamentally different from the main PDF structure:
//! they use a postfix notation where operands come before operators.
//!
//! Example content stream:

use crate::content::inline_image::{inline_data, InlinePictures};
use crate::content::operators::{Operator, TextElement};
use crate::error::Result;
use crate::lexer::name_text;
use crate::object::Object;
use crate::parser::parse_object;
use crate::unseen::scan::Scan;
use nom::bytes::complete::take_while1;
use nom::character::complete::multispace0;
use nom::IResult;
use nom::Parser;
use smallvec::SmallVec;
use std::collections::HashMap;
use std::ops::Range;

/// Default maximum number of operators to parse from a single content
/// stream. Prevents pathological inputs (e.g., Isartor 6.1.12) from
/// consuming unbounded time and memory.
///
/// Callers can override via [`set_max_ops_per_stream`] to raise the
/// cap (or set `usize::MAX` for effectively unbounded — use with
/// caution on adversarial PDFs).
const MAX_OPERATORS: usize = 1_000_000;

/// Global cap override for content-stream operator count. `0`
/// means "use [`MAX_OPERATORS`] default"; any other value is the
/// effective cap. Atomic so it's safe to set from one thread while
/// extraction runs on another (e.g. parallel-page extraction).
static MAX_OPERATORS_OVERRIDE: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

/// Current effective operator cap. Reads the override if set; otherwise
/// returns [`MAX_OPERATORS`]. Internal hot-path helper.
#[inline]
fn effective_max_operators() -> usize {
    let override_val = MAX_OPERATORS_OVERRIDE.load(std::sync::atomic::Ordering::Relaxed);
    if override_val == 0 {
        MAX_OPERATORS
    } else {
        override_val
    }
}

/// Maximum consecutive parse errors (byte skips) before bailing out.
///
/// If we skip this many bytes without finding a valid operator, the
/// remaining data is likely junk, not a parseable content stream.
const MAX_CONSECUTIVE_ERRORS: usize = 1024;

/// Emit the operator-cap-exceeded warning at the actual *effective* cap
/// (which may have been overridden via `set_max_ops_per_stream`). PDF
/// Spec Annex C documents implementation limits; the cap exists to
/// bound parser cost on adversarial inputs.
#[inline]
fn push_operator_cap_warning() {
    let cap = effective_max_operators();
    let msg = format!("Content stream exceeded {cap} operators, truncating");
    log::warn!("{msg}");
    crate::extractors::warnings::push_global_warning(crate::extractors::warnings::Warning {
        category: crate::extractors::warnings::WarningCategory::OperatorCapExceeded,
        page: None,
        message: msg,
        spec_section: Some("Annex C"),
    });
}

/// Parse a content stream into a sequence of operators.
///
/// Content streams use postfix notation where operands precede the operator.
/// For example: `100 200 Td` means "move text position to (100, 200)".
///
/// Includes safety limits: bails out after `MAX_OPERATORS` operators or
/// `MAX_CONSECUTIVE_ERRORS` consecutive parse failures.
pub fn parse_content_stream(data: &[u8]) -> Result<Vec<Operator>> {
    let mut operators = Vec::with_capacity((data.len() / 20).min(100_000));
    let keep = |op| {
        operators.push(op);
        Ok(())
    };
    each_operator(data, |_| true, keep)?;
    Ok(operators)
}

/// What a content stream holds and a reader did not get.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Lost {
    /// An array or a dictionary without an end.
    pub operand: bool,
    /// All that stands behind the last operator within the limit.
    pub rest: bool,
}

impl std::ops::BitOrAssign for Lost {
    fn bitor_assign(&mut self, other: Self) {
        self.operand |= other.operand;
        self.rest |= other.rest;
    }
}

/// Give every operator of a content stream to `handler`, also those of its
/// drawings. An illustration can have millions of them, which says nothing
/// about the text of the page: only the others are held against the limit.
pub(crate) fn execute_with_drawings<F>(data: &[u8], handler: F) -> Result<Lost>
where
    F: FnMut(Operator) -> Result<()>,
{
    each_operator(data, |op| !op.only_draws(), handler)
}

fn each_operator<F>(data: &[u8], counts: fn(&Operator) -> bool, mut handler: F) -> Result<Lost>
where
    F: FnMut(Operator) -> Result<()>,
{
    let mut input = data;
    let mut consecutive_errors: usize = 0;
    let mut literals = LiteralRecovery::default();
    let mut lost = Lost::default();
    let mut count: usize = 0;

    // Parse until we consume all input
    while !input.is_empty() {
        // Skip whitespace
        if let Ok((rest, _)) = multispace0::<&[u8], nom::error::Error<&[u8]>>.parse(input) {
            input = rest;
        }

        // Check if we're done
        if input.is_empty() {
            break;
        }

        if count >= effective_max_operators() {
            push_operator_cap_warning();
            lost.rest = true;
            break;
        }

        // Parse one operator with its operands
        let parsed = match parse_drawing_operator(input) {
            Some(found) => Ok(found),
            None => literals.parse(input),
        };
        match parsed {
            Ok((rest, op)) => {
                count += usize::from(counts(&op));
                handler(op)?;
                input = rest;
                consecutive_errors = 0;
            }
            Err(error) => {
                consecutive_errors += 1;
                if consecutive_errors >= MAX_CONSECUTIVE_ERRORS {
                    log::warn!(
                        "Content stream had {} consecutive parse errors, bailing out ({} bytes remaining)",
                        MAX_CONSECUTIVE_ERRORS,
                        input.len()
                    );
                    break;
                }
                input = literals.resume(input, error, &mut consecutive_errors);
            }
        }
    }

    lost.operand = literals.incomplete;
    Ok(lost)
}

/// The next operator if it is one of those that drawings consist of, with
/// all its operands and nothing else. The whole parser reads the same, only
/// slower, and everything that is not as plain is left to it.
fn parse_drawing_operator(input: &[u8]) -> Option<(&[u8], Operator)> {
    let mut numbers = [0.0; 6];
    let (mut count, mut i) = (0, 0);
    loop {
        match *input.get(i)? {
            b' ' | b'\t' | b'\r' | b'\n' => i += 1,
            b'0'..=b'9' | b'.' | b'-' => {
                let (number, length) = parse_float_fast(&input[i..])?;
                *numbers.get_mut(count)? = number;
                count += 1;
                i += length;
                input.get(i).filter(|b| b.is_ascii_whitespace())?;
            }
            _ => break,
        }
    }
    let name = input[i..].split(|b| b.is_ascii_whitespace()).next()?;
    let [x, y, x2, y2, x3, y3] = numbers;
    let op = match (name, count) {
        (b"m", 2) => Operator::MoveTo { x, y },
        (b"l", 2) => Operator::LineTo { x, y },
        (b"c", 6) => Operator::CurveTo {
            x1: x,
            y1: y,
            x2,
            y2,
            x3,
            y3,
        },
        (b"v", 4) => Operator::CurveToV {
            x2: x,
            y2: y,
            x3: x2,
            y3: y2,
        },
        (b"y", 4) => Operator::CurveToY {
            x1: x,
            y1: y,
            x3: x2,
            y3: y2,
        },
        (b"re", 4) => Operator::Rectangle {
            x,
            y,
            width: x2,
            height: y2,
        },
        (b"cm", 6) => Operator::Cm {
            a: x,
            b: y,
            c: x2,
            d: y2,
            e: x3,
            f: y3,
        },
        (b"h", 0) => Operator::ClosePath,
        (b"f", 0) => Operator::Fill,
        (b"S", 0) => Operator::Stroke,
        (b"n", 0) => Operator::EndPath,
        (b"q", 0) => Operator::SaveState,
        (b"Q", 0) => Operator::RestoreState,
        _ => return None,
    };
    Some((&input[i + name.len()..], op))
}

/// Parse a content stream for path extraction, skipping BT/ET text blocks.
///
/// This is a performance-optimized variant of [`parse_content_stream`] that:
/// 1. Skips text object blocks (BT…ET) at the byte level
/// 2. Parses common path/state/color operators at the byte level using fast
///    float parsing — no nom overhead, no Object heap allocation
/// 3. Falls back to full `parse_operator_with_operands` only for complex
///    operators (Do, gs, d, inline images)
///
/// # Performance
///
/// For graphics-heavy pages (e.g., 15 MB of vector paths with 50K cm operators),
/// this is 2–4× faster than the full parser because it avoids allocating
/// `Object::Real` for each numeric operand. Common operators like `m`, `l`, `c`,
/// `re`, `cm`, `rg` are parsed entirely from raw bytes.
pub fn parse_content_stream_paths_only(data: &[u8]) -> Result<Vec<Operator>> {
    let estimated_capacity = data.len() / 20;
    let mut operators = Vec::with_capacity(estimated_capacity.min(100_000));
    visit_paths(data, |op| {
        operators.push(op);
        true
    });
    Ok(operators)
}

/// A shape is visible to the textless-page classifier as soon as the
/// normal path reader would finalize a nonempty path. An XObject may
/// contain arbitrary drawing or clipping operations: in that case use
/// the full resource-aware extractor from the start.
pub(crate) fn paints_path(data: &[u8]) -> Option<bool> {
    let mut current = false;
    let mut result = Some(false);
    visit_paths(data, |op| {
        match op {
            Operator::MoveTo { .. }
            | Operator::LineTo { .. }
            | Operator::CurveTo { .. }
            | Operator::CurveToV { .. }
            | Operator::CurveToY { .. }
            | Operator::Rectangle { .. }
            | Operator::ClosePath => current = true,
            Operator::EndPath => current = false,
            Operator::CloseFillStroke | Operator::CloseFillStrokeEvenOdd => {
                result = Some(true);
                return false;
            }
            Operator::Stroke
            | Operator::Fill
            | Operator::FillEvenOdd
            | Operator::FillStroke
            | Operator::FillStrokeEvenOdd
                if current =>
            {
                result = Some(true);
                return false;
            }
            Operator::Do { .. } => {
                result = None;
                return false;
            }
            _ => {}
        }
        true
    });
    result
}

/// Each callback returns whether to continue reading.
fn visit_paths(data: &[u8], mut visit: impl FnMut(Operator) -> bool) {
    let mut emitted = 0usize;
    macro_rules! emit {
        ($op:expr) => {{
            if !visit($op) {
                return;
            }
            emitted += 1;
        }};
    }
    let len = data.len();
    let mut i: usize = 0;
    let mut operand_start: usize = 0;
    let mut consecutive_errors: usize = 0;
    let mut literals = LiteralRecovery::default();

    loop {
        // Bulk-skip whitespace, digits, dots, signs
        while i < len && BYTE_CLASS[data[i] as usize] == SCAN_SKIP {
            i += 1;
        }
        if i >= len {
            break;
        }
        if emitted >= effective_max_operators() {
            push_operator_cap_warning();
            break;
        }

        match BYTE_CLASS[data[i] as usize] {
            SCAN_ALPHA => {
                let first_byte = data[i];
                let second_is_non_alpha =
                    i + 1 >= len || BYTE_CLASS[data[i + 1] as usize] != SCAN_ALPHA;

                // Fast path: zero-operand single-char operators
                if second_is_non_alpha {
                    let operands = &data[operand_start..i];
                    let op = match first_byte {
                        // Path painting (zero operands)
                        b'S' => Some(Operator::Stroke),
                        b'n' => Some(Operator::EndPath),
                        b'h' => Some(Operator::ClosePath),
                        // Graphics state (zero operands)
                        b'q' => Some(Operator::SaveState),
                        b'Q' => Some(Operator::RestoreState),
                        // Path construction (numeric operands)
                        b'm' => parse_floats::<2>(operands)
                            .map(|f| Operator::MoveTo { x: f[0], y: f[1] }),
                        b'l' => parse_floats::<2>(operands)
                            .map(|f| Operator::LineTo { x: f[0], y: f[1] }),
                        b'c' => parse_floats::<6>(operands).map(|f| Operator::CurveTo {
                            x1: f[0],
                            y1: f[1],
                            x2: f[2],
                            y2: f[3],
                            x3: f[4],
                            y3: f[5],
                        }),
                        b'v' => parse_floats::<4>(operands).map(|f| Operator::CurveToV {
                            x2: f[0],
                            y2: f[1],
                            x3: f[2],
                            y3: f[3],
                        }),
                        b'y' => parse_floats::<4>(operands).map(|f| Operator::CurveToY {
                            x1: f[0],
                            y1: f[1],
                            x3: f[2],
                            y3: f[3],
                        }),
                        // Line style (single numeric operand)
                        b'w' => parse_floats::<1>(operands)
                            .map(|f| Operator::SetLineWidth { width: f[0] }),
                        b'J' => parse_floats::<1>(operands).map(|f| Operator::SetLineCap {
                            cap_style: f[0] as u8,
                        }),
                        b'j' => parse_floats::<1>(operands).map(|f| Operator::SetLineJoin {
                            join_style: f[0] as u8,
                        }),
                        b'M' => parse_floats::<1>(operands)
                            .map(|f| Operator::SetMiterLimit { limit: f[0] }),
                        // Color (single float)
                        b'g' => parse_floats::<1>(operands)
                            .map(|f| Operator::SetFillGray { gray: f[0] }),
                        b'G' => parse_floats::<1>(operands)
                            .map(|f| Operator::SetStrokeGray { gray: f[0] }),
                        // Fill (zero operands) — f and F
                        b'f' | b'F' => Some(Operator::Fill),
                        // Fill+stroke (zero operands)
                        b'B' => Some(Operator::FillStroke),
                        b'b' => Some(Operator::CloseFillStroke),
                        // s = close path + stroke (not a named variant, emit ClosePath + Stroke)
                        b's' => {
                            emit!(Operator::ClosePath);
                            Some(Operator::Stroke)
                        }
                        // Clip (zero operands)
                        b'W' => Some(Operator::ClipNonZero),
                        // Flatness
                        b'i' => {
                            operand_start = i + 1;
                            i += 1;
                            consecutive_errors = 0;
                            continue;
                        }
                        _ => None,
                    };
                    if let Some(op) = op {
                        emit!(op);
                        i += 1;
                        operand_start = i;
                        consecutive_errors = 0;
                        continue;
                    }
                }

                // Multi-char operator: read full name
                let op_start = i;
                while i < len
                    && (data[i].is_ascii_alphanumeric()
                        || data[i] == b'\''
                        || data[i] == b'"'
                        || data[i] == b'*')
                {
                    i += 1;
                }
                let op = &data[op_start..i];

                // Keyword operands
                if op == b"true" || op == b"false" || op == b"null" {
                    consecutive_errors = 0;
                    continue;
                }

                consecutive_errors = 0;
                let operands = &data[operand_start..op_start];

                // Skip BT/ET text blocks
                if op == b"BT" {
                    // Modified by DocTwill: a colour that is set in one goes on to be that of
                    // the paths behind it.
                    let (most, mut goes_on) = (effective_max_operators(), true);
                    let rest = scan_text(&data[i..], |name, operands| {
                        if let Some(op) = lasting_operator(name, operands) {
                            goes_on = goes_on && emitted < most && visit(op);
                            emitted += 1;
                        }
                    });
                    if !goes_on {
                        return;
                    }
                    match rest {
                        Some(rest) => {
                            i = len - rest.len();
                            operand_start = i;
                        }
                        None => break,
                    }
                    continue;
                }

                // Fast-path multi-char operators with numeric operands
                let fast_op =
                    match op {
                        b"cm" => parse_six_floats(operands)
                            .map(|(a, b, c, d, e, f)| Operator::Cm { a, b, c, d, e, f }),
                        b"re" => parse_floats::<4>(operands).map(|f| Operator::Rectangle {
                            x: f[0],
                            y: f[1],
                            width: f[2],
                            height: f[3],
                        }),
                        b"rg" => parse_floats::<3>(operands).map(|f| Operator::SetFillRgb {
                            r: f[0],
                            g: f[1],
                            b: f[2],
                        }),
                        b"RG" => parse_floats::<3>(operands).map(|f| Operator::SetStrokeRgb {
                            r: f[0],
                            g: f[1],
                            b: f[2],
                        }),
                        b"k" => parse_floats::<4>(operands).map(|f| Operator::SetFillCmyk {
                            c: f[0],
                            m: f[1],
                            y: f[2],
                            k: f[3],
                        }),
                        b"K" => parse_floats::<4>(operands).map(|f| Operator::SetStrokeCmyk {
                            c: f[0],
                            m: f[1],
                            y: f[2],
                            k: f[3],
                        }),
                        b"f*" => Some(Operator::FillEvenOdd),
                        b"B*" => Some(Operator::FillStrokeEvenOdd),
                        b"b*" => Some(Operator::CloseFillStrokeEvenOdd),
                        b"W*" => Some(Operator::ClipEvenOdd),
                        // Modified by DocTwill: a colour in a space that the page names
                        b"cs" => {
                            last_name(operands).map(|name| Operator::SetFillColorSpace { name })
                        }
                        b"CS" => {
                            last_name(operands).map(|name| Operator::SetStrokeColorSpace { name })
                        }
                        b"sc" | b"scn" => Some(Operator::SetFillColor {
                            components: all_floats(operands),
                        }),
                        b"SC" | b"SCN" => Some(Operator::SetStrokeColor {
                            components: all_floats(operands),
                        }),
                        // Skip text/shading operators that don't affect paths
                        b"ET" | b"Tc" | b"Tw" | b"Tz" | b"TL" | b"Tf" | b"Tr" | b"Ts" | b"Td"
                        | b"TD" | b"Tm" | b"Tj" | b"TJ" | b"T*" | b"ri" | b"sh" | b"EI" => {
                            operand_start = i;
                            continue;
                        }
                        _ => None,
                    };

                if let Some(op) = fast_op {
                    emit!(op);
                    operand_start = i;
                    continue;
                }

                // Slow path: fall back to full nom parser for complex operators
                // (Do, gs, d, BI/ID/EI, etc.)
                match literals.parse(&data[operand_start..]) {
                    Ok((rest, op)) => {
                        emit!(op);
                        i = len - rest.len();
                        operand_start = i;
                    }
                    Err(_) => {
                        operand_start = i;
                    }
                }
            }

            SCAN_PAREN => match literals.skip(data, i) {
                Some(end) => {
                    i = end;
                    consecutive_errors = 0;
                }
                None => {
                    i += 1;
                    consecutive_errors += 1;
                }
            },
            SCAN_ANGLE => {
                if i + 1 < len && data[i + 1] == b'<' {
                    // Dictionary — skip (shouldn't appear in content streams)
                    i += 2;
                } else {
                    match literals.hex(data, i) {
                        Some(end) => {
                            i = end;
                            consecutive_errors = 0;
                        }
                        None => {
                            i += 1;
                            consecutive_errors += 1;
                        }
                    }
                }
            }
            SCAN_BRACKET => {
                // Array — skip to matching ']'
                i += 1;
                let mut depth = 1u32;
                while i < len && depth > 0 {
                    match data[i] {
                        b'[' => depth += 1,
                        b']' => depth -= 1,
                        b'(' => {
                            if let Some(end) = literals.skip(data, i) {
                                i = end;
                                continue;
                            }
                        }
                        _ => {}
                    }
                    i += 1;
                }
            }
            SCAN_SLASH => {
                // Name token — skip
                i = skip_name_raw(data, i);
            }
            SCAN_PERCENT => {
                // Comment — skip to end of line
                while i < len && data[i] != b'\n' && data[i] != b'\r' {
                    i += 1;
                }
            }
            _ => {
                i += 1;
                consecutive_errors += 1;
                if consecutive_errors >= MAX_CONSECUTIVE_ERRORS {
                    log::warn!(
                        "Content stream had {} consecutive parse errors, bailing out ({} bytes remaining)",
                        MAX_CONSECUTIVE_ERRORS,
                        len - i
                    );
                    break;
                }
            }
        }
    }
}

/// Parse a content stream for text extraction, skipping pure graphics operators.
///
/// This is a performance-optimized variant of [`parse_content_stream`] that
/// avoids constructing `Object` operands for operators that only affect paths,
/// clipping, and non-text graphics state. Inside BT/ET text blocks, parsing is
/// identical to the full parser.
///
/// # Performance
///
/// For graphics-heavy pages (e.g., 1–12 MB of path data), this can be 3–5x
/// faster than full parsing while producing identical text extraction results.
/// The speedup comes from byte-level operand skipping (no `f64` parsing, no
/// heap allocation) and discarding path/clipping operators entirely.
///
/// # Safety limits
///
/// Same as [`parse_content_stream`]: bails out after `MAX_OPERATORS`
/// operators or `MAX_CONSECUTIVE_ERRORS` consecutive parse failures.
#[deprecated(
    since = "0.3.78",
    note = "not equivalent to `parse_and_execute_text_only`, which reconstructs the graphics \
            state around >256KB text regions by a different route; extraction no longer calls \
            this parser"
)]
pub fn parse_content_stream_text_only(data: &[u8]) -> Result<Vec<Operator>> {
    let estimated_capacity = data.len() / 40;
    let mut operators = Vec::with_capacity(estimated_capacity.min(50_000));
    let mut input = data;
    let mut consecutive_errors: usize = 0;
    let mut literals = LiteralRecovery::default();
    let mut inside_text = false;

    while !input.is_empty() {
        if let Ok((rest, _)) = multispace0::<&[u8], nom::error::Error<&[u8]>>.parse(input) {
            input = rest;
        }
        if input.is_empty() {
            break;
        }

        if operators.len() >= effective_max_operators() {
            push_operator_cap_warning();
            break;
        }

        if inside_text {
            // Inside BT/ET: full parse, identical to parse_content_stream
            match literals.parse(input) {
                Ok((rest, op)) => {
                    if matches!(op, Operator::EndText) {
                        inside_text = false;
                    }
                    operators.push(op);
                    input = rest;
                    consecutive_errors = 0;
                }
                Err(error) => {
                    consecutive_errors += 1;
                    if consecutive_errors >= MAX_CONSECUTIVE_ERRORS {
                        log::warn!(
                            "Content stream had {} consecutive parse errors, bailing out ({} bytes remaining)",
                            MAX_CONSECUTIVE_ERRORS,
                            input.len()
                        );
                        break;
                    }
                    input = literals.resume(input, error, &mut consecutive_errors);
                }
            }
        } else {
            // Outside BT/ET: byte-level scan — skip operands and graphics
            // operators using raw index arithmetic (no nom IResult overhead).
            match scan_graphics_region(input, &mut consecutive_errors, &mut literals) {
                ScanResult::EndOfData => break,
                ScanResult::FoundBT { rest } => {
                    operators.push(Operator::BeginText);
                    input = rest;
                    inside_text = true;
                }
                ScanResult::InlineImage { rest } => {
                    match parse_inline_image(rest, |s| literals.operand(s), &literals.pictures) {
                        Ok((rest2, _)) => input = rest2,
                        Err(_) => input = rest,
                    }
                }
                ScanResult::NeedFullParse {
                    operand_start,
                    after_op,
                } => match literals.parse(operand_start) {
                    Ok((rest2, op)) => {
                        operators.push(op);
                        input = rest2;
                    }
                    Err(_) => input = after_op,
                },
                ScanResult::DeferredThenText {
                    deferred_start,
                    trigger_start,
                } => {
                    // Re-parse the deferred q/cm/Q region to emit CTM-affecting ops.
                    // The trigger (BT/BI/Do/etc.) is NOT included — the next iteration
                    // of the outer loop re-enters scan_graphics_region which returns
                    // the trigger via FoundBT / InlineImage / NeedFullParse.
                    let mut remaining = deferred_start;
                    while remaining.len() > trigger_start.len() {
                        match literals.parse(remaining) {
                            Ok((rest2, op)) => {
                                operators.push(op);
                                remaining = rest2;
                            }
                            Err(error) => {
                                remaining = literals.retry(remaining, error);
                            }
                        }
                    }
                    input = trigger_start;
                    consecutive_errors = 0;
                }
                ScanResult::SimpleOp { op, rest } => {
                    operators.push(op);
                    input = rest;
                }
                ScanResult::TooManyErrors { remaining } => {
                    log::warn!(
                        "Content stream had {} consecutive parse errors, bailing out ({} bytes remaining)",
                        MAX_CONSECUTIVE_ERRORS,
                        remaining.len()
                    );
                    break;
                }
            }
        }
    }

    Ok(operators)
}

/// Graphics state snapshot captured at a text position by [`forward_scan_ctm`].
#[derive(Debug)]
struct PrescanState {
    /// Accumulated CTM components (a, b, c, d, e, f).
    ctm: (f32, f32, f32, f32, f32, f32),
    /// Current font name and size from the most recent `Tf` operator, if any.
    font: Option<(String, f32)>,
    text: TextState,
}

/// Modified by DocTwill: the text state that a stream has set so far, without the font. It holds from one text
/// object to the next (ISO 32000-1 §9.3.1): without the leading, all lines after a `T*` stand on one height.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct TextState {
    char_space: Option<f32>,
    word_space: Option<f32>,
    scale: Option<f32>,
    leading: Option<f32>,
    rise: Option<f32>,
    render: Option<f32>,
    /// The width of the lines, also of those around letters.
    line: Option<f32>,
}

impl TextState {
    /// Take over what an operator sets with the numbers before it.
    fn set(&mut self, op: &[u8], numbers: &[f32]) {
        match (op, numbers) {
            (b"Tc", &[.., n]) => self.char_space = Some(n),
            (b"Tw", &[.., n]) => self.word_space = Some(n),
            (b"Tz", &[.., n]) => self.scale = Some(n),
            (b"TL", &[.., n]) => self.leading = Some(n),
            (b"Ts", &[.., n]) => self.rise = Some(n),
            (b"Tr", &[.., n]) => self.render = Some(n),
            (b"w", &[.., n]) => self.line = Some(n),
            (b"TD", &[.., _, y]) => self.leading = Some(-y),
            (b"\"", &[.., word, char]) => {
                (self.word_space, self.char_space) = (Some(word), Some(char));
            }
            _ => {}
        }
    }

    /// The operators that bring a text object into this state.
    fn operators(self) -> impl Iterator<Item = Operator> {
        [
            self.char_space
                .map(|char_space| Operator::Tc { char_space }),
            self.word_space
                .map(|word_space| Operator::Tw { word_space }),
            self.scale.map(|scale| Operator::Tz { scale }),
            self.leading.map(|leading| Operator::TL { leading }),
            self.rise.map(|rise| Operator::Ts { rise }),
            self.render.map(|n| Operator::Tr { render: n as u8 }),
            self.line.map(|width| Operator::SetLineWidth { width }),
        ]
        .into_iter()
        .flatten()
    }
}

/// Last valid numbers before a matrix or font operator. Keep the same
/// recovery as the forward scan, including signs without separators
/// and comments interleaved with the operands.
fn prescan_numbers(data: &[u8]) -> ([f32; 6], usize) {
    let len = data.len();
    let mut i = 0;
    let mut num_buf = [0.; 6];
    let mut num_count = 0;
    while i < len {
        let b = data[i];
        // Parse numeric tokens into the rolling buffer
        if b.is_ascii_digit()
            || b == b'-'
            || b == b'+'
            || (b == b'.' && i + 1 < len && data[i + 1].is_ascii_digit())
        {
            let start = i;
            i += 1;
            while i < len && (data[i].is_ascii_digit() || data[i] == b'.') {
                i += 1;
            }
            if let Ok(val) = std::str::from_utf8(&data[start..i])
                .unwrap_or("")
                .parse::<f32>()
            {
                // Shift buffer left and append
                if num_count < 6 {
                    num_buf[num_count] = val;
                    num_count += 1;
                } else {
                    num_buf.rotate_left(1);
                    num_buf[5] = val;
                }
            }
            continue;
        }

        if b == b'%' {
            while i < len && !matches!(data[i], b'\n' | b'\r') {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    (num_buf, num_count)
}

/// Lightweight forward scan that tracks graphics state across the full content stream.
///
/// Scans the stream recognizing only `q`, `Q`, `cm`, `Tf`, `TD` and the text state operators, skipping
/// all path, color, and other text operators. Records the accumulated CTM, font and text state
/// at each position in `text_positions`.
///
/// This is much cheaper than full parsing. Only these operators
/// consume numeric operands here, so leave curve coordinates unparsed.
///
/// # Arguments
///
/// * `data` - Raw content stream bytes
/// * `text_positions` - Byte offsets of BT/Do operators to record state at
///
/// # Returns
///
/// One [`PrescanState`] per entry in `text_positions` (same order).
/// Returns `None` if the scan encounters unrecoverable problems.
fn forward_scan_ctm(data: &[u8], text_positions: &[usize]) -> Option<Vec<PrescanState>> {
    use crate::content::graphics_state::{Matrix, Saved};

    if text_positions.is_empty() {
        return Some(Vec::new());
    }

    // Font tracking: store (name, size) pairs in a table, reference by index
    // in `saved` to avoid String cloning on every q/Q.
    let mut font_table: Vec<(String, f32)> = Vec::new();
    let mut current_font_idx: Option<usize> = None;
    let mut saved = Saved::default();
    let mut ctm = Matrix::identity();
    let mut text = TextState::default();

    let mut operand_start = 0;
    // The numbers of a `"` stand before its string.
    let mut before_string = 0..0;

    // Track last name operand for Tf (font name like /F1)
    let mut last_name = None;

    // Sort positions so we can walk forward and match them in order
    let mut sorted_positions: Vec<(usize, usize)> =
        text_positions.iter().copied().enumerate().collect();
    sorted_positions.sort_by_key(|&(_, pos)| pos);
    let mut next_tp_idx = 0;

    // Results in original order
    let mut results: Vec<PrescanState> = (0..text_positions.len())
        .map(|_| PrescanState {
            ctm: (0.0, 0.0, 0.0, 0.0, 0.0, 0.0),
            font: None,
            text,
        })
        .collect();

    let len = data.len();
    let mut i = 0;

    while i < len {
        // Record state at any text positions we've passed
        while next_tp_idx < sorted_positions.len() && sorted_positions[next_tp_idx].1 <= i {
            let (orig_idx, _) = sorted_positions[next_tp_idx];
            results[orig_idx] = PrescanState {
                ctm: (ctm.a, ctm.b, ctm.c, ctm.d, ctm.e, ctm.f),
                font: current_font_idx.map(|idx| font_table[idx].clone()),
                text,
            };
            next_tp_idx += 1;
        }

        if next_tp_idx >= sorted_positions.len() {
            break; // All text positions recorded
        }

        let b = data[i];

        if BYTE_CLASS[b as usize] == SCAN_SKIP {
            // No graphics state changes until an operator. Positions
            // within this run share the state recorded at its end.
            i += 1;
            while i < len && BYTE_CLASS[data[i] as usize] == SCAN_SKIP {
                i += 1;
            }
            continue;
        }

        // Operator detection
        if b.is_ascii_alphabetic() {
            let op_start = i;
            i += 1;
            while i < len
                && (data[i].is_ascii_alphabetic()
                    || data[i] == b'*'
                    || data[i] == b'\''
                    || data[i] == b'"')
            {
                i += 1;
            }
            let op = &data[op_start..i];
            let operands = &data[operand_start..op_start];
            operand_start = i;

            match op {
                b"BI" => {
                    // Inline image (§8.9.7). Its bytes can hold q, Q or
                    // cm by chance, so skip the whole of it.
                    let head = &data[i..len.min(i + 4096)];
                    let entries = memchr::memmem::find_iter(head, b"ID").find(|&at| {
                        let alone = |b: Option<&u8>| b.is_some_and(|b| is_whitespace(*b));
                        alone(head.get(at + 2))
                            && at
                                .checked_sub(1)
                                .is_some_and(|before| is_whitespace_or_delimiter(head[before]))
                    });
                    i = inline_data(data, i..i + entries.unwrap_or(0))
                        .map_or(len, |found| found.after);
                    operand_start = i;
                    continue;
                }
                b"q" => {
                    // The parser of the whole stream knows how to stop.
                    if saved.is_full() {
                        return None;
                    }
                    saved.compare_and_save(&(ctm, current_font_idx, text));
                }
                b"Q" => {
                    if let Some(state) = saved.restore() {
                        (ctm, current_font_idx, text) = state;
                    }
                }
                b"cm" => {
                    if let ([a, b, c, d, e, f], 6) = prescan_numbers(operands) {
                        let new_ctm = Matrix { a, b, c, d, e, f };
                        ctm = new_ctm.multiply(&ctm);
                    }
                }
                b"Tf" => {
                    // Font set: last_name has font name, last num has size
                    let (num_buf, num_count) = prescan_numbers(operands);
                    if num_count >= 1 {
                        let size = num_buf[num_count - 1];
                        if let Some(name) = last_name {
                            let idx = font_table.len();
                            font_table.push((name_text(name), size));
                            current_font_idx = Some(idx);
                        }
                    }
                    last_name = None;
                }
                b"Tc" | b"Tw" | b"Tz" | b"TL" | b"Ts" | b"Tr" | b"TD" | b"w" => {
                    let (numbers, count) = prescan_numbers(operands);
                    text.set(op, &numbers[..count]);
                }
                _ => {}
            }
            continue;
        }
        if b == b'"' {
            let (numbers, count) = prescan_numbers(&data[before_string.clone()]);
            text.set(b"\"", &numbers[..count]);
            i += 1;
            operand_start = i;
            continue;
        }

        // Skip string literals to avoid false matches
        if b == b'(' {
            before_string = operand_start..i;
            i += 1;
            let mut depth = 1u32;
            while i < len && depth > 0 {
                match data[i] {
                    b'\\' => i += 1, // skip escaped char
                    b'(' => depth += 1,
                    b')' => depth -= 1,
                    _ => {}
                }
                i += 1;
            }
            operand_start = i;
            continue;
        }
        if b == b'<' {
            if i + 1 < len && data[i + 1] == b'<' {
                // Dict << >> — skip to matching >>
                i += 2;
                let mut depth = 1u32;
                while i + 1 < len && depth > 0 {
                    if data[i] == b'<' && data[i + 1] == b'<' {
                        depth += 1;
                        i += 2;
                    } else if data[i] == b'>' && data[i + 1] == b'>' {
                        depth -= 1;
                        i += 2;
                    } else {
                        i += 1;
                    }
                }
            } else {
                // Hex string <...>
                before_string = operand_start..i;
                i += 1;
                while i < len && data[i] != b'>' {
                    i += 1;
                }
                if i < len {
                    i += 1;
                }
            }
            operand_start = i;
            continue;
        }

        // Names (/Foo) — track for Tf font name
        if b == b'/' {
            let name_start = i + 1;
            i += 1;
            while i < len
                && !data[i].is_ascii_whitespace()
                && !matches!(
                    data[i],
                    b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
                )
            {
                i += 1;
            }
            last_name = Some(&data[name_start..i]);
            operand_start = i;
            continue;
        }
        if b == b'%' {
            // Comment — skip to end of line
            while i < len && data[i] != b'\n' && data[i] != b'\r' {
                i += 1;
            }
            continue;
        }

        i += 1;
    }

    // Record state for any remaining text positions
    while next_tp_idx < sorted_positions.len() {
        let (orig_idx, _) = sorted_positions[next_tp_idx];
        results[orig_idx] = PrescanState {
            ctm: (ctm.a, ctm.b, ctm.c, ctm.d, ctm.e, ctm.f),
            font: current_font_idx.map(|idx| font_table[idx].clone()),
            text,
        };
        next_tp_idx += 1;
    }

    Some(results)
}

/// Result of pre-scanning a content stream for text regions.
#[derive(Debug)]
enum PrescanResult {
    /// No text operators in the stream.
    Empty,
    /// Text regions found with complete CTM context from backward scan alone.
    Regions(Vec<(usize, usize)>),
    /// Text regions with graphics state from a forward CTM scan.
    ///
    /// Used when the backward scan hit the 4KB limit for at least one BT,
    /// meaning outer CTM context may be missing. Each region is paired with
    /// the full graphics state at its BT/Do position.
    RegionsWithCtm {
        regions: Vec<(usize, usize)>,
        /// One entry per region, in the same order as `regions`.
        region_states: Vec<PrescanState>,
    },
}

/// SIMD-accelerated pre-scan to identify text-bearing regions in a content stream.
///
/// Finds the BT/Do operators, then for each one determines the region
/// boundaries and required graphics state. When the backward scan can capture
/// all enclosing `q`/`cm` context within 4KB, returns [`PrescanResult::Regions`].
/// Otherwise, runs a lightweight forward CTM scan to capture the full graphics
/// state and returns [`PrescanResult::RegionsWithCtm`].
///
/// # Arguments
///
/// * `data` - Raw content stream bytes
///
/// # Returns
///
/// Returns `None` if the forward scan fails, signaling the caller to fall back
/// to full stream parsing.
fn prescan_text_regions(data: &[u8]) -> Option<(PrescanResult, Vec<Mark>)> {
    let TextObjects {
        starts: text_positions,
        ends,
        marks,
    } = text_objects(data)?;
    if text_positions.is_empty() {
        return Some((PrescanResult::Empty, marks));
    }

    // `Do` dominating `BT` means chart/figure graphics whose regions would
    // merge across the whole stream, defeating the pre-scan. Give up and let
    // the caller parse the stream in full: the invocations cannot simply be
    // dropped, because a Form XObject is where a page's text lives whenever a
    // producer draws through re-used blocks — a CAD sheet keeps its schedules,
    // notes and title block there, and discarding those positions reports the
    // page as having no text regions at all.
    let bt_count = text_positions.iter().filter(|&&p| data[p] == b'B').count();
    let do_count = text_positions.len() - bt_count;
    if do_count > 50 && do_count > bt_count * 10 {
        return None;
    }

    // For each text position, scan backwards to find the nearest unmatched 'q'
    // to capture CTM state (cm operators between q and BT/Do).
    let mut regions: Vec<(usize, usize)> = Vec::new();
    // A position beyond the backward window always forces the forward
    // scan. Its regions replace all the backward ones, so don't spend a
    // full window per text object computing regions we'll discard.
    const BACKTRACK: usize = 4096;
    let mut needs_forward_ctm = text_positions.last().is_some_and(|&p| p > BACKTRACK);

    for (&tp, &region_end) in text_positions.iter().zip(&ends) {
        if needs_forward_ctm {
            break;
        }
        // Find region start: scan backwards for unmatched q
        let (region_start, hit_limit) = find_region_start(data, tp, BACKTRACK);

        if hit_limit {
            needs_forward_ctm = true;
        }

        regions.push((region_start, region_end));
    }

    // Merge overlapping/adjacent regions
    if needs_forward_ctm {
        // At least one BT was too far from the start of the stream for the
        // backward scan to capture all enclosing CTM context. Run a lightweight
        // forward scan to get the full graphics state at each BT/Do position.
        //
        // Each region is extended back over a preceding BDC/BMC and forward
        // over the following EMC, so marked-content operators survive in
        // tagged PDFs. That extension makes the region start EARLIER than the
        // BT/Do it was found from, which constrains the injected state in two
        // ways — both of them defects when ignored, and both routinely hit by
        // CAD/plan-sheet streams, which are one long line of `cm`-scaled
        // marked-content blocks:
        //
        //  * The state must be the one in force at the REGION START, not at
        //    the BT. Anything between the two (typically `q`/`cm` inside the
        //    marked-content block) is replayed when the region is parsed, so
        //    taking the state at the BT applies those operators twice — an
        //    AutoCAD sheet drawn at `0.12` scale inside an `8.3333333` block
        //    lands its text ~69x off, outside the MediaBox, where the
        //    off-page filter then drops it.
        //
        //  * The extension must not swallow an unbalanced `Q`. The region is
        //    wrapped in SaveState/RestoreState, so a restore with no matching
        //    save inside the region pops THAT save and discards the injected
        //    state entirely. When the window carries one, keep the region
        //    starting at the BT/Do and give up the marked-content context
        //    rather than the geometry.
        let region_starts: Vec<usize> = text_positions
            .iter()
            .map(|&tp| {
                let mc = find_preceding_marked_content(&marks, tp);
                let start = if has_unbalanced_restore(data, mc, tp) {
                    tp
                } else {
                    mc
                };
                // A `Do` region must contain the XObject NAME as well as the
                // operator: `region_end` is `tp + 2`, which covers only the
                // `Do` token, so the operand can only come from the start. It
                // normally does, because the marked-content extension reaches
                // back past it — but a producer that emits `... cm /Fm0 Do Q`
                // with no enclosing BDC/BMC leaves `start == tp`, and the
                // region replays a bare `Do` with an empty operand stack. The
                // form is then never invoked and every glyph it draws is lost.
                // Widening to the operand costs nothing when the extension
                // already covered it.
                if data[tp] != b'B' && start >= tp {
                    find_name_operand_start(data, tp)
                } else {
                    start
                }
            })
            .collect();

        // The forward scan also tracks font state, so BT blocks that inherit
        // a font from a prior scope get the correct Tf injected.
        let states = forward_scan_ctm(data, &region_starts)?;

        let mut ctm_regions: Vec<(usize, usize)> = Vec::new();
        for ((&tp, &region_start), &end) in text_positions.iter().zip(&region_starts).zip(&ends) {
            let region_end = if data[tp] == b'B' {
                find_following_emc(&marks, end)
            } else {
                end
            };
            ctm_regions.push((region_start, region_end));
        }

        // Merge overlapping regions and track which state goes with each.
        let mut indexed: Vec<_> = ctm_regions.into_iter().zip(states).zip(ends).collect();
        indexed.sort_by_key(|&((r, _), _)| r.0);

        let mut merged: Vec<(usize, usize)> = Vec::new();
        let mut merged_states: Vec<PrescanState> = Vec::new();
        // Of the last region: where its last text object ends, how far its
        // saves and restores were followed, and the saves that are open there.
        let (mut closed, mut followed, mut saves) = (0, 0, 0);

        for ((r, state), end) in indexed {
            if let Some(last) = merged.last_mut() {
                if r.0 <= last.1 {
                    // Modified by DocTwill: a `Q` between two texts can end
                    // the matrix of the first one, which was set before the
                    // region. The region drops it, and the second text would
                    // stand in both matrices, often outside the page.
                    if r.0 < closed || follow_saves(&data[followed..r.0], &mut saves) {
                        last.1 = last.1.max(r.1);
                        (closed, followed) = (closed.max(end), r.0);
                        continue; // Merged — keep the state from the first region
                    }
                    last.1 = r.0;
                }
            }
            merged.push(r);
            merged_states.push(state);
            (closed, followed, saves) = (end, r.0, 0);
        }

        let result = PrescanResult::RegionsWithCtm {
            regions: merged,
            region_states: merged_states,
        };
        return Some((result, marks));
    }

    regions.sort_unstable_by_key(|r| r.0);
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for r in regions {
        if let Some(last) = merged.last_mut() {
            if r.0 <= last.1 {
                last.1 = last.1.max(r.1);
                continue;
            }
        }
        merged.push(r);
    }

    Some((PrescanResult::Regions(merged), marks))
}

/// Scan backwards from `pos` to find the start of the graphics state context.
///
/// Looks for the nearest unmatched `q` operator within a 4KB window,
/// handling nested `q`/`Q` pairs.
///
/// # Arguments
///
/// * `data` - Full content stream bytes
/// * `pos` - Byte offset to scan backwards from (typically a BT/Do position)
///
/// # Returns
///
/// `(offset, hit_limit)` where `offset` is the position of the nearest
/// unmatched `q` (or `pos` if none found), and `hit_limit` is true if the
/// 4KB scan window didn't reach the beginning of the data. When `hit_limit`
/// is true, there may be additional enclosing `q`/`cm` operators beyond
/// the window that affect the CTM.
fn find_region_start(data: &[u8], pos: usize, window: usize) -> (usize, bool) {
    // Simple backward scan: find the nearest line that starts with 'q' or
    // the beginning of data. We limit backward scan to 4KB for performance.
    let scan_start = pos.saturating_sub(window);
    let region = &data[scan_start..pos];

    // Find the last unmatched q by tracking Q/q balance backwards
    let mut q_depth: i32 = 0;
    let mut best_q_pos = pos; // Default: start from text position itself
                              // A `cm` operator encountered while `q_depth == 0` sits outside any
                              // enclosing `q`/`Q` bracket this scan can see — a common CAD-exporter
                              // pattern is a single top-level `cm` right at the start of the stream
                              // (no `q` at all) establishing a scale/offset for everything after it.
                              // This function only tracks `q`/`Q`, so on its own it would report
                              // `best_q_pos == pos` (nothing found) and, if the scan also reached
                              // byte 0, `hit_limit == false` — silently discarding that transform.
    let mut saw_top_level_cm = false;
    let mut i = region.len();

    while i > 0 {
        i -= 1;
        let b = region[i];

        // Look for 'q' or 'Q' at operator boundaries
        if b == b'q' || b == b'Q' {
            let abs_pos = scan_start + i;
            // Verify it's a standalone operator (boundary check)
            let before_ok = i == 0 || {
                let prev = region[i - 1];
                prev.is_ascii_whitespace() || matches!(prev, b')' | b'>' | b']')
            };
            let after_ok = i + 1 >= region.len() || {
                let next = region[i + 1];
                next.is_ascii_whitespace()
                    || matches!(next, b'(' | b'<' | b'[' | b'/' | b'%')
                    || next.is_ascii_digit()
                    || next == b'-'
                    || next == b'.'
            };

            if before_ok && after_ok {
                if b == b'Q' {
                    q_depth += 1;
                } else {
                    // 'q'
                    if q_depth > 0 {
                        q_depth -= 1;
                    } else {
                        // Unmatched q — this is our region start
                        best_q_pos = abs_pos;
                        break;
                    }
                }
            }
        } else if b == b'm' && i > 0 && region[i - 1] == b'c' && q_depth == 0 {
            // Look for a standalone 'cm' operator (2-byte token) at
            // q_depth == 0 — i.e. not nested inside an already-matched
            // (skipped-over) q/Q pair.
            let tok_start = i - 1;
            let before_ok = tok_start == 0 || {
                let prev = region[tok_start - 1];
                prev.is_ascii_whitespace() || matches!(prev, b')' | b'>' | b']')
            };
            let after_ok = i + 1 >= region.len() || {
                let next = region[i + 1];
                next.is_ascii_whitespace() || next == b'%'
            };
            if before_ok && after_ok {
                saw_top_level_cm = true;
            }
        }
    }

    // We can only guarantee complete CTM context if we scanned all the way
    // to the beginning of the data. Even if we found an unmatched 'q' within
    // 4KB, there may be additional enclosing q/cm operators before the scan
    // window that establish scaling transforms we're missing. A top-level
    // `cm` visible in the scanned window but outside any `q`/`Q` this
    // function tracks needs the same fallback, even when the scan reached
    // byte 0 of the stream.
    let hit_limit = scan_start > 0 || saw_top_level_cm;
    (best_q_pos, hit_limit)
}

/// Where the last `BDC` or `BMC` within 256 bytes before `pos` begins with its operands, otherwise `pos`.
/// What stands between the two, such as a colour, is read with the text.
fn find_preceding_marked_content(marks: &[Mark], pos: usize) -> usize {
    let before = marks.partition_point(|mark| mark.at.end <= pos);
    let mut near = marks[..before]
        .iter()
        .rev()
        .take_while(|mark| pos - mark.at.end < 256);
    near.find(|mark| mark.opens)
        .map_or(pos, |mark| mark.at.start)
}

/// Start of the `/Name` operand immediately preceding the operator at `pos`.
///
/// Walks back over inter-token whitespace and then over one regular-character
/// run, returning the index of its leading `/`. Falls back to `pos` when the
/// preceding token is not a name, so a malformed stream cannot widen a region
/// arbitrarily.
fn find_name_operand_start(data: &[u8], pos: usize) -> usize {
    // A name begins at its solidus, which also ends the token before it
    // (ISO 32000-1 §7.2.2): Adobe writes `0 TL/Fm0 Do`.
    fn is_regular(b: u8) -> bool {
        !b.is_ascii_whitespace()
            && !matches!(
                b,
                b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
            )
    }
    let mut i = pos;
    while i > 0 && data[i - 1].is_ascii_whitespace() {
        i -= 1;
    }
    while i > 0 && is_regular(data[i - 1]) {
        i -= 1;
    }
    if i > 0 && data[i - 1] == b'/' {
        i - 1
    } else {
        pos
    }
}

/// Whether `data[start..end]` contains a `Q` with no matching `q` before it.
///
/// Such a restore would pop the SaveState that wraps an injected pre-scan
/// region, so a region containing one cannot carry injected graphics state.
/// Errs toward `true`: a `q`/`Q` appearing inside a string operand is counted
/// as an operator, which at worst costs the region its marked-content context.
fn has_unbalanced_restore(data: &[u8], start: usize, end: usize) -> bool {
    fn is_delim(b: u8) -> bool {
        b.is_ascii_whitespace()
            || matches!(
                b,
                b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
            )
    }
    let end = end.min(data.len());
    let mut depth: i32 = 0;
    for i in start..end {
        if !matches!(data[i], b'q' | b'Q') {
            continue;
        }
        let before_ok = i == 0 || is_delim(data[i - 1]);
        let after_ok = i + 1 >= data.len() || is_delim(data[i + 1]);
        if !before_ok || !after_ok {
            continue;
        }
        if data[i] == b'q' {
            depth += 1;
        } else {
            depth -= 1;
            if depth < 0 {
                return true;
            }
        }
    }
    false
}

/// Follow the saved states through a part of a stream, from the number of
/// those open before it to those open after it. False at a `Q` without a `q`.
fn follow_saves(data: &[u8], saves: &mut usize) -> bool {
    let mut scan = Scan::new(data);
    while let Some((operator, _)) = scan.next() {
        match operator {
            b"q" => *saves += 1,
            b"Q" if *saves == 0 => return false,
            b"Q" => *saves -= 1,
            _ => {}
        }
    }
    true
}

/// Where the first `EMC` within 256 bytes behind `pos` ends, otherwise `pos`.
fn find_following_emc(marks: &[Mark], pos: usize) -> usize {
    let behind = marks.partition_point(|mark| mark.at.end <= pos);
    let mut near = marks[behind..]
        .iter()
        .take_while(|mark| mark.at.end - pos <= 256);
    near.find(|mark| !mark.opens)
        .map_or(pos, |mark| mark.at.end)
}

/// What [`text_objects`] finds in a stream.
struct TextObjects {
    /// Where the text objects begin, and the operators that draw a form.
    starts: Vec<usize>,
    /// Where each of them ends.
    ends: Vec<usize>,
    marks: Vec<Mark>,
}

/// An operator that opens or closes marked content, with its operands.
#[derive(Debug, Clone)]
struct Mark {
    at: Range<usize>,
    opens: bool,
}

/// Where the text objects of a stream begin and end, from each `BT` to behind
/// its `ET`, the operators that draw a form, and the marks. The same letters in
/// a string, a name, a comment or a picture are no operators. `None` if a string
/// or a picture has no end, so that the page is read in full, as a short one is.
fn text_objects(data: &[u8]) -> Option<TextObjects> {
    let (mut starts, mut ends, mut marks) = (Vec::new(), Vec::new(), Vec::new());
    let mut scan = Scan::new(data);
    while let Some((operator, operands)) = scan.next() {
        // Text objects do not nest: each has an end before the next begins.
        let inside = starts.len() > ends.len();
        match operator {
            b"BT" if !inside => starts.push(operands.end),
            b"ET" if inside => ends.push(scan.at),
            b"Do" if !inside => {
                starts.push(operands.end);
                ends.push(scan.at);
            }
            b"BDC" | b"BMC" | b"EMC" => marks.push(Mark {
                at: operands.start..scan.at,
                opens: operator[0] == b'B',
            }),
            _ => {}
        }
    }
    ends.resize(starts.len(), data.len());
    let found = TextObjects {
        starts,
        ends,
        marks,
    };
    (!scan.is_broken()).then_some(found)
}

/// Modified by DocTwill: the marks of a stream of which only the parts with text are read. A mark holds as far as
/// its `EMC` (ISO 32000-1 §14.6), however many drawings stand between the two. It can say that a text is a heading,
/// that it belongs to a layer, or what it reads.
struct Marks<'a> {
    data: &'a [u8],
    /// Those that are not passed yet.
    rest: &'a [Mark],
    /// How many are open.
    open: usize,
}

impl<'a> Marks<'a> {
    /// The next one that ends before a place.
    fn next(&mut self, to: usize) -> Option<&'a Mark> {
        let (mark, rest) = self.rest.split_first()?;
        (mark.at.end <= to).then(|| {
            self.rest = rest;
            mark
        })
    }

    /// Go on to the start of a part with text, and give `handler` the marks before it. Those that close again
    /// before it hold for no text.
    fn skip_to<F>(&mut self, to: usize, handler: &mut F) -> Result<()>
    where
        F: FnMut(Operator) -> Result<()>,
    {
        let mut opened = Vec::new();
        while let Some(mark) = self.next(to) {
            if mark.opens {
                opened.push(mark.at.clone());
            } else if opened.pop().is_none() && self.open > 0 {
                self.open -= 1;
                handler(Operator::EndMarkedContent)?;
            }
        }
        self.open += opened.len();
        for at in opened {
            handler(match LiteralRecovery::default().parse(&self.data[at]) {
                Ok((
                    _,
                    op @ (Operator::BeginMarkedContent { .. }
                    | Operator::BeginMarkedContentDict { .. }),
                )) => op,
                // Its operands are damaged, and its `EMC` still comes.
                _ => Operator::BeginMarkedContent { tag: String::new() },
            })?;
        }
        Ok(())
    }

    /// Go on to the end of a part that is read, and say how many marks it leaves open.
    fn read_to(&mut self, to: usize) -> usize {
        let mut opened = 0;
        while let Some(mark) = self.next(to) {
            match (mark.opens, opened) {
                (true, _) => opened += 1,
                (false, 0) => self.open = self.open.saturating_sub(1),
                (false, _) => opened -= 1,
            }
        }
        self.open += opened;
        opened
    }
}

/// Streaming text-only parser: parse operators and call handler immediately.
///
/// Each operator is passed to `handler` as soon as it's parsed, eliminating the
/// intermediate operator vector (which can be 16MB+ for graphics-heavy pages).
///
/// Not equivalent to [`parse_content_stream_text_only`]: for streams over 256KB
/// this parser prescans for text regions and reconstructs the graphics state
/// around each one by injecting synthetic `q`/`cm`/`Tf`/`Q` operators and the
/// marks that are open there, while the
/// vec-building parser walks the whole stream sequentially. The two can emit the
/// same text operators and still leave the handler with a different CTM, and
/// they truncate differently on hostile bytes between text regions. Extraction
/// must route every mode through this parser (see
/// `TextExtractor::run_content_stream`).
pub fn parse_and_execute_text_only<F>(data: &[u8], handler: F) -> Result<()>
where
    F: FnMut(Operator) -> Result<()>,
{
    execute_with_recovery(data, handler).map(|_| ())
}

/// Of a longer stream only the parts with text are read.
pub(crate) const LONG_STREAM: usize = 256 * 1024;

/// Return what was left out, also in a nested form or in one of the
/// independently parsed text regions.
pub(crate) fn execute_with_recovery<F>(data: &[u8], mut handler: F) -> Result<Lost>
where
    F: FnMut(Operator) -> Result<()>,
{
    // For large streams (>256KB), use SIMD pre-scan to identify text regions.
    // This avoids byte-by-byte scanning of megabytes of path/color operators.
    if data.len() > LONG_STREAM {
        if let Some((result, marks)) = prescan_text_regions(data) {
            let mut lost = Lost::default();
            let mut marks = Marks {
                data,
                rest: &marks,
                open: 0,
            };
            match result {
                PrescanResult::Empty => return Ok(lost),
                PrescanResult::Regions(regions) => {
                    for (start, end) in regions {
                        marks.skip_to(start, &mut handler)?;
                        let open = marks.read_to(end);
                        lost |=
                            parse_region_text_only(&data[start..end], &mut handler, false, open)?;
                    }
                }
                PrescanResult::RegionsWithCtm {
                    regions,
                    region_states,
                } => {
                    // Inject the correct graphics state before each BT region.
                    // Each region is wrapped in SaveState/RestoreState so state
                    // from one region doesn't leak into the next.
                    for (i, (start, end)) in regions.iter().enumerate() {
                        marks.skip_to(*start, &mut handler)?;
                        let open = marks.read_to(*end);
                        let state = &region_states[i];
                        let (a, b, c, d, e, f) = state.ctm;
                        handler(Operator::SaveState)?;
                        handler(Operator::Cm { a, b, c, d, e, f })?;
                        // Inject font state if the forward scan tracked one.
                        // This handles BT blocks that inherit Tf from a prior
                        // scope instead of setting their own.
                        if let Some((ref font_name, font_size)) = state.font {
                            handler(Operator::Tf {
                                font: font_name.clone(),
                                size: font_size,
                            })?;
                        }
                        for op in state.text.operators() {
                            handler(op)?;
                        }
                        lost |=
                            parse_region_text_only(&data[*start..*end], &mut handler, true, open)?;
                        handler(Operator::RestoreState)?;
                    }
                }
            }
            for _ in 0..marks.open {
                handler(Operator::EndMarkedContent)?;
            }
            return Ok(lost);
        }
        // Fallback: pre-scan inconclusive, use full scan below
    }

    let mut input = data;
    let mut consecutive_errors: usize = 0;
    let mut literals = LiteralRecovery::default();
    let mut lost = Lost::default();
    let mut inside_text = false;
    let mut op_count: usize = 0;

    while !input.is_empty() {
        // Skip leading whitespace (inline — both fast parser and scan_graphics
        // also handle whitespace, but this covers the initial entry and error
        // recovery paths without nom overhead).
        while !input.is_empty() && input[0].is_ascii_whitespace() {
            input = &input[1..];
        }
        if input.is_empty() {
            break;
        }

        if op_count >= effective_max_operators() {
            push_operator_cap_warning();
            lost.rest = true;
            break;
        }

        if inside_text {
            // Try fast path first (3-5x faster for common text operators)
            if let Some((rest, op)) = literals.fast(input) {
                if matches!(op, Operator::EndText) {
                    inside_text = false;
                }
                handler(op)?;
                op_count += 1;
                input = rest;
                consecutive_errors = 0;
            } else {
                // Fall back to generic nom-based parser
                match literals.parse(input) {
                    Ok((rest, op)) => {
                        if matches!(op, Operator::EndText) {
                            inside_text = false;
                        }
                        handler(op)?;
                        op_count += 1;
                        input = rest;
                        consecutive_errors = 0;
                    }
                    Err(error) => {
                        consecutive_errors += 1;
                        if consecutive_errors >= MAX_CONSECUTIVE_ERRORS {
                            log::warn!(
                                "Content stream had {} consecutive parse errors, bailing out ({} bytes remaining)",
                                MAX_CONSECUTIVE_ERRORS,
                                input.len()
                            );
                            break;
                        }
                        input = literals.resume(input, error, &mut consecutive_errors);
                    }
                }
            }
        } else {
            match scan_graphics_region(input, &mut consecutive_errors, &mut literals) {
                ScanResult::EndOfData => break,
                ScanResult::FoundBT { rest } => {
                    handler(Operator::BeginText)?;
                    op_count += 1;
                    input = rest;
                    inside_text = true;
                }
                ScanResult::InlineImage { rest } => {
                    match parse_inline_image(rest, |s| literals.operand(s), &literals.pictures) {
                        Ok((rest2, _)) => input = rest2,
                        Err(_) => input = rest,
                    }
                }
                ScanResult::NeedFullParse {
                    operand_start,
                    after_op,
                } => match literals.parse(operand_start) {
                    Ok((rest2, op)) => {
                        handler(op)?;
                        op_count += 1;
                        input = rest2;
                    }
                    Err(_) => input = after_op,
                },
                ScanResult::DeferredThenText {
                    deferred_start,
                    trigger_start,
                } => {
                    let mut remaining = deferred_start;
                    while remaining.len() > trigger_start.len() {
                        match literals.parse(remaining) {
                            Ok((rest2, op)) => {
                                handler(op)?;
                                op_count += 1;
                                remaining = rest2;
                            }
                            Err(error) => {
                                remaining = literals.retry(remaining, error);
                            }
                        }
                    }
                    input = trigger_start;
                    consecutive_errors = 0;
                }
                ScanResult::SimpleOp { op, rest } => {
                    handler(op)?;
                    op_count += 1;
                    input = rest;
                }
                ScanResult::TooManyErrors { remaining } => {
                    log::warn!(
                        "Content stream had {} consecutive parse errors, bailing out ({} bytes remaining)",
                        MAX_CONSECUTIVE_ERRORS,
                        remaining.len()
                    );
                    break;
                }
            }
        }
    }

    lost.operand = literals.incomplete;
    Ok(lost)
}

/// Parse a sub-region of a content stream for text operators.
/// Used by the pre-scan path to parse only identified text-bearing regions.
///
/// Each region is bracketed in `SaveState`/`RestoreState` by the caller, and
/// CTM/font state is injected fresh per region. A mark that a region opens
/// (BDC/BMC) can close (EMC) behind it, and [`Marks`] counted those: `open`.
/// More of them stay open if a damaged region ends before its last operator.
/// They would hold for all text behind it, so they are closed here.
fn parse_region_text_only<F>(
    data: &[u8],
    handler: &mut F,
    bracketed: bool,
    open: usize,
) -> Result<Lost>
where
    F: FnMut(Operator) -> Result<()>,
{
    let mut input = data;
    let mut consecutive_errors: usize = 0;
    let mut literals = LiteralRecovery::default();
    let mut lost = Lost::default();
    let mut inside_text = false;
    let mut op_count: usize = 0;
    let mut mc_depth: usize = 0;
    let mut q_depth: u32 = 0;
    let mut call = |op: Operator, handler: &mut F| -> Result<()> {
        match &op {
            Operator::BeginMarkedContent { .. } | Operator::BeginMarkedContentDict { .. } => {
                mc_depth += 1;
            }
            Operator::EndMarkedContent => {
                mc_depth = mc_depth.saturating_sub(1);
            }
            Operator::SaveState if bracketed => {
                q_depth += 1;
            }
            Operator::RestoreState if bracketed => {
                if q_depth == 0 {
                    // A `Q` whose `q` lies OUTSIDE this region. The caller
                    // wrapped the region in its own SaveState/RestoreState so
                    // that one region's state cannot leak into the next;
                    // forwarding this would pop that injected save instead,
                    // and every later region would then inherit this region's
                    // CTM. The `q` it was meant to match was never replayed,
                    // so there is nothing here for it to close: drop it.
                    return Ok(());
                }
                q_depth -= 1;
            }
            _ => {}
        }
        handler(op)
    };

    while !input.is_empty() {
        while !input.is_empty() && input[0].is_ascii_whitespace() {
            input = &input[1..];
        }
        if input.is_empty() {
            break;
        }

        if op_count >= effective_max_operators() {
            lost.rest = true;
            break;
        }

        if inside_text {
            if let Some((rest, op)) = literals.fast(input) {
                if matches!(op, Operator::EndText) {
                    inside_text = false;
                }
                call(op, handler)?;
                op_count += 1;
                input = rest;
                consecutive_errors = 0;
            } else {
                match literals.parse(input) {
                    Ok((rest, op)) => {
                        if matches!(op, Operator::EndText) {
                            inside_text = false;
                        }
                        call(op, handler)?;
                        op_count += 1;
                        input = rest;
                        consecutive_errors = 0;
                    }
                    Err(error) => {
                        consecutive_errors += 1;
                        if consecutive_errors >= MAX_CONSECUTIVE_ERRORS {
                            break;
                        }
                        input = literals.resume(input, error, &mut consecutive_errors);
                    }
                }
            }
        } else {
            match scan_graphics_region(input, &mut consecutive_errors, &mut literals) {
                ScanResult::EndOfData => break,
                ScanResult::FoundBT { rest } => {
                    call(Operator::BeginText, handler)?;
                    op_count += 1;
                    input = rest;
                    inside_text = true;
                }
                ScanResult::InlineImage { rest } => {
                    match parse_inline_image(rest, |s| literals.operand(s), &literals.pictures) {
                        Ok((rest2, _)) => input = rest2,
                        Err(_) => input = rest,
                    }
                }
                ScanResult::NeedFullParse {
                    operand_start,
                    after_op,
                } => match literals.parse(operand_start) {
                    Ok((rest2, op)) => {
                        call(op, handler)?;
                        op_count += 1;
                        input = rest2;
                    }
                    Err(_) => input = after_op,
                },
                ScanResult::DeferredThenText {
                    deferred_start,
                    trigger_start,
                } => {
                    let mut remaining = deferred_start;
                    while remaining.len() > trigger_start.len() {
                        match literals.parse(remaining) {
                            Ok((rest2, op)) => {
                                call(op, handler)?;
                                op_count += 1;
                                remaining = rest2;
                            }
                            Err(error) => {
                                remaining = literals.retry(remaining, error);
                            }
                        }
                    }
                    input = trigger_start;
                    consecutive_errors = 0;
                }
                ScanResult::SimpleOp { op, rest } => {
                    call(op, handler)?;
                    op_count += 1;
                    input = rest;
                }
                ScanResult::TooManyErrors { .. } => break,
            }
        }
    }

    for _ in open..mc_depth {
        handler(Operator::EndMarkedContent)?;
    }

    // Balance any `q` this region opened but did not close, for the same
    // reason: an unclosed save would still be on the stack when the caller
    // emits its RestoreState, so the caller would pop the region's `q` rather
    // than its own and the region's CTM would leak into every region after it.
    for _ in 0..q_depth {
        handler(Operator::RestoreState)?;
    }

    lost.operand = literals.incomplete;
    Ok(lost)
}

/// Image-only content stream parser: skips BT/ET text blocks entirely.
///
/// Only fully parses operators relevant to image extraction:
/// `cm`, `q`, `Q`, `Do`, `BI`/`ID`/`EI` (inline images).
/// All text and graphics drawing operators are skipped.
pub fn parse_content_stream_images_only(data: &[u8]) -> Result<Vec<Operator>> {
    let mut operators = Vec::with_capacity(256);
    let mut input = data;
    let mut consecutive_errors: usize = 0;
    let mut literals = LiteralRecovery::default();
    let mut inside_text = false;

    while !input.is_empty() {
        if let Ok((rest, _)) = multispace0::<&[u8], nom::error::Error<&[u8]>>.parse(input) {
            input = rest;
        }
        if input.is_empty() {
            break;
        }

        if operators.len() >= effective_max_operators() {
            break;
        }

        if inside_text {
            // Inside BT/ET: skip everything until ET
            match scan_to_et(input) {
                Some(rest) => {
                    input = rest;
                    inside_text = false;
                    consecutive_errors = 0;
                }
                None => break, // No ET found, end of stream
            }
        } else {
            // Outside BT/ET: use scan_graphics_region but handle differently
            match scan_graphics_region(input, &mut consecutive_errors, &mut literals) {
                ScanResult::EndOfData => break,
                ScanResult::FoundBT { rest } => {
                    // Skip the text block instead of parsing it
                    input = rest;
                    inside_text = true;
                }
                ScanResult::InlineImage { rest } => {
                    match parse_inline_image(rest, |s| literals.operand(s), &literals.pictures) {
                        Ok((rest2, op)) => {
                            operators.push(op);
                            input = rest2;
                        }
                        Err(_) => input = rest,
                    }
                }
                ScanResult::NeedFullParse {
                    operand_start,
                    after_op,
                } => match literals.parse(operand_start) {
                    Ok((rest2, op)) => {
                        operators.push(op);
                        input = rest2;
                    }
                    Err(_) => input = after_op,
                },
                ScanResult::DeferredThenText {
                    deferred_start,
                    trigger_start,
                } => {
                    let mut remaining = deferred_start;
                    while remaining.len() > trigger_start.len() {
                        match literals.parse(remaining) {
                            Ok((rest2, op)) => {
                                operators.push(op);
                                remaining = rest2;
                            }
                            Err(error) => {
                                remaining = literals.retry(remaining, error);
                            }
                        }
                    }
                    input = trigger_start;
                    consecutive_errors = 0;
                }
                ScanResult::SimpleOp { op, rest } => {
                    operators.push(op);
                    input = rest;
                }
                ScanResult::TooManyErrors { .. } => break,
            }
        }
    }

    Ok(operators)
}

/// Skip forward until we find the ET operator (end text).
/// Returns the remaining input after ET, or None if not found.
fn scan_to_et(data: &[u8]) -> Option<&[u8]> {
    scan_text(data, |_, _| ())
}

/// Modified by DocTwill: the same. `see` gets the name of each operator on the way, and what stands
/// between it and the operator or the string before it.
fn scan_text<'a>(data: &'a [u8], mut see: impl FnMut(&'a [u8], &'a [u8])) -> Option<&'a [u8]> {
    let (mut i, mut operands) = (0, 0);
    while i + 1 < data.len() {
        match data[i] {
            // Skip strings to avoid false matches inside text
            b'(' => {
                i += 1;
                let mut depth = 1;
                while i < data.len() && depth > 0 {
                    match data[i] {
                        b'(' => depth += 1,
                        b')' => depth -= 1,
                        b'\\' => i += 1, // skip escaped char
                        _ => {}
                    }
                    i += 1;
                }
                operands = i;
            }
            b'<' if data[i + 1] != b'<' => {
                let close = memchr::memchr(b'>', &data[i..]);
                i = close.map_or(data.len(), |close| i + close + 1);
                operands = i;
            }
            b'/' => i = skip_name_raw(data, i),
            first if first.is_ascii_alphabetic() => {
                let name = data[i..]
                    .iter()
                    .take_while(|byte| byte.is_ascii_alphabetic());
                let end = i + name.count();
                // Verify it's a real ET operator (not part of a string)
                let before_ok = i == 0
                    || data[i - 1].is_ascii_whitespace()
                    || data[i - 1] == b')'
                    || data[i - 1] == b'>';
                let after_ok =
                    end >= data.len() || data[end].is_ascii_whitespace() || data[end] == b'%';
                if &data[i..end] == b"ET" && before_ok && after_ok {
                    return Some(&data[end..]);
                }
                see(&data[i..end], data.get(operands..i).unwrap_or_default());
                (i, operands) = (end, end);
            }
            _ => i += 1,
        }
    }
    None
}

/// Modified by DocTwill: an operator of a text object that holds behind it as well, for it says with
/// what paths are drawn, or where.
fn lasting_operator(name: &[u8], operands: &[u8]) -> Option<Operator> {
    match name {
        b"q" => Some(Operator::SaveState),
        b"Q" => Some(Operator::RestoreState),
        b"cm" => {
            parse_six_floats(operands).map(|(a, b, c, d, e, f)| Operator::Cm { a, b, c, d, e, f })
        }
        b"w" => parse_floats(operands).map(|[width]| Operator::SetLineWidth { width }),
        b"g" => parse_floats(operands).map(|[gray]| Operator::SetFillGray { gray }),
        b"G" => parse_floats(operands).map(|[gray]| Operator::SetStrokeGray { gray }),
        b"rg" => parse_floats(operands).map(|[r, g, b]| Operator::SetFillRgb { r, g, b }),
        b"RG" => parse_floats(operands).map(|[r, g, b]| Operator::SetStrokeRgb { r, g, b }),
        b"k" => parse_floats(operands).map(|[c, m, y, k]| Operator::SetFillCmyk { c, m, y, k }),
        b"K" => parse_floats(operands).map(|[c, m, y, k]| Operator::SetStrokeCmyk { c, m, y, k }),
        b"cs" => last_name(operands).map(|name| Operator::SetFillColorSpace { name }),
        b"CS" => last_name(operands).map(|name| Operator::SetStrokeColorSpace { name }),
        b"sc" | b"scn" => Some(Operator::SetFillColor {
            components: all_floats(operands),
        }),
        b"SC" | b"SCN" => Some(Operator::SetStrokeColor {
            components: all_floats(operands),
        }),
        _ => None,
    }
}

/// Parse a single operator with its operands.
///
/// Returns the remaining input and the parsed operator.
///
/// Uses `SmallVec<[Object; 6]>` for the operand buffer to avoid heap
/// allocation for the common case (most PDF operators have 0-6 operands).
/// Only spills to the heap for rare operators with more than 6 operands.
fn parse_operator_with_operands<'a>(
    input: &'a [u8],
    mut operand: impl FnMut(&'a [u8]) -> IResult<&'a [u8], Object>,
    pictures: &InlinePictures,
) -> IResult<&'a [u8], Operator> {
    // Collect operands until we hit an operator name.
    // SmallVec<[Object; 6]>: stack-allocated for <= 6 operands (covers all
    // standard PDF operators: cm/Tm need 6, most need 0-4). Only spills to
    // heap for pathological content (e.g., deeply nested arrays in Other).
    let mut operands: SmallVec<[Object; 6]> = SmallVec::new();
    let mut remaining = input;

    loop {
        let (inp, _) = multispace0.parse(remaining)?;
        remaining = inp;
        // A percent sign terminates a name (ISO 32000-1 §7.3.5).
        // Preserve the name across the comment before its operator.
        if remaining.starts_with(b"%") && matches!(operands.last(), Some(Object::Name(_))) {
            remaining = crate::lexer::skip_ws(remaining);
        }

        if remaining.is_empty() {
            return Err(nom::Err::Error(nom::error::Error::new(
                remaining,
                nom::error::ErrorKind::Eof,
            )));
        }

        // Check if this looks like an operator name (alphabetic characters)
        // Operators are typically 1-3 letter keywords
        if is_operator_start(remaining[0]) {
            let (rest, op_name) = parse_operator_name(remaining)?;

            // Special handling for inline images (BI...ID...EI sequence)
            if op_name == "BI" {
                // Parse inline image: BI <dict entries> ID <binary data> EI
                return parse_inline_image(rest, operand, pictures);
            }

            let op = build_operator(op_name, operands);
            return Ok((rest, op));
        }

        // Otherwise, try to parse an operand (PDF object)
        // A retry may start with a complete operand immediately before
        // the same bad array. Check the position of the operand itself.
        let (inp, obj) = operand(remaining)?;
        operands.push(obj);
        remaining = inp;
    }
}

/// Check if a byte could start an operator name.
///
/// Operators start with alphabetic characters or special characters like ' or "
fn is_operator_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'\'' || byte == b'"' || byte == b'*'
}

/// Parse an operator name from the input.
///
/// Operator names are typically 1-3 letter alphabetic sequences, but can include:
/// - Single quote (') for the Quote operator
/// - Double quote (") for the DoubleQuote operator
/// - Star (*) for T* operator
fn parse_operator_name(input: &[u8]) -> IResult<&[u8], &str> {
    let (input, name_bytes) =
        take_while1(|c: u8| c.is_ascii_alphanumeric() || c == b'\'' || c == b'"' || c == b'*')
            .parse(input)?;

    let name = std::str::from_utf8(name_bytes)
        .map_err(|_| nom::Err::Error(nom::error::Error::new(input, nom::error::ErrorKind::Char)))?;

    Ok((input, name))
}

/// Build an operator from its name and operands.
///
/// This function converts the raw operator name and operands into a strongly-typed
/// Operator enum variant. It handles type conversions and validates operand counts.
///
/// Accepts `SmallVec<[Object; 6]>` to avoid heap allocation for the common case
/// (most PDF operators have 0-6 operands). The operands are consumed and dropped
/// after extraction.
fn build_operator(name: &str, operands: SmallVec<[Object; 6]>) -> Operator {
    let last = operands.len().saturating_sub(1);
    // Modified by DocTwill: an operator takes the operands right before it.
    let first = |count: usize| operands.len().saturating_sub(count);
    match name {
        // Text positioning
        "Td" => {
            let tx = get_number(&operands, first(2)).unwrap_or(0.0);
            let ty = get_number(&operands, first(2) + 1).unwrap_or(0.0);
            Operator::Td { tx, ty }
        }
        "TD" => {
            let tx = get_number(&operands, first(2)).unwrap_or(0.0);
            let ty = get_number(&operands, first(2) + 1).unwrap_or(0.0);
            Operator::TD { tx, ty }
        }
        "Tm" => {
            let a = get_number(&operands, first(6)).unwrap_or(1.0);
            let b = get_number(&operands, first(6) + 1).unwrap_or(0.0);
            let c = get_number(&operands, first(6) + 2).unwrap_or(0.0);
            let d = get_number(&operands, first(6) + 3).unwrap_or(1.0);
            let e = get_number(&operands, first(6) + 4).unwrap_or(0.0);
            let f = get_number(&operands, first(6) + 5).unwrap_or(0.0);
            Operator::Tm { a, b, c, d, e, f }
        }
        "T*" => Operator::TStar,

        // Text showing
        // Modified by DocTwill: viewers show the operand right before the
        // operator, and nobody sees others before it.
        "Tj" => {
            let text = get_string(&operands, last).unwrap_or_default();
            Operator::Tj { text }
        }
        "TJ" => {
            let elements = if let Some(array) = get_array(&operands, last) {
                array
                    .iter()
                    .filter_map(|obj| match obj {
                        Object::String(s) => Some(TextElement::String(s.clone())),
                        Object::Integer(i) => Some(TextElement::Offset(*i as f32)),
                        Object::Real(r) => Some(TextElement::Offset(*r as f32)),
                        _ => None,
                    })
                    .collect()
            } else {
                Vec::new()
            };
            Operator::TJ { array: elements }
        }
        "'" => {
            let text = get_string(&operands, last).unwrap_or_default();
            Operator::Quote { text }
        }
        "\"" => {
            let word_space = get_number(&operands, first(3)).unwrap_or(0.0);
            let char_space = get_number(&operands, first(3) + 1).unwrap_or(0.0);
            let text = get_string(&operands, last).unwrap_or_default();
            Operator::DoubleQuote {
                word_space,
                char_space,
                text,
            }
        }

        // Text state
        "Tc" => {
            let char_space = get_number(&operands, last).unwrap_or(0.0);
            Operator::Tc { char_space }
        }
        "Tw" => {
            let word_space = get_number(&operands, last).unwrap_or(0.0);
            Operator::Tw { word_space }
        }
        "Tz" => {
            let scale = get_number(&operands, last).unwrap_or(100.0);
            Operator::Tz { scale }
        }
        "TL" => {
            let leading = get_number(&operands, last).unwrap_or(0.0);
            Operator::TL { leading }
        }
        "Tf" => {
            let font = get_name(&operands, first(2)).unwrap_or("").to_string();
            let size = get_number(&operands, first(2) + 1).unwrap_or(12.0);
            Operator::Tf { font, size }
        }
        "Tr" => {
            let render = get_integer(&operands, last).unwrap_or(0) as u8;
            Operator::Tr { render }
        }
        "Ts" => {
            let rise = get_number(&operands, last).unwrap_or(0.0);
            Operator::Ts { rise }
        }

        // Graphics state
        "q" => Operator::SaveState,
        "Q" => Operator::RestoreState,
        "cm" => {
            let a = get_number(&operands, first(6)).unwrap_or(1.0);
            let b = get_number(&operands, first(6) + 1).unwrap_or(0.0);
            let c = get_number(&operands, first(6) + 2).unwrap_or(0.0);
            let d = get_number(&operands, first(6) + 3).unwrap_or(1.0);
            let e = get_number(&operands, first(6) + 4).unwrap_or(0.0);
            let f = get_number(&operands, first(6) + 5).unwrap_or(0.0);
            Operator::Cm { a, b, c, d, e, f }
        }

        // Color
        "rg" => {
            let r = get_number(&operands, 0).unwrap_or(0.0);
            let g = get_number(&operands, 1).unwrap_or(0.0);
            let b = get_number(&operands, 2).unwrap_or(0.0);
            Operator::SetFillRgb { r, g, b }
        }
        "RG" => {
            let r = get_number(&operands, 0).unwrap_or(0.0);
            let g = get_number(&operands, 1).unwrap_or(0.0);
            let b = get_number(&operands, 2).unwrap_or(0.0);
            Operator::SetStrokeRgb { r, g, b }
        }
        "g" => {
            let gray = get_number(&operands, 0).unwrap_or(0.0);
            Operator::SetFillGray { gray }
        }
        "G" => {
            let gray = get_number(&operands, 0).unwrap_or(0.0);
            Operator::SetStrokeGray { gray }
        }
        "k" => {
            // Set CMYK fill color
            let c = get_number(&operands, 0).unwrap_or(0.0);
            let m = get_number(&operands, 1).unwrap_or(0.0);
            let y = get_number(&operands, 2).unwrap_or(0.0);
            let k = get_number(&operands, 3).unwrap_or(0.0);
            Operator::SetFillCmyk { c, m, y, k }
        }
        "K" => {
            // Set CMYK stroke color
            let c = get_number(&operands, 0).unwrap_or(0.0);
            let m = get_number(&operands, 1).unwrap_or(0.0);
            let y = get_number(&operands, 2).unwrap_or(0.0);
            let k = get_number(&operands, 3).unwrap_or(0.0);
            Operator::SetStrokeCmyk { c, m, y, k }
        }

        // Color space operators
        "cs" => {
            // Set fill color space: name cs
            let name = get_name(&operands, 0).unwrap_or("DeviceGray").to_string();
            Operator::SetFillColorSpace { name }
        }
        "CS" => {
            // Set stroke color space: name CS
            let name = get_name(&operands, 0).unwrap_or("DeviceGray").to_string();
            Operator::SetStrokeColorSpace { name }
        }
        "sc" => {
            // Set fill color: c1 c2 ... cn sc
            // Number of components depends on current color space
            let components: Vec<f32> = operands
                .iter()
                .filter_map(|obj| match obj {
                    Object::Real(r) => Some(*r as f32),
                    Object::Integer(i) => Some(*i as f32),
                    _ => None,
                })
                .collect();
            Operator::SetFillColor { components }
        }
        "SC" => {
            // Set stroke color: c1 c2 ... cn SC
            let components: Vec<f32> = operands
                .iter()
                .filter_map(|obj| match obj {
                    Object::Real(r) => Some(*r as f32),
                    Object::Integer(i) => Some(*i as f32),
                    _ => None,
                })
                .collect();
            Operator::SetStrokeColor { components }
        }
        "scn" => {
            // Set fill color with pattern support: c1 c2 ... cn [name] scn
            // Last operand may be a name for pattern color spaces
            let name = if let Some(Object::Name(n)) = operands.last() {
                Some(n.clone())
            } else {
                None
            };
            let components: Vec<f32> = operands
                .iter()
                .filter_map(|obj| match obj {
                    Object::Real(r) => Some(*r as f32),
                    Object::Integer(i) => Some(*i as f32),
                    Object::Name(_) => None, // Skip pattern name
                    _ => None,
                })
                .collect();
            Operator::SetFillColorN {
                components,
                name: name.map(Box::new),
            }
        }
        "SCN" => {
            // Set stroke color with pattern support: c1 c2 ... cn [name] SCN
            let name = if let Some(Object::Name(n)) = operands.last() {
                Some(n.clone())
            } else {
                None
            };
            let components: Vec<f32> = operands
                .iter()
                .filter_map(|obj| match obj {
                    Object::Real(r) => Some(*r as f32),
                    Object::Integer(i) => Some(*i as f32),
                    Object::Name(_) => None, // Skip pattern name
                    _ => None,
                })
                .collect();
            Operator::SetStrokeColorN {
                components,
                name: name.map(Box::new),
            }
        }

        // Text object
        "BT" => Operator::BeginText,
        "ET" => Operator::EndText,

        // XObject
        "Do" => {
            // Per ISO 32000-1:2008 §7.8.2, operands "shall immediately precede"
            // their operator and none "shall be left over" once it executes.
            // Do takes exactly one operand (the XObject name); if stray operands
            // accumulated ahead of it (e.g. a dropped/malformed `cm` before this
            // `Do`), the name is still the one immediately preceding the operator,
            // i.e. the LAST element, not necessarily the first.
            let name = get_name(&operands, operands.len().saturating_sub(1))
                .unwrap_or("")
                .to_string();
            Operator::Do { name }
        }

        // Path construction
        "m" => {
            let x = get_number(&operands, 0).unwrap_or(0.0);
            let y = get_number(&operands, 1).unwrap_or(0.0);
            Operator::MoveTo { x, y }
        }
        "l" => {
            let x = get_number(&operands, 0).unwrap_or(0.0);
            let y = get_number(&operands, 1).unwrap_or(0.0);
            Operator::LineTo { x, y }
        }
        "c" => {
            // Cubic Bézier curve
            let x1 = get_number(&operands, 0).unwrap_or(0.0);
            let y1 = get_number(&operands, 1).unwrap_or(0.0);
            let x2 = get_number(&operands, 2).unwrap_or(0.0);
            let y2 = get_number(&operands, 3).unwrap_or(0.0);
            let x3 = get_number(&operands, 4).unwrap_or(0.0);
            let y3 = get_number(&operands, 5).unwrap_or(0.0);
            Operator::CurveTo {
                x1,
                y1,
                x2,
                y2,
                x3,
                y3,
            }
        }
        "v" => {
            // Bézier curve (first control point = current point)
            let x2 = get_number(&operands, 0).unwrap_or(0.0);
            let y2 = get_number(&operands, 1).unwrap_or(0.0);
            let x3 = get_number(&operands, 2).unwrap_or(0.0);
            let y3 = get_number(&operands, 3).unwrap_or(0.0);
            Operator::CurveToV { x2, y2, x3, y3 }
        }
        "y" => {
            // Bézier curve (second control point = end point)
            let x1 = get_number(&operands, 0).unwrap_or(0.0);
            let y1 = get_number(&operands, 1).unwrap_or(0.0);
            let x3 = get_number(&operands, 2).unwrap_or(0.0);
            let y3 = get_number(&operands, 3).unwrap_or(0.0);
            Operator::CurveToY { x1, y1, x3, y3 }
        }
        "h" => Operator::ClosePath,
        "re" => {
            let x = get_number(&operands, 0).unwrap_or(0.0);
            let y = get_number(&operands, 1).unwrap_or(0.0);
            let width = get_number(&operands, 2).unwrap_or(0.0);
            let height = get_number(&operands, 3).unwrap_or(0.0);
            Operator::Rectangle {
                x,
                y,
                width,
                height,
            }
        }
        "S" => Operator::Stroke,
        // ISO 32000-1:2008 Table 60 (pdf.md:9532): `s` is "the same effect as
        // the sequence h S". `parse_content_stream_paths_only` decomposes it,
        // but this table — which the streaming parser and therefore annotation
        // appearance streams go through — had no entry at all, so the operator
        // was dropped and the path never stroked. Widget borders are commonly
        // drawn exactly this way (`0 G 0.5 0.5 149 21 re s`), which is why
        // AcroForm field borders were missing across the corpus.
        "s" => Operator::CloseAndStroke,
        "f" | "F" => Operator::Fill, // "F" is obsolete equivalent of "f" (nonzero winding fill)
        "f*" => Operator::FillEvenOdd,
        "b" => Operator::CloseFillStroke,
        "b*" => Operator::CloseFillStrokeEvenOdd,
        "B" => Operator::FillStroke,
        "B*" => Operator::FillStrokeEvenOdd,
        "n" => Operator::EndPath,
        "W" => Operator::ClipNonZero,
        "W*" => Operator::ClipEvenOdd,

        // Graphics state operators
        "w" => {
            let width = get_number(&operands, 0).unwrap_or(1.0);
            Operator::SetLineWidth { width }
        }
        "d" => {
            // d operator: array phase
            // Example: [3 2] 0 d means 3 on, 2 off, starting at phase 0
            let array = if let Some(Object::Array(arr)) = operands.first() {
                arr.iter()
                    .filter_map(|obj| match obj {
                        Object::Integer(i) => Some(*i as f32),
                        Object::Real(r) => Some(*r as f32),
                        _ => None,
                    })
                    .collect()
            } else {
                Vec::new()
            };
            let phase = get_number(&operands, 1).unwrap_or(0.0);
            Operator::SetDash { array, phase }
        }
        "J" => {
            // J operator: integer J
            // 0=butt cap, 1=round cap, 2=projecting square cap
            let cap_style = get_integer(&operands, 0).unwrap_or(0) as u8;
            Operator::SetLineCap { cap_style }
        }
        "j" => {
            // j operator: integer j
            // 0=miter join, 1=round join, 2=bevel join
            let join_style = get_integer(&operands, 0).unwrap_or(0) as u8;
            Operator::SetLineJoin { join_style }
        }
        "M" => {
            // M operator: number M
            // Miter limit (ratio of miter length to line width)
            let limit = get_number(&operands, 0).unwrap_or(10.0);
            Operator::SetMiterLimit { limit }
        }
        "ri" => {
            // ri operator: name ri
            // Rendering intent: /AbsoluteColorimetric, /RelativeColorimetric, /Saturation, or /Perceptual
            let intent = get_name(&operands, 0)
                .unwrap_or("RelativeColorimetric")
                .to_string();
            Operator::SetRenderingIntent { intent }
        }
        "i" => {
            // i operator: number i
            // Flatness tolerance (0-100)
            let tolerance = get_number(&operands, 0).unwrap_or(1.0);
            Operator::SetFlatness { tolerance }
        }
        "gs" => {
            // gs operator: name gs
            // Set extended graphics state from resource dictionary
            let dict_name = get_name(&operands, 0).unwrap_or("").to_string();
            Operator::SetExtGState { dict_name }
        }
        "sh" => {
            // sh operator: name sh
            // Paint shading pattern (gradient)
            let name = get_name(&operands, 0).unwrap_or("").to_string();
            Operator::PaintShading { name }
        }

        // Marked content operators (for tagged PDF structure)
        // PDF Spec: ISO 32000-1:2008, Section 14.6
        "BMC" => {
            // Begin marked content: tag BMC
            let tag = get_name(&operands, 0).unwrap_or("").to_string();
            Operator::BeginMarkedContent { tag }
        }
        "BDC" => {
            // Begin marked content with properties: tag properties BDC
            // properties can be a dictionary or a name (reference to /Properties resource)
            let tag = get_name(&operands, 0).unwrap_or("").to_string();
            let properties = Box::new(operands.get(1).cloned().unwrap_or(Object::Null));
            Operator::BeginMarkedContentDict { tag, properties }
        }
        "EMC" => {
            // End marked content: EMC (no operands)
            Operator::EndMarkedContent
        }

        // Unknown operator — convert SmallVec to Vec for the boxed storage.
        // This path is rare (only for unrecognized operators), so the
        // conversion cost is negligible.
        _ => Operator::Other {
            name: name.to_string(),
            operands: Box::new(operands.into_vec()),
        },
    }
}

// Helper functions to extract operands

fn get_number(operands: &[Object], index: usize) -> Option<f32> {
    operands.get(index).and_then(|obj| match obj {
        Object::Integer(i) => Some(*i as f32),
        Object::Real(r) => Some(*r as f32),
        _ => None,
    })
}

fn get_integer(operands: &[Object], index: usize) -> Option<i64> {
    operands.get(index).and_then(|obj| obj.as_integer())
}

fn get_string(operands: &[Object], index: usize) -> Option<Vec<u8>> {
    operands
        .get(index)
        .and_then(|obj| obj.as_string().map(|s| s.to_vec()))
}

fn get_name(operands: &[Object], index: usize) -> Option<&str> {
    operands.get(index).and_then(|obj| obj.as_name())
}

fn get_array(operands: &[Object], index: usize) -> Option<&Vec<Object>> {
    operands.get(index).and_then(|obj| obj.as_array())
}

/// Parse an inline image sequence (BI...ID...EI).
///
/// PDF Spec: ISO 32000-1:2008, Section 8.9.7 - Inline Images
///
/// Inline images have the format:
/// BI <key value> <key value> ... ID <binary data> EI
///
/// The dictionary uses abbreviated keys:
/// - W: Width
/// - H: Height
/// - CS: ColorSpace
/// - BPC: BitsPerComponent
/// - F: Filter
/// - DP: DecodeParms
/// - I: Interpolate
///
/// The challenge is finding the EI operator in the binary data, as the bytes
/// for "EI" could appear in the image data itself. Per spec, EI must be:
/// - Preceded by whitespace (space, tab, CR, LF)
/// - Followed by whitespace or end of stream
fn parse_inline_image<'a>(
    input: &'a [u8],
    mut operand: impl FnMut(&'a [u8]) -> IResult<&'a [u8], Object>,
    pictures: &InlinePictures,
) -> IResult<&'a [u8], Operator> {
    let mut dict = HashMap::new();
    let mut remaining = input;

    // Step 1: Parse the inline image dictionary (key-value pairs)
    loop {
        // Skip whitespace
        let (inp, _) = multispace0.parse(remaining)?;
        remaining = inp;

        if remaining.is_empty() {
            return Err(nom::Err::Error(nom::error::Error::new(
                remaining,
                nom::error::ErrorKind::Eof,
            )));
        }

        // Check if we've reached "ID" (start of image data)
        if remaining.len() >= 2 && &remaining[0..2] == b"ID" {
            // Check that ID is followed by whitespace or is at end
            if remaining.len() == 2 || remaining.len() > 2 && is_whitespace(remaining[2]) {
                remaining = &remaining[2..];
                break;
            }
        }

        // Parse a key (name object, often abbreviated)
        let (inp, key_obj) = operand(remaining)?;
        remaining = inp;

        // Skip whitespace after key
        let (inp, _) = multispace0.parse(remaining)?;
        remaining = inp;

        // Parse the corresponding value
        let (inp, value_obj) = operand(remaining)?;
        remaining = inp;

        // Add to dictionary
        if let Some(key_str) = key_obj.as_name() {
            dict.insert(key_str.to_string(), value_obj);
        }
    }

    // Step 2: Find the end of the data by the entries and by what follows
    let entries = 0..input.len() - remaining.len() - 2;
    let found = pictures.data(input, entries).ok_or_else(|| {
        nom::Err::Error(nom::error::Error::new(
            remaining,
            nom::error::ErrorKind::Tag,
        ))
    })?;

    // Step 3: Return the InlineImage operator
    Ok((
        &input[found.after..],
        Operator::InlineImage {
            dict: Box::new(dict),
            data: input[found.bytes].to_vec(),
        },
    ))
}

/// Check if a byte is whitespace (null, tab, LF, FF, CR, space — PDF spec Table 1).
pub(crate) fn is_whitespace(byte: u8) -> bool {
    matches!(byte, b'\x00' | b'\t' | b'\r' | b'\n' | b'\x0C' | b' ')
}

/// Check if a byte is whitespace or a PDF delimiter.
pub(crate) fn is_whitespace_or_delimiter(byte: u8) -> bool {
    is_whitespace(byte)
        || matches!(
            byte,
            b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
        )
}

// ── Nom-based operand skippers (test-only, superseded by raw variants) ─────

// ── Byte-level graphics region scanner ─────────────────────────────────────
//
// Replaces the nom-based operand loop in parse_content_stream_text_only with
// raw index arithmetic. >80% of bytes in graphics-heavy streams are digits,
// dots, and whitespace for path coordinates — a tight match loop processes
// these at near-memcpy speed vs per-operand nom IResult dispatch.

/// Result of scanning a graphics region (outside BT/ET).
enum ScanResult<'a> {
    /// All data consumed, no more operators.
    EndOfData,
    /// Found a BT operator; `rest` points past "BT".
    FoundBT { rest: &'a [u8] },
    /// Found an inline image (BI); `rest` points past "BI".
    InlineImage { rest: &'a [u8] },
    /// Found a non-skippable operator; caller should backtrack to
    /// `operand_start` for full parsing. `after_op` points past the operator
    /// name (used as fallback if full parse fails).
    NeedFullParse {
        operand_start: &'a [u8],
        after_op: &'a [u8],
    },
    /// Found a non-skippable operator (BT/BI/Do/etc.) inside a deferred q/cm
    /// block. `deferred_start` points to the first deferred `q` so the caller
    /// can full-parse the q/cm/Q sequence to preserve CTM. `trigger_start`
    /// points to the operand_start of the triggering operator so the caller
    /// resumes scanning there (the next scan_graphics_region call will
    /// immediately return the trigger via FoundBT / InlineImage / NeedFullParse).
    DeferredThenText {
        deferred_start: &'a [u8],
        trigger_start: &'a [u8],
    },
    /// A simple no-operand operator that can be emitted directly without
    /// nom parsing. Used for unmatched Q (RestoreGraphicsState) to avoid
    /// expensive full-parse fallback.
    SimpleOp { op: Operator, rest: &'a [u8] },
    /// Too many consecutive errors; remaining data is likely junk.
    TooManyErrors { remaining: &'a [u8] },
}

/// Parse N float operands from a raw byte slice.
/// Returns a fixed-size array. Returns None if not enough parseable numbers.
#[inline]
fn parse_floats<const N: usize>(data: &[u8]) -> Option<[f32; N]> {
    if !data.is_ascii() {
        std::str::from_utf8(data).ok()?;
    }
    let (mut result, mut at) = ([0.0f32; N], 0);
    for val in &mut result {
        while data.get(at)?.is_ascii_whitespace() {
            at += 1;
        }
        let (number, length) = first_float(&data[at..])?;
        *val = number;
        at += length;
    }
    Some(result)
}

/// Modified by DocTwill: the name before an operator.
fn last_name(operands: &[u8]) -> Option<String> {
    let at = operands.iter().rposition(|&byte| byte == b'/')?;
    let name = operands[at + 1..].split(u8::is_ascii_whitespace).next()?;
    Some(String::from_utf8_lossy(name).into_owned())
}

/// Modified by DocTwill: the numbers before an operator. A colour has 32 parts at most, and a pattern
/// has none.
fn all_floats(operands: &[u8]) -> Vec<f32> {
    let tokens = operands.split(u8::is_ascii_whitespace);
    let numbers = tokens.filter(|token| !token.is_empty()).map(parse_float);
    let numbers: Option<Vec<f32>> = numbers.take(33).collect();
    numbers.unwrap_or_default()
}

/// The number that `str::parse` gives for a token.
fn parse_float(token: &[u8]) -> Option<f32> {
    first_float(token).map(|(number, _)| number)
}

/// The number that `str::parse` gives for the token at the start, and the length of this. A
/// drawing has millions of them, nearly all with less than 16 digits. Their digits and the power
/// of ten are exact numbers of 64 bits then, so that one division gives the nearest one of these,
/// and that lies on the same side of each half between two numbers of 32 bits as the token does.
#[inline(always)]
fn first_float(data: &[u8]) -> Option<(f32, usize)> {
    const TENS: [f64; 16] = [
        1., 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15,
    ];
    let start = usize::from(data.first() == Some(&b'-'));
    let (mut at, mut point, mut value) = (start, None, 0i64);
    while let Some(&byte) = data.get(at) {
        match byte {
            b'0'..=b'9' => {
                let digit = i64::from(byte - b'0');
                value = value.wrapping_mul(10).wrapping_add(digit);
            }
            b'.' if point.is_none() => point = Some(at),
            _ if byte.is_ascii_whitespace() => break,
            _ => return any_float(data),
        }
        at += 1;
    }
    let digits = at - start - usize::from(point.is_some());
    if digits == 0 || digits >= TENS.len() {
        return any_float(data);
    }
    let number = value as f64 / TENS[point.map_or(0, |point| at - point - 1)];
    // The digits say to which side of the half the token belongs.
    if number.to_bits() << (u64::BITS - 29) == 1 << 63 {
        return any_float(data);
    }
    let number = number as f32;
    Some((if start > 0 { -number } else { number }, at))
}

#[cold]
fn any_float(data: &[u8]) -> Option<(f32, usize)> {
    let end = data.iter().position(u8::is_ascii_whitespace);
    let token = &data[..end.unwrap_or(data.len())];
    let number = std::str::from_utf8(token).ok()?.parse().ok()?;
    Some((number, token.len()))
}

/// Parse 6 float operands from a raw byte slice (for inline `cm` parsing).
/// Returns None if the slice doesn't contain exactly 6 parseable numbers.
#[inline]
fn parse_six_floats(data: &[u8]) -> Option<(f32, f32, f32, f32, f32, f32)> {
    let f = parse_floats::<6>(data)?;
    Some((f[0], f[1], f[2], f[3], f[4], f[5]))
}

/// Byte-level check for pure graphics operators that can be skipped during
/// text-only extraction. Equivalent to [`is_skippable_graphics_op`] but
/// operates on raw `&[u8]` without UTF-8 conversion.
///
/// Includes the colour operators (rg/RG/g/G/k/K/cs/CS/sc/SC/scn/SCN):
/// skipping them here is only sound when the caller also guarantees a
/// matching `Q` will revert any colour change before it can reach a `BT`
/// (the `deferred_depth > 0` block in `scan_graphics_region`). Do not use
/// this predicate to decide skippability outside a deferred q/Q scope -
/// see [`is_color_op_bytes`] for that case.
fn is_skippable_graphics_op_bytes(op: &[u8]) -> bool {
    matches!(
        op,
        b"m" | b"l" | b"c" | b"v" | b"y" | b"h" | b"re"       // path construction
        | b"S" | b"s" | b"f" | b"F" | b"f*"                     // path painting
        | b"B" | b"B*" | b"b" | b"b*" | b"n"                    // path painting (fill+stroke)
        | b"W" | b"W*"                                           // clipping
        | b"w" | b"J" | b"j" | b"M" | b"d" | b"i" | b"ri" | b"sh" // non-text graphics state
        | b"rg" | b"RG" | b"g" | b"G" | b"k" | b"K"            // color (rgb/gray/cmyk)
        | b"cs" | b"CS" | b"sc" | b"SC" | b"scn" | b"SCN" // color space/components
    )
}

/// Byte-level check for operators that set persistent fill/stroke colour
/// state (rg/RG/g/G/k/K/cs/CS/sc/SC/scn/SCN).
///
/// Used at the *top level* of `scan_graphics_region` (deferred_depth == 0,
/// i.e. no enclosing unmatched `q`). Unlike pure path/paint/clip operators,
/// a colour change here is not reverted by anything before the next `BT` -
/// per ISO 32000-1:2008 SS8.4 the graphics state (including colour) persists
/// across BT/ET boundaries. Discarding it as "skippable" left GraphicsState
/// stuck at its default black whenever a document set fill colour before
/// opening the text object (a common pattern: BDC, colour, BT, Tf, Tm, Tj),
/// so text that should render in colour was extracted as black even though
/// the identical scn issued *inside* an already-open BT worked correctly.
fn is_color_op_bytes(op: &[u8]) -> bool {
    matches!(
        op,
        b"rg" | b"RG" | b"g" | b"G" | b"k" | b"K" | b"cs" | b"CS" | b"sc" | b"SC" | b"scn" | b"SCN"
    )
}

/// Once a literal or container runs off the end, mark the unpaired
/// openers in that suffix. All slices for one scan have the same end.
/// Retrying one byte later still finds complete strings and operators
/// after damaged bytes, without scanning every failed suffix again.
#[derive(Default)]
struct LiteralRecovery {
    unmatched: Vec<u64>,
    containers: Vec<u64>,
    incomplete: bool,
    // After a failed '<...>' scan no shorter suffix can contain '>'.
    no_angle: usize,
    // Where the next '>' stands, counted from the end.
    angle: usize,
    pictures: InlinePictures,
}

/// How many blanks stand at the start of some bytes.
fn blanks(input: &[u8]) -> usize {
    input.iter().take_while(|b| is_whitespace(**b)).count()
}

impl LiteralRecovery {
    #[inline]
    fn known(&self, input: &[u8]) -> bool {
        let n = input.len();
        self.unmatched
            .get(n / 64)
            .is_some_and(|v| v & (1 << (n % 64)) != 0)
    }

    // Walk backwards, accounting for runs of escape bytes. A closing
    // parenthesis can match exactly one unescaped opener to its left.
    #[cold]
    fn remember(&mut self, input: &[u8]) {
        if !self.unmatched.is_empty() {
            return;
        }
        self.unmatched.resize(input.len() / 64 + 1, 0);
        let mut closes = 0usize;
        for (i, &c) in input.iter().enumerate().rev() {
            if !matches!(c, b'(' | b')') {
                continue;
            }
            let escapes = input[..i].iter().rev().take_while(|&&b| b == b'\\').count();
            if escapes % 2 == 1 {
                // Outside of a string the backslash means nothing and the
                // reader tries this opener too. It would close where the
                // next free ')' stands: without one it is known as well,
                // or each of them reads to the end of the stream again.
                if c == b'(' && closes == 0 {
                    let n = input.len() - i;
                    self.unmatched[n / 64] |= 1 << (n % 64);
                }
                continue;
            }
            if c == b')' {
                closes += 1;
            } else if closes > 0 {
                closes -= 1;
            } else {
                let n = input.len() - i;
                self.unmatched[n / 64] |= 1 << (n % 64);
            }
        }
    }

    #[inline]
    fn fast<'a>(&self, input: &'a [u8]) -> Option<(&'a [u8], Operator)> {
        if self.unmatched.is_empty() {
            parse_text_operator_fast::<false>(input, self)
        } else {
            parse_text_operator_fast::<true>(input, self)
        }
    }

    fn parse<'a>(&mut self, input: &'a [u8]) -> IResult<&'a [u8], Operator> {
        if self.known(input) {
            return Err(nom::Err::Error(nom::error::Error::new(
                input,
                nom::error::ErrorKind::Tag,
            )));
        }
        // Keep the ordinary operand loop unchanged. Only a stream that
        // already failed needs a lookup at each following operand.
        let pictures = std::mem::take(&mut self.pictures);
        let result =
            if self.containers.is_empty() && self.no_angle == 0 && self.unmatched.is_empty() {
                parse_operator_with_operands(input, parse_object, &pictures)
            } else {
                parse_operator_with_operands(input, |s| self.operand(s), &pictures)
            };
        self.pictures = pictures;
        if let Err(nom::Err::Error(err) | nom::Err::Failure(err)) = &result {
            self.record_failure(input, err.input);
        }
        result
    }

    /// Complete operands separate errors even if a damaged container
    /// kept their operator from being emitted. Count adjacent bad bytes,
    /// not the number of damaged groups on the entire page.
    #[cold]
    fn resume<'a>(
        &mut self,
        input: &'a [u8],
        error: nom::Err<nom::error::Error<&'a [u8]>>,
        consecutive_errors: &mut usize,
    ) -> &'a [u8] {
        // A reader may scan to a distant closing angle and still fail
        // at the surrounding array. Advancing a few bytes in that case
        // must not renew the error budget on every overlapping scan.
        let scanned = match &error {
            nom::Err::Error(e) | nom::Err::Failure(e) => input.len().saturating_sub(e.input.len()),
            nom::Err::Incomplete(_) => input.len(),
        };
        let next = self.retry(input, error);
        // The blanks that `retry` skips are no progress. Bad bytes with zeros between them would else
        // renew the budget each time, and strings inside each other be read again from each of theirs.
        let advanced = input.len() - blanks(input) - next.len();
        if advanced > 1 && scanned <= advanced.saturating_mul(64).max(4096) {
            *consecutive_errors = 1;
        }
        next
    }

    /// The failed operator has already consumed any complete operands
    /// before the bad one. Retrying at every byte in that prefix makes
    /// each retry parse the same strings and numbers all over again.
    /// Locate the last safe boundary only on failure. The lexer can
    /// report a position *inside* a broken operand or even EOF (hex),
    /// so never jump blindly to that position. Drop just the opener of
    /// a broken container: its contents may include the next valid Tj.
    #[cold]
    fn retry<'a>(
        &mut self,
        input: &'a [u8],
        error: nom::Err<nom::error::Error<&'a [u8]>>,
    ) -> &'a [u8] {
        let failed = match error {
            nom::Err::Error(e) | nom::Err::Failure(e) => e.input,
            nom::Err::Incomplete(_) => input,
        };
        // Every try skips the blanks before the operator, zeros among them.
        // Going on behind the first one only would read a long run of them,
        // such as a picture has, again from each of its bytes.
        let input = &input[blanks(input)..];
        let mut rest = input;
        let mut count = 0;
        while rest.len() > failed.len() {
            rest = rest.trim_ascii_start();
            if rest.len() <= failed.len() || is_operator_start(rest[0]) {
                break;
            }
            match self.operand(rest) {
                Ok((tail, _)) if tail.len() < rest.len() => {
                    rest = tail;
                    count += 1;
                }
                _ => break,
            }
        }
        // Short runs may be in inline image bytes or at an ambiguous
        // token boundary. Preserve byte recovery for the fast operand
        // stack and for short damaged prefixes. A small, fixed byte
        // window bounds repeated work even when the run has many tokens.
        if count <= 8 || input.len() - rest.len() < 512 {
            return input.get(1..).unwrap_or_default();
        }
        self.record_failure(rest, failed);
        rest.get(1..).unwrap_or_default()
    }

    fn skip(&mut self, data: &[u8], i: usize) -> Option<usize> {
        let input = &data[i..];
        if self.known(input) {
            return None;
        }
        let end = skip_literal_string_raw(data, i);
        if end.is_none() {
            self.remember(input);
        }
        end
    }

    #[inline]
    fn broken(&self, input: &[u8]) -> bool {
        let n = input.len();
        (n <= self.no_angle && input.starts_with(b"<"))
            || self
                .containers
                .get(n / 64)
                .is_some_and(|word| word & (1 << (n % 64)) != 0)
    }

    #[cold]
    fn record_failure(&mut self, input: &[u8], failed_at: &[u8]) {
        match input {
            [b'(', ..] if !self.known(input) && skip_literal_string_raw(input, 0).is_none() => {
                self.remember(input);
            }
            [b'[', ..] | [b'<', b'<', ..] => {
                self.index_containers(input);
                // Only report a lost nested operand if the object parser
                // actually reached it. A stray '[' elsewhere in a bad
                // stream (e.g. inline image data) is not such evidence.
                let width = if input[0] == b'[' { 1 } else { 2 };
                let end = input
                    .len()
                    .saturating_sub(failed_at.trim_ascii_start().len());
                if !self.incomplete && self.broken(input) && end >= width {
                    self.incomplete = (width..=end).any(|i| {
                        (input[i..].starts_with(b"[") || input[i..].starts_with(b"<<"))
                            && self.broken(&input[i..])
                    });
                }
            }
            [b'<', ..] if !self.broken(input) && (self.angle == 0 || input.len() < self.angle) => {
                match memchr::memchr(b'>', input) {
                    Some(at) => self.angle = input.len() - at,
                    None => self.no_angle = input.len(),
                }
            }
            _ => {}
        }
    }

    fn operand<'a>(&self, input: &'a [u8]) -> IResult<&'a [u8], Object> {
        // The marks stand at the opener, also where a comment is before it.
        let at = crate::lexer::skip_ws(input);
        if self.broken(at) || self.known(at) {
            return Err(nom::Err::Error(nom::error::Error::new(
                input,
                nom::error::ErrorKind::Tag,
            )));
        }
        parse_object(input)
    }

    /// ISO 32000-1 §7.3.6–7 and §7.8.2. An operator cannot occur inside
    /// an operand. After a failure, scan this suffix once, marking the
    /// openers still unpaired at the next operator or EOF. Every retry
    /// ends at the same byte. No index or depth check on a good stream.
    #[cold]
    fn index_containers(&mut self, input: &[u8]) {
        if !self.containers.is_empty() {
            return;
        }
        self.containers.resize(input.len() / 64 + 1, 0);
        // Stack of occupied words instead of one pointer per opener.
        // The lowest bit of the last word is the most recent opener.
        let mut stack = Vec::new();
        let mut boundary = 0;
        let mut i = 0;
        while i < input.len() {
            let n = input.len() - i;
            let width = match input[i] {
                b'(' => {
                    if let Some(end) = self.skip(input, i) {
                        i = end;
                    } else {
                        // A delimiter inside an unclosed literal cannot
                        // close any of the surrounding containers.
                        boundary = i;
                        i += 1;
                    }
                    continue;
                }
                b'%' => {
                    i += memchr::memchr2(b'\n', b'\r', &input[i..]).unwrap_or(n);
                    continue;
                }
                b'/' => {
                    i = skip_name_raw(input, i);
                    continue;
                }
                c if is_operator_start(c) => {
                    // true, false, null and R can be part of objects.
                    // Other bare words are not array elements. Even a
                    // later ']' cannot close an array across an ET.
                    let start = i;
                    i += 1;
                    while i < input.len() && is_operator_start(input[i]) {
                        i += 1;
                    }
                    if !matches!(&input[start..i], b"true" | b"false" | b"null" | b"R") {
                        boundary = i;
                    }
                    continue;
                }
                b'<' if input.get(i + 1) != Some(&b'<') => {
                    if let Some(end) = self.hex(input, i) {
                        i = end;
                    } else {
                        boundary = i;
                        i += 1;
                    }
                    continue;
                }
                b'[' | b'<' => {
                    if self.containers[n / 64] == 0 {
                        stack.push(n / 64);
                    }
                    self.containers[n / 64] |= 1 << (n % 64);
                    if input[i] == b'[' {
                        1
                    } else {
                        2
                    }
                }
                b']' | b'>' => {
                    if input[i] == b'>' && input.get(i + 1) != Some(&b'>') {
                        i += 1;
                        continue;
                    }
                    if let Some(&word) = stack.last() {
                        let bits = &mut self.containers[word];
                        let at = input.len() - (word * 64 + bits.trailing_zeros() as usize);
                        if at >= boundary && (input[at] == b'[') == (input[i] == b']') {
                            *bits &= *bits - 1;
                            if *bits == 0 {
                                stack.pop();
                            }
                        }
                    }
                    if input[i] == b']' {
                        1
                    } else {
                        2
                    }
                }
                _ => 1,
            };
            i += width;
        }
        // A one-byte retry at the second '<' of a failed dictionary
        // must not treat the rest of the stream as a long hex string.
        for word in stack.into_iter().rev() {
            let mut bits = self.containers[word];
            while bits != 0 {
                let n = word * 64 + bits.trailing_zeros() as usize;
                if input[input.len() - n] == b'<' {
                    self.containers[(n - 1) / 64] |= 1 << ((n - 1) % 64);
                }
                bits &= bits - 1;
            }
        }
    }

    fn hex(&mut self, data: &[u8], i: usize) -> Option<usize> {
        let n = data.len() - i;
        if self.broken(&data[i..]) {
            return None;
        }
        let end = skip_hex_string_raw(data, i);
        if end.is_none() {
            self.no_angle = n;
        }
        end
    }

    fn container(&mut self, data: &[u8], i: usize) -> Option<usize> {
        let input = &data[i..];
        if self.broken(input) {
            return None;
        }
        let end = if data[i] == b'[' {
            skip_array_raw(data, i)
        } else {
            skip_dict_raw(data, i)
        };
        if end.is_none() {
            self.index_containers(input);
        }
        end
    }
}

// ── Raw index-returning skip functions ─────────────────────────────────────
//
// Same logic as the nom-based skip_*() functions above, but return a new
// index position instead of IResult. On malformed input, Option variants
// return None so the caller can skip one byte (matching current error
// recovery).

pub(crate) fn skip_literal_string_raw(data: &[u8], mut i: usize) -> Option<usize> {
    i += 1; // past opening '('
    let mut depth: u32 = 1;
    while i < data.len() && depth > 0 {
        match data[i] {
            b'\\' if i + 1 < data.len() => i += 2,
            b'(' => {
                depth += 1;
                i += 1;
            }
            b')' => {
                depth -= 1;
                i += 1;
            }
            _ => i += 1,
        }
    }
    if depth == 0 {
        Some(i)
    } else {
        None
    }
}

pub(crate) fn skip_hex_string_raw(data: &[u8], mut i: usize) -> Option<usize> {
    i += 1; // past opening '<'
    while i < data.len() {
        if data[i] == b'>' {
            return Some(i + 1);
        }
        i += 1;
    }
    None
}

#[inline]
pub(crate) fn skip_name_raw(data: &[u8], mut i: usize) -> usize {
    i += 1; // past '/'
    while i < data.len() && !is_whitespace_or_delimiter(data[i]) {
        i += 1;
    }
    i
}

fn skip_array_raw(data: &[u8], i: usize) -> Option<usize> {
    let mut pos = i + 1; // past opening '['
    let mut depth: u32 = 1;
    while pos < data.len() && depth > 0 {
        match data[pos] {
            b'[' => {
                depth += 1;
                pos += 1;
            }
            b']' => {
                depth -= 1;
                pos += 1;
            }
            b'(' => {
                pos += 1;
                let mut str_depth: u32 = 1;
                while pos < data.len() && str_depth > 0 {
                    match data[pos] {
                        b'\\' if pos + 1 < data.len() => pos += 2,
                        b'(' => {
                            str_depth += 1;
                            pos += 1;
                        }
                        b')' => {
                            str_depth -= 1;
                            pos += 1;
                        }
                        _ => pos += 1,
                    }
                }
            }
            b'<' if pos + 1 < data.len() && data[pos + 1] == b'<' => {
                pos += 2;
                let mut dict_depth: u32 = 1;
                while pos + 1 < data.len() && dict_depth > 0 {
                    if data[pos] == b'<' && data[pos + 1] == b'<' {
                        dict_depth += 1;
                        pos += 2;
                    } else if data[pos] == b'>' && data[pos + 1] == b'>' {
                        dict_depth -= 1;
                        pos += 2;
                    } else {
                        pos += 1;
                    }
                }
            }
            b'<' => {
                pos += 1;
                while pos < data.len() && data[pos] != b'>' {
                    pos += 1;
                }
                if pos < data.len() {
                    pos += 1;
                }
            }
            _ => pos += 1,
        }
    }
    if depth == 0 {
        Some(pos)
    } else {
        None
    }
}

fn skip_dict_raw(data: &[u8], i: usize) -> Option<usize> {
    let mut pos = i + 2; // past opening '<<'
    let mut depth: u32 = 1;
    while pos < data.len() && depth > 0 {
        if pos + 1 < data.len() && data[pos] == b'<' && data[pos + 1] == b'<' {
            depth += 1;
            pos += 2;
        } else if pos + 1 < data.len() && data[pos] == b'>' && data[pos + 1] == b'>' {
            depth -= 1;
            pos += 2;
        } else if data[pos] == b'(' {
            pos += 1;
            let mut str_depth: u32 = 1;
            while pos < data.len() && str_depth > 0 {
                match data[pos] {
                    b'\\' if pos + 1 < data.len() => pos += 2,
                    b'(' => {
                        str_depth += 1;
                        pos += 1;
                    }
                    b')' => {
                        str_depth -= 1;
                        pos += 1;
                    }
                    _ => pos += 1,
                }
            }
        } else if data[pos] == b'<' {
            pos += 1;
            while pos < data.len() && data[pos] != b'>' {
                pos += 1;
            }
            if pos < data.len() {
                pos += 1;
            }
        } else {
            pos += 1;
        }
    }
    if depth == 0 {
        Some(pos)
    } else {
        None
    }
}

// ── Fast BT/ET block parser ────────────────────────────────────────────
//
// Hand-written byte-level parser for operators inside text blocks.
// Avoids the nom tokenizer overhead (~3-5x faster than parse_operator_with_operands)
// by parsing numbers inline, skipping indirect-reference lookahead, and matching
// operator names as raw bytes.

/// Operand type for the fast parser's operand stack.
/// Uses `f32` for numbers and `Vec<u8>` for strings to avoid full Object creation.
enum FastOperand {
    Number(f32),
    /// Raw string bytes (already decoded from literal or hex encoding)
    StringBytes(Vec<u8>),
    /// Name string (without leading `/`)
    Name(String),
    /// Array of TextElements (for TJ operator)
    TextArray(Vec<TextElement>),
}

/// Parse a float directly from bytes. Returns (value, bytes_consumed).
#[inline]
pub(crate) fn parse_float_fast(data: &[u8]) -> Option<(f32, usize)> {
    let mut i = 0;
    let negative = if i < data.len() && (data[i] == b'-' || data[i] == b'+') {
        let neg = data[i] == b'-';
        i += 1;
        neg
    } else {
        false
    };

    let start = i;
    let mut int_part: f64 = 0.0;
    while i < data.len() && data[i].is_ascii_digit() {
        int_part = int_part * 10.0 + (data[i] - b'0') as f64;
        i += 1;
    }

    let mut frac_part: f64 = 0.0;
    let mut frac_scale: f64 = 1.0;
    if i < data.len() && data[i] == b'.' {
        i += 1;
        while i < data.len() && data[i].is_ascii_digit() {
            frac_part = frac_part * 10.0 + (data[i] - b'0') as f64;
            frac_scale *= 10.0;
            i += 1;
        }
    }

    if i == start {
        return None; // no digits consumed
    }

    let value = int_part + frac_part / frac_scale;
    let value = if negative { -value } else { value };
    Some((value as f32, i))
}

/// Parse a literal string `(...)` from bytes. Returns (decoded_bytes, position_after_close_paren).
#[inline]
pub(crate) fn parse_literal_string_fast(data: &[u8], start: usize) -> Option<(Vec<u8>, usize)> {
    let mut i = start + 1; // past opening '('
    let mut depth: u32 = 1;

    // Fast path: scan for simple strings without escapes or nested parens.
    // Most PDF strings are simple ASCII text like "(Hello)" or single chars like "(A)".
    let scan_start = i;
    while i < data.len() {
        match data[i] {
            b')' => {
                // Simple string — no escapes, no nesting
                return Some((data[scan_start..i].to_vec(), i + 1));
            }
            b'\\' | b'(' => break, // needs complex handling
            _ => i += 1,
        }
    }

    // Slow path: string has escapes or nested parens
    i = scan_start;
    let mut result = Vec::new();
    while i < data.len() && depth > 0 {
        match data[i] {
            b'\\' if i + 1 < data.len() => {
                match data[i + 1] {
                    b'n' => {
                        result.push(b'\n');
                        i += 2;
                    }
                    b'r' => {
                        result.push(b'\r');
                        i += 2;
                    }
                    b't' => {
                        result.push(b'\t');
                        i += 2;
                    }
                    b'b' => {
                        result.push(0x08);
                        i += 2;
                    }
                    b'f' => {
                        result.push(0x0C);
                        i += 2;
                    }
                    b'(' => {
                        result.push(b'(');
                        i += 2;
                    }
                    b')' => {
                        result.push(b')');
                        i += 2;
                    }
                    b'\\' => {
                        result.push(b'\\');
                        i += 2;
                    }
                    b'0'..=b'7' => {
                        // Octal escape
                        let mut octal: u32 = (data[i + 1] - b'0') as u32;
                        let mut j = i + 2;
                        for _ in 0..2 {
                            if j < data.len() && (b'0'..=b'7').contains(&data[j]) {
                                octal = octal * 8 + (data[j] - b'0') as u32;
                                j += 1;
                            } else {
                                break;
                            }
                        }
                        result.push((octal & 0xFF) as u8);
                        i = j;
                    }
                    b'\r' => {
                        i += 2;
                        if i < data.len() && data[i] == b'\n' {
                            i += 1;
                        }
                    }
                    b'\n' => {
                        i += 2;
                    }
                    _ => {
                        result.push(data[i + 1]);
                        i += 2;
                    }
                }
            }
            b'(' => {
                depth += 1;
                result.push(b'(');
                i += 1;
            }
            b')' => {
                depth -= 1;
                if depth > 0 {
                    result.push(b')');
                }
                i += 1;
            }
            _ => {
                result.push(data[i]);
                i += 1;
            }
        }
    }
    if depth == 0 {
        Some((result, i))
    } else {
        None
    }
}

/// Parse a hex string `<...>` from bytes. Returns (decoded_bytes, position_after_close_angle).
#[inline]
pub(crate) fn parse_hex_string_fast(data: &[u8], start: usize) -> Option<(Vec<u8>, usize)> {
    let mut i = start + 1; // past opening '<'
    let mut result = Vec::new();
    let mut high_nibble: Option<u8> = None;
    // Another '<' stands before the '>'.
    let mut late = false;
    while i < data.len() {
        let b = data[i];
        if b == b'>' {
            // If odd number of hex digits, append 0 to make final byte
            if let Some(h) = high_nibble {
                result.push(h << 4);
            }
            return Some((result, i + 1));
        }
        if b == b'<' && !late {
            // Only digits and white space stand in the string (7.3.4.3), so
            // a '>' is lost. Go on to the next one if that is near. A page
            // of openers must not be read to its end for each of them.
            let near = &data[i..data.len().min(i + 4096)];
            late = memchr::memchr(b'>', near).is_some();
            if !late {
                return None;
            }
        }
        if let Some(nibble) = hex_nibble(b) {
            match high_nibble {
                None => high_nibble = Some(nibble),
                Some(h) => {
                    result.push((h << 4) | nibble);
                    high_nibble = None;
                }
            }
        }
        // Skip whitespace and other non-hex chars
        i += 1;
    }
    None
}

#[inline]
fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Parse a TJ array `[...]` from bytes. Returns (elements, position_after_close_bracket).
fn parse_tj_array_fast<const CHECK: bool>(
    data: &[u8],
    start: usize,
    recovery: &LiteralRecovery,
) -> Option<(Vec<TextElement>, usize)> {
    let mut i = start + 1; // past opening '['
    let mut elements = Vec::new();
    let mut late = false;
    loop {
        // Skip whitespace
        while i < data.len() && is_whitespace(data[i]) {
            i += 1;
        }
        if i >= data.len() {
            return None;
        }

        match data[i] {
            b']' => return Some((elements, i + 1)),
            // Keep the existing leniency for stray punctuation in a TJ
            // array, but never absorb a later text object into this one.
            b'E' | b'B'
                if matches!(data.get(i..i + 2), Some(b"ET" | b"BT"))
                    && is_whitespace_or_delimiter(data[i - 1])
                    && data
                        .get(i + 2)
                        .is_none_or(|&b| is_whitespace_or_delimiter(b)) =>
            {
                return None;
            }
            b'(' => {
                if CHECK && recovery.known(&data[i..]) {
                    return None;
                }
                if let Some((bytes, end)) = parse_literal_string_fast(data, i) {
                    elements.push(TextElement::String(bytes));
                    i = end;
                } else {
                    return None;
                }
            }
            b'<' => {
                if let Some((bytes, end)) = parse_hex_string_fast(data, i) {
                    // One lost '>' does not lose the text around it. With more
                    // of them each array of a page could be read to its end.
                    let open = memchr::memchr(b'<', &data[i + 1..end]).is_some();
                    if open && std::mem::replace(&mut late, true) {
                        return None;
                    }
                    elements.push(TextElement::String(bytes));
                    i = end;
                } else {
                    return None;
                }
            }
            b'0'..=b'9' | b'.' | b'+' | b'-' => {
                if let Some((num, consumed)) = parse_float_fast(&data[i..]) {
                    elements.push(TextElement::Offset(num));
                    i += consumed;
                } else {
                    return None;
                }
            }
            // Modified by DocTwill: a comment shows nothing.
            b'%' => {
                let line = memchr::memchr2(b'\n', b'\r', &data[i..]);
                i = line.map_or(data.len(), |length| i + length);
            }
            _ => {
                // Skip unknown token
                i += 1;
            }
        }
    }
}

/// Parse a name `/Name` from bytes. Returns (name_string, position_after_name).
#[inline]
fn parse_name_fast(data: &[u8], start: usize) -> (String, usize) {
    let mut i = start + 1; // past '/'
    let name_start = i;
    while i < data.len() && !is_whitespace_or_delimiter(data[i]) {
        i += 1;
    }
    (name_text(&data[name_start..i]), i)
}

/// Modified by DocTwill: keep an operand. No text operator has eight, and an
/// operator takes those right before it.
fn push_operand(operands: &mut [Option<FastOperand>; 8], count: &mut usize, operand: FastOperand) {
    if *count == operands.len() {
        operands.rotate_left(1);
        *count -= 1;
    }
    operands[*count] = Some(operand);
    *count += 1;
}

/// Fast parser for a single operator inside a BT/ET text block.
///
/// Returns `Some((remaining_input, operator))` on success, `None` on failure
/// (caller should fall back to the generic `parse_operator_with_operands`).
fn parse_text_operator_fast<'a, const CHECK: bool>(
    input: &'a [u8],
    recovery: &LiteralRecovery,
) -> Option<(&'a [u8], Operator)> {
    let mut pos = 0;
    // Small inline operand stack (max 8 operands for any PDF operator)
    let mut operands: [Option<FastOperand>; 8] = [None, None, None, None, None, None, None, None];
    let mut op_count: usize = 0;

    loop {
        // Skip whitespace
        while pos < input.len() && is_whitespace(input[pos]) {
            pos += 1;
        }
        if pos >= input.len() {
            return None;
        }

        let b = input[pos];
        match b {
            // Number operand
            b'0'..=b'9' | b'.' | b'+' | b'-' => {
                // Quick check: a lone '-' or '+' followed by non-digit is not a number
                if (b == b'-' || b == b'+')
                    && (pos + 1 >= input.len()
                        || (!input[pos + 1].is_ascii_digit() && input[pos + 1] != b'.'))
                {
                    return None; // fallback
                }
                if let Some((num, consumed)) = parse_float_fast(&input[pos..]) {
                    push_operand(&mut operands, &mut op_count, FastOperand::Number(num));
                    pos += consumed;
                } else {
                    return None;
                }
            }
            // Literal string
            b'(' => {
                if CHECK && recovery.known(&input[pos..]) {
                    return None;
                }
                if let Some((bytes, end)) = parse_literal_string_fast(input, pos) {
                    push_operand(
                        &mut operands,
                        &mut op_count,
                        FastOperand::StringBytes(bytes),
                    );
                    pos = end;
                } else {
                    return None;
                }
            }
            // Hex string
            b'<' => {
                // Check it's not a dict <<
                if pos + 1 < input.len() && input[pos + 1] == b'<' {
                    return None; // dict — fall back to generic parser
                }
                if recovery.broken(&input[pos..]) {
                    return None;
                }
                if let Some((bytes, end)) = parse_hex_string_fast(input, pos) {
                    push_operand(
                        &mut operands,
                        &mut op_count,
                        FastOperand::StringBytes(bytes),
                    );
                    pos = end;
                } else {
                    return None;
                }
            }
            // Name
            b'/' => {
                let (name, end) = parse_name_fast(input, pos);
                push_operand(&mut operands, &mut op_count, FastOperand::Name(name));
                pos = end;
            }
            // Array (for TJ)
            b'[' => {
                if recovery.broken(&input[pos..]) {
                    return None;
                }
                if let Some((elements, end)) = parse_tj_array_fast::<CHECK>(input, pos, recovery) {
                    push_operand(
                        &mut operands,
                        &mut op_count,
                        FastOperand::TextArray(elements),
                    );
                    pos = end;
                } else {
                    return None;
                }
            }
            // Operator name
            c if c.is_ascii_alphabetic() || c == b'\'' || c == b'"' || c == b'*' => {
                let op_start = pos;
                while pos < input.len()
                    && (input[pos].is_ascii_alphanumeric()
                        || input[pos] == b'\''
                        || input[pos] == b'"'
                        || input[pos] == b'*')
                {
                    pos += 1;
                }
                let op_bytes = &input[op_start..pos];
                let rest = &input[pos..];

                // Keywords that are operands, not operators
                if op_bytes == b"true" || op_bytes == b"false" || op_bytes == b"null" {
                    // These are operand values — skip them (rare in text blocks)
                    continue;
                }

                // Modified by DocTwill: an operator takes the operands right before
                // it, so many as it has.
                let last = op_count.saturating_sub(1);
                let number = |of: usize, i: usize, other: f32| {
                    let operand = operands.get(op_count.saturating_sub(of) + i);
                    match operand.and_then(Option::as_ref) {
                        Some(FastOperand::Number(n)) => *n,
                        _ => other,
                    }
                };
                // Match operator and build typed variant
                let operator = match op_bytes {
                    b"ET" => Operator::EndText,
                    b"BT" => Operator::BeginText,
                    b"Tf" => {
                        let first = op_count.saturating_sub(2);
                        let font = match &operands[first] {
                            Some(FastOperand::Name(n)) => n.clone(),
                            _ => String::new(),
                        };
                        let size = match &operands[first + 1] {
                            Some(FastOperand::Number(n)) => *n,
                            // Font name might be in slot 0 and size in slot 1,
                            // but if only one operand, try it as the font name
                            _ => 12.0,
                        };
                        Operator::Tf { font, size }
                    }
                    b"Td" => {
                        let (tx, ty) = (number(2, 0, 0.0), number(2, 1, 0.0));
                        Operator::Td { tx, ty }
                    }
                    b"TD" => {
                        let (tx, ty) = (number(2, 0, 0.0), number(2, 1, 0.0));
                        Operator::TD { tx, ty }
                    }
                    b"Tm" => Operator::Tm {
                        a: number(6, 0, 1.0),
                        b: number(6, 1, 0.0),
                        c: number(6, 2, 0.0),
                        d: number(6, 3, 1.0),
                        e: number(6, 4, 0.0),
                        f: number(6, 5, 0.0),
                    },
                    b"T*" => Operator::TStar,
                    // Modified by DocTwill: viewers show the operand right
                    // before the operator, and nobody sees others before it.
                    b"Tj" => {
                        let text = match operands[last].take() {
                            Some(FastOperand::StringBytes(b)) => b,
                            _ => Vec::new(),
                        };
                        Operator::Tj { text }
                    }
                    b"TJ" => {
                        let array = match operands[last].take() {
                            Some(FastOperand::TextArray(a)) => a,
                            _ => Vec::new(),
                        };
                        Operator::TJ { array }
                    }
                    b"'" => {
                        let text = match operands[last].take() {
                            Some(FastOperand::StringBytes(b)) => b,
                            _ => Vec::new(),
                        };
                        Operator::Quote { text }
                    }
                    b"\"" => {
                        let (word_space, char_space) = (number(3, 0, 0.0), number(3, 1, 0.0));
                        let text = match operands[last].take() {
                            Some(FastOperand::StringBytes(b)) => b,
                            _ => Vec::new(),
                        };
                        Operator::DoubleQuote {
                            word_space,
                            char_space,
                            text,
                        }
                    }
                    b"Tc" => {
                        let char_space = number(1, 0, 0.0);
                        Operator::Tc { char_space }
                    }
                    b"Tw" => {
                        let word_space = number(1, 0, 0.0);
                        Operator::Tw { word_space }
                    }
                    b"Tz" => {
                        let scale = number(1, 0, 100.0);
                        Operator::Tz { scale }
                    }
                    b"TL" => {
                        let leading = number(1, 0, 0.0);
                        Operator::TL { leading }
                    }
                    b"Tr" => {
                        let render = number(1, 0, 0.0) as u8;
                        Operator::Tr { render }
                    }
                    b"Ts" => {
                        let rise = number(1, 0, 0.0);
                        Operator::Ts { rise }
                    }
                    b"q" => Operator::SaveState,
                    b"Q" => Operator::RestoreState,
                    b"cm" => {
                        let get_n = |i: usize, def: f32| match &operands[i] {
                            Some(FastOperand::Number(n)) => *n,
                            _ => def,
                        };
                        Operator::Cm {
                            a: get_n(0, 1.0),
                            b: get_n(1, 0.0),
                            c: get_n(2, 0.0),
                            d: get_n(3, 1.0),
                            e: get_n(4, 0.0),
                            f: get_n(5, 0.0),
                        }
                    }
                    b"rg" => {
                        let get_n = |i: usize| match &operands[i] {
                            Some(FastOperand::Number(n)) => *n,
                            _ => 0.0,
                        };
                        Operator::SetFillRgb {
                            r: get_n(0),
                            g: get_n(1),
                            b: get_n(2),
                        }
                    }
                    b"RG" => {
                        let get_n = |i: usize| match &operands[i] {
                            Some(FastOperand::Number(n)) => *n,
                            _ => 0.0,
                        };
                        Operator::SetStrokeRgb {
                            r: get_n(0),
                            g: get_n(1),
                            b: get_n(2),
                        }
                    }
                    b"g" => {
                        let gray = match &operands[0] {
                            Some(FastOperand::Number(n)) => *n,
                            _ => 0.0,
                        };
                        Operator::SetFillGray { gray }
                    }
                    b"G" => {
                        let gray = match &operands[0] {
                            Some(FastOperand::Number(n)) => *n,
                            _ => 0.0,
                        };
                        Operator::SetStrokeGray { gray }
                    }
                    b"k" => {
                        let get_n = |i: usize| match &operands[i] {
                            Some(FastOperand::Number(n)) => *n,
                            _ => 0.0,
                        };
                        Operator::SetFillCmyk {
                            c: get_n(0),
                            m: get_n(1),
                            y: get_n(2),
                            k: get_n(3),
                        }
                    }
                    b"K" => {
                        let get_n = |i: usize| match &operands[i] {
                            Some(FastOperand::Number(n)) => *n,
                            _ => 0.0,
                        };
                        Operator::SetStrokeCmyk {
                            c: get_n(0),
                            m: get_n(1),
                            y: get_n(2),
                            k: get_n(3),
                        }
                    }
                    b"cs" => {
                        let name = match &operands[0] {
                            Some(FastOperand::Name(n)) => n.clone(),
                            _ => "DeviceGray".to_string(),
                        };
                        Operator::SetFillColorSpace { name }
                    }
                    b"CS" => {
                        let name = match &operands[0] {
                            Some(FastOperand::Name(n)) => n.clone(),
                            _ => "DeviceGray".to_string(),
                        };
                        Operator::SetStrokeColorSpace { name }
                    }
                    b"sc" => {
                        let components: Vec<f32> = operands[..op_count]
                            .iter()
                            .filter_map(|o| match o {
                                Some(FastOperand::Number(n)) => Some(*n),
                                _ => None,
                            })
                            .collect();
                        Operator::SetFillColor { components }
                    }
                    b"SC" => {
                        let components: Vec<f32> = operands[..op_count]
                            .iter()
                            .filter_map(|o| match o {
                                Some(FastOperand::Number(n)) => Some(*n),
                                _ => None,
                            })
                            .collect();
                        Operator::SetStrokeColor { components }
                    }
                    b"scn" => {
                        let name = match &operands[op_count.saturating_sub(1)] {
                            Some(FastOperand::Name(n)) => Some(n.clone()),
                            _ => None,
                        };
                        let components: Vec<f32> = operands[..op_count]
                            .iter()
                            .filter_map(|o| match o {
                                Some(FastOperand::Number(n)) => Some(*n),
                                _ => None,
                            })
                            .collect();
                        Operator::SetFillColorN {
                            components,
                            name: name.map(Box::new),
                        }
                    }
                    b"SCN" => {
                        let name = match &operands[op_count.saturating_sub(1)] {
                            Some(FastOperand::Name(n)) => Some(n.clone()),
                            _ => None,
                        };
                        let components: Vec<f32> = operands[..op_count]
                            .iter()
                            .filter_map(|o| match o {
                                Some(FastOperand::Number(n)) => Some(*n),
                                _ => None,
                            })
                            .collect();
                        Operator::SetStrokeColorN {
                            components,
                            name: name.map(Box::new),
                        }
                    }
                    b"gs" => {
                        let dict_name = match &operands[0] {
                            Some(FastOperand::Name(n)) => n.clone(),
                            _ => String::new(),
                        };
                        Operator::SetExtGState { dict_name }
                    }
                    b"Do" => {
                        // See the nom-parser "Do" arm in `build_operator` for why
                        // this reads the last operand, not operands[0].
                        let name = match &operands[op_count.saturating_sub(1)] {
                            Some(FastOperand::Name(n)) => n.clone(),
                            _ => String::new(),
                        };
                        Operator::Do { name }
                    }
                    b"w" => {
                        let width = match &operands[0] {
                            Some(FastOperand::Number(n)) => *n,
                            _ => 1.0,
                        };
                        Operator::SetLineWidth { width }
                    }
                    b"J" => {
                        let cap_style = match &operands[0] {
                            Some(FastOperand::Number(n)) => *n as u8,
                            _ => 0,
                        };
                        Operator::SetLineCap { cap_style }
                    }
                    b"j" => {
                        let join_style = match &operands[0] {
                            Some(FastOperand::Number(n)) => *n as u8,
                            _ => 0,
                        };
                        Operator::SetLineJoin { join_style }
                    }
                    b"i" => {
                        let tolerance = match &operands[0] {
                            Some(FastOperand::Number(n)) => *n,
                            _ => 0.0,
                        };
                        Operator::SetFlatness { tolerance }
                    }
                    _ => {
                        // Unknown operator inside BT/ET — fall back to generic parser
                        return None;
                    }
                };

                return Some((rest, operator));
            }
            _ => {
                // Unknown byte — fall back to generic parser
                return None;
            }
        }
    }
}

// Byte classification for fast graphics scanning.
// 0 = skip (whitespace, digits, dot, sign) — bulk-skippable
// 1 = alpha/quote/star — operator start
// 2 = '(' — literal string start
// 3 = '<' — hex string or dict start
// 4 = '[' — array start
// 5 = '/' — name start
// 6 = '%' — comment start
// 7 = other (unknown byte)
pub(crate) const SCAN_SKIP: u8 = 0;
pub(crate) const SCAN_ALPHA: u8 = 1;
pub(crate) const SCAN_PAREN: u8 = 2;
pub(crate) const SCAN_ANGLE: u8 = 3;
pub(crate) const SCAN_BRACKET: u8 = 4;
pub(crate) const SCAN_SLASH: u8 = 5;
pub(crate) const SCAN_PERCENT: u8 = 6;
const SCAN_OTHER: u8 = 7;

pub(crate) static BYTE_CLASS: [u8; 256] = {
    let mut t = [SCAN_OTHER; 256];
    // Whitespace
    t[b' ' as usize] = SCAN_SKIP;
    t[b'\t' as usize] = SCAN_SKIP;
    t[b'\n' as usize] = SCAN_SKIP;
    t[b'\r' as usize] = SCAN_SKIP;
    t[0x00] = SCAN_SKIP; // null
    t[0x0C] = SCAN_SKIP; // form feed
                         // Digits
    t[b'0' as usize] = SCAN_SKIP;
    t[b'1' as usize] = SCAN_SKIP;
    t[b'2' as usize] = SCAN_SKIP;
    t[b'3' as usize] = SCAN_SKIP;
    t[b'4' as usize] = SCAN_SKIP;
    t[b'5' as usize] = SCAN_SKIP;
    t[b'6' as usize] = SCAN_SKIP;
    t[b'7' as usize] = SCAN_SKIP;
    t[b'8' as usize] = SCAN_SKIP;
    t[b'9' as usize] = SCAN_SKIP;
    // Number punctuation
    t[b'.' as usize] = SCAN_SKIP;
    t[b'+' as usize] = SCAN_SKIP;
    t[b'-' as usize] = SCAN_SKIP;
    // Alpha (uppercase)
    let mut c = b'A';
    while c <= b'Z' {
        t[c as usize] = SCAN_ALPHA;
        c += 1;
    }
    // Alpha (lowercase)
    c = b'a';
    while c <= b'z' {
        t[c as usize] = SCAN_ALPHA;
        c += 1;
    }
    // Quote/star operators
    t[b'\'' as usize] = SCAN_ALPHA;
    t[b'"' as usize] = SCAN_ALPHA;
    t[b'*' as usize] = SCAN_ALPHA;
    // Delimiters
    t[b'(' as usize] = SCAN_PAREN;
    t[b'<' as usize] = SCAN_ANGLE;
    t[b'[' as usize] = SCAN_BRACKET;
    t[b'/' as usize] = SCAN_SLASH;
    t[b'%' as usize] = SCAN_PERCENT;
    t
};

fn scan_graphics_region<'a>(
    data: &'a [u8],
    consecutive_errors: &mut usize,
    literals: &mut LiteralRecovery,
) -> ScanResult<'a> {
    let mut i: usize = 0;
    let mut operand_start: usize = 0;
    let mut deferred_depth: u32 = 0;
    let mut deferred_start: usize = 0;
    let len = data.len();

    loop {
        // Bulk-skip whitespace, digits, dots, signs — the most common bytes in graphics streams
        while i < len && BYTE_CLASS[data[i] as usize] == SCAN_SKIP {
            i += 1;
        }
        if i >= len {
            return ScanResult::EndOfData;
        }

        match BYTE_CLASS[data[i] as usize] {
            SCAN_ALPHA => {
                let first_byte = data[i];
                let second_is_non_alpha =
                    i + 1 >= len || BYTE_CLASS[data[i + 1] as usize] != SCAN_ALPHA;

                // Fast path for common single-char skippable operators.
                // Avoids reading the full operator name and is_skippable check.
                // Path: m(moveto), l(lineto), c(curveto), v/y(curves), h(close)
                // Paint: f/F(fill), B/b(fill+stroke), S/s(stroke), n(endpath), W(clip)
                // State: w(linewidth), d(dash), i(flatness), J/j(cap/join), M(miter)
                // Note: q/Q excluded (need deferred depth tracking). g/G/k/K
                // (gray/cmyk fill-color) also excluded - they mutate persistent
                // colour state that must reach a later BT/Tj when found outside
                // a q/Q scope (see is_color_op_bytes below); they fall through to
                // the slow alpha-scan path so that check can see them.
                // Modified by DocTwill: outside q/Q the width of the lines holds for the
                // outlines of the letters behind it.
                if first_byte == b'w' && second_is_non_alpha && deferred_depth == 0 {
                    if let Some([width]) = parse_floats::<1>(&data[operand_start..i]) {
                        return ScanResult::SimpleOp {
                            op: Operator::SetLineWidth { width },
                            rest: &data[i + 1..],
                        };
                    }
                }
                // Outside q/Q a clipping rectangle is not replayed by the
                // deferred graphics pass. Keep its clip operator for text
                // visibility checks just as that pass does inside a save.
                if first_byte == b'W' && second_is_non_alpha && deferred_depth == 0 {
                    let even = data.get(i + 1) == Some(&b'*');
                    return ScanResult::SimpleOp {
                        op: if even {
                            Operator::ClipEvenOdd
                        } else {
                            Operator::ClipNonZero
                        },
                        rest: &data[i + 1 + usize::from(even)..],
                    };
                }
                if deferred_depth == 0
                    && second_is_non_alpha
                    && matches!(first_byte, b'n' | b'f' | b'F' | b'B' | b'b' | b'S' | b's')
                {
                    // No bounds from a previously painted path may leak
                    // into the next clipping path.
                    let star = data.get(i + 1) == Some(&b'*');
                    return ScanResult::SimpleOp {
                        op: Operator::EndPath,
                        rest: &data[i + 1 + usize::from(star)..],
                    };
                }
                if second_is_non_alpha
                    && matches!(
                        first_byte,
                        b'm' | b'l'
                            | b'c'
                            | b'v'
                            | b'y'
                            | b'h'
                            | b'f'
                            | b'F'
                            | b'B'
                            | b'b'
                            | b'S'
                            | b's'
                            | b'n'
                            | b'W'
                            | b'w'
                            | b'd'
                            | b'i'
                            | b'J'
                            | b'j'
                            | b'M'
                    )
                {
                    i += 1;
                    *consecutive_errors = 0;
                    operand_start = i;
                    continue;
                }

                let op_start = i;
                while i < len
                    && (data[i].is_ascii_alphanumeric()
                        || data[i] == b'\''
                        || data[i] == b'"'
                        || data[i] == b'*')
                {
                    i += 1;
                }
                let op = &data[op_start..i];

                // Keyword operands — not operators
                if op == b"true" || op == b"false" || op == b"null" {
                    *consecutive_errors = 0;
                    continue;
                }

                *consecutive_errors = 0;

                if op == b"q" {
                    if deferred_depth == 0 {
                        deferred_start = operand_start;
                    }
                    deferred_depth += 1;
                    operand_start = i;
                    continue;
                } else if op == b"Q" {
                    if deferred_depth > 0 {
                        deferred_depth -= 1;
                        operand_start = i;
                        continue;
                    }
                    // Unmatched Q outside deferred — emit directly.
                    // Q has no operands; NeedFullParse invokes full nom parser
                    // for a trivial no-operand op (116K triggers for Penrose).
                    return ScanResult::SimpleOp {
                        op: Operator::RestoreState,
                        rest: &data[i..],
                    };
                } else if deferred_depth > 0 {
                    // Inside a deferred q block — check if this op needs flushing
                    if op == b"cm" || op == b"gs" || is_skippable_graphics_op_bytes(op) {
                        operand_start = i;
                        continue;
                    }
                    return ScanResult::DeferredThenText {
                        deferred_start: &data[deferred_start..],
                        trigger_start: &data[operand_start..],
                    };
                } else if op == b"BT" {
                    return ScanResult::FoundBT { rest: &data[i..] };
                } else if op == b"BI" {
                    return ScanResult::InlineImage { rest: &data[i..] };
                } else if op == b"cm" {
                    // ConcatMatrix: parse 6 floats inline to avoid nom overhead
                    // (171K triggers/PDF for Murphy). Falls back to NeedFullParse
                    // on malformed operands.
                    if let Some((a, b, c, d, e, f)) =
                        parse_six_floats(&data[operand_start..op_start])
                    {
                        return ScanResult::SimpleOp {
                            op: Operator::Cm { a, b, c, d, e, f },
                            rest: &data[i..],
                        };
                    }
                    return ScanResult::NeedFullParse {
                        operand_start: &data[operand_start..],
                        after_op: &data[i..],
                    };
                } else if op == b"re" {
                    // A path may join several rectangles before W. Pass
                    // every rectangle to the clip bounds calculation.
                    if let Some([x, y, width, height]) =
                        parse_floats::<4>(&data[operand_start..op_start])
                    {
                        return ScanResult::SimpleOp {
                            op: Operator::Rectangle {
                                x,
                                y,
                                width,
                                height,
                            },
                            rest: &data[i..],
                        };
                    }
                    return ScanResult::NeedFullParse {
                        operand_start: &data[operand_start..],
                        after_op: &data[i..],
                    };
                } else if is_color_op_bytes(op) {
                    // Outside any q/Q scope (deferred_depth == 0) nothing
                    // will revert this colour change before the next BT -
                    // route through the full parser so the handler applies
                    // it to GraphicsState instead of silently dropping it.
                    return ScanResult::NeedFullParse {
                        operand_start: &data[operand_start..],
                        after_op: &data[i..],
                    };
                } else if is_skippable_graphics_op_bytes(op) {
                    operand_start = i;
                    continue;
                } else {
                    return ScanResult::NeedFullParse {
                        operand_start: &data[operand_start..],
                        after_op: &data[i..],
                    };
                }
            }

            SCAN_PAREN => match literals.skip(data, i) {
                Some(end) => {
                    i = end;
                    *consecutive_errors = 0;
                }
                None => {
                    i += 1;
                    *consecutive_errors += 1;
                }
            },

            SCAN_ANGLE => {
                if i + 1 < len && data[i + 1] == b'<' {
                    match literals.container(data, i) {
                        Some(end) => {
                            i = end;
                            *consecutive_errors = 0;
                        }
                        None => {
                            i += 1;
                            *consecutive_errors += 1;
                        }
                    }
                } else {
                    match literals.hex(data, i) {
                        Some(end) => {
                            i = end;
                            *consecutive_errors = 0;
                        }
                        None => {
                            i += 1;
                            *consecutive_errors += 1;
                        }
                    }
                }
            }

            SCAN_BRACKET => match literals.container(data, i) {
                Some(end) => {
                    i = end;
                    *consecutive_errors = 0;
                }
                None => {
                    i += 1;
                    *consecutive_errors += 1;
                }
            },

            SCAN_SLASH => {
                i = skip_name_raw(data, i);
                *consecutive_errors = 0;
            }

            SCAN_PERCENT => {
                while i < len && data[i] != b'\n' && data[i] != b'\r' {
                    i += 1;
                }
                *consecutive_errors = 0;
            }

            _ => {
                i += 1;
                *consecutive_errors += 1;
            }
        }

        if *consecutive_errors >= MAX_CONSECUTIVE_ERRORS {
            return ScanResult::TooManyErrors {
                remaining: &data[i..],
            };
        }
    }
}

#[cfg(test)]
mod drawing_tests {
    use super::*;

    /// The short way for drawings must read what the whole parser reads, or
    /// leave it to that one.
    #[test]
    fn drawing_operators_are_read_like_all_others() {
        let numbers = [
            "0",
            "7",
            "-7",
            "+7",
            "007",
            "0.5",
            ".5",
            "-.5",
            "5.",
            "1234567.891",
            "0.0000001",
            "99999999999",
            "-0",
            ".",
            "-",
            "-.",
            "--5",
            "5-",
            "12-5",
            "1.2.3",
            "1e5",
            "#41",
            "(a)",
            "/N",
            "<41>",
            "[1]",
        ];
        let names = [
            "m", "l", "c", "v", "y", "re", "cm", "h", "f", "S", "n", "q", "Q", "F", "f*", "B", "W",
            "Tj", "mm", "m%", "m[", "m/N", "m(", "l1",
        ];
        let mut short = 0;
        for name in names {
            for count in 0..=7 {
                for number in numbers {
                    for blank in [" ", "\n", "\r\n", "\t ", "\0", "\x0c", ""] {
                        let mut parts = vec!["3"; count];
                        if let Some(last) = parts.last_mut() {
                            *last = number;
                        }
                        let text =
                            [parts.join(" "), blank.into(), name.into(), " 1 0 l".into()].concat();
                        let input = text.as_bytes();
                        let Some((rest, op)) = parse_drawing_operator(input) else {
                            continue;
                        };
                        short += 1;
                        let all = LiteralRecovery::default().parse(input);
                        let (all_rest, all_op) = all.unwrap();
                        assert_eq!((rest, op), (all_rest, all_op), "{text:?}");
                    }
                }
            }
        }
        assert!(short > 500);
    }
}

#[cfg(test)]
mod literal_tests {
    use super::*;

    #[test]
    fn operands_are_the_numbers_of_the_standard_library() {
        fn library<const N: usize>(data: &[u8]) -> Option<[f32; N]> {
            let text = std::str::from_utf8(data).ok()?;
            let mut tokens = text.split_ascii_whitespace();
            let mut numbers = [0.0; N];
            for number in &mut numbers {
                *number = tokens.next()?.parse().ok()?;
            }
            Some(numbers)
        }
        fn same<const N: usize>(data: &[u8]) {
            let bits = |numbers: Option<[f32; N]>| numbers.map(|all| all.map(f32::to_bits));
            assert_eq!(
                bits(parse_floats::<N>(data)),
                bits(library::<N>(data)),
                "{data:?}"
            );
        }
        for data in [
            &b"0 -0 1. .5 -.5 007"[..],
            b"9999999 16777217 .0000001 .9999999 12345678 0.3",
            b". 1 1 1 1 1",
            b"- 1 1 1 1 1",
            b"-- 1 1 1 1 1",
            b"1.2.3 1 1 1 1 1",
            b"+1 1e5 -1E-3 inf nan -infinity",
            b"\t1\n2\r3\x0c4 5 \r\n 6 q",
            b"1\x0b2 3 4 5 6 7",
            b"1 2 3 4 5",
            b"",
            b"1 2 3 4 5 6 \xff",
            "1 2 3 4 5 6 \u{2003}7".as_bytes(),
            "1 2 3\u{a0}4 5 6 7".as_bytes(),
        ] {
            same::<1>(data);
            same::<2>(data);
            same::<6>(data);
        }
        // All short numbers with a point at each place, and some more forms.
        for digits in 0..10_000u32 {
            for places in 0..=7 {
                let text = format!("{digits:07}");
                let (whole, rest) = text.split_at(7 - places);
                same::<1>(format!("{whole}.{rest}").as_bytes());
                same::<1>(format!("-{}.{rest}", whole.trim_start_matches('0')).as_bytes());
            }
        }
        let mut state = 7u32;
        for _ in 0..100_000 {
            let mut token = [0; 9];
            for byte in &mut token {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                *byte = b"0123456789012345678901234567890.. -+e"[(state >> 16) as usize % 37];
            }
            same::<1>(&token);
        }
        // Long numbers, and those near the half between two numbers of 32 bits.
        for step in 0..100_000u32 {
            let bits = step.wrapping_mul(2_654_435_761);
            let number = f32::from_bits(0x3b00_0000 + bits % 0x1000_0000);
            let next = f32::from_bits(number.to_bits() + 1);
            let half = (f64::from(number) + f64::from(next)) / 2.0;
            let whole = format!("{half:.0}").len();
            for digits in [8, 9, 14, 15, 16] {
                let places = usize::saturating_sub(digits, whole);
                same::<1>(format!("{half:.places$}").as_bytes());
                same::<1>(format!("-{number:.places$}").as_bytes());
            }
            same::<1>(half.to_string().as_bytes());
        }
    }

    #[test]
    fn late_text_switches_to_the_forward_scan_and_keeps_marked_content() {
        for length in [4096, 4097] {
            let mut data = b"BT (one) Tj ET ".to_vec();
            data.resize(length, b' ');
            data.extend_from_slice(b"BT (two) Tj ET");
            let (found, _) = prescan_text_regions(&data).unwrap();
            assert_eq!(
                matches!(found, PrescanResult::RegionsWithCtm { .. }),
                length > 4096
            );
        }
        let marks = text_objects(b"q\n/X BMC BT ET EMC Q").unwrap().marks;
        assert_eq!(find_preceding_marked_content(&marks, 9), 1);
        assert_eq!(find_following_emc(&marks, 14), 18);
    }

    #[test]
    fn a_long_page_ends_its_text_objects_where_a_short_one_does() {
        let shown = |data: &[u8]| {
            let mut shown = Vec::new();
            let mut visit = |op| {
                match op {
                    Operator::Tj { text } => shown.push(text),
                    Operator::TJ { array } => {
                        shown.extend(array.into_iter().filter_map(|t| match t {
                            TextElement::String(text) => Some(text),
                            TextElement::Offset(_) => None,
                        }))
                    }
                    _ => (),
                }
                Ok(())
            };
            execute_with_recovery(data, &mut visit).unwrap();
            shown
        };
        let drawing = b"1 2 m 3 4 l S\n".repeat(20_000);
        let picture = "ET BI /W 1 /H 1 /F /A85 ID\n5sdq\nBT]x(y~>\nEI BT (a) Tj";
        for text in [
            picture,
            "(at 5:30 p.m. ET on Friday) Tj",
            "[(QUATRE DOMAINES ET ) -20 (DES MISSIONS)] TJ",
            r"(a \) ET b) Tj",
            "((a) ET (b)) Tj",
            "/ET gs (a) Tj",
            "% ET is a comment\n(a) Tj",
            "/P <</ActualText (x ET y)>> BDC (a) Tj EMC",
            "(BT and Do and ET are commands) Tj",
            // Two strings and a picture without an end.
            "(open ET (a) Tj",
            "<41 ET (a) Tj",
            "ET BI /W 9 /H 9 /BPC 8 /CS /G ID xEIx BT (a) Tj",
        ] {
            let objects = format!("q BT /F 9 Tf {text} (last) Tj ET Q\nBT (next) Tj ET\n");
            let short = shown(objects.as_bytes());
            assert!(short.len() > 2, "{text}");
            assert!(
                short.ends_with(&[b"last".to_vec(), b"next".to_vec()]),
                "{text}"
            );
            for (before, after) in [(&drawing[..], &b""[..]), (b"", &drawing)] {
                let long = [before, objects.as_bytes(), after].concat();
                assert_eq!(shown(&long), short, "{text}");
            }
        }
        // Without any end the page is not read to its own end for each of them.
        let start = std::time::Instant::now();
        assert_eq!(shown(&b"BT (a) Tj ".repeat(50_000)).len(), 50_000);
        assert!(start.elapsed() < std::time::Duration::from_secs(20));
    }

    #[test]
    fn forward_scan_only_uses_the_last_matrix_and_font_operands() {
        let bytes = b"1 2 3 4 5 6 c 90 1 0 % 33 44\n 0 1 8-9 1..2 cm /F 22 + 13.5 Tf BT q 2 0 0 2 1 2 cm /G 8 Tf BT Q BT";
        let pos: Vec<_> = memchr::memmem::find_iter(bytes, b"BT").collect();
        let states = forward_scan_ctm(bytes, &[pos[2], pos[0], pos[1]]).unwrap();
        for state in &states[..2] {
            assert_eq!(state.ctm, (1., 0., 0., 1., 8., -9.));
            assert_eq!(state.font, Some(("F".into(), 13.5)));
        }
        assert_eq!(states[2].font, Some(("G".into(), 8.)));
        assert_eq!(states[2].ctm, (2., 0., 0., 2., 9., -7.));

        // Operators and opaque operands discard all previous numbers.
        for delimiter in [
            "c",
            "/Name",
            "(123)",
            "<1234>",
            "<< /N 2 >>",
            "BI ID 7 8 9 EI",
        ] {
            let bytes = format!("1 0 0 1 2 {delimiter} 3 cm BT");
            let state = forward_scan_ctm(bytes.as_bytes(), &[bytes.len() - 2]).unwrap();
            assert_eq!(state[0].ctm, (1., 0., 0., 1., 0., 0.), "{delimiter}");
        }

        // The same name written in two ways, and a picture that holds its own end.
        let bytes = b"/A#20B 7 Tf BI /W 2 /H 4 /BPC 8 /CS /G ID q EI 5 Q EI BT";
        let state = forward_scan_ctm(bytes, &[bytes.len() - 2]).unwrap();
        assert_eq!(state[0].font, Some(("A B".into(), 7.)));
    }

    #[test]
    fn forward_scan_keeps_the_text_state_of_earlier_text_objects() {
        let bytes = b"BT 1 Tc 2 Tw 90 Tz 3 Ts 3 Tr ET BT q 0 -12 TD Q ET BT 0 -14 TD 0 Tr ET \
            BT 5 6 (words) \" ET BT 7 8 <4142> \" 16 TL ET BT ET";
        let pos: Vec<_> = memchr::memmem::find_iter(bytes, b"BT").collect();
        let states = forward_scan_ctm(bytes, &pos).unwrap();
        let told: Vec<_> = states
            .iter()
            .map(|s| {
                [
                    s.text.char_space,
                    s.text.word_space,
                    s.text.leading,
                    s.text.render,
                ]
            })
            .collect();
        let first = [Some(1.), Some(2.), None, Some(3.)];
        assert_eq!(told[..3], [[None; 4], first, first]);
        assert_eq!(told[3], [Some(1.), Some(2.), Some(14.), Some(0.)]);
        assert_eq!(told[4], [Some(6.), Some(5.), Some(14.), Some(0.)]);
        assert_eq!(told[5], [Some(8.), Some(7.), Some(16.), Some(0.)]);
        assert_eq!(
            (states[5].text.scale, states[5].text.rise),
            (Some(90.), Some(3.))
        );
        assert_eq!(states[5].text.operators().count(), 6);
        assert_eq!(states[0].text.operators().count(), 0);
    }

    #[test]
    fn match_container_delimiters_across_words_and_opaque_strings() {
        // Move both halves of '<<' and the inner array across word
        // boundaries. Delimiters inside strings and comments are data.
        for pad in 0..64 {
            let mut bytes = b"[ << /Key ".to_vec();
            let good = bytes.len();
            bytes.extend_from_slice(br"[(a\) ] >>) <5d> << /X [0 true false null 1 0 R] >> % ] >>");
            bytes.extend_from_slice(b"\n] TJ ");
            bytes.extend_from_slice(&vec![b' '; pad]);
            let mut recovery = LiteralRecovery::default();
            recovery.index_containers(&bytes);
            for i in 0..bytes.len() {
                assert_eq!(recovery.broken(&bytes[i..]), matches!(i, 0 | 2 | 3));
            }
            assert!(recovery.parse(&bytes[good..]).is_ok());
        }
    }

    #[test]
    fn a_closing_delimiter_beyond_an_operator_cannot_resume_an_operand() {
        let bytes = b"[[ (a) ET ]] BT [<41>] TJ ET";
        let mut recovery = LiteralRecovery::default();
        recovery.index_containers(bytes);
        assert!(recovery.broken(bytes) && recovery.broken(&bytes[1..]));
        assert!(!recovery.broken(b"[<41>] TJ ET"));
        let mut recovery = LiteralRecovery::default();
        let bytes = b"<< /X << /Y ET BT <41> Tj ET";
        assert!(recovery.container(bytes, 0).is_none());
        assert!(recovery.hex(bytes, 1).is_none());
        assert!(recovery.container(bytes, 6).is_none());
        assert!(recovery.hex(bytes, 7).is_none());
        assert_eq!(recovery.hex(bytes, 18), Some(22));
    }

    #[test]
    fn distant_failures_keep_the_error_budget_even_after_many_operands() {
        let mut bytes = b"1 2 3 4 5 6 7 8 9 ".repeat(32);
        bytes.extend_from_slice(b"[<4 ");
        bytes.extend_from_slice(&b"1 2 3 4 5 6 7 8 9 ".repeat(2048));
        bytes.extend_from_slice(b" >>>]])) >> ] ET");
        let mut recovery = LiteralRecovery::default();
        let mut errors = 23;
        let error = recovery.parse(&bytes).unwrap_err();
        let next = recovery.resume(&bytes, error, &mut errors);
        assert!(next.starts_with(b"<4 "));
        assert_eq!(errors, 23);
        let mut near = b"1 2 3 4 5 6 7 8 9 ".repeat(32);
        near.extend_from_slice(b"] ET");
        let mut recovery = LiteralRecovery::default();
        let error = recovery.parse(&near).unwrap_err();
        assert_eq!(recovery.resume(&near, error, &mut errors), b" ET");
        assert_eq!(errors, 1);
        let short = b"1 2 3 4 5 6 7 8 9 ] ET";
        let error = recovery.parse(short).unwrap_err();
        assert_eq!(recovery.retry(short, error), &short[1..]);
    }

    #[test]
    fn an_unclosed_literal_cannot_be_closed_by_a_later_container_delimiter() {
        for broken in [b"[(ok) (open ] TJ " as &[u8], b"<< /ActualText (x >> BDC "] {
            let mut bytes = broken.to_vec();
            bytes.extend_from_slice(b"[(later)] TJ");
            let mut recovery = LiteralRecovery::default();
            recovery.index_containers(&bytes);
            assert!(recovery.broken(&bytes));
            assert!(!recovery.broken(&bytes[broken.len()..]));
            assert!(recovery.fast(&bytes[broken.len()..]).is_some());
        }
    }

    #[test]
    fn a_bad_operand_skips_the_complete_prefix_and_keeps_the_next_string() {
        for bad in [
            b"(open " as &[u8],
            b"<ab ",
            b"<< /Key ",
            b"[ [ ",
            b") ",
            b"] ",
            b"-2.5\x8d ",
        ] {
            let mut data = b"(wo)-2.5(rd )3.1".repeat(4_000);
            let good = data.len();
            data.extend_from_slice(bad);
            data.extend_from_slice(b"] TJ ET BT (three) Tj ET");
            let mut recovery = LiteralRecovery::default();
            let error = recovery.parse(&data).unwrap_err();
            let next = recovery.retry(&data, error);
            assert!(next.len() <= data.len() - good, "{bad:?}");
        }
        for broken in [
            "[(one) (two) (open ] TJ ET BT (three) Tj ET",
            "[(one) (two) (open ] TJ ET BT [(three)] TJ ET",
            "[(one) (two) <ab ] TJ ET BT (three) Tj ET",
            "(one) (two) (open Tj ET BT (three) Tj ET",
            "[(three) Tj ET",
        ] {
            let data = format!("BT {broken}");
            let shows = |op: &Operator| match op {
                Operator::Tj { text } => text == b"three",
                Operator::TJ { array } => array
                    .iter()
                    .any(|t| matches!(t, TextElement::String(text) if text == b"three")),
                _ => false,
            };
            assert!(
                parse_content_stream(data.as_bytes())
                    .unwrap()
                    .iter()
                    .any(shows),
                "{broken}"
            );
            let mut emitted = false;
            let mut visit = |op| {
                emitted |= shows(&op);
                Ok(())
            };
            execute_with_recovery(data.as_bytes(), &mut visit).unwrap();
            assert!(emitted, "{broken}");
            let mut emitted = false;
            let mut visit = |op| {
                emitted |= shows(&op);
                Ok(())
            };
            parse_region_text_only(data.as_bytes(), &mut visit, false, 0).unwrap();
            assert!(emitted, "{broken}");
        }
    }

    #[test]
    fn a_page_full_of_open_hex_strings_is_not_read_to_its_end_for_each() {
        // One lost '>' does not lose the text around it.
        let shown = |data: &[u8]| {
            let mut shown = Vec::new();
            let mut visit = |op| {
                match op {
                    Operator::Tj { text } => shown.extend(text),
                    Operator::TJ { array } => {
                        shown.extend(array.into_iter().flat_map(|t| match t {
                            TextElement::String(text) => text,
                            TextElement::Offset(_) => Vec::new(),
                        }))
                    }
                    _ => (),
                }
                Ok(())
            };
            execute_with_recovery(data, &mut visit).unwrap();
            shown
        };
        assert_eq!(shown(b"BT [<41 <42>-5<43>] TJ <44 <45> Tj ET"), b"ABCDE");
        let mut page = b"BT ".to_vec();
        for _ in 0..1_000 {
            page.extend_from_slice(b"(w) Tj ");
            page.extend_from_slice(&b"<4 ".repeat(40));
            page.extend_from_slice(b"n ");
        }
        page.extend_from_slice(&[b' '; 5_000]);
        page.extend_from_slice(b"> ET");
        let start = std::time::Instant::now();
        assert_eq!(shown(&page).iter().filter(|&&c| c == b'w').count(), 1_000);
        // Each string ends in time here, but the arrays around them go on.
        let mut page = b"BT ".to_vec();
        for _ in 0..500 {
            page.extend_from_slice(&b"[(a)<4 ".repeat(50));
            page.extend_from_slice(b"> ");
        }
        page.extend_from_slice(b"ET");
        shown(&page);
        assert!(start.elapsed() < std::time::Duration::from_secs(20));
    }

    #[test]
    fn a_complete_array_after_a_damaged_prefix_is_still_read() {
        let mut bytes = b"BT ".to_vec();
        bytes.extend_from_slice(&b"[(Q)-7(2)".repeat(2 * MAX_CONSECUTIVE_ERRORS));
        bytes.extend_from_slice(b" ET BT [(later)] TJ ET");
        let check = |op: &Operator| {
            matches!(op, Operator::TJ { array } if matches!(array.as_slice(),
                [TextElement::String(text)] if text == b"later"))
        };
        let mut got = false;
        let mut visit = |op| {
            got |= check(&op);
            Ok(())
        };
        assert!(execute_with_drawings(&bytes, &mut visit).unwrap().operand);
        assert!(got);
        let mut got = false;
        let mut visit = |op| {
            got |= check(&op);
            Ok(())
        };
        assert!(execute_with_recovery(&bytes, &mut visit).unwrap().operand);
        assert!(got);
        let mut got = false;
        let mut visit = |op| {
            got |= check(&op);
            Ok(())
        };
        assert!(
            parse_region_text_only(&bytes, &mut visit, false, 0)
                .unwrap()
                .operand
        );
        assert!(got);
    }

    #[test]
    fn recover_complete_literals_after_unmatched_openers() {
        let mut bytes = br"BT (one \(two\) (three)) Tj ".to_vec();
        bytes.extend_from_slice(&b"(Hello W".repeat(40_000));
        bytes.extend_from_slice(b") Tj ET");
        let check = |ops: &[Operator]| {
            let mut text = ops.iter().filter_map(|op| match op {
                Operator::Tj { text } => Some(text.as_slice()),
                _ => None,
            });
            assert_eq!(text.next(), Some(&b"one (two) (three)"[..]));
            assert_eq!(text.next(), Some(&b"Hello W"[..]));
            assert!(text.next().is_none());
        };
        check(&parse_content_stream(&bytes).unwrap());
        let mut ops = Vec::new();
        parse_and_execute_text_only(&bytes, |op| {
            ops.push(op);
            Ok(())
        })
        .unwrap();
        check(&ops);
        ops.clear();
        parse_region_text_only(
            &bytes,
            &mut |op| {
                ops.push(op);
                Ok(())
            },
            false,
            0,
        )
        .unwrap();
        check(&ops);
        assert!(parse_content_stream_paths_only(&bytes).unwrap().is_empty());
    }

    /// The zeros between bad bytes are skipped at once, and are no progress.
    #[test]
    fn blanks_between_bad_bytes_keep_the_error_budget() {
        for bad in [&b"}\0"[..], b"}\x0c", b"}\0\0\0"] {
            let mut bytes = b"BT (a) Tj ".to_vec();
            bytes.extend_from_slice(&bad.repeat(2 * MAX_CONSECUTIVE_ERRORS));
            bytes.extend_from_slice(b" (b) Tj ET");
            let shown = parse_content_stream(&bytes).unwrap().into_iter();
            let shown = shown.filter(|op| matches!(op, Operator::Tj { .. }));
            assert_eq!(shown.count(), 1);
        }
    }

    #[test]
    fn unpaired_openers_match_the_scalar_scanner_including_escapes() {
        let bytes = br"((x\)(a(\\)b)(c\\\)d)(left (right)";
        let mut literals = LiteralRecovery::default();
        assert_eq!(literals.skip(bytes, 0), None);
        for (i, &c) in bytes.iter().enumerate() {
            if c == b'(' {
                assert_eq!(
                    literals.known(&bytes[i..]),
                    skip_literal_string_raw(bytes, i).is_none()
                );
            }
        }
        let mut good = LiteralRecovery::default();
        assert_eq!(good.skip(b"((ok))", 0), Some(6));
        assert!(good.unmatched.is_empty());
    }
}
