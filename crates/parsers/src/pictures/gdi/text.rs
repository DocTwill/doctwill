//! [MS-EMF] LogFont and EmrText, [MS-WMF] Font and TextOut. A font
//! name is a query against the system catalogue, never a path.
use super::{widths::Widths, *};
use fontdb::{Family, Query, Style, Weight};
use ttf_parser::{Face, GlyphId, OutlineBuilder, PlatformId};

pub(super) struct Font {
    pub name: String,
    pub height: f32,
    pub angle: f32,
    pub weight: u16,
    pub italic: bool,
    pub charset: u8,
    pub underline: bool,
    pub strikeout: bool,
    /// The average width that the font is asked for, or 0.
    pub width: f32,
    /// All its letters are as wide, or may be.
    pub fixed: bool,
    pub(super) resolved: std::sync::OnceLock<(Option<fontdb::ID>, bool)>,
}
impl Default for Font {
    fn default() -> Self {
        Self {
            name: String::new(),
            height: -12.,
            angle: 0.,
            weight: 400,
            italic: false,
            charset: 0,
            underline: false,
            strikeout: false,
            width: 0.,
            fixed: false,
            resolved: Default::default(),
        }
    }
}

fn encoding(charset: u8) -> &'static encoding_rs::Encoding {
    use encoding_rs::*;
    match charset {
        128 => SHIFT_JIS,
        129 => EUC_KR,
        134 => GBK,
        136 => BIG5,
        161 => WINDOWS_1253,
        162 => WINDOWS_1254,
        163 => WINDOWS_1258,
        177 => WINDOWS_1255,
        178 => WINDOWS_1256,
        186 => WINDOWS_1257,
        204 => WINDOWS_1251,
        222 => WINDOWS_874,
        238 => WINDOWS_1250,
        _ => WINDOWS_1252,
    }
}
pub(super) fn utf16(bytes: &[u8]) -> String {
    char::decode_utf16(
        bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|v| u16::from_le_bytes(*v))
            .take_while(|&v| v != 0),
    )
    .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
    .collect()
}

impl Font {
    pub(super) fn read(record: Record<'_>, at: usize, wide: bool) -> Result<Self> {
        let step = if wide { 4 } else { 2 };
        let number = |i| {
            if wide {
                record.long(at + i * step)
            } else {
                record.small(at + i * step)
            }
        };
        let flags = record.slice(at + 5 * step, 8)?;
        let face = record.0.get(at + 5 * step + 8..).ok_or_else(short)?;
        let name = if wide {
            utf16(face.get(..64).ok_or_else(short)?)
        } else {
            let len = face
                .iter()
                .position(|b| *b == 0)
                .unwrap_or(face.len())
                .min(32);
            encoding(flags[3]).decode(&face[..len]).0.into_owned()
        };
        Ok(Self {
            name,
            height: number(0)?,
            width: number(1)?.abs(),
            fixed: flags[7] & 3 == 1 || flags[7] >> 4 == 3,
            angle: -number(2)? / 10.,
            weight: number(4)? as u16,
            italic: flags[0] != 0,
            underline: flags[1] != 0,
            strikeout: flags[2] != 0,
            resolved: Default::default(),
            charset: flags[3],
        })
    }
    /// How wide these letters may be at most, in heights of the font.
    pub(super) fn widest(&self, letters: &str) -> f32 {
        let height = if self.height == 0. {
            12.
        } else {
            self.height.abs()
        };
        // From 550 on, Windows takes the bold letters. Each letter is set to whole pixels, which
        // makes a line a little longer or shorter.
        let table = Widths::of(&self.name, self.weight >= 550, self.italic);
        if let Some(length) = table.and_then(|t| t.length(letters, height, self.width)) {
            return 1.05 * length / height;
        }
        let natural: f32 = letters
            .chars()
            .map(|c| match c {
                'm' | 'w' | 'M' | 'W' | '@' | '%' => 1.2,
                _ if self.fixed => 0.7,
                'i' | 'j' | 'l' | '\'' => 0.4,
                'f' | 't' | 'r' | 'I' | ' ' | '!' | '"' | '(' | ')' | '*' | ',' | '-' | '.'
                | '/' | ':' | ';' | '[' | ']' | '|' => 0.55,
                'a'..='z' | '0'..='9' => 0.7,
                'A'..='Z' => 0.9,
                _ => 1.1,
            })
            .sum();
        // A font that is asked for a width is stretched to it.
        natural * (self.width / (0.4 * height)).max(1.)
    }
    fn id(&self) -> (Option<fontdb::ID>, bool) {
        *self.resolved.get_or_init(|| self.lookup())
    }
    fn lookup(&self) -> (Option<fontdb::ID>, bool) {
        let db = &vector::FONTS;
        let name = self.name.trim_start_matches('@');
        let query = Query {
            families: &[Family::Name(name)],
            weight: Weight(if self.weight == 0 { 400 } else { self.weight }),
            style: if self.italic {
                Style::Italic
            } else {
                Style::Normal
            },
            ..Query::default()
        };
        if let Some(id) = db.query(&query) {
            return (Some(id), false);
        }
        if let Some(equivalent) = vector::equivalent(name)
            && let Some(id) = db.query(&Query {
                families: &[Family::Name(equivalent)],
                ..query
            })
        {
            return (Some(id), false);
        }
        let fallback = Query {
            families: &[Family::SansSerif],
            ..query
        };
        (db.query(&fallback), !name.is_empty())
    }
}

