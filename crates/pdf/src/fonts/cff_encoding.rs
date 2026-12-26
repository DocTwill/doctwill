// Modified by DocTwill from pdf_oxide 0.3.78 for read-only document extraction.
//! CFF (Compact Font Format) encoding parser.
//!
//! Parses the built-in encoding table from CFF font programs and resolves
//! PDF content-stream bytes to glyph IDs.
//!
//! # Two byte → GID resolution paths
//!
//! Simple CFF fonts have two potential sources of byte → glyph mapping
//! information, and PDFs decide between them according to ISO 32000-1
//! §9.6.6:
//!
//! 1. **The PDF font dictionary's `/Encoding`** is authoritative for
//!    simple fonts (Type 1 / TrueType / CFF). It supplies byte → glyph
//!    *name*; the CFF Charset then resolves the name → SID → GID.
//!    [`parse_cff_gid_mapping_with_pdf_encoding`] implements this path.
//!
//! 2. **The CFF font program's own Encoding table** (CFF Tech Note #5176
//!    §12) supplies byte → GID directly. This is the *fallback* when no
//!    PDF-level encoding is supplied (e.g. an `Encoding::Identity` caller).
//!    [`parse_cff_gid_mapping`] implements this path.
//!
//! Subsetter-emitted CFF Encoding tables are frequently sparse —
//! some prepress subsetters commonly emit only `0x20 → space` and
//! `0x41 → A` while the Charset enumerates the full subset — so callers
//! that have the PDF `/Encoding` in hand should always go through the
//! `_with_pdf_encoding` entrypoint. The CFF Encoding path is preserved
//! for backwards compatibility and as a final fallback when the PDF side
//! cannot supply a byte → name resolver.
//!
//! Per PDF spec §9.6.6.2, when no `/BaseEncoding` is specified in an
//! encoding dictionary, the implicit base encoding is the font program's
//! built-in encoding — this module also provides [`parse_cff_encoding`]
//! for that legacy lookup.

use std::collections::HashMap;
use std::sync::OnceLock;

/// Standard CFF string IDs (SIDs) 0-390 per CFF specification Table A-2.
/// Only the subset needed for encoding (common glyph names).
fn sid_to_name(sid: u16) -> Option<&'static str> {
    // CFF predefined strings (SID 0-390)
    // Full table from Adobe CFF specification, Appendix A
    static SID_NAMES: &[&str] = &[
        ".notdef",             // 0
        "space",               // 1
        "exclam",              // 2
        "quotedbl",            // 3
        "numbersign",          // 4
        "dollar",              // 5
        "percent",             // 6
        "ampersand",           // 7
        "quoteright",          // 8
        "parenleft",           // 9
        "parenright",          // 10
        "asterisk",            // 11
        "plus",                // 12
        "comma",               // 13
        "hyphen",              // 14
        "period",              // 15
        "slash",               // 16
        "zero",                // 17
        "one",                 // 18
        "two",                 // 19
        "three",               // 20
        "four",                // 21
        "five",                // 22
        "six",                 // 23
        "seven",               // 24
        "eight",               // 25
        "nine",                // 26
        "colon",               // 27
        "semicolon",           // 28
        "less",                // 29
        "equal",               // 30
        "greater",             // 31
        "question",            // 32
        "at",                  // 33
        "A",                   // 34
        "B",                   // 35
        "C",                   // 36
        "D",                   // 37
        "E",                   // 38
        "F",                   // 39
        "G",                   // 40
        "H",                   // 41
        "I",                   // 42
        "J",                   // 43
        "K",                   // 44
        "L",                   // 45
        "M",                   // 46
        "N",                   // 47
        "O",                   // 48
        "P",                   // 49
        "Q",                   // 50
        "R",                   // 51
        "S",                   // 52
        "T",                   // 53
        "U",                   // 54
        "V",                   // 55
        "W",                   // 56
        "X",                   // 57
        "Y",                   // 58
        "Z",                   // 59
        "bracketleft",         // 60
        "backslash",           // 61
        "bracketright",        // 62
        "asciicircum",         // 63
        "underscore",          // 64
        "quoteleft",           // 65
        "a",                   // 66
        "b",                   // 67
        "c",                   // 68
        "d",                   // 69
        "e",                   // 70
        "f",                   // 71
        "g",                   // 72
        "h",                   // 73
        "i",                   // 74
        "j",                   // 75
        "k",                   // 76
        "l",                   // 77
        "m",                   // 78
        "n",                   // 79
        "o",                   // 80
        "p",                   // 81
        "q",                   // 82
        "r",                   // 83
        "s",                   // 84
        "t",                   // 85
        "u",                   // 86
        "v",                   // 87
        "w",                   // 88
        "x",                   // 89
        "y",                   // 90
        "z",                   // 91
        "braceleft",           // 92
        "bar",                 // 93
        "braceright",          // 94
        "asciitilde",          // 95
        "exclamdown",          // 96
        "cent",                // 97
        "sterling",            // 98
        "fraction",            // 99
        "yen",                 // 100
        "florin",              // 101
        "section",             // 102
        "currency",            // 103
        "quotesingle",         // 104
        "quotedblleft",        // 105
        "guillemotleft",       // 106
        "guilsinglleft",       // 107
        "guilsinglright",      // 108
        "fi",                  // 109
        "fl",                  // 110
        "endash",              // 111
        "dagger",              // 112
        "daggerdbl",           // 113
        "periodcentered",      // 114
        "paragraph",           // 115
        "bullet",              // 116
        "quotesinglbase",      // 117
        "quotedblbase",        // 118
        "quotedblright",       // 119
        "guillemotright",      // 120
        "ellipsis",            // 121
        "perthousand",         // 122
        "questiondown",        // 123
        "grave",               // 124
        "acute",               // 125
        "circumflex",          // 126
        "tilde",               // 127
        "macron",              // 128
        "breve",               // 129
        "dotaccent",           // 130
        "dieresis",            // 131
        "ring",                // 132
        "cedilla",             // 133
        "hungarumlaut",        // 134
        "ogonek",              // 135
        "caron",               // 136
        "emdash",              // 137
        "AE",                  // 138
        "ordfeminine",         // 139
        "Lslash",              // 140
        "Oslash",              // 141
        "OE",                  // 142
        "ordmasculine",        // 143
        "ae",                  // 144
        "dotlessi",            // 145
        "lslash",              // 146
        "oslash",              // 147
        "oe",                  // 148
        "germandbls",          // 149
        "onesuperior",         // 150
        "logicalnot",          // 151
        "mu",                  // 152
        "trademark",           // 153
        "Eth",                 // 154
        "onehalf",             // 155
        "plusminus",           // 156
        "Thorn",               // 157
        "onequarter",          // 158
        "divide",              // 159
        "brokenbar",           // 160
        "degree",              // 161
        "thorn",               // 162
        "threequarters",       // 163
        "twosuperior",         // 164
        "registered",          // 165
        "minus",               // 166
        "eth",                 // 167
        "multiply",            // 168
        "threesuperior",       // 169
        "copyright",           // 170
        "Aacute",              // 171
        "Acircumflex",         // 172
        "Adieresis",           // 173
        "Agrave",              // 174
        "Aring",               // 175
        "Atilde",              // 176
        "Ccedilla",            // 177
        "Eacute",              // 178
        "Ecircumflex",         // 179
        "Edieresis",           // 180
        "Egrave",              // 181
        "Iacute",              // 182
        "Icircumflex",         // 183
        "Idieresis",           // 184
        "Igrave",              // 185
        "Ntilde",              // 186
        "Oacute",              // 187
        "Ocircumflex",         // 188
        "Odieresis",           // 189
        "Ograve",              // 190
        "Otilde",              // 191
        "Scaron",              // 192
        "Uacute",              // 193
        "Ucircumflex",         // 194
        "Udieresis",           // 195
        "Ugrave",              // 196
        "Yacute",              // 197
        "Ydieresis",           // 198
        "Zcaron",              // 199
        "aacute",              // 200
        "acircumflex",         // 201
        "adieresis",           // 202
        "agrave",              // 203
        "aring",               // 204
        "atilde",              // 205
        "ccedilla",            // 206
        "eacute",              // 207
        "ecircumflex",         // 208
        "edieresis",           // 209
        "egrave",              // 210
        "iacute",              // 211
        "icircumflex",         // 212
        "idieresis",           // 213
        "igrave",              // 214
        "ntilde",              // 215
        "oacute",              // 216
        "ocircumflex",         // 217
        "odieresis",           // 218
        "ograve",              // 219
        "otilde",              // 220
        "scaron",              // 221
        "uacute",              // 222
        "ucircumflex",         // 223
        "udieresis",           // 224
        "ugrave",              // 225
        "yacute",              // 226
        "ydieresis",           // 227
        "zcaron",              // 228
        "exclamsmall",         // 229
        "Hungarumlautsmall",   // 230
        "dollaroldstyle",      // 231
        "dollarsuperior",      // 232
        "ampersandsmall",      // 233
        "Acutesmall",          // 234
        "parenleftsuperior",   // 235
        "parenrightsuperior",  // 236
        "twodotenleader",      // 237
        "onedotenleader",      // 238
        "zerooldstyle",        // 239
        "oneoldstyle",         // 240
        "twooldstyle",         // 241
        "threeoldstyle",       // 242
        "fouroldstyle",        // 243
        "fiveoldstyle",        // 244
        "sixoldstyle",         // 245
        "sevenoldstyle",       // 246
        "eightoldstyle",       // 247
        "nineoldstyle",        // 248
        "commasuperior",       // 249
        "threequartersemdash", // 250
        "periodsuperior",      // 251
        "questionsmall",       // 252
        "asuperior",           // 253
        "bsuperior",           // 254
        "centsuperior",        // 255
        "dsuperior",           // 256
        "esuperior",           // 257
        "isuperior",           // 258
        "lsuperior",           // 259
        "msuperior",           // 260
        "nsuperior",           // 261
        "osuperior",           // 262
        "rsuperior",           // 263
        "ssuperior",           // 264
        "tsuperior",           // 265
        "ff",                  // 266
        "ffi",                 // 267
        "ffl",                 // 268
        "parenleftinferior",   // 269
        "parenrightinferior",  // 270
        "Circumflexsmall",     // 271
        "hyphensuperior",      // 272
        "Gravesmall",          // 273
        "Asmall",              // 274
        "Bsmall",              // 275
        "Csmall",              // 276
        "Dsmall",              // 277
        "Esmall",              // 278
        "Fsmall",              // 279
        "Gsmall",              // 280
        "Hsmall",              // 281
        "Ismall",              // 282
        "Jsmall",              // 283
        "Ksmall",              // 284
        "Lsmall",              // 285
        "Msmall",              // 286
        "Nsmall",              // 287
        "Osmall",              // 288
        "Psmall",              // 289
        "Qsmall",              // 290
        "Rsmall",              // 291
        "Ssmall",              // 292
        "Tsmall",              // 293
        "Usmall",              // 294
        "Vsmall",              // 295
        "Wsmall",              // 296
        "Xsmall",              // 297
        "Ysmall",              // 298
        "Zsmall",              // 299
        "colonmonetary",       // 300
        "onefitted",           // 301
        "rupiah",              // 302
        "Tildesmall",          // 303
        "exclamdownsmall",     // 304
        "centoldstyle",        // 305
        "Lslashsmall",         // 306
        "Scaronsmall",         // 307
        "Zcaronsmall",         // 308
        "Dieresissmall",       // 309
        "Brevesmall",          // 310
        "Caronsmall",          // 311
        "Dotaccentsmall",      // 312
        "Macronsmall",         // 313
        "figuredash",          // 314
        "hypheninferior",      // 315
        "Ogoneksmall",         // 316
        "Ringsmall",           // 317
        "Cedillasmall",        // 318
        "questiondownsmall",   // 319
        "oneeighth",           // 320
        "threeeighths",        // 321
        "fiveeighths",         // 322
        "seveneighths",        // 323
        "onethird",            // 324
        "twothirds",           // 325
        "zerosuperior",        // 326
        "foursuperior",        // 327
        "fivesuperior",        // 328
        "sixsuperior",         // 329
        "sevensuperior",       // 330
        "eightsuperior",       // 331
        "ninesuperior",        // 332
        "zeroinferior",        // 333
        "oneinferior",         // 334
        "twoinferior",         // 335
        "threeinferior",       // 336
        "fourinferior",        // 337
        "fiveinferior",        // 338
        "sixinferior",         // 339
        "seveninferior",       // 340
        "eightinferior",       // 341
        "nineinferior",        // 342
        "centinferior",        // 343
        "dollarinferior",      // 344
        "periodinferior",      // 345
        "commainferior",       // 346
        "Agravesmall",         // 347
        "Aacutesmall",         // 348
        "Acircumflexsmall",    // 349
        "Atildesmall",         // 350
        "Adieresissmall",      // 351
        "Aringsmall",          // 352
        "AEsmall",             // 353
        "Ccedillasmall",       // 354
        "Egravesmall",         // 355
        "Eacutesmall",         // 356
        "Ecircumflexsmall",    // 357
        "Edieresissmall",      // 358
        "Igravesmall",         // 359
        "Iacutesmall",         // 360
        "Icircumflexsmall",    // 361
        "Idieresissmall",      // 362
        "Ethsmall",            // 363
        "Ntildesmall",         // 364
        "Ogravesmall",         // 365
        "Oacutesmall",         // 366
        "Ocircumflexsmall",    // 367
        "Otildesmall",         // 368
        "Odieresissmall",      // 369
        "OEsmall",             // 370
        "Oslashsmall",         // 371
        "Ugravesmall",         // 372
        "Uacutesmall",         // 373
        "Ucircumflexsmall",    // 374
        "Udieresissmall",      // 375
        "Yacutesmall",         // 376
        "Thornsmall",          // 377
        "Ydieresissmall",      // 378
        "001.000",             // 379
        "001.001",             // 380
        "001.002",             // 381
        "001.003",             // 382
        "Black",               // 383
        "Bold",                // 384
        "Book",                // 385
        "Light",               // 386
        "Medium",              // 387
        "Regular",             // 388
        "Roman",               // 389
        "Semibold",            // 390
    ];

    if (sid as usize) < SID_NAMES.len() {
        Some(SID_NAMES[sid as usize])
    } else {
        None
    }
}

