//! The program with OCR by a model, from outside: servers on this machine answer like OpenAI.
use std::{
    fs,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    process::{Command, Stdio},
    sync::{Arc, Mutex},
    thread,
};

const KEY: &str = "sk-test-0123456789";

/// A server that answers each request with the same status and body, and keeps the heads.
struct Model {
    url: String,
    host: String,
    seen: Arc<Mutex<Vec<String>>>,
}

impl Model {
    fn new(status: u16, body: &str) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let host = listener.local_addr().unwrap().to_string();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let answer = format!(
            "HTTP/1.1 {status} X\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        let kept = seen.clone();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (kept, answer) = (kept.clone(), answer.clone());
                thread::spawn(move || serve(stream, &kept, &answer));
            }
        });
        Self {
            url: format!("http://{host}/v1"),
            host,
            seen,
        }
    }

    fn reading(text: &str) -> Self {
        let form = serde_json::json!({"kind": "page", "legibility": "clear", "text": text, "status": "ok"});
        let body = serde_json::json!({
            "choices": [{"message": {"role": "assistant", "content": form.to_string()}, "finish_reason": "stop"}],
            "usage": {"prompt_tokens": 7, "completion_tokens": 3},
        });
        Self::new(200, &body.to_string())
    }

    fn seen(&self) -> Vec<String> {
        self.seen.lock().unwrap().clone()
    }
}

fn serve(mut stream: TcpStream, seen: &Mutex<Vec<String>>, answer: &str) {
    loop {
        let (mut head, mut byte) = (Vec::new(), [0]);
        while !head.ends_with(b"\r\n\r\n") {
            if stream.read(&mut byte).unwrap_or(0) == 0 {
                return;
            }
            head.push(byte[0]);
        }
        let head = String::from_utf8(head).unwrap();
        let length = head
            .lines()
            .find_map(|line| line.strip_prefix("Content-Length: "));
        let mut body = vec![0; length.unwrap().parse().unwrap()];
        stream.read_exact(&mut body).unwrap();
        let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
        // The picture itself is long, and what stands beside it tells the settings.
        let mut told = body.clone();
        told["messages"] = body["messages"][0]["content"][1]["text"].clone();
        seen.lock().unwrap().push(format!("{head}{told}"));
        if stream.write_all(answer.as_bytes()).is_err() {
            return;
        }
    }
}

/// A picture with dark bars like lines of text. `shade` makes it another one.
fn picture(shade: u8) -> Vec<u8> {
    let (width, height) = (240u32, 120u32);
    let mut pixels = format!("P6\n{width} {height}\n255\n").into_bytes();
    for y in 0..height {
        for x in 0..width {
            let ink = y % 24 < 12 && x % 12 < 7 && (10..230).contains(&x);
            pixels.extend([if ink { shade } else { 255 }; 3]);
        }
    }
    pixels
}

/// The exit code, standard output and standard error of a run without any variable of the machine that runs this.
fn run(folder: &Path, arguments: &[&str], set: &[(&str, &str)]) -> (Option<i32>, String, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_doctwill"));
    for (name, _) in std::env::vars() {
        let small = name.to_lowercase();
        if small.ends_with("_proxy") || small.contains("api_key") || small.ends_with("base_url") {
            command.env_remove(name);
        }
    }
    let done = command
        .current_dir(folder)
        .args(arguments)
        .envs(set.iter().copied())
        .output()
        .unwrap();
    let text = |bytes| String::from_utf8(bytes).unwrap();
    (done.status.code(), text(done.stdout), text(done.stderr))
}

fn folder() -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    fs::write(folder.path().join("scan.ppm"), picture(0)).unwrap();
    folder
}

