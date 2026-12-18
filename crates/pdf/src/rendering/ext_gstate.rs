// Modified by DocTwill from pdf_oxide 0.3.78 for read-only document extraction.
//! Shared parser for PDF `ExtGState` dictionary entries.
//!
//! Both the page renderer and the separation-plate renderer need to apply
//! transparency / blend-mode overrides from `gs` operators. Keeping the
//! parser in a single module avoids drift between the two renderers and
//! removes the `pub(crate)` leak that previously crossed module boundaries.

use crate::content::graphics_state::{GraphicsState, SoftMaskForm, SoftMaskSubtype};
use crate::document::PdfDocument;
use crate::error::Result;
use crate::object::Object;

/// A parsed `/SMask` value from an ExtGState dict (§11.4.7 / Table 144).
/// `None` corresponds to the spec `/None` value (clear the current mask);
/// `Form` carries the Form XObject reference plus optional backdrop and
/// transfer function (see [`SoftMaskForm`]).
#[derive(Clone, Debug)]
pub(crate) enum SoftMaskValue {
    /// `/SMask /None` — clear the current mask.
    None,
    /// `/SMask <<` … Form-XObject soft mask.
    Form(SoftMaskForm),
}

/// Parsed effects of a PDF `ExtGState` dictionary. Only the fields actually
/// applied during rendering are captured (fill/stroke alpha, blend mode,
/// the overprint parameters from ISO 32000-1 §11.7.4, and §11.4.7
/// Form-XObject soft masks).
#[derive(Clone, Debug, Default)]
pub(crate) struct ParsedExtGState {
    pub(crate) fill_alpha: Option<f32>,
    pub(crate) stroke_alpha: Option<f32>,
    pub(crate) blend_mode: Option<String>,
    /// Overprint for stroking operations (ExtGState `/OP`, §11.7.4).
    pub(crate) stroke_overprint: Option<bool>,
    /// Overprint for non-stroking operations (ExtGState `/op`, §11.7.4).
    pub(crate) fill_overprint: Option<bool>,
    /// Overprint mode (ExtGState `/OPM`, §11.7.4). 0 = standard, 1 = nonzero.
    pub(crate) overprint_mode: Option<u8>,
    /// Soft mask dispatch (§11.4.7). `None` means the entry was absent —
    /// gs.smask is left untouched. `Some(SoftMaskValue::None)` is the
    /// spec `/None` value (clear). `Some(SoftMaskValue::Form(..))` is a
    /// Form-XObject mask.
    pub(crate) smask: Option<SoftMaskValue>,
}

impl ParsedExtGState {
    /// Apply this dictionary's fields to `gs`. Fields that were not present
    /// in the source dictionary are left untouched on `gs`.
    pub(crate) fn apply(&self, gs: &mut GraphicsState) {
        if let Some(a) = self.fill_alpha {
            gs.fill_alpha = a;
        }
        if let Some(a) = self.stroke_alpha {
            gs.stroke_alpha = a;
        }
        if let Some(ref m) = self.blend_mode {
            gs.blend_mode = m.clone();
        }
        if let Some(v) = self.fill_overprint {
            gs.fill_overprint = v;
        }
        if let Some(v) = self.stroke_overprint {
            gs.stroke_overprint = v;
        }
        if let Some(v) = self.overprint_mode {
            gs.overprint_mode = v;
        }
        if let Some(ref sm) = self.smask {
            match sm {
                SoftMaskValue::None => {
                    gs.smask = None;
                }
                SoftMaskValue::Form(f) => {
                    gs.smask = Some(f.clone());
                }
            }
        }
    }
}

