//! Container headers only. No decoder, subprocess, extension or MIME guess.
//! Walk length-delimited boxes within their parent and only descend at known
//! levels. Missing or damaged fields stay unknown.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Header {
    pub format: Option<&'static str>,
    pub duration_seconds: Option<f64>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub kind: Option<&'static str>,
    pub standard: bool,
    /// An ambiguous layout cannot safely be used for a paid reading.
    pub ambiguous: bool,
    pub has_audio: bool,
    pub fps: Option<f64>,
    /// A second duration source for rejecting contradictory tracks before sending.
    pub track_seconds: f64,
    pub video_span: Option<Span>,
    pub audio_span: Option<Span>,
    pcm: Option<([u8; 16], usize, usize)>,
}

/// Movie-clock interval on which a track is presented. A leading empty
/// edit can delay a track. Media before and after this interval is private.
#[derive(Clone, Copy, Debug)]
pub(super) struct Span {
    pub start: f64,
    pub end: f64,
    pub all_samples: bool,
}

fn at<const N: usize>(b: &[u8], pos: usize) -> Option<[u8; N]> {
    b.get(pos..)?.get(..N)?.try_into().ok()
}

fn le(b: &[u8], pos: usize) -> Option<u32> {
    Some(u32::from_le_bytes(at(b, pos)?))
}

fn be(b: &[u8], pos: usize) -> Option<u32> {
    Some(u32::from_be_bytes(at(b, pos)?))
}

fn seconds(n: f64) -> Option<f64> {
    (n.is_finite() && n > 0.).then_some(n)
}

impl Header {
    fn video(&mut self, width: u32, height: u32) {
        self.kind = Some("video");
        if width > 0 && height > 0 {
            self.width = Some(width);
            self.height = Some(height);
        }
    }

    fn audio(&mut self) {
        self.has_audio = true;
        self.kind.get_or_insert("audio");
    }

    pub fn inspect(b: &[u8]) -> Self {
        let mut h = Self::default();
        let format = match (b.get(..4), b.get(4..8), b.get(8..12)) {
            (_, Some(b"ftyp" | b"moov" | b"wide" | b"mdat" | b"free"), _) => {
                if h.movie(b).is_none() {
                    h.ambiguous = true;
                }
                return h;
            }
            (Some(b"RIFF"), _, Some(b"WAVE")) => {
                h.audio();
                if h.wave(&b[12..]).is_none() || le(b, 4).map(|n| n as usize) != Some(b.len() - 8) {
                    h.standard = false;
                }
                "wav"
            }
            (Some(b"RIFF"), _, Some(b"AVI ")) => {
                let _ = h.avi(&b[12..]);
                "avi"
            }
            (Some(b"\x1aE\xdf\xa3"), _, _) => {
                let _ = h.matroska(b);
                return h;
            }
            (Some(b"0&\xb2u"), _, _) if b.starts_with(&ASF) => {
                let _ = h.asf(b);
                if h.kind == Some("audio") {
                    "wma"
                } else {
                    "wmv"
                }
            }
            (Some(b"FLV\x01"), _, _) => {
                let _ = h.flash(b);
                "flv"
            }
            (Some(b"\0\0\x01\xba" | b"\0\0\x01\xb3"), _, _) => {
                // MPEG-1/2 sequence header: two twelve-bit dimensions.
                if let Some(i) = memchr::memmem::find(b, b"\0\0\x01\xb3")
                    && let Some(word) = be(b, i + 4)
                {
                    h.video(word >> 20, word >> 8 & 4095);
                }
                "mpeg"
            }
            (Some(b"OggS"), _, _) => {
                let _ = h.ogg(b);
                "ogg"
            }
            (Some(b"fLaC"), _, _) => {
                h.audio();
                // STREAMINFO: 20 bits sample rate, 8 bits layout, 36 bits sample count.
                if let Some(raw) = at(b, 18) {
                    let info = u64::from_be_bytes(raw);
                    h.duration_seconds = seconds((info & 0xfffffffff) as f64 / (info >> 44) as f64);
                }
                "flac"
            }
            (Some(b"MThd"), _, _) => {
                h.audio();
                "midi"
            }
            _ => {
                let Some(format) = h.audio_frames(b) else {
                    return h;
                };
                format
            }
        };
        h.format = Some(format);
        h
    }

