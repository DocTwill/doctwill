"""The one OCR setting: every form of ocr= and its errors, without any network."""

import io
import os

import doctwill
import pytest
from doctwill.ocr import setting
from doctwill.ocr.setting import DEFAULT_MODELS, OCRSettingError, resolve

KEYS = ("OPENAI_API_KEY", "ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN", "GEMINI_API_KEY", "GOOGLE_API_KEY")


def scan(text="INVOICE 78421", size=(420, 160)):
    image = pytest.importorskip("PIL.Image")
    draw = pytest.importorskip("PIL.ImageDraw")
    font = pytest.importorskip("PIL.ImageFont")
    page = image.new("RGB", size, "white")
    draw.Draw(page).text((20, 50), text, fill="black", font=font.load_default(size=32))
    out = io.BytesIO()
    page.save(out, format="PNG")
    return out.getvalue()


@pytest.fixture
def no_keys(monkeypatch):
    for key in KEYS + ("GOOGLE_CLOUD_PROJECT", "ANTHROPIC_VERTEX_PROJECT_ID"):
        monkeypatch.delenv(key, raising=False)


def test_ocr_is_off_unless_asked_even_with_keys_in_the_environment(monkeypatch):
    for key in KEYS:
        monkeypatch.setenv(key, "a-key-that-must-not-be-used")
    doc = doctwill.load_bytes("scan.png", scan())
    assert "ocr" not in doc.metadata and "readings" not in doc.to_dict()
    assert resolve(None)[0] is None and resolve(False)[0] is None


def test_true_and_tesseract_read_locally(monkeypatch, tmp_path):
    # This tests lookup only. Windows searches PATH with executable suffixes.
    fake = tmp_path / ("tesseract.exe" if os.name == "nt" else "tesseract")
    fake.touch()
    if os.name == "posix":
        fake.chmod(0o755)
    monkeypatch.setenv("PATH", str(tmp_path))
    assert resolve(True) == ("tesseract", "eng", "auto")
    assert resolve("tesseract") == ("tesseract", "eng", "auto")
    assert resolve("tesseract:zh-TW+en") == ("tesseract", "chi_tra+eng", "auto")
    assert resolve(doctwill.OCR("tesseract", language="French", scope="pages")) == (
        "tesseract",
        "fra",
        "pages",
    )
    # Settings without a provider read locally, as True does.
    assert resolve(doctwill.OCRConfig(language="nld")) == ("tesseract", "nld", "auto")


def test_tesseract_reads_with_one_thread_unless_the_caller_sets_the_limit(monkeypatch, tmp_path):
    if os.name != "posix":
        pytest.skip("The stand-in for Tesseract is a POSIX script")
    fake = tmp_path / "tesseract"
    fake.write_text(
        "#!/bin/sh\n"
        "[ $# -ge 2 ] || exit 0\n"
        'echo "${OMP_THREAD_LIMIT-unset}" >> "$THREADS_LOG"\n'
        'printf "Read\\n" > "$2.txt"\n'
        "printf '5\\t1\\t1\\t1\\t1\\t1\\t2\\t2\\t20\\t20\\t96\\tRead\\n' > \"$2.tsv\"\n"
    )
    fake.chmod(0o755)
    log = tmp_path / "threads.txt"
    monkeypatch.setenv("THREADS_LOG", str(log))
    monkeypatch.setenv("PATH", str(tmp_path) + os.pathsep + os.environ["PATH"])
    monkeypatch.delenv("OMP_THREAD_LIMIT", raising=False)
    assert "Read" in doctwill.load_bytes("scan.png", scan(), ocr=True).content
    monkeypatch.setenv("OMP_THREAD_LIMIT", "4")
    assert "Read" in doctwill.load_bytes("other.png", scan("ORDER 5512"), ocr=True).content
    assert log.read_text().split() == ["1", "4"]


def test_tesseract_missing_is_one_sentence(monkeypatch, tmp_path):
    monkeypatch.setenv("PATH", str(tmp_path))
    with pytest.raises(OCRSettingError, match="Tesseract is not installed: install it"):
        doctwill.load_bytes("scan.png", scan(), ocr=True)