#[cfg(test)]
thread_local! {
    /// How often a list was read to its end.
    static LISTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Parse a CFF INDEX structure, returning byte slices for each entry.
fn parse_index(data: &[u8], offset: usize) -> Option<(Vec<&[u8]>, usize)> {
    #[cfg(test)]
    LISTS.with(|lists| lists.set(lists.get() + 1));
    if offset + 2 > data.len() {
        return None;
    }
    let count = u16::from_be_bytes([data[offset], data[offset + 1]]) as usize;
    if count == 0 {
        return Some((Vec::new(), offset + 2));
    }

    if offset + 3 > data.len() {
        return None;
    }
    let off_size = data[offset + 2] as usize;
    if off_size == 0 || off_size > 4 {
        return None;
    }

    let offset_array_start = offset + 3;
    let offset_array_len = (count + 1) * off_size;
    if offset_array_start + offset_array_len > data.len() {
        return None;
    }

    // Read offsets
    let mut offsets = Vec::with_capacity(count + 1);
    for i in 0..=count {
        let pos = offset_array_start + i * off_size;
        let mut val: u32 = 0;
        for j in 0..off_size {
            val = (val << 8) | data[pos + j] as u32;
        }
        offsets.push(val as usize);
    }

    let data_start = offset_array_start + offset_array_len;
    let mut entries = Vec::with_capacity(count);
    for i in 0..count {
        let start = data_start + offsets[i] - 1; // CFF offsets are 1-based
        let end = data_start + offsets[i + 1] - 1;
        if start > data.len() || end > data.len() || start > end {
            return None;
        }
        entries.push(&data[start..end]);
    }

    let next_offset = data_start + offsets[count] - 1;
    Some((entries, next_offset))
}

/// An INDEX of a CFF program whose entries are looked up one by one.
#[derive(Clone, Copy)]
pub(crate) struct Index<'a> {
    data: &'a [u8],
    /// Where the list of places begins, how many bytes a place has, and how many entries there are.
    list: usize,
    size: usize,
    count: usize,
}

impl<'a> Index<'a> {
    fn new(data: &'a [u8], offset: usize) -> Option<Self> {
        let count = usize::try_from(read_index_count(data, offset)?).ok()?;
        // An empty INDEX has nothing but its count.
        let size = if count == 0 {
            0
        } else {
            usize::from(*data.get(offset + 2)?)
        };
        (size <= 4).then_some(Self {
            data,
            list: offset + 3,
            size,
            count,
        })
    }

    /// Where an entry begins. The one behind the last begins at the end.
    fn place(&self, entry: usize) -> Option<usize> {
        if self.size == 0 {
            return (self.count == 0).then_some(self.list - 1);
        }
        let at = self.list + entry * self.size;
        let bytes = self.data.get(at..at + self.size)?;
        let place = bytes.iter().fold(0, |sum, b| sum << 8 | usize::from(*b));
        // Places are counted from the byte before the first entry.
        (self.list + (self.count + 1) * self.size - 1).checked_add(place)
    }

    pub fn len(&self) -> usize {
        self.count
    }

    pub fn get(&self, entry: usize) -> Option<&'a [u8]> {
        (entry < self.count).then_some(())?;
        self.data.get(self.place(entry)?..self.place(entry + 1)?)
    }

    fn end(&self) -> Option<usize> {
        self.place(self.count)
    }
}

/// The longest Top DICT that is read again for each glyph. One has about 100 bytes.
const TOP_DICT: usize = 4096;

/// The bytes that draw a glyph of a CFF program (operator 17 tells where they are). The
/// others are not looked at.
pub(super) fn glyph_program(cff: &[u8], glyph: u16) -> Option<&[u8]> {
    let names = Index::new(cff, usize::from(*cff.get(2)?))?;
    let top = Index::new(cff, names.end()?)?.get(0)?;
    let entries = dict_entries(top.get(..TOP_DICT).unwrap_or(top))?;
    let (_, numbers) = entries.iter().find(|(operator, _)| *operator == 17)?;
    let glyphs = Index::new(cff, usize::try_from(*numbers.first()?).ok()?)?;
    glyphs.get(glyph.into())
}

/// Parse a CFF DICT operand (integer or real).
/// Returns (value, bytes consumed).
fn parse_dict_operand(data: &[u8], pos: usize) -> Option<(i32, usize)> {
    if pos >= data.len() {
        return None;
    }
    let b0 = data[pos] as i32;
    match b0 {
        // Integer: 1 byte
        32..=246 => Some((b0 - 139, 1)),
        // Integer: 2 bytes
        247..=250 => {
            if pos + 1 >= data.len() {
                return None;
            }
            let b1 = data[pos + 1] as i32;
            Some(((b0 - 247) * 256 + b1 + 108, 2))
        }
        251..=254 => {
            if pos + 1 >= data.len() {
                return None;
            }
            let b1 = data[pos + 1] as i32;
            Some((-(b0 - 251) * 256 - b1 - 108, 2))
        }
        // Integer: 3 bytes (16-bit)
        28 => {
            if pos + 2 >= data.len() {
                return None;
            }
            let val = i16::from_be_bytes([data[pos + 1], data[pos + 2]]) as i32;
            Some((val, 3))
        }
        // Integer: 5 bytes (32-bit)
        29 => {
            if pos + 4 >= data.len() {
                return None;
            }
            let val =
                i32::from_be_bytes([data[pos + 1], data[pos + 2], data[pos + 3], data[pos + 4]]);
            Some((val, 5))
        }
        // Real number (skip, we only need integers for encoding/charset offsets)
        30 => {
            let mut i = pos + 1;
            while i < data.len() {
                let nibble1 = (data[i] >> 4) & 0x0F;
                let nibble2 = data[i] & 0x0F;
                if nibble1 == 0x0F || nibble2 == 0x0F {
                    return Some((0, i - pos + 1));
                }
                i += 1;
            }
            None
        }
        _ => None,
    }
}