    // ISO/IEC 14496-12 and QuickTime. Sample entries, never a string
    // embedded in mdat, decide whether a stream can pass through.
    fn movie(&mut self, b: &[u8]) -> Option<()> {
        let mut brand = None;
        let mut movie = None;
        let mut payload = false;
        let mut rest = b;
        while !rest.is_empty() {
            let (tag, body) = next_box(&mut rest)?;
            match &tag {
                b"ftyp" if brand.is_none() => brand = Some(body.get(..4)?),
                b"moov" if movie.is_none() => movie = Some(body),
                b"mdat" if !payload => payload = !body.is_empty(),
                b"wide" | b"free" | b"skip" | b"uuid" | b"meta" | b"pdin" | b"pnot" => {}
                _ => self.ambiguous = true,
            }
        }
        let movie = movie?;
        self.format = Some(match brand {
            Some(b"qt  ") | None => "mov",
            Some(v) if v.starts_with(b"3g") => "3gp",
            Some(b"M4A " | b"M4B ") => "m4a",
            Some(b"avif" | b"avis" | b"heic" | b"mif1") => return None,
            _ => "mp4",
        });
        let mut movie_rest = movie;
        // All presentation times below are in the movie time base. A
        // track's media time base can be completely different.
        let mvhd = child(movie, b"mvhd")?;
        let ticks = duration(mvhd, 16, 24)?;
        let (clock, duration) = time(mvhd)?;
        self.duration_seconds = seconds(duration);
        let (mut video, mut audio, mut passthrough) = (0, 0, payload);
        while !movie_rest.is_empty() {
            let (tag, body) = next_box(&mut movie_rest)?;
            match &tag {
                b"mvhd" => {}
                b"mvex" | b"moov" | b"cmov" | b"moof" => self.ambiguous = true,
                b"trak" => {
                    let media = child(body, b"mdia")?;
                    let handler = child(media, b"hdlr")?.get(8..12)?;
                    // tkhd.track_enabled is bit 0 in both versions. The
                    // converter maps the first track of each kind, so it
                    // cannot safely substitute a later one or choose among
                    // multiple enabled picture tracks. Ignore disabled
                    // alternates (including chapter pictures) altogether.
                    let header = child(body, b"tkhd")?;
                    let enabled = be(header, 0)? & 1 != 0;
                    match handler {
                        b"vide" if video > 0 && !enabled => continue,
                        b"soun" if audio > 0 && !enabled => continue,
                        b"vide" if !enabled || video > 0 => self.ambiguous = true,
                        b"soun" if !enabled => self.ambiguous = true,
                        _ => {}
                    }
                    let edit = timeline(body, header, ticks, clock);
                    if edit.is_none() {
                        self.ambiguous = true;
                    }
                    let info = child(media, b"minf")?;
                    let table = child(info, b"stbl")?;
                    let sampling =
                        child(media, b"mdhd")
                            .and_then(time)
                            .and_then(|(scale, duration)| {
                                let (rate, samples) = frame_rate(child(table, b"stts")?, scale)?;
                                self.track_seconds = self.track_seconds.max(duration).max(samples);
                                Some(rate)
                            });
                    passthrough &= sampling.is_some();
                    let span = edit.map(|(mut span, offset)| {
                        if handler == b"vide" && sampling.is_some() {
                            span.all_samples =
                                child(media, b"mdhd")
                                    .and_then(time)
                                    .is_some_and(|(scale, _)| {
                                        covers_samples(table, scale, offset, span).unwrap_or(false)
                                    });
                        }
                        span
                    });
                    // An external data reference could cause a second resource to be
                    // opened by a remote decoder. Only pass self-contained files.
                    passthrough &= self_contained(info).unwrap_or(false);
                    let descriptions = child(table, b"stsd")?;
                    passthrough &= be(descriptions, 4)? == 1;
                    let (codec, entry) = next_box(&mut descriptions.get(8..)?)?;
                    match handler {
                        b"vide" => {
                            if video == 0 {
                                self.video_span = span;
                            }
                            video += 1;
                            self.video(
                                u16::from_be_bytes(at(entry, 24)?) as u32,
                                u16::from_be_bytes(at(entry, 26)?) as u32,
                            );
                            passthrough &= matches!(&codec, b"avc1" | b"avc3")
                                && entry.get(78..).and_then(|s| child(s, b"avcC")).is_some();
                            self.fps = sampling;
                        }
                        b"soun" => {
                            if audio == 0 {
                                self.audio_span = span;
                            }
                            audio += 1;
                            self.audio();
                            passthrough &= &codec == b"mp4a" && aac(entry);
                        }
                        _ => passthrough = false,
                    }
                }
                _ => {}
            }
        }
        self.standard = passthrough && video == 1 && audio <= 1;
        if self.kind == Some("audio") && self.format == Some("mp4") {
            self.format = Some("m4a");
        }
        Some(())
    }