/// Parse the fields we need from an `ExtGState` *entry* (the inner dict, not
/// the resource dict that holds it). Resolves `state_obj` once if it is a
/// reference.
pub(crate) fn parse_ext_g_state_inner(
    state_obj: &Object,
    doc: &PdfDocument,
) -> Result<ParsedExtGState> {
    let mut out = ParsedExtGState::default();
    let state_resolved = doc.resolve_object(state_obj)?;
    let state_dict = match state_resolved.as_dict() {
        Some(d) => d,
        None => return Ok(out),
    };

    // ISO 32000-1 §7.3.10: ANY direct object can be replaced by an indirect
    // reference. Reading `/ca 3 0 R` as-is yields a `Reference` whose typed
    // accessors all return None; the field would silently drop to its
    // default. Resolve every value once before classifying. `/SMask` has
    // its own resolve below because its dict entries need the same
    // treatment.
    let read = |key: &str| -> Option<Object> {
        let raw = state_dict.get(key)?;
        doc.resolve_object(raw).ok()
    };

    if let Some(ca) = read("ca") {
        out.fill_alpha = ca
            .as_real()
            .map(|v| v as f32)
            .or_else(|| ca.as_integer().map(|v| v as f32));
    }
    if let Some(ca_upper) = read("CA") {
        out.stroke_alpha = ca_upper
            .as_real()
            .map(|v| v as f32)
            .or_else(|| ca_upper.as_integer().map(|v| v as f32));
    }
    if let Some(bm) = read("BM") {
        // ISO 32000-1 §11.3.5 + §11.6.3: `/BM` may be a name OR an array of
        // names. For an array, "the first name that names a blend mode
        // supported by the conforming reader shall be used". Unrecognised
        // names fall back to `/Normal` per §11.6.3. The classifier in
        // `crate::rendering::sidecar::is_recognised_mode` enumerates every
        // standard mode from §11.3.5.2 + §11.3.5.3; we share that list so
        // detection and dispatch stay in lockstep.
        //
        // Array elements may themselves be indirect refs (§7.3.10), so
        // each is resolved before pattern-matching its name.
        let mode = match &bm {
            Object::Name(n) => n.clone(),
            Object::Array(arr) => arr
                .iter()
                .filter_map(|elem| doc.resolve_object(elem).ok())
                .filter_map(|elem| elem.as_name().map(str::to_string))
                .find(|name| crate::rendering::sidecar::is_recognised_mode(name))
                .unwrap_or_else(|| "Normal".to_string()),
            _ => "Normal".to_string(),
        };
        out.blend_mode = Some(mode);
    }

    // ISO 32000-1 §11.7.4 / Table 128. `/OP` is the stroking overprint;
    // `/op` (lowercase) is the non-stroking overprint. When `/OP` is
    // present without `/op`, the spec says it sets both.
    let op_stroke = read("OP").and_then(|v| v.as_bool());
    let op_fill = read("op").and_then(|v| v.as_bool());
    out.stroke_overprint = op_stroke;
    out.fill_overprint = op_fill.or(op_stroke);

    if let Some(opm) = read("OPM").and_then(|v| v.as_integer()) {
        // Spec defines only 0 (standard) and 1 (nonzero). Any other
        // value is undefined; clamp to 0 so a malformed PDF doesn't
        // accidentally enable nonzero-overprint mode.
        out.overprint_mode = Some(if opm == 1 { 1 } else { 0 });
    }

    // ISO 32000-1:2008 §11.4.7 / Table 144. `/SMask` is either the
    // name `/None` (clear the current soft mask) or a soft-mask
    // dictionary referencing a Form XObject. Image-attached soft
    // masks (via an image XObject's own /SMask entry) are handled
    // at the image-blit site; this parser covers the ExtGState
    // path.
    if let Some(smask_obj) = state_dict.get("SMask") {
        // Resolve through references before classifying.
        let resolved = doc.resolve_object(smask_obj).unwrap_or(smask_obj.clone());
        match &resolved {
            Object::Name(n) if n == "None" => {
                out.smask = Some(SoftMaskValue::None);
            }
            Object::Dictionary(mask_dict) => {
                // §7.3.10: sub-entries of a SMask dict may themselves be
                // indirect refs. The /G entry is always a Reference by
                // design (it's the Form XObject id, used as a key into
                // the xref) so it stays an explicit Reference-match. The
                // /S, /BC, and /TR entries are values that the spec
                // allows to be direct OR indirect — resolve before
                // reading.
                let resolve_in_smask = |key: &str| -> Option<Object> {
                    let raw = mask_dict.get(key)?;
                    doc.resolve_object(raw).ok()
                };

                // Subtype: /S /Alpha or /S /Luminosity (default Alpha
                // per spec). Anything else falls through to None — a
                // malformed mask must not silently mis-render.
                let subtype = match resolve_in_smask("S").as_ref().and_then(Object::as_name) {
                    Some("Alpha") => SoftMaskSubtype::Alpha,
                    Some("Luminosity") => SoftMaskSubtype::Luminosity,
                    _ => SoftMaskSubtype::Alpha,
                };

                // /G — required Form XObject reference. Stays as a raw
                // Reference; the renderer loads the form via xref.
                let form_ref = mask_dict.get("G").and_then(|o| match o {
                    Object::Reference(r) => Some(*r),
                    _ => None,
                });

                if let Some(form_ref) = form_ref {
                    // /BC backdrop colour — array of N reals. Only
                    // honoured for /S /Luminosity per §11.4.7; for
                    // /S /Alpha the spec ignores /BC. Each array
                    // element may itself be an indirect ref (§7.3.10).
                    let backdrop = if subtype == SoftMaskSubtype::Luminosity {
                        resolve_in_smask("BC").and_then(|o| {
                            o.as_array().map(|arr| {
                                arr.iter()
                                    .filter_map(|v| doc.resolve_object(v).ok())
                                    .filter_map(|v| {
                                        v.as_real()
                                            .map(|r| r as f32)
                                            .or_else(|| v.as_integer().map(|i| i as f32))
                                    })
                                    .collect::<Vec<f32>>()
                            })
                        })
                    } else {
                        None
                    };

                    // /TR transfer function — stored as the resolved
                    // value; the renderer evaluates per-pixel via the
                    // Function evaluator already used for tint
                    // transforms. Indirect-ref TR (very common — `/TR
                    // 12 0 R` pointing at a Function dict) is now
                    // resolved at parse time rather than at every
                    // per-pixel call.
                    let transfer = resolve_in_smask("TR");

                    out.smask = Some(SoftMaskValue::Form(SoftMaskForm {
                        form_ref,
                        subtype,
                        backdrop,
                        transfer,
                    }));
                }
            }
            _ => {}
        }
    }

    Ok(out)
}