/// Decode a CFF DICT real number (`b0 == 30`) into an `f64`.
///
/// Adobe Technical Note #5176 §4 encodes a real as packed nibbles: `0`-`9` are
/// digits, `0xa` a decimal point, `0xb` `E`, `0xc` `E-`, `0xe` a minus sign and
/// `0xf` terminates. `parse_dict_operand` deliberately discards these — it only
/// needs the integer offsets — so this reads them properly where the value
/// matters.
///
/// Returns `(value, bytes consumed including the 30 marker)`.
fn parse_dict_real(data: &[u8], pos: usize) -> Option<(f64, usize)> {
    if pos >= data.len() || data[pos] != 30 {
        return None;
    }
    let mut text = String::new();
    let mut i = pos + 1;
    while i < data.len() {
        for nib in [(data[i] >> 4) & 0x0F, data[i] & 0x0F] {
            match nib {
                0..=9 => text.push((b'0' + nib) as char),
                0xa => text.push('.'),
                0xb => text.push('E'),
                0xc => text.push_str("E-"),
                0xe => text.push('-'),
                0xf => return text.parse::<f64>().ok().map(|v| (v, i - pos + 1)),
                _ => {} // 0xd is reserved
            }
        }
        i += 1;
    }
    None
}

/// The uniform glyph-space scale declared by a bare CFF's Top DICT
/// `/FontMatrix` (Adobe TN #5176, operator `12 7`), if it has one and it is a
/// plain uniform scale.
///
/// ISO 32000-1:2008 §9.2.2 (`docs/spec/pdf.md`:8459-8461) fixes glyph space:
/// "The transformation from glyph space to text space shall be defined by the
/// font matrix. For most types of fonts, this matrix shall be predefined to map
/// 1000 units of glyph space to 1 unit of text space." A CFF is free to declare
/// otherwise, and subsetters targeting a 2048-unit em routinely do. The
/// charstring coordinates are then in those units, so assuming 1000 paints
/// every outline at `2048/1000` of its intended size.
///
/// Returns `None` for a skewed, rotated, non-uniform or absent matrix — the
/// caller keeps its 1000-unit default, which is also the CFF default.
pub(crate) fn parse_cff_font_matrix_scale(font_data: &[u8]) -> Option<f64> {
    let cff_data = extract_cff_from_opentype(font_data).unwrap_or(font_data);
    if cff_data.len() < 4 || cff_data[0] != 1 {
        return None;
    }
    let hdr_size = cff_data[2] as usize;
    let (_, after_name) = parse_index(cff_data, hdr_size)?;
    let (top_dicts, _) = parse_index(cff_data, after_name)?;
    let dict = top_dicts.first()?;

    let mut operands: Vec<f64> = Vec::new();
    let mut pos = 0usize;
    while pos < dict.len() {
        let b0 = dict[pos];
        if b0 <= 21 {
            let op = if b0 == 12 {
                pos += 1;
                if pos >= dict.len() {
                    break;
                }
                (12u16 << 8) | dict[pos] as u16
            } else {
                b0 as u16
            };
            // 12 7 = FontMatrix, six operands [a b c d e f].
            if op == 0x0C07 && operands.len() >= 6 {
                let m = &operands[operands.len() - 6..];
                let (a, b, c, d) = (m[0], m[1], m[2], m[3]);
                // Only a plain uniform scale is safe to fold into unitsPerEm.
                if b.abs() < 1e-12 && c.abs() < 1e-12 && a > 0.0 && (a - d).abs() < 1e-12 {
                    return Some(a);
                }
                return None;
            }
            operands.clear();
            pos += 1;
        } else if b0 == 30 {
            let (v, used) = parse_dict_real(dict, pos)?;
            operands.push(v);
            pos += used;
        } else {
            let (v, used) = parse_dict_operand(dict, pos)?;
            operands.push(v as f64);
            pos += used;
        }
    }
    None
}

/// Map CIDs to glyph indices through a CID-keyed CFF's charset.
///
/// ISO 32000-1:2008 §9.7.4.2 (`docs/spec/pdf.md`:18641-18644) splits on whether
/// the embedded program is CID-keyed:
///
/// > The "CFF" font program has a Top DICT that uses CIDFont operators: The
/// > CIDs shall be used to determine the GID value for the glyph procedure
/// > using the charset table in the CFF program.
///
/// and the NOTE at :18646 is explicit that "Although in many fonts the CID
/// value and GID value are the same, the CID and GID values may differ."
/// Only when the Top DICT does **not** use CIDFont operators (:18649-18650)
/// may "the CIDs … be used directly as GID values".
///
/// In a CID-keyed CFF the charset stores a CID per glyph rather than a SID, so
/// inverting it gives the mapping the clause asks for.
///
/// Returns `None` when the font is not CID-keyed — the caller then uses the CID
/// as the GID, which is what the second branch of the clause requires.
pub(crate) fn parse_cff_cid_to_gid(font_data: &[u8]) -> Option<HashMap<u16, u16>> {
    let cff_data = extract_cff_from_opentype(font_data).unwrap_or(font_data);
    if cff_data.len() < 4 || cff_data[0] != 1 {
        return None;
    }
    let hdr_size = cff_data[2] as usize;
    let (_, after_name) = parse_index(cff_data, hdr_size)?;
    let (top_dicts, _) = parse_index(cff_data, after_name)?;
    let dict = top_dicts.first()?;

    // ROS (operator 12 30) is what makes a CFF CID-keyed.
    if !top_dict_has_ros(dict) {
        return None;
    }

    // Returns (charstrings, encoding, charset) — in that order.
    let (charstrings_offset, _encoding_offset, charset_offset) =
        parse_top_dict_with_charstrings(dict);
    if charstrings_offset <= 0 {
        return None;
    }
    let num_glyphs = read_index_count(cff_data, charstrings_offset as usize)? as usize;

    // Charset offsets 0/1/2 name the predefined charsets, none of which is
    // CID-keyed, so a CID-keyed font always carries its own table.
    if charset_offset <= 2 {
        return None;
    }
    let cids = parse_charset(cff_data, charset_offset as usize, num_glyphs)?;

    let mut map = HashMap::with_capacity(cids.len());
    for (gid, &cid) in cids.iter().enumerate() {
        // First writer wins: a well-formed charset lists each CID once, and
        // keeping the lowest GID on a malformed one is stable.
        map.entry(cid).or_insert(gid as u16);
    }
    Some(map)
}

/// Whether a Top DICT carries the ROS operator (12 30), which marks the font
/// CID-keyed per Adobe Technical Note #5176.
fn top_dict_has_ros(dict: &[u8]) -> bool {
    let mut pos = 0usize;
    while pos < dict.len() {
        let b0 = dict[pos];
        if b0 <= 21 {
            if b0 == 12 {
                pos += 1;
                if pos >= dict.len() {
                    return false;
                }
                if dict[pos] == 30 {
                    return true;
                }
            }
            pos += 1;
        } else if b0 == 30 {
            match parse_dict_real(dict, pos) {
                Some((_, used)) => pos += used,
                None => return false,
            }
        } else {
            match parse_dict_operand(dict, pos) {
                Some((_, used)) => pos += used,
                None => return false,
            }
        }
    }
    false
}

/// The codes a CFF program lists in a custom encoding of its own while
/// its Top DICT has no charset operator, so that its glyph names are only the
/// ISOAdobe default of an absent entry. `None` for any other program.
pub fn custom_codes_without_charset(font_data: &[u8]) -> Option<Vec<u8>> {
    // The reader keeps a bare program wrapped as OpenType for ttf-parser.
    let font_data = if font_data.first() == Some(&1) {
        font_data
    } else {
        extract_cff_from_opentype(font_data)?
    };
    if font_data.len() < 4 || font_data[0] != 1 {
        return None;
    }
    let (_, after_name) = parse_index(font_data, font_data[2] as usize)?;
    let (top_dicts, _) = parse_index(font_data, after_name)?;
    let top = top_dicts.first()?;
    if has_operator(top, 15) {
        return None;
    }
    let (encoding_offset, _) = parse_top_dict(top);
    if encoding_offset <= 1 {
        return None;
    }
    let mut codes: Vec<u8> = parse_encoding_table(font_data, encoding_offset as usize)?
        .into_keys()
        .collect();
    codes.sort_unstable();
    Some(codes)
}

/// The CFF program itself, bare or in an OpenType wrapper.
pub(crate) fn cff_table(font_data: &[u8]) -> Option<&[u8]> {
    let cff = extract_cff_from_opentype(font_data).unwrap_or(font_data);
    (cff.len() >= 4 && cff[0] == 1).then_some(cff)
}

/// The operators of a DICT, each with the numbers before it. An operator of
/// two bytes, 12 and another one, is 0x0c00 and more.
pub(super) fn dict_entries(dict: &[u8]) -> Option<Vec<(u16, Vec<i32>)>> {
    let (mut pos, mut numbers, mut entries) = (0, Vec::new(), Vec::new());
    while let Some(&byte) = dict.get(pos) {
        if byte > 21 {
            let (value, used) = parse_dict_operand(dict, pos)?;
            numbers.push(value);
            pos += used;
            continue;
        }
        let mut operator = u16::from(byte);
        pos += 1;
        if byte == 12 {
            operator = 0x0c00 | u16::from(*dict.get(pos)?);
            pos += 1;
        }
        entries.push((operator, std::mem::take(&mut numbers)));
    }
    Some(entries)
}

/// What the Top DICT gives as /Weight (operator 4), such as "Bold".
pub(crate) fn parse_cff_weight(font_data: &[u8]) -> Option<String> {
    let cff = cff_table(font_data)?;
    let (_, after_name) = parse_index(cff, cff[2] as usize)?;
    let (top_dicts, after_top) = parse_index(cff, after_name)?;
    let entries = dict_entries(top_dicts.first()?)?;
    let (_, numbers) = entries.iter().find(|(operator, _)| *operator == 4)?;
    let (strings, _) = parse_index(cff, after_top)?;
    resolve_glyph_name(u16::try_from(*numbers.last()?).ok()?, &strings)
}

