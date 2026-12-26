//! Bound the program that a page asks the PDF reader to execute.
//!
//! ISO 32000-1, 7.7.3.3 and 8.10: a page concatenates its content streams,
//! and each Do paints a form again, including all its children. Neither the
//! length of the file nor a recursion limit bounds that work. Count a form
//! once in its own resource scope, charge it on every use, and replace only
//! pages that cannot be read safely. Even the library's first text read can
//! inspect *other* pages, so this precedes all extraction.
use super::pdf_update::Update;
use super::pdf_upright::PageIds;
use doctwill_core::{Result, invalid, quietly};
use doctwill_pdf::{
    PdfDocument,
    content::{Operator, parse_content_stream_images_only},
    decoders::{FlateDecoder, StreamDecoder},
    extractors::text::{ANY_PAGE, FORM_WORK, FORMS},
    object::{Dict, Object, ObjectRef},
};
use std::collections::HashMap;
use std::sync::Arc;

#[cfg(test)]
#[path = "pdf_budget_tests.rs"]
mod tests;

#[path = "pdf_reduce.rs"]
mod reduce;

// Allow a page 256 MiB of work plus 4 KiB per input byte, up to
// 1.5 GiB, counting every invocation of a form and every stream copy.
// Limit decoding itself before deciding which instructions can be kept.
// The library walks at most 100 forms on a path.
const CONTENT: usize = 192 << 20;
const DEPTH: usize = 100;
const CEILING: usize = 1536 << 20;

fn budget(bytes: usize) -> usize {
    (256usize << 20)
        .saturating_add(bytes.saturating_mul(4096))
        .min(CEILING)
}

// The text of forms takes more than drawing them: up to 30 µs for a small
// one, in units of `FORM_WORK`. Every page may read a few hundred. One page
// may read 65,000 small ones and all pages together 260,000 more than that.
// The largest map among 10,000 public files needs an eightieth of either.
const PAGE_FORMS: usize = 64 << 20;
const FILE_FORMS: usize = 256 << 20;
pub(super) const OMITTED: &str = "over-budget forms omitted";

// The decoder returns a copy of the bytes in its page cache. Reserve up
// to 128 MiB for the two copies before checking the exact size.
const TEMPORARY: usize = 64 << 20;

type Checked<T> = std::result::Result<T, &'static str>;

#[derive(Clone, Copy, Default)]
struct Cost {
    bytes: usize,
    forms: usize,
    text: usize,
    depth: usize,
}

impl Cost {
    // 80 MiB of plotted lines used 649 MiB. A small form used about
    // 500 bytes and 96k instructions per placement. Independent text
    // objects cost ~6 KiB each. Reserve 16 KiB each for whole-page
    // layout, which becomes more costly as independently placed labels
    // multiply. A page of glyphs on a few baselines still fits.
    fn work(self) -> usize {
        self.bytes
            .saturating_mul(8)
            .saturating_add(self.forms.saturating_mul(1024))
            .saturating_add(self.text.saturating_mul(16 << 10))
    }

    fn stream(data: &[u8]) -> Self {
        Self {
            bytes: data.len(),
            text: memchr::memmem::find_iter(data, b"BT").count(),
            ..Self::default()
        }
    }

    fn add(&mut self, other: Self) -> Checked<()> {
        self.bytes = self.bytes.saturating_add(other.bytes);
        self.forms = self.forms.saturating_add(other.forms);
        self.text = self.text.saturating_add(other.text);
        self.depth = self.depth.max(other.depth);
        if self.work() > CEILING || self.depth > DEPTH {
            return Err("too much work drawing PDF forms");
        }
        Ok(())
    }
}

type Names = Dict;

/// Resources on a form replace those of its caller. If missing, Do uses
/// the caller's dictionary, which can give the same name another meaning.
fn names(pdf: &PdfDocument, owner: &Object) -> Option<Names> {
    let resources = pdf
        .resolve_object(owner.as_dict()?.get("Resources")?)
        .ok()?;
    let list = pdf
        .resolve_object(resources.as_dict()?.get("XObject")?)
        .ok()?;
    match list {
        Object::Dictionary(map) => Some(map),
        _ => None,
    }
}

