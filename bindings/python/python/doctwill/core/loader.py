"""Loader import used by applications migrating to DocTwill."""

from .._native import Loader
from ..compat import UnifiedDocumentLoader

__all__ = ["Loader", "UnifiedDocumentLoader"]