/// The glyphs of a CFF program, each with the bytes that draw it (operator 17).
/// None if they can call subroutines: global ones, or those of a Private DICT
/// (operator 18 gives its size and place, and 19 in it the subroutines). The
/// fonts of a CID-keyed program (operator 12 36) have a Private DICT each.
pub(crate) fn glyphs_without_subroutines(cff: &[u8]) -> Option<Vec<&[u8]>> {
    let index = |at: i32| parse_index(cff, usize::try_from(at).ok()?);
    let (_, after_name) = parse_index(cff, cff[2] as usize)?;
    let (top_dicts, after_top) = parse_index(cff, after_name)?;
    let (_, after_strings) = parse_index(cff, after_top)?;
    if read_index_count(cff, after_strings)? > 0 {
        return None;
    }
    // Private DICTs do not overlap, so together they are no longer than the
    // program. A few bytes can say that 65,000 fonts all have the same large one.
    let mut left = cff.len();
    let (mut dicts, mut glyphs, mut at) = (top_dicts, None, 0);
    while let Some(&dict) = dicts.get(at) {
        for (operator, numbers) in dict_entries(dict)? {
            match (operator, numbers.as_slice()) {
                (17, &[start]) if at == 0 && glyphs.is_none() => glyphs = Some(index(start)?.0),
                (0x0c24, &[fonts]) if dicts.len() == 1 => dicts.extend(index(fonts)?.0),
                (18, &[size, start]) => {
                    let size = usize::try_from(size).ok()?;
                    let start = usize::try_from(start).ok()?;
                    left = left.checked_sub(size)?;
                    let private = dict_entries(cff.get(start..start.checked_add(size)?)?)?;
                    if private.iter().any(|(operator, _)| *operator == 19) {
                        return None;
                    }
                }
                (17 | 18 | 0x0c24, _) => return None,
                _ => {}
            }
        }
        at += 1;
    }
    glyphs
}

/// The entries of a DICT by their operators.
type Entries = Vec<(u16, Vec<i32>)>;

/// The numbers before an operator of a DICT.
fn numbers(entries: &Entries, wanted: u16) -> Option<&[i32]> {
    let entry = entries.iter().find(|(operator, _)| *operator == wanted)?;
    Some(&entry.1)
}

/// The first of these numbers as a place.
fn place(entries: &Entries, wanted: u16) -> Option<usize> {
    usize::try_from(*numbers(entries, wanted)?.first()?).ok()
}

/// Which part of a font each glyph belongs to (Technical Note 5176, chapter 19).
enum Select<'a> {
    /// The part of each glyph.
    Each(&'a [u8]),
    /// The first glyph of each range, and its part.
    Ranges(&'a [[u8; 3]]),
}

/// What is known of a CFF program that was opened: nothing if its lists do not end within it, and else
/// for each part of the font whether its subroutines do.
pub(crate) type Sound = OnceLock<Option<Vec<bool>>>;

/// The charstrings of a CFF program, and the subroutines that they call. What is asked for is looked up
/// in the program, so that it can be opened again for each glyph.
pub(crate) struct CffOutlines<'a> {
    cff: &'a [u8],
    pub glyphs: Index<'a>,
    pub global: Index<'a>,
    top: Entries,
    /// The parts of a font that has some.
    parts: Option<(Index<'a>, Select<'a>)>,
    sound: &'a [bool],
}

impl<'a> CffOutlines<'a> {
    /// The outlines of a bare CFF program or of the one in an OpenType font. All of its lists are read
    /// when it is opened for the first time.
    pub fn new(font_data: &'a [u8], sound: &'a Sound) -> Option<Self> {
        let mut outlines = Self::open(cff_table(font_data)?)?;
        outlines.sound = sound.get_or_init(|| outlines.sound()).as_deref()?;
        Some(outlines)
    }

    fn open(cff: &'a [u8]) -> Option<Self> {
        let names = Index::new(cff, usize::from(*cff.get(2)?))?;
        let top_dicts = Index::new(cff, names.end()?)?;
        let strings = Index::new(cff, top_dicts.end()?)?;
        let global = Index::new(cff, strings.end()?)?;
        let top = dict_entries(top_dicts.get(0)?)?;
        let glyphs = Index::new(cff, place(&top, 17)?)?;
        let parts = match place(&top, 0x0c24) {
            None if numbers(&top, 0x0c24).is_some_and(|numbers| !numbers.is_empty()) => {
                return None;
            }
            None => None,
            Some(fonts) => {
                let (format, select) = cff.get(place(&top, 0x0c25)?..)?.split_first()?;
                let select = match format {
                    0 => Select::Each(select.get(..glyphs.count)?),
                    3 => {
                        let (count, ranges) = select.split_first_chunk()?;
                        let ranges = ranges.as_chunks::<3>().0;
                        Select::Ranges(ranges.get(..usize::from(u16::from_be_bytes(*count)))?)
                    }
                    _ => return None,
                };
                Some((Index::new(cff, fonts)?, select))
            }
        };
        Some(Self {
            cff,
            glyphs,
            global,
            top,
            parts,
            sound: &[],
        })
    }

    /// Whether each list of the program can be read to its end, and for each part whether that of its
    /// subroutines can.
    fn sound(&self) -> Option<Vec<bool>> {
        let whole = |offset: usize| Some(parse_index(self.cff, offset)?.1);
        let names = usize::from(*self.cff.get(2)?);
        // The names, the Top DICTs, the strings and the global subroutines follow each other.
        (0..4).try_fold(names, |offset, _| whole(offset))?;
        whole(place(&self.top, 17)?)?;
        let calls = |entries: &Entries| self.subroutines(entries).and_then(whole).is_some();
        let Some((fonts, _)) = &self.parts else {
            return Some(vec![calls(&self.top)]);
        };
        whole(place(&self.top, 0x0c24)?)?;
        let parts = 0..fonts.count;
        let sound = parts.map(|part| Some(calls(&dict_entries(fonts.get(part)?)?)));
        sound.collect()
    }

    /// Where the subroutines of a part begin. Its Private DICT tells it, counted from itself.
    fn subroutines(&self, entries: &Entries) -> Option<usize> {
        let &[size, start] = numbers(entries, 18)? else {
            return None;
        };
        let (size, start) = (usize::try_from(size).ok()?, usize::try_from(start).ok()?);
        let private = dict_entries(self.cff.get(start..start.checked_add(size)?)?)?;
        start.checked_add(place(&private, 19)?)
    }

    /// The subroutines of the part that a glyph belongs to, if it has some.
    pub fn local(&self, glyph: u16) -> Option<Index<'a>> {
        let part = match &self.parts {
            None => None,
            Some((_, Select::Each(parts))) => parts.get(usize::from(glyph)).or(parts.last()),
            Some((_, Select::Ranges(ranges))) => {
                let first = |[a, b, _]: &[u8; 3]| u16::from_be_bytes([*a, *b]);
                let after = ranges.partition_point(|range| first(range) <= glyph);
                after.checked_sub(1).map(|at| &ranges[at][2])
            }
        };
        let part = usize::from(part.copied().unwrap_or(0));
        self.sound.get(part).filter(|sound| **sound)?;
        let start = match &self.parts {
            None => self.subroutines(&self.top),
            Some((fonts, _)) => self.subroutines(&dict_entries(fonts.get(part)?)?),
        };
        Index::new(self.cff, start?)
    }
}

/// Whether a DICT holds the one-byte operator `op` (operands skipped).
fn has_operator(dict_data: &[u8], op: u8) -> bool {
    let mut pos = 0;
    while pos < dict_data.len() {
        let b0 = dict_data[pos];
        if b0 <= 21 {
            if b0 == 12 {
                pos += 2;
                continue;
            }
            if b0 == op {
                return true;
            }
            pos += 1;
        } else if let Some((_, consumed)) = parse_dict_operand(dict_data, pos) {
            pos += consumed.max(1);
        } else {
            pos += 1;
        }
    }
    false
}

/// Parse a CFF Top DICT to extract encoding and charset offsets.
fn parse_top_dict(dict_data: &[u8]) -> (i32, i32) {
    let mut encoding_offset: i32 = 0; // Default: StandardEncoding
    let mut charset_offset: i32 = 0; // Default: ISOAdobe charset

    let mut pos = 0;
    let mut operand_stack: Vec<i32> = Vec::new();

    while pos < dict_data.len() {
        let b0 = dict_data[pos];
        if b0 <= 21 {
            // Operator
            let op = if b0 == 12 {
                pos += 1;
                if pos >= dict_data.len() {
                    break;
                }
                (12u16 << 8) | dict_data[pos] as u16
            } else {
                b0 as u16
            };

            match op {
                16 => {
                    // Encoding (operator 16)
                    if let Some(&val) = operand_stack.last() {
                        encoding_offset = val;
                    }
                }
                15 => {
                    // charset (operator 15)
                    if let Some(&val) = operand_stack.last() {
                        charset_offset = val;
                    }
                }
                _ => {}
            }

            operand_stack.clear();
            pos += 1;
        } else if let Some((val, consumed)) = parse_dict_operand(dict_data, pos) {
            operand_stack.push(val);
            pos += consumed;
        } else {
            pos += 1;
        }
    }

    (encoding_offset, charset_offset)
}

/// Parse the CFF Top DICT and surface (CharStrings, Encoding, charset)
/// offsets. CharStrings (op 17) points at the CharStrings INDEX whose count
/// field is the real `nGlyphs` for the font — needed to parse the full
/// Charset for subsets enumerating >256 glyphs.
///
/// Returns `(charstrings_offset, encoding_offset, charset_offset)`.
fn parse_top_dict_with_charstrings(dict_data: &[u8]) -> (i32, i32, i32) {
    let mut charstrings_offset: i32 = 0;
    let mut encoding_offset: i32 = 0;
    let mut charset_offset: i32 = 0;

    let mut pos = 0;
    let mut operand_stack: Vec<i32> = Vec::new();

    while pos < dict_data.len() {
        let b0 = dict_data[pos];
        if b0 <= 21 {
            let op = if b0 == 12 {
                pos += 1;
                if pos >= dict_data.len() {
                    break;
                }
                (12u16 << 8) | dict_data[pos] as u16
            } else {
                b0 as u16
            };

            match op {
                15 => {
                    if let Some(&val) = operand_stack.last() {
                        charset_offset = val;
                    }
                }
                16 => {
                    if let Some(&val) = operand_stack.last() {
                        encoding_offset = val;
                    }
                }
                17 => {
                    if let Some(&val) = operand_stack.last() {
                        charstrings_offset = val;
                    }
                }
                _ => {}
            }

            operand_stack.clear();
            pos += 1;
        } else if let Some((val, consumed)) = parse_dict_operand(dict_data, pos) {
            operand_stack.push(val);
            pos += consumed;
        } else {
            pos += 1;
        }
    }

    (charstrings_offset, encoding_offset, charset_offset)
}