    fn wave(&mut self, mut b: &[u8]) -> Option<()> {
        let length = b.len() + 12;
        let mut fmt = None;
        let mut rate = 0;
        let mut samples = None;
        while !b.is_empty() {
            let size = le(b, 4)? as usize;
            let chunk = b.get(8..)?.get(..size)?;
            match b.get(..4)? {
                b"fmt " => {
                    if fmt.is_some() {
                        return None;
                    }
                    rate = le(chunk, 8)?;
                    fmt = Some(at::<16>(chunk, 0)?);
                }
                b"data" => {
                    if samples.is_some() {
                        return None;
                    }
                    self.duration_seconds = seconds(size as f64 / rate as f64);
                    samples = Some((length - b.len() + 8, size));
                }
                _ => {}
            }
            b = b.get(8 + size + size % 2..)?;
        }
        let fmt = fmt?;
        let (start, size) = samples?;
        if fmt.starts_with(&[1, 0])
            && fmt[14..] == [16, 0]
            && matches!(fmt[2..4], [1 | 2, 0])
            && pcm_rate(&fmt) == Some(rate)
            && size.is_multiple_of(fmt[2] as usize * 2)
            && self.duration_seconds.is_some()
        {
            self.standard = true;
            self.pcm = Some((fmt, start, size));
        }
        Some(())
    }