#[test]
fn a_server_on_this_machine_needs_no_key_and_gets_none() {
    let (model, folder) = (Model::reading("# Pump 7"), folder());
    let line = [
        "scan.ppm",
        "--ocr",
        "openai-compatible:m",
        "--ocr-url",
        &model.url,
    ];
    let (code, out, said) = run(folder.path(), &line, &[("OPENAI_API_KEY", KEY)]);
    assert_eq!((code, out.trim()), (Some(0), "# Pump 7"), "{said}");
    let note = format!(
        "note: 1 picture of scan.ppm goes to openai-compatible ({}), model m.\n",
        model.host
    );
    assert_eq!(said, note);
    let (seen, small) = (model.seen(), model.seen()[0].to_lowercase());
    assert!(seen.len() == 1 && !small.contains("authorization") && !small.contains(KEY));
    assert!(
        seen[0].starts_with("POST /v1/chat/completions HTTP/1.1\r\n")
            && seen[0].contains("\"model\":\"m\"")
    );
    let quiet = [&line[..], &["--quiet", "--to", "json"]].concat();
    let (code, out, said) = run(folder.path(), &quiet, &[]);
    let doc: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!((code, said.as_str()), (Some(0), ""));
    assert_eq!(doc["metadata"]["token_usage"]["total_tokens"], 10);
}

#[test]
fn a_key_comes_out_of_a_variable_and_is_never_shown() {
    let (model, folder) = (Model::reading("read"), folder());
    let set = [
        ("OPENAI_API_KEY", KEY),
        ("OPENAI_BASE_URL", &*model.url),
        ("MINE", "another-key-98765"),
    ];
    let settings = [
        "--ocr-set",
        "max_tokens=700",
        "--ocr-set",
        "reasoning-effort=low",
        "--ocr-set",
        "seed=7",
    ];
    let line = [
        &["scan.ppm", "--ocr", "openai", "--ocr-model", "gpt-x"][..],
        &settings,
    ]
    .concat();
    let (code, out, said) = run(folder.path(), &line, &set);
    assert_eq!((code, out.trim()), (Some(0), "read"), "{said}");
    let seen = &model.seen()[0];
    assert!(seen.contains(&format!("Authorization: Bearer {KEY}\r\n")));
    for part in [
        "\"model\":\"gpt-x\"",
        "\"max_completion_tokens\":700",
        "\"reasoning_effort\":\"low\"",
        "\"seed\":7",
    ] {
        assert!(seen.contains(part), "{seen}");
    }
    let line = [
        "scan.ppm",
        "--ocr=openai",
        "--ocr-url",
        &model.url,
        "--ocr-key-env",
        "MINE",
        "--languages",
        "Dutch",
    ];
    let (code, _, said) = run(folder.path(), &line, &set);
    assert_eq!(code, Some(0), "{said}");
    let seen = &model.seen()[1];
    assert!(
        seen.contains("Bearer another-key-98765\r\n") && seen.contains("Expected language: Dutch.")
    );
    // A key of the environment belongs to its own service.
    let (code, _, said) = run(
        folder.path(),
        &["scan.ppm", "--ocr", "openai", "--ocr-url", &model.url],
        &set,
    );
    assert_eq!(code, Some(2));
    let sentence = "doctwill: OCR at the address of --ocr-url needs --ocr-key-env, the variable with the key of that \
                    server: the one in OPENAI_API_KEY is not sent there.\n";
    assert_eq!(said, sentence);
    assert_eq!(model.seen().len(), 2);
}