/// Read the 2-byte big-endian `count` field at the start of a CFF INDEX
/// header (CFF spec §5). For the CharStrings INDEX, this count is `nGlyphs`.
///
/// Returns `None` if the header is truncated.
fn read_index_count(data: &[u8], offset: usize) -> Option<u32> {
    if offset + 2 > data.len() {
        return None;
    }
    Some(u16::from_be_bytes([data[offset], data[offset + 1]]) as u32)
}

/// Parse the CFF charset table.
/// Returns GID → SID mapping (GID 0 is always .notdef).
fn parse_charset(data: &[u8], offset: usize, num_glyphs: usize) -> Option<Vec<u16>> {
    if offset >= data.len() {
        return None;
    }

    let mut sids = Vec::with_capacity(num_glyphs);
    sids.push(0); // GID 0 = .notdef (SID 0)

    let format = data[offset];
    let mut pos = offset + 1;

    match format {
        0 => {
            // Format 0: array of SIDs
            for _ in 1..num_glyphs {
                if pos + 1 >= data.len() {
                    break;
                }
                let sid = u16::from_be_bytes([data[pos], data[pos + 1]]);
                sids.push(sid);
                pos += 2;
            }
        }
        1 => {
            // Format 1: ranges with 1-byte count
            while sids.len() < num_glyphs && pos + 2 < data.len() {
                let first_sid = u16::from_be_bytes([data[pos], data[pos + 1]]);
                let n_left = data[pos + 2] as u16;
                pos += 3;
                for i in 0..=n_left {
                    if sids.len() >= num_glyphs {
                        break;
                    }
                    sids.push(first_sid + i);
                }
            }
        }
        2 => {
            // Format 2: ranges with 2-byte count
            while sids.len() < num_glyphs && pos + 3 < data.len() {
                let first_sid = u16::from_be_bytes([data[pos], data[pos + 1]]);
                let n_left = u16::from_be_bytes([data[pos + 2], data[pos + 3]]);
                pos += 4;
                for i in 0..=n_left {
                    if sids.len() >= num_glyphs {
                        break;
                    }
                    sids.push(first_sid + i);
                }
            }
        }
        _ => return None,
    }

    Some(sids)
}

/// Adobe CFF Tech Note #5176 Appendix B, Table B-1: StandardEncoding (byte → SID, 0 = unmapped).
#[rustfmt::skip]
const CFF_STANDARD_ENCODING: [u16; 256] = [
      0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,
      0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,
      1,   2,   3,   4,   5,   6,   7,   8,   9,  10,  11,  12,  13,  14,  15,  16,
     17,  18,  19,  20,  21,  22,  23,  24,  25,  26,  27,  28,  29,  30,  31,  32,
     33,  34,  35,  36,  37,  38,  39,  40,  41,  42,  43,  44,  45,  46,  47,  48,
     49,  50,  51,  52,  53,  54,  55,  56,  57,  58,  59,  60,  61,  62,  63,  64,
     65,  66,  67,  68,  69,  70,  71,  72,  73,  74,  75,  76,  77,  78,  79,  80,
     81,  82,  83,  84,  85,  86,  87,  88,  89,  90,  91,  92,  93,  94,  95,   0,
      0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,
      0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,
      0,  96,  97,  98,  99, 100, 101, 102, 103, 104, 105, 106, 107, 108, 109, 110,
      0, 111, 112, 113, 114,   0, 115, 116, 117, 118, 119, 120, 121, 122,   0, 123,
      0, 124, 125, 126, 127, 128, 129, 130, 131,   0, 132, 133,   0, 134, 135, 136,
    137,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,
      0, 138,   0, 139,   0,   0,   0,   0, 140, 141, 142, 143,   0,   0,   0,   0,
      0, 144,   0,   0,   0, 145,   0,   0, 146, 147, 148, 149,   0,   0,   0,   0,
];

/// Adobe CFF Tech Note #5176 Appendix B, Table B-2: ExpertEncoding (byte → SID, 0 = unmapped).
#[rustfmt::skip]
const CFF_EXPERT_ENCODING: [u16; 256] = [
      0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,
      0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,
      1, 229, 230,   0, 231, 232, 233, 234, 235, 236, 237, 238,  13,  14,  15,  99,
    239, 240, 241, 242, 243, 244, 245, 246, 247, 248,  27,  28, 249, 250, 251, 252,
      0, 253, 254, 255, 256, 257,   0,   0,   0, 258,   0,   0, 259, 260, 261, 262,
      0,   0, 263, 264, 265,   0, 266, 109, 110, 267, 268, 269,   0, 270, 271, 272,
    273, 274, 275, 276, 277, 278, 279, 280, 281, 282, 283, 284, 285, 286, 287, 288,
    289, 290, 291, 292, 293, 294, 295, 296, 297, 298, 299, 300, 301, 302, 303,   0,
      0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,
      0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,
      0, 304, 305, 306,   0,   0, 307, 308, 309, 310, 311,   0, 312,   0,   0, 313,
      0,   0, 314, 315,   0,   0, 316, 317, 318,   0,   0,   0, 158, 155, 163, 319,
    320, 321, 322, 323, 324, 325,   0,   0, 326, 150, 164, 169, 327, 328, 329, 330,
    331, 332, 333, 334, 335, 336, 337, 338, 339, 340, 341, 342, 343, 344, 345, 346,
    347, 348, 349, 350, 351, 352, 353, 354, 355, 356, 357, 358, 359, 360, 361, 362,
    363, 364, 365, 366, 367, 368, 369, 370, 371, 372, 373, 374, 375, 376, 377, 378,
];

/// Adobe CFF Tech Note #5176 Appendix C: Predefined Expert charset (GID → SID).
#[rustfmt::skip]
const CFF_EXPERT_CHARSET: [u16; 166] = [
      0,   1, 229, 230, 231, 232, 233, 234, 235, 236, 237, 238,  13,  14,  15,  99,
    239, 240, 241, 242, 243, 244, 245, 246, 247, 248,  27,  28, 249, 250, 251, 252,
    253, 254, 255, 256, 257, 258, 259, 260, 261, 262, 263, 264, 265, 266, 109, 110,
    267, 268, 269, 270, 271, 272, 273, 274, 275, 276, 277, 278, 279, 280, 281, 282,
    283, 284, 285, 286, 287, 288, 289, 290, 291, 292, 293, 294, 295, 296, 297, 298,
    299, 300, 301, 302, 303, 304, 305, 306, 307, 308, 309, 310, 311, 312, 313, 314,
    315, 316, 317, 318, 158, 155, 163, 319, 320, 321, 322, 323, 324, 325, 326, 150,
    164, 169, 327, 328, 329, 330, 331, 332, 333, 334, 335, 336, 337, 338, 339, 340,
    341, 342, 343, 344, 345, 346, 347, 348, 349, 350, 351, 352, 353, 354, 355, 356,
    357, 358, 359, 360, 361, 362, 363, 364, 365, 366, 367, 368, 369, 370, 371, 372,
    373, 374, 375, 376, 377, 378,
];

/// Adobe CFF Tech Note #5176 Appendix C: Predefined ExpertSubset charset (GID → SID).
#[rustfmt::skip]
const CFF_EXPERT_SUBSET_CHARSET: [u16; 87] = [
      0,   1, 231, 232, 235, 236, 237, 238,  13,  14,  15,  99, 239, 240, 241, 242,
    243, 244, 245, 246, 247, 248,  27,  28, 249, 250, 251, 253, 254, 255, 256, 257,
    258, 259, 260, 261, 262, 263, 264, 265, 266, 109, 110, 267, 268, 269, 270, 272,
    300, 301, 302, 305, 314, 315, 158, 155, 163, 320, 321, 322, 323, 324, 325, 326,
    150, 164, 169, 327, 328, 329, 330, 331, 332, 333, 334, 335, 336, 337, 338, 339,
    340, 341, 342, 343, 344, 345, 346,
];

/// Resolve a CFF charset (predefined 0/1/2 or custom offset) to GID → SID.
fn resolve_charset_sids(
    cff_data: &[u8],
    charset_offset: i32,
    num_glyphs: usize,
) -> Option<Vec<u16>> {
    match charset_offset {
        0 => Some((0..num_glyphs.min(229) as u16).collect()),
        1 => Some(CFF_EXPERT_CHARSET[..num_glyphs.min(CFF_EXPERT_CHARSET.len())].to_vec()),
        2 => Some(
            CFF_EXPERT_SUBSET_CHARSET[..num_glyphs.min(CFF_EXPERT_SUBSET_CHARSET.len())].to_vec(),
        ),
        offset if offset > 2 => parse_charset(cff_data, offset as usize, num_glyphs),
        _ => None,
    }
}

/// Parse the CFF encoding table, separating Format 0/1 (code → GID) entries
/// from optional supplement (code → SID) entries per CFF spec §12.
fn parse_encoding_with_supplements(
    data: &[u8],
    offset: usize,
) -> Option<(HashMap<u8, u16>, Vec<(u8, u16)>)> {
    if offset >= data.len() {
        return None;
    }

    let mut code_to_gid = HashMap::new();
    let format = data[offset] & 0x7F; // Bit 7 is supplement flag
    let has_supplement = (data[offset] & 0x80) != 0;
    let mut pos = offset + 1;

    match format {
        0 => {
            // Format 0: array of codes
            if pos >= data.len() {
                return None;
            }
            let n_codes = data[pos] as usize;
            pos += 1;
            for gid in 1..=n_codes {
                if pos >= data.len() {
                    break;
                }
                let code = data[pos];
                code_to_gid.entry(code).or_insert(gid as u16);
                pos += 1;
            }
        }
        1 => {
            // Format 1: ranges
            if pos >= data.len() {
                return None;
            }
            let n_ranges = data[pos] as usize;
            pos += 1;
            let mut gid: u16 = 1;
            for _ in 0..n_ranges {
                if pos + 1 >= data.len() {
                    break;
                }
                let first = data[pos];
                let n_left = data[pos + 1] as u16;
                pos += 2;
                for i in 0..=n_left {
                    let code = first.wrapping_add(i as u8);
                    code_to_gid.entry(code).or_insert(gid);
                    gid = gid.saturating_add(1);
                }
            }
        }
        _ => return None,
    }

    let mut supplements = Vec::new();
    if has_supplement && pos < data.len() {
        let n_sups = data[pos] as usize;
        pos += 1;
        for _ in 0..n_sups {
            if pos + 2 >= data.len() {
                break;
            }
            let code = data[pos];
            let sid = u16::from_be_bytes([data[pos + 1], data[pos + 2]]);
            pos += 3;
            supplements.push((code, sid));
        }
    }

    Some((code_to_gid, supplements))
}

