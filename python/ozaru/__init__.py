from ._annotate import (
    Arrow,
    Box,
    Highlight,
    Ink,
    Link,
    Note,
    Oval,
    Squiggly,
    StrikeOut,
    TextBox,
    Underline,
    delete_annotations,
    highlight,
    update_annotations,
)
from ._fields import (
    Button,
    CheckBox,
    Dropdown,
    ListBox,
    RadioGroup,
    SignatureField,
    TextField,
)
from ._compare import Comparison, FieldChange, InfoChange, PageComparison, TextChange, compare
from ._sanitize import SanitizeReport, sanitize
from ._compress import CompressReport, compress
from ._validate import ValidationIssue, ValidationReport, validate
from ._conformance import (
    ConformanceFailure,
    ConformanceReport,
    PdfaConversion,
    check_pdfa,
    check_pdfua,
    convert_to_pdfa,
)
from ._redact import Redaction, RedactionReport, SensitiveRedactionReport, redact, redact_sensitive, redact_text, replace_text
from ._draw import (
    Ellipse,
    Line,
    Picture,
    Polygon,
    Rect,
    RichText,
    Run,
    Shape,
    Text,
    TextArea,
    TextMeasure,
    markup,
    measure_text,
)
from ._fetch import fetch
from ._structured import extract_html, extract_json, extract_xml
from .ozaru import *
from .ozaru import __doc__
from ._verify_redaction import RedactionFinding, RedactionVerification, verify_redaction
from ._redaction_report import redaction_report as redaction_report
