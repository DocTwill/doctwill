# Video and audio in documents

`doctwill.load("talk.pptx").metadata.get("media", [])` lists each placement. Discovery reads only the document package. It never opens a linked file, runs a decoder or calls a model.

- `source` is the one-based slide, sheet cell or Word paragraph, header or footer. `shape` is the shape ID (or OpenDocument frame name) where available. Identical clips on two slides have two entries. The poster is a separate picture.
- `kind` is `video` or `audio`, or `media` when the document leaves it open. `linked` is true for external files. Their addresses are withheld.
- `format`, `bytes`, `duration_seconds`, `width` and `height` describe the embedded file. Dimensions are in pixels. Unknown values are null. File names and MIME declarations cannot establish the format. For example, an MPEG program stream can have frame dimensions and no overall duration.
- A hidden placement counts as just `{"hidden": true}`. A hidden worksheet is excluded with its contents. Stored ZIP members are inspected in place, including a movie header after the video data. An unreadable part or compressed media past the shared `max_media_bytes` budget (64 MiB by default) has a `reason`. Each package member counts once. At most `max_entries` placements are listed, followed by an omitted count if necessary.

PPTX includes DrawingML movie and audio objects, Office media extensions and transition sounds. DOCX includes body drawings and active headers and footers. XLSX and XLSM include drawings of visible sheets. ODP includes plug-ins, inline binary media and sounds on presentation pages. Unplaced attachments, ordinary hyperlinks and executable objects are outside this inventory. Standalone movies and sound files are unsupported.

## Ask for a reading

```python
import doctwill

doc = doctwill.load("talk.pptx", video="openai", max_video_seconds=90)
print(doc.content, doc.metadata["video"], doc.metadata.get("token_usage"))
print(doc.readings)
for item in doctwill.ingest("talk.pptx", video="gemini"):
    for chunk in item.chunks:
        if chunk["kind"] in {"video", "audio"}:
            print(chunk["text"], chunk["evidence"])
```

`Loader`, `load_bytes`, `convert`, `convert_all` and `ingest` accept the same settings. No setting, `None` and `False` all leave video off. OCR and video are independent. A poster can be read by OCR, which never sends a recording. A provider key in the environment enables neither.

To try a three-second generated video with a tone and text, install python-pptx and FFmpeg with drawtext. Run the example from the repository root for a local inventory. Adding `--video openai` with `OPENAI_API_KEY` set sends the generated video to OpenAI and can incur a charge.

```sh
python examples/video.py
```