    /// Reconstruct a PCM file instead of trying to enumerate every possible
    /// source of RIFF metadata (INFO, bext, iXML, private chunks, fmt extensions).
    pub fn clean_wave(&self, input: &[u8]) -> Option<Vec<u8>> {
        let (fmt, start, size) = self.pcm?;
        let n = u32::try_from(size).ok()?;
        let data = input.get(start..)?.get(..size)?;
        let mut wav = Vec::with_capacity(size + 44);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&n.checked_add(36)?.to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt \x10\0\0\0");
        wav.extend_from_slice(&fmt);
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&n.to_le_bytes());
        wav.extend_from_slice(data);
        Some(wav)
    }

    fn avi(&mut self, mut b: &[u8]) -> Option<()> {
        while !b.is_empty() {
            let size = le(b, 4)? as usize;
            let chunk = b.get(8..)?.get(..size)?;
            if b.starts_with(b"LIST") && chunk.starts_with(b"hdrlavih") {
                let data = chunk.get(12..)?;
                self.video(le(data, 32)?, le(data, 36)?);
                self.duration_seconds = seconds(le(data, 0)? as f64 * le(data, 16)? as f64 / 1e6);
                break;
            }
            b = b.get(8 + size + size % 2..)?;
        }
        Some(())
    }

    // ASF Header Object children. Play duration is in 100 ns units and
    // includes preroll (milliseconds). Width/height follow stream properties.
    fn asf(&mut self, b: &[u8]) -> Option<()> {
        let mut rest = b.get(30..)?;
        for _ in 0..le(b, 24)? {
            let size = usize::try_from(u64::from_le_bytes(at(rest, 16)?)).ok()?;
            let chunk = rest.get(..size)?.get(24..)?;
            match rest.get(..4)? {
                b"\xa1\xdc\xab\x8c" => {
                    let ticks = u64::from_le_bytes(at(chunk, 40)?);
                    let preroll = u64::from_le_bytes(at(chunk, 56)?);
                    self.duration_seconds = seconds(ticks as f64 / 1e7 - preroll as f64 / 1e3);
                }
                b"\x91\x07\xdc\xb7" if chunk.starts_with(b"\xc0\xef\x19\xbc") => {
                    self.video(le(chunk, 54)?, le(chunk, 58)?);
                }
                b"\x91\x07\xdc\xb7" if chunk.starts_with(b"\x40\x9e\x69\xf8") => self.audio(),
                _ => {}
            }
            rest = &rest[size..];
        }
        Some(())
    }

    fn flash(&mut self, b: &[u8]) -> Option<()> {
        if b[4..].first()? & 4 != 0 {
            self.audio()
        }
        if b[4] & 1 != 0 {
            self.kind = Some("video")
        }
        let header = b.get(be(b, 5)? as usize..)?.get(4..)?;
        if *header.first()? != 18 {
            return None;
        }
        let data = header
            .get(11..)?
            .get(..(be(header, 0)? & 0xffffff) as usize)?;
        // AMF0 short string keys followed by the Number marker and value.
        let number = |key: &[u8]| {
            let pos = memchr::memmem::find(data, key)?;
            seconds(f64::from_be_bytes(at(data, pos + key.len())?))
        };
        self.duration_seconds = number(b"\0\x08duration\0");
        if let (Some(w), Some(h)) = (number(b"\0\x05width\0"), number(b"\0\x06height\0")) {
            self.video(w as u32, h as u32);
        }
        Some(())
    }

    fn matroska(&mut self, mut b: &[u8]) -> Option<()> {
        let header = element(&mut b)?.1;
        self.format = match find(header, 0x4282)? {
            b"webm" => Some("webm"),
            b"matroska" => Some("mkv"),
            _ => return None,
        };
        let mut segment = find(b, 0x18538067)?;
        while !segment.is_empty() {
            let (id, mut data) = element(&mut segment)?;
            match id {
                0x1549a966 => {
                    let unit = find(data, 0x2ad7b1).and_then(integer).unwrap_or(1_000_000);
                    if let Some(value) = find(data, 0x4489) {
                        let ticks = match value.len() {
                            4 => f32::from_be_bytes(at(value, 0)?) as f64,
                            8 => f64::from_be_bytes(at(value, 0)?),
                            _ => continue,
                        };
                        self.duration_seconds = seconds(ticks * unit as f64 / 1e9);
                    }
                }
                0x1654ae6b => {
                    while !data.is_empty() {
                        let (id, track) = element(&mut data)?;
                        if id != 0xae {
                            continue;
                        }
                        if let Some(v) = find(track, 0xe0) {
                            self.video(
                                integer(find(v, 0xb0)?)?.try_into().ok()?,
                                integer(find(v, 0xba)?)?.try_into().ok()?,
                            );
                        } else if find(track, 0xe1).is_some() {
                            self.audio()
                        }
                    }
                }
                _ => {}
            }
        }
        Some(())
    }

    fn ogg(&mut self, b: &[u8]) -> Option<()> {
        let packet = b.get(27 + *b.get(26)? as usize..)?;
        let (rate, skip) = if packet.starts_with(b"OpusHead") {
            (48_000, u16::from_le_bytes(at(packet, 10)?) as u64)
        } else if packet.starts_with(b"\x01vorbis") {
            (le(packet, 12)?, 0)
        } else {
            return None;
        };
        self.audio();
        let last = memchr::memmem::rfind(b, b"OggS")?;
        let samples = u64::from_le_bytes(at(&b[last..], 6)?);
        self.duration_seconds = seconds(samples.checked_sub(skip)? as f64 / rate as f64);
        Some(())
    }

    // Sum complete MPEG Layer III or ADTS frames. ID3 alone is not a codec.
    fn audio_frames(&mut self, mut b: &[u8]) -> Option<&'static str> {
        if b.starts_with(b"ID3") {
            let size = b
                .get(6..10)?
                .iter()
                .try_fold(0usize, |n, &v| (v < 128).then_some(n * 128 + v as usize))?;
            b = b.get(size + 10..)?;
        }
        let adts = b.starts_with(&[0xff]) && b.get(1)? & 0xf6 == 0xf0;
        let mut duration = 0.;
        while let Some(header) = be(b, 0).filter(|v| v >> 21 == 0x7ff) {
            let (size, delta) = if adts {
                let rates = [
                    96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025,
                    8000, 7350,
                ];
                let Some(rate) = rates.get((header >> 10 & 15) as usize) else {
                    break;
                };
                let size = (be(b, 2)? >> 5 & 8191) as usize;
                (size, 1024. * (1 + (b.get(6)? & 3)) as f64 / *rate as f64)
            } else {
                let version = header >> 19 & 3;
                let index = (header >> 12 & 15) as usize;
                if version == 1 || header >> 17 & 3 != 1 || index == 0 || index == 15 {
                    break;
                }
                let rates = [44100, 48000, 32000];
                let Some(sampling) = rates.get((header >> 10 & 3) as usize) else {
                    break;
                };
                let rate = sampling >> (3 - version);
                let (samples, table) = if version == 3 {
                    (
                        1152,
                        [
                            32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
                        ],
                    )
                } else {
                    (
                        576,
                        [8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160],
                    )
                };
                let size = samples * 125 * table[index - 1] / rate + (header >> 9 & 1);
                (size as usize, samples as f64 / rate as f64)
            };
            if size < 7 || size > b.len() {
                break;
            }
            duration += delta;
            b = &b[size..];
        }
        self.duration_seconds = seconds(duration);
        self.duration_seconds?;
        self.audio();
        Some(if adts { "aac" } else { "mp3" })
    }
}

