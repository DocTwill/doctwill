//! The one external media decoder. Only inherited, seekable descriptors
//! are allowed. In particular a local file path is not a permitted protocol.
use super::container::Header;
use crate::programs::ChildExt;
use doctwill_core::Limits;
use std::io::{Read, Seek, Write};
use std::process::Command;
use std::time::{Duration, Instant};

pub(super) const MAX_SECONDS: f64 = 600.;
const TIMEOUT: Duration = Duration::from_secs(90);
const MISSING: &str =
    "Install ffmpeg with the fd protocol and H.264 and AAC support to read this recording.";

/// Only content recognized locally can select an input demuxer.
fn demuxer(format: Option<&str>) -> Option<&'static str> {
    Some(match format? {
        "mp4" | "mov" | "3gp" | "m4a" => "mov",
        "webm" | "mkv" => "matroska",
        "wmv" | "wma" => "asf",
        "mpeg" => "mpeg",
        "avi" => "avi",
        "flv" => "flv",
        "ogg" => "ogg",
        "wav" => "wav",
        "mp3" => "mp3",
        "aac" => "aac",
        "flac" => "flac",
        _ => return None,
    })
}

pub(super) type Outcome<T> = Result<T, String>;
pub(super) const INTERRUPTED: &str = "Media conversion interrupted.";
pub(super) fn error(reason: String) -> doctwill_core::Error {
    if reason == INTERRUPTED {
        std::io::Error::from(std::io::ErrorKind::Interrupted).into()
    } else {
        doctwill_core::Error::Invalid(reason)
    }
}

