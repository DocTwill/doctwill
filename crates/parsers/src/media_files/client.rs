//! Local execution of a single bounded video_read request. The only data
//! the model can select are numeric coordinates within this same MP4.
use super::{container::Header, convert};
use crate::picture;
use base64::{Engine, engine::general_purpose::STANDARD};
use convert::{Bounds, Outcome};
use doctwill_core::Limits;
use image::{DynamicImage, RgbImage, metadata::Orientation};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

pub fn interrupted(reason: &str) -> bool {
    reason == convert::INTERRUPTED
}

#[derive(Deserialize)]
pub struct Segment {
    start_seconds: f64,
    end_seconds: f64,
    frames: Option<Frames>,
    audio: bool,
    max_pixels: u64,
    max_bytes: usize,
    timeout: f64,
}

#[derive(Deserialize)]
struct Frames {
    fps: f64,
    crop: Option<Rect>,
    size: Option<Size>,
}

#[derive(Deserialize, Clone, Copy)]
struct Size {
    width: u32,
    height: u32,
}

#[derive(Deserialize)]
struct Rect {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

#[derive(Serialize)]
pub struct Sample {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    frames: Vec<Frame>,
    #[serde(skip_serializing_if = "Option::is_none")]
    audio: Option<Audio>,
}

#[derive(Serialize)]
struct Frame {
    timestamp_seconds: f64,
    image_url: String,
}

#[derive(Serialize)]
struct Audio {
    start_seconds: f64,
    audio_url: String,
}

/// Bound raw frames and their encoded data separately. Replay of older
/// samples counts against the same byte budget on the calling side.
const MAX_BYTES: usize = 64 << 20;
const MAX_FRAMES: usize = 64;
const SMALLER: &str = "Request a shorter interval or smaller frames.";

pub fn sample(input: &[u8], query: Segment) -> Outcome<Sample> {
    let deadline = Instant::now()
        + Duration::try_from_secs_f64(query.timeout.min(90.)).map_err(|_| SMALLER)?;
    let h = Header::inspect(input);
    let start = query.start_seconds;
    let end = query.end_seconds;
    if h.ambiguous
        || !h.standard
        || h.format != Some("mp4")
        || !(0.0..end).contains(&start)
        || (start > 0. && start < 0.001)
        || end - start < 0.001
        || h.duration_seconds
            .is_none_or(|n| n < end || n > convert::MAX_SECONDS)
        || !end.is_finite()
    {
        return Err("Invalid video segment.".into());
    }
    let limits = Limits {
        max_pixels: query.max_pixels.min(Limits::default().max_pixels),
        ..Limits::default()
    };
    let width = h.width.ok_or(SMALLER)?;
    let height = h.height.ok_or(SMALLER)?;
    picture::check(&limits, width, height).map_err(|_| SMALLER)?;
    let mut left = query.max_bytes.min(MAX_BYTES);
    let position = format!("{start:.6}");
    let seek = ["-ss", position.as_str()];
    let duration = end - start;
    let mut result = Sample {
        frames: Vec::new(),
        audio: None,
    };
    if let Some(options) = query.frames {
        let fps = options.fps;
        if !fps.is_finite() || fps <= 0. || fps > 30. {
            return Err(SMALLER.into());
        }
        let area = options.crop.unwrap_or(Rect {
            x: 0,
            y: 0,
            width,
            height,
        });
        if area.width == 0
            || area.height == 0
            || area.x.checked_add(area.width).is_none_or(|x| x > width)
            || area.y.checked_add(area.height).is_none_or(|y| y > height)
        {
            return Err("Crop is outside this video.".into());
        }
        let size = options.size.unwrap_or(Size {
            width: area.width,
            height: area.height,
        });
        if size.width > area.width || size.height > area.height {
            return Err(SMALLER.into());
        }
        picture::check(&limits, size.width, size.height).map_err(|_| SMALLER)?;
        let length = 3 * size.width as usize * size.height as usize;
        let count = (duration * fps).ceil() as usize;
        if count == 0 || count > MAX_FRAMES || length.saturating_mul(count) > MAX_BYTES {
            return Err(SMALLER.into());
        }
        let filter = format!(
            "fps=fps={fps}:start_time=0:eof_action=pass,crop={}:{}:{}:{}:exact=1,scale={}:{}",
            area.width, area.height, area.x, area.y, size.width, size.height
        );
        let input_frames = convert::run(
            input,
            "mov",
            &limits,
            &seek,
            &[
                "-map",
                "0:v:0",
                "-an",
                "-vf",
                &filter,
                "-frames:v",
                &count.to_string(),
                "-threads",
                "2",
                "-pix_fmt",
                "rgb24",
                "-f",
                "rawvideo",
            ],
            duration,
            Bounds {
                max: length * count + 1,
                deadline,
            },
        )?;
        if input_frames.len() != count * length {
            return Err("No complete frames in the requested interval.".into());
        }
        for (n, pixels) in input_frames.chunks_exact(length).enumerate() {
            if Instant::now() >= deadline {
                return Err("Media deadline reached.".into());
            }
            let timestamp_seconds = start + n as f64 / fps;
            if timestamp_seconds >= end {
                break;
            }
            let raw =
                RgbImage::from_raw(size.width, size.height, pixels.to_vec()).ok_or(SMALLER)?;
            let image = picture::standard(DynamicImage::ImageRgb8(raw), Orientation::NoTransforms);
            let mut parts =
                picture::prepared(&image, None, picture::profile("openai"), &limits, None)
                    .map_err(|_| SMALLER)?;
            if parts.len() != 1 {
                return Err(SMALLER.into());
            }
            let frame = parts.pop().ok_or(SMALLER)?;
            if frame.bytes.len() > 50 << 20
                || frame.width != size.width
                || frame.height != size.height
            {
                return Err(SMALLER.into());
            }
            let image_url = format!(
                "data:{};base64,{}",
                frame.media_type,
                STANDARD.encode(frame.bytes)
            );
            left = left.checked_sub(image_url.len()).ok_or(SMALLER)?;
            result.frames.push(Frame {
                timestamp_seconds,
                image_url,
            });
        }
    }
    if query.audio && h.has_audio {
        if duration < 0.0125 {
            return Err("Request at least 12.5 milliseconds of sound.".into());
        }
        let wav = convert::run(
            input,
            "mov",
            &limits,
            &seek,
            &[
                "-map",
                "0:a:0",
                "-vn",
                "-ac",
                "1",
                "-ar",
                "16000",
                "-c:a",
                "pcm_s16le",
                "-f",
                "wav",
            ],
            duration,
            Bounds {
                max: left.min(50 << 20),
                deadline,
            },
        )?;
        if Header::inspect(&wav)
            .duration_seconds
            .is_none_or(|n| n < 0.0125)
        {
            return Err("No usable audio in the requested interval.".into());
        }
        let clean = Header::inspect(&wav)
            .clean_wave(&wav)
            .ok_or("Invalid PCM recording.")?;
        let audio_url = format!("data:audio/wav;base64,{}", STANDARD.encode(clean));
        if audio_url.len() > left.min(50 << 20) {
            return Err(SMALLER.into());
        }
        result.audio = Some(Audio {
            start_seconds: start,
            audio_url,
        });
    }
    if result.frames.is_empty() && result.audio.is_none() {
        return Err("The source has no requested media.".into());
    }
    Ok(result)
}