| Setting | Default model | Request and credentials |
|---|---|---|
| `openai` | `gpt-6.3-astra` | [Responses video tool](https://developers.openai.com/api/docs/guides/tools-video-understanding) with `OPENAI_API_KEY`. The server route sends the normalized video to Files with purpose `user_data`, uses `store=false`, then requests deletion even if the read fails. [Sound alone](https://developers.openai.com/api/docs/guides/audio-understanding) is inline WAV. |
| `gemini` | `gemini-4-hydrogen` | [Gemini video](https://aistudio.google.com/docs/video-understanding) with `GEMINI_API_KEY` or `GOOGLE_API_KEY`. GenerateContent sends a single inline recording up to 14 MB to leave room under the guide’s 20 MB example. Larger recordings use [resumable upload](https://aistudio.google.com/docs/files), wait for ACTIVE and request deletion on exit. |
| `vertex-gemini` | `gemini-3.8-flash` | [Vertex GenerateContent](https://docs.cloud.google.com/gemini/platform/models/capabilities/video-understanding) with `GOOGLE_CLOUD_PROJECT` and Google Application Default Credentials (install `doctwill[vertex-gemini]`) or an explicit bearer token. Inline only, conservatively limited to 256 MB including base64. |

OpenAI video requires the Astra model listed above. DocTwill has no Anthropic video route. Both Gemini routes sample one frame per second by default, with audio. Set `fps` above zero and at most 24 to change this. A fast transition can be missed by sampling. A request to delete a file cannot guarantee the provider's retention policy. An unconfirmed deletion raises a warning. If an upload fails before a file ID is received, there is no ID to delete. OpenAI uploads also request the shortest [Files API expiry](https://developers.openai.com/api/reference/resources/files/methods/create), one hour from creation. Gemini expires files after 48 hours.

Use `doctwill.Video("gemini", fps=2, max_tokens=4096, timeout=90)` to adjust sampling. The example keeps the defaults of 4,096 output tokens and a 90-second timeout. Set `language` to tell the reader which language to expect. Select a model with `model=` or `"gemini:gemini-4-hydrogen"`. The timeout covers connection setup, uploads, response reads and prior turns. Cleanup has a separate deadline of up to ten seconds. A custom `base_url` includes the API version and requires an explicit `api_key` or Vertex `credentials`. Only HTTPS and loopback HTTP are accepted. Proxies and redirects are disabled. Vertex takes `project` and `location`, or reads `GOOGLE_CLOUD_PROJECT` and `GOOGLE_CLOUD_LOCATION`. The fallback location is `global`.

A local function receives the normalized bytes and optionally a dictionary with `media_type`, `duration_seconds`, dimensions, `fps`, `has_audio` and limits. It can return a list of statements or a dictionary with `statements`, `input_tokens`, `output_tokens`, `model`, `cut` and `refused`. A string is a description covering the whole recording. An object implementing `recognize(data, clip)` works too. The following callback illustrates the return format with fixed example statements. Pass it as `video=read` only for a test clip.

```python
def read(data, clip):
    if clip["duration_seconds"] < 1:
        return []
    statements = [
        {"kind": "speech", "text": "Good morning", "start_seconds": 0.1, "end_seconds": 0.9},
    ]
    if clip["media_type"] == "video/mp4":
        statements.append({"kind": "screen", "text": "Session 1", "start_seconds": 0.5})
    return {"statements": statements}
```

Each nonblank statement needs a `kind`, `text` and a `start_seconds` from zero up to but excluding the duration. Optional `end_seconds` must be at least the start and at most the duration. Both audio and video allow `speech` and `action`. Only video allows `screen`. An invalid statement can withhold the whole reply.

A statement creates a “Model reading” block with its category and time. Its `reading` field indexes `doc.readings` from zero. A successful placement in `metadata["media"]` has that index and a `statements` list pointing to the blocks.

`ingest()` uses category `media` and kind `audio` or `video`. Its evidence includes `model_generated`, the source and timestamps. [Conversion chunks](convert.md) use kind `media` and put statement details in `source`. Treat the descriptions and times as estimates from the reader.

Status is `read`, `repeat` (with `same_as`), `skipped` for a link, `failed`, `cut`, `empty` or `refused`. Truncated replies and invalid timestamps contribute no text. Warnings name the affected place. Only the first visible placement of a repeated clip carries its words. `metadata["video"]` reports statuses, hidden count, reader calls, model requests, cache hits and seconds sent. `token_usage` sums OCR and video tokens including withheld answers. `ingest` exposes these receipts on the result when video is enabled.

## Keep the original video local with OpenAI

```python
import doctwill

reader = doctwill.Video("openai", execution="client")
doc = doctwill.load("talk.pptx", video=reader)
```

The default `execution="server"` sends one normalized video. In client mode no Files upload is made, including on error. FFmpeg must be installed locally. Each stateless Responses request uses `store=false` and replays prior items, including encrypted reasoning and the tool's compression value. The provider receives the requested metadata, selected PNG frames and WAV audio as inline data. The provider’s data controls still apply.

The client requires a finite interval. It clips the exclusive end time to the duration of the recording. It applies a crop in source pixels before resizing and uses the standard image pipeline. It limits a call to 64 frames, 30 fps and 64 MiB of raw frames. The total for inline URLs across the history is at most 64 MiB or the smaller media budget. Each clip allows eight model turns and 16 tool calls. Frames cannot exceed their source crop. The decoder shares the remaining request deadline. A request that cannot be met gets a diagnostic. A later successful read can produce an answer with a warning. Without samples the answer is withheld. Replaying history uploads the samples again and spends tokens. Every encoded client request body, including repeated data URLs, counts against the document’s remaining `max_media_bytes` before it is sent. The source film itself stays local. A sound-only recording still travels as a complete, cleaned WAV, including in client mode. `metadata["video"]["bytes"]` sums the bytes charged to this budget. Each placement with a submitted request has `uploaded_bytes` and `seconds_sent`. Hosted routes charge every submitted request body, including multipart delimiters, base64, prompts and replayed samples. Before a Files upload, the loader also reserves room for the following model request with the maximum supported file reference. HTTP headers are excluded. A failed transfer is conservatively charged for the submitted body. Callbacks count normalized media bytes. The source clip must fit the remaining seconds budget before the first request. `sent` in the receipt lists the individual frames and audio clips.

## Limits and storage

The default `max_video_calls` is 32 per document. It caps both reader starts and model requests, including refusals and client turns. A warning counts omitted recordings. A Python batch can prefetch file bytes, but requests readings only for the current document. Closing the generator prevents later uploads. A keyboard interrupt aborts the read and still runs deletion for a known file ID.

The default `max_video_seconds` is 600 seconds per document. A whole recording counts once at its normalized duration. Client-side video sampling counts each submitted interval, including repeated or overlapping intervals. A single recording is also limited to 600 seconds. The inventory stores `normalized_seconds` for a clip after conversion and before admission. The loader rejects conflicting movie headers, fragment layouts, repeated edits and invalid box sizes before sending. Over-budget clips are withheld in full. Input and archive limits still apply to the entire document (64 and 256 MiB by default). `max_media_bytes` bounds expanded media and submitted bytes, each 64 MiB by default. A stored member above this limit is described but never sent. `max_pixels` defaults to 32 million. Raising the document limits to inspect a large package does not raise its sending budget.

All videos require FFmpeg before sending. For MP4 and MOV, the reader checks the presentation interval of each track. It copies compatible H.264 video samples only when every frame fits the visible interval. At cuts, it decodes the edited video and re-encodes only visible frames. It trims and re-encodes the audio track separately. The reader checks the output against the source clocks before sending it. This prevents conflicting clocks or hidden edit lists in the source from bypassing the seconds limit. Other supported films become H.264 MP4 with an optional AAC track, a long side up to 1,280 pixels and up to 30 fps. The encoder uses the veryfast preset and CRF 23. DocTwill rebuilds mono and stereo PCM16 WAV locally from the 16-byte format and sample data alone, without FFmpeg. It discards all other chunks, including LIST/INFO tags. Other sound becomes mono 16 kHz PCM16 WAV with FFmpeg. Encoded streams can carry in-band information. Treat the entire submitted recording as disclosed to the selected reader.

Conversion needs the external `ffmpeg` program with the fd protocol, libx264 and AAC. It uses a content-selected demuxer, anonymous seekable descriptors, no external data references, no file or network protocol, two codec threads, a 90-second process deadline, 1.5 GiB address space, 256 MiB single allocation and a file size cap at the media limit. Unsupported systems fail closed. Conversion is tested on Linux. A missing binary produces a failed reading with installation advice. A caller-supplied function runs in the caller's process and must be trusted.

Use a private `cache_dir` and optional `cache_ttl` on the loader. Hosted readers also require a distinct, non-secret `cache_namespace` on `Video` for each authorization scope. A caller's function needs a stable `cache_key` identifying all answer-changing settings. Successful readings alone enter the clip cache. Changing `max_video_calls` preserves cached readings, including when the new cap is zero. A document cache hit moves historical tokens to `token_usage_cached` and seconds to `video.seconds_cached`. Persistent caches contain document and model text.