const LARGE: &str = "decoded PDF content exceeds the drawing budget";
const BROKEN: &str = "could not decode the PDF drawing instructions";

/// ISO 32000-1 7.4.4. Track lengths only. A new code is the previous
/// string followed by one byte. Both code-width conventions occur.
fn lzw(data: &[u8], early: usize, left: usize) -> Checked<()> {
    let mut lengths = [1usize; 4096];
    let (mut at, mut size, mut next, mut previous) = (0, 9, 258, 0);
    let mut total = 0usize;
    while at + size <= data.len() * 8 {
        let mut word = 0usize;
        for i in 0..size {
            let bit = at + i;
            word = word * 2 + usize::from(data[bit / 8] >> (7 - bit % 8) & 1);
        }
        at += size;
        match word {
            256 => {
                (size, next, previous) = (9, 258, 0);
                continue;
            }
            257 => break,
            _ if word > next || word == next && previous == 0 => return Err(BROKEN),
            _ => {}
        }
        if previous != 0 && next < 4096 {
            lengths[next] = previous + 1;
            next += 1;
            if size < 12 && next + early == 1 << size {
                size += 1;
            }
        }
        previous = lengths[word];
        total += previous;
        if total > left {
            return Err(LARGE);
        }
    }
    Ok(())
}

/// Read a stream before any path or glyph is allocated. The ordinary PDF
/// decoder can allocate hundreds of MiB for a single Flate stream.
fn decode(
    update: &Update,
    stream: &Object,
    id: Option<ObjectRef>,
    left: usize,
) -> Checked<Vec<u8>> {
    let Object::Stream { dict, data } = stream else {
        return Ok(Vec::new());
    };
    let mut body = update.decrypted(id, data).ok_or(BROKEN)?;
    let filters = match dict.get("Filter") {
        Some(Object::Array(list)) => list.as_slice(),
        Some(filter) => std::slice::from_ref(filter),
        None => &[],
    };
    if filters.len() > 8 {
        return Err("too many filters on a PDF content stream");
    }
    for name in filters.iter().filter_map(Object::as_name) {
        let bytes = if name.eq_ignore_ascii_case("FlateDecode") || name == "Fl" {
            FlateDecoder::with_limit(left as u64 + 1)
                .decode(&body)
                .map_err(|e| {
                    if e.to_string().contains("safety limit") {
                        LARGE
                    } else {
                        BROKEN
                    }
                })?
        } else {
            match name.to_ascii_lowercase().as_str() {
                "ascii85decode" | "a85" | "asciihexdecode" | "ahx" => (),
                "runlengthdecode" | "rl" => reduce::runs(&body, left)?,
                "lzwdecode" | "lzw" => {
                    for early in [0, 1] {
                        if lzw(&body, early, left) == Err(LARGE) {
                            return Err(LARGE);
                        }
                    }
                }
                _ => return Err(BROKEN),
            }
            doctwill_pdf::decoders::decode_stream_with_params(&body, &[name.to_owned()], None)
                .map_err(|_| BROKEN)?
        };
        body = bytes.into();
    }
    if body.len() > left {
        return Err(LARGE);
    }
    // A predictor changes the byte values, including operator names. The
    // filter output has been bounded above, so use the reader's own result.
    if dict.contains_key("DecodeParms") {
        let bytes = match id {
            Some(id) => update.stream(id),
            None => stream.decode_stream_data().ok(),
        }
        .ok_or(BROKEN)?;
        return (bytes.len() <= left).then_some(bytes).ok_or(LARGE);
    }
    Ok(body.into_owned())
}

/// DCTDecode is a pass-through filter. Unwrap any ASCII or other outer
/// encoding with the same bounds as a content stream, without decoding
/// the picture or applying a predictor to its compressed bytes.
pub(super) fn short_jpeg(update: &Update, id: ObjectRef, object: &Object) -> bool {
    let Object::Stream { dict, data } = object else {
        return false;
    };
    let filters = match dict.get("Filter") {
        Some(Object::Array(list)) => list.as_slice(),
        Some(name) => std::slice::from_ref(name),
        None => &[],
    };
    let Some((last, outer)) = filters.split_last() else {
        return false;
    };
    if !matches!(last.as_name(), Some("DCTDecode" | "DCT")) || data.len() > TEMPORARY {
        return false;
    }
    if outer.is_empty() {
        return update
            .decrypted(Some(id), data)
            .is_some_and(|b| doctwill_pdf::decoders::jpeg_ends_early(&b));
    }
    let wrapped = Object::Stream {
        dict: Names::from([("Filter".into(), Object::Array(outer.to_vec()))]),
        data: data.clone(),
    };
    decode(update, &wrapped, Some(id), TEMPORARY)
        .is_ok_and(|b| doctwill_pdf::decoders::jpeg_ends_early(&b))
}