const ASF: [u8; 16] = [
    0x30, 0x26, 0xb2, 0x75, 0x8e, 0x66, 0xcf, 0x11, 0xa6, 0xd9, 0, 0xaa, 0, 0x62, 0xce, 0x6c,
];

fn duration(b: &[u8], short: usize, long: usize) -> Option<u64> {
    match b.first()? {
        0 => Some(be(b, short)? as u64),
        1 => Some(u64::from_be_bytes(at(b, long)?)),
        _ => None,
    }
}

// A single unit-rate edit can trim encoder delay without replaying any
// sample. Multiple edits can make five stored seconds play for an hour.
fn timeline(track: &[u8], header: &[u8], movie_ticks: u64, clock: u32) -> Option<(Span, u64)> {
    let (mut delay, mut skip) = (0, 0);
    let track_ticks = duration(header, 20, 28)?;
    if track_ticks > movie_ticks {
        return None;
    }
    let mut rest = track;
    let mut edited = false;
    let mut end_ticks = track_ticks;
    while !rest.is_empty() {
        let (tag, body) = next_box(&mut rest)?;
        match &tag {
            b"edts" if !edited => {
                edited = true;
                let edit = child(body, b"elst")?;
                let word = match edit.first()? {
                    0 => 4,
                    1 => 8,
                    _ => return None,
                };
                let count = be(edit, 4)? as usize;
                let stride = word * 2 + 4;
                if !(1..=2).contains(&count) || edit.len() != 8 + count * stride {
                    return None;
                }
                // When streams start at different times the muxer can
                // write one empty edit (-1), then one continuous interval.
                let mut sum = 0u64;
                for i in 0..count {
                    let start = 8 + i * stride;
                    let ticks = duration(edit, start, start)?;
                    let offset = duration(edit, start + word, start + word)?;
                    let max = if word == 4 { u32::MAX as u64 } else { u64::MAX };
                    if ticks == 0
                        || be(edit, start + 2 * word)? != 65536
                        || (i + 1 < count && offset != max)
                        || (i + 1 == count && offset > max / 2)
                    {
                        return None;
                    }
                    if i + 1 == count {
                        skip = offset;
                    } else {
                        delay = ticks;
                    }
                    sum = sum.checked_add(ticks)?;
                }
                // A muxer can round each edit down and round the track up
                // to a whole movie tick. Never allow a sum above the track.
                if sum > track_ticks || track_ticks - sum > 1 {
                    return None;
                }
                // Use the edit itself even if a coarse movie clock rounds the track up.
                end_ticks = sum;
            }
            b"edts" | b"moov" | b"moof" | b"elst" => return None,
            _ => {}
        }
    }
    let end = seconds(end_ticks as f64 / clock as f64)?;
    let start = delay as f64 / clock as f64;
    (start < end).then_some((
        Span {
            start,
            end,
            all_samples: false,
        },
        skip,
    ))
}