#[test]
fn what_a_service_refuses_is_told_by_the_exit_code() {
    let folder = folder();
    let error =
        format!(r#"{{"error": {{"code": "invalid_api_key", "message": "Incorrect key {KEY}"}}}}"#);
    let set = |model: &Model| {
        [
            ("OPENAI_API_KEY", KEY.to_owned()),
            ("OPENAI_BASE_URL", model.url.clone()),
        ]
    };
    let ask = |model: &Model, line: &[&str]| {
        let set = set(model);
        let set: Vec<(&str, &str)> = set
            .iter()
            .map(|(name, value)| (*name, value.as_str()))
            .collect();
        run(
            folder.path(),
            &[line, &["--ocr", "openai", "--ocr-set", "max_retries=0"]].concat(),
            &set,
        )
    };
    let refused = Model::new(401, &error);
    let (code, out, said) = ask(&refused, &["scan.ppm"]);
    assert_eq!((code, out.as_str()), (Some(2), ""));
    let last = said.lines().last().unwrap();
    let sentence = "doctwill: The openai API refused the credentials (401): check the key or the account's access to gpt-6.3-astra.";
    assert_eq!(last, sentence);
    assert!(!said.contains(KEY));
    // Always 500: the picture is named as not read, and the run ends with 1.
    let ill = Model::new(500, "{}");
    let (code, _, said) = ask(&ill, &["scan.ppm"]);
    let sentence = format!(
        "doctwill: openai did not read the picture: {} answered 500 (internal server error). Try again later.",
        ill.host
    );
    assert_eq!(
        (code, said.lines().last().unwrap()),
        (Some(1), sentence.as_str()),
        "{said}"
    );
    // In a folder a wrong key ends the run at the first file, and one note names each file.
    for n in 0..5 {
        let place = folder.path().join(format!("in/{n}"));
        fs::create_dir_all(&place).unwrap();
        fs::write(place.join("scan.ppm"), picture(n)).unwrap();
    }
    let refused = Model::new(401, &error);
    let (code, _, said) = ask(&refused, &["in", "-f", "batch"]);
    assert_eq!(code, Some(2), "{said}");
    assert!(
        refused.seen().len() <= 2 && said.contains("picture of 0/scan.ppm goes to openai"),
        "{said}"
    );
    let model = Model::reading("read");
    let (code, out, said) = ask(&model, &["in", "-f", "batch", "-w", "4"]);
    assert_eq!(
        (code, out.lines().count(), model.seen().len()),
        (Some(0), 5, 5),
        "{said}"
    );
    // No connection at all.
    let closed = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let line = [
        "scan.ppm",
        "--ocr",
        "openai-compatible:m",
        "--ocr-url",
        &format!("http://{closed}/v1"),
        "-q",
    ];
    let (code, _, said) = run(folder.path(), &line, &[]);
    assert_eq!(
        (code, said),
        (
            Some(2),
            format!("doctwill: {closed} cannot be reached: the connection was refused\n")
        )
    );
}

#[test]
fn a_line_that_cannot_be_taken_is_one_sentence() {
    let folder = folder();
    let far = "https://api.example.com/v1";
    for (line, sentence) in [
        (
            &["--ocr=yes"][..],
            "error: unknown service for '--ocr': choose one of tesseract, openai, openai-compatible, anthropic, vertex-anthropic, gemini, vertex-gemini",
        ),
        (
            &["--ocr", "openai"],
            "doctwill: OCR with openai needs a key: set OPENAI_API_KEY, or name another variable with --ocr-key-env.",
        ),
        (
            &["--ocr", "openai-compatible", "--ocr-url", far],
            "doctwill: OCR with openai-compatible needs --ocr-model, a model that the server has.",
        ),
        (
            &["--ocr", "openai-compatible:m"],
            "doctwill: OCR with openai-compatible needs --ocr-url, normally with /v1 at the end.",
        ),
        (
            &["--ocr", "openai_compatible:m", "--ocr-url", far],
            "doctwill: OCR at the address of --ocr-url needs --ocr-key-env, the variable with the key of that server.",
        ),
        (
            &["--ocr", "openai", "--ocr-key-env", "sk-1234"],
            "error: invalid value for '--ocr-key-env <OCR_KEY_ENV>': write the name of a variable, not the key itself",
        ),
        (
            &["--ocr", "openai", "--ocr-key-env", "NOT_THERE"],
            "doctwill: The variable that --ocr-key-env names is empty or not set.",
        ),
        (
            &["--ocr", "openai", "--ocr-set", "api_key=sk-1234"],
            "error: invalid value for '--ocr-set <OCR_SET>': a key is not given here, where other users of the machine can see it; name the variable that holds it with --ocr-key-env",
        ),
        (
            &["--ocr", "openai", "--ocr-set", "seed"],
            "error: invalid value for '--ocr-set <OCR_SET>': write NAME=VALUE",
        ),
        (
            &["--ocr", "--ocr-model", "m"],
            "error: the argument '--ocr-model <OCR_MODEL>' needs a service, for example '--ocr openai'",
        ),
        (
            &["--context-pages", "5"],
            "error: invalid value for '--context-pages <CONTEXT_PAGES>': at most 4 pages",
        ),
        (
            &["--ocr", "openai", "--ocr-requests", "0"],
            "error: invalid value '0' for '--ocr-requests <OCR_REQUESTS>': give a number above it",
        ),
    ] {
        let (code, out, said) = run(folder.path(), &[&["scan.ppm"], line].concat(), &[]);
        assert_eq!(
            (code, out.as_str(), said.trim_end()),
            (Some(2), "", sentence),
            "{line:?}"
        );
    }
    let (code, _, said) = run(folder.path(), &["scan.ppm", "--ocr", "vertex-gemini"], &[]);
    assert!(
        code == Some(2) && said.contains("pip install 'doctwill[vertex-gemini]'"),
        "{said}"
    );
    let set = [("OPENAI_API_KEY", KEY)];
    let line = ["scan.ppm", "--ocr", "openai", "--ocr-set", "model=m-1234"];
    let (_, _, said) = run(folder.path(), &line, &set);
    assert_eq!(
        said,
        "doctwill: --ocr-set does not take model: use --ocr-model.\n"
    );
    // Without a service nothing is sent, also with a key in the environment.
    let (code, _, said) = run(folder.path(), &["scan.ppm"], &set);
    assert!(
        code == Some(0) && said.contains("Run again with --ocr"),
        "{said}"
    );
}

#[test]
fn the_word_behind_ocr_is_the_file_unless_it_is_a_service() {
    let folder = folder();
    fs::write(folder.path().join("openai"), "Bolts").unwrap();
    fs::write(folder.path().join("note.txt"), "Nuts").unwrap();
    let read = |line: &[&str]| run(folder.path(), line, &[("PATH", "")]);
    // Text has no pictures, so nobody looks for Tesseract.
    assert_eq!(
        read(&["--ocr", "note.txt"]),
        (Some(0), "Nuts".into(), String::new())
    );
    assert_eq!(read(&["--ocr", "tesseract", "note.txt"]).1, "Nuts");
    assert_eq!(read(&["--ocr", "--", "note.txt"]).1, "Nuts");
    assert_eq!(read(&["--ocr", "./openai"]).1.trim(), "Bolts");
    let (code, _, said) = read(&["--ocr", "opnai", "note.txt"]);
    assert!(
        code == Some(2) && said.starts_with("error: unknown service for '--ocr': choose one of "),
        "{said}"
    );
}

#[test]
fn a_reader_that_goes_away_is_no_error() {
    let folder = tempfile::tempdir().unwrap();
    let rows: String = (0..300_000)
        .map(|n| format!("{n},abc def,{}\n", n * 3))
        .collect();
    fs::write(folder.path().join("big.csv"), rows).unwrap();
    for format in ["json", "agent", "rows", "batch", "markdown"] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_doctwill"))
            .current_dir(folder.path())
            .args([
                if format == "batch" { "." } else { "big.csv" },
                "-f",
                format,
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut some = [0; 20];
        child.stdout.take().unwrap().read_exact(&mut some).unwrap();
        let done = child.wait_with_output().unwrap();
        assert_eq!(
            (done.status.code(), String::from_utf8(done.stderr).unwrap()),
            (Some(0), String::new()),
            "{format}"
        );
    }
}

#[test]
fn names_that_move_the_cursor_are_shown_as_numbers() {
    let folder = tempfile::tempdir().unwrap();
    let line = ["c\u{1b}[1m\u{202e}\n.pdf"];
    let (code, _, said) = run(folder.path(), &line, &[]);
    assert_eq!(code, Some(2));
    assert!(
        said.contains("c\\x1b[1m\\u202e\\n.pdf") && said.lines().count() == 1,
        "{said:?}"
    );
    let (code, _, said) = run(folder.path(), &["a", "b\u{1b}[1m"], &[]);
    assert!(
        code == Some(2) && said.contains("b\\x1b[1m") && !said.contains('\u{1b}'),
        "{said:?}"
    );
    let version = format!("doctwill {}\n", env!("CARGO_PKG_VERSION"));
    assert_eq!(
        run(folder.path(), &["--version"], &[]),
        (Some(0), version, String::new())
    );
}
