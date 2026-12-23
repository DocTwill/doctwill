# Adapted from doc2mark 0.10.0. See DOC2MARK-LICENSE.txt.
from dataclasses import dataclass, field
from enum import Enum
from typing import Any

from doctwill._native import DocumentError as ProcessingError
from doctwill._native import UnsupportedFormatError

__all__ = ["ConversionError", "DocumentFormat", "OutputFormat", "ProcessingError", "UnsupportedFormatError"]


class DocumentFormat(Enum):
    """Format names in native metadata and the file extensions the loader recognizes."""

    # Office formats
    XLSM = "xlsm"
    ODS = "ods"
    ODT = "odt"
    ODP = "odp"
    DOCX = "docx"
    XLSX = "xlsx"
    PPTX = "pptx"

    # Power BI reports and semantic models
    PBIX = "pbix"
    PBIT = "pbit"
    PBIP = "pbip"
    PBIR = "pbir"
    BIM = "bim"
    TMDL = "tmdl"

    # Legacy formats
    DOC = "doc"
    XLS = "xls"
    PPT = "ppt"
    RTF = "rtf"
    PPS = "pps"

    # Workbooks of other programs
    SLK = "slk"
    DIF = "dif"
    GNUMERIC = "gnumeric"

    DXF = "dxf"
    DWG = "dwg"

    # PDF
    PDF = "pdf"

    # Text/Data formats
    TXT = "txt"
    CSV = "csv"
    TSV = "tsv"
    JSON = "json"
    JSONL = "jsonl"

    # Markup formats
    HTML = "html"
    XML = "xml"
    MARKDOWN = "md"

    # Email formats
    EML = "eml"

    # Image formats
    PNG = "png"
    JPG = "jpg"
    JPEG = "jpeg"
    WEBP = "webp"
    TIFF = "tiff"
    TIF = "tif"
    BMP = "bmp"
    GIF = "gif"
    HEIC = "heic"
    HEIF = "heif"
    AVIF = "avif"
    DIB = "dib"
    ICO = "ico"
    PNM = "pnm"
    TGA = "tga"
    PCX = "pcx"
    PSD = "psd"
    PICT = "pict"
    EPS = "eps"
    JP2 = "jp2"
    JXL = "jxl"
    JXR = "jxr"
    EMF = "emf"
    WMF = "wmf"
    SVG = "svg"
    SGI = "sgi"
    RAS = "ras"
    XBM = "xbm"
    XPM = "xpm"
    XWD = "xwd"
    WBMP = "wbmp"
    QOI = "qoi"
    HDR = "hdr"
    EXR = "exr"
    DPX = "dpx"
    CIN = "cin"
    FITS = "fits"
    DDS = "dds"
    IFF = "iff"
    GEM = "gem"
    PIX = "pix"
    PGX = "pgx"
    PIC = "pic"
    PCD = "pcd"
    CALS = "cals"
    JBIG2 = "jbig2"
    DCM = "dcm"

    # Additional filename extensions. Native metadata uses the canonical name,
    # for example "dxf" for a .dxfb file and "html" for an .xhtml file.
    TEXT = "text"
    LOG = "log"
    MARKDOWN_LONG = "markdown"
    NDJSON = "ndjson"
    DXFB = "dxfb"
    HTM = "htm"
    XHTML = "xhtml"
    PPM = "ppm"
    PGM = "pgm"
    PBM = "pbm"
    PAM = "pam"
    PCT = "pct"
    J2K = "j2k"
    J2C = "j2c"
    JPF = "jpf"
    WDP = "wdp"
    HDP = "hdp"
    EPSI = "epsi"
    EPT = "ept"
    EMZ = "emz"
    WMZ = "wmz"
    SVGZ = "svgz"
    CUR = "cur"
    JPE = "jpe"
    JFIF = "jfif"
    MPO = "mpo"
    JLS = "jls"
    APNG = "apng"
    MNG = "mng"
    JNG = "jng"
    PFM = "pfm"
    PHM = "phm"
    DCX = "dcx"
    PSB = "psb"
    FTS = "fts"
    ILBM = "ilbm"
    LBM = "lbm"
    JB2 = "jb2"
    DICOM = "dicom"
    DOT = "dot"
    SYLK = "sylk"
    POT = "pot"
    DOCM = "docm"
    DOTX = "dotx"
    DOTM = "dotm"
    PPTM = "pptm"
    POTX = "potx"
    POTM = "potm"
    PPSX = "ppsx"
    PPSM = "ppsm"

    # Templates, add-ins, master documents and flat XML files. Native metadata has the name of the
    # format that they hold, for example "xlsx" for a .xltx file.
    XLTX = "xltx"
    XLTM = "xltm"
    XLAM = "xlam"
    XLT = "xlt"
    XLA = "xla"
    PPA = "ppa"
    OTT = "ott"
    ODM = "odm"
    OTH = "oth"
    OTS = "ots"
    OTP = "otp"
    FODT = "fodt"
    FODS = "fods"
    FODP = "fodp"


class OutputFormat(Enum):
    """Output choices for UnifiedDocumentLoader (Markdown, JSON or text)."""

    MARKDOWN = "markdown"
    JSON = "json"
    TEXT = "text"


class ConversionError(ProcessingError):
    """A local conversion failed."""


def __getattr__(name):
    if name == "ProcessedDocument":
        from doctwill.compat import ProcessedDocument

        return ProcessedDocument
    raise AttributeError(name)


@dataclass
class DocumentMetadata:
    """Metadata for a processed document."""

    filename: str
    format: DocumentFormat
    size_bytes: int
    page_count: int | None = None
    word_count: int | None = None
    language: str | None = None
    creation_date: str | None = None
    modification_date: str | None = None
    author: str | None = None
    title: str | None = None
    # Additional fields for specific formats
    sheet_names: list[str] | None = None  # For XLSX
    slide_count: int | None = None  # For PPTX
    line_count: int | None = None  # For text files
    header_count: int | None = None  # For markdown
    link_count: int | None = None  # For HTML/markdown
    image_count: int | None = None  # For documents with images
    total_cells: int | None = None  # For XLSX
    encoding: str | None = None  # For text files
    delimiter: str | None = None  # For CSV/TSV
    record_count: int | None = None  # For JSONL
    row_count: int | None = None  # For CSV
    column_count: int | None = None  # For CSV
    element_count: int | None = None  # For XML
    root_tag: str | None = None  # For XML
    frontmatter: dict[str, Any] | None = None  # For markdown
    data_type: str | None = None  # For JSON
    item_count: int | None = None  # For JSON
    extra: dict[str, Any] = field(default_factory=dict)  # For any additional metadata