struct Outline(PathBuilder);
impl OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(x, y);
    }
    fn quad_to(&mut self, x: f32, y: f32, u: f32, v: f32) {
        self.0.quad_to(x, y, u, v);
    }
    fn curve_to(&mut self, x: f32, y: f32, u: f32, v: f32, a: f32, b: f32) {
        self.0.cubic_to(x, y, u, v, a, b);
    }
    fn close(&mut self) {
        self.0.close();
    }
}

fn glyph(face: &Face<'_>, ch: char, symbol: bool) -> Option<GlyphId> {
    // Windows symbol fonts map byte values through a non-Unicode cmap,
    // commonly offset by F000 (OpenType cmap, platform 3 encoding 0).
    if symbol && let Some(map) = face.tables().cmap {
        for table in map.subtables {
            if table.platform_id == PlatformId::Windows && table.encoding_id == 0 {
                let code = u32::from(ch);
                if let Some(id) = table
                    .glyph_index(code)
                    .or_else(|| table.glyph_index(code | 0xf000))
                {
                    return Some(id);
                }
            }
        }
    }
    face.glyph_index(ch)
}

pub(super) struct Text<'a> {
    pub at: Point,
    pub value: &'a [u8],
    pub wide: bool,
    pub flags: u32,
    pub advances: Vec<Point>,
    pub area: Option<Rect>,
    /// Its letters stay upright whichever way the axes of the drawing point. Only the advanced
    /// mode of an EMF record mirrors them.
    pub upright: bool,
}

impl Text<'_> {
    /// How its letters are turned and scaled. GDI writes them upright and to the right, and where
    /// one axis points the other way it turns them the other way round.
    pub(super) fn stands(&self, angle: f32, t: Transform) -> (f32, Transform) {
        if !self.upright || t.kx != 0. || t.ky != 0. {
            return (angle, t);
        }
        let angle = if t.sx * t.sy < 0. { -angle } else { angle };
        let (sx, sy) = (t.sx.abs(), t.sy.abs());
        (angle, Transform { sx, sy, ..t })
    }
    /// Where its letters end that are so long, from where they start.
    pub(super) fn end(&self, long: Point, angle: f32, t: Transform) -> Point {
        let mut end = long;
        Transform::from_rotate(angle).map_point(&mut end);
        if self.upright && t.kx == 0. && t.ky == 0. && t.sx < 0. {
            // To the right all the same.
            end = Point::from_xy(-end.x, -end.y);
        }
        end
    }
    fn letters(&self, charset: u8) -> String {
        if self.flags & 0x10 != 0 {
            String::new()
        } else if self.wide {
            utf16(self.value)
        } else if charset == 2 {
            self.value.iter().copied().map(char::from).collect()
        } else {
            encoding(charset).decode(self.value).0.into_owned()
        }
    }
}