@pytest.fixture
def extras(monkeypatch):
    """Every provider's extra counts as installed: nothing here imports or calls a provider."""
    monkeypatch.setattr(setting, "_installed", lambda modules: True)


def test_every_hosted_provider_has_one_documented_default_model(no_keys, extras, monkeypatch):
    assert set(DEFAULT_MODELS) == {"openai", "anthropic", "vertex_anthropic", "gemini", "vertex_gemini"}
    for provider, (model, source) in DEFAULT_MODELS.items():
        assert model and source.startswith("https://"), provider
    assert doctwill.OCR("gemini", api_key="k").model == DEFAULT_MODELS["gemini"][0]
    monkeypatch.setenv("OPENAI_API_KEY", "k")
    agent, _, scope = resolve("openai:gpt-test-vision")
    assert (agent.provider, agent.model, scope) == ("openai", "gpt-test-vision", "auto")
    assert agent.picture_profile == "openai" and agent.markdown
    agent, _, _ = resolve("openai")
    assert agent.model == DEFAULT_MODELS["openai"][0]


def test_wrong_settings_say_what_to_do(no_keys, monkeypatch):
    installed = setting._installed
    monkeypatch.setattr(setting, "_installed", lambda modules: True)
    with pytest.raises(
        OCRSettingError, match="set ANTHROPIC_API_KEY or ANTHROPIC_AUTH_TOKEN, or pass api_key="
    ):
        doctwill.load_bytes("scan.png", scan(), ocr="anthropic")
    with pytest.raises(OCRSettingError, match="needs a model"):
        doctwill.OCR("openai-compatible", base_url="http://127.0.0.1:9/v1", api_key="k")
    with pytest.raises(OCRSettingError, match="needs base_url="):
        doctwill.OCR("openai-compatible", model="m", api_key="k")
    monkeypatch.setattr(setting, "_installed", installed)
    with pytest.raises(OCRSettingError, match="Unknown OCR provider 'azure-magic'"):
        doctwill.load_bytes("scan.png", scan(), ocr="azure-magic")
    with pytest.raises(OCRSettingError, match="scope must be one of auto, pages, pictures, all"):
        doctwill.OCR("tesseract", scope="everything")
    with pytest.raises(OCRSettingError, match="Tesseract has no model"):
        doctwill.OCR("tesseract", model="best")
    with pytest.raises(OCRSettingError, match="ocr must be True, a provider"):
        doctwill.Loader(ocr=42)
    # Only the token of Google needs a package of its own.
    monkeypatch.setattr(setting, "_installed", lambda modules: False)
    with pytest.raises(OCRSettingError, match=r"pip install 'doctwill\[vertex-gemini\]'"):
        doctwill.OCR("vertex-gemini", project="p")
    assert doctwill.OCR("vertex-gemini", project="p", api_key="a-token").agent().provider == "vertex_gemini"
    assert doctwill.OCR("openai", api_key="k").agent().provider == "openai"


def test_secrets_stay_out_of_the_setting_text(extras):
    chosen = doctwill.OCR(
        "openai-compatible", model="m", base_url="http://127.0.0.1:9/v1", api_key="secret-value"
    )
    assert "secret-value" not in repr(chosen) and "***" in repr(chosen)


def test_a_caller_recognizer_names_itself_and_its_limits():
    seen = []

    class Reader:
        provider = "acme_vision"
        model = "acme-7"
        picture_profile = "anthropic"
        markdown = False

        def recognize(self, picture, neighbors):
            seen.append(picture[:8])
            return {"text": "# INVOICE 78421", "confidence": 88.0}

    doc = doctwill.load_bytes("scan.png", scan(), ocr=Reader())
    (reading,) = doc.to_dict()["readings"]
    assert seen == [b"\x89PNG\r\n\x1a\n"]
    assert (reading["provider"], reading["model"], reading["status"]) == ("acme-vision", "acme-7", "read")
    assert reading["confidence"] == pytest.approx(0.88)
    # Plain answers stay plain: a leading # is text, not a heading.
    assert [b["kind"] for b in doc.blocks] == ["text"] and doc.content == "# INVOICE 78421"