// Stream copy can expose preroll packets and trailing reference frames even
// if a player would hide them. Only copy a constant-rate track if the
// complete presentation range (including B-frame composition offsets) fits.
// Variable cadence or uncertain sample tables use the decoding path.
fn covers_samples(table: &[u8], scale: u32, offset: u64, span: Span) -> Option<bool> {
    let times = child(table, b"stts")?;
    let count = be(times, 8)?;
    let step = be(times, 12)? as u64;
    if scale == 0
        || step == 0
        || count == 0
        || be(times, 4)? != 1
        || be(child(table, b"stsz")?, 8)? != count
    {
        return Some(false);
    }
    let mut first = 0;
    let mut last = u64::from(count) * step;
    // A missing composition table means decode order. A duplicate is
    // ambiguous and must never be treated as an absent table.
    let mut boxes = table;
    let mut composition = None;
    while !boxes.is_empty() {
        let (key, body) = next_box(&mut boxes)?;
        if &key == b"ctts" && composition.replace(body).is_some() {
            return None;
        }
    }
    if let Some(composition) = composition {
        if *composition.first()? != 0 {
            return Some(false);
        }
        let mut at = 0u64;
        first = u64::MAX;
        last = 0;
        let rows = composition.get(8..)?;
        if rows.len() != usize::try_from(be(composition, 4)?).ok()?.checked_mul(8)? {
            return None;
        }
        for row in rows.as_chunks::<8>().0 {
            let n = u64::from(be(row, 0)?);
            let shift = u64::from(be(row, 4)?);
            if n == 0 || n > u64::from(count) - at {
                return None;
            }
            first = first.min((at * step).checked_add(shift)?);
            at += n;
            last = last.max((at * step).checked_add(shift)?);
        }
        if at != u64::from(count) {
            return None;
        }
    }
    Some(first == offset && (last - offset) as f64 / scale as f64 <= span.end - span.start)
}

fn self_contained(info: &[u8]) -> Option<bool> {
    let refs = child(child(info, b"dinf")?, b"dref")?;
    let (reference, flags) = next_box(&mut refs.get(8..)?)?;
    Some(be(refs, 4)? == 1 && &reference == b"url " && be(flags, 0)? & 1 != 0)
}

fn pcm_rate(fmt: &[u8]) -> Option<u32> {
    let channels = u16::from_le_bytes(at(fmt, 2)?);
    let sample_bytes = u16::from_le_bytes(at(fmt, 12)?);
    if sample_bytes != channels.checked_mul(2)? {
        return None;
    }
    le(fmt, 4)?.checked_mul(u32::from(sample_bytes))
}

fn next_box<'a>(rest: &mut &'a [u8]) -> Option<([u8; 4], &'a [u8])> {
    let tag = at(rest, 4)?;
    let (len, start) = match be(rest, 0)? {
        0 => return None,
        1 => (usize::try_from(u64::from_be_bytes(at(rest, 8)?)).ok()?, 16),
        n => (n as usize, 8),
    };
    let body = rest.get(start..len)?;
    *rest = &rest[len..];
    Some((tag, body))
}

