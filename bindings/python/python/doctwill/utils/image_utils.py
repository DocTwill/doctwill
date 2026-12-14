# Adapted from doc2mark 0.10.0. See DOC2MARK-LICENSE.txt.
"""Shared image format detection and conversion utilities.

Provides format detection via magic bytes and conversion to common formats (PNG)
for use across OCR providers and document processing pipelines.
"""

import logging

logger = logging.getLogger(__name__)

# Format string constants
FORMAT_PNG = "png"
FORMAT_JPEG = "jpeg"
FORMAT_GIF = "gif"
FORMAT_WEBP = "webp"
FORMAT_TIFF = "tiff"
FORMAT_BMP = "bmp"
FORMAT_ICO = "ico"
FORMAT_EMF = "emf"
FORMAT_WMF = "wmf"
FORMAT_HEIC = "heic"
FORMAT_HEIF = "heif"
FORMAT_AVIF = "avif"
FORMAT_UNKNOWN = "unknown"

# Formats that PIL/Pillow can open natively (cross-platform)
PIL_SUPPORTED_FORMATS = {
    FORMAT_PNG,
    FORMAT_JPEG,
    FORMAT_GIF,
    FORMAT_WEBP,
    FORMAT_TIFF,
    FORMAT_BMP,
    FORMAT_ICO,
}

# Formats that require special handling (platform-dependent or need extra libs)
VECTOR_FORMATS = {FORMAT_EMF, FORMAT_WMF}

FORMAT_TO_MIME = {
    FORMAT_PNG: "image/png",
    FORMAT_JPEG: "image/jpeg",
    FORMAT_GIF: "image/gif",
    FORMAT_WEBP: "image/webp",
    FORMAT_TIFF: "image/tiff",
    FORMAT_BMP: "image/bmp",
    FORMAT_ICO: "image/x-icon",
    FORMAT_EMF: "image/emf",
    FORMAT_WMF: "image/wmf",
    FORMAT_HEIC: "image/heic",
    FORMAT_HEIF: "image/heif",
    FORMAT_AVIF: "image/avif",
}


def detect_image_format(image_data: bytes) -> str:
    """Detect image format from binary data using magic bytes.

    Args:
        image_data: Raw image bytes

    Returns:
        Format string: 'png', 'jpeg', 'gif', 'webp', 'tiff', 'bmp',
                       'ico', 'emf', 'wmf', 'heic', 'heif', 'avif', or 'unknown'
    """
    if len(image_data) < 12:
        return FORMAT_UNKNOWN

    if image_data[:8] == b"\x89PNG\r\n\x1a\n":
        return FORMAT_PNG
    if image_data[:2] == b"\xff\xd8":
        return FORMAT_JPEG
    if image_data[:6] in (b"GIF87a", b"GIF89a"):
        return FORMAT_GIF
    if image_data[:4] == b"RIFF" and image_data[8:12] == b"WEBP":
        return FORMAT_WEBP
    if image_data[:4] in (b"II*\x00", b"MM\x00*"):
        return FORMAT_TIFF
    if image_data[:2] == b"BM":
        return FORMAT_BMP
    if image_data[:4] == b"\x00\x00\x01\x00":
        return FORMAT_ICO

    # HEIC / HEIF / AVIF: ISO Base Media File Format — ftyp box at offset 4
    # Box size (4 bytes) + 'ftyp' (4 bytes) + major brand (4 bytes)
    if len(image_data) >= 12 and image_data[4:8] == b"ftyp":
        brand = image_data[8:12]
        if brand in (b"heic", b"heix", b"heim", b"hevx"):
            return FORMAT_HEIC
        if brand in (b"heif", b"mif1", b"msf1"):
            return FORMAT_HEIF
        if brand in (b"avif", b"avis"):
            return FORMAT_AVIF

    # EMF: starts with 0x01000000 and has ' EMF' signature at offset 40
    if len(image_data) > 44 and image_data[:4] == b"\x01\x00\x00\x00" and image_data[40:44] == b" EMF":
        return FORMAT_EMF

    # WMF: Aldus placeable metafile header
    if image_data[:4] == b"\xd7\xcd\xc6\x9a":
        return FORMAT_WMF
    # WMF: standard header (type 1 or 2, header size 9, version 0x0100 or 0x0300)
    if len(image_data) >= 6:
        wmf_type = int.from_bytes(image_data[:2], "little")
        wmf_header_size = int.from_bytes(image_data[2:4], "little")
        wmf_version = int.from_bytes(image_data[4:6], "little")
        if wmf_type in (1, 2) and wmf_header_size == 9 and wmf_version in (0x0100, 0x0300):
            return FORMAT_WMF

    return FORMAT_UNKNOWN
