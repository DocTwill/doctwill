"""The token of Google for Vertex AI. Python fetches it with google-auth and hands it to the agent in Rust."""

from datetime import timezone

from .setting import OCRSettingError

SCOPE = "https://www.googleapis.com/auth/cloud-platform"


def fetcher(provider, credentials=None):
    """A function that gives a token, the time at which it runs out, and the projects of the credentials.

    Without credentials of the caller it takes those of this machine when the first picture goes out. The agent asks again
    before a token runs out, and when a server has refused one.
    """
    kept = [credentials, None]
    label = provider.replace("_", "-")

    def token():
        try:
            import google.auth
            from google.auth.exceptions import GoogleAuthError
            from google.auth.transport.requests import Request
        except ImportError:
            raise OCRSettingError(
                f"OCR with {label} signs in at Google and needs its extra: pip install 'doctwill[{label}]'."
            ) from None
        try:
            if kept[0] is None:
                kept[:] = google.auth.default(scopes=[SCOPE])
            current = kept[0]
            if getattr(current, "requires_scopes", False):
                current = kept[0] = current.with_scopes([SCOPE])
            current.refresh(Request())
        except GoogleAuthError as error:
            raise OCRSettingError(
                f"Google gives no token for OCR with {label} ({type(error).__name__}): sign in with "
                "`gcloud auth application-default login`, or pass credentials= or a token as api_key=."
            ) from error
        until = current.expiry and current.expiry.replace(tzinfo=timezone.utc).timestamp()
        return current.token, until, kept[1], getattr(current, "quota_project_id", None)

    return token