/// Parse the CFF encoding table (legacy code list helper for `custom_codes_without_charset`).
fn parse_encoding_table(data: &[u8], offset: usize) -> Option<HashMap<u8, u16>> {
    let (mut code_to_gid, supplements) = parse_encoding_with_supplements(data, offset)?;
    for (code, sid) in supplements {
        code_to_gid.insert(code, sid);
    }
    Some(code_to_gid)
}

/// Resolve a glyph name from a SID, using predefined strings and the
/// String INDEX from the CFF font.
fn resolve_glyph_name<'a>(sid: u16, string_index: &'a [&'a [u8]]) -> Option<String> {
    if sid <= 390 {
        sid_to_name(sid).map(|s| s.to_string())
    } else {
        // Custom string from String INDEX
        let idx = (sid - 391) as usize;
        if idx < string_index.len() {
            std::str::from_utf8(string_index[idx])
                .ok()
                .map(|s| s.to_string())
        } else {
            None
        }
    }
}

/// Extract the CFF table from an OpenType (sfnt) wrapper.
/// Returns the CFF data slice if found, or None if the data isn't an sfnt container.
///
/// Modified by DocTwill: also None for a TrueType program with outlines of its own,
/// which are the ones that viewers draw.
fn extract_cff_from_opentype(data: &[u8]) -> Option<&[u8]> {
    if data.len() < 12 {
        return None;
    }
    let magic = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
    // Check for OpenType "OTTO" or TrueType 0x00010000
    if magic != 0x4F54544F && magic != 0x00010000 {
        return None;
    }
    let num_tables = u16::from_be_bytes([data[4], data[5]]) as usize;
    let mut found = None;
    // Table directory starts at offset 12
    let mut pos = 12;
    for _ in 0..num_tables {
        if pos + 16 > data.len() {
            return found;
        }
        let tag = u32::from_be_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]);
        let offset =
            u32::from_be_bytes([data[pos + 8], data[pos + 9], data[pos + 10], data[pos + 11]])
                as usize;
        let length = u32::from_be_bytes([
            data[pos + 12],
            data[pos + 13],
            data[pos + 14],
            data[pos + 15],
        ]) as usize;
        if tag == u32::from_be_bytes(*b"glyf") && magic == 0x00010000 {
            return None;
        }
        // CFF tag = 0x43464620 ("CFF ")
        if tag == 0x43464620 && offset + length <= data.len() {
            found = found.or(Some(&data[offset..offset + length]));
        }
        pos += 16;
    }
    found
}

/// Extract the built-in encoding from a CFF font program.
///
/// Returns a HashMap mapping character codes (u8) to Unicode characters.
/// This implements the CFF encoding → charset → glyph name → Unicode pipeline
/// per Adobe CFF Tech Note #5176 §12–§13, including predefined charsets
/// (`ISOAdobe`, `Expert`, `ExpertSubset`) and predefined encodings
/// (`StandardEncoding`, `ExpertEncoding`), which `ttf-parser`'s `sid_to_gid`
/// leaves unimplemented.
/// Also handles OpenType-wrapped CFF data (FontFile3 with sfnt container).
pub fn parse_cff_encoding(
    font_data: &[u8],
    strings: &mut HashMap<u8, String>,
) -> Option<HashMap<u8, char>> {
    with_signs(font_data, strings, None)
}

pub(super) fn with_signs(
    font_data: &[u8],
    strings: &mut HashMap<u8, String>,
    signs: Option<&str>,
) -> Option<HashMap<u8, char>> {
    let bytes = if font_data.first() == Some(&1) {
        font_data
    } else {
        extract_cff_from_opentype(font_data)?
    };
    let table = ttf_parser::cff::Table::parse(bytes)?;
    if bytes.len() < 4 || bytes[0] != 1 {
        return None;
    }
    let hdr_size = bytes[2] as usize;
    let (_, after_name) = parse_index(bytes, hdr_size)?;
    let (top_dicts, after_top_dict) = parse_index(bytes, after_name)?;
    let top_dict = top_dicts.first()?;
    let (string_index, _) = parse_index(bytes, after_top_dict)?;

    // CID-keyed CFF fonts have no byte-level encoding.
    if top_dict_has_ros(top_dict) {
        return Some(HashMap::new());
    }

    let (charstrings_offset, encoding_offset, charset_offset) =
        parse_top_dict_with_charstrings(top_dict);
    let num_glyphs = if charstrings_offset > 0 {
        read_index_count(bytes, charstrings_offset as usize)
            .map(|n| n as usize)
            .unwrap_or_else(|| table.number_of_glyphs() as usize)
    } else {
        table.number_of_glyphs() as usize
    };

    let charset_sids = resolve_charset_sids(bytes, charset_offset, num_glyphs)?;
    let mut sid_to_gid: HashMap<u16, u16> = HashMap::with_capacity(charset_sids.len());
    for (gid, &sid) in charset_sids.iter().enumerate().skip(1) {
        sid_to_gid.entry(sid).or_insert(gid as u16);
    }

    let mut encoding = HashMap::new();
    match encoding_offset {
        0 | 1 => {
            let table_sids = if encoding_offset == 0 {
                &CFF_STANDARD_ENCODING
            } else {
                &CFF_EXPERT_ENCODING
            };
            for (byte_idx, &sid) in table_sids.iter().enumerate() {
                if sid != 0 && sid_to_gid.contains_key(&sid) {
                    if let Some(name) = resolve_glyph_name(sid, &string_index) {
                        super::font_dict::program_name(
                            &mut encoding,
                            strings,
                            byte_idx as u8,
                            &name,
                            signs,
                        );
                    }
                }
            }
        }
        offset if offset >= 2 => {
            let (code_to_gid, supplements) =
                parse_encoding_with_supplements(bytes, offset as usize)?;
            for (code, gid) in code_to_gid {
                if gid == 0 {
                    continue;
                }
                if let Some(&sid) = charset_sids.get(gid as usize) {
                    if let Some(name) = resolve_glyph_name(sid, &string_index) {
                        super::font_dict::program_name(&mut encoding, strings, code, &name, signs);
                    }
                }
            }
            for (code, sid) in supplements {
                if sid != 0 && sid_to_gid.contains_key(&sid) {
                    if let Some(name) = resolve_glyph_name(sid, &string_index) {
                        super::font_dict::program_name(&mut encoding, strings, code, &name, signs);
                    }
                }
            }
        }
        _ => return None,
    }
    // A parsed charset without a single recognizable name is still
    // the program's encoding. It has no implicit StandardEncoding slots.
    Some(encoding)
}

/// Parse a CFF font program and return a byte_code → glyph_id mapping.
/// This allows rendering CFF subset fonts by mapping PDF character codes
/// directly to glyph indices without needing a Unicode cmap.
pub fn parse_cff_gid_mapping(font_data: &[u8]) -> Option<HashMap<u8, u16>> {
    if font_data.len() < 4 {
        return None;
    }

    let cff_data = if font_data[0] != 1 {
        extract_cff_from_opentype(font_data)?
    } else {
        font_data
    };

    if cff_data.len() < 4 || cff_data[0] != 1 {
        return None;
    }
    let hdr_size = cff_data[2] as usize;

    let (_, after_name) = parse_index(cff_data, hdr_size)?;
    let (top_dicts, after_top_dict) = parse_index(cff_data, after_name)?;
    if top_dicts.is_empty() {
        return None;
    }

    let (_string_index, _after_string) = parse_index(cff_data, after_top_dict)?;
    let (charstrings_offset, encoding_offset, charset_offset) =
        parse_top_dict_with_charstrings(top_dicts[0]);
    let num_glyphs = if charstrings_offset > 0 {
        read_index_count(cff_data, charstrings_offset as usize)
            .map(|n| n as usize)
            .unwrap_or(256)
    } else {
        256
    };
    let charset_sids = resolve_charset_sids(cff_data, charset_offset, num_glyphs);
    let sid_to_gid: HashMap<u16, u16> = charset_sids
        .as_ref()
        .map(|sids| {
            let mut map = HashMap::with_capacity(sids.len());
            for (gid, &sid) in sids.iter().enumerate().skip(1) {
                map.entry(sid).or_insert(gid as u16);
            }
            map
        })
        .unwrap_or_default();

    if encoding_offset == 0 || encoding_offset == 1 {
        let table_sids = if encoding_offset == 0 {
            &CFF_STANDARD_ENCODING
        } else {
            &CFF_EXPERT_ENCODING
        };
        let mut map = HashMap::new();
        for (byte_code, &sid) in table_sids.iter().enumerate() {
            if sid != 0 {
                if let Some(&gid) = sid_to_gid.get(&sid) {
                    map.insert(byte_code as u8, gid);
                }
            }
        }
        if !map.is_empty() {
            log::debug!(
                "CFF predefined encoding→charset GID mapping: {} entries",
                map.len()
            );
            return Some(map);
        }
        return None;
    }

    if encoding_offset < 2 {
        return None;
    }

    // Custom encoding: parse byte_code → GID mapping directly, resolving any
    // supplement (code → SID) entries through the charset.
    let (mut code_to_gid, supplements) =
        parse_encoding_with_supplements(cff_data, encoding_offset as usize)?;
    for (code, sid) in supplements {
        if let Some(&gid) = sid_to_gid.get(&sid) {
            code_to_gid.insert(code, gid);
        }
    }
    Some(code_to_gid)
}