/// Upper bound without inflation. A DEFLATE match outputs at most 258
/// bytes for at least two bits. Unusual filters take the bounded path.
fn upper(object: &Object) -> Option<usize> {
    let Object::Stream { dict, data } = object else {
        return None;
    };
    if dict.contains_key("DecodeParms") {
        return None;
    }
    match dict.get("Filter") {
        None => Some(data.len()),
        Some(Object::Name(name)) if name == "FlateDecode" || name == "Fl" => {
            data.len().checked_mul(1032)
        }
        _ => None,
    }
}

/// Whether the library is sure to unpack this stream just as `decode` does.
fn plain(object: &Object) -> bool {
    let Object::Stream { dict, .. } = object else {
        return false;
    };
    let name = match dict.get("Filter") {
        Some(Object::Array(list)) if list.len() == 1 => list[0].as_name(),
        Some(filter) => filter.as_name(),
        None => Some("FlateDecode"),
    };
    name == Some("FlateDecode") && !dict.contains_key("DecodeParms")
}

fn content(update: &Update, page: &Object, index: usize) -> Checked<Arc<Vec<u8>>> {
    let pdf = update.pdf;
    let Some(entry) = page.as_dict().and_then(|d| d.get("Contents")) else {
        return Ok(Arc::default());
    };
    let object = pdf.resolve_object(entry).map_err(|_| BROKEN)?;
    let cached = || {
        let data = pdf.cached_page_content(index).map_err(|_| BROKEN)?;
        (data.len() <= CONTENT).then_some(data).ok_or(LARGE)
    };
    // The library then has no need to unpack the page again.
    let kept = |data: Vec<u8>, plain: bool| -> Checked<Arc<Vec<u8>>> {
        let data = Arc::new(data);
        if plain && !pdf.is_encrypted() {
            pdf.keep_page_content(index, entry, &data);
        }
        Ok(data)
    };
    if let Object::Array(parts) = object {
        let small = parts.iter().try_fold(parts.len(), |used, part| {
            let stream = pdf.resolve_object(part).ok()?;
            used.checked_add(upper(&stream)?)
                .filter(|&n| n <= TEMPORARY)
        });
        if small.is_some() {
            return cached();
        }
        let mut joined = Vec::new();
        let mut all_plain = true;
        let mut decoded = HashMap::<ObjectRef, std::ops::Range<usize>>::new();
        for part in &parts {
            if matches!(part, Object::Null) {
                continue;
            }
            let left = CONTENT.checked_sub(joined.len() + 1).ok_or(LARGE)?;
            let id = part.as_reference();
            if let Some(range) = id.and_then(|id| decoded.get(&id)).cloned() {
                if range.len() > left {
                    return Err(LARGE);
                }
                joined.extend_from_within(range);
            } else {
                let stream = pdf.resolve_object(part).map_err(|_| BROKEN)?;
                all_plain &= plain(&stream);
                let start = joined.len();
                joined.extend(decode(update, &stream, id, left)?);
                if let Some(id) = id {
                    decoded.insert(id, start..joined.len());
                }
            }
            joined.push(b'\n');
        }
        return kept(joined, all_plain);
    }
    if upper(&object).is_some_and(|n| n <= TEMPORARY) {
        return cached();
    }
    let data = decode(update, &object, entry.as_reference(), CONTENT)?;
    kept(data, plain(&object))
}

struct Page<'a> {
    update: &'a Update<'a>,
    /// A missing cost means this form is on the current path.
    costs: HashMap<(ObjectRef, Option<ObjectRef>), Option<Cost>>,
    left: usize,
    actual: bool,
    exact: bool,
    /// Leave out the forms that the reader of the text passes over.
    text: bool,
    /// A stream of a form is damaged. What the reader can get of it counts, be it nothing.
    broken: bool,
}