fn child<'a>(mut b: &'a [u8], key: &[u8; 4]) -> Option<&'a [u8]> {
    let mut found = None;
    while !b.is_empty() {
        let (tag, body) = next_box(&mut b)?;
        if &tag == key {
            if found.is_some() {
                return None;
            }
            found = Some(body);
        }
    }
    found
}

fn time(b: &[u8]) -> Option<(u32, f64)> {
    let (scale, ticks) = match b.first()? {
        0 => (be(b, 12)?, u64::from(be(b, 16)?)),
        1 => (be(b, 20)?, u64::from_be_bytes(at(b, 24)?)),
        _ => return None,
    };
    Some((scale, ticks as f64 / scale as f64))
}

fn frame_rate(times: &[u8], scale: u32) -> Option<(f64, f64)> {
    if times.get(8..)?.len() / 8 != be(times, 4)? as usize {
        return None;
    }
    let mut ticks = 0u64;
    let mut frames = 0u64;
    for entry in times
        .get(8..)?
        .as_chunks::<8>()
        .0
        .iter()
        .take(be(times, 4)? as usize)
    {
        let count = u64::from(be(entry, 0)?);
        ticks = ticks.checked_add(count * u64::from(be(entry, 4)?))?;
        frames += count;
    }
    Some((
        seconds(frames as f64 * scale as f64 / ticks as f64)?,
        seconds(ticks as f64 / scale as f64)?,
    ))
}

fn aac(entry: &[u8]) -> bool {
    // MPEG-4 AudioSampleEntry. In QuickTime version 1 the descriptors
    // sit in a wave box after four additional 32-bit fields.
    let Some(fields) = entry.get(
        if entry.get(8..10) == Some(&[0, 1]) {
            44
        } else {
            28
        }..,
    ) else {
        return false;
    };
    let Some(esds) = child(child(fields, b"wave").unwrap_or(fields), b"esds") else {
        return false;
    };
    // DecoderConfigDescriptor follows the ES descriptor. Only accept an
    // AAC object type and the AudioSpecificConfig for AAC-LC, HE or Main.
    let descriptor = |pos: usize, tag: u8| {
        if esds.get(pos) != Some(&tag) {
            return None;
        }
        for at in pos + 1..=pos + 4 {
            if *esds.get(at)? & 128 == 0 {
                return Some(at + 1);
            }
        }
        None
    };
    let Some(start) = descriptor(4, 3).and_then(|p| descriptor(p + 3, 4)) else {
        return false;
    };
    matches!(esds.get(start), Some(0x40 | 0x66..=0x68))
        && descriptor(start + 13, 5)
            .and_then(|p| esds.get(p))
            .is_some_and(|v| matches!(v >> 3, 1 | 2 | 5))
}

// EBML variable-length integers. An unknown element size consumes the
// remainder of its parent, never bytes from outside that parent.
fn integer(b: &[u8]) -> Option<u64> {
    (b.len() <= 8).then(|| b.iter().fold(0u64, |n, &v| (n << 8) | v as u64))
}
fn element<'a>(b: &mut &'a [u8]) -> Option<(u64, &'a [u8])> {
    let length = b.first()?.leading_zeros() as usize + 1;
    let key = integer(b.get(..length)?)?;
    let size_bytes = b.get(length)?.leading_zeros() as usize + 1;
    let end = length + size_bytes;
    let raw = integer(b.get(length..end)?)?;
    let mask = (1u64 << (7 * size_bytes)) - 1;
    let body = b.get(end..)?;
    let size = if raw & mask == mask {
        body.len()
    } else {
        usize::try_from(raw & mask).ok()?
    };
    let value = body.get(..size)?;
    *b = &body[size..];
    Some((key, value))
}
fn find(mut b: &[u8], key: u64) -> Option<&[u8]> {
    while !b.is_empty() {
        let (id, value) = element(&mut b)?;
        if id == key {
            return Some(value);
        }
    }
    None
}