pub(super) fn standard(
    input: &[u8],
    header: Header,
    limits: &Limits,
) -> Outcome<(Vec<u8>, Header)> {
    if header.ambiguous {
        return Err("The movie has conflicting or unsupported boxes or edit lists. Export a single continuous film before reading it.".into());
    }
    let format =
        demuxer(header.format).ok_or("The recording has an unsupported or unrecognized format.")?;
    if let (Some(w), Some(h)) = (header.width, header.height)
        && u64::from(w) * u64::from(h) > limits.max_pixels
    {
        return Err(format!(
            "Video dimensions exceed max_pixels ({}).",
            limits.max_pixels
        ));
    }
    check_length(header.duration_seconds)?;
    // MP4 must go through the same bounded muxer as MOV. The container
    // clock and data consumed by the reader must describe the same stream.
    let audio = header.kind == Some("audio");
    if audio
        && header.format == Some("wav")
        && header.standard
        && let Some(wav) = header.clean_wave(input)
    {
        return Ok((wav, header));
    }
    // A copied packet may carry frames from outside the edit, even if the
    // output clock is exact. Decode at either cut. ffmpeg applies the edits
    // first, then trim each decoded track on its own presentation clock.
    let movie = format == "mov";
    let end = if movie {
        header
            .duration_seconds
            .ok_or("Cannot determine the visible duration of this recording.")?
    } else {
        MAX_SECONDS + 1.
    };
    let sound = header
        .audio_span
        .map(|s| format!("atrim=start={:.9}:end={:.9}", s.start, s.end));
    let mut video_filter = String::new();
    let mut flags = vec![
        "-map_metadata",
        "-1",
        "-map_metadata:s",
        "-1",
        "-map_chapters",
        "-1",
        "-sn",
        "-dn",
        "-threads",
        "2",
    ];
    if let Some(filter) = &sound {
        flags.extend(["-af", filter]);
    }
    if audio {
        flags.extend([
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
        ]);
    } else {
        flags.extend(["-map", "0:v:0", "-map", "0:a:0?"]);
        if movie && header.standard && header.video_span.is_some_and(|s| s.all_samples) {
            flags.extend(["-c:v", "copy"]);
        } else {
            if let Some(s) = header.video_span {
                video_filter = format!("trim=start={:.9}:end={:.9},", s.start, s.end);
            }
            video_filter.push_str("scale=w='min(1280,iw)':h='min(1280,ih)':force_original_aspect_ratio=decrease:force_divisible_by=2,setsar=1");
            // Keep presentation timestamps at a cut. A constant output
            // cadence could duplicate frames to fill a gap before the edit.
            if movie && header.fps.is_some_and(|fps| fps <= 30.) {
                flags.extend(["-fps_mode", "vfr"]);
            } else {
                flags.extend(["-fpsmax", "30"]);
            }
            flags.extend([
                "-vf",
                &video_filter,
                "-c:v",
                "libx264",
                "-preset",
                "veryfast",
                "-crf",
                "23",
                "-pix_fmt",
                "yuv420p",
            ]);
        }
        // AAC packets at the first cut can contain preroll even when the
        // video starts at a keyframe. Never send the source audio packets.
        flags.extend(["-c:a", "aac", "-ac", "2", "-b:a", "128k", "-f", "mp4"]);
    }
    // Stop even streams without an end time. The extra second makes an
    // over-limit source distinguishable from one exactly at the limit.
    let bytes = run(
        input,
        format,
        limits,
        if movie { &["-copyts"] } else { &[] },
        &flags,
        end,
        Bounds {
            max: limits.max_media_bytes,
            deadline: Instant::now() + TIMEOUT,
        },
    )?;
    let result = Header::inspect(&bytes);
    if result.ambiguous
        || !result.standard
        || (!audio && result.format != Some("mp4"))
        || result.kind != Some(if audio { "audio" } else { "video" })
        || result
            .duration_seconds
            .is_none_or(|n| result.track_seconds > n + 0.1)
    {
        return Err("ffmpeg returned an incomplete recording.".into());
    }
    check_length(result.duration_seconds)?;
    if movie {
        let frame = header.fps.map_or(0., |rate| 1. / rate);
        let video_ok = header.video_span.is_none_or(|source| {
            result
                .video_span
                .is_some_and(|v| v.end <= source.end + frame)
        });
        // PCM output has a 16 kHz sample clock. AAC can add a final
        // partial packet, with at most one packet of encoder padding.
        let audio_ok = header.audio_span.is_none_or(|source| {
            if audio {
                result
                    .duration_seconds
                    .is_some_and(|n| n <= source.end + 1. / 16000.)
            } else {
                result
                    .audio_span
                    .is_some_and(|a| a.end <= source.end + 1. / 1000.)
            }
        });
        if !video_ok || !audio_ok {
            return Err("The converted recording exceeds the visible edit interval.".into());
        }
    }
    let bytes = if audio {
        result
            .clean_wave(&bytes)
            .ok_or("Invalid converted PCM audio.")?
    } else {
        bytes
    };
    Ok((bytes, result))
}

fn check_length(length: Option<f64>) -> Outcome<()> {
    if length.is_some_and(|duration| duration > MAX_SECONDS) {
        return Err(format!(
            "A recording may be at most {MAX_SECONDS} seconds long."
        ));
    }
    Ok(())
}

#[cfg(unix)]
fn restrict(command: &mut Command, max: usize) -> Outcome<()> {
    use std::os::unix::process::CommandExt;
    // SAFETY: between fork and exec use only setrlimit on stack-local
    // data and read errno on failure. Never allocate or acquire a lock.
    unsafe {
        command.pre_exec(move || {
            let limits = [
                (libc::RLIMIT_AS, 1536 << 20),
                (libc::RLIMIT_FSIZE, max as libc::rlim_t),
                (libc::RLIMIT_CORE, 0),
            ];
            for (resource, cap) in limits {
                let limit = libc::rlimit {
                    rlim_cur: cap,
                    rlim_max: cap,
                };
                if libc::setrlimit(resource, &limit) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
            }
            Ok(())
        });
    }
    Ok(())
}