/// Build the byte → GID map for a simple CFF font using the PDF font
/// dictionary's `/Encoding` as the byte → glyph-name source and the CFF
/// Charset as the glyph-name → GID resolver, per ISO 32000-1 §9.6.6.
///
/// This is the correct resolution model for simple Type 1 / TrueType / CFF
/// fonts. The CFF font program's *own* Encoding table is only authoritative
/// when there is no PDF-level encoding to consult (an Identity case).
///
/// In practice the bug this fixes is prepress-tool-authored subset CFFs
/// whose internal Encoding lists only `0x20 → space` and `0x41 → A` while
/// the Charset enumerates the full subset (e.g. `A B C D E F G I K M N O R
/// S U V X g`). The previous resolution consulted the CFF Encoding directly
/// and silently dropped every non-A content byte to `.notdef`, producing
/// bare-A glyphs on every separation plate.
///
/// Returns `None` when the result is empty so callers can fall through to
/// the legacy [`parse_cff_gid_mapping`] for fonts where the PDF-level
/// encoding genuinely cannot resolve any byte (e.g. `Encoding::Identity`
/// on a CIDFont — though those normally short-circuit before reaching
/// this path).
pub fn parse_cff_gid_mapping_with_pdf_encoding(
    font_data: &[u8],
    pdf_encoding: &crate::fonts::font_dict::Encoding,
    differences: &HashMap<u8, String>,
) -> Option<HashMap<u8, u16>> {
    use crate::fonts::font_dict::Encoding;

    if matches!(pdf_encoding, Encoding::Identity) {
        // Caller has no byte→name mapping to supply — fall through to the
        // CFF Encoding-driven legacy path.
        return parse_cff_gid_mapping(font_data);
    }

    if font_data.len() < 4 {
        return None;
    }
    let cff_data = if font_data[0] != 1 {
        extract_cff_from_opentype(font_data)?
    } else {
        font_data
    };
    if cff_data.len() < 4 || cff_data[0] != 1 {
        return None;
    }
    let hdr_size = cff_data[2] as usize;

    let (_, after_name) = parse_index(cff_data, hdr_size)?;
    let (top_dicts, after_top_dict) = parse_index(cff_data, after_name)?;
    if top_dicts.is_empty() {
        return None;
    }
    let (string_index, _after_string) = parse_index(cff_data, after_top_dict)?;
    let (charstrings_offset, _encoding_offset, charset_offset) =
        parse_top_dict_with_charstrings(top_dicts[0]);

    // §9.6.6 path: build name→GID from the Charset (which always enumerates
    // every subset glyph), then key bytes through the PDF /Encoding +
    // /Differences.
    //
    // nGlyphs comes from the CharStrings INDEX header (CFF spec §9). Simple
    // fonts only address ≤256 codes via /Encoding, but a subset's GID space
    // can exceed 256 — a /Differences entry pointing at a glyph whose CFF
    // Charset GID is >256 must still resolve. Falls back to 256 if the
    // CharStrings offset is missing or the INDEX header is truncated.
    let num_glyphs = if charstrings_offset > 0 {
        read_index_count(cff_data, charstrings_offset as usize)
            .map(|n| n as usize)
            .unwrap_or(256)
    } else {
        256
    };

    let charset_sids = resolve_charset_sids(cff_data, charset_offset, num_glyphs)?;

    let resolved =
        resolve_bytes_via_pdf_encoding(&charset_sids, &string_index, pdf_encoding, differences);

    if resolved.is_empty() {
        // PDF /Encoding yielded zero hits against the Charset. Fall back to
        // the CFF Encoding-driven path so we never make a working font worse.
        parse_cff_gid_mapping(font_data)
    } else {
        Some(resolved)
    }
}

/// Pure-input helper: given a parsed CFF Charset + String INDEX, build the
/// byte → GID map driven by the PDF font dictionary's `/Encoding` and
/// `/Differences`. Split out of [`parse_cff_gid_mapping_with_pdf_encoding`]
/// so the name-resolution logic can be tested without constructing a
/// custom CFF binary.
fn resolve_bytes_via_pdf_encoding(
    charset_sids: &[u16],
    string_index: &[&[u8]],
    pdf_encoding: &crate::fonts::font_dict::Encoding,
    differences: &HashMap<u8, String>,
) -> HashMap<u8, u16> {
    use crate::fonts::font_dict::{Encoding, FontInfo};

    // Glyph name → GID (lowest GID wins on duplicate names — first occurrence
    // in the Charset reflects the subsetter's primary mapping).
    let mut name_to_gid: HashMap<String, u16> = HashMap::new();
    for (gid, &sid) in charset_sids.iter().enumerate() {
        if gid == 0 {
            continue; // .notdef is implicit and not addressable by name
        }
        if let Some(name) = resolve_glyph_name(sid, string_index) {
            name_to_gid.entry(name).or_insert(gid as u16);
        }
    }

    // Base byte → glyph-name resolver, selected per ISO 32000-1 §9.6.6.1 +
    // Annex D. WinAnsi, MacRoman, and StandardEncoding share ASCII names
    // (0x20-0x7E) but diverge in 0x80-0xFF; the wrong table mis-resolves
    // high bytes for fonts whose /BaseEncoding is non-WinAnsi.
    //
    // `Encoding::Custom(_)` carries the byte→Unicode result of /BaseEncoding
    // + /Differences merge but loses the named base, so we can't tell whether
    // the unmodified bytes came from MacRoman or WinAnsi. The high-byte path
    // for Custom encodings defaults to WinAnsi for backward compatibility;
    // threading /BaseEncoding through `Encoding::Custom` is a separate
    // follow-up.
    let resolve_base_byte = |byte: u8| -> Option<&'static str> {
        match pdf_encoding {
            Encoding::Standard(name) => match name.as_str() {
                "MacRomanEncoding" => mac_roman_byte_to_name(byte),
                "StandardEncoding" => standard_encoding_byte_to_name(byte),
                // WinAnsiEncoding, MacExpertEncoding, PDFDocEncoding, and any
                // unrecognised string fall through to WinAnsi. Mac Expert is
                // a non-text variant; PDF Doc Encoding overlaps WinAnsi.
                _ => FontInfo::gid_to_standard_glyph_name(byte as u16),
            },
            Encoding::Custom(_) => FontInfo::gid_to_standard_glyph_name(byte as u16),
            Encoding::Identity => None, // handled by the outer guard already
        }
    };

    let mut out: HashMap<u8, u16> = HashMap::new();
    for byte_code in 0u16..256 {
        let byte = byte_code as u8;

        // §9.6.6: /Differences entries override the base predefined encoding.
        if let Some(diff_name) = differences.get(&byte) {
            if let Some(&gid) = name_to_gid.get(diff_name) {
                out.insert(byte, gid);
                continue;
            }
        }

        if let Some(name) = resolve_base_byte(byte) {
            if let Some(&gid) = name_to_gid.get(name) {
                out.insert(byte, gid);
            }
        }
    }
    out
}

/// Annex D Table D.2 (MacRomanEncoding) byte → glyph name.
///
/// ASCII range 0x20-0x7E shares glyph names with WinAnsi; 0x80-0xFF is
/// the Mac OS Roman repertoire (which is *not* ISO-8859-1). The Apple-logo
/// glyph at 0xF0 (PUA U+F8FF) has no portable glyph name and returns `None`.
fn mac_roman_byte_to_name(byte: u8) -> Option<&'static str> {
    use crate::fonts::font_dict::FontInfo;
    if (0x20..=0x7E).contains(&byte) {
        return FontInfo::gid_to_standard_glyph_name(byte as u16);
    }
    match byte {
        0x80 => Some("Adieresis"),
        0x81 => Some("Aring"),
        0x82 => Some("Ccedilla"),
        0x83 => Some("Eacute"),
        0x84 => Some("Ntilde"),
        0x85 => Some("Odieresis"),
        0x86 => Some("Udieresis"),
        0x87 => Some("aacute"),
        0x88 => Some("agrave"),
        0x89 => Some("acircumflex"),
        0x8A => Some("adieresis"),
        0x8B => Some("atilde"),
        0x8C => Some("aring"),
        0x8D => Some("ccedilla"),
        0x8E => Some("eacute"),
        0x8F => Some("egrave"),
        0x90 => Some("ecircumflex"),
        0x91 => Some("edieresis"),
        0x92 => Some("iacute"),
        0x93 => Some("igrave"),
        0x94 => Some("icircumflex"),
        0x95 => Some("idieresis"),
        0x96 => Some("ntilde"),
        0x97 => Some("oacute"),
        0x98 => Some("ograve"),
        0x99 => Some("ocircumflex"),
        0x9A => Some("odieresis"),
        0x9B => Some("otilde"),
        0x9C => Some("uacute"),
        0x9D => Some("ugrave"),
        0x9E => Some("ucircumflex"),
        0x9F => Some("udieresis"),
        0xA0 => Some("dagger"),
        0xA1 => Some("degree"),
        0xA2 => Some("cent"),
        0xA3 => Some("sterling"),
        0xA4 => Some("section"),
        0xA5 => Some("bullet"),
        0xA6 => Some("paragraph"),
        0xA7 => Some("germandbls"),
        0xA8 => Some("registered"),
        0xA9 => Some("copyright"),
        0xAA => Some("trademark"),
        0xAB => Some("acute"),
        0xAC => Some("dieresis"),
        0xAD => Some("notequal"),
        0xAE => Some("AE"),
        0xAF => Some("Oslash"),
        0xB0 => Some("infinity"),
        0xB1 => Some("plusminus"),
        0xB2 => Some("lessequal"),
        0xB3 => Some("greaterequal"),
        0xB4 => Some("yen"),
        0xB5 => Some("mu"),
        0xB6 => Some("partialdiff"),
        0xB7 => Some("summation"),
        0xB8 => Some("product"),
        0xB9 => Some("pi"),
        0xBA => Some("integral"),
        0xBB => Some("ordfeminine"),
        0xBC => Some("ordmasculine"),
        0xBD => Some("Omega"),
        0xBE => Some("ae"),
        0xBF => Some("oslash"),
        0xC0 => Some("questiondown"),
        0xC1 => Some("exclamdown"),
        0xC2 => Some("logicalnot"),
        0xC3 => Some("radical"),
        0xC4 => Some("florin"),
        0xC5 => Some("approxequal"),
        0xC6 => Some("Delta"),
        0xC7 => Some("guillemotleft"),
        0xC8 => Some("guillemotright"),
        0xC9 => Some("ellipsis"),
        0xCA => Some("space"), // nonbreakingspace; the canonical glyph name is "space"
        0xCB => Some("Agrave"),
        0xCC => Some("Atilde"),
        0xCD => Some("Otilde"),
        0xCE => Some("OE"),
        0xCF => Some("oe"),
        0xD0 => Some("endash"),
        0xD1 => Some("emdash"),
        0xD2 => Some("quotedblleft"),
        0xD3 => Some("quotedblright"),
        0xD4 => Some("quoteleft"),
        0xD5 => Some("quoteright"),
        0xD6 => Some("divide"),
        0xD7 => Some("lozenge"),
        0xD8 => Some("ydieresis"),
        0xD9 => Some("Ydieresis"),
        0xDA => Some("fraction"),
        0xDB => Some("currency"),
        0xDC => Some("guilsinglleft"),
        0xDD => Some("guilsinglright"),
        0xDE => Some("fi"),
        0xDF => Some("fl"),
        0xE0 => Some("daggerdbl"),
        0xE1 => Some("periodcentered"),
        0xE2 => Some("quotesinglbase"),
        0xE3 => Some("quotedblbase"),
        0xE4 => Some("perthousand"),
        0xE5 => Some("Acircumflex"),
        0xE6 => Some("Ecircumflex"),
        0xE7 => Some("Aacute"),
        0xE8 => Some("Edieresis"),
        0xE9 => Some("Egrave"),
        0xEA => Some("Iacute"),
        0xEB => Some("Icircumflex"),
        0xEC => Some("Idieresis"),
        0xED => Some("Igrave"),
        0xEE => Some("Oacute"),
        0xEF => Some("Ocircumflex"),
        0xF0 => None, // Apple-logo PUA glyph; no portable name
        0xF1 => Some("Ograve"),
        0xF2 => Some("Uacute"),
        0xF3 => Some("Ucircumflex"),
        0xF4 => Some("Ugrave"),
        0xF5 => Some("dotlessi"),
        0xF6 => Some("circumflex"),
        0xF7 => Some("tilde"),
        0xF8 => Some("macron"),
        0xF9 => Some("breve"),
        0xFA => Some("dotaccent"),
        0xFB => Some("ring"),
        0xFC => Some("cedilla"),
        0xFD => Some("hungarumlaut"),
        0xFE => Some("ogonek"),
        0xFF => Some("caron"),
        _ => None,
    }
}