impl Drawing<'_> {
    /// Keep a run together when one installed face covers all its letters.
    /// Never reinterpret glyph indices or symbol bytes in another font.
    fn covering_face(&mut self, original: fontdb::ID, text: &str, font: &Font) -> fontdb::ID {
        if text.is_empty() || font.charset == 2 {
            return original;
        }
        let db = &vector::FONTS;
        let covers = |id| {
            db.with_face_data(id, |bytes, index| {
                Face::parse(bytes, index).is_ok_and(|face| {
                    text.chars()
                        .all(|ch| ch.is_whitespace() || face.glyph_index(ch).is_some())
                })
            })
            .unwrap_or(false)
        };
        if covers(original) {
            return original;
        }
        if let Some(id) = self.glyph_face
            && covers(id)
        {
            return id;
        }
        let preferred = [
            "Noto Sans CJK TC",
            "Noto Sans CJK SC",
            "Microsoft JhengHei",
            "PingFang TC",
            "WenQuanYi Zen Hei",
            "DejaVu Sans",
        ];
        let candidates = preferred
            .iter()
            .filter_map(|name| {
                db.query(&Query {
                    families: &[Family::Name(name)],
                    weight: Weight(font.weight.max(400)),
                    ..Query::default()
                })
            })
            .chain(db.faces().map(|face| face.id));
        for id in candidates {
            if self.probes == 0 {
                break;
            }
            self.probes -= 1;
            if id != original && covers(id) {
                self.glyph_face = Some(id);
                return id;
            }
        }
        original
    }

    pub(super) fn text(&mut self, text: Text<'_>, k: u32) -> Result<()> {
        let font = Arc::clone(&self.dc.font);
        if text.value.len().div_ceil(if text.wide { 2 } else { 1 }) > self.limits.max_blocks {
            return Err(Error::Limit("max_blocks", self.limits.max_blocks));
        }
        if self.scene.is_some() {
            // A glyph index names a place in a particular font program.
            // Only character codes can use the shared Office symbol table.
            let indices = text.flags & 0x10 != 0;
            let face = font.name.trim_start_matches('@');
            let symbol =
                crate::symbol_fonts::Font::named(face).filter(|f| !indices && f.name() == "Symbol");
            let letters = text.letters(if symbol.is_some() { 2 } else { font.charset });
            if let Some(symbol) = symbol {
                let sign = |c: char| {
                    let code = u32::from(c);
                    symbol.sign(if crate::symbol_fonts::is_code(c) {
                        code - 0xf000
                    } else {
                        code
                    })
                };
                if let Some(signs) = letters.chars().map(sign).collect::<Option<String>>() {
                    return self.keep(&text, signs, false);
                }
            }
            return self.keep(
                &text,
                letters,
                indices || font.charset == 2 || symbol.is_some(),
            );
        }
        let t = self.matrix()?;
        let height = if font.height == 0. {
            12.
        } else {
            font.height.abs()
        };
        let letters = text.value.len().div_ceil(if text.wide { 2 } else { 1 });
        if letters > 8192 {
            return Err(invalid("metafile text run limit exceeded"));
        }
        if self.canvas.is_some() {
            // A separate text record may require a font lookup and
            // glyph layout even when it contains only one letter.
            self.charge(8192)?;
            self.letters = self.letters.saturating_add(letters);
            if self.letters > 32768 {
                return Err(invalid("metafile text budget exceeded"));
            }
            let (sx, sy) = t.get_scale();
            let side = height * sx.max(sy);
            self.charge((side * side * letters as f32) as u64)?;
        }
        let angle = Transform::from_rotate(font.angle);
        let ts = angle.post_concat(t);
        if !text.value.is_empty() {
            self.line = self.line.min(height * ts.kx.hypot(ts.sy));
        }
        if self.canvas.is_none() {
            return Ok(());
        }
        let saved = self.dc.clip.clone();
        if let Some(rect) = text.area {
            if text.flags & 2 != 0 {
                self.paint(&PathBuilder::from_rect(rect), t, self.dc.paper, None)?;
            }
            if text.flags & 4 != 0 {
                self.intersect_rect(rect, t, k)?;
            }
        }
        if !text.value.is_empty() {
            let (id, mut missing) = font.id();
            let chars = text.letters(font.charset);
            let id = id.map(|primary| {
                // Some producers split words into individual records.
                // Reuse a successful search for a repeated character.
                if letters == 1
                    && font.charset != 2
                    && let Some(ch) = chars.chars().next()
                {
                    if let Some((base, previous, selected)) = self.last_glyph
                        && base == primary
                        && previous == ch
                    {
                        return selected;
                    }
                    let selected = self.covering_face(primary, &chars, &font);
                    self.last_glyph = Some((primary, ch, selected));
                    return selected;
                }
                self.covering_face(primary, &chars, &font)
            });
            let rendered = id
                .and_then(|id| {
                    vector::FONTS.with_face_data(id, |data, index| {
                        let Ok(face) = Face::parse(data, index) else {
                            return Ok(false);
                        };
                        self.paint_text(&text, &chars, &face, t, height, &mut missing)?;
                        Ok::<_, Error>(true)
                    })
                })
                .transpose()?
                .unwrap_or(false);
            if missing || !rendered {
                self.fonts += 1;
            }
        }
        self.dc.clip = saved;
        Ok(())
    }
    fn paint_text(
        &mut self,
        text: &Text<'_>,
        chars: &str,
        face: &Face<'_>,
        matrix: Transform,
        height: f32,
        missing: &mut bool,
    ) -> Result<()> {
        let font = Arc::clone(&self.dc.font);
        let scale = height
            / if font.height > 0. {
                f32::from(face.height()).max(1.)
            } else {
                f32::from(face.units_per_em())
            };
        let mut advance = Point::zero();
        let indexed = text.flags & 0x10 != 0;
        let mut run = Vec::new();
        let mut add = |id: Option<GlyphId>, space: bool, i: usize| {
            if id.is_none() {
                *missing = true;
            }
            let id = id.unwrap_or(GlyphId(0));
            run.push((id, space, advance));
            let dx = text.advances.get(i).copied().unwrap_or_else(|| {
                Point::from_xy(
                    scale * f32::from(face.glyph_hor_advance(id).unwrap_or(0)),
                    0.,
                )
            });
            advance.x += dx.x;
            advance.y += dx.y;
        };
        if indexed {
            for (i, value) in text.value.as_chunks::<2>().0.iter().enumerate() {
                let id = u16::from_le_bytes(*value);
                add(
                    (id < face.number_of_glyphs()).then_some(GlyphId(id)),
                    false,
                    i,
                );
            }
        } else {
            for (i, ch) in chars.chars().enumerate() {
                add(glyph(face, ch, font.charset == 2), ch.is_whitespace(), i);
            }
        }
        let align = self.dc.align;
        let mut at = if align & 1 != 0 {
            self.dc.current
        } else {
            text.at
        };
        if align & 1 != 0 {
            let end = text.end(advance, font.angle, matrix);
            self.dc.current = Point::from_xy(at.x + end.x, at.y + end.y);
        }
        let (angle, mut local) = text.stands(font.angle, matrix);
        let mut rotation = Transform::from_rotate(angle);
        let dx = match align & 6 {
            2 => -advance.x,
            6 => -advance.x * 0.5,
            _ => 0.,
        };
        let top = scale * f32::from(face.ascender());
        let bottom = scale * f32::from(face.descender());
        let dy = match align & 24 {
            24 => 0.,
            8 => bottom,
            _ => top,
        };
        rotation = rotation.pre_translate(dx, dy);
        matrix.map_point(&mut at);
        local.tx = at.x;
        local.ty = at.y;
        let t = rotation.post_concat(local);
        if self.dc.opaque
            && text.flags & 2 == 0
            && let Some(rect) = Rect::from_xywh(0., -top, advance.x, top - bottom)
        {
            self.paint(&PathBuilder::from_rect(rect), t, self.dc.paper, None)?;
        }
        let mut pen = Outline(PathBuilder::new());
        let mut cache = HashMap::new();
        // A short string of repeated glyphs can expand into millions of
        // outline points. Flush completed glyphs in batches instead of
        // keeping a path for an entire untrusted text record.
        let mut segments = 0;
        for (id, space, at) in run {
            if space {
                continue;
            }
            let path = cache.entry(id.0).or_insert_with(|| {
                let mut glyph = Outline(PathBuilder::new());
                face.outline_glyph(id, &mut glyph);
                glyph.0.finish()
            });
            if let Some(path) = path {
                let transform = Transform::from_scale(scale, -scale).post_translate(at.x, at.y);
                self.charge(path.len() as u64)?;
                segments += path.len();
                if segments > 1024 {
                    if let Some(batch) = pen.0.finish() {
                        self.paint_glyphs(&batch, t)?;
                    }
                    pen = Outline(PathBuilder::new());
                    segments = path.len();
                }
                if let Some(outline) = path.clone().transform(transform) {
                    pen.0.push_path(&outline);
                }
            } else {
                *missing = true;
            }
        }
        for (show, y) in [
            (font.underline, height / 12.),
            (font.strikeout, -height / 3.),
        ] {
            if show && let Some(rect) = Rect::from_xywh(0., y, advance.x, height / 16.) {
                pen.0.push_rect(rect);
            }
        }
        if let Some(path) = pen.0.finish() {
            self.paint_glyphs(&path, t)?;
        }
        Ok(())
    }

    fn paint_glyphs(&mut self, path: &Path, t: Transform) -> Result<()> {
        let rule = self.dc.rule;
        self.dc.rule = FillRule::Winding;
        let result = self.paint(path, t, self.dc.ink, None);
        self.dc.rule = rule;
        result
    }
}