#[cfg(not(unix))]
fn restrict(_: &mut Command, _: usize) -> Outcome<()> {
    Err("This platform cannot run ffmpeg with the required process limits.".into())
}

pub(super) struct Bounds {
    pub max: usize,
    pub deadline: Instant,
}

pub(super) fn run(
    input: &[u8],
    format: &str,
    limits: &Limits,
    seek: &[&str],
    flags: &[&str],
    duration: f64,
    bounds: Bounds,
) -> Outcome<Vec<u8>> {
    let Bounds { max, deadline } = bounds;
    if Instant::now() >= deadline {
        return Err("Media deadline reached.".into());
    }
    let io = |_| "Could not create or read a temporary media descriptor.";
    let mut source = tempfile::tempfile().map_err(io)?;
    source.write_all(input).map_err(io)?;
    source.rewind().map_err(io)?;
    let mut output = tempfile::tempfile().map_err(io)?;
    let mut diagnostic = tempfile::tempfile().map_err(io)?;
    let mut cmd = Command::new("ffmpeg");
    // No reports, proxy configuration, application credentials or other
    // environment data are needed by this child.
    let path = std::env::var_os("PATH").ok_or(MISSING)?;
    cmd.env_clear().env("PATH", path).args([
        "-nostdin",
        "-hide_banner",
        "-loglevel",
        "error",
        "-xerror",
        "-y",
        "-max_alloc",
        "268435456",
        "-filter_threads",
        "2",
        "-threads",
        "2",
        "-max_pixels",
        &limits.max_pixels.min(32_000_000).to_string(),
        "-protocol_whitelist",
        "fd",
        "-format_whitelist",
        format,
        "-f",
        format,
    ]);
    if format == "mov" {
        cmd.args(["-enable_drefs", "0", "-use_absolute_path", "0"]);
    }
    cmd.args(seek)
        .args(["-fd", "0", "-i", "fd:", "-t", &duration.to_string()])
        .args(flags)
        .args(["-protocol_whitelist", "fd", "-fd", "1", "fd:"])
        .stdin(source)
        .stdout(output.try_clone().map_err(io)?)
        .stderr(diagnostic.try_clone().map_err(io)?);
    restrict(&mut cmd, max)?;
    let mut child = cmd.spawn().map_err(|error| match error.kind() {
        std::io::ErrorKind::NotFound => MISSING,
        _ => "Could not start ffmpeg with the required process limits.",
    })?;
    let deadline = deadline.min(Instant::now() + TIMEOUT);
    let status = loop {
        let wait = deadline
            .saturating_duration_since(Instant::now())
            .min(Duration::from_millis(100));
        match child.wait_timeout(wait) {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline && doctwill_core::cancel::check().is_ok() => {
                continue;
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("ffmpeg was cancelled or exceeded its time limit.".into());
            }
        }
    };
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if status.signal() == Some(libc::SIGINT) {
            return Err(INTERRUPTED.into());
        }
    }
    if output.metadata().map_err(io)?.len() >= max as u64 {
        return Err(format!(
            "ffmpeg output reached the media limit ({max} bytes)."
        ));
    }
    if !status.success() {
        // Inspect a bounded prefix only. Never put untrusted decoder text
        // in a warning or send it to a provider.
        diagnostic.rewind().map_err(io)?;
        let mut log = Vec::new();
        diagnostic.take(4096).read_to_end(&mut log).map_err(io)?;
        let message = String::from_utf8_lossy(&log);
        if message.contains("Unrecognized option 'fd'")
            || message.contains("Protocol not found")
            || message.contains("Option fd not found")
        {
            return Err(MISSING.into());
        }
        return Err("ffmpeg could not decode the recording within its limits. Check the file and decoder capabilities.".into());
    }
    output.rewind().map_err(io)?;
    let mut data = Vec::new();
    output.take(max as u64).read_to_end(&mut data).map_err(io)?;
    Ok(data)
}