/// Annex D Table D.1 (StandardEncoding, PostScript) byte → glyph name.
///
/// ASCII range 0x20-0x7E shares glyph names with WinAnsi except a handful
/// (0x27 quoteright, 0x60 quoteleft, etc.) — those overlap the existing
/// WinAnsi table's choice of `quoteright` for 0x27. The high-byte range
/// has its own PostScript repertoire (fraction at 0xA4, ligature `fi`/`fl`
/// at 0xAE/0xAF, etc.) which differs sharply from WinAnsi.
///
/// Bytes left unassigned by StandardEncoding return `None`.
fn standard_encoding_byte_to_name(byte: u8) -> Option<&'static str> {
    use crate::fonts::font_dict::FontInfo;
    if (0x20..=0x7E).contains(&byte) {
        return FontInfo::gid_to_standard_glyph_name(byte as u16);
    }
    match byte {
        0xA1 => Some("exclamdown"),
        0xA2 => Some("cent"),
        0xA3 => Some("sterling"),
        0xA4 => Some("fraction"),
        0xA5 => Some("yen"),
        0xA6 => Some("florin"),
        0xA7 => Some("section"),
        0xA8 => Some("currency"),
        0xA9 => Some("quotesingle"),
        0xAA => Some("quotedblleft"),
        0xAB => Some("guillemotleft"),
        0xAC => Some("guilsinglleft"),
        0xAD => Some("guilsinglright"),
        0xAE => Some("fi"),
        0xAF => Some("fl"),
        0xB1 => Some("endash"),
        0xB2 => Some("dagger"),
        0xB3 => Some("daggerdbl"),
        0xB4 => Some("periodcentered"),
        0xB6 => Some("paragraph"),
        0xB7 => Some("bullet"),
        0xB8 => Some("quotesinglbase"),
        0xB9 => Some("quotedblbase"),
        0xBA => Some("quotedblright"),
        0xBB => Some("guillemotright"),
        0xBC => Some("ellipsis"),
        0xBD => Some("perthousand"),
        0xBF => Some("questiondown"),
        0xC1 => Some("grave"),
        0xC2 => Some("acute"),
        0xC3 => Some("circumflex"),
        0xC4 => Some("tilde"),
        0xC5 => Some("macron"),
        0xC6 => Some("breve"),
        0xC7 => Some("dotaccent"),
        0xC8 => Some("dieresis"),
        0xCA => Some("ring"),
        0xCB => Some("cedilla"),
        0xCD => Some("hungarumlaut"),
        0xCE => Some("ogonek"),
        0xCF => Some("caron"),
        0xE1 => Some("AE"),
        0xE3 => Some("ordfeminine"),
        0xE8 => Some("Lslash"),
        0xE9 => Some("Oslash"),
        0xEA => Some("OE"),
        0xEB => Some("ordmasculine"),
        0xF1 => Some("ae"),
        0xF5 => Some("dotlessi"),
        0xF8 => Some("lslash"),
        0xF9 => Some("oslash"),
        0xFA => Some("oe"),
        0xFB => Some("germandbls"),
        _ => None,
    }
}

#[cfg(test)]
mod outline_tests {
    use super::*;

    fn index(entries: &[&[u8]]) -> Vec<u8> {
        let count = u16::try_from(entries.len()).unwrap();
        let mut all = count.to_be_bytes().to_vec();
        if count > 0 {
            all.push(4);
        }
        let mut place = 1_u32;
        let ends = entries.iter().map(|entry| {
            place += entry.len() as u32;
            place
        });
        let places: Vec<u32> = [1].into_iter().chain(ends).collect();
        if count > 0 {
            all.extend(places.iter().flat_map(|place| place.to_be_bytes()));
        }
        all.extend(entries.concat());
        all
    }

    fn dict(entries: &[(&[usize], &[u8])]) -> Vec<u8> {
        let number = |n: &usize| [&[29][..], &(*n as u32).to_be_bytes()].concat();
        let entry = |(numbers, operator): &(&[usize], &[u8])| {
            [numbers.iter().flat_map(number).collect(), operator.to_vec()].concat()
        };
        entries.iter().flat_map(entry).collect()
    }

    /// A Private DICT with its subroutines behind it.
    fn private(subroutines: &[&[u8]]) -> (usize, Vec<u8>) {
        let own = dict(&[(&[6], &[19])]);
        (own.len(), [own, index(subroutines)].concat())
    }

    /// A program with these glyphs. The rest comes behind them, and `top` tells where.
    fn program(glyphs: &[&[u8]], rest: &[u8], top: impl Fn(usize) -> Vec<u8>) -> Vec<u8> {
        let start = [&[1, 0, 4, 4][..], &index(&[b"Made"])].concat();
        let lists = [index(&[]), index(&[b"global"])].concat();
        let glyphs = index(glyphs);
        let whole = |at: usize| {
            let own = dict(&[(&[at], &[17])]);
            index(&[&[own, top(at + glyphs.len())].concat()])
        };
        let at = start.len() + whole(0).len() + lists.len();
        [start, whole(at), lists, glyphs.clone(), rest.to_vec()].concat()
    }

    #[test]
    fn the_lists_of_a_program_are_read_once() {
        let glyphs: Vec<[u8; 2]> = (0..2000_u16).map(u16::to_be_bytes).collect();
        let glyphs: Vec<&[u8]> = glyphs.iter().map(<[u8; 2]>::as_slice).collect();
        let (size, rest) = private(&[b"one", b"two"]);
        let program = program(&glyphs, &rest, |at| dict(&[(&[size, at], &[18])]));
        let sound = Sound::new();
        LISTS.set(0);
        for glyph in 0..2000_u16 {
            let outlines = CffOutlines::new(&program, &sound).unwrap();
            assert_eq!(outlines.glyphs.len(), 2000);
            assert_eq!(
                outlines.glyphs.get(glyph.into()),
                Some(&glyph.to_be_bytes()[..])
            );
            assert_eq!(outlines.global.get(0), Some(&b"global"[..]));
            assert_eq!(outlines.local(glyph).unwrap().get(1), Some(&b"two"[..]));
        }
        // The names, the Top DICTs, the strings, two lists of subroutines and the glyphs.
        assert_eq!(LISTS.get(), 6);
    }

    #[test]
    fn a_list_that_leaves_the_program_is_none() {
        let (size, rest) = private(&[b"one", b"two"]);
        let program = program(&[b"a", b"b", b"c"], &rest, |at| {
            dict(&[(&[size, at], &[18])])
        });
        // The last glyph ends behind the file.
        let list = index(&[b"a", b"b", b"c"]);
        let at = program.windows(list.len()).position(|part| part == list);
        let mut torn = program.clone();
        torn[at.unwrap() + 3 + 4 * 3 + 2] = 1;
        assert!(CffOutlines::new(&torn, &Sound::new()).is_none());
        // Without the end of its own subroutines a font has none, but its glyphs.
        let (sound, short) = (Sound::new(), &program[..program.len() - 1]);
        let outlines = CffOutlines::new(short, &sound).unwrap();
        assert!(outlines.local(0).is_none());
        assert_eq!(outlines.glyphs.get(2), Some(&b"c"[..]));
        assert_eq!(outlines.glyphs.get(3), None);
    }

    #[test]
    fn each_glyph_calls_the_subroutines_of_its_part() {
        // Two parts, of which the third glyph and those behind it have the second one.
        for select in [vec![0, 0, 0, 1, 1], vec![3, 0, 2, 0, 0, 0, 0, 2, 1, 0, 4]] {
            let (size, first) = private(&[b"one"]);
            let (_, second) = private(&[b"two"]);
            let fonts = |at: usize| {
                let of = |at: usize| dict(&[(&[size, at], &[18])]);
                index(&[&of(at), &of(at + first.len())])
            };
            let rest = |at: usize| [&first[..], &second, &select, &fonts(at)].concat();
            let top = |at: usize| {
                let select_at = at + first.len() + second.len();
                dict(&[
                    (&[select_at], &[12, 37]),
                    (&[select_at + select.len()], &[12, 36]),
                ])
            };
            let glyphs: [&[u8]; 4] = [b"a", b"b", b"c", b"d"];
            // The place of the rest stands in the rest too.
            let empty = program(&glyphs, &rest(0), top);
            let at = empty.len() - rest(0).len();
            let (program, sound) = (program(&glyphs, &rest(at), top), Sound::new());
            let outlines = CffOutlines::new(&program, &sound).unwrap();
            let own = |glyph| outlines.local(glyph).unwrap().get(0).unwrap();
            assert_eq!(
                [0, 1, 2, 3, 9].map(own),
                [&b"one"[..], b"one", b"two", b"two", b"two"]
            );
        }
    }
}