// ISO 32000-1, 8.8: Do takes one name immediately before it. A plain
// operand is cheap to find even in a long run of drawing commands. For
// comments, strings, escaped names or other ambiguous syntax, defer to
// the same parser that follows forms for the image handles.
fn simple(data: &[u8], mut draw: impl FnMut(&str) -> Checked<()>) -> Checked<bool> {
    let space = |c: u8| c == 0 || c.is_ascii_whitespace();
    let mut from = 0;
    for at in memchr::memmem::find_iter(data, b"Do") {
        let before = &data[from..at];
        from = at + 2;
        if data.get(from).is_some_and(|b| b.is_ascii_alphanumeric())
            || before.last().is_some_and(|b| b.is_ascii_alphabetic())
        {
            continue;
        }
        let Some(last) = before.iter().rposition(|&b| !space(b)) else {
            return Ok(false);
        };
        let token = &before[..=last];
        let Some(start) = token.iter().rposition(|&b| space(b) || b == b'/') else {
            return Ok(false);
        };
        let raw = &token[start + 1..];
        if token[start] != b'/'
            || raw
                .iter()
                .any(|b| !b.is_ascii_graphic() || b"()<>[]{}%#".contains(b))
        {
            return Ok(false);
        }
        draw(std::str::from_utf8(raw).map_err(|_| BROKEN)?)?;
    }
    Ok(true)
}

impl Page<'_> {
    /// `own` is the cost of the content without its forms.
    fn cost(
        &mut self,
        (data, own): (&[u8], Cost),
        owner: &Object,
        scope: Option<ObjectRef>,
        inherited: &Names,
        depth: usize,
    ) -> Checked<Cost> {
        let mut cost = own;
        self.actual |= memchr::memmem::find(data, b"ActualText").is_some();
        if memchr::memmem::find(data, b"Do").is_none() {
            return Ok(cost);
        }
        // Many forms can share one list of thousands of others. It is looked
        // at where it stands.
        let pdf = self.update.pdf;
        let local = owner.as_dict().and_then(|d| d.get("Resources"));
        let resources = local.and_then(|local| pdf.held(local).ok());
        let list = resources.as_ref().and_then(|local| local.as_dict());
        let list = list.and_then(|local| pdf.held(local.get("XObject")?).ok());
        let names = match (local, list.as_deref()) {
            (None, _) => inherited,
            (Some(_), Some(Object::Dictionary(names))) => names,
            _ => return Ok(cost),
        };
        if names.is_empty() {
            return Ok(cost);
        }
        // A name in a comment or string can only raise this estimate.
        // Confirm the operators before rejecting such a page.
        let plain = !self.exact
            && simple(data, |name| {
                if let Some(id) = names.get(name).and_then(Object::as_reference) {
                    cost.add(self.form(id, scope, names, depth)?)?;
                }
                Ok(())
            })?;
        if plain {
            return Ok(cost);
        }
        cost = own;
        let ops = parse_content_stream_images_only(data).map_err(|_| BROKEN)?;
        for op in ops {
            if let Operator::Do { name } = op
                && let Some(id) = names.get(&name).and_then(Object::as_reference)
            {
                let child = self.form(id, scope, names, depth)?;
                cost.add(child)?;
            }
        }
        Ok(cost)
    }

    fn form(
        &mut self,
        id: ObjectRef,
        scope: Option<ObjectRef>,
        inherited: &Names,
        depth: usize,
    ) -> Checked<Cost> {
        let key = (id, scope);
        if let Some(cost) = self
            .costs
            .get(&key)
            .or_else(|| self.costs.get(&(id, Some(id))))
        {
            return cost.ok_or("a PDF form draws itself");
        }
        let Ok(object) = self.update.pdf.load_object(id) else {
            // A missing XObject cannot be drawn. Keep the rest of the page.
            return Ok(Cost::default());
        };
        let Some(dict) = object
            .as_dict()
            .filter(|d| d.get("Subtype").and_then(Object::as_name) == Some("Form"))
        else {
            self.costs.insert(key, Some(Cost::default()));
            return Ok(Cost::default());
        };
        if depth >= DEPTH {
            return Err("PDF forms nested too deeply");
        }
        let scope = if dict.contains_key("Resources") {
            Some(id)
        } else {
            scope
        };
        self.costs.insert((id, scope), None);
        let data = self.unpacked(&object, id)?;
        self.left -= data.len();
        if self.text && !PdfDocument::may_contain_text_public(&data) {
            self.costs.insert((id, scope), Some(Cost::default()));
            return Ok(Cost::default());
        }
        let own = Cost::stream(&data);
        let mut cost = self.cost((&data, own), &object, scope, inherited, depth + 1)?;
        cost.forms += 1;
        // Repeated labels are charged as form placements. The library
        // caches matching text in a form, unlike separate page text.
        cost.text = 0;
        cost.depth += 1;
        self.costs.insert((id, scope), Some(cost));
        Ok(cost)
    }

    /// The content of a form. Many pages can draw the same one, and all later
    /// passes read it as well.
    fn unpacked(&mut self, form: &Object, id: ObjectRef) -> Checked<Arc<Vec<u8>>> {
        let pdf = self.update.pdf;
        let left = self.left.min(CONTENT);
        let plain = plain(form) && !pdf.is_encrypted();
        if let Some(known) = pdf.known_form(id).filter(|_| plain) {
            return (known.len() <= left).then_some(known).ok_or(LARGE);
        }
        let data = match decode(self.update, form, Some(id), left) {
            Err(BROKEN) => {
                self.broken = true;
                let data = self.update.stream(id).unwrap_or_default();
                return (data.len() <= left).then(|| data.into()).ok_or(LARGE);
            }
            data => Arc::new(data?),
        };
        if plain {
            pdf.keep_form(id, &data);
        }
        Ok(data)
    }
}

