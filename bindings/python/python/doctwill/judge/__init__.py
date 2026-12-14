# Adapted from doc2mark 0.10.0. See DOC2MARK-LICENSE.txt.
"""Optional TypeSafe judge hooks for legibility, boilerplate and OCR refusals."""

import logging
import os
from collections.abc import Callable
from typing import Any

from doctwill.judge.typesafe import DEFAULT_HOOKS, HOOKS, TypeSafeJudge

logger = logging.getLogger(__name__)

#: Environment variable selecting the judge when none is passed (``typesafe`` or ``none``).
JUDGE_ENV = "DOCTWILL_JUDGE"
#: The hook attributes a judge object may have.
HOOK_ATTRIBUTES = ("legibility_judge", "boilerplate_judge", "non_content_judge")
_OFF = {"", "none", "off", "false", "0", "no"}


def resolve_judge(judge: Any = None) -> Any:
    """The judge object for a ``judge`` setting, or None.

    ``None`` reads ``$DOCTWILL_JUDGE`` (an unknown value there is ignored with a warning);
    ``"none"`` is no judge; ``"typesafe"`` creates a :class:`TypeSafeJudge`; any other
    object is returned as it is. An unknown name raises ``ValueError``.
    """
    from_env = judge is None
    if from_env:
        judge = os.environ.get(JUDGE_ENV, "").strip()
    if isinstance(judge, str):
        name = judge.strip().lower()
        if name in _OFF:
            return None
        if name == "typesafe":
            return TypeSafeJudge()
        if from_env:
            logger.warning(
                f"{JUDGE_ENV}={judge!r} is not a known judge ('typesafe' or 'none'); no judge is used"
            )
            return None
        raise ValueError(f"Unknown judge {judge!r}: expected 'typesafe', 'none' or a judge object")
    return judge


def judge_hooks(judge: Any) -> dict[str, Callable[..., float | None] | None]:
    """The hook callables of a judge object, by attribute name (None where it has none)."""
    hooks = {}
    for name in HOOK_ATTRIBUTES:
        hook = getattr(judge, name, None) if judge is not None else None
        hooks[name] = hook if callable(hook) else None
    return hooks


__all__ = [
    "DEFAULT_HOOKS",
    "HOOKS",
    "HOOK_ATTRIBUTES",
    "JUDGE_ENV",
    "TypeSafeJudge",
    "judge_hooks",
    "resolve_judge",
]