/// Only a proven excess changes a page. An undecodable stream is still
/// for the reader to recover, including by OCR, but the forms beside it count:
/// it would draw them all.
enum Action {
    /// Whether the page uses ActualText, and its bytes of instructions, those of
    /// a form for each time that it is painted.
    Read(bool, usize),
    Paths(Vec<u8>),
    Forms(Object),
    Unwrapped(Object),
    Text(String),
    Skip(&'static str),
}

fn measure(
    update: &Update,
    page: &Object,
    (data, own): (&[u8], Cost),
    exact: bool,
) -> Checked<(Cost, bool)> {
    walk(update, page, (data, own), exact, false)
}

fn walk(
    update: &Update,
    page: &Object,
    (data, own): (&[u8], Cost),
    exact: bool,
    text: bool,
) -> Checked<(Cost, bool)> {
    let mut walk = Page {
        update,
        costs: HashMap::new(),
        left: CONTENT.saturating_sub(data.len()),
        actual: false,
        exact,
        text,
        broken: false,
    };
    let cost = walk.cost((data, own), page, None, &Names::default(), 0)?;
    if walk.broken && cost.work() <= budget(update.pdf.source_bytes.len()) {
        return Err(BROKEN);
    }
    Ok((cost, walk.actual))
}

/// The work of reading the text of the forms that a page draws, if that is
/// more than every page may do. `drawn` is the cost of the whole page.
fn reading(update: &Update, page: &Object, data: &[u8], drawn: Cost, exact: bool) -> usize {
    let work = |cost: Cost| {
        let work = cost.forms.saturating_mul(FORM_WORK) + cost.bytes;
        if cost.forms > FORMS && work > ANY_PAGE {
            work
        } else {
            0
        }
    };
    if work(drawn) == 0 {
        return 0;
    }
    let forms = walk(update, page, (data, Cost::default()), exact, true);
    forms.map_or(0, |(cost, _)| work(cost))
}

/// What pages over the budget can keep of their lists of forms, by the address
/// of the whole list. A thousand pages can share one of thousands.
#[derive(Default)]
struct Lists(HashMap<usize, (Names, [Names; 2])>);

impl Lists {
    /// The pictures with the forms that only show text, and the pictures alone.
    fn kept(&mut self, update: &Update, whole: Names) -> [Names; 2] {
        if let Some((_, kept)) = self.0.get(&whole.address()) {
            return kept.clone();
        }
        let mut items: Vec<_> = whole.iter().collect();
        items.sort_unstable_by_key(|(name, _)| *name);
        let [mut both, mut pictures] = [Names::default(), Names::default()];
        let mut left = CONTENT;
        for (name, item) in items {
            let object = item.as_reference().map(|id| (id, update.pdf.held(item)));
            let Some((id, Ok(object))) = object else {
                continue;
            };
            let kind = object.as_dict().and_then(|dict| dict.get("Subtype"));
            match kind.and_then(Object::as_name) {
                Some("Image") => {
                    pictures.insert(name.clone(), item.clone());
                }
                Some("Form") => {
                    let Ok(body) = decode(update, &object, Some(id), left) else {
                        continue;
                    };
                    left -= body.len();
                    if memchr::memmem::find(&body, b"BT").is_none()
                        || memchr::memmem::find(&body, b"Do").is_some()
                    {
                        continue;
                    }
                }
                _ => continue,
            }
            both.insert(name.clone(), item.clone());
        }
        // Most files have one list or a few. Each page can also have its own.
        if self.0.len() == 64 {
            self.0.clear();
        }
        let kept = [both, pictures];
        self.0.insert(whole.address(), (whole, kept.clone()));
        kept
    }
}

/// What to do with a page, and how much work the text of its forms takes, if
/// that is more than every page may do.
fn check(
    update: &Update,
    index: usize,
    room: usize,
    lists: &mut Lists,
) -> Checked<(Action, usize)> {
    let pdf = update.pdf;
    let page = pdf.page(index).map_err(|_| BROKEN)?;
    let (data, is_broken) = match content(update, &page, index) {
        Err(BROKEN) => (pdf.cached_page_content(index).map_err(|_| BROKEN)?, true),
        data => (data?, false),
    };
    let allowed = budget(pdf.source_bytes.len());
    let base = Cost::stream(&data);
    if base.work() > allowed {
        // Do not draw forms while trying to recover text. Recheck any
        // remaining calls against the same budget.
        if let Some(small) = reduce::paths(&data)
            && let Ok((cost, _)) = measure(update, &page, (&small, Cost::stream(&small)), false)
            && cost.work() <= allowed
        {
            let forms = reading(update, &page, &small, cost, false);
            return Ok((Action::Paths(small), forms));
        }
        if base.text > 0
            && memchr::memmem::find(&data, b"Do").is_none()
            && let Some(text) = reduce::dense(pdf, index, &data, room)
        {
            return Ok((Action::Text(text), 0));
        }
        return Ok((Action::Skip(LARGE), 0));
    }
    if let Ok((cost, actual)) = measure(update, &page, (&data, base), false)
        && cost.work() <= allowed
    {
        if is_broken {
            return Err(BROKEN);
        }
        let forms = reading(update, &page, &data, cost, false);
        if cost.depth > 10
            && let Some(resources) = reduce::chain(update, &page, &data)
        {
            return Ok((Action::Unwrapped(resources), forms));
        }
        return Ok((Action::Read(actual, cost.bytes), forms));
    }
    let reason = match measure(update, &page, (&data, base), true) {
        Ok((cost, _)) if is_broken && cost.work() <= allowed => return Err(BROKEN),
        Ok((cost, actual)) if cost.work() <= allowed => {
            let forms = reading(update, &page, &data, cost, true);
            return Ok((Action::Read(actual, cost.bytes), forms));
        }
        Ok(_) => "too much work drawing PDF forms",
        Err(BROKEN) => return Err(BROKEN),
        Err(reason) => reason,
    };
    // Forms do not change their caller's graphics state. Give the
    // page private resources so neighbouring pages keep all their forms.
    let Some(source) = page.as_dict().and_then(|d| d.get("Resources")) else {
        return Ok((Action::Skip(reason), 0));
    };
    let Object::Dictionary(mut resources) = pdf.resolve_object(source).map_err(|_| BROKEN)? else {
        return Ok((Action::Skip(reason), 0));
    };
    let kept = lists.kept(update, names(pdf, &page).unwrap_or_default());
    let labels = kept[0].len() > kept[1].len();
    for (items, labels) in kept.into_iter().zip([labels, false]) {
        if base.text == 0 && !labels {
            break;
        }
        resources.insert("XObject".into(), Object::Dictionary(items));
        let replacement = Object::Dictionary(resources.clone());
        let mut owner = Names::default();
        owner.insert("Resources".into(), replacement.clone());
        let owner = Object::Dictionary(owner);
        if let Ok((cost, _)) = measure(update, &owner, (&data, base), false)
            && cost.work() <= allowed
        {
            let forms = reading(update, &owner, &data, cost, false);
            return Ok((Action::Forms(replacement), forms));
        }
    }
    Ok((Action::Skip(reason), 0))
}

pub(super) struct CheckedPages {
    pub pdf: PdfDocument,
    pub skipped: Vec<(usize, &'static str)>,
    pub actual: bool,
    pub partial: Vec<(usize, &'static str)>,
    pub plain: HashMap<usize, String>,
    /// Bytes of drawing instructions in all pages. A document with a page that
    /// was changed or left out counts as a large one.
    pub content: usize,
}

pub(super) type Reduced<'a> = (
    &'a [(usize, &'static str)],
    &'a HashMap<usize, String>,
    bool,
    &'a [(usize, &'static str)],
);

/// Rebuild the page tree only for a file whose page references cannot be
/// matched. The library can find pages by scanning even in a damaged tree.
/// Preserve inherited resources and dimensions from that same reading.
pub(super) fn rebuild(update: &mut Update, pages: usize) -> Option<Vec<ObjectRef>> {
    let pdf = update.pdf;
    let parent = super::pdf_upright::page_tree(pdf)?;
    let mut ids = Vec::with_capacity(pages);
    for index in 0..pages {
        if pdf.missing_page_dictionary(index) {
            // A separate repair may require rewriting the tree. Keep the
            // missing reference missing rather than adding a blank page.
            ids.push(update.add(&Object::Null));
            continue;
        }
        let mut entry = pdf
            .get_page(index)
            .ok()
            .and_then(|p| p.entries().cloned())
            .unwrap_or_default();
        update.set_apart(&mut entry, "Resources");
        entry.insert("Type".into(), Object::Name("Page".into()));
        entry.insert("Parent".into(), Object::Reference(parent));
        entry
            .entry("MediaBox".into())
            .or_insert_with(|| Object::Array([0, 0, 612, 792].map(Object::Integer).to_vec()));
        ids.push(update.add(&Object::Dictionary(entry)));
    }
    let kids = ids.iter().copied().map(Object::Reference).collect();
    let tree = Names::from([
        ("Type".into(), Object::Name("Pages".into())),
        ("Count".into(), Object::Integer(pages as i64)),
        ("Kids".into(), Object::Array(kids)),
    ]);
    update.replace(parent, &Object::Dictionary(tree));
    Some(ids)
}

/// Resources whose parts are written once for all pages that share them.
fn parted(update: &mut Update, resources: Object) -> Object {
    let Object::Dictionary(mut resources) = resources else {
        return resources;
    };
    for key in resources.keys().cloned().collect::<Vec<_>>() {
        update.set_apart(&mut resources, &key);
    }
    Object::Dictionary(resources)
}

/// Replace page dictionaries, never shared streams, and check that the
/// reopened document actually uses the new definitions.
pub(super) fn bounded(pdf: PdfDocument, pages: usize, max_output: usize) -> Result<CheckedPages> {
    doctwill_core::cancel::check()?;
    pdf.prepare_page_index(pages);
    let mut actual = false;
    let mut skipped = Vec::new();
    let mut partial = Vec::new();
    let mut plain = HashMap::new();
    let Some(mut update) = Update::new(&pdf) else {
        // The library may have authenticated even if an update cannot
        // derive a writing key from a nonstandard encryption dictionary.
        return Ok(CheckedPages {
            pdf,
            skipped,
            partial,
            plain,
            actual: true,
            content: usize::MAX,
        });
    };
    let failed = || invalid("could not isolate an unreadable PDF page");
    let mut ids: Option<PageIds> = None;
    let mut lists = Lists::default();
    let mut content = 0usize;
    let mut room = max_output;
    let mut left = FILE_FORMS;
    for i in 0..pages {
        doctwill_core::cancel::check()?;
        if pdf.missing_page_dictionary(i) {
            skipped.push((i, "missing PDF page dictionary"));
            continue;
        }
        let checked = quietly(|| check(&update, i, room, &mut lists)).unwrap_or(Err(BROKEN));
        let action = checked.map(|(action, work)| {
            if work > 0 {
                let given = work.min(PAGE_FORMS).min(left);
                left -= given;
                // Fonts and hidden text can still change what is in a form.
                pdf.allow_forms(i, if given < work { given } else { 2 * work });
            }
            action
        });
        let edit = match action {
            Ok(Action::Read(found, bytes)) => {
                actual |= found;
                content = content.saturating_add(bytes);
                continue;
            }
            Err(BROKEN) => {
                actual = true;
                if pdf.get_page(i).is_ok() {
                    continue;
                }
                Action::Skip("missing PDF page dictionary")
            }
            Err(why) => Action::Skip(why),
            Ok(Action::Text(text)) => {
                room = room.saturating_sub(text.len());
                plain.insert(i, text);
                Action::Skip("dense PDF text read without page layout")
            }
            Ok(edit @ Action::Skip(_)) => edit,
            Ok(_) if update.is_full() => Action::Skip(LARGE),
            Ok(edit) => edit,
        };
        // A known hole is no reason to renumber every good page. Keep
        // their references intact for bookmarks, form fields and tags.
        let positions = match &ids {
            Some(ids) => ids,
            None => {
                let found = super::pdf_upright::page_ids(&pdf, pages)
                    .or_else(|| rebuild(&mut update, pages).map(PageIds::Complete))
                    .ok_or_else(failed)?;
                ids.insert(found)
            }
        };
        let id = positions.get(i).ok_or_else(failed)?;
        let mut page = pdf
            .get_page(i)
            .ok()
            .and_then(|p| p.entries().cloned())
            .unwrap_or_default();
        if matches!(positions, PageIds::Complete(_))
            && pdf
                .load_object(id)
                .ok()
                .is_none_or(|obj| obj.as_dict().is_none())
        {
            page.insert("Type".into(), Object::Name("Page".into()));
            if let Some(parent) = super::pdf_upright::page_tree(&pdf) {
                page.insert("Parent".into(), Object::Reference(parent));
            }
            page.entry("MediaBox".into())
                .or_insert_with(|| Object::Array([0, 0, 612, 792].map(Object::Integer).to_vec()));
        }
        match edit {
            Action::Skip(why) => {
                page.remove("Contents");
                page.remove("Annots");
                page.insert("Resources".into(), Object::Dictionary(Names::default()));
                skipped.push((i, why));
            }
            Action::Forms(resources) => {
                page.insert("Resources".into(), parted(&mut update, resources));
                partial.push((i, OMITTED));
            }
            Action::Unwrapped(resources) => {
                page.insert("Resources".into(), parted(&mut update, resources));
                actual = true;
            }
            Action::Paths(data) => {
                page.insert("Contents".into(), update.content(data));
                partial.push((i, "painted paths omitted to keep the text"));
            }
            _ => unreachable!(),
        }
        update.set_apart(&mut page, "Resources");
        update.replace(id, &Object::Dictionary(page));
    }
    if ids.is_none() {
        return Ok(CheckedPages {
            pdf,
            skipped,
            actual,
            partial,
            plain,
            content,
        });
    }
    let copy = update.open(pages).ok_or_else(failed)?;
    copy.prepare_page_index(pages);
    for &(index, _) in &skipped {
        if copy.missing_page_dictionary(index) {
            continue;
        }
        let page = copy.get_page(index).map_err(invalid)?;
        if page
            .as_dict()
            .is_none_or(|d| d.contains_key("Contents") || d.contains_key("Annots"))
        {
            return Err(failed());
        }
    }
    if !partial.is_empty() {
        let checked = Update::new(&copy).ok_or_else(failed)?;
        let mut lists = Lists::default();
        for &(index, _) in &partial {
            let checked = check(&checked, index, 0, &mut lists);
            // A page with a damaged stream was counted as well.
            if !matches!(checked, Ok((Action::Read(..), _)) | Err(BROKEN)) {
                return Err(failed());
            }
        }
        actual = true;
    }
    Ok(CheckedPages {
        pdf: copy,
        skipped,
        actual,
        partial,
        plain,
        content: usize::MAX,
    })
}
