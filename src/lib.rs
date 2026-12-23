use pyo3::prelude::*;

pyo3::create_exception!(
    ozaru,
    PasswordError,
    pyo3::exceptions::PyValueError,
    "Raised when a PDF needs a password, or the password given is incorrect."
);

pyo3::create_exception!(
    ozaru,
    PageWarning,
    pyo3::exceptions::PyUserWarning,
    "Warns that the text or the images of one page could not be extracted."
);

#[pymodule]
mod ozaru {
    #[pymodule_export]
    use super::PageWarning;
    #[pymodule_export]
    use super::PasswordError;

    use ozaru_engine::base::ErrorKind as EngineError;
    use ozaru_engine::base::{Diagnostics, Limits, deadline};
    use ozaru_engine::compare::{CompareOptions, PageStatus, compare_documents, diff_image};
    use ozaru_engine::content::TextRenderingMode;
    use ozaru_engine::crypto::Hash;
    use ozaru_engine::document::{
        Annotation as EngineAnnotation, Bookmark as EngineBookmark, Date, FieldKind, FieldValue,
        FormField as EngineField, Info, Layer as EngineLayer, Link, Page, Rectangle, TagElement,
        TagNode, Visibility, Xmp, encode_pdf_doc, read_catalog, read_layers, read_tags, read_xmp,
        set_visibility,
    };
    use ozaru_engine::drawings::{DrawItem, document_drawings};
    use ozaru_engine::fonts::{StandardFont, document_fonts};
    use ozaru_engine::images::{ImageFormat, document_image_placements, document_images};
    use ozaru_engine::render::{
        PictureFormat, PictureOptions, RenderOptions, render_page as draw_page,
    };
    use ozaru_engine::signatures::{
        Certificate as EngineCertificate, KeyError as EngineKeyError, Name as CertificateName,
        Revocation, Signature as EngineSignature, ValidationData, ocsp_request, read_key_file,
        read_signatures, read_validation_data, revocation_pairs, revocation_status,
        verify_signature_with,
    };
    use ozaru_engine::text::{
        PageProblem, RegionKind, TableStrategy, TextBlock, document_blocks,
        document_blocks_colored, document_markdown, document_structure, document_tables,
        document_text, document_trace, element_text, line_text, page_search, page_spans, page_tree,
        table_markdown, tag_texts, text_between, text_in_rectangle,
    };
    use ozaru_engine::writer::{
        Algorithm, Align, AnnotationChanges, AnnotationFilter, AnnotationShape, Canvas, CjkFont,
        CleanReport, Editor, EmbeddedFont, EmbeddedImage, Encryption, FontReport, GraphicsMode,
        ImageMode, ImageOptions, ImageReport, ImagesToPdf, LineCap, LineJoin, LinkTarget,
        MarkupKind, NewAnnotation, NewAttachment, NewButton, NewField, NewFieldKind, Orientation,
        PageLabel, PageSize, RANDOM_BYTES, RedactArea, RedactOptions, SanitizeOptions, SaveOptions,
        SignError, SignatureOptions, TagChanges, TimestampOptions,
        add_validation_data as store_validation_data, fill_field,
        images_to_pdf as engine_images_to_pdf, sign_document_stamped, text_width,
        timestamp_document, wrap as wrap_lines, wrap_rich,
    };
    use ozaru_engine::xref::Resolver;
    use ozaru_engine::{Document, OpenOptions};
    use pyo3::exceptions::{
        PyFileNotFoundError, PyIndexError, PyIsADirectoryError, PyNotADirectoryError, PyOSError,
        PyPermissionError, PyTimeoutError, PyValueError,
    };
    use pyo3::prelude::*;
    use pyo3::types::{PyBool, PyBytes, PyDict, PyList, PyString, PyTuple};
    use std::collections::HashMap;
    use std::io::ErrorKind;
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex, Once, OnceLock, PoisonError};
    use std::time::Duration;
    use std::{fs, io, panic, thread};

    const STACK_SIZE: usize = 8 * 1024 * 1024;

    // The name of the threads that read PDFs, whose panics are handled.
    const WORKER: &str = "ozaru-reader";

    // errno values shared by Linux, macOS and Windows, as in Python's errno module.
    const ENOENT: i32 = 2;
    const EACCES: i32 = 13;
    const ENOTDIR: i32 = 20;
    const EISDIR: i32 = 21;

    // Maps a file error to the exception Python's open() would raise, with errno and filename.
    fn file_error(error: io::Error, path: &Path) -> PyErr {
        io_error(error, path, "read")
    }

    // The same for a file that `action`, such as "write", failed on.
    fn io_error(error: io::Error, path: &Path, action: &str) -> PyErr {
        let filename = path.to_string_lossy().into_owned();
        match error.kind() {
            ErrorKind::NotFound => {
                PyFileNotFoundError::new_err((ENOENT, "No such file or directory", filename))
            }
            ErrorKind::PermissionDenied => {
                PyPermissionError::new_err((EACCES, "Permission denied", filename))
            }
            ErrorKind::IsADirectory => is_a_directory(path),
            ErrorKind::NotADirectory => {
                PyNotADirectoryError::new_err((ENOTDIR, "Not a directory", filename))
            }
            ErrorKind::InvalidInput if path.as_os_str().as_encoded_bytes().contains(&0) => {
                PyValueError::new_err("The path contains a null byte")
            }
            _ => PyOSError::new_err(format!("Could not {action} {}: {error}", path.display())),
        }
    }

    fn is_a_directory(path: &Path) -> PyErr {
        PyIsADirectoryError::new_err((
            EISDIR,
            "Is a directory",
            path.to_string_lossy().into_owned(),
        ))
    }

    // Reads the whole file, so file errors are ours to report.
    fn read_file(path: &Path) -> PyResult<Arc<Vec<u8>>> {
        // Windows reports a directory as "access denied", so check for it first.
        if fs::metadata(path)
            .map_err(|e| file_error(e, path))?
            .is_dir()
        {
            return Err(is_a_directory(path));
        }
        fs::read(path)
            .map(Arc::new)
            .map_err(|e| file_error(e, path))
    }

    // Where a PDF comes from: a file on disk, or bytes already in memory (given
    // as bytes or as a file-like object).
    enum Source {
        Path(PathBuf),
        Data(Arc<Vec<u8>>),
    }

    // The same PDF again, for a second read: a path or the bytes.
    fn clone_source(source: &Source) -> Source {
        match source {
            Source::Path(path) => Source::Path(path.clone()),
            Source::Data(data) => Source::Data(Arc::clone(data)),
        }
    }

    impl Source {
        // The bytes of the PDF. A file is read here, so callers can do it
        // without holding the interpreter.
        fn load(&self) -> PyResult<Arc<Vec<u8>>> {
            match self {
                Source::Path(path) => read_file(path),
                Source::Data(data) => Ok(Arc::clone(data)),
            }
        }

        // The name of the file, if it has one.
        fn name(&self) -> Option<&Path> {
            match self {
                Source::Path(path) => Some(path),
                Source::Data(_) => None,
            }
        }

        // What to call it in a message.
        fn label(&self) -> String {
            match self {
                Source::Path(path) => path.display().to_string(),
                Source::Data(_) => "the PDF from memory".to_string(),
            }
        }
    }

    impl<'a, 'py> FromPyObject<'a, 'py> for Source {
        type Error = PyErr;

        fn extract(object: Borrowed<'a, 'py, PyAny>) -> PyResult<Self> {
            let py = object.py();
            if let Ok(bytes) = object.cast::<PyBytes>() {
                return Ok(Source::Data(Arc::new(bytes.as_bytes().to_vec())));
            }
            if let Ok(text) = object.cast::<PyString>() {
                let text = text.to_str()?;
                let start = text.get(..8).unwrap_or(text).to_ascii_lowercase();
                if start.starts_with("http://") || start.starts_with("https://") {
                    return Err(pyo3::exceptions::PyTypeError::new_err(
                        "ozaru doesn't download URLs by itself: pass ozaru.fetch(url)",
                    ));
                }
                return Ok(Source::Path(PathBuf::from(text)));
            }
            // A bytearray, a memoryview or any other buffer.
            if object.is_instance_of::<pyo3::types::PyByteArray>()
                || object.is_instance_of::<pyo3::types::PyMemoryView>()
            {
                let bytes = py.import("builtins")?.getattr("bytes")?.call1((object,))?;
                let data = bytes.cast::<PyBytes>()?.as_bytes().to_vec();
                return Ok(Source::Data(Arc::new(data)));
            }
            // A file-like object, opened in binary mode: not a path.
            if object.hasattr("read")? && !object.hasattr("__fspath__")? {
                let read = object.call_method0("read")?;
                return match read.cast::<PyBytes>() {
                    Ok(bytes) => Ok(Source::Data(Arc::new(bytes.as_bytes().to_vec()))),
                    Err(_) => Err(PyValueError::new_err(
                        "The file must be opened in binary mode: use open(path, \"rb\")",
                    )),
                };
            }
            object.extract::<PathBuf>().map(Source::Path).map_err(|_| {
                pyo3::exceptions::PyTypeError::new_err(
                    "Expected a path, bytes, or a file opened in binary mode",
                )
            })
        }
    }

    // The limits set with `set_limits`, and the time each operation has.
    static LIMITS: Mutex<Option<(Limits, Option<Duration>)>> = Mutex::new(None);

    fn configured() -> (Limits, Option<Duration>) {
        let set = LIMITS.lock().unwrap_or_else(PoisonError::into_inner);
        set.unwrap_or_else(|| (Limits::default(), None))
    }

    // Does the work of a call without holding the interpreter, and stops it
    // after the time `set_limits` gave.
    fn work<T: Send>(py: Python<'_>, job: impl FnOnce() -> T + Send) -> PyResult<T> {
        let timeout = configured().1;
        py.detach(move || deadline::run(timeout, job)).map_err(|_| {
            PyTimeoutError::new_err("The PDF took longer than the time set with set_limits")
        })
    }

    /// Set the limits of everything ozaru reads after this call, in every
    /// thread. What isn't given goes back to its default, so `set_limits()`
    /// undoes an earlier call.
    ///
    /// - `timeout`: seconds each call has; past them it raises `TimeoutError`.
    ///   By default there is no limit.
    /// - `max_image_pixels`: pixels of an image of a PDF (150 million).
    /// - `max_stream_bytes`: bytes one stream can decode to, also the size of a
    ///   drawn page (256 MiB).
    /// - `max_expansion`: bytes the streams of a document can decode to beyond
    ///   a hundred times their size (1 GiB).
    /// - `max_pages`: pages of a document (1,000,000).
    #[pyfunction]
    #[pyo3(signature = (*, timeout=None, max_image_pixels=None, max_stream_bytes=None, max_expansion=None, max_pages=None))]
    fn set_limits(
        timeout: Option<f64>,
        max_image_pixels: Option<usize>,
        max_stream_bytes: Option<usize>,
        max_expansion: Option<usize>,
        max_pages: Option<usize>,
    ) -> PyResult<()> {
        let timeout = timeout
            .map(|seconds| {
                Duration::try_from_secs_f64(seconds)
                    .ok()
                    .filter(|timeout| !timeout.is_zero())
                    .ok_or_else(|| PyValueError::new_err("timeout must be a positive number"))
            })
            .transpose()?;
        let mut limits = Limits::default();
        limits.max_image_pixels = max_image_pixels.unwrap_or(limits.max_image_pixels);
        limits.max_decoded_length = max_stream_bytes.unwrap_or(limits.max_decoded_length);
        limits.max_expansion = max_expansion.unwrap_or(limits.max_expansion);
        limits.max_pages = max_pages.unwrap_or(limits.max_pages);
        *LIMITS.lock().unwrap_or_else(PoisonError::into_inner) = Some((limits, timeout));
        Ok(())
    }

    // Writes the whole file, replacing it if it exists.
    fn write_file(path: &Path, data: &[u8]) -> PyResult<()> {
        if path.is_dir() {
            return Err(is_a_directory(path));
        }
        // Nothing is written once the time is over.
        deadline::check();
        fs::write(path, data).map_err(|e| io_error(e, path, "write"))
    }

    const PROTECTED: &str =
        "The PDF is protected with a password: pass it with the password argument";
    const WRONG_PASSWORD: &str = "The password is incorrect";

    fn password_error(message: &str) -> PyErr {
        PasswordError::new_err(message.to_string())
    }

    // SASLprep (RFC 4013), which revisions 5 and 6 of PDF encryption apply to
    // passwords before encoding them in UTF-8: special spaces become spaces,
    // invisible characters go, and NFKC normalization turns, for example, the
    // Roman numeral Ⅸ into IX. `None` if the password has a character the profile
    // prohibits. It uses Python's own Unicode tables.
    const SASLPREP: &std::ffi::CStr = cr#"
import stringprep
import unicodedata

PROHIBITED = (
    stringprep.in_table_c12, stringprep.in_table_c21_c22, stringprep.in_table_c3,
    stringprep.in_table_c4, stringprep.in_table_c5, stringprep.in_table_c6,
    stringprep.in_table_c7, stringprep.in_table_c8, stringprep.in_table_c9,
)

def saslprep(text):
    text = "".join(
        " " if stringprep.in_table_c12(c) else c
        for c in text
        if not stringprep.in_table_b1(c)
    )
    text = unicodedata.normalize("NFKC", text)
    if any(test(c) for c in text for test in PROHIBITED):
        return None
    if any(stringprep.in_table_d1(c) for c in text):
        if any(stringprep.in_table_d2(c) for c in text):
            return None
        if not (stringprep.in_table_d1(text[0]) and stringprep.in_table_d1(text[-1])):
            return None
    return text
"#;

    // `password` with each accented letter as one character, however it was
    // typed.
    fn composed(py: Python<'_>, password: &str) -> PyResult<String> {
        py.import("unicodedata")?
            .call_method1("normalize", ("NFC", password))?
            .extract()
    }

    // The bytes to try for `password`, most likely first: its UTF-8 as given,
    // after SASLprep for revisions 5 and 6, and in Latin-1 and PDFDocEncoding
    // for revisions 2 to 4.
    fn password_candidates(
        py: Python<'_>,
        password: Option<String>,
    ) -> PyResult<Option<Vec<Vec<u8>>>> {
        let Some(password) = password else {
            return Ok(None);
        };
        let mut candidates = vec![password.as_bytes().to_vec()];
        let legacy = encode_pdf_doc(&composed(py, &password)?);
        let module = PyModule::from_code(py, SASLPREP, c"saslprep.py", c"ozaru_saslprep")?;
        let prepared: Option<String> = module.call_method1("saslprep", (&password,))?.extract()?;
        if let Some(prepared) = prepared {
            candidates.push(prepared.into_bytes());
        }
        let latin_1: Option<Vec<u8>> = password
            .chars()
            .map(|c| u8::try_from(u32::from(c)).ok())
            .collect();
        candidates.extend(latin_1);
        candidates.extend(legacy);
        let mut unique: Vec<Vec<u8>> = Vec::new();
        for candidate in candidates {
            if !unique.contains(&candidate) {
                unique.push(candidate);
            }
        }
        Ok(Some(unique))
    }

    // Opens the file with the engine. Without a password, encrypted files are
    // opened locked, so their pages can usually be counted anyway. `protected` is
    // the message for files whose page tree is encrypted too.
    fn open_document<'a>(
        data: &'a [u8],
        password: Option<&[Vec<u8>]>,
        protected: &str,
    ) -> PyResult<Document<'a>> {
        let error = match password {
            None => match Document::open_with(
                data,
                OpenOptions {
                    limits: configured().0,
                    ..OpenOptions::default()
                },
            ) {
                Ok(document) => return Ok(document),
                Err(error) => error,
            },
            Some(password) => {
                let mut last = None;
                for candidate in password {
                    let options = OpenOptions {
                        password: Some(candidate),
                        limits: configured().0,
                    };
                    match Document::open_with(data, options) {
                        Ok(document) => return Ok(document),
                        Err(error) => last = Some(error),
                    }
                }
                let error = last.expect("there is always a candidate");
                if error.kind() == EngineError::PasswordRequired {
                    return Err(password_error(WRONG_PASSWORD));
                }
                error
            }
        };
        let message = match error.kind() {
            EngineError::PasswordRequired => return Err(password_error(protected)),
            // The file has PDF objects, but not a usable page tree.
            EngineError::MissingCatalog
            | EngineError::InvalidPageTree
            | EngineError::LimitExceeded(_) => {
                format!("Could not read the PDF: the file may be damaged ({error})")
            }
            _ => format!("Could not open the PDF: {error}"),
        };
        Err(PyValueError::new_err(message))
    }

    fn count_pages(data: &[u8], password: Option<&[Vec<u8>]>) -> PyResult<usize> {
        let message = "Could not count the pages: the PDF is protected with a password: \
                       pass it with the password argument";
        Ok(open_document(data, password, message)?.page_count())
    }

    // The information dictionary, read with the engine. Only the objects are
    // loaded, not the page tree, so a file whose pages are damaged still gives
    // its information. A file that needs a password is an error: its information
    // is encrypted.
    fn read_info(
        data: &[u8],
        password: Option<&[Vec<u8>]>,
    ) -> PyResult<(Option<Info>, Option<Xmp>)> {
        let limits = configured().0;
        let mut resolver = Resolver::open(data, limits)
            .map_err(|e| PyValueError::new_err(format!("Could not open the PDF: {e}")))?;
        if resolver.needs_password() {
            let Some(password) = password else {
                return Err(password_error(PROTECTED));
            };
            let unlocked = password.iter().any(|candidate| resolver.unlock(candidate));
            if !unlocked {
                return Err(password_error(WRONG_PASSWORD));
            }
        }
        let mut diagnostics = Diagnostics::new(limits.max_diagnostics);
        let info = ozaru_engine::document::read_info(&mut resolver, &mut diagnostics);
        // The XMP packet is in the catalog: a file whose catalog is damaged
        // still gives its information dictionary.
        let xmp = read_catalog(&mut resolver, &mut diagnostics)
            .ok()
            .and_then(|catalog| read_xmp(&mut resolver, catalog.dictionary()));
        Ok((info, xmp))
    }

    /// The document information of a PDF: its title, author and dates.
    ///
    /// Each attribute is `None` when the PDF doesn't have it.
    #[pyclass(frozen, module = "ozaru")]
    struct Metadata {
        #[pyo3(get)]
        title: Option<String>,
        #[pyo3(get)]
        author: Option<String>,
        #[pyo3(get)]
        subject: Option<String>,
        #[pyo3(get)]
        keywords: Option<String>,
        #[pyo3(get)]
        creator: Option<String>,
        #[pyo3(get)]
        producer: Option<String>,
        #[pyo3(get)]
        creation_date: Option<Py<PyAny>>,
        #[pyo3(get)]
        modification_date: Option<Py<PyAny>>,
        #[pyo3(get)]
        xmp: Option<String>,
    }

    #[pymethods]
    impl Metadata {
        // Equal when every attribute is, and hashable, so it can be a dictionary
        // key or go in a set.
        fn __eq__(&self, other: &Bound<'_, PyAny>) -> PyResult<bool> {
            let py = other.py();
            match other.cast::<Self>() {
                Ok(other) => self.fields(py)?.eq(other.get().fields(py)?),
                Err(_) => Ok(false),
            }
        }

        fn __hash__(&self, py: Python<'_>) -> PyResult<isize> {
            self.fields(py)?.hash()
        }

        fn __repr__(&self, py: Python<'_>) -> PyResult<String> {
            let repr = |value: Option<Bound<'_, PyAny>>| -> PyResult<String> {
                match value {
                    Some(value) => Ok(value.repr()?.to_string()),
                    None => Ok("None".to_string()),
                }
            };
            let text = |value: &Option<String>| {
                repr(value.as_ref().map(|v| PyString::new(py, v).into_any()))
            };
            let date = |value: &Option<Py<PyAny>>| repr(value.as_ref().map(|v| v.bind(py).clone()));
            Ok(format!(
                "Metadata(title={}, author={}, subject={}, keywords={}, creator={}, \
                 producer={}, creation_date={}, modification_date={})",
                text(&self.title)?,
                text(&self.author)?,
                text(&self.subject)?,
                text(&self.keywords)?,
                text(&self.creator)?,
                text(&self.producer)?,
                date(&self.creation_date)?,
                date(&self.modification_date)?,
            ))
        }
    }

    /// The size and rotation of one page of a PDF.
    ///
    /// Sizes are in points, 1/72 of an inch, as in every PDF.
    #[pyclass(frozen, module = "ozaru")]
    struct PageInfo {
        #[pyo3(get)]
        number: usize,
        #[pyo3(get)]
        width: f64,
        #[pyo3(get)]
        height: f64,
        #[pyo3(get)]
        rotation: u16,
        #[pyo3(get)]
        media_box: (f64, f64, f64, f64),
        #[pyo3(get)]
        crop_box: (f64, f64, f64, f64),
    }

    #[pymethods]
    impl PageInfo {
        fn __eq__(&self, other: &Bound<'_, PyAny>) -> PyResult<bool> {
            let py = other.py();
            match other.cast::<Self>() {
                Ok(other) => self.fields(py)?.eq(other.get().fields(py)?),
                Err(_) => Ok(false),
            }
        }

        fn __hash__(&self, py: Python<'_>) -> PyResult<isize> {
            self.fields(py)?.hash()
        }

        fn __repr__(&self) -> String {
            format!(
                "PageInfo(number={}, width={:?}, height={:?}, rotation={})",
                self.number, self.width, self.height, self.rotation
            )
        }
    }

    /// A word of a PDF, and where it is on its page.
    ///
    /// The box is in points, 1/72 of an inch, from the top left corner of the
    /// visible area of the page, before the page is rotated: `x0` and `x1` go
    /// right, and `y0` and `y1` go down.
    #[pyclass(frozen, module = "ozaru")]
    struct Word {
        #[pyo3(get)]
        page: usize,
        #[pyo3(get)]
        block: usize,
        #[pyo3(get)]
        line: usize,
        #[pyo3(get)]
        text: String,
        #[pyo3(get)]
        x0: f64,
        #[pyo3(get)]
        y0: f64,
        #[pyo3(get)]
        x1: f64,
        #[pyo3(get)]
        y1: f64,
    }

    #[pymethods]
    impl Word {
        /// The box as a tuple: `(x0, y0, x1, y1)`.
        #[getter]
        fn bbox(&self) -> (f64, f64, f64, f64) {
            (self.x0, self.y0, self.x1, self.y1)
        }

        fn __eq__(&self, other: &Bound<'_, PyAny>) -> PyResult<bool> {
            let py = other.py();
            match other.cast::<Self>() {
                Ok(other) => self.fields(py)?.eq(other.get().fields(py)?),
                Err(_) => Ok(false),
            }
        }

        fn __hash__(&self, py: Python<'_>) -> PyResult<isize> {
            self.fields(py)?.hash()
        }

        fn __repr__(&self, py: Python<'_>) -> PyResult<String> {
            let text = PyString::new(py, &self.text).repr()?;
            Ok(format!(
                "Word(page={}, block={}, line={}, text={text}, x0={:.2}, y0={:.2}, x1={:.2}, y1={:.2})",
                self.page, self.block, self.line, self.x0, self.y0, self.x1, self.y1
            ))
        }
    }

    impl Word {
        fn fields<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyTuple>> {
            (
                self.page,
                self.block,
                self.line,
                self.text.clone(),
                self.x0,
                self.y0,
                self.x1,
                self.y1,
            )
                .into_pyobject(py)
        }
    }

    /// A block of text of a PDF: a paragraph, a heading or a cell, and where it
    /// is on its page.
    ///
    /// The box is measured as the box of a `Word` is.
    #[pyclass(frozen, module = "ozaru")]
    struct Block {
        #[pyo3(get)]
        page: usize,
        #[pyo3(get)]
        number: usize,
        #[pyo3(get)]
        text: String,
        #[pyo3(get)]
        x0: f64,
        #[pyo3(get)]
        y0: f64,
        #[pyo3(get)]
        x1: f64,
        #[pyo3(get)]
        y1: f64,
    }

    #[pymethods]
    impl Block {
        /// The box as a tuple: `(x0, y0, x1, y1)`.
        #[getter]
        fn bbox(&self) -> (f64, f64, f64, f64) {
            (self.x0, self.y0, self.x1, self.y1)
        }

        fn __eq__(&self, other: &Bound<'_, PyAny>) -> PyResult<bool> {
            let py = other.py();
            match other.cast::<Self>() {
                Ok(other) => self.fields(py)?.eq(other.get().fields(py)?),
                Err(_) => Ok(false),
            }
        }

        fn __hash__(&self, py: Python<'_>) -> PyResult<isize> {
            self.fields(py)?.hash()
        }

        fn __repr__(&self, py: Python<'_>) -> PyResult<String> {
            let text = PyString::new(py, &self.text).repr()?;
            Ok(format!(
                "Block(page={}, number={}, text={text}, x0={:.2}, y0={:.2}, x1={:.2}, y1={:.2})",
                self.page, self.number, self.x0, self.y0, self.x1, self.y1
            ))
        }
    }

    impl Block {
        fn fields<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyTuple>> {
            (
                self.page,
                self.number,
                self.text.clone(),
                self.x0,
                self.y0,
                self.x1,
                self.y1,
            )
                .into_pyobject(py)
        }
    }

    // Four points: the corners of something placed on a page.
    type Corners = ((f64, f64), (f64, f64), (f64, f64), (f64, f64));

    /// An image of a PDF, and where it is on its page.
    ///
    /// The box is measured as the box of a `Word` is.
    #[pyclass(frozen, module = "ozaru")]
    struct Image {
        #[pyo3(get)]
        page: usize,
        #[pyo3(get)]
        number: usize,
        #[pyo3(get)]
        x0: f64,
        #[pyo3(get)]
        y0: f64,
        #[pyo3(get)]
        x1: f64,
        #[pyo3(get)]
        y1: f64,
        #[pyo3(get)]
        width: Option<u32>,
        #[pyo3(get)]
        height: Option<u32>,
        #[pyo3(get)]
        format: Option<&'static str>,
        // The matrix that takes the unit square the image fills, from its top
        // left corner with `y` down, to the page in points from the top left
        // corner of the visible area.
        matrix: (f64, f64, f64, f64, f64, f64),
        #[pyo3(get)]
        opacity: f64,
        #[pyo3(get)]
        colorspace: Option<String>,
        #[pyo3(get)]
        bpc: Option<u8>,
        #[pyo3(get)]
        mask: bool,
        #[pyo3(get)]
        xref: Option<u32>,
        file: Option<Vec<u8>>,
        // Why there is no file, if there isn't.
        missing: &'static str,
    }

    #[pymethods]
    impl Image {
        /// The box as a tuple: `(x0, y0, x1, y1)`.
        #[getter]
        fn bbox(&self) -> (f64, f64, f64, f64) {
            (self.x0, self.y0, self.x1, self.y1)
        }

        /// Where the image is placed: `(a, b, c, d, e, f)`, the matrix that takes
        /// the unit square the image fills (its upper left corner at `(0, 0)`,
        /// its lower right at `(1, 1)`, `y` growing down as its rows do) to the
        /// page, in points from the top left corner of the visible area, with
        /// `y` growing downwards. An image that isn't turned or mirrored is
        /// `(width, 0, 0, height, x, y)`.
        #[getter]
        fn matrix(&self) -> (f64, f64, f64, f64, f64, f64) {
            self.matrix
        }

        /// The corners of the image on the page: upper left, upper right, lower
        /// left and lower right, turned as the image is.
        #[getter]
        fn quad(&self) -> Corners {
            let (a, b, c, d, e, f) = self.matrix;
            let at = |x: f64, y: f64| (a * x + c * y + e, b * x + d * y + f);
            (at(0.0, 0.0), at(1.0, 0.0), at(0.0, 1.0), at(1.0, 1.0))
        }

        /// How far the image is turned on the page, counterclockwise, from 0 up
        /// to 360 degrees.
        #[getter]
        fn rotation(&self) -> f64 {
            let (a, b, ..) = self.matrix;
            (-b).atan2(a).to_degrees().rem_euclid(360.0)
        }

        /// Whether the image is mirrored.
        #[getter]
        fn flipped(&self) -> bool {
            let (a, b, c, d, ..) = self.matrix;
            a * d - b * c < 0.0
        }

        /// The size the image has on the page, `(width, height)` in points.
        #[getter]
        fn display_size(&self) -> (f64, f64) {
            let (a, b, c, d, ..) = self.matrix;
            (a.hypot(b), c.hypot(d))
        }

        /// The resolution the image has on the page, `(x, y)` in pixels per inch.
        /// `None` if the image is damaged or has no size on the page.
        #[getter]
        fn dpi(&self) -> Option<(f64, f64)> {
            let (a, b, c, d, ..) = self.matrix;
            let (w, h) = (f64::from(self.width?), f64::from(self.height?));
            let (pw, ph) = (a.hypot(b), c.hypot(d));
            (pw > 1e-9 && ph > 1e-9).then(|| (w / pw * 72.0, h / ph * 72.0))
        }

        /// Whether it is an inline image, written in the content of the page and
        /// not an object of the file.
        #[getter]
        fn inline(&self) -> bool {
            self.xref.is_none()
        }

        /// The image file, in its `format`: `None` if ozaru can't give it yet.
        #[getter]
        fn data<'py>(&self, py: Python<'py>) -> Option<Bound<'py, PyBytes>> {
            self.file.as_deref().map(|data| PyBytes::new(py, data))
        }

        /// Writes the image file to `path`.
        fn save(&self, py: Python<'_>, path: &Bound<'_, PyAny>) -> PyResult<()> {
            let Some(data) = &self.file else {
                return Err(PyValueError::new_err(format!(
                    "Could not save the image: {}",
                    self.missing
                )));
            };
            let file = py.import("builtins")?.call_method1("open", (path, "wb"))?;
            let written = file.call_method1("write", (PyBytes::new(py, data),));
            file.call_method0("close")?;
            written.map(|_| ())
        }

        fn __eq__(&self, other: &Bound<'_, PyAny>) -> PyResult<bool> {
            let py = other.py();
            match other.cast::<Self>() {
                Ok(other) => self.fields(py)?.eq(other.get().fields(py)?),
                Err(_) => Ok(false),
            }
        }

        fn __hash__(&self, py: Python<'_>) -> PyResult<isize> {
            self.fields(py)?.hash()
        }

        fn __repr__(&self) -> String {
            let size = match (self.width, self.height) {
                (Some(width), Some(height)) => format!("{width}x{height}"),
                _ => "unknown".to_string(),
            };
            let format = self.format.map_or("None".to_string(), |f| format!("'{f}'"));
            format!(
                "Image(page={}, number={}, size={size}, format={format}, x0={:.2}, y0={:.2}, x1={:.2}, y1={:.2})",
                self.page, self.number, self.x0, self.y0, self.x1, self.y1
            )
        }
    }

    impl Image {
        fn fields<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyTuple>> {
            (
                (self.page, self.number, self.x0, self.y0, self.x1, self.y1),
                (self.width, self.height, self.format),
                (self.matrix, self.opacity, self.colorspace.clone(), self.bpc),
                (self.mask, self.xref),
                self.file.as_deref().map(|data| PyBytes::new(py, data)),
            )
                .into_pyobject(py)
        }
    }

    /// A path of a page that was filled, stroked or both: its lines, curves and
    /// rectangles, and how they were painted.
    ///
    /// Points are in points (1/72 inch) from the top left corner of the visible
    /// area of the page, before the page is rotated, as the box of a `Word` is.
    #[pyclass(frozen, module = "ozaru", name = "Drawing")]
    struct PageDrawing {
        #[pyo3(get)]
        page: usize,
        #[pyo3(get)]
        number: usize,
        items: Vec<DrawingItem>,
        bbox: (f64, f64, f64, f64),
        filled: bool,
        stroked: bool,
        #[pyo3(get)]
        fill: Option<(f64, f64, f64)>,
        #[pyo3(get)]
        stroke: Option<(f64, f64, f64)>,
        #[pyo3(get)]
        fill_pattern: bool,
        #[pyo3(get)]
        stroke_pattern: bool,
        #[pyo3(get)]
        fill_opacity: f64,
        #[pyo3(get)]
        stroke_opacity: f64,
        #[pyo3(get)]
        even_odd: bool,
        #[pyo3(get)]
        width: f64,
        #[pyo3(get)]
        line_cap: &'static str,
        #[pyo3(get)]
        line_join: &'static str,
        #[pyo3(get)]
        miter_limit: f64,
        #[pyo3(get)]
        dashes: Vec<f64>,
        #[pyo3(get)]
        dash_phase: f64,
        #[pyo3(get)]
        closed: bool,
        #[pyo3(get)]
        sequence: usize,
    }

    // A piece of a drawing, with its points already in the page's top left
    // space.
    enum DrawingItem {
        Line((f64, f64), (f64, f64)),
        Curve((f64, f64), (f64, f64), (f64, f64), (f64, f64)),
        Rectangle((f64, f64, f64, f64)),
    }

    #[pymethods]
    impl PageDrawing {
        /// The box around the drawing as a tuple: `(x0, y0, x1, y1)`.
        #[getter]
        fn bbox(&self) -> (f64, f64, f64, f64) {
            self.bbox
        }

        /// The pieces: `("l", from, to)` for a line, `("c", from, control1,
        /// control2, to)` for a curve and `("re", (x0, y0, x1, y1))` for a
        /// rectangle.
        #[getter]
        fn items<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
            PyList::new(py, self.item_tuples(py)?)
        }

        /// What it was painted as: `"f"` filled, `"s"` stroked or `"fs"`.
        #[getter]
        fn kind(&self) -> &'static str {
            match (self.filled, self.stroked) {
                (true, true) => "fs",
                (true, false) => "f",
                _ => "s",
            }
        }

        fn __eq__(&self, other: &Bound<'_, PyAny>) -> PyResult<bool> {
            let py = other.py();
            match other.cast::<Self>() {
                Ok(other) => self.fields(py)?.eq(other.get().fields(py)?),
                Err(_) => Ok(false),
            }
        }

        fn __hash__(&self, py: Python<'_>) -> PyResult<isize> {
            self.fields(py)?.hash()
        }

        fn __repr__(&self) -> String {
            format!(
                "Drawing(page={}, number={}, kind='{}', items={}, x0={:.2}, y0={:.2}, x1={:.2}, y1={:.2})",
                self.page,
                self.number,
                self.kind(),
                self.items.len(),
                self.bbox.0,
                self.bbox.1,
                self.bbox.2,
                self.bbox.3
            )
        }
    }

    impl PageDrawing {
        fn item_tuples<'py>(&self, py: Python<'py>) -> PyResult<Vec<Bound<'py, PyTuple>>> {
            self.items
                .iter()
                .map(|item| match *item {
                    DrawingItem::Line(a, b) => ("l", a, b).into_pyobject(py),
                    DrawingItem::Curve(a, b, c, d) => ("c", a, b, c, d).into_pyobject(py),
                    DrawingItem::Rectangle(r) => ("re", r).into_pyobject(py),
                })
                .collect()
        }

        fn fields<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyTuple>> {
            (
                (self.page, self.number, self.sequence, self.bbox),
                PyTuple::new(py, self.item_tuples(py)?)?,
                (
                    self.fill,
                    self.stroke,
                    self.fill_opacity,
                    self.stroke_opacity,
                ),
                (self.even_odd, self.closed, self.width, self.miter_limit),
                (
                    self.line_cap,
                    self.line_join,
                    PyTuple::new(py, self.dashes.iter().copied())?,
                    self.dash_phase,
                ),
            )
                .into_pyobject(py)
        }
    }

    impl Metadata {
        // Every attribute, as a Python tuple, to compare and hash.
        fn fields<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyTuple>> {
            let date = |value: &Option<Py<PyAny>>| value.as_ref().map(|v| v.clone_ref(py));
            (
                self.title.clone(),
                self.author.clone(),
                self.subject.clone(),
                self.keywords.clone(),
                self.creator.clone(),
                self.producer.clone(),
                date(&self.creation_date),
                date(&self.modification_date),
                self.xmp.clone(),
            )
                .into_pyobject(py)
        }
    }

    impl PageInfo {
        fn fields<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyTuple>> {
            (
                self.number,
                self.width,
                self.height,
                self.rotation,
                self.media_box,
                self.crop_box,
            )
                .into_pyobject(py)
        }
    }

    fn corners(rectangle: Rectangle) -> (f64, f64, f64, f64) {
        (
            rectangle.left,
            rectangle.bottom,
            rectangle.right,
            rectangle.top,
        )
    }

    // The page as a viewer shows it: its visible area, turned by its rotation.
    fn page_info_of(number: usize, page: &Page) -> PageInfo {
        let visible = page.crop_box();
        let (width, height) = match page.rotation() {
            90 | 270 => (visible.height(), visible.width()),
            _ => (visible.width(), visible.height()),
        };
        PageInfo {
            number,
            width,
            height,
            rotation: page.rotation(),
            media_box: corners(page.media_box()),
            crop_box: corners(visible),
        }
    }

    // Every page, and the numbers of the damaged ones, whose object can't be
    // read: they get the size and rotation of their ancestors, or the defaults.
    fn read_page_info(
        data: &[u8],
        password: Option<&[Vec<u8>]>,
    ) -> PyResult<(Vec<PageInfo>, Vec<usize>)> {
        let message = "Could not read the pages: the PDF is protected with a password: \
                       pass it with the password argument";
        let document = open_document(data, password, message)?;
        let pages = document.pages().iter().enumerate();
        let info = pages
            .clone()
            .map(|(index, page)| page_info_of(index + 1, page))
            .collect();
        let damaged = pages
            .filter(|(_, page)| page.is_damaged())
            .map(|(index, _)| index + 1)
            .collect();
        Ok((info, damaged))
    }

    /// An annotation of a page: a link, a note, a highlight or the widget of a form
    /// field.
    ///
    /// The `rect` and `quad_points` are in points, from the top left corner of
    /// the visible area of the page, before the page is rotated, as for `Word`:
    /// `y` goes down. Attributes the annotation doesn't have are `None`.
    #[pyclass(frozen, module = "ozaru")]
    struct Annotation {
        #[pyo3(get)]
        page: usize,
        #[pyo3(get)]
        subtype: String,
        #[pyo3(get)]
        rect: (f64, f64, f64, f64),
        #[pyo3(get)]
        contents: Option<String>,
        #[pyo3(get)]
        name: Option<String>,
        #[pyo3(get)]
        author: Option<String>,
        #[pyo3(get)]
        subject: Option<String>,
        #[pyo3(get)]
        modified: Option<Py<PyAny>>,
        #[pyo3(get)]
        flags: u32,
        #[pyo3(get)]
        color: Option<Vec<f64>>,
        #[pyo3(get)]
        quad_points: Vec<Quad>,
        #[pyo3(get)]
        uri: Option<String>,
        #[pyo3(get)]
        target_page: Option<usize>,
        #[pyo3(get)]
        has_appearance: bool,
    }

    #[pymethods]
    impl Annotation {
        fn __eq__(&self, other: &Bound<'_, PyAny>) -> PyResult<bool> {
            let py = other.py();
            match other.cast::<Self>() {
                Ok(other) => self.fields(py)?.eq(other.get().fields(py)?),
                Err(_) => Ok(false),
            }
        }

        fn __hash__(&self, py: Python<'_>) -> PyResult<isize> {
            self.fields(py)?.hash()
        }

        fn __repr__(&self) -> String {
            format!(
                "Annotation(page={}, subtype={:?}, rect=({:.2}, {:.2}, {:.2}, {:.2}))",
                self.page, self.subtype, self.rect.0, self.rect.1, self.rect.2, self.rect.3
            )
        }
    }

    impl Annotation {
        fn fields<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyTuple>> {
            // Lists can't be hashed: tuples stand for them.
            let color = self
                .color
                .as_ref()
                .map(|c| PyTuple::new(py, c))
                .transpose()?;
            let quads = PyTuple::new(py, &self.quad_points)?;
            (
                self.page,
                &self.subtype,
                self.rect,
                &self.contents,
                &self.name,
                &self.author,
                &self.subject,
                self.flags,
                color,
                quads,
                &self.uri,
                self.target_page,
            )
                .into_pyobject(py)
        }
    }

    // The annotations of every page, each with its page number and visible
    // area, and the numbers of the damaged pages.
    type Quad = (f64, f64, f64, f64, f64, f64, f64, f64);

    type Found = Vec<(usize, Rectangle, EngineAnnotation)>;

    fn read_all_annotations(
        data: &[u8],
        password: Option<&[Vec<u8>]>,
    ) -> PyResult<(Found, Vec<usize>)> {
        let mut document = unlocked_document(data, password)?;
        let damaged = damaged_pages(&document);
        let mut all = Vec::new();
        for index in 0..document.page_count() {
            let Some(crop) = document.page(index).map(Page::crop_box) else {
                continue;
            };
            for found in document.annotations(index) {
                all.push((index + 1, crop, found));
            }
        }
        Ok((all, damaged))
    }

    fn to_annotation(
        py: Python<'_>,
        page: usize,
        crop: Rectangle,
        found: EngineAnnotation,
    ) -> PyResult<Annotation> {
        let down = |x: f64, y: f64| (x - crop.left, crop.top - y);
        let (x0, y0) = down(found.rect.left, found.rect.top);
        let (x1, y1) = down(found.rect.right, found.rect.bottom);
        let (uri, target_page) = match &found.link {
            Some(Link::Uri(uri)) => (Some(uri.clone()), None),
            Some(Link::Page(page)) => (None, Some(page + 1)),
            _ => (None, None),
        };
        let modified = found
            .modified
            .map(|date| to_datetime(py, date))
            .transpose()?;
        let quad_points = found
            .quad_points
            .iter()
            .map(|q| {
                let (a, b) = down(q[0], q[1]);
                let (c, d) = down(q[2], q[3]);
                let (e, f) = down(q[4], q[5]);
                let (g, h) = down(q[6], q[7]);
                (a, b, c, d, e, f, g, h)
            })
            .collect();
        Ok(Annotation {
            page,
            subtype: found.subtype,
            rect: (x0, y0, x1, y1),
            contents: found.contents,
            name: found.name,
            author: found.author,
            subject: found.subject,
            modified,
            flags: found.flags,
            color: (!found.color.is_empty()).then_some(found.color),
            quad_points,
            uri,
            target_page,
            has_appearance: found.appearance.is_some(),
        })
    }

    /// Return the annotations of every page of the PDF: links, notes, highlights
    /// and the widgets of form fields.
    #[pyfunction]
    #[pyo3(signature = (path, *, password = None))]
    fn annotations(
        py: Python<'_>,
        path: Source,
        password: Option<String>,
    ) -> PyResult<Vec<Annotation>> {
        let password = password_candidates(py, password)?;
        let (found, damaged_pages) = work(py, || {
            let data = path.load()?;
            in_new_thread(move || read_all_annotations(&data, password.as_deref()))
                .unwrap_or_else(|_| Err(damaged()))
        })??;
        let reason = "the page may be damaged, so its annotations may be missing";
        for page in damaged_pages {
            warn_page(
                py,
                page,
                format!("Could not read page {page}: {reason}"),
                reason,
            )?;
        }
        found
            .into_iter()
            .map(|(page, crop, found)| to_annotation(py, page, crop, found))
            .collect()
    }

    /// A field of the form of a PDF: a text box, a check box, a drop-down list...
    ///
    /// `value` is a `str` for text and choices, a `bool` for check boxes, the
    /// name of the chosen button for radio buttons, a list of `str` for lists that
    /// allow several, and `None` when the field has no value. `rect` is where
    /// its first widget is, in the coordinates of `Annotation.rect`.
    #[pyclass(frozen, module = "ozaru")]
    struct FormField {
        #[pyo3(get)]
        name: String,
        #[pyo3(get)]
        kind: &'static str,
        #[pyo3(get)]
        value: Option<Py<PyAny>>,
        #[pyo3(get)]
        default_value: Option<Py<PyAny>>,
        #[pyo3(get)]
        read_only: bool,
        #[pyo3(get)]
        required: bool,
        #[pyo3(get)]
        multiline: bool,
        #[pyo3(get)]
        max_length: Option<usize>,
        #[pyo3(get)]
        options: Vec<(String, String)>,
        #[pyo3(get)]
        page: Option<usize>,
        #[pyo3(get)]
        rect: Option<(f64, f64, f64, f64)>,
    }

    #[pymethods]
    impl FormField {
        fn __repr__(&self, py: Python<'_>) -> PyResult<String> {
            let value = match &self.value {
                Some(value) => value.bind(py).repr()?.to_string(),
                None => "None".to_string(),
            };
            Ok(format!(
                "FormField(name={:?}, kind={:?}, value={value})",
                self.name, self.kind
            ))
        }
    }

    fn kind_name(kind: FieldKind) -> &'static str {
        match kind {
            FieldKind::Text => "text",
            FieldKind::Checkbox => "checkbox",
            FieldKind::Radio => "radio",
            FieldKind::PushButton => "button",
            FieldKind::Combo => "combo",
            FieldKind::List => "list",
            FieldKind::Signature => "signature",
            FieldKind::Unknown => "unknown",
        }
    }

    type FoundFields = Vec<(EngineField, Option<Rectangle>)>;

    // The fields of the form, with the visible area of each page.
    fn read_all_fields(
        data: &[u8],
        password: Option<&[Vec<u8>]>,
    ) -> PyResult<(FoundFields, Vec<usize>)> {
        let mut document = unlocked_document(data, password)?;
        let damaged = damaged_pages(&document);
        let fields = document.form_fields();
        let boxes: Vec<Rectangle> = document.pages().iter().map(Page::crop_box).collect();
        let found = fields
            .into_iter()
            .map(|field| {
                let crop = field
                    .widgets
                    .first()
                    .and_then(|widget| widget.page)
                    .and_then(|page| boxes.get(page).copied());
                (field, crop)
            })
            .collect();
        Ok((found, damaged))
    }

    // A value as Python shows it: a bool for check boxes, the chosen button
    // for radio buttons (`None` when off), and the text or list otherwise.
    fn value_to_python(
        py: Python<'_>,
        kind: FieldKind,
        value: &Option<FieldValue>,
    ) -> PyResult<Option<Py<PyAny>>> {
        let Some(value) = value else { return Ok(None) };
        Ok(match (kind, value) {
            (FieldKind::Checkbox, FieldValue::Text(state)) => Some(
                PyBool::new(py, state != "Off")
                    .to_owned()
                    .into_any()
                    .unbind(),
            ),
            (FieldKind::Radio, FieldValue::Text(state)) if state == "Off" => None,
            (_, FieldValue::Text(text)) => Some(PyString::new(py, text).into_any().unbind()),
            (_, FieldValue::Choices(choices)) => {
                Some(PyList::new(py, choices)?.into_any().unbind())
            }
        })
    }

    fn to_form_field(
        py: Python<'_>,
        field: EngineField,
        crop: Option<Rectangle>,
    ) -> PyResult<FormField> {
        let first = field.widgets.first();
        let rect = first.zip(crop).map(|(widget, crop)| {
            (
                widget.rect.left - crop.left,
                crop.top - widget.rect.top,
                widget.rect.right - crop.left,
                crop.top - widget.rect.bottom,
            )
        });
        Ok(FormField {
            kind: kind_name(field.kind),
            value: value_to_python(py, field.kind, &field.value)?,
            default_value: value_to_python(py, field.kind, &field.default)?,
            read_only: field.is_read_only(),
            required: field.is_required(),
            multiline: field.is_multiline(),
            max_length: field.max_length,
            page: first.and_then(|widget| widget.page).map(|page| page + 1),
            rect,
            options: field.options,
            name: field.name,
        })
    }

    /// Return the fields of the form of the PDF, with their values. Empty if the
    /// PDF has no form.
    #[pyfunction]
    #[pyo3(signature = (path, *, password = None))]
    fn form_fields(
        py: Python<'_>,
        path: Source,
        password: Option<String>,
    ) -> PyResult<Vec<FormField>> {
        let password = password_candidates(py, password)?;
        let (found, damaged_pages) = work(py, || {
            let data = path.load()?;
            in_new_thread(move || read_all_fields(&data, password.as_deref()))
                .unwrap_or_else(|_| Err(damaged()))
        })??;
        let reason = "the page may be damaged, so its form fields may be missing";
        for page in damaged_pages {
            warn_page(
                py,
                page,
                format!("Could not read page {page}: {reason}"),
                reason,
            )?;
        }
        found
            .into_iter()
            .map(|(field, crop)| to_form_field(py, field, crop))
            .collect()
    }

    // What the user asked a field to hold.
    enum Wanted {
        Clear,
        Flag(bool),
        Text(String),
        Choices(Vec<String>),
    }

    fn wanted_from(name: &str, value: &Bound<'_, PyAny>) -> PyResult<Wanted> {
        if value.is_none() {
            return Ok(Wanted::Clear);
        }
        // A bool is also an int, so it is asked first.
        if let Ok(flag) = value.cast::<PyBool>() {
            return Ok(Wanted::Flag(flag.is_true()));
        }
        if let Ok(text) = value.extract::<String>() {
            return Ok(Wanted::Text(text));
        }
        if let Ok(choices) = value.extract::<Vec<String>>() {
            return Ok(Wanted::Choices(choices));
        }
        Err(PyValueError::new_err(format!(
            "The value for the field {name:?} must be a str, a bool, a list of str or None"
        )))
    }

    // The engine's value that `wanted` means for `field`, or why not.
    fn value_for(field: &EngineField, wanted: Wanted) -> Option<FieldValue> {
        let text = |text: String| Some(FieldValue::Text(text));
        match (field.kind, wanted) {
            (FieldKind::Checkbox, Wanted::Flag(on)) => {
                let on_state = field
                    .widgets
                    .iter()
                    .find_map(|widget| widget.on_state.clone())
                    .unwrap_or_else(|| "Yes".to_string());
                text(if on { on_state } else { "Off".to_string() })
            }
            (FieldKind::Checkbox | FieldKind::Radio, Wanted::Clear) => text("Off".to_string()),
            (FieldKind::Checkbox | FieldKind::Radio, Wanted::Text(state)) => text(state),
            (FieldKind::Text | FieldKind::Combo, Wanted::Clear) => text(String::new()),
            (FieldKind::Text | FieldKind::Combo, Wanted::Text(value)) => text(value),
            (FieldKind::List, Wanted::Clear) => Some(FieldValue::Choices(Vec::new())),
            (FieldKind::List, Wanted::Text(value)) => Some(FieldValue::Choices(vec![value])),
            (FieldKind::List, Wanted::Choices(values)) => Some(FieldValue::Choices(values)),
            _ => None,
        }
    }

    fn fill_and_save(
        data: &[u8],
        password: Option<&[Vec<u8>]>,
        values: Vec<(String, Wanted)>,
        incremental: bool,
    ) -> PyResult<(Vec<u8>, Vec<usize>)> {
        let mut document = unlocked_document(data, password)?;
        let damaged = damaged_pages(&document);
        let fields = document.form_fields();
        let mut editor = Editor::new(&mut document).map_err(save_error)?;
        for (name, wanted) in values {
            let Some(field) = fields.iter().find(|field| field.name == name) else {
                let names: Vec<&str> = fields.iter().map(|f| f.name.as_str()).collect();
                return Err(PyValueError::new_err(format!(
                    "The PDF has no field named {name:?}. Its fields are: {}",
                    names.join(", ")
                )));
            };
            let cannot = || {
                PyValueError::new_err(format!(
                    "The field {name:?} is a {} and can't hold that value",
                    kind_name(field.kind)
                ))
            };
            let value = value_for(field, wanted).ok_or_else(cannot)?;
            fill_field(&mut editor, field, &value).map_err(|_| cannot())?;
        }
        let saved = if incremental {
            editor.save_incremental()
        } else {
            editor.save()
        };
        Ok((saved.map_err(save_error)?, damaged))
    }

    /// Fill fields of the form of the PDF and save the result to another file.
    ///
    /// `values` maps the name of each field to its value: a `str` for text and
    /// choices, a `bool` for check boxes, the name of a button for radio buttons,
    /// a list of `str` for lists that allow several, and `None` to clear it.
    #[pyfunction]
    #[pyo3(signature = (path, output, values, *, password = None, incremental = false))]
    fn fill_form(
        py: Python<'_>,
        path: Source,
        output: PathBuf,
        values: &Bound<'_, PyDict>,
        password: Option<String>,
        incremental: bool,
    ) -> PyResult<()> {
        let mut wanted = Vec::new();
        for (name, value) in values.iter() {
            let name: String = name
                .extract()
                .map_err(|_| PyValueError::new_err("The names of the fields must be strings"))?;
            let value = wanted_from(&name, &value)?;
            wanted.push((name, value));
        }
        let password = password_candidates(py, password)?;
        let damaged = work(py, || {
            let data = path.load()?;
            let (saved, damaged) = in_new_thread(move || {
                fill_and_save(&data, password.as_deref(), wanted, incremental)
            })
            .unwrap_or_else(|_| Err(damaged()))?;
            write_file(&output, &saved)?;
            Ok::<_, PyErr>(damaged)
        })??;
        warn_damaged(py, &damaged)
    }

    // The permissions of the standard's table 22, by the name this module gives.
    const PERMISSIONS: [(&str, u32); 8] = [
        ("print", 1 << 2),
        ("modify", 1 << 3),
        ("copy", 1 << 4),
        ("annotate", 1 << 5),
        ("fill_forms", 1 << 8),
        ("accessibility", 1 << 9),
        ("assemble", 1 << 10),
        ("print_high_quality", 1 << 11),
    ];

    // The bits of the permissions named, or an error naming the one that isn't.
    fn permission_bits(names: Option<Vec<String>>) -> PyResult<u32> {
        let Some(names) = names else {
            return Ok(PERMISSIONS.iter().fold(0, |bits, (_, bit)| bits | bit));
        };
        let mut bits = 0;
        for name in names {
            let Some((_, bit)) = PERMISSIONS.iter().find(|(known, _)| *known == name) else {
                let known: Vec<&str> = PERMISSIONS.iter().map(|(name, _)| *name).collect();
                return Err(PyValueError::new_err(format!(
                    "{name:?} isn't a permission. They are: {}",
                    known.join(", ")
                )));
            };
            bits |= bit;
        }
        Ok(bits)
    }

    // A password to protect a file with, as PDF 2.0 stores it: UTF-8 after SASLprep.
    // The bytes `password` has in a file encrypted with `algorithm`.
    fn new_password(py: Python<'_>, password: &str, algorithm: Algorithm) -> PyResult<Vec<u8>> {
        if algorithm != Algorithm::Aes256 {
            return encode_pdf_doc(&composed(py, password)?).ok_or_else(|| {
                PyValueError::new_err(
                    "AES-128 and RC4 passwords can only have the characters of Western \
                     European languages: use aes-256 for others",
                )
            });
        }
        let module = PyModule::from_code(py, SASLPREP, c"saslprep.py", c"ozaru_saslprep")?;
        let prepared: Option<String> = module.call_method1("saslprep", (password,))?.extract()?;
        prepared.map(String::into_bytes).ok_or_else(|| {
            PyValueError::new_err("The password has characters that PDF passwords can't have")
        })
    }

    fn encryption_algorithm(name: &str) -> PyResult<Algorithm> {
        match name {
            "aes-256" => Ok(Algorithm::Aes256),
            "aes-128" => Ok(Algorithm::Aes128),
            "rc4-128" => Ok(Algorithm::Rc4),
            _ => Err(PyValueError::new_err(format!(
                "\"{name}\" isn't an algorithm: use aes-256, aes-128 or rc4-128"
            ))),
        }
    }

    fn encrypt_and_save(
        data: &[u8],
        password: Option<&[Vec<u8>]>,
        encryption: &Encryption<'_>,
        random: &[u8],
    ) -> PyResult<(Vec<u8>, Vec<usize>)> {
        let mut document = unlocked_document(data, password)?;
        let damaged = damaged_pages(&document);
        let mut editor = Editor::new(&mut document).map_err(save_error)?;
        let saved = editor
            .save_encrypted(encryption, random)
            .map_err(save_error)?;
        Ok((saved, damaged))
    }

    /// Protect the PDF with passwords and save the result to another file.
    ///
    /// Anyone who knows `user_password` can open the file, but only as the
    /// `permissions` allow; the owner password opens it with all of them.
    /// `permissions` is a collection of the actions to allow: `print`, `modify`,
    /// `copy`, `annotate`, `fill_forms`, `accessibility`, `assemble` and
    /// `print_high_quality`. By default all are allowed. Readers are the ones to
    /// enforce them.
    ///
    /// `algorithm` is `aes-256`, the safe one, or for old readers `aes-128` or
    /// `rc4-128`, which is broken.
    #[pyfunction]
    #[pyo3(signature = (path, output, *, user_password = "", owner_password = None, permissions = None, encrypt_metadata = true, password = None, algorithm = "aes-256"))]
    #[allow(clippy::too_many_arguments)]
    fn encrypt(
        py: Python<'_>,
        path: Source,
        output: PathBuf,
        user_password: &str,
        owner_password: Option<&str>,
        permissions: Option<Vec<String>>,
        encrypt_metadata: bool,
        password: Option<String>,
        algorithm: &str,
    ) -> PyResult<()> {
        let permissions = permission_bits(permissions)?;
        let algorithm = encryption_algorithm(algorithm)?;
        let user = new_password(py, user_password, algorithm)?;
        let owner = match owner_password {
            Some(owner) => new_password(py, owner, algorithm)?,
            None => user.clone(),
        };
        let random: Vec<u8> = py
            .import("os")?
            .call_method1("urandom", (RANDOM_BYTES,))?
            .extract()?;
        let password = password_candidates(py, password)?;
        let damaged = work(py, || {
            let data = path.load()?;
            let (saved, damaged) = in_new_thread(move || {
                let encryption = Encryption {
                    user_password: &user,
                    owner_password: &owner,
                    permissions,
                    encrypt_metadata,
                    algorithm,
                };
                encrypt_and_save(&data, password.as_deref(), &encryption, &random)
            })
            .unwrap_or_else(|_| Err(damaged()))?;
            write_file(&output, &saved)?;
            Ok::<_, PyErr>(damaged)
        })??;
        warn_damaged(py, &damaged)
    }

    /// Return what the PDF allows, as a set of the names `encrypt` takes, or
    /// `None` if the PDF isn't protected.
    #[pyfunction]
    #[pyo3(signature = (path, *, password = None))]
    fn permissions(
        py: Python<'_>,
        path: Source,
        password: Option<String>,
    ) -> PyResult<Option<Vec<&'static str>>> {
        let password = password_candidates(py, password)?;
        let bits = work(py, || {
            let data = path.load()?;
            in_new_thread(move || {
                let document = open_document(&data, password.as_deref(), PROTECTED)?;
                Ok(document.permissions())
            })
            .unwrap_or_else(|_| Err(damaged()))
        })??;
        Ok(bits.map(|bits| {
            PERMISSIONS
                .iter()
                .filter(|(_, bit)| bits & bit != 0)
                .map(|(name, _)| *name)
                .collect()
        }))
    }

    // A `datetime`, aware when the PDF gives its time zone and naive otherwise.
    fn to_datetime(py: Python<'_>, date: Date) -> PyResult<Py<PyAny>> {
        let datetime = py.import("datetime")?;
        let tzinfo = match date.utc_offset {
            Some(minutes) => {
                // timedelta(days, seconds)
                let delta = datetime
                    .getattr("timedelta")?
                    .call1((0, i32::from(minutes) * 60))?;
                datetime.getattr("timezone")?.call1((delta,))?
            }
            None => py.None().into_bound(py),
        };
        let value = datetime.getattr("datetime")?.call1((
            date.year,
            date.month,
            date.day,
            date.hour,
            date.minute,
            date.second,
            0,
            tzinfo,
        ))?;
        Ok(value.unbind())
    }

    fn damaged() -> PyErr {
        PyValueError::new_err("Could not read the PDF: the file may be damaged")
    }

    // A panic in a reader thread is handled: it becomes a ValueError or a PageWarning. So
    // its message isn't printed, as Rust does by default. Panics in other threads still
    // are. The hook belongs to this extension's copy of the standard library, so it
    // doesn't touch other Rust extensions in the same process.
    fn silence_handled_panics() {
        static INSTALL: Once = Once::new();
        INSTALL.call_once(|| {
            let default = panic::take_hook();
            panic::set_hook(Box::new(move |info| {
                if thread::current().name() != Some(WORKER) {
                    default(info);
                }
            }));
        });
    }

    // The engine's work runs in a new thread, so a panic, which the engine is
    // fuzzed against, becomes a ValueError instead of a crash, and the stack is
    // large enough for deep files on every platform.
    fn in_new_thread<T, F>(work: F) -> thread::Result<PyResult<T>>
    where
        T: Send + 'static,
        F: FnOnce() -> PyResult<T> + Send + 'static,
    {
        silence_handled_panics();
        let deadline = deadline::current();
        thread::Builder::new()
            .name(WORKER.to_string())
            .stack_size(STACK_SIZE)
            .spawn(move || deadline::within(deadline, work))
            .map_err(|e| PyValueError::new_err(format!("Could not read the PDF: {e}")))
            .map_or_else(|e| Ok(Err(e)), |handle| handle.join())
    }

    struct PageFailure {
        index: usize,
        reason: String,
    }

    // The document, opened and unlocked with the password, to read its pages.
    fn unlocked_document<'a>(
        data: &'a [u8],
        password: Option<&[Vec<u8>]>,
    ) -> PyResult<Document<'a>> {
        let mut document = open_document(data, password, PROTECTED)?;
        // An encrypted file whose page tree isn't encrypted opens locked.
        if document.needs_password() {
            let Some(password) = password else {
                return Err(password_error(PROTECTED));
            };
            if !password.iter().any(|candidate| document.unlock(candidate)) {
                return Err(password_error(WRONG_PASSWORD));
            }
        }
        Ok(document)
    }

    // The page at `index` is reported if a problem kept its text from being read.
    fn note_problem(failures: &mut Vec<PageFailure>, index: usize, problem: Option<PageProblem>) {
        let reason = match problem {
            Some(PageProblem::Damaged) => "the page may be damaged",
            Some(PageProblem::UnreadableContent) => "some of the content of the page can't be read",
            None => return,
        };
        failures.push(PageFailure {
            index,
            reason: reason.to_string(),
        });
    }

    // The text of every page, read with the engine. A page that can't be read
    // is left empty and reported, so the other pages keep their text.
    fn extract_page_texts(
        data: &[u8],
        password: Option<&[Vec<u8>]>,
    ) -> PyResult<(Vec<String>, Vec<PageFailure>)> {
        let mut document = unlocked_document(data, password)?;
        let mut pages = Vec::new();
        let mut failures = Vec::new();
        for (index, page) in document_text(&mut document).into_iter().enumerate() {
            note_problem(&mut failures, index, page.problem);
            pages.push(page.text);
        }
        Ok((pages, failures))
    }

    // A box in the default user space of a page, measured from the top left
    // corner of `area`, its visible area: x0, y0, x1, y1.
    fn from_top_left(bbox: Rectangle, area: Rectangle) -> (f64, f64, f64, f64) {
        (
            bbox.left - area.left,
            area.top - bbox.top,
            bbox.right - area.left,
            area.top - bbox.bottom,
        )
    }

    // The visible area of a page, and its blocks.
    type PageOfBlocks = (Rectangle, Vec<TextBlock>);

    // The blocks of every page, and what kept any page from being read.
    fn extract_page_blocks(
        data: &[u8],
        password: Option<&[Vec<u8>]>,
    ) -> PyResult<(Vec<PageOfBlocks>, Vec<PageFailure>)> {
        blocks_of_pages(data, password, false, false)
    }

    // The same with the colors of the glyphs followed, as spans report them.
    fn extract_colored_blocks(
        data: &[u8],
        password: Option<&[Vec<u8>]>,
    ) -> PyResult<(Vec<PageOfBlocks>, Vec<PageFailure>)> {
        blocks_of_pages(data, password, true, false)
    }

    fn blocks_of_pages(
        data: &[u8],
        password: Option<&[Vec<u8>]>,
        colored: bool,
        hidden: bool,
    ) -> PyResult<(Vec<PageOfBlocks>, Vec<PageFailure>)> {
        let mut document = unlocked_document(data, password)?;
        // The text of hidden layers too, as a redaction must find it.
        if hidden {
            set_visibility(document.resolver(), Visibility::all_visible());
        }
        let visible: Vec<Rectangle> = document.pages().iter().map(Page::crop_box).collect();
        let mut pages = Vec::new();
        let mut failures = Vec::new();
        let read = if colored {
            document_blocks_colored(&mut document)
        } else {
            document_blocks(&mut document)
        };
        for (index, page) in read.into_iter().enumerate() {
            note_problem(&mut failures, index, page.problem);
            pages.push((visible[index], page.blocks));
        }
        Ok((pages, failures))
    }

    // The words of every page, with their boxes from the top left corner of the
    // visible area of their page. A page that can't be read has no words and
    // is reported.
    fn extract_page_words(
        data: &[u8],
        password: Option<&[Vec<u8>]>,
    ) -> PyResult<(Vec<Word>, Vec<PageFailure>)> {
        let (pages, failures) = extract_page_blocks(data, password)?;
        let mut words = Vec::new();
        for (index, (area, blocks)) in pages.into_iter().enumerate() {
            let mut line = 0;
            for (block, text_block) in blocks.iter().enumerate() {
                for line_words in text_block.words() {
                    line += 1;
                    words.extend(line_words.into_iter().map(|word| {
                        let (x0, y0, x1, y1) = from_top_left(word.bbox, area);
                        Word {
                            page: index + 1,
                            block: block + 1,
                            line,
                            text: word.text,
                            x0,
                            y0,
                            x1,
                            y1,
                        }
                    }));
                }
            }
        }
        Ok((words, failures))
    }

    // The images of every page, with their boxes from the top left corner of
    // the visible area of their page.
    fn extract_page_images(
        data: &[u8],
        password: Option<&[Vec<u8>]>,
        files: bool,
    ) -> PyResult<(Vec<Image>, Vec<PageFailure>)> {
        let mut document = unlocked_document(data, password)?;
        let visible: Vec<Rectangle> = document.pages().iter().map(Page::crop_box).collect();
        let mut images = Vec::new();
        let mut failures = Vec::new();
        let read = if files {
            document_images(&mut document)
        } else {
            document_image_placements(&mut document)
        };
        for (index, page) in read.into_iter().enumerate() {
            note_problem(&mut failures, index, page.problem);
            for (number, image) in page.images.into_iter().enumerate() {
                let (x0, y0, x1, y1) = from_top_left(image.bbox, visible[index]);
                let format = image.file.as_ref().map(|file| match file.format {
                    ImageFormat::Jpeg => "jpeg",
                    ImageFormat::Jpeg2000 => "jp2",
                    ImageFormat::Png => "png",
                });
                let missing = if !files {
                    "it wasn't read: use extract_images without data=False"
                } else if image.description.is_none() {
                    "the image is damaged"
                } else {
                    "ozaru can't read this kind of image yet"
                };
                let area = visible[index];
                let m = image.matrix;
                // To the top left corner of the visible area, `y` down.
                // The unit square from the image's top left corner, `y` down.
                let matrix = (
                    m.a,
                    -m.b,
                    -m.c,
                    m.d,
                    m.e + m.c - area.left,
                    area.top - (m.f + m.d),
                );
                let describe = |d: &ozaru_engine::images::ImageDescription| {
                    let name = |o: &ozaru_engine::syntax::Object| {
                        o.as_name()
                            .map(|n| String::from_utf8_lossy(n.as_bytes()).into_owned())
                    };
                    d.color_space.as_ref().and_then(|space| {
                        name(space)
                            .or_else(|| space.as_array().and_then(|a| a.first()).and_then(name))
                    })
                };
                images.push(Image {
                    page: index + 1,
                    number: number + 1,
                    matrix,
                    opacity: image.opacity,
                    colorspace: image.description.as_ref().and_then(describe),
                    bpc: image.description.as_ref().map(|d| d.bits_per_component),
                    mask: image.description.as_ref().is_some_and(|d| d.image_mask),
                    xref: image.id.map(|id| id.number),
                    x0,
                    y0,
                    x1,
                    y1,
                    width: image.description.as_ref().map(|d| d.width),
                    height: image.description.as_ref().map(|d| d.height),
                    format,
                    file: image.file.map(|file| file.data),
                    missing,
                });
            }
        }
        Ok((images, failures))
    }

    // The drawings of every page, with their points from the top left corner of
    // the visible area of their page.
    fn extract_page_drawings(
        data: &[u8],
        password: Option<&[Vec<u8>]>,
    ) -> PyResult<(Vec<PageDrawing>, Vec<PageFailure>)> {
        let mut document = unlocked_document(data, password)?;
        let visible: Vec<Rectangle> = document.pages().iter().map(Page::crop_box).collect();
        let mut drawings = Vec::new();
        let mut failures = Vec::new();
        for (index, page) in document_drawings(&mut document).into_iter().enumerate() {
            note_problem(&mut failures, index, page.problem);
            let area = visible[index];
            let point = |(x, y): (f64, f64)| (x - area.left, area.top - y);
            for (number, drawing) in page.drawings.into_iter().enumerate() {
                let items = drawing
                    .items
                    .iter()
                    .map(|item| match *item {
                        DrawItem::Line { from, to } => DrawingItem::Line(point(from), point(to)),
                        DrawItem::Curve {
                            from,
                            control1,
                            control2,
                            to,
                        } => DrawingItem::Curve(
                            point(from),
                            point(control1),
                            point(control2),
                            point(to),
                        ),
                        DrawItem::Rectangle(r) => DrawingItem::Rectangle(from_top_left(r, area)),
                    })
                    .collect();
                let rgb = |c: [f64; 3]| (c[0], c[1], c[2]);
                drawings.push(PageDrawing {
                    page: index + 1,
                    number: number + 1,
                    items,
                    bbox: from_top_left(drawing.bbox, area),
                    filled: drawing.filled,
                    stroked: drawing.stroked,
                    fill: drawing.fill.map(rgb),
                    stroke: drawing.stroke.map(rgb),
                    fill_pattern: drawing.fill_pattern,
                    stroke_pattern: drawing.stroke_pattern,
                    fill_opacity: drawing.fill_opacity,
                    stroke_opacity: drawing.stroke_opacity,
                    even_odd: drawing.even_odd,
                    width: drawing.width,
                    line_cap: match drawing.cap {
                        ozaru_engine::render::LineCap::Butt => "butt",
                        ozaru_engine::render::LineCap::Round => "round",
                        ozaru_engine::render::LineCap::Square => "square",
                    },
                    line_join: match drawing.join {
                        ozaru_engine::render::LineJoin::Miter => "miter",
                        ozaru_engine::render::LineJoin::Round => "round",
                        ozaru_engine::render::LineJoin::Bevel => "bevel",
                    },
                    miter_limit: drawing.miter_limit,
                    dashes: drawing.dashes,
                    dash_phase: drawing.dash_phase,
                    closed: drawing.closed,
                    sequence: drawing.sequence,
                });
            }
        }
        Ok((drawings, failures))
    }

    // The blocks of every page, with their text and their boxes from the top
    // left corner of the visible area of their page.
    fn extract_text_blocks(
        data: &[u8],
        password: Option<&[Vec<u8>]>,
    ) -> PyResult<(Vec<Block>, Vec<PageFailure>)> {
        let (pages, failures) = extract_page_blocks(data, password)?;
        let mut result = Vec::new();
        for (index, (area, blocks)) in pages.into_iter().enumerate() {
            for (number, block) in blocks.into_iter().enumerate() {
                let text = block
                    .lines
                    .iter()
                    .map(|line| line_text(line).trim().to_string())
                    .collect::<Vec<_>>()
                    .join("\n");
                let (x0, y0, x1, y1) = from_top_left(block.bbox, area);
                result.push(Block {
                    page: index + 1,
                    number: number + 1,
                    text,
                    x0,
                    y0,
                    x1,
                    y1,
                });
            }
        }
        Ok((result, failures))
    }

    // Reports a page whose `what`, such as "text", could not be extracted.
    fn warn(py: Python<'_>, failure: &PageFailure, what: &str) -> PyResult<()> {
        let page = failure.index + 1;
        let message = format!(
            "Could not extract the {what} of page {page}: {}",
            failure.reason
        );
        warn_page(py, page, message, &failure.reason)
    }

    // Emits a PageWarning for `page`, counted from 1.
    fn warn_page(py: Python<'_>, page: usize, message: String, reason: &str) -> PyResult<()> {
        let warning = PageWarning::new_err(message).into_value(py);
        let warning = warning.bind(py);
        warning.setattr("page", page)?;
        warning.setattr("reason", reason)?;
        py.import("warnings")?.call_method1("warn", (warning,))?;
        Ok(())
    }

    /// Return all the text of the PDF.
    #[pyfunction]
    #[pyo3(signature = (path, *, password = None))]
    fn extract_text(py: Python<'_>, path: Source, password: Option<String>) -> PyResult<String> {
        let password = password_candidates(py, password)?;
        let (pages, failures) = work(py, || {
            let data = path.load()?;
            in_new_thread(move || extract_page_texts(&data, password.as_deref()))
                .unwrap_or_else(|_| Err(damaged()))
        })??;
        for failure in &failures {
            warn(py, failure, "text")?;
        }
        Ok(pages.join("\x0c"))
    }

    /// Return every word of the PDF, page by page and line by line, with its box.
    #[pyfunction]
    #[pyo3(signature = (path, *, password = None))]
    fn extract_words(
        py: Python<'_>,
        path: Source,
        password: Option<String>,
    ) -> PyResult<Vec<Word>> {
        let password = password_candidates(py, password)?;
        let (words, failures) = work(py, || {
            let data = path.load()?;
            in_new_thread(move || extract_page_words(&data, password.as_deref()))
                .unwrap_or_else(|_| Err(damaged()))
        })??;
        for failure in &failures {
            warn(py, failure, "text")?;
        }
        Ok(words)
    }

    /// Return every block of text of the PDF, page by page, with its box.
    #[pyfunction]
    #[pyo3(signature = (path, *, password = None))]
    fn extract_blocks(
        py: Python<'_>,
        path: Source,
        password: Option<String>,
    ) -> PyResult<Vec<Block>> {
        let password = password_candidates(py, password)?;
        let (blocks, failures) = work(py, || {
            let data = path.load()?;
            in_new_thread(move || extract_text_blocks(&data, password.as_deref()))
                .unwrap_or_else(|_| Err(damaged()))
        })??;
        for failure in &failures {
            warn(py, failure, "text")?;
        }
        Ok(blocks)
    }

    /// Return every image of the PDF, page by page, with its box and its file.
    ///
    /// With `data=False` the images are only located, as fast as reading the
    /// pages: they have their place, size and color space, and no file.
    #[pyfunction]
    #[pyo3(signature = (path, *, data = true, password = None))]
    fn extract_images(
        py: Python<'_>,
        path: Source,
        data: bool,
        password: Option<String>,
    ) -> PyResult<Vec<Image>> {
        let password = password_candidates(py, password)?;
        let (images, failures) = work(py, || {
            let bytes = path.load()?;
            in_new_thread(move || extract_page_images(&bytes, password.as_deref(), data))
                .unwrap_or_else(|_| Err(damaged()))
        })??;
        for failure in &failures {
            warn(py, failure, "images")?;
        }
        Ok(images)
    }

    /// Return every vector drawing of the PDF, page by page: the paths it
    /// fills or strokes, with their colors and lines.
    #[pyfunction]
    #[pyo3(signature = (path, *, password = None))]
    fn extract_drawings(
        py: Python<'_>,
        path: Source,
        password: Option<String>,
    ) -> PyResult<Vec<PageDrawing>> {
        let password = password_candidates(py, password)?;
        let (drawings, failures) = work(py, || {
            let data = path.load()?;
            in_new_thread(move || extract_page_drawings(&data, password.as_deref()))
                .unwrap_or_else(|_| Err(damaged()))
        })??;
        for failure in &failures {
            warn(py, failure, "drawings")?;
        }
        Ok(drawings)
    }

    /// Return the document information of the PDF: title, author and dates.
    #[pyfunction]
    #[pyo3(signature = (path, *, password = None))]
    fn metadata(py: Python<'_>, path: Source, password: Option<String>) -> PyResult<Metadata> {
        let password = password_candidates(py, password)?;
        let (info, xmp) = work(py, || {
            let data = path.load()?;
            in_new_thread(move || read_info(&data, password.as_deref()))
                .unwrap_or_else(|_| Err(damaged()))
        })??;
        let info = info.unwrap_or_default();
        let date = |date: Option<Date>| date.map(|date| to_datetime(py, date)).transpose();
        // What the information dictionary leaves out comes from XMP.
        let from_xmp = |value: fn(&Xmp) -> Option<String>| xmp.as_ref().and_then(value);
        let xmp_date = |value: fn(&Xmp) -> Option<Date>| xmp.as_ref().and_then(value);
        Ok(Metadata {
            title: info.title().or_else(|| from_xmp(Xmp::title)),
            author: info.author().or_else(|| from_xmp(Xmp::author)),
            subject: info.subject().or_else(|| from_xmp(Xmp::subject)),
            keywords: info.keywords().or_else(|| from_xmp(Xmp::keywords)),
            creator: info.creator().or_else(|| from_xmp(Xmp::creator)),
            producer: info.producer().or_else(|| from_xmp(Xmp::producer)),
            creation_date: date(
                info.creation_date()
                    .or_else(|| xmp_date(Xmp::creation_date)),
            )?,
            modification_date: date(
                info.modification_date()
                    .or_else(|| xmp_date(Xmp::modification_date)),
            )?,
            xmp: xmp.as_ref().map(|xmp| xmp.xml().to_string()),
        })
    }

    /// Return the size and rotation of every page of the PDF.
    #[pyfunction]
    #[pyo3(signature = (path, *, password = None))]
    fn page_info(
        py: Python<'_>,
        path: Source,
        password: Option<String>,
    ) -> PyResult<Vec<PageInfo>> {
        let password = password_candidates(py, password)?;
        let (info, damaged_pages) = work(py, || {
            let data = path.load()?;
            in_new_thread(move || read_page_info(&data, password.as_deref()))
                .unwrap_or_else(|_| Err(damaged()))
        })??;
        let reason = "the page may be damaged, so its size and rotation may be wrong";
        for page in damaged_pages {
            warn_page(
                py,
                page,
                format!("Could not read page {page}: {reason}"),
                reason,
            )?;
        }
        Ok(info)
    }

    /// Return the number of pages of the PDF.
    #[pyfunction]
    #[pyo3(signature = (path, *, password = None))]
    fn page_count(py: Python<'_>, path: Source, password: Option<String>) -> PyResult<usize> {
        let password = password_candidates(py, password)?;
        work(py, || {
            let data = path.load()?;
            in_new_thread(move || count_pages(&data, password.as_deref()))
                .unwrap_or_else(|_| Err(damaged()))
        })?
    }

    // The pages of a document of `count` pages that `pages`, counted from 1,
    // name, from 0; all of them if `pages` is `None`.
    fn page_indexes(pages: Option<Vec<i64>>, count: usize) -> PyResult<Vec<usize>> {
        let Some(pages) = pages else {
            return Ok((0..count).collect());
        };
        pages
            .into_iter()
            .map(|page| {
                usize::try_from(page)
                    .ok()
                    .filter(|&page| (1..=count).contains(&page))
                    .map(|page| page - 1)
                    .ok_or_else(|| {
                        let pages = if count == 1 { "page" } else { "pages" };
                        PyIndexError::new_err(format!(
                            "There is no page {page}: the PDF has {count} {pages}"
                        ))
                    })
            })
            .collect()
    }

    // An engine error while saving, as a Python exception.
    fn save_error(error: ozaru_engine::base::Error) -> PyErr {
        match error.kind() {
            EngineError::PasswordRequired => password_error(PROTECTED),
            EngineError::EncryptedUpdate => PyValueError::new_err(
                "Could not save the changes at the end of the PDF: it is protected with a \
                 password, and ozaru can't add to it yet: save it with incremental=False",
            ),
            EngineError::DamagedUpdate => PyValueError::new_err(
                "Could not save the changes at the end of the PDF: the file is damaged: \
                 save it with incremental=False to repair it",
            ),
            EngineError::PageNotFound => PyIndexError::new_err("There is no such page"),
            EngineError::InvalidOutline
            | EngineError::InvalidPageLabels
            | EngineError::InvalidBox
            | EngineError::InvalidAttachment
            | EngineError::NoPagesLeft => {
                let message = error.to_string();
                let mut letters = message.chars();
                let first = letters.next().map(|c| c.to_uppercase().to_string());
                PyValueError::new_err(format!("{}{}", first.unwrap_or_default(), letters.as_str()))
            }
            _ => PyValueError::new_err(format!("Could not save the PDF: {error}")),
        }
    }

    // The numbers, from 1, of the damaged pages of `document`, which are
    // saved empty.
    fn damaged_pages(document: &Document<'_>) -> Vec<usize> {
        let pages = document.pages().iter().enumerate();
        pages
            .filter(|(_, page)| page.is_damaged())
            .map(|(index, _)| index + 1)
            .collect()
    }

    // Warns about the damaged pages of a document saved to another file.
    fn warn_damaged(py: Python<'_>, pages: &[usize]) -> PyResult<()> {
        let reason = "the page is damaged, so it was saved empty";
        for &page in pages {
            warn_page(
                py,
                page,
                format!("Could not read page {page}: {reason}"),
                reason,
            )?;
        }
        Ok(())
    }

    // How pages are drawn and saved, read from the arguments of Python.
    #[derive(Clone, Copy)]
    struct Drawing {
        scale: f64,
        annotations: bool,
        // From the top left of the visible area, as boxes of words are.
        clip: Option<(f64, f64, f64, f64)>,
        transparent: bool,
        picture: PictureOptions,
    }

    impl Drawing {
        #[allow(clippy::too_many_arguments)]
        fn read(
            scale: f64,
            dpi: Option<f64>,
            format: &str,
            quality: i64,
            gray: bool,
            alpha: bool,
            clip: Option<(f64, f64, f64, f64)>,
            annotations: bool,
        ) -> PyResult<Self> {
            let scale = match dpi {
                Some(dpi) if dpi.is_finite() && dpi > 0.0 => dpi / 72.0,
                Some(dpi) => {
                    return Err(PyValueError::new_err(format!(
                        "dpi must be a positive number, not {dpi}"
                    )));
                }
                None => scale,
            };
            if !scale.is_finite() || scale <= 0.0 {
                return Err(PyValueError::new_err(format!(
                    "The scale must be a positive number, not {scale}"
                )));
            }
            if !(1..=100).contains(&quality) {
                return Err(PyValueError::new_err(format!(
                    "quality goes from 1 to 100, not {quality}"
                )));
            }
            let format = match format.to_ascii_lowercase().as_str() {
                "png" => PictureFormat::Png,
                "jpeg" | "jpg" => PictureFormat::Jpeg(quality as u8),
                "bmp" => PictureFormat::Bmp,
                "pnm" | "ppm" | "pgm" => PictureFormat::Pnm,
                "tiff" | "tif" => PictureFormat::Tiff,
                other => {
                    return Err(PyValueError::new_err(format!(
                        "format is \"png\", \"jpeg\", \"bmp\", \"pnm\" or \"tiff\", not {other:?}"
                    )));
                }
            };
            if let Some((x0, y0, x1, y1)) = clip
                && !(x1 > x0 && y1 > y0 && [x0, y0, x1, y1].iter().all(|v| v.is_finite()))
            {
                return Err(PyValueError::new_err(
                    "clip is (x0, y0, x1, y1) with x1 > x0 and y1 > y0",
                ));
            }
            let dpi = (scale * 72.0).round().clamp(1.0, 65_535.0) as u16;
            Ok(Self {
                scale,
                annotations,
                clip,
                transparent: alpha,
                picture: PictureOptions {
                    format,
                    gray,
                    alpha,
                    dpi: Some(dpi),
                    ..PictureOptions::default()
                },
            })
        }

        // The extension of the files it makes.
        fn extension(&self) -> &'static str {
            match self.picture.format {
                PictureFormat::Png => "png",
                PictureFormat::Jpeg(_) => "jpg",
                PictureFormat::Bmp => "bmp",
                PictureFormat::Pnm if self.picture.gray => "pgm",
                PictureFormat::Pnm => "ppm",
                PictureFormat::Tiff => "tif",
            }
        }
    }

    // Page `index` of `document` drawn and saved as `drawing` says, and whether
    // the page is damaged. `number` is how the caller counts it, for messages.
    fn draw_page_of(
        document: &mut Document<'_>,
        index: usize,
        number: i64,
        drawing: &Drawing,
    ) -> PyResult<(Vec<u8>, bool)> {
        let page = document
            .page(index)
            .cloned()
            .ok_or_else(|| PyIndexError::new_err(format!("There is no page {number}")))?;
        let limits = document.limits();
        let area = page.crop_box();
        let clip = drawing.clip.map(|(x0, y0, x1, y1)| {
            Rectangle::new(area.left + x0, area.top - y1, area.left + x1, area.top - y0)
        });
        let options = RenderOptions {
            scale: drawing.scale,
            annotations: drawing.annotations,
            clip,
            transparent: drawing.transparent,
            ..RenderOptions::default()
        };
        let scale = drawing.scale;
        let pixmap =
            draw_page(document.resolver(), &page, &options, limits).map_err(|error| match error
                .kind()
            {
                EngineError::LimitExceeded(_) => PyValueError::new_err(format!(
                    "Page {number} would be too large to draw at scale {scale}: use a smaller scale"
                )),
                EngineError::InvalidBox => {
                    PyValueError::new_err(format!("The clip is outside page {number}"))
                }
                _ => PyValueError::new_err(format!("Could not draw page {number}: {error}")),
            })?;
        let file = pixmap.encode(&drawing.picture).ok_or_else(|| {
            PyValueError::new_err(format!(
                "Page {number} is too large for a JPEG at scale {scale} (65,535 pixels a side): \
                 use a smaller scale or another format"
            ))
        })?;
        Ok((file, page.is_damaged()))
    }

    // Page `number` of the document drawn and saved, and whether it is damaged.
    fn draw_one_page(
        data: &[u8],
        password: Option<&[Vec<u8>]>,
        number: i64,
        drawing: &Drawing,
    ) -> PyResult<(Vec<u8>, bool)> {
        let mut document = unlocked_document(data, password)?;
        let index = page_indexes(Some(vec![number]), document.page_count())?[0];
        draw_page_of(&mut document, index, number, drawing)
    }

    /// Draw a page of the PDF as a picture, with `scale` pixels for each point
    /// (1 is 72 dots per inch, 2 is 144) or `dpi` dots per inch.
    ///
    /// `format` is `"png"` (the default), `"jpeg"` (with `quality` from 1 to
    /// 100), `"bmp"`, `"pnm"` or `"tiff"`. `gray` draws it in shades of gray;
    /// `alpha` leaves the paper transparent (in PNG and TIFF). `clip` draws
    /// only the box `(x0, y0, x1, y1)`, in points from the top left of the
    /// page, as boxes of words are. Annotations and form widgets are drawn
    /// unless `annotations` is false.
    #[pyfunction]
    #[pyo3(signature = (path, page, *, scale = 1.0, dpi = None, format = "png", quality = 85, gray = false, alpha = false, clip = None, annotations = true, password = None))]
    #[allow(clippy::too_many_arguments)]
    fn render_page<'py>(
        py: Python<'py>,
        path: Source,
        page: i64,
        scale: f64,
        dpi: Option<f64>,
        format: &str,
        quality: i64,
        gray: bool,
        alpha: bool,
        clip: Option<(f64, f64, f64, f64)>,
        annotations: bool,
        password: Option<String>,
    ) -> PyResult<Bound<'py, PyBytes>> {
        let drawing = Drawing::read(scale, dpi, format, quality, gray, alpha, clip, annotations)?;
        let password = password_candidates(py, password)?;
        let (file, damaged) = work(py, || {
            let data = path.load()?;
            in_new_thread(move || draw_one_page(&data, password.as_deref(), page, &drawing))
                .unwrap_or_else(|_| Err(damaged()))
        })??;
        if damaged {
            let reason = "the page is damaged, so it was drawn empty";
            warn_page(
                py,
                usize::try_from(page).unwrap_or(0),
                format!("Could not read page {page}: {reason}"),
                reason,
            )?;
        }
        Ok(PyBytes::new(py, &file))
    }

    /// Draw pages of the PDF (all of them, or `pages`, counted from 1) as
    /// picture files in `folder`, several at once, and return their paths in
    /// the order of the pages. They are named `page-1.png`, `page-2.png`...
    /// (with `prefix` instead of `page`). The other arguments are those of
    /// `render_page`.
    #[pyfunction]
    #[pyo3(signature = (path, folder, *, pages = None, scale = 1.0, dpi = None, format = "png", quality = 85, gray = false, alpha = false, annotations = true, prefix = "page", password = None))]
    #[allow(clippy::too_many_arguments)]
    fn render_pages(
        py: Python<'_>,
        path: Source,
        folder: PathBuf,
        pages: Option<Vec<i64>>,
        scale: f64,
        dpi: Option<f64>,
        format: &str,
        quality: i64,
        gray: bool,
        alpha: bool,
        annotations: bool,
        prefix: &str,
        password: Option<String>,
    ) -> PyResult<Vec<PathBuf>> {
        let drawing = Drawing::read(scale, dpi, format, quality, gray, alpha, None, annotations)?;
        if prefix.contains(['/', '\\']) || prefix.is_empty() {
            return Err(PyValueError::new_err(
                "prefix is the start of the file names, without folders",
            ));
        }
        let password = password_candidates(py, password)?;
        let prefix = prefix.to_string();
        let (paths, damaged) = work(py, || {
            let data = path.load()?;
            if folder.exists() && !folder.is_dir() {
                return Err(PyValueError::new_err(format!(
                    "{} is a file, not a folder",
                    folder.display()
                )));
            }
            fs::create_dir_all(&folder).map_err(|e| io_error(e, &folder, "create"))?;
            let count = unlocked_document(&data, password.as_deref())?.page_count();
            let indexes = page_indexes(pages, count)?;
            let workers = std::thread::available_parallelism()
                .map_or(1, |n| n.get())
                .min(indexes.len())
                .max(1);
            let next = std::sync::atomic::AtomicUsize::new(0);
            let deadline = deadline::current();
            let results: Vec<PyResult<Vec<(usize, PathBuf, bool)>>> = std::thread::scope(|scope| {
                let handles: Vec<_> = (0..workers)
                    .map(|_| {
                        let (data, password, indexes, next, folder, prefix) =
                            (&data, &password, &indexes, &next, &folder, &prefix);
                        let drawing = &drawing;
                        std::thread::Builder::new()
                            .stack_size(64 << 20)
                            .spawn_scoped(scope, move || {
                                let _deadline = deadline::enter(deadline);
                                let mut document = unlocked_document(data, password.as_deref())?;
                                let mut done = Vec::new();
                                loop {
                                    let at =
                                        next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                    let Some(&index) = indexes.get(at) else { break };
                                    let number = index + 1;
                                    let (file, damaged) =
                                        draw_page_of(&mut document, index, number as i64, drawing)?;
                                    let path = folder
                                        .join(format!("{prefix}-{number}.{}", drawing.extension()));
                                    write_file(&path, &file)?;
                                    done.push((at, path, damaged));
                                }
                                Ok(done)
                            })
                            .expect("a thread starts")
                    })
                    .collect();
                handles
                    .into_iter()
                    .map(|handle| handle.join().unwrap_or_else(|_| Err(damaged())))
                    .collect()
            });
            let mut done = Vec::new();
            for result in results {
                done.extend(result?);
            }
            done.sort_by_key(|(at, _, _)| *at);
            let damaged: Vec<usize> = done
                .iter()
                .filter(|(_, _, damaged)| *damaged)
                .map(|(at, _, _)| indexes[*at] + 1)
                .collect();
            Ok((
                done.into_iter()
                    .map(|(_, path, _)| path)
                    .collect::<Vec<_>>(),
                damaged,
            ))
        })??;
        let reason = "the page is damaged, so it was drawn empty";
        for page in damaged {
            warn_page(
                py,
                page,
                format!("Could not read page {page}: {reason}"),
                reason,
            )?;
        }
        Ok(paths)
    }

    // The document, with the pages at `indexes` turned by `degrees`, saved,
    // and its damaged pages. A page named twice is turned once.
    fn rotate_pages(
        data: &[u8],
        password: Option<&[Vec<u8>]>,
        pages: Option<Vec<i64>>,
        degrees: i64,
        incremental: bool,
    ) -> PyResult<(Vec<u8>, Vec<usize>)> {
        let mut document = unlocked_document(data, password)?;
        let mut indexes = page_indexes(pages, document.page_count())?;
        indexes.sort_unstable();
        indexes.dedup();
        let damaged = damaged_pages(&document);
        let mut editor = Editor::new(&mut document).map_err(save_error)?;
        for index in indexes {
            editor.rotate_page(index, degrees).map_err(save_error)?;
        }
        let saved = if incremental {
            editor.save_incremental()
        } else {
            editor.save()
        };
        Ok((saved.map_err(save_error)?, damaged))
    }

    /// A layer of the PDF (optional content): content a viewer can show or
    /// hide.
    #[pyclass(frozen, module = "ozaru")]
    struct Layer {
        /// The name a viewer shows. Several layers can share one.
        #[pyo3(get)]
        name: String,
        /// Whether the PDF opens with it shown.
        #[pyo3(get)]
        visible: bool,
        /// Whether the PDF asks viewers not to let it be switched.
        #[pyo3(get)]
        locked: bool,
        /// What it is for: `View`, `Design`, or both.
        #[pyo3(get)]
        intents: Vec<String>,
    }

    #[pymethods]
    impl Layer {
        fn __repr__(&self) -> String {
            format!(
                "Layer(name={:?}, visible={})",
                self.name,
                if self.visible { "True" } else { "False" }
            )
        }
    }

    fn to_layer(layer: EngineLayer) -> Layer {
        Layer {
            name: layer.name,
            visible: layer.visible,
            locked: layer.locked,
            intents: layer.intents,
        }
    }

    /// Return the layers of the PDF (optional content), in the order it lists
    /// them, with whether it opens with each shown. Empty if it has none.
    ///
    /// What a layer hides isn't extracted, searched or drawn; change what
    /// shows with `set_layers`.
    #[pyfunction]
    #[pyo3(signature = (path, *, password = None))]
    fn layers(py: Python<'_>, path: Source, password: Option<String>) -> PyResult<Vec<Layer>> {
        let password = password_candidates(py, password)?;
        let found = work(py, || {
            let data = path.load()?;
            in_new_thread(move || {
                let mut document = unlocked_document(&data, password.as_deref())?;
                let catalog = document.catalog().dictionary().clone();
                Ok(read_layers(document.resolver(), &catalog))
            })
            .unwrap_or_else(|_| Err(damaged()))
        })??;
        Ok(found.into_iter().map(to_layer).collect())
    }

    // The names of `value`: one, as a string, or several.
    fn layer_names(value: Option<&Bound<'_, PyAny>>) -> PyResult<Vec<String>> {
        match value {
            None => Ok(Vec::new()),
            Some(value) if value.is_instance_of::<PyString>() => Ok(vec![value.extract()?]),
            Some(value) => value.extract(),
        }
    }

    /// Show and hide layers of the PDF, by name, and save the result to
    /// `output`: the PDF then opens with them so, in viewers and in ozaru.
    /// `show` and `hide` are a name or several; every layer with the name
    /// changes. With `incremental`, the change is added at the end of the
    /// file, which keeps its signatures.
    #[pyfunction]
    #[pyo3(signature = (path, output, *, show = None, hide = None, password = None, incremental = false))]
    #[allow(clippy::too_many_arguments)]
    fn set_layers(
        py: Python<'_>,
        path: Source,
        output: PathBuf,
        show: Option<&Bound<'_, PyAny>>,
        hide: Option<&Bound<'_, PyAny>>,
        password: Option<String>,
        incremental: bool,
    ) -> PyResult<()> {
        let show = layer_names(show)?;
        let hide = layer_names(hide)?;
        if let Some(both) = show.iter().find(|name| hide.contains(name)) {
            return Err(PyValueError::new_err(format!(
                "The layer {both:?} can't be both shown and hidden"
            )));
        }
        let password = password_candidates(py, password)?;
        work(py, || {
            let data = path.load()?;
            let saved = in_new_thread(move || {
                let mut document = unlocked_document(&data, password.as_deref())?;
                let catalog = document.catalog().dictionary().clone();
                let layers = read_layers(document.resolver(), &catalog);
                if let Some(unknown) = show
                    .iter()
                    .chain(&hide)
                    .find(|name| !layers.iter().any(|layer| &layer.name == *name))
                {
                    let names: Vec<String> = layers
                        .iter()
                        .map(|layer| format!("{:?}", layer.name))
                        .collect();
                    return Err(PyValueError::new_err(if names.is_empty() {
                        "The PDF has no layers".to_string()
                    } else {
                        format!(
                            "The PDF has no layer {unknown:?}; it has {}",
                            names.join(", ")
                        )
                    }));
                }
                let changes: Vec<_> = layers
                    .iter()
                    .filter_map(|layer| {
                        if show.contains(&layer.name) {
                            Some((layer.id, true))
                        } else if hide.contains(&layer.name) {
                            Some((layer.id, false))
                        } else {
                            None
                        }
                    })
                    .collect();
                let mut editor = Editor::new(&mut document).map_err(save_error)?;
                editor.set_layers(&changes).map_err(save_error)?;
                if incremental {
                    editor.save_incremental()
                } else {
                    editor.save()
                }
                .map_err(save_error)
            })
            .unwrap_or_else(|_| Err(damaged()))?;
            write_file(&output, &saved)
        })?
    }

    /// An element of the PDF's tags (its structure tree): a heading, a
    /// paragraph, a figure, a table and so on, with the elements inside it.
    #[pyclass(frozen, module = "ozaru")]
    struct Tag {
        /// The standard kind: `Document`, `H1`, `P`, `Figure`, `Table`, `TR`,
        /// `TD`, `L`, `LI`, `Link`, `Span`... after the PDF's role map.
        #[pyo3(get)]
        kind: String,
        /// The name the PDF gives it, before the role map (`Heading1`, say).
        #[pyo3(get)]
        tag: String,
        /// Its title, if it has one.
        #[pyo3(get)]
        title: Option<String>,
        /// The alternate description, for figures and the like.
        #[pyo3(get)]
        alt: Option<String>,
        /// The language of its content, such as `en-US`, if it says.
        #[pyo3(get)]
        language: Option<String>,
        /// The text that stands for its content, if it gives one.
        #[pyo3(get)]
        actual_text: Option<String>,
        /// What an abbreviation in it stands for.
        #[pyo3(get)]
        expansion: Option<String>,
        /// The pages its content is on, counted from 1.
        #[pyo3(get)]
        pages: Vec<usize>,
        /// Its text, in the tags' reading order.
        #[pyo3(get)]
        text: String,
        /// The elements inside it, in reading order.
        #[pyo3(get)]
        children: Vec<Py<Tag>>,
        // Its object, to edit it with `set_tags`; `None` if it is written
        // inside its parent.
        id: Option<ozaru_engine::syntax::ObjectId>,
    }

    #[pymethods]
    impl Tag {
        fn __repr__(&self) -> String {
            let mut text: String = self.text.chars().take(40).collect();
            if text.len() < self.text.len() {
                text.push_str("...");
            }
            format!("Tag(kind={:?}, text={:?})", self.kind, text)
        }

        // Equal tags are the same element of the same file, as far as can be
        // told: a key of `set_tags`.
        fn __eq__(&self, other: &Bound<'_, PyAny>) -> bool {
            other.cast::<Tag>().is_ok_and(|other| {
                let other = other.get();
                self.id.is_some() && self.id == other.id && self.tag == other.tag
            })
        }

        fn __hash__(&self) -> u64 {
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            std::hash::Hash::hash(
                &(self.id.map(|id| (id.number, id.generation)), &self.tag),
                &mut hasher,
            );
            std::hash::Hasher::finish(&hasher)
        }
    }

    // A tag read in the engine's thread, before it becomes a `Tag`.
    struct TagFound {
        element: TagElement,
        pages: Vec<usize>,
        text: String,
        children: Vec<TagFound>,
    }

    fn tag_found(element: &TagElement, texts: &HashMap<(usize, i64), String>) -> TagFound {
        let mut pages: Vec<usize> = element.page.into_iter().collect();
        let mut children = Vec::new();
        for node in &element.children {
            match node {
                TagNode::Element(child) => {
                    let child = tag_found(child, texts);
                    pages.extend(&child.pages);
                    children.push(child);
                }
                TagNode::Content {
                    page: Some(page), ..
                }
                | TagNode::Object {
                    page: Some(page), ..
                } => pages.push(*page),
                _ => {}
            }
        }
        pages.sort_unstable();
        pages.dedup();
        TagFound {
            element: TagElement {
                id: element.id,
                kind: element.kind.clone(),
                tag: element.tag.clone(),
                title: element.title.clone(),
                language: element.language.clone(),
                alt: element.alt.clone(),
                actual_text: element.actual_text.clone(),
                expansion: element.expansion.clone(),
                page: element.page,
                children: Vec::new(),
            },
            pages,
            text: element_text(element, texts),
            children,
        }
    }

    fn to_tag(py: Python<'_>, found: TagFound) -> PyResult<Py<Tag>> {
        let children = found
            .children
            .into_iter()
            .map(|child| to_tag(py, child))
            .collect::<PyResult<_>>()?;
        let element = found.element;
        Py::new(
            py,
            Tag {
                kind: element.kind,
                tag: element.tag,
                title: element.title,
                alt: element.alt,
                language: element.language,
                actual_text: element.actual_text,
                expansion: element.expansion,
                pages: found.pages.into_iter().map(|page| page + 1).collect(),
                text: found.text,
                children,
                id: element.id,
            },
        )
    }

    /// Return the PDF's tags (its structure tree): the top elements, each
    /// with the ones inside it, in reading order. Empty if it isn't tagged.
    ///
    /// Each element brings its text, read in the tags' order rather than
    /// the page's; page headers and other artifacts aren't in any.
    #[pyfunction]
    #[pyo3(signature = (path, *, password = None))]
    fn tags(py: Python<'_>, path: Source, password: Option<String>) -> PyResult<Vec<Py<Tag>>> {
        let password = password_candidates(py, password)?;
        let found = work(py, || {
            let data = path.load()?;
            in_new_thread(move || {
                let mut document = unlocked_document(&data, password.as_deref())?;
                let Some(tags) = read_tags(&mut document) else {
                    return Ok(Vec::new());
                };
                let texts = tag_texts(&mut document, &tags);
                Ok(tags
                    .roots
                    .iter()
                    .map(|root| tag_found(root, &texts))
                    .collect::<Vec<_>>())
            })
            .unwrap_or_else(|_| Err(damaged()))
        })??;
        found.into_iter().map(|root| to_tag(py, root)).collect()
    }

    // The changes `value` asks for an element: a dictionary of `alt`,
    // `title`, `language`, `actual_text` and `expansion`, each a text or
    // `None` to remove it.
    fn tag_changes(value: &Bound<'_, PyAny>) -> PyResult<TagChanges> {
        let entries = value.cast::<PyDict>().map_err(|_| {
            pyo3::exceptions::PyTypeError::new_err(
                "The changes of a tag are a dict, such as {\"alt\": \"A chart\"}",
            )
        })?;
        let mut changes = TagChanges::default();
        for (key, text) in entries.iter() {
            let key: String = key.extract()?;
            let text: Option<String> = text.extract()?;
            let slot = match key.as_str() {
                "alt" => &mut changes.alt,
                "title" => &mut changes.title,
                "language" => &mut changes.language,
                "actual_text" => &mut changes.actual_text,
                "expansion" => &mut changes.expansion,
                _ => {
                    return Err(PyValueError::new_err(format!(
                        "A tag has no {key:?} to change: use alt, title, language, actual_text \
                         or expansion"
                    )));
                }
            };
            *slot = Some(text);
        }
        Ok(changes)
    }

    /// Change the tags of the PDF (its structure tree) and save the result to
    /// `output`. `changes` gives, for tags read with `ozaru.tags` from this
    /// PDF, their new `alt`, `title`, `language`, `actual_text` or
    /// `expansion`; `None` removes one. `language` sets the language of the
    /// whole document. With `incremental`, the change is added at the end of
    /// the file, which keeps its signatures.
    #[pyfunction]
    #[pyo3(signature = (path, output, changes = None, *, language = None, password = None, incremental = false))]
    #[allow(clippy::too_many_arguments)]
    fn set_tags(
        py: Python<'_>,
        path: Source,
        output: PathBuf,
        changes: Option<&Bound<'_, PyAny>>,
        language: Option<String>,
        password: Option<String>,
        incremental: bool,
    ) -> PyResult<()> {
        let mut edits = Vec::new();
        if let Some(changes) = changes {
            let pairs: Vec<(Bound<'_, PyAny>, Bound<'_, PyAny>)> = match changes.cast::<PyDict>() {
                Ok(dict) => dict.iter().collect(),
                Err(_) => changes.extract()?,
            };
            for (tag, change) in pairs {
                let tag = tag.cast::<Tag>().map_err(|_| {
                    pyo3::exceptions::PyTypeError::new_err(
                        "The keys of changes are tags read with ozaru.tags",
                    )
                })?;
                let tag = tag.get();
                let Some(id) = tag.id else {
                    return Err(PyValueError::new_err(format!(
                        "The {} tag is written inside the one above it, and can't be changed yet",
                        tag.kind
                    )));
                };
                edits.push((id, tag.tag.clone(), tag_changes(&change)?));
            }
        }
        let password = password_candidates(py, password)?;
        work(py, || {
            let data = path.load()?;
            let saved = in_new_thread(move || {
                let mut document = unlocked_document(&data, password.as_deref())?;
                let mut editor = Editor::new(&mut document).map_err(save_error)?;
                for (id, tag, changes) in &edits {
                    // The element must still be the one read.
                    let same = editor.object(*id).ok().is_some_and(|object| {
                        object
                            .as_dictionary()
                            .and_then(|element| element.get("S"))
                            .and_then(|kind| kind.as_name())
                            .is_some_and(|kind| kind.as_bytes() == tag.as_bytes())
                    });
                    if !same {
                        return Err(PyValueError::new_err(format!(
                            "The {tag} tag isn't one of this PDF: read the tags from the same file"
                        )));
                    }
                    editor.set_tag(*id, changes).map_err(save_error)?;
                }
                if let Some(language) = &language {
                    editor.set_language(Some(language)).map_err(save_error)?;
                }
                if incremental {
                    editor.save_incremental()
                } else {
                    editor.save()
                }
                .map_err(save_error)
            })
            .unwrap_or_else(|_| Err(damaged()))?;
            write_file(&output, &saved)
        })?
    }

    /// Turn pages of the PDF clockwise and save the result to another file.
    #[pyfunction]
    #[pyo3(signature = (path, output, degrees, *, pages = None, password = None, incremental = false))]
    fn rotate(
        py: Python<'_>,
        path: Source,
        output: PathBuf,
        degrees: i64,
        pages: Option<Vec<i64>>,
        password: Option<String>,
        incremental: bool,
    ) -> PyResult<()> {
        if degrees % 90 != 0 {
            return Err(PyValueError::new_err(format!(
                "Pages can only be turned by a multiple of 90 degrees, not {degrees}"
            )));
        }
        let password = password_candidates(py, password)?;
        let damaged = work(py, || {
            let data = path.load()?;
            let (saved, damaged) = in_new_thread(move || {
                rotate_pages(&data, password.as_deref(), pages, degrees, incremental)
            })
            .unwrap_or_else(|_| Err(damaged()))?;
            write_file(&output, &saved)?;
            Ok::<_, PyErr>(damaged)
        })??;
        warn_damaged(py, &damaged)
    }

    // The document with only the pages at `indexes`, in that order, saved,
    // and the damaged pages among them, by their number in the original.
    fn select_and_save(
        document: &mut Document<'_>,
        indexes: &[usize],
    ) -> PyResult<(Vec<u8>, Vec<usize>)> {
        let damaged = indexes
            .iter()
            .filter(|&&index| document.page(index).is_some_and(Page::is_damaged))
            .map(|index| index + 1)
            .collect();
        let mut editor = Editor::new(document).map_err(save_error)?;
        editor.select_pages(indexes).map_err(save_error)?;
        Ok((editor.save().map_err(save_error)?, damaged))
    }

    /// Save some pages of the PDF, in the order given, to another file.
    #[pyfunction]
    #[pyo3(signature = (path, output, pages, *, password = None))]
    fn extract_pages(
        py: Python<'_>,
        path: Source,
        output: PathBuf,
        pages: Vec<i64>,
        password: Option<String>,
    ) -> PyResult<()> {
        if pages.is_empty() {
            return Err(PyValueError::new_err(
                "No pages to save: pages needs at least one page number",
            ));
        }
        let password = password_candidates(py, password)?;
        let damaged = work(py, || {
            let data = path.load()?;
            let (saved, damaged) = in_new_thread(move || {
                let mut document = unlocked_document(&data, password.as_deref())?;
                let indexes = page_indexes(Some(pages), document.page_count())?;
                select_and_save(&mut document, &indexes)
            })
            .unwrap_or_else(|_| Err(damaged()))?;
            write_file(&output, &saved)?;
            Ok::<_, PyErr>(damaged)
        })??;
        // A damaged page saved twice is reported once.
        let mut warned = damaged;
        warned.sort_unstable();
        warned.dedup();
        warn_damaged(py, &warned)
    }

    // The name of each part of a PDF split in `parts`: its name with the
    // number of the part, padded so the files sort in order.
    fn part_paths(path: Option<&Path>, folder: &Path, parts: usize) -> Vec<PathBuf> {
        let stem = path
            .and_then(Path::file_stem)
            .map_or_else(|| "part".into(), |stem| stem.to_string_lossy());
        let width = parts.to_string().len();
        (1..=parts)
            .map(|part| folder.join(format!("{stem}-{part:0width$}.pdf")))
            .collect()
    }

    // Saves the document in parts of `size` pages into `folder`, and gives
    // the files written and the damaged pages.
    fn split_document(
        data: &[u8],
        password: Option<&[Vec<u8>]>,
        path: Option<&Path>,
        folder: &Path,
        size: usize,
    ) -> PyResult<(Vec<PathBuf>, Vec<usize>)> {
        let mut document = unlocked_document(data, password)?;
        // The folder is made once the PDF can be read.
        if folder.exists() && !folder.is_dir() {
            return Err(PyNotADirectoryError::new_err((
                ENOTDIR,
                "Not a directory",
                folder.to_string_lossy().into_owned(),
            )));
        }
        fs::create_dir_all(folder).map_err(|e| io_error(e, folder, "create"))?;
        let count = document.page_count();
        let parts = count.div_ceil(size);
        let paths = part_paths(path, folder, parts);
        let mut damaged = Vec::new();
        for (part, output) in paths.iter().enumerate() {
            let first = part * size;
            let indexes: Vec<usize> = (first..count.min(first + size)).collect();
            let (saved, part_damaged) = select_and_save(&mut document, &indexes)?;
            write_file(output, &saved)?;
            damaged.extend(part_damaged);
        }
        Ok((paths, damaged))
    }

    /// Save the PDF as several files in a folder, one for each page or group of pages.
    #[pyfunction]
    #[pyo3(signature = (path, folder, *, pages_per_file = 1, password = None))]
    fn split(
        py: Python<'_>,
        path: Source,
        folder: PathBuf,
        pages_per_file: i64,
        password: Option<String>,
    ) -> PyResult<Vec<PathBuf>> {
        let Some(size) = usize::try_from(pages_per_file)
            .ok()
            .filter(|&size| size > 0)
        else {
            return Err(PyValueError::new_err(format!(
                "pages_per_file must be 1 or more, not {pages_per_file}"
            )));
        };
        let password = password_candidates(py, password)?;
        let (paths, damaged) = work(py, || {
            let data = path.load()?;
            in_new_thread(move || {
                split_document(&data, password.as_deref(), path.name(), &folder, size)
            })
            .unwrap_or_else(|_| Err(damaged()))
        })??;
        warn_damaged(py, &damaged)?;
        Ok(paths)
    }

    // An error opening one of several files, with its path first in the
    // message.
    fn in_file(error: PyErr, label: &str) -> PyErr {
        Python::attach(|py| {
            let message = format!("{label}: {}", error.value(py));
            if error.is_instance_of::<PasswordError>(py) {
                PasswordError::new_err(message)
            } else {
                PyValueError::new_err(message)
            }
        })
    }

    // The documents of `files`, joined in order and saved, and the numbers of
    // their damaged pages in the joined document.
    fn merge_documents(
        files: &[(String, Arc<Vec<u8>>)],
        password: Option<&[Vec<u8>]>,
    ) -> PyResult<(Vec<u8>, Vec<usize>)> {
        let mut documents = Vec::with_capacity(files.len());
        for (label, data) in files {
            // The password is for the files that need one: an encrypted file
            // that opens without it is opened so.
            let document = match unlocked_document(data, None) {
                Err(error)
                    if password.is_some()
                        && Python::attach(|py| error.is_instance_of::<PasswordError>(py)) =>
                {
                    unlocked_document(data, password)
                }
                result => result,
            };
            documents.push(document.map_err(|e| in_file(e, label))?);
        }
        let mut damaged = Vec::new();
        let mut before = 0;
        for document in &documents {
            damaged.extend(
                damaged_pages(document)
                    .into_iter()
                    .map(|page| page + before),
            );
            before += document.page_count();
        }
        let (first, others) = documents.split_first_mut().expect("there is always a file");
        let mut editor = Editor::new(first).map_err(save_error)?;
        for other in others {
            let pages: Vec<usize> = (0..other.page_count()).collect();
            editor.import_pages(other, &pages).map_err(save_error)?;
        }
        Ok((editor.save().map_err(save_error)?, damaged))
    }

    /// Join several PDFs into one file, in the order given.
    #[pyfunction]
    #[pyo3(signature = (paths, output, *, password = None))]
    fn merge(
        py: Python<'_>,
        paths: Vec<Source>,
        output: PathBuf,
        password: Option<String>,
    ) -> PyResult<()> {
        if paths.is_empty() {
            return Err(PyValueError::new_err(
                "No PDFs to join: paths needs at least one file",
            ));
        }
        let password = password_candidates(py, password)?;
        let damaged = work(py, || {
            let files = paths
                .into_iter()
                .map(|source| source.load().map(|data| (source.label(), data)))
                .collect::<PyResult<Vec<_>>>()?;
            let (saved, damaged) =
                in_new_thread(move || merge_documents(&files, password.as_deref()))
                    .unwrap_or_else(|_| Err(damaged()))?;
            write_file(&output, &saved)?;
            Ok::<_, PyErr>(damaged)
        })??;
        warn_damaged(py, &damaged)
    }

    // Edits the PDF at `path` with pages of `source`: both are opened (the
    // source with its own password, or the same one), `change` edits the first
    // and gets the second, and the result is saved to `output`.
    fn edit_with_source(
        py: Python<'_>,
        path: Source,
        output: PathBuf,
        source: Source,
        password: Option<String>,
        source_password: Option<String>,
        change: impl FnOnce(&mut Editor<'_, '_>, &mut Document<'_>) -> PyResult<()> + Send + 'static,
    ) -> PyResult<()> {
        let passwords = password_candidates(py, password.clone())?;
        let source_passwords = password_candidates(py, source_password.or(password))?;
        let (label, source_label) = (path.label(), source.label());
        let damaged = work(py, || {
            let data = path.load()?;
            let other = source.load()?;
            let (saved, damaged) = in_new_thread(move || {
                let mut document = unlocked_document(&data, passwords.as_deref())
                    .map_err(|e| in_file(e, &label))?;
                let damaged = damaged_pages(&document);
                let mut other = unlocked_document(&other, source_passwords.as_deref())
                    .map_err(|e| in_file(e, &source_label))?;
                let mut editor = Editor::new(&mut document).map_err(save_error)?;
                change(&mut editor, &mut other)?;
                Ok((editor.save().map_err(save_error)?, damaged))
            })
            .unwrap_or_else(|_| Err(damaged()))?;
            write_file(&output, &saved)?;
            Ok::<_, PyErr>(damaged)
        })??;
        warn_damaged(py, &damaged)
    }

    // The place before which pages go, from 1 to one past the last page: a
    // place counted from 0, or the end.
    fn place_before(at: Option<i64>, count: usize, what: &str) -> PyResult<usize> {
        match at {
            None => Ok(count),
            Some(at) => usize::try_from(at)
                .ok()
                .filter(|&at| (1..=count + 1).contains(&at))
                .map(|at| at - 1)
                .ok_or_else(|| {
                    PyIndexError::new_err(format!(
                        "There is no place {at} for {what}: the PDF has {count} pages, so it goes \
                         from 1 to {}",
                        count + 1
                    ))
                }),
        }
    }

    /// Put pages of another PDF into the PDF, before page `at` (the end by
    /// default), and save the result to `output`.
    ///
    /// `pages` are the pages of `source` to put in, counted from 1 (all by
    /// default). The pages of the PDF keep their bookmarks, forms and destinations;
    /// only the page labels are removed if the new pages come before others.
    #[pyfunction]
    #[pyo3(name = "insert_pages", signature = (path, output, source, *, at = None, pages = None, password = None, source_password = None))]
    #[allow(clippy::too_many_arguments)]
    fn insert_pages(
        py: Python<'_>,
        path: Source,
        output: PathBuf,
        source: Source,
        at: Option<i64>,
        pages: Option<Vec<i64>>,
        password: Option<String>,
        source_password: Option<String>,
    ) -> PyResult<()> {
        edit_with_source(
            py,
            path,
            output,
            source,
            password,
            source_password,
            move |editor, other| {
                let place = place_before(at, editor.page_count(), "the pages")?;
                let chosen = page_indexes(pages, other.page_count())?;
                editor
                    .insert_pages(place, other, &chosen)
                    .map_err(save_error)
            },
        )
    }

    /// Replace pages of the PDF with pages of another PDF and save the result to
    /// `output`.
    ///
    /// The `count` pages from page `at` are replaced by the `pages` of `source`
    /// (all by default; `count` is how many of them by default). The pages that
    /// go aren't in the file, and since bookmarks and destinations may point at
    /// them, those of the PDF are removed.
    #[pyfunction]
    #[pyo3(name = "replace_pages", signature = (path, output, source, *, at, count = None, pages = None, password = None, source_password = None))]
    #[allow(clippy::too_many_arguments)]
    fn replace_pages(
        py: Python<'_>,
        path: Source,
        output: PathBuf,
        source: Source,
        at: i64,
        count: Option<usize>,
        pages: Option<Vec<i64>>,
        password: Option<String>,
        source_password: Option<String>,
    ) -> PyResult<()> {
        edit_with_source(
            py,
            path,
            output,
            source,
            password,
            source_password,
            move |editor, other| {
                let total = editor.page_count();
                let first = usize::try_from(at)
                    .ok()
                    .filter(|&at| (1..=total).contains(&at))
                    .map(|at| at - 1)
                    .ok_or_else(|| {
                        PyIndexError::new_err(format!(
                            "There is no page {at} to replace: the PDF has {total} pages"
                        ))
                    })?;
                let chosen = page_indexes(pages, other.page_count())?;
                let count = count.unwrap_or(chosen.len());
                if first + count > total {
                    return Err(PyIndexError::new_err(format!(
                        "Can't replace {count} pages from page {at}: the PDF has {total} pages"
                    )));
                }
                if chosen.is_empty() {
                    return Err(PyValueError::new_err(
                        "There are no pages to put in place of the ones replaced",
                    ));
                }
                editor
                    .replace_pages(first, count, other, &chosen)
                    .map_err(save_error)
            },
        )
    }

    /// Move pages of the PDF to before page `to` (the end by default) and save
    /// the result to `output`.
    ///
    /// `pages` are counted from 1 and go in the order given; the others keep
    /// theirs. Nothing is left out, so bookmarks, forms and destinations follow
    /// the pages; only the page labels are removed.
    #[pyfunction]
    #[pyo3(name = "move_pages", signature = (path, output, pages, *, to = None, password = None))]
    fn move_pages(
        py: Python<'_>,
        path: Source,
        output: PathBuf,
        pages: Vec<i64>,
        to: Option<i64>,
        password: Option<String>,
    ) -> PyResult<()> {
        run_edit(py, path, output, password, false, move |editor, areas| {
            let chosen = page_indexes(Some(pages), areas.len())?;
            let place = place_before(to, areas.len(), "the pages")?;
            editor.move_pages(&chosen, place).map_err(save_error)
        })
    }

    /// A bookmark: an entry of the outline a viewer shows beside the pages.
    #[pyclass(frozen, module = "ozaru")]
    struct Bookmark {
        #[pyo3(get)]
        title: String,
        /// How deep it is, from 1 for the top ones.
        #[pyo3(get)]
        level: usize,
        /// The page it goes to, counted from 1, if it goes to one of the PDF.
        #[pyo3(get)]
        page: Option<usize>,
        /// The address it opens, if it is a link.
        #[pyo3(get)]
        uri: Option<String>,
        /// Whether a viewer shows its children.
        #[pyo3(get)]
        open: bool,
    }

    #[pymethods]
    impl Bookmark {
        fn __eq__(&self, other: &Bound<'_, PyAny>) -> PyResult<bool> {
            match other.cast::<Self>() {
                Ok(other) => Ok(self.fields() == other.get().fields()),
                Err(_) => Ok(false),
            }
        }

        fn __hash__(&self, py: Python<'_>) -> PyResult<isize> {
            self.fields().into_pyobject(py)?.hash()
        }

        fn __repr__(&self, py: Python<'_>) -> PyResult<String> {
            let title = PyString::new(py, &self.title).repr()?;
            Ok(format!(
                "Bookmark(title={title}, level={}, page={:?}, open={})",
                self.level,
                self.page,
                py_bool(self.open)
            ))
        }
    }

    impl Bookmark {
        fn fields(&self) -> (&str, usize, Option<usize>, Option<&str>, bool) {
            (
                &self.title,
                self.level,
                self.page,
                self.uri.as_deref(),
                self.open,
            )
        }
    }

    /// A named destination: a name that links can use to go to a page.
    #[pyclass(frozen, module = "ozaru")]
    struct NamedDestination {
        #[pyo3(get)]
        name: String,
        /// The page it goes to, counted from 1, if it is one of the PDF.
        #[pyo3(get)]
        page: Option<usize>,
    }

    #[pymethods]
    impl NamedDestination {
        fn __eq__(&self, other: &Bound<'_, PyAny>) -> bool {
            other
                .cast::<Self>()
                .is_ok_and(|other| (&self.name, self.page) == (&other.get().name, other.get().page))
        }

        fn __hash__(&self, py: Python<'_>) -> PyResult<isize> {
            (&self.name, self.page).into_pyobject(py)?.hash()
        }

        fn __repr__(&self, py: Python<'_>) -> PyResult<String> {
            let name = PyString::new(py, &self.name).repr()?;
            Ok(format!(
                "NamedDestination(name={name}, page={:?})",
                self.page
            ))
        }
    }

    // The longest name made for a file, in bytes: systems take 255, and a number
    // may be added.
    const MAX_NAME: usize = 200;

    // The last part of `name`, without what makes a file name dangerous.
    fn safe_file_name(name: &str) -> String {
        let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
        let kept: String = last
            .chars()
            // Control characters, and those that turn the text around, which
            // make `exe.pdf` look like another thing.
            .filter(|&c| {
                !c.is_control()
                    && !matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
            })
            .map(|c| if "<>:\"|?*".contains(c) { '_' } else { c })
            .collect();
        let kept = kept
            .trim_start_matches(['.', ' '])
            .trim_end_matches(['.', ' ']);
        if kept.is_empty() {
            return "attachment".to_string();
        }
        let mut safe = kept.to_string();
        if safe.len() > MAX_NAME {
            // The extension stays, if it is a short one.
            let dot = safe.rfind('.').filter(|dot| safe.len() - dot <= 20);
            let extension = dot.map_or(String::new(), |dot| safe[dot..].to_string());
            let mut end = MAX_NAME - extension.len();
            while !safe.is_char_boundary(end) {
                end -= 1;
            }
            safe.truncate(end);
            safe.push_str(&extension);
        }
        // Windows takes these for devices, whatever their extension is.
        let stem = safe
            .split('.')
            .next()
            .unwrap_or_default()
            .trim_end()
            .to_ascii_uppercase();
        let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            || (stem.len() == 4
                && (stem.starts_with("COM") || stem.starts_with("LPT"))
                && stem.ends_with(|c: char| c.is_ascii_digit()));
        if device {
            safe.insert(0, '_');
        }
        safe
    }

    /// A certificate carried by a signature, as it says: nothing is verified.
    #[pyclass(frozen, module = "ozaru")]
    struct Certificate {
        /// Whom it names: the common name, or else the organization or email.
        #[pyo3(get)]
        name: Option<String>,
        /// The attributes of its subject, such as `CN`, `O` and `C`.
        #[pyo3(get)]
        subject: HashMap<String, String>,
        /// Who issued it.
        #[pyo3(get)]
        issuer_name: Option<String>,
        #[pyo3(get)]
        issuer: HashMap<String, String>,
        /// In hexadecimal.
        #[pyo3(get)]
        serial_number: String,
        #[pyo3(get)]
        not_before: Option<Py<PyAny>>,
        #[pyo3(get)]
        not_after: Option<Py<PyAny>>,
        /// The kind of its public key, such as `RSA 2048`.
        #[pyo3(get)]
        key: String,
        encoded: Vec<u8>,
    }

    #[pymethods]
    impl Certificate {
        /// The certificate as it is encoded (DER).
        #[getter]
        fn der<'py>(&self, py: Python<'py>) -> Bound<'py, PyBytes> {
            PyBytes::new(py, &self.encoded)
        }

        fn __repr__(&self) -> String {
            format!(
                "Certificate(name={:?}, issuer_name={:?})",
                self.name.as_deref().unwrap_or(""),
                self.issuer_name.as_deref().unwrap_or("")
            )
        }
    }

    /// A digital signature of a PDF, as the file says: nothing is verified.
    #[pyclass(frozen, module = "ozaru")]
    struct Signature {
        /// The name of its form field.
        #[pyo3(get)]
        field: String,
        /// The page that shows it, from 1.
        #[pyo3(get)]
        page: Option<usize>,
        /// Who signed: the name in the certificate, or else the one the
        /// signing program wrote.
        #[pyo3(get)]
        signer: Option<String>,
        #[pyo3(get)]
        reason: Option<String>,
        #[pyo3(get)]
        location: Option<String>,
        #[pyo3(get)]
        contact: Option<String>,
        /// When the signer's computer says it was signed.
        #[pyo3(get)]
        date: Option<Py<PyAny>>,
        /// Whether it carries the time stamp of an authority.
        #[pyo3(get)]
        timestamped: bool,
        /// The time that authority gives.
        #[pyo3(get)]
        timestamp: Option<Py<PyAny>>,
        /// Whether it is a time stamp of the document, not a signature.
        #[pyo3(get)]
        is_document_timestamp: bool,
        /// For a certification, what may still change: `no_changes`, `forms`
        /// or `annotations`.
        #[pyo3(get)]
        certification: Option<&'static str>,
        /// Whether it covers the whole file. If not, the file changed after
        /// signing.
        #[pyo3(get)]
        covers_whole_file: bool,
        /// Whether everything added after signing, if anything, is validation
        /// data or document time stamps, which keep signatures checkable and
        /// change nothing that was signed.
        #[pyo3(get)]
        only_validation_after: bool,
        /// How many bytes of the file it covers.
        #[pyo3(get)]
        signed_length: Option<usize>,
        /// The format, such as `adbe.pkcs7.detached`.
        #[pyo3(get)]
        format: String,
        /// The hash used, such as `SHA-256`.
        #[pyo3(get)]
        digest: Option<String>,
        /// The signer's certificate.
        #[pyo3(get)]
        certificate: Option<Py<Certificate>>,
        all: Vec<Py<Certificate>>,
    }

    #[pymethods]
    impl Signature {
        /// Every certificate the signature carries.
        #[getter]
        fn certificates(&self, py: Python<'_>) -> Vec<Py<Certificate>> {
            self.all.iter().map(|c| c.clone_ref(py)).collect()
        }

        fn __repr__(&self) -> String {
            format!(
                "Signature(field={:?}, signer={:?}, covers_whole_file={})",
                self.field,
                self.signer.as_deref().unwrap_or(""),
                if self.covers_whole_file {
                    "True"
                } else {
                    "False"
                }
            )
        }
    }

    fn to_certificate(py: Python<'_>, found: &EngineCertificate) -> PyResult<Py<Certificate>> {
        let attributes = |name: &CertificateName| name.attributes.iter().cloned().collect();
        let date = |date: Option<Date>| date.map(|date| to_datetime(py, date)).transpose();
        Py::new(
            py,
            Certificate {
                name: found.subject.common_name().map(str::to_string),
                subject: attributes(&found.subject),
                issuer_name: found.issuer.common_name().map(str::to_string),
                issuer: attributes(&found.issuer),
                serial_number: found.serial.iter().map(|b| format!("{b:02x}")).collect(),
                not_before: date(found.not_before)?,
                not_after: date(found.not_after)?,
                key: found.key.clone(),
                encoded: found.der.clone(),
            },
        )
    }

    fn to_signature(py: Python<'_>, found: EngineSignature) -> PyResult<Signature> {
        let date = |date: Option<Date>| date.map(|date| to_datetime(py, date)).transpose();
        let all = found
            .certificates
            .iter()
            .map(|certificate| to_certificate(py, certificate))
            .collect::<PyResult<Vec<_>>>()?;
        let signer = found
            .signer_certificate()
            .and_then(|certificate| certificate.subject.common_name())
            .map(str::to_string)
            .or_else(|| found.name.clone());
        Ok(Signature {
            signer,
            certificate: found
                .signer
                .and_then(|index| all.get(index))
                .map(|certificate| certificate.clone_ref(py)),
            all,
            date: date(found.date.or(found.signing_time))?,
            timestamp: date(found.timestamp)?,
            timestamped: found.timestamped,
            is_document_timestamp: found.is_document_timestamp,
            certification: found.certification.map(|level| match level {
                1 => "no_changes",
                3 => "annotations",
                _ => "forms",
            }),
            covers_whole_file: found.covers_whole_file,
            only_validation_after: found.only_validation_after,
            signed_length: found.signed_length,
            format: found.subfilter,
            digest: found.digest,
            field: found.field,
            page: found.page.map(|page| page + 1),
            reason: found.reason,
            location: found.location,
            contact: found.contact,
        })
    }

    /// Return the digital signatures of the PDF, in the order they were made.
    /// Empty if it isn't signed.
    ///
    /// Nothing is verified: this is what the file says. A signature listed here
    /// may be forged, and its certificate made by anyone.
    #[pyfunction]
    #[pyo3(signature = (path, *, password = None))]
    fn signatures(
        py: Python<'_>,
        path: Source,
        password: Option<String>,
    ) -> PyResult<Vec<Signature>> {
        let password = password_candidates(py, password)?;
        let found = work(py, || {
            let data = path.load()?;
            in_new_thread(move || {
                let mut document = unlocked_document(&data, password.as_deref())?;
                Ok(read_signatures(&mut document))
            })
            .unwrap_or_else(|_| Err(damaged()))
        })??;
        found
            .into_iter()
            .map(|signature| to_signature(py, signature))
            .collect()
    }

    /// What checking a signature found. See `verify_signatures`.
    #[pyclass(frozen, module = "ozaru")]
    struct SignatureCheck {
        #[pyo3(get)]
        signature: Py<Signature>,
        /// Whether the signed bytes are unchanged and the holder of the
        /// signer's key signed them.
        #[pyo3(get)]
        intact: bool,
        /// Whether the signer's certificate leads to one you trust.
        #[pyo3(get)]
        trusted: bool,
        /// Whether nothing was added to the file after signing.
        #[pyo3(get)]
        covers_whole_file: bool,
        /// Whether the time stamp was checked and comes from an authority you
        /// trust.
        #[pyo3(get)]
        timestamp_trusted: bool,
        /// Whether, when asked with `revocation`, every certificate from the
        /// signer's to the trusted one was found not revoked.
        #[pyo3(get)]
        revocation_checked: bool,
        /// Whether a certificate on the way was revoked. Such a signature isn't
        /// trusted.
        #[pyo3(get)]
        revoked: bool,
        /// Whether anything was added after signing that isn't validation
        /// data or a document time stamp.
        #[pyo3(get)]
        changed_after: bool,
        #[pyo3(get)]
        problems: Vec<String>,
        revocation_asked: bool,
    }

    #[pymethods]
    impl SignatureCheck {
        /// Intact, trusted, and nothing changed after signing but validation
        /// data and document time stamps. Revocation counts only if it was
        /// asked for: then it must be checked.
        #[getter]
        fn ok(&self) -> bool {
            self.intact
                && self.trusted
                && !self.changed_after
                && (self.revocation_checked || !self.revocation_asked)
        }

        fn __repr__(&self) -> String {
            let word = |value: bool| if value { "True" } else { "False" };
            format!(
                "SignatureCheck(ok={}, intact={}, trusted={}, covers_whole_file={})",
                word(self.ok()),
                word(self.intact),
                word(self.trusted),
                word(self.covers_whole_file)
            )
        }
    }

    // The certificates of `trusted`: one or several, each the bytes or the
    // path of a file, in PEM or DER.
    fn trusted_certificates(
        py: Python<'_>,
        trusted: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Vec<EngineCertificate>> {
        let Some(trusted) = trusted else {
            return Ok(Vec::new());
        };
        let single = trusted.is_instance_of::<PyString>()
            || trusted.is_instance_of::<PyBytes>()
            || trusted.hasattr("__fspath__")?;
        let items: Vec<Bound<'_, PyAny>> = if single {
            vec![trusted.clone()]
        } else {
            trusted.try_iter()?.collect::<PyResult<_>>()?
        };
        let invalid = || PyValueError::new_err("A certificate can't be read");
        let decode = py.import("base64")?.getattr("b64decode")?;
        let mut certificates = Vec::new();
        for item in items {
            let data = match item.cast::<PyBytes>() {
                Ok(bytes) => bytes.as_bytes().to_vec(),
                Err(_) => {
                    let path: PathBuf = item.extract()?;
                    std::fs::read(&path).map_err(|e| io_error(e, &path, "read"))?
                }
            };
            let text = String::from_utf8_lossy(&data);
            let mut blocks = text.split("-----BEGIN CERTIFICATE-----").skip(1).peekable();
            if blocks.peek().is_none() {
                certificates.push(EngineCertificate::read(&data).ok_or_else(invalid)?);
                continue;
            }
            for block in blocks {
                let (body, _) = block
                    .split_once("-----END CERTIFICATE-----")
                    .ok_or_else(invalid)?;
                let der: Vec<u8> = decode.call1((body,)).map_err(|_| invalid())?.extract()?;
                certificates.push(EngineCertificate::read(&der).ok_or_else(invalid)?);
            }
        }
        Ok(certificates)
    }

    fn now_in_utc(py: Python<'_>) -> PyResult<Date> {
        let datetime = py.import("datetime")?;
        let utc = datetime.getattr("timezone")?.getattr("utc")?;
        let now = datetime.getattr("datetime")?.call_method1("now", (utc,))?;
        let part = |name: &str| now.getattr(name)?.extract::<u8>();
        Ok(Date {
            year: now.getattr("year")?.extract()?,
            month: part("month")?,
            day: part("day")?,
            hour: part("hour")?,
            minute: part("minute")?,
            second: part("second")?,
            utc_offset: Some(0),
        })
    }

    /// Check the digital signatures of the PDF: that what they sign wasn't
    /// changed, and that their certificates lead to one in `trusted`, which is
    /// one or several certificates, as bytes or paths, in PEM or DER. ozaru has
    /// no list of authorities of its own: without `trusted`, nothing is.
    ///
    /// Certificates are checked at the time of a trusted time stamp, or else
    /// now. With `revocation`, ozaru also checks that none was revoked, with
    /// the validation data in the file and in the signatures; with `online`
    /// too, it asks the servers that the certificates name for what is
    /// missing.
    #[pyfunction]
    #[pyo3(signature = (path, *, trusted = None, password = None, revocation = false, online = false))]
    fn verify_signatures(
        py: Python<'_>,
        path: Source,
        trusted: Option<&Bound<'_, PyAny>>,
        password: Option<String>,
        revocation: bool,
        online: bool,
    ) -> PyResult<Vec<SignatureCheck>> {
        if online && !revocation {
            return Err(PyValueError::new_err(
                "online asks servers about revocation: it needs revocation=True",
            ));
        }
        let trusted = trusted_certificates(py, trusted)?;
        let now = now_in_utc(py)?;
        let password = password_candidates(py, password)?;
        let found = work(py, || {
            let data = path.load()?;
            in_new_thread(move || {
                let mut document = unlocked_document(&data, password.as_deref())?;
                let signatures = read_signatures(&mut document);
                let mut known = read_validation_data(&mut document);
                if online {
                    let fetched = gather_validation_data(&signatures, &known, now, false)?;
                    known.merge(&fetched);
                }
                Ok(signatures
                    .into_iter()
                    .map(|signature| {
                        deadline::check();
                        let check = verify_signature_with(
                            &signature, &data, &trusted, now, &known, revocation,
                        );
                        (signature, check)
                    })
                    .collect::<Vec<_>>())
            })
            .unwrap_or_else(|_| Err(damaged()))
        })??;
        found
            .into_iter()
            .map(|(signature, check)| {
                let covers_whole_file = signature.covers_whole_file;
                let changed_after = !signature.only_validation_after;
                Ok(SignatureCheck {
                    signature: Py::new(py, to_signature(py, signature)?)?,
                    intact: check.intact,
                    trusted: check.trusted,
                    covers_whole_file,
                    timestamp_trusted: check.timestamp_trusted,
                    revocation_checked: check.revocation_checked,
                    revoked: check.revoked,
                    changed_after,
                    problems: check.problems,
                    revocation_asked: revocation,
                })
            })
            .collect()
    }

    // Asks a server with `ozaru._fetch._authority`: a POST of `body` with its
    // `content_type`, or a GET.
    fn ask_server(
        py: Python<'_>,
        url: &str,
        body: Option<&[u8]>,
        content_type: Option<&str>,
    ) -> PyResult<Vec<u8>> {
        let body = body.map(|body| PyBytes::new(py, body));
        py.import("ozaru._fetch")?
            .getattr("_authority")?
            .call1((url, body, content_type))?
            .extract()
    }

    // The most certificates whose revocation is asked about at once.
    const MAX_ASKED: usize = 50;

    // Gathers what shows whether the certificates of `signatures` were revoked
    // and isn't in `known`: the certificates of their chains, and the answers
    // of the OCSP servers, or else the CRLs, that the certificates name. With
    // `strict`, a certificate whose servers all fail is an error; one that
    // names none is passed over.
    fn gather_validation_data(
        signatures: &[EngineSignature],
        known: &ValidationData,
        now: Date,
        strict: bool,
    ) -> PyResult<ValidationData> {
        let mut found = ValidationData::default();
        let mut asked = 0;
        for signature in signatures {
            let mut have = known.clone();
            have.merge(&found);
            for (certificate, issuer) in revocation_pairs(signature, &have) {
                deadline::check();
                for der in [&certificate.der, &issuer.der] {
                    if !have.certificates.contains(der) && !found.certificates.contains(der) {
                        found.certificates.push(der.clone());
                    }
                }
                let mut ocsps = have.ocsps.clone();
                ocsps.extend(found.ocsps.iter().cloned());
                let mut crls = have.crls.clone();
                crls.extend(found.crls.iter().cloned());
                let answered = |ocsps: &[Vec<u8>], crls: &[Vec<u8>]| {
                    !matches!(
                        revocation_status(&certificate, &issuer, ocsps, crls, now),
                        Revocation::Unknown(_)
                    )
                };
                if answered(&ocsps, &crls) {
                    continue;
                }
                asked += 1;
                if asked > MAX_ASKED {
                    if !strict {
                        return Ok(found);
                    }
                    return Err(PyValueError::new_err(format!(
                        "More than {MAX_ASKED} certificates to ask about"
                    )));
                }
                let mut failures = Vec::new();
                let request = ocsp_request(&certificate, &issuer);
                let mut done = false;
                for url in certificate.ocsp_urls().iter().take(4) {
                    let answer = Python::attach(|py| {
                        ask_server(py, url, Some(&request), Some("application/ocsp-request"))
                    });
                    match answer {
                        Ok(answer) if answered(std::slice::from_ref(&answer), &[]) => {
                            found.ocsps.push(answer);
                            done = true;
                            break;
                        }
                        Ok(_) => failures.push(format!("{url} gave no usable answer")),
                        Err(error) => failures.push(format!("{url}: {error}")),
                    }
                }
                if !done {
                    for url in certificate.crl_urls().iter().take(4) {
                        match Python::attach(|py| ask_server(py, url, None, None)) {
                            Ok(list) if answered(&[], std::slice::from_ref(&list)) => {
                                found.crls.push(list);
                                done = true;
                                break;
                            }
                            Ok(_) => failures.push(format!("{url} gave no usable list")),
                            Err(error) => failures.push(format!("{url}: {error}")),
                        }
                    }
                }
                if !done && strict && !failures.is_empty() {
                    let name = certificate
                        .subject
                        .common_name()
                        .unwrap_or("a certificate")
                        .to_string();
                    return Err(PyValueError::new_err(format!(
                        "No server said whether the certificate of {name} was revoked: {}",
                        failures.join("; ")
                    )));
                }
            }
        }
        Ok(found)
    }

    // A time stamp authority: the URL of its server, or a function that is
    // given a request and returns the answer.
    enum Authority {
        Server(String),
        Function(Py<PyAny>),
    }

    impl Authority {
        fn read(value: &Bound<'_, PyAny>) -> PyResult<Self> {
            if let Ok(url) = value.extract::<String>() {
                let lower = url.to_ascii_lowercase();
                if !lower.starts_with("http://") && !lower.starts_with("https://") {
                    return Err(PyValueError::new_err(format!(
                        "A time stamp authority is asked at an http or https URL, not {url:?}"
                    )));
                }
                return Ok(Self::Server(url));
            }
            if value.is_callable() {
                return Ok(Self::Function(value.clone().unbind()));
            }
            Err(pyo3::exceptions::PyTypeError::new_err(
                "timestamp must be the URL of a time stamp authority, or a function that takes \
                 a request and returns the answer",
            ))
        }

        // The answer to `request`. A Python exception is kept in `caught`, to
        // be raised again as it was.
        fn ask(&self, request: &[u8], caught: &Mutex<Option<PyErr>>) -> Result<Vec<u8>, String> {
            Python::attach(|py| {
                let answer = match self {
                    Self::Server(url) => {
                        ask_server(py, url, Some(request), Some("application/timestamp-query"))
                    }
                    Self::Function(function) => function
                        .call1(py, (PyBytes::new(py, request),))
                        .and_then(|value| value.extract::<Vec<u8>>(py)),
                };
                answer.map_err(|error| {
                    let text = error.to_string();
                    *caught.lock().unwrap_or_else(PoisonError::into_inner) = Some(error);
                    text
                })
            })
        }
    }

    fn signing_hash(hash: &str) -> PyResult<Hash> {
        match hash {
            "sha256" => Ok(Hash::Sha256),
            "sha384" => Ok(Hash::Sha384),
            "sha512" => Ok(Hash::Sha512),
            other => Err(PyValueError::new_err(format!(
                "\"{other}\" isn't a hash for signing: use sha256, sha384 or sha512"
            ))),
        }
    }

    fn nonce(py: Python<'_>) -> PyResult<[u8; 8]> {
        let random: Vec<u8> = py.import("os")?.call_method1("urandom", (8,))?.extract()?;
        Ok(random.try_into().unwrap_or_default())
    }

    // The files of `items`: none, one or several, each its bytes or its path.
    fn files_of(items: Option<&Bound<'_, PyAny>>) -> PyResult<Vec<Vec<u8>>> {
        let Some(items) = items else {
            return Ok(Vec::new());
        };
        if items.is_instance_of::<PyString>()
            || items.is_instance_of::<PyBytes>()
            || items.hasattr("__fspath__")?
        {
            return Ok(vec![bytes_or_path(items)?]);
        }
        items
            .try_iter()?
            .map(|item| bytes_or_path(&item?))
            .collect()
    }

    // Adds what shows that the certificates of the last signature of `file`
    // weren't revoked, asking the servers they name.
    fn with_validation_data(file: Vec<u8>, now: Date) -> PyResult<Vec<u8>> {
        let mut document = Document::open(&file).map_err(|_| damaged())?;
        let signatures = read_signatures(&mut document);
        let known = read_validation_data(&mut document);
        let last = signatures
            .into_iter()
            .max_by_key(|s| s.signed_length.unwrap_or(0))
            .into_iter()
            .collect::<Vec<_>>();
        let mut data = gather_validation_data(&last, &known, now, true)?;
        // The signer's own chain, also what needs no answer.
        if let Some(signature) = last.first() {
            for certificate in &signature.certificates {
                if !known.certificates.contains(&certificate.der)
                    && !data.certificates.contains(&certificate.der)
                {
                    data.certificates.push(certificate.der.clone());
                }
            }
        }
        if data.is_empty() {
            return Ok(file);
        }
        store_validation_data(&mut document, &data).map_err(sign_error)
    }

    // A file given as its bytes or its path.
    fn bytes_or_path(item: &Bound<'_, PyAny>) -> PyResult<Vec<u8>> {
        match item.cast::<PyBytes>() {
            Ok(bytes) => Ok(bytes.as_bytes().to_vec()),
            Err(_) => {
                let path: PathBuf = item.extract()?;
                std::fs::read(&path).map_err(|e| io_error(e, &path, "read"))
            }
        }
    }

    fn key_error(error: EngineKeyError) -> PyErr {
        match error {
            EngineKeyError::NeedsPassword => password_error(
                "The key is protected with a password: pass it with the key_password argument",
            ),
            EngineKeyError::WrongPassword => password_error("The password of the key is incorrect"),
            other => PyValueError::new_err(format!("The key can't be read: {other}")),
        }
    }

    fn sign_error(error: SignError) -> PyErr {
        match error {
            SignError::Pdf(error) => match error.kind() {
                EngineError::EncryptedUpdate => PyValueError::new_err(
                    "The PDF is protected with a password, and ozaru can't sign protected PDFs \
                     yet: remove the protection first",
                ),
                EngineError::DamagedUpdate => PyValueError::new_err(
                    "The PDF is damaged, so a signature can't be added to it: repair it first \
                     by saving it with ozaru",
                ),
                _ => save_error(error),
            },
            other => {
                let text = other.to_string();
                let mut chars = text.chars();
                let first = chars.next().map(|c| c.to_uppercase().collect::<String>());
                PyValueError::new_err(format!("{}{}", first.unwrap_or_default(), chars.as_str()))
            }
        }
    }

    /// Sign the PDF with a certificate and save the result to `output`.
    ///
    /// The signature is added at the end of the file, so the original bytes,
    /// and any signature they have, stay as they were.
    ///
    /// - `key`: the private key, as the bytes or the path of a `.p12` or
    ///   `.pfx` file, or of a PEM or DER file of the key (PKCS #8, PKCS #1 or
    ///   SEC 1), with `key_password` if it is protected. RSA and ECDSA keys
    ///   (P-256, P-384 and P-521) can sign.
    /// - `certificate`: the signer's certificate, if the key file doesn't have
    ///   it; `chain`: the certificates that lead from it to an authority, one
    ///   or several, as bytes or paths in PEM or DER. Those in the key file are
    ///   sent too.
    /// - `signer`: instead of `key`, a function that signs: it is given the
    ///   bytes to sign and returns their signature, made with `hash`: for RSA
    ///   with PKCS #1 v1.5, for ECDSA in DER. With it the key can stay in a
    ///   token, a smart card or a cloud service. It needs `certificate`.
    /// - `field`: the name of the signature field: an empty one of the form,
    ///   or a new one, by default `Signature1` or the next free number.
    /// - `page` and `rect`: where a new field shows, counted from 1, and its
    ///   box `(x0, y0, x1, y1)` in points from the top left corner of the
    ///   page. Without `rect` the signature is invisible. `text` is what the
    ///   box shows: by default who signed, when, and the reason and location.
    /// - `reason`, `location`, `contact` and `name`: what the signature says.
    /// - `certify`: certify the document, saying what may change afterwards:
    ///   `"no_changes"`, `"forms"` (filling in forms and signing) or
    ///   `"annotations"` (that and annotations). Only the first signature can.
    /// - `pades`: a PAdES signature (`ETSI.CAdES.detached`), as the European
    ///   rules for electronic signatures ask, instead of `adbe.pkcs7.detached`.
    /// - `hash`: `"sha256"`, `"sha384"` or `"sha512"`.
    /// - `timestamp`: a time stamp authority to stamp the signature (PAdES
    ///   B-T), which proves when it was made: the URL of its server, or a
    ///   function that takes the request, as bytes, and returns the answer.
    /// - `ltv`: keep in the file what shows that the certificates weren't
    ///   revoked, asked from the servers they name, so the signature can be
    ///   checked for years (PAdES B-LT).
    ///
    /// The private key is used by ozaru's own code, which isn't hardened
    /// against attackers who time it or measure its power from close by. That
    /// is fine on your own computer; a server that signs for others with a
    /// valuable key should use `signer` with a hardware token or a key service.
    #[pyfunction]
    #[pyo3(signature = (path, output, *, key = None, key_password = None, certificate = None, chain = None, signer = None, field = None, page = 1, rect = None, reason = None, location = None, contact = None, name = None, text = None, certify = None, pades = false, hash = "sha256", timestamp = None, ltv = false))]
    #[allow(clippy::too_many_arguments)]
    fn sign(
        py: Python<'_>,
        path: Source,
        output: PathBuf,
        key: Option<&Bound<'_, PyAny>>,
        key_password: Option<String>,
        certificate: Option<&Bound<'_, PyAny>>,
        chain: Option<&Bound<'_, PyAny>>,
        signer: Option<Py<PyAny>>,
        field: Option<String>,
        page: usize,
        rect: Option<(f64, f64, f64, f64)>,
        reason: Option<String>,
        location: Option<String>,
        contact: Option<String>,
        name: Option<String>,
        text: Option<String>,
        certify: Option<&str>,
        pades: bool,
        hash: &str,
        timestamp: Option<&Bound<'_, PyAny>>,
        ltv: bool,
    ) -> PyResult<()> {
        let hash = signing_hash(hash)?;
        let authority = timestamp.map(Authority::read).transpose()?;
        let certify = match certify {
            None => None,
            Some("no_changes") => Some(1),
            Some("forms") => Some(2),
            Some("annotations") => Some(3),
            Some(other) => {
                return Err(PyValueError::new_err(format!(
                    "certify must be \"no_changes\", \"forms\" or \"annotations\", not \"{other}\""
                )));
            }
        };
        if page == 0 {
            return Err(PyValueError::new_err("Pages are counted from 1"));
        }
        if let Some(callable) = &signer
            && !callable.bind(py).is_callable()
        {
            return Err(pyo3::exceptions::PyTypeError::new_err(
                "signer must be a function that takes bytes and returns their signature",
            ));
        }

        // The key, and the certificates: the given one first, then the key
        // file's, then the chain, each once.
        let mut certificates: Vec<Vec<u8>> = trusted_certificates(py, certificate)?
            .into_iter()
            .map(|c| c.der)
            .collect();
        let private = match (key, &signer) {
            (Some(_), Some(_)) => {
                return Err(PyValueError::new_err("Give either key or signer, not both"));
            }
            (None, None) => {
                return Err(PyValueError::new_err(
                    "Give the key to sign with, or a signer function",
                ));
            }
            (None, Some(_)) => None,
            (Some(key), None) => {
                let data = bytes_or_path(key)?;
                let read = read_key_file(&data, key_password.as_deref()).map_err(key_error)?;
                let private = read.key.ok_or_else(|| {
                    PyValueError::new_err("The key file has no private key, only certificates")
                })?;
                certificates.extend(read.certificates);
                Some(private)
            }
        };
        certificates.extend(trusted_certificates(py, chain)?.into_iter().map(|c| c.der));
        let mut unique: Vec<Vec<u8>> = Vec::new();
        for der in certificates {
            if !unique.contains(&der) {
                unique.push(der);
            }
        }
        let mut certificates = unique;
        if let Some(private) = &private {
            let at = certificates
                .iter()
                .position(|der| private.matches_certificate(der))
                .ok_or_else(|| {
                    PyValueError::new_err(if certificates.is_empty() {
                        "The key file has no certificate: pass it with the certificate argument"
                    } else {
                        "The private key isn't the one of the certificate"
                    })
                })?;
            let own = certificates.remove(at);
            certificates.insert(0, own);
        } else if certificates.is_empty() {
            return Err(PyValueError::new_err(
                "A signer function needs the signer's certificate: pass it with the certificate \
                 argument",
            ));
        }

        let random: Vec<u8> = py.import("os")?.call_method1("urandom", (32,))?.extract()?;
        let mut options = SignatureOptions::new(now_in_utc(py)?);
        options.field = field;
        options.page = page - 1;
        options.reason = reason;
        options.location = location;
        options.contact = contact;
        options.name = name;
        options.text = text.map(|t| t.lines().map(str::to_string).collect());
        options.certify = certify;
        options.pades = pades;
        options.hash = hash;
        options.nonce = nonce(py)?;
        let now = options.time;
        // A Python exception of the signer function, raised again as it was.
        let raised: Arc<Mutex<Option<PyErr>>> = Arc::new(Mutex::new(None));
        let caught = raised.clone();
        work(py, move || {
            let data = path.load()?;
            let signed = in_new_thread(move || {
                let mut document = unlocked_document(&data, None)?;
                if let Some((x0, y0, x1, y1)) = rect {
                    let pages = document.pages();
                    let area = pages.get(options.page).map(Page::crop_box).ok_or_else(|| {
                        PyIndexError::new_err(format!(
                            "There is no page {}: the PDF has {} pages",
                            options.page + 1,
                            pages.len()
                        ))
                    })?;
                    options.rect = Some([
                        area.left + x0.min(x1),
                        area.top - y0.max(y1),
                        area.left + x0.max(x1),
                        area.top - y0.min(y1),
                    ]);
                }
                let mut sign_with = |bytes: &[u8]| -> Result<Vec<u8>, String> {
                    match (&private, &signer) {
                        (Some(private), _) => private
                            .sign(hash, bytes, &random)
                            .ok_or_else(|| "the key can't sign".to_string()),
                        (None, Some(callable)) => Python::attach(|py| {
                            let result = callable
                                .call1(py, (PyBytes::new(py, bytes),))
                                .and_then(|value| value.extract::<Vec<u8>>(py));
                            result.map_err(|error| {
                                let text = error.to_string();
                                *caught.lock().unwrap_or_else(PoisonError::into_inner) =
                                    Some(error);
                                text
                            })
                        }),
                        (None, None) => Err("nothing to sign with".to_string()),
                    }
                };
                let mut stamp_with = |request: &[u8]| match &authority {
                    Some(authority) => authority.ask(request, &caught),
                    None => Err("no authority".to_string()),
                };
                let stamp: Option<&mut ozaru_engine::writer::Stamper<'_>> =
                    authority.is_some().then_some(&mut stamp_with);
                let signed = sign_document_stamped(
                    &mut document,
                    &certificates,
                    &options,
                    &mut sign_with,
                    stamp,
                )
                .map_err(sign_error)?;
                if ltv {
                    with_validation_data(signed, now)
                } else {
                    Ok(signed)
                }
            })
            .unwrap_or_else(|_| Err(damaged()))?;
            write_file(&output, &signed)
        })?
        .map_err(|error| {
            raised
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take()
                .unwrap_or(error)
        })
    }

    /// Add a document time stamp to the PDF and save the result to
    /// `output`: an authority's stamp of the whole file as it is, which proves
    /// that it existed then and keeps the signatures in it verifiable once
    /// their certificates expire (PAdES B-LTA).
    ///
    /// - `authority`: the URL of the time stamp authority's server, or a
    ///   function that takes the request, as bytes, and returns the answer.
    /// - `field`: the name of the new, invisible field, by default
    ///   `Timestamp1` or the next free number.
    /// - `hash`: `"sha256"`, `"sha384"` or `"sha512"`.
    #[pyfunction]
    #[pyo3(signature = (path, output, authority, *, field = None, hash = "sha256"))]
    fn timestamp(
        py: Python<'_>,
        path: Source,
        output: PathBuf,
        authority: &Bound<'_, PyAny>,
        field: Option<String>,
        hash: &str,
    ) -> PyResult<()> {
        let options = TimestampOptions {
            field,
            hash: signing_hash(hash)?,
            nonce: nonce(py)?,
        };
        let authority = Authority::read(authority)?;
        let raised: Arc<Mutex<Option<PyErr>>> = Arc::new(Mutex::new(None));
        let caught = raised.clone();
        work(py, move || {
            let data = path.load()?;
            let stamped = in_new_thread(move || {
                let mut document = unlocked_document(&data, None)?;
                timestamp_document(&mut document, &options, &mut |request: &[u8]| {
                    authority.ask(request, &caught)
                })
                .map_err(sign_error)
            })
            .unwrap_or_else(|_| Err(damaged()))?;
            write_file(&output, &stamped)
        })?
        .map_err(|error| {
            raised
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take()
                .unwrap_or(error)
        })
    }

    /// Keep in the PDF what shows that the certificates of its signatures
    /// weren't revoked, and save the result to `output`, so they can be
    /// checked once the authorities' servers are gone (PAdES B-LT). It is
    /// added at the end of the file and breaks no signature.
    ///
    /// - `certificates`, `ocsps` and `crls`: certificates, OCSP responses and
    ///   certificate revocation lists to add, each one or several, as bytes or
    ///   paths, in DER.
    /// - `online`: also ask the servers that the certificates name for what is
    ///   missing. A certificate whose servers don't answer raises
    ///   `ValueError`.
    #[pyfunction]
    #[pyo3(signature = (path, output, *, certificates = None, ocsps = None, crls = None, online = true))]
    fn add_validation_data(
        py: Python<'_>,
        path: Source,
        output: PathBuf,
        certificates: Option<&Bound<'_, PyAny>>,
        ocsps: Option<&Bound<'_, PyAny>>,
        crls: Option<&Bound<'_, PyAny>>,
        online: bool,
    ) -> PyResult<()> {
        let mut given = ValidationData {
            certificates: trusted_certificates(py, certificates)?
                .into_iter()
                .map(|c| c.der)
                .collect(),
            ocsps: files_of(ocsps)?,
            crls: files_of(crls)?,
        };
        let now = now_in_utc(py)?;
        work(py, move || {
            let data = path.load()?;
            let kept = in_new_thread(move || {
                let mut document = unlocked_document(&data, None)?;
                if online {
                    let signatures = read_signatures(&mut document);
                    let mut known = read_validation_data(&mut document);
                    known.merge(&given);
                    let fetched = gather_validation_data(&signatures, &known, now, true)?;
                    given.merge(&fetched);
                }
                store_validation_data(&mut document, &given).map_err(sign_error)
            })
            .unwrap_or_else(|_| Err(damaged()))?;
            write_file(&output, &kept)
        })?
    }

    /// A file attached to the PDF.
    #[pyclass(frozen, module = "ozaru")]
    struct Attachment {
        /// The name it has in the list of attachments of the PDF.
        #[pyo3(get)]
        name: String,
        /// The file name.
        #[pyo3(get)]
        filename: Option<String>,
        #[pyo3(get)]
        description: Option<String>,
        /// The media type, such as `text/plain`.
        #[pyo3(get)]
        mime_type: Option<String>,
        /// The size in bytes, as the PDF says it.
        #[pyo3(get)]
        size: Option<usize>,
        #[pyo3(get)]
        creation_date: Option<Py<PyAny>>,
        #[pyo3(get)]
        modification_date: Option<Py<PyAny>>,
        content: Option<Vec<u8>>,
    }

    #[pymethods]
    impl Attachment {
        /// A name to save the file with, made from `filename` or `name`: those
        /// come from the PDF and can be anything, such as `../../file`. This one
        /// is never a path, a hidden file or a name a system keeps for itself.
        #[getter]
        fn safe_name(&self) -> String {
            safe_file_name(self.filename.as_deref().unwrap_or(&self.name))
        }

        /// The contents of the file, or `None` if they can't be read.
        #[getter]
        fn data<'py>(&self, py: Python<'py>) -> Option<Bound<'py, PyBytes>> {
            self.content.as_ref().map(|data| PyBytes::new(py, data))
        }

        /// Write the file to `path`. Raises `ValueError` if `data` is `None`.
        fn save(&self, py: Python<'_>, path: &Bound<'_, PyAny>) -> PyResult<()> {
            let Some(content) = &self.content else {
                return Err(PyValueError::new_err(
                    "The contents of the attachment can't be read",
                ));
            };
            let path: PathBuf = path.extract()?;
            work(py, || write_file(&path, content))?
        }

        fn __repr__(&self, py: Python<'_>) -> PyResult<String> {
            let name = PyString::new(py, &self.name).repr()?;
            Ok(format!("Attachment(name={name}, size={:?})", self.size))
        }
    }

    // What the catalog gives for moving around, read in one pass.
    struct Navigation {
        bookmarks: Vec<ozaru_engine::document::Bookmark>,
        labels: Option<Vec<String>>,
        destinations: Vec<ozaru_engine::document::NamedDestination>,
        attachments: Vec<(ozaru_engine::document::Attachment, Option<Vec<u8>>)>,
    }

    fn read_navigation(data: &[u8], password: Option<&[Vec<u8>]>) -> PyResult<Navigation> {
        let mut document = unlocked_document(data, password)?;
        let attachments = document
            .attachments()
            .into_iter()
            .map(|attachment| {
                let content = attachment
                    .stream
                    .and_then(|id| document.resolver().stream_data(id).ok())
                    .map(|decoded| decoded.data);
                (attachment, content)
            })
            .collect();
        Ok(Navigation {
            bookmarks: document.outlines(),
            labels: document.page_labels(),
            destinations: document.named_destinations(),
            attachments,
        })
    }

    fn navigation(py: Python<'_>, path: Source, password: Option<String>) -> PyResult<Navigation> {
        let password = password_candidates(py, password)?;
        work(py, || {
            let data = path.load()?;
            in_new_thread(move || read_navigation(&data, password.as_deref()))
                .unwrap_or_else(|_| Err(damaged()))
        })?
    }

    fn to_bookmarks(found: Vec<ozaru_engine::document::Bookmark>) -> Vec<Bookmark> {
        found
            .into_iter()
            .map(|bookmark| Bookmark {
                title: bookmark.title,
                level: bookmark.level,
                page: bookmark.page.map(|page| page + 1),
                uri: bookmark.uri,
                open: bookmark.open,
            })
            .collect()
    }

    // The label of each of `count` pages: what the PDF says, or the page number.
    fn to_labels(labels: Option<Vec<String>>, count: usize) -> Vec<String> {
        labels.unwrap_or_else(|| (1..=count).map(|number| number.to_string()).collect())
    }

    fn to_destinations(
        found: Vec<ozaru_engine::document::NamedDestination>,
    ) -> Vec<NamedDestination> {
        found
            .into_iter()
            .map(|found| NamedDestination {
                name: found.name,
                page: found.page.map(|page| page + 1),
            })
            .collect()
    }

    fn to_attachments(
        py: Python<'_>,
        found: Vec<(ozaru_engine::document::Attachment, Option<Vec<u8>>)>,
    ) -> PyResult<Vec<Attachment>> {
        found
            .into_iter()
            .map(|(attachment, content)| {
                Ok(Attachment {
                    name: attachment.name,
                    filename: attachment.filename,
                    description: attachment.description,
                    mime_type: attachment.mime_type,
                    size: attachment.size,
                    creation_date: attachment.created.map(|d| to_datetime(py, d)).transpose()?,
                    modification_date: attachment
                        .modified
                        .map(|d| to_datetime(py, d))
                        .transpose()?,
                    content,
                })
            })
            .collect()
    }

    /// Return the bookmarks of the PDF in the order a viewer shows them, each
    /// followed by its children. Empty if it has none.
    #[pyfunction]
    #[pyo3(signature = (path, *, password = None))]
    fn bookmarks(
        py: Python<'_>,
        path: Source,
        password: Option<String>,
    ) -> PyResult<Vec<Bookmark>> {
        Ok(to_bookmarks(navigation(py, path, password)?.bookmarks))
    }

    /// Return the label of every page, as a viewer shows it: `i`, `ii`, `1`...
    /// It is the page number as text if the PDF has no page labels.
    #[pyfunction]
    #[pyo3(signature = (path, *, password = None))]
    fn page_labels(
        py: Python<'_>,
        path: Source,
        password: Option<String>,
    ) -> PyResult<Vec<String>> {
        let count = page_count(py, clone_source(&path), password.clone())?;
        Ok(to_labels(navigation(py, path, password)?.labels, count))
    }

    /// Return the named destinations of the PDF.
    #[pyfunction]
    #[pyo3(signature = (path, *, password = None))]
    fn named_destinations(
        py: Python<'_>,
        path: Source,
        password: Option<String>,
    ) -> PyResult<Vec<NamedDestination>> {
        Ok(to_destinations(
            navigation(py, path, password)?.destinations,
        ))
    }

    /// Return the files attached to the PDF, with their contents.
    #[pyfunction]
    #[pyo3(signature = (path, *, password = None))]
    fn attachments(
        py: Python<'_>,
        path: Source,
        password: Option<String>,
    ) -> PyResult<Vec<Attachment>> {
        to_attachments(py, navigation(py, path, password)?.attachments)
    }

    // Opens the PDF, lets `change` edit it, and saves the result to `output`.
    // `change` gets the crop box of every page, in default user space.
    fn run_edit(
        py: Python<'_>,
        path: Source,
        output: PathBuf,
        password: Option<String>,
        incremental: bool,
        change: impl FnOnce(&mut Editor<'_, '_>, &[Rectangle]) -> PyResult<()> + Send + 'static,
    ) -> PyResult<()> {
        let password = password_candidates(py, password)?;
        let damaged = work(py, || {
            let data = path.load()?;
            let (saved, damaged) = in_new_thread(move || {
                let mut document = unlocked_document(&data, password.as_deref())?;
                let damaged = damaged_pages(&document);
                let boxes: Vec<Rectangle> = document.pages().iter().map(Page::crop_box).collect();
                let mut editor = Editor::new(&mut document).map_err(save_error)?;
                change(&mut editor, &boxes)?;
                let saved = if incremental {
                    editor.save_incremental()
                } else {
                    editor.save()
                };
                Ok((saved.map_err(save_error)?, damaged))
            })
            .unwrap_or_else(|_| Err(damaged()))?;
            write_file(&output, &saved)?;
            Ok::<_, PyErr>(damaged)
        })??;
        warn_damaged(py, &damaged)
    }

    // A Python `datetime` as a PDF date: aware ones keep their offset.
    fn from_datetime(value: &Bound<'_, PyAny>) -> PyResult<Date> {
        let get = |name: &str| -> PyResult<i64> { value.getattr(name)?.extract() };
        let offset = value.call_method0("utcoffset")?;
        let utc_offset = if offset.is_none() {
            None
        } else {
            let seconds: f64 = offset.call_method0("total_seconds")?.extract()?;
            Some((seconds / 60.0).round() as i16)
        };
        let invalid = |_| PyValueError::new_err("The date is out of range for a PDF");
        Ok(Date {
            year: u16::try_from(get("year")?).map_err(invalid)?,
            month: u8::try_from(get("month")?).map_err(invalid)?,
            day: u8::try_from(get("day")?).map_err(invalid)?,
            hour: u8::try_from(get("hour")?).map_err(invalid)?,
            minute: u8::try_from(get("minute")?).map_err(invalid)?,
            second: u8::try_from(get("second")?).map_err(invalid)?,
            utc_offset,
        })
    }

    // What `set_metadata` changes.
    enum MetadataChange {
        Text(&'static str, Option<String>),
        Date(&'static str, Option<Date>),
        Xmp(Option<String>),
    }

    fn metadata_changes(values: &Bound<'_, PyDict>) -> PyResult<Vec<MetadataChange>> {
        let mut changes = Vec::new();
        for (key, value) in values.iter() {
            let key: String = key
                .extract()
                .map_err(|_| PyValueError::new_err("The names of the fields must be strings"))?;
            let text = |value: &Bound<'_, PyAny>| -> PyResult<Option<String>> {
                if value.is_none() {
                    return Ok(None);
                }
                value.extract().map(Some).map_err(|_| {
                    pyo3::exceptions::PyTypeError::new_err(format!(
                        "{key} must be a string or None"
                    ))
                })
            };
            let date = |value: &Bound<'_, PyAny>| -> PyResult<Option<Date>> {
                if value.is_none() {
                    return Ok(None);
                }
                from_datetime(value).map(Some).map_err(|_| {
                    pyo3::exceptions::PyTypeError::new_err(format!(
                        "{key} must be a datetime or None"
                    ))
                })
            };
            let change = match key.as_str() {
                "title" => MetadataChange::Text("Title", text(&value)?),
                "author" => MetadataChange::Text("Author", text(&value)?),
                "subject" => MetadataChange::Text("Subject", text(&value)?),
                "keywords" => MetadataChange::Text("Keywords", text(&value)?),
                "creator" => MetadataChange::Text("Creator", text(&value)?),
                "producer" => MetadataChange::Text("Producer", text(&value)?),
                "creation_date" => MetadataChange::Date("CreationDate", date(&value)?),
                "modification_date" => MetadataChange::Date("ModDate", date(&value)?),
                "xmp" => MetadataChange::Xmp(text(&value)?),
                other => {
                    return Err(PyValueError::new_err(format!(
                        "There is no metadata called {other:?}: use title, author, subject, \
                         keywords, creator, producer, creation_date, modification_date or xmp"
                    )));
                }
            };
            changes.push(change);
        }
        Ok(changes)
    }

    /// Change the document information of the PDF and save the result to
    /// another file.
    ///
    /// `values` maps `title`, `author`, `subject`, `keywords`, `creator`,
    /// `producer` and `xmp` to a `str`, and `creation_date` and
    /// `modification_date` to a `datetime`; `None` removes it. What `values`
    /// doesn't name stays as it is.
    #[pyfunction]
    #[pyo3(signature = (path, output, values, *, password = None, incremental = false))]
    fn set_metadata(
        py: Python<'_>,
        path: Source,
        output: PathBuf,
        values: &Bound<'_, PyDict>,
        password: Option<String>,
        incremental: bool,
    ) -> PyResult<()> {
        let changes = metadata_changes(values)?;
        run_edit(py, path, output, password, incremental, move |editor, _| {
            for change in changes {
                match change {
                    MetadataChange::Text(key, value) => editor.set_info_text(key, value.as_deref()),
                    MetadataChange::Date(key, value) => editor.set_info_date(key, value.as_ref()),
                    MetadataChange::Xmp(value) => editor.set_xmp(value.as_deref()),
                }
                .map_err(save_error)?;
            }
            Ok(())
        })
    }

    // A bookmark from a `Bookmark`, or a `(level, title, target)` tuple whose
    // target is a page number, an address or `None`.
    fn engine_bookmark(item: &Bound<'_, PyAny>) -> PyResult<EngineBookmark> {
        let page_index = |page: usize| {
            page.checked_sub(1)
                .ok_or_else(|| PyValueError::new_err("Pages are counted from 1"))
        };
        if let Ok(bookmark) = item.cast::<Bookmark>() {
            let bookmark = bookmark.get();
            return Ok(EngineBookmark {
                title: bookmark.title.clone(),
                level: bookmark.level,
                page: bookmark.page.map(page_index).transpose()?,
                uri: bookmark.uri.clone(),
                open: bookmark.open,
            });
        }
        let wrong = || {
            pyo3::exceptions::PyTypeError::new_err(
                "A bookmark is a Bookmark or a (level, title, page or address) tuple",
            )
        };
        let (level, title, target): (usize, String, Bound<'_, PyAny>) =
            item.extract().map_err(|_| wrong())?;
        let (page, uri) = if target.is_none() {
            (None, None)
        } else if let Ok(page) = target.extract::<usize>() {
            (Some(page_index(page)?), None)
        } else if let Ok(uri) = target.extract::<String>() {
            (None, Some(uri))
        } else {
            return Err(wrong());
        };
        Ok(EngineBookmark {
            title,
            level,
            page,
            uri,
            open: false,
        })
    }

    /// Replace the bookmarks of the PDF and save the result to another file.
    ///
    /// `bookmarks` are `Bookmark` objects or `(level, title, page)` tuples, in
    /// the order a viewer shows them: `level` is 1 for the top ones and at most
    /// one more than the bookmark before; `page` is a page number, an address
    /// or `None`. An empty list removes the outline.
    #[pyfunction]
    #[pyo3(signature = (path, output, bookmarks, *, password = None, incremental = false))]
    fn set_bookmarks(
        py: Python<'_>,
        path: Source,
        output: PathBuf,
        bookmarks: Vec<Bound<'_, PyAny>>,
        password: Option<String>,
        incremental: bool,
    ) -> PyResult<()> {
        let bookmarks = bookmarks
            .iter()
            .map(engine_bookmark)
            .collect::<PyResult<Vec<_>>>()?;
        run_edit(py, path, output, password, incremental, move |editor, _| {
            editor.set_outlines(&bookmarks).map_err(save_error)
        })
    }

    // A page label from a dictionary with `page`, and `style`, `prefix` and
    // `start`.
    fn engine_label(item: &Bound<'_, PyAny>) -> PyResult<PageLabel> {
        let dictionary = item.cast::<PyDict>().map_err(|_| {
            pyo3::exceptions::PyTypeError::new_err(
                "A page label is a dict with page, and style, prefix and start",
            )
        })?;
        let mut page = None;
        let mut style = None;
        let mut prefix = String::new();
        let mut start = 1;
        for (key, value) in dictionary.iter() {
            let key: String = key.extract()?;
            match key.as_str() {
                "page" => {
                    let number: usize = value.extract()?;
                    page = Some(
                        number
                            .checked_sub(1)
                            .ok_or_else(|| PyValueError::new_err("Pages are counted from 1"))?,
                    );
                }
                "style" if value.is_none() => {}
                "style" => {
                    let name: String = value.extract()?;
                    style = Some(match name.as_str() {
                        "D" | "decimal" => 'D',
                        "R" | "roman" => 'R',
                        "r" | "roman_lower" => 'r',
                        "A" | "letters" => 'A',
                        "a" | "letters_lower" => 'a',
                        other => {
                            return Err(PyValueError::new_err(format!(
                                "Unknown style {other:?}: use \"decimal\", \"roman\", \
                                 \"roman_lower\", \"letters\" or \"letters_lower\""
                            )));
                        }
                    });
                }
                "prefix" => prefix = value.extract()?,
                "start" => start = value.extract()?,
                other => {
                    return Err(PyValueError::new_err(format!(
                        "A page label has no {other:?}: use page, style, prefix and start"
                    )));
                }
            }
        }
        let page = page.ok_or_else(|| PyValueError::new_err("A page label needs a page"))?;
        Ok(PageLabel {
            page,
            style,
            prefix,
            start,
        })
    }

    /// Replace the page labels of the PDF and save the result to another file.
    ///
    /// `labels` are dictionaries, one for each range of pages: `page` (the
    /// first, counted from 1; the first range starts at 1), and optionally
    /// `style` (`"decimal"`, `"roman"`, `"roman_lower"`, `"letters"` or
    /// `"letters_lower"`), `prefix` and `start` (the number of the first page).
    /// An empty list removes them.
    #[pyfunction]
    #[pyo3(signature = (path, output, labels, *, password = None, incremental = false))]
    fn set_page_labels(
        py: Python<'_>,
        path: Source,
        output: PathBuf,
        labels: Vec<Bound<'_, PyAny>>,
        password: Option<String>,
        incremental: bool,
    ) -> PyResult<()> {
        let labels = labels
            .iter()
            .map(engine_label)
            .collect::<PyResult<Vec<_>>>()?;
        run_edit(py, path, output, password, incremental, move |editor, _| {
            editor.set_page_labels(&labels).map_err(save_error)
        })
    }

    /// Attach a file to the PDF and save the result to another file.
    ///
    /// `data` is the contents as `bytes`, or the path of a file. `name` is
    /// what the attachment is called in the PDF: one with that name is
    /// replaced. `filename` is the name of the file it is saved as; it is the
    /// last part of `name` or of the path by default.
    #[pyfunction]
    #[pyo3(signature = (path, output, name, data, *, filename = None, description = None, mime_type = None, password = None, incremental = false))]
    #[allow(clippy::too_many_arguments)]
    fn add_attachment(
        py: Python<'_>,
        path: Source,
        output: PathBuf,
        name: String,
        data: Source,
        filename: Option<String>,
        description: Option<String>,
        mime_type: Option<String>,
        password: Option<String>,
        incremental: bool,
    ) -> PyResult<()> {
        let filename = filename.unwrap_or_else(|| {
            let source = data.name().map_or(name.as_str(), |path| {
                path.file_name().and_then(|n| n.to_str()).unwrap_or(&name)
            });
            source.to_string()
        });
        let mime_type = match mime_type {
            Some(mime) => Some(mime),
            None => py
                .import("mimetypes")?
                .call_method1("guess_type", (&filename,))?
                .get_item(0)?
                .extract::<Option<String>>()?,
        };
        let contents = work(py, || data.load())??;
        let attachment = NewAttachment {
            name,
            filename,
            data: contents.as_ref().clone(),
            description,
            mime_type,
        };
        run_edit(py, path, output, password, incremental, move |editor, _| {
            editor.add_attachment(&attachment).map_err(save_error)
        })
    }

    /// Remove the attachment called `name` and save the result to another file.
    /// Raises `ValueError` if there isn't one.
    #[pyfunction]
    #[pyo3(signature = (path, output, name, *, password = None, incremental = false))]
    fn remove_attachment(
        py: Python<'_>,
        path: Source,
        output: PathBuf,
        name: String,
        password: Option<String>,
        incremental: bool,
    ) -> PyResult<()> {
        run_edit(py, path, output, password, incremental, move |editor, _| {
            if editor.remove_attachment(&name).map_err(save_error)? {
                Ok(())
            } else {
                Err(PyValueError::new_err(format!(
                    "There is no attachment called {name:?}"
                )))
            }
        })
    }

    /// Crop pages of the PDF to `box` and save the result to another file.
    ///
    /// `box` is `(x0, y0, x1, y1)`, measured from the top left corner of the
    /// visible area of each page, as the boxes of words are. `pages` are the
    /// pages to crop, counted from 1 (all by default).
    #[pyfunction]
    #[pyo3(name = "crop", signature = (path, output, r#box, *, pages = None, password = None, incremental = false))]
    fn crop_pages(
        py: Python<'_>,
        path: Source,
        output: PathBuf,
        r#box: (f64, f64, f64, f64),
        pages: Option<Vec<i64>>,
        password: Option<String>,
        incremental: bool,
    ) -> PyResult<()> {
        let (x0, y0, x1, y1) = r#box;
        run_edit(
            py,
            path,
            output,
            password,
            incremental,
            move |editor, boxes| {
                let indexes = page_indexes(pages, boxes.len())?;
                for index in indexes {
                    let visible = boxes[index];
                    let area = Rectangle::new(
                        visible.left + x0,
                        visible.top - y1,
                        visible.left + x1,
                        visible.top - y0,
                    );
                    editor.crop_page(index, area).map_err(save_error)?;
                }
                Ok(())
            },
        )
    }

    /// Remove pages of the PDF and save the result to another file. The
    /// bookmarks, form and named destinations are dropped, as `extract_pages`
    /// drops them.
    #[pyfunction]
    #[pyo3(signature = (path, output, pages, *, password = None))]
    fn delete_pages(
        py: Python<'_>,
        path: Source,
        output: PathBuf,
        pages: Vec<i64>,
        password: Option<String>,
    ) -> PyResult<()> {
        run_edit(py, path, output, password, false, move |editor, boxes| {
            let indexes = page_indexes(Some(pages), boxes.len())?;
            editor.delete_pages(&indexes).map_err(save_error)
        })
    }

    /// Add an empty page to the PDF and save the result to another file.
    ///
    /// `position` is the number of the page, from 1, that the new one goes
    /// before: the new page has that number. By default it goes at the end.
    /// `width` and `height`, in points, are those of the first page by default.
    #[pyfunction]
    #[pyo3(signature = (path, output, *, position = None, width = None, height = None, password = None, incremental = false))]
    #[allow(clippy::too_many_arguments)]
    fn add_blank_page(
        py: Python<'_>,
        path: Source,
        output: PathBuf,
        position: Option<i64>,
        width: Option<f64>,
        height: Option<f64>,
        password: Option<String>,
        incremental: bool,
    ) -> PyResult<()> {
        run_edit(
            py,
            path,
            output,
            password,
            incremental,
            move |editor, boxes| {
                let count = boxes.len();
                let index = match position {
                None => count,
                Some(position) => usize::try_from(position)
                    .ok()
                    .filter(|&position| (1..=count + 1).contains(&position))
                    .map(|position| position - 1)
                    .ok_or_else(|| {
                        PyIndexError::new_err(format!(
                            "There is no position {position}: the PDF has {count} pages, so the \
                             new page can go from 1 to {}",
                            count + 1
                        ))
                    })?,
            };
                let first = boxes.first().copied().unwrap_or(Rectangle::LETTER);
                let width = width.unwrap_or_else(|| first.width());
                let height = height.unwrap_or_else(|| first.height());
                editor
                    .insert_blank_page(index, width, height)
                    .map_err(save_error)
            },
        )
    }

    // The size in points of a named paper, from its short side to its long.
    fn paper(name: &str) -> Option<(f64, f64)> {
        Some(match name.to_ascii_lowercase().as_str() {
            "a0" => (2384.0, 3370.0),
            "a1" => (1684.0, 2384.0),
            "a2" => (1191.0, 1684.0),
            "a3" => (842.0, 1191.0),
            "a4" => (595.0, 842.0),
            "a5" => (420.0, 595.0),
            "a6" => (298.0, 420.0),
            "letter" => (612.0, 792.0),
            "legal" => (612.0, 1008.0),
            "tabloid" | "ledger" => (792.0, 1224.0),
            _ => return None,
        })
    }

    /// Make a PDF with a page for each picture (JPEG, PNG, BMP, GIF, TIFF or JPEG 2000
    /// files, or their bytes), in order; a TIFF of several pages gives a page
    /// for each.
    ///
    /// `page_size` is `"image"` (the default: each page is as big as its
    /// picture at `dpi` pixels per inch, 72 being a point for each pixel), the
    /// name of a paper (`"a4"`, `"letter"`, `"legal"`, `"a3"`...) or a
    /// `(width, height)` in points. On a paper the picture is scaled to fit
    /// inside `margin` points and centered, and the page is turned to the shape
    /// of the picture unless `orientation` is `"portrait"` or `"landscape"`.
    /// A JPEG that says it is turned (a photo taken with the phone on its side)
    /// is drawn upright.
    #[pyfunction]
    #[pyo3(signature = (images, output, *, page_size = None, margin = 0.0, dpi = 72.0, orientation = "auto"))]
    fn images_to_pdf(
        py: Python<'_>,
        images: Vec<Source>,
        output: PathBuf,
        page_size: Option<&Bound<'_, PyAny>>,
        margin: f64,
        dpi: f64,
        orientation: &str,
    ) -> PyResult<()> {
        if images.is_empty() {
            return Err(PyValueError::new_err(
                "There are no pictures to put in the PDF",
            ));
        }
        let size = match page_size {
            None => PageSize::Image { dpi },
            Some(value) if value.is_none() => PageSize::Image { dpi },
            Some(value) => {
                if let Ok(name) = value.extract::<String>() {
                    if name.eq_ignore_ascii_case("image") {
                        PageSize::Image { dpi }
                    } else {
                        let (width, height) = paper(&name).ok_or_else(|| {
                            PyValueError::new_err(format!(
                                "There is no paper size {name:?}: use \"image\", \"a4\", \"letter\", \
                                 \"legal\", \"a3\", \"a5\"... or a (width, height) in points"
                            ))
                        })?;
                        PageSize::Fixed { width, height }
                    }
                } else {
                    let (width, height): (f64, f64) = value.extract().map_err(|_| {
                        PyValueError::new_err(
                            "page_size is \"image\", the name of a paper or (width, height) in points",
                        )
                    })?;
                    if !(width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0) {
                        return Err(PyValueError::new_err("The page size must be positive"));
                    }
                    PageSize::Fixed { width, height }
                }
            }
        };
        let orientation = match orientation {
            "auto" => Orientation::Auto,
            "portrait" => Orientation::Portrait,
            "landscape" => Orientation::Landscape,
            other => {
                return Err(PyValueError::new_err(format!(
                    "orientation is \"auto\", \"portrait\" or \"landscape\", not {other:?}"
                )));
            }
        };
        if !(dpi.is_finite() && dpi > 0.0) {
            return Err(PyValueError::new_err("dpi must be positive"));
        }
        if !(margin.is_finite() && margin >= 0.0) {
            return Err(PyValueError::new_err("margin can't be negative"));
        }
        let options = ImagesToPdf {
            size,
            margin,
            orientation,
        };
        work(py, || {
            let loaded: Vec<Arc<Vec<u8>>> =
                images.iter().map(Source::load).collect::<PyResult<_>>()?;
            let labels: Vec<String> = images
                .iter()
                .enumerate()
                .map(|(at, image)| match image.name() {
                    Some(path) => path.display().to_string(),
                    None => format!("Picture {}", at + 1),
                })
                .collect();
            let saved = in_new_thread(move || {
                let files: Vec<&[u8]> = loaded.iter().map(|data| data.as_slice()).collect();
                engine_images_to_pdf(&files, &options).map_err(|error| {
                    // Which picture it was: the first that can't be read.
                    let which = files
                        .iter()
                        .position(|data| EmbeddedImage::parse(data).is_err());
                    match which {
                        Some(at) => {
                            let what = &labels[at];
                            match error.kind() {
                                EngineError::UnsupportedImage => PyValueError::new_err(format!(
                                    "{what} isn't a JPEG, PNG, BMP, GIF, TIFF or JPEG 2000 file: \
                                     other formats (WebP...) aren't supported yet"
                                )),
                                _ => PyValueError::new_err(format!(
                                    "{what} is damaged and can't be used: {error}"
                                )),
                            }
                        }
                        None => save_error(error),
                    }
                })
            })
            .unwrap_or_else(|_| Err(damaged()))?;
            write_file(&output, &saved)
        })?
    }

    // `True` or `False`, as Python writes them.
    fn py_bool(value: bool) -> &'static str {
        if value { "True" } else { "False" }
    }

    /// A piece of text on a line that has one font, size and color.
    ///
    /// The box is measured as the box of a `Word` is.
    #[pyclass(frozen, module = "ozaru")]
    struct Span {
        #[pyo3(get)]
        page: usize,
        #[pyo3(get)]
        block: usize,
        #[pyo3(get)]
        line: usize,
        #[pyo3(get)]
        text: String,
        /// The font as the PDF names it, such as `ABCDEF+Arial-BoldMT`.
        #[pyo3(get)]
        font: Option<String>,
        /// The size of the text on the page, in points.
        #[pyo3(get)]
        size: f64,
        /// The color of the text as `(red, green, blue)`, each from 0 to 255.
        #[pyo3(get)]
        color: (u8, u8, u8),
        /// Whether the name of the font says it is bold.
        #[pyo3(get)]
        bold: bool,
        /// Whether the name of the font says it is italic or oblique.
        #[pyo3(get)]
        italic: bool,
        #[pyo3(get)]
        x0: f64,
        #[pyo3(get)]
        y0: f64,
        #[pyo3(get)]
        x1: f64,
        #[pyo3(get)]
        y1: f64,
    }

    #[pymethods]
    impl Span {
        /// The box as a tuple: `(x0, y0, x1, y1)`.
        #[getter]
        fn bbox(&self) -> (f64, f64, f64, f64) {
            (self.x0, self.y0, self.x1, self.y1)
        }

        fn __eq__(&self, other: &Bound<'_, PyAny>) -> bool {
            other
                .cast::<Self>()
                .is_ok_and(|other| self.fields() == other.get().fields())
        }

        fn __hash__(&self, py: Python<'_>) -> PyResult<isize> {
            self.fields().into_pyobject(py)?.hash()
        }

        fn __repr__(&self, py: Python<'_>) -> PyResult<String> {
            let text = PyString::new(py, &self.text).repr()?;
            Ok(format!(
                "Span(page={}, text={text}, font={:?}, size={}, bold={}, italic={})",
                self.page,
                self.font,
                self.size,
                py_bool(self.bold),
                py_bool(self.italic)
            ))
        }
    }

    type SpanFields<'a> = (
        usize,
        usize,
        usize,
        &'a str,
        Option<&'a str>,
        u64,
        (u8, u8, u8),
        bool,
        bool,
        (u64, u64, u64, u64),
    );

    impl Span {
        fn fields(&self) -> SpanFields<'_> {
            (
                self.page,
                self.block,
                self.line,
                &self.text,
                self.font.as_deref(),
                self.size.to_bits(),
                self.color,
                self.bold,
                self.italic,
                (
                    self.x0.to_bits(),
                    self.y0.to_bits(),
                    self.x1.to_bits(),
                    self.y1.to_bits(),
                ),
            )
        }
    }

    /// Where a search found its text.
    #[pyclass(frozen, module = "ozaru")]
    struct Match {
        #[pyo3(get)]
        page: usize,
        /// The text as the page has it.
        #[pyo3(get)]
        text: String,
        /// One box for each line the match is on, measured as the box of a
        /// `Word` is.
        #[pyo3(get)]
        boxes: Vec<(f64, f64, f64, f64)>,
        /// Where the baseline of the first line starts, from the top left.
        #[pyo3(get)]
        origin: Option<(f64, f64)>,
        /// Where the first line of the match ends along its baseline.
        #[pyo3(get)]
        line_end: Option<(f64, f64)>,
        /// The size of the first letter.
        #[pyo3(get)]
        size: Option<f64>,
        /// The name of its font as the PDF gives it.
        #[pyo3(get)]
        font: Option<String>,
        /// Whether its font is bold, italic, serif or monospaced.
        #[pyo3(get)]
        bold: bool,
        #[pyo3(get)]
        italic: bool,
        #[pyo3(get)]
        serif: bool,
        #[pyo3(get)]
        monospaced: bool,
        /// The color it was filled with: only `ozaru.search` works it out; the
        /// search of an open document or page gives `None`.
        #[pyo3(get)]
        color: Option<(u8, u8, u8)>,
    }

    #[pymethods]
    impl Match {
        /// The box around the whole match.
        #[getter]
        fn bbox(&self) -> (f64, f64, f64, f64) {
            let mut bbox = self.boxes[0];
            for b in &self.boxes[1..] {
                bbox = (
                    bbox.0.min(b.0),
                    bbox.1.min(b.1),
                    bbox.2.max(b.2),
                    bbox.3.max(b.3),
                );
            }
            bbox
        }

        fn __eq__(&self, other: &Bound<'_, PyAny>) -> bool {
            other.cast::<Self>().is_ok_and(|other| {
                let other = other.get();
                (self.page, &self.text, &self.boxes) == (other.page, &other.text, &other.boxes)
            })
        }

        fn __repr__(&self, py: Python<'_>) -> PyResult<String> {
            let text = PyString::new(py, &self.text).repr()?;
            Ok(format!(
                "Match(page={}, text={text}, bbox={:?})",
                self.page,
                self.bbox()
            ))
        }
    }

    /// A table of a page.
    #[pyclass(frozen, module = "ozaru")]
    struct Table {
        #[pyo3(get)]
        page: usize,
        /// The cells, row by row from the top: the text of each, `None` where
        /// the row has no cell there.
        #[pyo3(get)]
        rows: Vec<Vec<Option<String>>>,
        /// Whether it is made of lines the page draws, and not found from its
        /// text.
        #[pyo3(get)]
        ruled: bool,
        /// The table as Markdown.
        #[pyo3(get)]
        markdown: String,
        #[pyo3(get)]
        x0: f64,
        #[pyo3(get)]
        y0: f64,
        #[pyo3(get)]
        x1: f64,
        #[pyo3(get)]
        y1: f64,
    }

    #[pymethods]
    impl Table {
        /// The box as a tuple: `(x0, y0, x1, y1)`.
        #[getter]
        fn bbox(&self) -> (f64, f64, f64, f64) {
            (self.x0, self.y0, self.x1, self.y1)
        }

        fn __eq__(&self, other: &Bound<'_, PyAny>) -> bool {
            other.cast::<Self>().is_ok_and(|other| {
                let other = other.get();
                (self.page, &self.rows, self.bbox()) == (other.page, &other.rows, other.bbox())
            })
        }

        fn __repr__(&self) -> String {
            let columns = self.rows.iter().map(Vec::len).max().unwrap_or(0);
            format!(
                "Table(page={}, rows={}, columns={columns}, ruled={})",
                self.page,
                self.rows.len(),
                py_bool(self.ruled)
            )
        }
    }

    // The spans of `pages`, with their boxes from the top left of the visible
    // area of their page.
    fn spans_of(pages: &[PageOfBlocks]) -> Vec<Span> {
        let mut spans = Vec::new();
        for (index, (area, blocks)) in pages.iter().enumerate() {
            for span in page_spans(blocks) {
                let (x0, y0, x1, y1) = from_top_left(span.bbox, *area);
                spans.push(Span {
                    page: index + 1,
                    block: span.block + 1,
                    line: span.line + 1,
                    text: span.text,
                    font: span.font,
                    size: span.size,
                    color: (span.color[0], span.color[1], span.color[2]),
                    bold: span.bold,
                    italic: span.italic,
                    x0,
                    y0,
                    x1,
                    y1,
                });
            }
        }
        spans
    }

    // Where `query` is in `pages`, only on the pages of `only` if given.
    fn matches_of(
        pages: &[PageOfBlocks],
        query: &str,
        case_sensitive: bool,
        only: Option<&[usize]>,
        colored: bool,
    ) -> Vec<Match> {
        let mut matches = Vec::new();
        for (index, (area, blocks)) in pages.iter().enumerate() {
            if only.is_some_and(|only| !only.contains(&index)) {
                continue;
            }
            for found in page_search(blocks, query, case_sensitive) {
                let style = found.style.as_ref();
                let flags = style.map_or(0, |s| s.flags);
                let at = |p: (f64, f64)| (p.0 - area.left, area.top - p.1);
                matches.push(Match {
                    origin: style.map(|s| at(s.start)),
                    line_end: style.map(|s| at(s.end)),
                    size: style.map(|s| s.size),
                    font: style.and_then(|s| s.font.clone()),
                    bold: flags & 16 != 0,
                    italic: flags & 2 != 0,
                    serif: flags & 4 != 0,
                    monospaced: flags & 8 != 0,
                    color: style
                        .filter(|_| colored)
                        .map(|s| (s.color[0], s.color[1], s.color[2])),
                    page: index + 1,
                    text: found.text,
                    boxes: found
                        .boxes
                        .iter()
                        .map(|b| from_top_left(*b, *area))
                        .collect(),
                });
            }
        }
        matches
    }

    fn table_strategy(name: &str) -> PyResult<TableStrategy> {
        match name {
            "lines" => Ok(TableStrategy::Lines),
            "text" => Ok(TableStrategy::Text),
            "both" | "auto" => Ok(TableStrategy::Both),
            other => Err(PyValueError::new_err(format!(
                "Unknown strategy {other:?}: use \"lines\", \"text\" or \"both\""
            ))),
        }
    }

    fn extract_page_tables(
        data: &[u8],
        password: Option<&[Vec<u8>]>,
        strategy: TableStrategy,
    ) -> PyResult<(Vec<Table>, Vec<PageFailure>)> {
        let mut document = unlocked_document(data, password)?;
        let visible: Vec<Rectangle> = document.pages().iter().map(Page::crop_box).collect();
        let mut tables = Vec::new();
        let mut failures = Vec::new();
        for (index, page) in document_tables(&mut document, strategy)
            .into_iter()
            .enumerate()
        {
            note_problem(&mut failures, index, page.problem);
            for table in page.tables {
                let (x0, y0, x1, y1) = from_top_left(table.bbox, visible[index]);
                let rows = table
                    .rows
                    .iter()
                    .map(|row| {
                        row.iter()
                            .map(|cell| cell.as_ref().map(|cell| cell.text.clone()))
                            .collect()
                    })
                    .collect();
                tables.push(Table {
                    page: index + 1,
                    rows,
                    ruled: table.ruled,
                    markdown: table_markdown(&table),
                    x0,
                    y0,
                    x1,
                    y1,
                });
            }
        }
        Ok((tables, failures))
    }

    fn page_markdowns(
        data: &[u8],
        password: Option<&[Vec<u8>]>,
        strategy: TableStrategy,
    ) -> PyResult<(Vec<String>, Vec<PageFailure>)> {
        let mut document = unlocked_document(data, password)?;
        let mut pages = Vec::new();
        let mut failures = Vec::new();
        for (index, page) in document_markdown(&mut document, strategy)
            .into_iter()
            .enumerate()
        {
            note_problem(&mut failures, index, page.problem);
            pages.push(page.text);
        }
        Ok((pages, failures))
    }

    // The pages joined as a document, each after a marker if asked.
    fn join_markdown(pages: &[String], page_markers: bool) -> String {
        let parts: Vec<String> = pages
            .iter()
            .enumerate()
            .filter(|(_, page)| page_markers || !page.is_empty())
            .map(|(index, page)| {
                if page_markers {
                    format!("<!-- page {} -->\n\n{page}", index + 1)
                } else {
                    page.clone()
                }
            })
            .collect();
        parts.join("\n\n").trim().to_string()
    }

    /// Return the spans of text of the PDF, page by page and line by line:
    /// each piece of a line that has one font, size and color, with its box.
    #[pyfunction]
    #[pyo3(signature = (path, *, password = None))]
    fn extract_spans(
        py: Python<'_>,
        path: Source,
        password: Option<String>,
    ) -> PyResult<Vec<Span>> {
        let password = password_candidates(py, password)?;
        let (pages, failures) = work(py, || {
            let data = path.load()?;
            in_new_thread(move || extract_colored_blocks(&data, password.as_deref()))
                .unwrap_or_else(|_| Err(damaged()))
        })??;
        for failure in &failures {
            warn(py, failure, "text")?;
        }
        Ok(spans_of(&pages))
    }

    // The text of `pages` as dictionaries, with points from the top left of the
    // visible area of each page.
    fn dicts_of<'py>(
        py: Python<'py>,
        pages: &[PageOfBlocks],
        only: Option<&[usize]>,
        chars: bool,
    ) -> PyResult<Vec<Bound<'py, PyDict>>> {
        let mut result = Vec::new();
        for (index, (area, blocks)) in pages.iter().enumerate() {
            if only.is_some_and(|only| !only.contains(&index)) {
                continue;
            }
            let point = |(x, y): (f64, f64)| (x - area.left, area.top - y);
            // PyMuPDF's order of the corners of a quad: upper left, upper right,
            // lower left, lower right.
            let quad = |q: [(f64, f64); 4]| (point(q[3]), point(q[2]), point(q[0]), point(q[1]));
            let page = PyDict::new(py);
            page.set_item("page", index + 1)?;
            page.set_item("width", area.right - area.left)?;
            page.set_item("height", area.top - area.bottom)?;
            let mut out_blocks = Vec::new();
            for (number, block) in page_tree(blocks).into_iter().enumerate() {
                let item = PyDict::new(py);
                item.set_item("number", number + 1)?;
                item.set_item("type", 0)?;
                item.set_item("bbox", from_top_left(block.bbox, *area))?;
                let mut lines = Vec::new();
                for line in block.lines {
                    let l = PyDict::new(py);
                    l.set_item("wmode", u8::from(line.vertical))?;
                    l.set_item("dir", (line.direction.0 + 0.0, 0.0 - line.direction.1))?;
                    l.set_item("bbox", from_top_left(line.bbox, *area))?;
                    l.set_item("quad", quad(line.quad))?;
                    let mut spans = Vec::new();
                    for span in line.spans {
                        let d = PyDict::new(py);
                        d.set_item("text", span.text)?;
                        d.set_item("font", span.font)?;
                        d.set_item("size", span.size)?;
                        d.set_item("flags", span.flags)?;
                        let [r, g, b] = span.color;
                        d.set_item(
                            "color",
                            (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b),
                        )?;
                        d.set_item("ascender", span.ascender)?;
                        d.set_item("descender", span.descender)?;
                        d.set_item("origin", point(span.origin))?;
                        d.set_item("bbox", from_top_left(span.bbox, *area))?;
                        d.set_item("quad", quad(span.quad))?;
                        if chars {
                            let mut list = Vec::new();
                            for c in span.chars {
                                let e = PyDict::new(py);
                                e.set_item("c", c.text)?;
                                e.set_item("origin", point(c.origin))?;
                                e.set_item("bbox", from_top_left(c.bbox, *area))?;
                                e.set_item("quad", quad(c.quad))?;
                                list.push(e);
                            }
                            d.set_item("chars", list)?;
                        }
                        spans.push(d);
                    }
                    l.set_item("spans", spans)?;
                    lines.push(l);
                }
                item.set_item("lines", lines)?;
                out_blocks.push(item);
            }
            page.set_item("blocks", out_blocks)?;
            result.push(page);
        }
        Ok(result)
    }

    /// Return the text of the PDF as a tree, one dictionary for each page:
    /// blocks of lines of spans, each with its box, its quad and its font, and
    /// with `chars` the characters of each span, with their quads.
    ///
    /// `pages` are the pages to read, counted from 1 (all by default).
    #[pyfunction]
    #[pyo3(signature = (path, *, chars = false, pages = None, password = None))]
    fn extract_dict<'py>(
        py: Python<'py>,
        path: Source,
        chars: bool,
        pages: Option<Vec<i64>>,
        password: Option<String>,
    ) -> PyResult<Vec<Bound<'py, PyDict>>> {
        let password = password_candidates(py, password)?;
        let (found, failures) = work(py, || {
            let data = path.load()?;
            in_new_thread(move || extract_colored_blocks(&data, password.as_deref()))
                .unwrap_or_else(|_| Err(damaged()))
        })??;
        let only = pages
            .map(|pages| page_indexes(Some(pages), found.len()))
            .transpose()?;
        for failure in &failures {
            if only
                .as_ref()
                .is_none_or(|only| only.contains(&failure.index))
            {
                warn(py, failure, "text")?;
            }
        }
        dicts_of(py, &found, only.as_deref(), chars)
    }

    // The text inside `rect`, `(x0, y0, x1, y1)` from the top left of the
    // visible area of page `index`.
    fn selected_in(pages: &[PageOfBlocks], index: usize, rect: (f64, f64, f64, f64)) -> String {
        let (area, blocks) = &pages[index];
        let (x0, x1) = (rect.0.min(rect.2), rect.0.max(rect.2));
        let (y0, y1) = (rect.1.min(rect.3), rect.1.max(rect.3));
        text_in_rectangle(
            blocks,
            &Rectangle {
                left: area.left + x0,
                right: area.left + x1,
                top: area.top - y0,
                bottom: area.top - y1,
            },
        )
    }

    // The text from `start` to `end`, points from the top left of the visible
    // area of page `index`.
    fn selected_between(
        pages: &[PageOfBlocks],
        index: usize,
        start: (f64, f64),
        end: (f64, f64),
    ) -> String {
        let (area, blocks) = &pages[index];
        let at = |(x, y): (f64, f64)| (area.left + x, area.top - y);
        text_between(blocks, at(start), at(end))
    }

    // The page of `pages` that `page`, counted from 1, says.
    fn one_page_index(page: i64, count: usize) -> PyResult<usize> {
        Ok(page_indexes(Some(vec![page]), count)?[0])
    }

    /// A font of a PDF, and where it is used.
    #[pyclass(frozen, module = "ozaru", name = "Font")]
    struct PdfFont {
        #[pyo3(get)]
        name: Option<String>,
        #[pyo3(get)]
        subtype: String,
        #[pyo3(get)]
        descendant: Option<String>,
        #[pyo3(get)]
        encoding: Option<String>,
        #[pyo3(get)]
        embedded: bool,
        #[pyo3(get)]
        subset: bool,
        #[pyo3(get)]
        xref: Option<u32>,
        // The pages, from 1.
        #[pyo3(get)]
        pages: Vec<usize>,
        #[pyo3(get)]
        extension: Option<&'static str>,
        file: Option<Vec<u8>>,
    }

    #[pymethods]
    impl PdfFont {
        /// The font file, in the format `extension` says: `None` for a font that
        /// isn't embedded.
        #[getter]
        fn data<'py>(&self, py: Python<'py>) -> Option<Bound<'py, PyBytes>> {
            self.file.as_deref().map(|data| PyBytes::new(py, data))
        }

        /// Writes the font file to `path`.
        fn save(&self, py: Python<'_>, path: &Bound<'_, PyAny>) -> PyResult<()> {
            let Some(content) = &self.file else {
                return Err(PyValueError::new_err(
                    "Could not save the font: it isn't embedded in the PDF",
                ));
            };
            let path: PathBuf = path.extract()?;
            work(py, || write_file(&path, content))?
        }

        fn __eq__(&self, other: &Bound<'_, PyAny>) -> bool {
            other.cast::<Self>().is_ok_and(|other| {
                let o = other.get();
                (
                    &self.name,
                    &self.subtype,
                    self.xref,
                    &self.pages,
                    &self.file,
                ) == (&o.name, &o.subtype, o.xref, &o.pages, &o.file)
            })
        }

        fn __hash__(&self) -> u64 {
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            (&self.name, &self.subtype, self.xref, &self.pages).hash(&mut hasher);
            hasher.finish()
        }

        fn __repr__(&self) -> String {
            let name = self
                .name
                .as_ref()
                .map_or("None".to_string(), |n| format!("'{n}'"));
            format!(
                "Font(name={name}, subtype='{}', embedded={}, pages={:?})",
                self.subtype,
                py_bool(self.embedded),
                self.pages
            )
        }
    }

    // The fonts of the document in `data`, with their files.
    fn extract_page_fonts(data: &[u8], password: Option<&[Vec<u8>]>) -> PyResult<Vec<PdfFont>> {
        let mut document = unlocked_document(data, password)?;
        let entries = document_fonts(&mut document);
        let mut fonts = Vec::new();
        for entry in entries {
            let file = entry.read_file(&mut document);
            fonts.push(PdfFont {
                name: entry.base_font,
                subtype: entry.subtype,
                descendant: entry.descendant,
                encoding: entry.encoding,
                embedded: entry.embedded,
                subset: entry.subset,
                xref: entry.id.map(|id| id.number),
                pages: entry.pages.iter().map(|p| p + 1).collect(),
                extension: entry.file_kind.map(|kind| kind.extension()),
                file: file.map(|f| f.data),
            });
        }
        Ok(fonts)
    }

    /// Return the fonts of the PDF, with the pages they are used on and, for
    /// those that are embedded, the font file.
    #[pyfunction]
    #[pyo3(signature = (path, *, password = None))]
    fn extract_fonts(
        py: Python<'_>,
        path: Source,
        password: Option<String>,
    ) -> PyResult<Vec<PdfFont>> {
        let password = password_candidates(py, password)?;
        work(py, || {
            let data = path.load()?;
            in_new_thread(move || extract_page_fonts(&data, password.as_deref()))
                .unwrap_or_else(|_| Err(damaged()))
        })?
    }

    /// Return the text inside a rectangle of a page: the characters whose
    /// center is in it, a line of the page on each line.
    ///
    /// `page` counts from 1, and `rect` is `(x0, y0, x1, y1)` in points from the
    /// top left corner of the page, as the box of a `Word` is.
    #[pyfunction]
    #[pyo3(signature = (path, page, rect, *, password = None))]
    fn extract_text_in(
        py: Python<'_>,
        path: Source,
        page: i64,
        rect: (f64, f64, f64, f64),
        password: Option<String>,
    ) -> PyResult<String> {
        let password = password_candidates(py, password)?;
        let (found, failures) = work(py, || {
            let data = path.load()?;
            in_new_thread(move || extract_colored_blocks(&data, password.as_deref()))
                .unwrap_or_else(|_| Err(damaged()))
        })??;
        let index = one_page_index(page, found.len())?;
        for failure in failures.iter().filter(|f| f.index == index) {
            warn(py, failure, "text")?;
        }
        Ok(selected_in(&found, index, rect))
    }

    /// Return the text from the character nearest `start` to the one nearest
    /// `end`, as selecting from one point to the other gives it.
    ///
    /// `page` counts from 1; the points are `(x, y)` in points from the top
    /// left corner of the page, in either order.
    #[pyfunction]
    #[pyo3(signature = (path, page, start, end, *, password = None))]
    fn extract_text_between(
        py: Python<'_>,
        path: Source,
        page: i64,
        start: (f64, f64),
        end: (f64, f64),
        password: Option<String>,
    ) -> PyResult<String> {
        let password = password_candidates(py, password)?;
        let (found, failures) = work(py, || {
            let data = path.load()?;
            in_new_thread(move || extract_colored_blocks(&data, password.as_deref()))
                .unwrap_or_else(|_| Err(damaged()))
        })??;
        let index = one_page_index(page, found.len())?;
        for failure in failures.iter().filter(|f| f.index == index) {
            warn(py, failure, "text")?;
        }
        Ok(selected_between(&found, index, start, end))
    }

    /// Return the trace of the text of the PDF: one dictionary for each page,
    /// with its `spans`, the strings it shows in the order they were painted,
    /// with how each was painted and its glyphs.
    ///
    /// `pages` are the pages to read, counted from 1 (all by default).
    #[pyfunction]
    #[pyo3(signature = (path, *, pages = None, password = None))]
    fn extract_trace<'py>(
        py: Python<'py>,
        path: Source,
        pages: Option<Vec<i64>>,
        password: Option<String>,
    ) -> PyResult<Vec<Bound<'py, PyDict>>> {
        let password = password_candidates(py, password)?;
        let (traces, areas, failures) = work(py, || {
            let data = path.load()?;
            in_new_thread(move || {
                let mut document = unlocked_document(&data, password.as_deref())?;
                let areas: Vec<Rectangle> = document.pages().iter().map(Page::crop_box).collect();
                let mut failures = Vec::new();
                let traces = document_trace(&mut document);
                for (index, trace) in traces.iter().enumerate() {
                    note_problem(&mut failures, index, trace.problem);
                }
                Ok((traces, areas, failures))
            })
            .unwrap_or_else(|_| Err(damaged()))
        })??;
        let only = pages
            .map(|pages| page_indexes(Some(pages), traces.len()))
            .transpose()?;
        let mut result = Vec::new();
        for (index, trace) in traces.into_iter().enumerate() {
            if only.as_ref().is_some_and(|only| !only.contains(&index)) {
                continue;
            }
            for failure in failures.iter().filter(|f| f.index == index) {
                warn(py, failure, "text")?;
            }
            let area = areas[index];
            let point = |(x, y): (f64, f64)| (x - area.left, area.top - y);
            let mut spans = Vec::new();
            for span in trace.spans {
                let d = PyDict::new(py);
                d.set_item("seqno", span.sequence)?;
                d.set_item(
                    "type",
                    match span.mode {
                        TextRenderingMode::Fill => "fill",
                        TextRenderingMode::Stroke => "stroke",
                        TextRenderingMode::FillStroke => "fill_stroke",
                        TextRenderingMode::Invisible => "invisible",
                        TextRenderingMode::FillClip => "fill_clip",
                        TextRenderingMode::StrokeClip => "stroke_clip",
                        TextRenderingMode::FillStrokeClip => "fill_stroke_clip",
                        TextRenderingMode::Clip => "clip",
                    },
                )?;
                d.set_item("font", span.font)?;
                d.set_item("size", span.size)?;
                d.set_item("flags", span.flags)?;
                d.set_item("color", (span.color[0], span.color[1], span.color[2]))?;
                d.set_item("opacity", span.opacity)?;
                d.set_item("linewidth", span.line_width)?;
                d.set_item("dir", (span.direction.0 + 0.0, 0.0 - span.direction.1))?;
                d.set_item("wmode", u8::from(span.vertical))?;
                d.set_item("ascender", span.ascender)?;
                d.set_item("descender", span.descender)?;
                d.set_item("bbox", from_top_left(span.bbox, area))?;
                let chars: Vec<_> = span
                    .chars
                    .into_iter()
                    .map(|c| (c.text, c.code, point(c.origin), from_top_left(c.bbox, area)))
                    .collect();
                d.set_item("chars", chars)?;
                spans.push(d);
            }
            let page = PyDict::new(py);
            page.set_item("page", index + 1)?;
            page.set_item("spans", spans)?;
            result.push(page);
        }
        Ok(result)
    }

    /// A candidate. Its representation deliberately omits the matched value.
    #[pyclass(frozen, module = "ozaru", get_all)]
    struct SensitiveMatch {
        kind: String,
        page: usize,
        text: String,
        boxes: Boxes,
    }

    fn sensitive_rules(
        patterns: Option<Vec<String>>,
    ) -> PyResult<ozaru_engine::text::sensitive::Patterns> {
        let names = patterns.unwrap_or_else(|| {
            ["email", "phone", "credit_card", "ip"]
                .map(String::from)
                .to_vec()
        });

        ozaru_engine::text::sensitive::Patterns::new(&names).map_err(PyValueError::new_err)
    }

    #[pyfunction]
    #[pyo3(signature = (values, patterns=None))]
    fn _sensitive_properties(
        py: Python<'_>,
        values: Vec<String>,
        patterns: Option<Vec<String>>,
    ) -> PyResult<Vec<Vec<String>>> {
        let rules = sensitive_rules(patterns)?;
        work(py, move || {
            values
                .iter()
                .map(|v| rules.matching_kinds(v).map_err(PyValueError::new_err))
                .collect::<PyResult<Vec<_>>>()
        })?
    }

    #[pyfunction]
    #[pyo3(signature = (path, password=None))]
    fn _redaction_gaps(
        py: Python<'_>,
        path: Source,
        password: Option<String>,
    ) -> PyResult<Vec<String>> {
        let password = password_candidates(py, password)?;
        work(py, || {
            let data = path.load()?;
            in_new_thread(move || {
                let mut doc = unlocked_document(&data, password.as_deref())?;
                let mut gaps = Vec::new();
                if doc.resolver().trailer().get("Prev").is_some() {
                    gaps.push("previous_revisions".to_owned());
                }
                set_visibility(doc.resolver(), Visibility::all_visible());
                let images = document_image_placements(&mut doc);
                if images.iter().any(|page| page.problem.is_some()) {
                    gaps.push("image_extraction".to_owned());
                }
                if images.iter().any(|page| !page.images.is_empty()) {
                    gaps.push("image_pixels".to_owned());
                }
                Ok(gaps)
            })
            .unwrap_or_else(|_| Err(damaged()))
        })?
    }

    // Identify the exact snapshot inspected by both report checks.
    #[pyfunction]
    fn _report_digest(py: Python<'_>, data: &[u8]) -> PyResult<Vec<u8>> {
        work(py, || Hash::Sha256.digest(&[data]))
    }

    /// A solid rectangle painted over earlier glyphs, without the text.
    #[pyclass(frozen, module = "ozaru", get_all, skip_from_py_object)]
    #[derive(Clone)]
    struct RedactionOverlay {
        page: usize,
        bbox: (f64, f64, f64, f64),
        glyphs: usize,
        unmapped: usize,
        color: (u8, u8, u8),
    }

    #[pyclass(frozen, module = "ozaru", get_all)]
    struct RedactionAudit {
        overlays: Vec<RedactionOverlay>,
        incomplete_pages: Vec<usize>,
        image_pages: Vec<usize>,
    }

    #[pymethods]
    impl RedactionAudit {
        #[getter]
        fn status(&self) -> &'static str {
            if self.overlays.iter().any(|r| r.glyphs > 0) {
                "suspicious"
            } else if !self.incomplete_pages.is_empty() || !self.image_pages.is_empty() {
                "inconclusive"
            } else {
                "no_overlays_found"
            }
        }
    }

    /// Locate possible redactions drawn over text, including hidden layers.
    #[pyfunction]
    #[pyo3(signature=(path, *, pages=None, password=None))]
    fn audit_redactions(
        py: Python<'_>,
        path: Source,
        pages: Option<Vec<i64>>,
        password: Option<String>,
    ) -> PyResult<RedactionAudit> {
        let password = password_candidates(py, password)?;
        work(py, || {
            let data = path.load()?;
            in_new_thread(move || {
                let mut doc = unlocked_document(&data, password.as_deref())?;
                let mut selected = page_indexes(pages, doc.page_count())?;
                selected.sort_unstable();
                selected.dedup();
                if selected.is_empty() {
                    return Err(PyValueError::new_err("Select at least one page"));
                }
                let mut interpreter = ozaru_engine::content::Interpreter::painting(doc.limits());
                let mut result = RedactionAudit {
                    overlays: Vec::new(),
                    incomplete_pages: Vec::new(),
                    image_pages: Vec::new(),
                };
                for index in selected {
                    let page = doc.pages()[index].clone();
                    let number = index + 1;
                    if page.is_damaged() {
                        result.incomplete_pages.push(number);
                        continue;
                    }
                    let crop = page.crop_box();
                    let content = interpreter.run_page(doc.resolver(), &page);
                    let audit = ozaru_engine::redaction::audit_page(&content, crop);
                    if audit.incomplete {
                        result.incomplete_pages.push(number);
                    }
                    if audit.has_images {
                        result.image_pages.push(number);
                    }
                    if result.overlays.len() + audit.overlays.len() > 100_000 {
                        return Err(PyValueError::new_err("Too many redaction overlays"));
                    }
                    for r in audit.overlays {
                        result.overlays.push(RedactionOverlay {
                            page: number,
                            bbox: from_top_left(r.bbox, crop),
                            glyphs: r.glyphs,
                            unmapped: r.unmapped,
                            color: r.color.into(),
                        });
                    }
                }
                Ok(result)
            })
            .unwrap_or_else(|_| Err(damaged()))
        })?
    }

    /// Locate potential sensitive data in page text, including hidden layers by default.
    #[pyfunction]
    #[pyo3(signature = (path, *, patterns=None, pages=None, password=None, hidden=true))]
    fn find_sensitive(
        py: Python<'_>,
        path: Source,
        patterns: Option<Vec<String>>,
        pages: Option<Vec<i64>>,
        password: Option<String>,
        hidden: bool,
    ) -> PyResult<Vec<SensitiveMatch>> {
        let (found, incomplete) = scan_sensitive(py, path, patterns, pages, password, hidden)?;
        if incomplete {
            return Err(PyValueError::new_err(
                "Incomplete page text: sensitive scan stopped",
            ));
        }
        Ok(found)
    }

    // The verifier must retain findings on readable pages even when another
    // page is damaged. Edits still require a complete scan.
    #[pyfunction]
    #[pyo3(signature = (path, patterns=None, password=None))]
    fn _verify_page_text(
        py: Python<'_>,
        path: Source,
        patterns: Option<Vec<String>>,
        password: Option<String>,
    ) -> PyResult<(Vec<SensitiveMatch>, bool)> {
        scan_sensitive(py, path, patterns, None, password, true)
    }

    fn scan_sensitive(
        py: Python<'_>,
        path: Source,
        patterns: Option<Vec<String>>,
        pages: Option<Vec<i64>>,
        password: Option<String>,
        hidden: bool,
    ) -> PyResult<(Vec<SensitiveMatch>, bool)> {
        let rules = sensitive_rules(patterns)?;
        let password = password_candidates(py, password)?;
        work(py, || {
            let data = path.load()?;
            in_new_thread(move || {
                let (all, failures) = blocks_of_pages(&data, password.as_deref(), false, hidden)?;
                let mut selected = page_indexes(pages, all.len())?;
                selected.sort_unstable();
                selected.dedup();
                let mut result = Vec::new();
                for index in selected {
                    let (area, blocks) = &all[index];
                    for (kind, m) in rules
                        .find(blocks, 100_000 - result.len())
                        .map_err(PyValueError::new_err)?
                    {
                        result.push(SensitiveMatch {
                            kind,
                            page: index + 1,
                            text: m.text,
                            boxes: m
                                .boxes
                                .into_iter()
                                .map(|b| from_top_left(b, *area))
                                .collect(),
                        });
                    }
                }
                Ok((result, !failures.is_empty()))
            })
            .unwrap_or_else(|_| Err(damaged()))
        })?
    }

    /// Find `text` in the PDF and return where it is, page by page.
    ///
    /// Letters of any case match unless `case_sensitive`, runs of whitespace
    /// count as one space, and a match can go over several lines. `pages` are
    /// the pages to search, counted from 1 (all by default). Text of the layers
    /// the PDF hides is found only with `hidden`.
    #[pyfunction]
    #[pyo3(signature = (path, text, *, case_sensitive = false, pages = None, password = None, hidden = false))]
    fn search(
        py: Python<'_>,
        path: Source,
        text: String,
        case_sensitive: bool,
        pages: Option<Vec<i64>>,
        password: Option<String>,
        hidden: bool,
    ) -> PyResult<Vec<Match>> {
        let password = password_candidates(py, password)?;
        let (found, only, failures) = work(py, || {
            let data = path.load()?;
            in_new_thread(move || {
                let (found, failures) = blocks_of_pages(&data, password.as_deref(), true, hidden)?;
                let only = pages
                    .map(|pages| page_indexes(Some(pages), found.len()))
                    .transpose()?;
                Ok((found, only, failures))
            })
            .unwrap_or_else(|_| Err(damaged()))
        })??;
        for failure in &failures {
            warn(py, failure, "text")?;
        }
        Ok(matches_of(
            &found,
            &text,
            case_sensitive,
            only.as_deref(),
            true,
        ))
    }

    /// Return the tables of the PDF, page by page.
    ///
    /// `strategy` is `"lines"` for grids made of lines the page draws, `"text"`
    /// for text that lines up in columns, or `"both"` (the default): lines
    /// first, and text where there are no lines.
    #[pyfunction]
    #[pyo3(signature = (path, *, strategy = "both", password = None))]
    fn extract_tables(
        py: Python<'_>,
        path: Source,
        strategy: &str,
        password: Option<String>,
    ) -> PyResult<Vec<Table>> {
        let strategy = table_strategy(strategy)?;
        let password = password_candidates(py, password)?;
        let (tables, failures) = work(py, || {
            let data = path.load()?;
            in_new_thread(move || extract_page_tables(&data, password.as_deref(), strategy))
                .unwrap_or_else(|_| Err(damaged()))
        })??;
        for failure in &failures {
            warn(py, failure, "text")?;
        }
        Ok(tables)
    }

    // The Python classes of the structure of a page, which differ in their
    // fields and their repr; the box, equality and hash are the same.
    macro_rules! page_item {
        ($(#[$meta:meta])* $name:ident { $( $(#[$fmeta:meta])* $field:ident: $ty:ty ),* $(,)? } repr($($shown:ident),*)) => {
            $(#[$meta])*
            #[pyclass(frozen, module = "ozaru")]
            #[derive(Debug, PartialEq)]
            struct $name {
                $( $(#[$fmeta])* #[pyo3(get)] $field: $ty, )*
                #[pyo3(get)]
                x0: f64,
                #[pyo3(get)]
                y0: f64,
                #[pyo3(get)]
                x1: f64,
                #[pyo3(get)]
                y1: f64,
            }

            #[pymethods]
            impl $name {
                /// The box as a tuple: `(x0, y0, x1, y1)`.
                #[getter]
                fn bbox(&self) -> (f64, f64, f64, f64) {
                    (self.x0, self.y0, self.x1, self.y1)
                }

                fn __eq__(&self, other: &Bound<'_, PyAny>) -> bool {
                    other.cast::<Self>().is_ok_and(|other| *self == *other.get())
                }

                fn __hash__(&self, py: Python<'_>) -> PyResult<isize> {
                    PyString::new(py, &format!("{self:?}")).hash()
                }

                fn __repr__(&self, py: Python<'_>) -> PyResult<String> {
                    let mut text = format!("{}(page={}", stringify!($name), self.page);
                    $(
                        let value = format!("{:?}", self.$shown);
                        text.push_str(&format!(", {}={}", stringify!($shown), value));
                    )*
                    let _ = py;
                    text.push(')');
                    Ok(text)
                }
            }
        };
    }

    page_item! {
        /// A line of text of a PDF, with its font.
        ///
        /// The box is measured as the box of a `Word` is.
        TextLine {
            page: usize,
            /// The number of its block on the page, starting at 1.
            block: usize,
            text: String,
            /// The size of its largest character, in points.
            size: f64,
            /// The font of its first piece of text, as the PDF names it.
            font: Option<String>,
            /// Whether all its text is in a bold font.
            bold: bool,
            /// Whether all its text is in an italic font.
            italic: bool,
        } repr(text, size)
    }

    page_item! {
        /// A heading of a PDF: a short piece of text larger than the body text
        /// of the document.
        ///
        /// The box is measured as the box of a `Word` is.
        Heading {
            page: usize,
            /// From 1, the largest.
            level: usize,
            text: String,
            /// The size of its text, in points.
            size: f64,
        } repr(level, text)
    }

    page_item! {
        /// A part of a page that stands on its own: a heading, a paragraph, a
        /// list, a table or an image.
        ///
        /// The box is measured as the box of a `Word` is.
        Region {
            page: usize,
            /// `"heading"`, `"paragraph"`, `"list"`, `"table"` or `"image"`.
            kind: String,
            /// The level of a heading, from 1; `None` for the rest.
            level: Option<usize>,
            /// Its text: a list has an item on each line without its marker, a
            /// table is Markdown, and an image has none.
            text: String,
        } repr(kind, text)
    }

    // The lines, headings and regions of every page.
    fn extract_structure(
        data: &[u8],
        password: Option<&[Vec<u8>]>,
    ) -> PyResult<(Structure, Vec<PageFailure>)> {
        let mut document = unlocked_document(data, password)?;
        let visible: Vec<Rectangle> = document.pages().iter().map(Page::crop_box).collect();
        let (mut lines, mut headings, mut regions, mut failures) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for (index, page) in document_structure(&mut document, TableStrategy::Both)
            .into_iter()
            .enumerate()
        {
            note_problem(&mut failures, index, page.problem);
            let area = visible[index];
            for line in &page.lines {
                let (x0, y0, x1, y1) = from_top_left(line.bbox, area);
                lines.push(TextLine {
                    page: index + 1,
                    block: line.block + 1,
                    text: line.text.clone(),
                    size: line.size,
                    font: line.font.clone(),
                    bold: line.bold,
                    italic: line.italic,
                    x0,
                    y0,
                    x1,
                    y1,
                });
            }
            for heading in page.headings() {
                let (x0, y0, x1, y1) = from_top_left(heading.bbox, area);
                headings.push(Heading {
                    page: index + 1,
                    level: heading.level,
                    text: heading.text,
                    size: heading.size,
                    x0,
                    y0,
                    x1,
                    y1,
                });
            }
            for region in page.regions {
                let (x0, y0, x1, y1) = from_top_left(region.bbox, area);
                let kind = match region.kind {
                    RegionKind::Heading => "heading",
                    RegionKind::Paragraph => "paragraph",
                    RegionKind::List => "list",
                    RegionKind::Table => "table",
                    RegionKind::Image => "image",
                };
                regions.push(Region {
                    page: index + 1,
                    kind: kind.to_string(),
                    level: region.level,
                    text: region.text,
                    x0,
                    y0,
                    x1,
                    y1,
                });
            }
        }
        Ok(((lines, headings, regions), failures))
    }

    type Structure = (Vec<TextLine>, Vec<Heading>, Vec<Region>);

    fn read_structure(
        py: Python<'_>,
        path: Source,
        password: Option<String>,
    ) -> PyResult<Structure> {
        let password = password_candidates(py, password)?;
        let (structure, failures) = work(py, || {
            let data = path.load()?;
            in_new_thread(move || extract_structure(&data, password.as_deref()))
                .unwrap_or_else(|_| Err(damaged()))
        })??;
        for failure in &failures {
            warn(py, failure, "text")?;
        }
        Ok(structure)
    }

    /// Return every line of text of the PDF, page by page, with its size and
    /// font.
    #[pyfunction]
    #[pyo3(signature = (path, *, password = None))]
    fn extract_lines(
        py: Python<'_>,
        path: Source,
        password: Option<String>,
    ) -> PyResult<Vec<TextLine>> {
        Ok(read_structure(py, path, password)?.0)
    }

    /// Return the headings of the PDF, page by page, with their level: 1 for
    /// the largest text.
    ///
    /// A heading is a short piece of text, not a list item, in a size more
    /// than 12 % larger than the body text of the whole document. Up to six
    /// sizes make levels 1 to 6.
    #[pyfunction]
    #[pyo3(signature = (path, *, password = None))]
    fn extract_headings(
        py: Python<'_>,
        path: Source,
        password: Option<String>,
    ) -> PyResult<Vec<Heading>> {
        Ok(read_structure(py, path, password)?.1)
    }

    /// Return the regions of the PDF, page by page and from the top: headings,
    /// paragraphs, lists, tables and images, each with its box.
    #[pyfunction]
    #[pyo3(signature = (path, *, password = None))]
    fn extract_regions(
        py: Python<'_>,
        path: Source,
        password: Option<String>,
    ) -> PyResult<Vec<Region>> {
        Ok(read_structure(py, path, password)?.2)
    }

    /// Return the PDF as Markdown: headings by the size of their text, bold
    /// and italic by the font, lists and tables. With `page_markers`, each page
    /// starts with a comment, `<!-- page 2 -->`. `strategy` is as in
    /// `extract_tables`.
    #[pyfunction]
    #[pyo3(signature = (path, *, page_markers = false, strategy = "both", password = None))]
    fn to_markdown(
        py: Python<'_>,
        path: Source,
        page_markers: bool,
        strategy: &str,
        password: Option<String>,
    ) -> PyResult<String> {
        let strategy = table_strategy(strategy)?;
        let password = password_candidates(py, password)?;
        let (pages, failures) = work(py, || {
            let data = path.load()?;
            in_new_thread(move || page_markdowns(&data, password.as_deref(), strategy))
                .unwrap_or_else(|_| Err(damaged()))
        })??;
        for failure in &failures {
            warn(py, failure, "text")?;
        }
        Ok(join_markdown(&pages, page_markers))
    }

    // The font a name stands for: its PostScript name or a common spelling.
    fn parse_font(name: &str) -> PyResult<StandardFont> {
        let lower = name.to_ascii_lowercase().replace([' ', '_'], "-");
        let alias = match lower.as_str() {
            "helvetica" | "arial" | "sans" | "sans-serif" => Some(StandardFont::Helvetica),
            "helvetica-bold" | "arial-bold" => Some(StandardFont::HelveticaBold),
            "helvetica-oblique" | "helvetica-italic" | "arial-italic" => {
                Some(StandardFont::HelveticaOblique)
            }
            "helvetica-boldoblique" | "helvetica-bolditalic" | "arial-bolditalic" => {
                Some(StandardFont::HelveticaBoldOblique)
            }
            "times" | "times-roman" | "serif" => Some(StandardFont::TimesRoman),
            "times-bold" => Some(StandardFont::TimesBold),
            "times-italic" => Some(StandardFont::TimesItalic),
            "times-bolditalic" => Some(StandardFont::TimesBoldItalic),
            "courier" | "mono" | "monospace" => Some(StandardFont::Courier),
            "courier-bold" => Some(StandardFont::CourierBold),
            "courier-oblique" | "courier-italic" => Some(StandardFont::CourierOblique),
            "courier-boldoblique" | "courier-bolditalic" => Some(StandardFont::CourierBoldOblique),
            "symbol" => Some(StandardFont::Symbol),
            "zapfdingbats" | "dingbats" => Some(StandardFont::ZapfDingbats),
            _ => None,
        };
        alias
            .or_else(|| StandardFont::from_base_font(name.as_bytes()))
            .ok_or_else(|| {
                PyValueError::new_err(format!(
                    "Unknown font {name:?}: use Helvetica, Times-Roman or Courier, with -Bold, \
                     -Italic or -BoldItalic, Symbol or ZapfDingbats"
                ))
            })
    }

    // The name of a font as text: what it is given as, a string or a path, or
    // `default`.
    fn font_name(font: Option<&Bound<'_, PyAny>>, default: &str) -> PyResult<String> {
        match font {
            None => Ok(default.to_string()),
            Some(font) => font
                .py()
                .import("os")?
                .call_method1("fspath", (font,))?
                .extract(),
        }
    }

    // A font to draw with: a standard one, or a file of the user's.
    #[derive(Clone)]
    enum DrawFont {
        Standard(StandardFont),
        Cjk(CjkFont),
        // A font file, with whether its kerning and its ligatures are used.
        File(Arc<EmbeddedFont>, (bool, bool)),
    }

    impl DrawFont {
        // The same font with its kerning and ligatures used or not; the
        // standard and Asian fonts have none.
        fn shaped(self, kerning: bool, ligatures: bool) -> Self {
            match self {
                Self::File(font, _) => Self::File(font, (kerning, ligatures)),
                other => other,
            }
        }

        fn text_width(&self, size: f64, text: &str) -> Result<f64, ozaru_engine::base::Error> {
            match self {
                Self::Standard(font) => text_width(*font, size, text),
                Self::Cjk(font) => font.text_width(size, text),
                Self::File(font, (kerning, ligatures)) => {
                    font.shaped_width(size, text, *kerning, *ligatures)
                }
            }
        }

        fn ascender_descender(&self) -> (f64, f64) {
            match self {
                Self::Standard(font) => font.ascender_descender(),
                Self::Cjk(_) => (880.0, -120.0),
                Self::File(font, _) => font.ascender_descender(),
            }
        }

        fn name(&self) -> String {
            match self {
                Self::Standard(font) => font.name().to_string(),
                Self::Cjk(font) => font.name().to_string(),
                Self::File(font, _) => font.name().to_string(),
            }
        }

        fn is_standard(&self) -> bool {
            matches!(self, Self::Standard(_))
        }
    }

    // The font a name stands for: a standard one, or the path of a TrueType
    // file, which is read once for all the drawings that name it.
    fn resolve_font(
        name: &str,
        loaded: &mut HashMap<String, Arc<EmbeddedFont>>,
    ) -> PyResult<DrawFont> {
        let standard = parse_font(name);
        let Err(unknown) = standard else {
            return standard.map(DrawFont::Standard);
        };
        if let Some(font) = CjkFont::from_name(name) {
            return Ok(DrawFont::Cjk(font));
        }
        if let Some(font) = loaded.get(name) {
            return Ok(DrawFont::File(Arc::clone(font), (false, false)));
        }
        let path = std::path::Path::new(name);
        if !path.is_file() {
            return Err(PyValueError::new_err(format!(
                "{unknown}, or the path of a TrueType font file (.ttf)"
            )));
        }
        let bytes = std::fs::read(path)
            .map_err(|e| PyOSError::new_err(format!("Could not read the font {name}: {e}")))?;
        let font = EmbeddedFont::parse(&bytes).map_err(|e| match e.kind() {
            EngineError::FontNotEmbeddable => PyValueError::new_err(format!(
                "The license of the font {name} doesn't let it be embedded in a document"
            )),
            _ => PyValueError::new_err(format!(
                "The font {name} isn't a TrueType font that can be used: use a .ttf file \
                 with TrueType outlines (an .otf with PostScript outlines isn't supported)"
            )),
        })?;
        let font = Arc::new(font);
        loaded.insert(name.to_string(), Arc::clone(&font));
        Ok(DrawFont::File(font, (false, false)))
    }

    // The error for a character the font doesn't have.
    fn drawing_error(error: ozaru_engine::base::Error, font: &DrawFont, text: &str) -> PyErr {
        match error.kind() {
            EngineError::UnsupportedCharacter => {
                let bad = text
                    .chars()
                    .find(|c| font.text_width(1.0, &c.to_string()).is_err())
                    .map_or_else(String::new, |c| format!(" {c:?}"));
                let reason = if matches!(font, DrawFont::Cjk(_)) {
                    "the Asian fonts take characters of the Basic Multilingual Plane, which has no emoji or rare ideographs, and no control characters"
                } else if font.is_standard() {
                    "the standard fonts have the letters of Western Europe only"
                } else {
                    "use a font that has it"
                };
                PyValueError::new_err(format!(
                    "The font {} can't draw the character{bad}: {reason}",
                    font.name()
                ))
            }
            _ => save_error(error),
        }
    }

    /// Return the width of `text` in points, in a standard font or a TrueType
    /// font file at `size`.
    #[pyfunction]
    #[pyo3(name = "text_width", signature = (text, *, font = None, size = 12.0, kerning = false, ligatures = false))]
    fn text_width_of(
        text: &str,
        font: Option<Bound<'_, PyAny>>,
        size: f64,
        kerning: bool,
        ligatures: bool,
    ) -> PyResult<f64> {
        let font = resolve_font(&font_name(font.as_ref(), "Helvetica")?, &mut HashMap::new())?
            .shaped(kerning, ligatures);
        font.text_width(size, text)
            .map_err(|e| drawing_error(e, &font, text))
    }

    // The lines a text breaks into for a box `width` by `height` at `size`, and
    // how many lines the box has room for.
    fn area_layout(
        font: &DrawFont,
        text: &str,
        (width, height): (f64, f64),
        size: f64,
        line_height: f64,
    ) -> PyResult<(Vec<ozaru_engine::writer::TextLine>, usize)> {
        let lines = wrap_lines(text, width, &mut |piece| font.text_width(size, piece))
            .map_err(|e| drawing_error(e, font, text))?;
        let (ascent, descent) = font.ascender_descender();
        let tall = (ascent - descent) * size / 1000.0;
        let pitch = size * line_height;
        let room = if height + 1e-6 < tall {
            0
        } else {
            ((height - tall + 1e-6) / pitch).floor() as usize + 1
        };
        Ok((lines, room))
    }

    // One style of a rich text.
    struct RichStyle {
        font: DrawFont,
        size: f64,
        color: Color,
    }

    // Rich text laid out at `scale` times its sizes: its lines, the distance of
    // each baseline from the top, how many lines have room in a box `height` tall,
    // and the height the lines shown take.
    type RichLayout = (Vec<ozaru_engine::writer::RichLine>, Vec<f64>, usize, f64);

    fn rich_layout(
        styles: &[RichStyle],
        runs: &[(String, usize)],
        (width, height): (f64, f64),
        scale: f64,
        line_height: f64,
    ) -> PyResult<RichLayout> {
        let lines = wrap_rich(runs, width, &mut |style, piece| {
            styles[style]
                .font
                .text_width(styles[style].size * scale, piece)
        })
        .map_err(|e| drawing_error(e, &styles[0].font, ""))?;
        let mut baselines = Vec::new();
        let mut shown = 0;
        let mut used = 0.0;
        let mut baseline = 0.0;
        let mut before = 0.0;
        for (index, line) in lines.iter().enumerate() {
            let mut used_styles: Vec<&RichStyle> =
                line.items.iter().map(|item| &styles[item.style]).collect();
            if used_styles.is_empty() {
                used_styles.push(&styles[0]);
            }
            let ascent = used_styles
                .iter()
                .map(|s| s.font.ascender_descender().0 * s.size * scale / 1000.0)
                .fold(0.0, f64::max);
            let descent = used_styles
                .iter()
                .map(|s| -s.font.ascender_descender().1 * s.size * scale / 1000.0)
                .fold(0.0, f64::max);
            let pitch = used_styles
                .iter()
                .map(|s| s.size * scale)
                .fold(0.0, f64::max)
                * line_height;
            // As far from the line above as its pitch, and never touching it.
            baseline = if index == 0 {
                ascent
            } else {
                baseline + pitch.max(before + ascent)
            };
            before = descent;
            baselines.push(baseline);
            if baseline + descent <= height + 1e-6 && shown == index {
                shown += 1;
                used = baseline + descent;
            }
        }
        Ok((lines, baselines, shown, used))
    }

    // The biggest size, from `size` down to `min`, at which a text fits a box.
    // `min` if it doesn't fit even there.
    fn fitting_size(
        font: &DrawFont,
        text: &str,
        area: (f64, f64),
        (size, min): (f64, f64),
        line_height: f64,
    ) -> PyResult<f64> {
        let fits = |at: f64| -> PyResult<bool> {
            let (lines, room) = area_layout(font, text, area, at, line_height)?;
            Ok(lines.len() <= room)
        };
        if size <= min || fits(size)? {
            return Ok(size);
        }
        if !fits(min)? {
            return Ok(min);
        }
        // `low` fits and `high` doesn't.
        let (mut low, mut high) = (min, size);
        for _ in 0..24 {
            let middle = (low + high) / 2.0;
            if fits(middle)? {
                low = middle;
            } else {
                high = middle;
            }
        }
        Ok(low)
    }

    /// Measure how a text breaks into lines in a box `width` points wide.
    #[pyfunction]
    #[pyo3(name = "_measure_area", signature = (text, width, font, size, line_height, kerning, ligatures))]
    fn measure_area(
        text: &str,
        width: f64,
        font: Option<Bound<'_, PyAny>>,
        size: f64,
        line_height: f64,
        kerning: bool,
        ligatures: bool,
    ) -> PyResult<(Vec<String>, f64, f64)> {
        let font = resolve_font(&font_name(font.as_ref(), "Helvetica")?, &mut HashMap::new())?
            .shaped(kerning, ligatures);
        let (lines, _) = area_layout(&font, text, (width, 0.0), size, line_height)?;
        let (ascent, descent) = font.ascender_descender();
        let tall = (ascent - descent) * size / 1000.0;
        let widest = lines.iter().map(|l| l.width).fold(0.0, f64::max);
        let height = if lines.is_empty() {
            0.0
        } else {
            (lines.len() - 1) as f64 * size * line_height + tall
        };
        Ok((lines.iter().map(|l| l.text()).collect(), widest, height))
    }

    type Color = [u8; 3];

    // How a shape is painted.
    struct Style {
        fill: Option<Color>,
        stroke: Option<Color>,
        width: f64,
        dash: Vec<f64>,
        opacity: f64,
        round: bool,
    }

    // How a free path is painted.
    struct PathStyle {
        fill: Option<Color>,
        stroke: Option<Color>,
        width: f64,
        dash: Vec<f64>,
        opacity: f64,
        even_odd: bool,
        cap: LineCap,
        join: LineJoin,
        miter_limit: f64,
    }

    enum Shape {
        Rectangle(f64, f64, f64, f64),
        Ellipse(f64, f64, f64, f64),
        Path(Vec<(f64, f64)>, bool),
    }

    enum DrawOp {
        Text {
            page: usize,
            x: f64,
            y: f64,
            text: String,
            font: DrawFont,
            size: f64,
            color: Color,
            opacity: f64,
            rotation: f64,
            align: String,
            middle: bool,
        },
        TextBox {
            page: usize,
            corners: (f64, f64, f64, f64),
            text: String,
            font: DrawFont,
            size: f64,
            color: Color,
            opacity: f64,
            align: Align,
            valign: String,
            line_height: f64,
            clip: bool,
            fit: Option<f64>,
        },
        RichText {
            page: usize,
            corners: (f64, f64, f64, f64),
            runs: Vec<(String, usize)>,
            styles: Vec<RichStyle>,
            opacity: f64,
            align: Align,
            valign: String,
            line_height: f64,
            clip: bool,
            fit: Option<f64>,
        },
        Path {
            page: usize,
            commands: Vec<(String, Vec<f64>)>,
            style: PathStyle,
        },
        Shape {
            page: usize,
            shape: Shape,
            style: Style,
        },
        Image {
            page: usize,
            x: f64,
            y: f64,
            width: f64,
            height: f64,
            image: Arc<EmbeddedImage>,
            opacity: f64,
            rotation: f64,
        },
    }

    fn field<'py, T: for<'a> FromPyObject<'a, 'py>>(
        item: &Bound<'py, PyDict>,
        key: &str,
    ) -> PyResult<T>
    where
        for<'a> <T as FromPyObject<'a, 'py>>::Error: Into<PyErr>,
    {
        let value = item
            .get_item(key)?
            .ok_or_else(|| PyValueError::new_err(format!("A drawing needs {key}")))?;
        value.extract::<T>().map_err(Into::into)
    }

    fn color_field(item: &Bound<'_, PyDict>, key: &str) -> PyResult<Option<Color>> {
        match item.get_item(key)? {
            Some(value) if !value.is_none() => value.extract::<Color>().map(Some),
            _ => Ok(None),
        }
    }

    // The picture an item names by `path` or gives as `data`, read once per file.
    fn load_image(
        item: &Bound<'_, PyDict>,
        loaded: &mut HashMap<String, Arc<EmbeddedImage>>,
    ) -> PyResult<Arc<EmbeddedImage>> {
        let path: Option<String> = match item.get_item("path")? {
            Some(value) if !value.is_none() => Some(value.extract()?),
            _ => None,
        };
        if let Some(path) = &path
            && let Some(image) = loaded.get(path)
        {
            return Ok(Arc::clone(image));
        }
        let (bytes, what): (Vec<u8>, String) = match &path {
            Some(path) => (
                std::fs::read(path).map_err(|e| match e.kind() {
                    ErrorKind::NotFound => {
                        PyFileNotFoundError::new_err(format!("There is no picture {path}"))
                    }
                    _ => PyOSError::new_err(format!("Could not read the picture {path}: {e}")),
                })?,
                path.clone(),
            ),
            None => (field(item, "data")?, "the picture".to_string()),
        };
        let image = EmbeddedImage::parse(&bytes).map_err(|e| match e.kind() {
            EngineError::UnsupportedImage => PyValueError::new_err(format!(
                "{what} isn't a JPEG, PNG, BMP, GIF, TIFF or JPEG 2000 file: other formats (WebP...) aren't supported yet"
            )),
            _ => PyValueError::new_err(format!("{what} is damaged and can't be used: {e}")),
        })?;
        let image = Arc::new(image);
        if let Some(path) = path {
            loaded.insert(path, Arc::clone(&image));
        }
        Ok(image)
    }

    fn draw_ops(items: &[Bound<'_, PyDict>]) -> PyResult<Vec<DrawOp>> {
        let mut ops = Vec::new();
        let mut loaded = HashMap::new();
        let mut images: HashMap<String, Arc<EmbeddedImage>> = HashMap::new();
        for item in items {
            let kind: String = field(item, "kind")?;
            let page: usize = field(item, "page")?;
            if page == 0 {
                return Err(PyValueError::new_err("Pages are counted from 1"));
            }
            let page = page - 1;
            if kind == "image" {
                let (width, height) = (
                    field::<Option<f64>>(item, "width")?,
                    field::<Option<f64>>(item, "height")?,
                );
                let image = load_image(item, &mut images)?;
                // A size not given follows from the other, keeping the shape of
                // the picture; neither means one point for each pixel.
                let ratio = f64::from(image.height()) / f64::from(image.width());
                let (width, height) = match (width, height) {
                    (Some(w), Some(h)) => (w, h),
                    (Some(w), None) => (w, w * ratio),
                    (None, Some(h)) => (h / ratio, h),
                    (None, None) => (f64::from(image.width()), f64::from(image.height())),
                };
                ops.push(DrawOp::Image {
                    page,
                    x: field(item, "x")?,
                    y: field(item, "y")?,
                    width,
                    height,
                    image,
                    opacity: field(item, "opacity")?,
                    rotation: field(item, "rotation")?,
                });
                continue;
            }
            if kind == "text" {
                let font: String = field(item, "font")?;
                ops.push(DrawOp::Text {
                    page,
                    x: field(item, "x")?,
                    y: field(item, "y")?,
                    text: field(item, "text")?,
                    font: resolve_font(&font, &mut loaded)?
                        .shaped(field(item, "kerning")?, field(item, "ligatures")?),
                    size: field(item, "size")?,
                    color: color_field(item, "color")?.unwrap_or([0, 0, 0]),
                    opacity: field(item, "opacity")?,
                    rotation: field(item, "rotation")?,
                    align: field(item, "align")?,
                    middle: field::<String>(item, "valign")? == "middle",
                });
                continue;
            }
            if kind == "textbox" {
                let font: String = field(item, "font")?;
                let align = match field::<String>(item, "align")?.as_str() {
                    "center" => Align::Center,
                    "right" => Align::Right,
                    "justify" => Align::Justify,
                    _ => Align::Left,
                };
                ops.push(DrawOp::TextBox {
                    page,
                    corners: field(item, "box")?,
                    text: field(item, "text")?,
                    font: resolve_font(&font, &mut loaded)?
                        .shaped(field(item, "kerning")?, field(item, "ligatures")?),
                    size: field(item, "size")?,
                    color: color_field(item, "color")?.unwrap_or([0, 0, 0]),
                    opacity: field(item, "opacity")?,
                    align,
                    valign: field(item, "valign")?,
                    line_height: field(item, "line_height")?,
                    clip: field::<String>(item, "overflow")? == "clip",
                    fit: field(item, "fit_min")?,
                });
                continue;
            }
            if kind == "richtext" {
                let align = match field::<String>(item, "align")?.as_str() {
                    "center" => Align::Center,
                    "right" => Align::Right,
                    "justify" => Align::Justify,
                    _ => Align::Left,
                };
                let mut styles = Vec::new();
                for (font, size, color, kerning, ligatures) in
                    field::<Vec<(String, f64, Color, bool, bool)>>(item, "styles")?
                {
                    styles.push(RichStyle {
                        font: resolve_font(&font, &mut loaded)?.shaped(kerning, ligatures),
                        size,
                        color,
                    });
                }
                ops.push(DrawOp::RichText {
                    page,
                    corners: field(item, "box")?,
                    runs: field(item, "runs")?,
                    styles,
                    opacity: field(item, "opacity")?,
                    align,
                    valign: field(item, "valign")?,
                    line_height: field(item, "line_height")?,
                    clip: field::<String>(item, "overflow")? == "clip",
                    fit: field(item, "fit_min")?,
                });
                continue;
            }
            if kind == "path" {
                let cap = match field::<String>(item, "cap")?.as_str() {
                    "round" => LineCap::Round,
                    "square" => LineCap::Square,
                    _ => LineCap::Butt,
                };
                let join = match field::<String>(item, "join")?.as_str() {
                    "round" => LineJoin::Round,
                    "bevel" => LineJoin::Bevel,
                    _ => LineJoin::Miter,
                };
                ops.push(DrawOp::Path {
                    page,
                    commands: field(item, "commands")?,
                    style: PathStyle {
                        fill: color_field(item, "fill")?,
                        stroke: color_field(item, "stroke")?,
                        width: field(item, "width")?,
                        dash: field(item, "dash")?,
                        opacity: field(item, "opacity")?,
                        even_odd: field(item, "even_odd")?,
                        cap,
                        join,
                        miter_limit: field(item, "miter_limit")?,
                    },
                });
                continue;
            }
            let shape = match kind.as_str() {
                "rect" | "ellipse" => {
                    let (x0, y0, x1, y1): (f64, f64, f64, f64) = field(item, "box")?;
                    if kind == "rect" {
                        Shape::Rectangle(x0, y0, x1, y1)
                    } else {
                        Shape::Ellipse(x0, y0, x1, y1)
                    }
                }
                "polygon" | "polyline" => {
                    let points: Vec<(f64, f64)> = field(item, "points")?;
                    if points.len() < 2 {
                        return Err(PyValueError::new_err("A path needs at least two points"));
                    }
                    Shape::Path(points, kind == "polygon")
                }
                other => {
                    return Err(PyValueError::new_err(format!("Unknown drawing {other:?}")));
                }
            };
            ops.push(DrawOp::Shape {
                page,
                shape,
                style: Style {
                    fill: color_field(item, "fill")?,
                    stroke: color_field(item, "stroke")?,
                    width: field(item, "width")?,
                    dash: field(item, "dash")?,
                    opacity: field(item, "opacity")?,
                    round: field::<bool>(item, "round")?,
                },
            });
        }
        Ok(ops)
    }

    // Puts `op` on `canvas`, from positions measured from the top left of the
    // visible area `area` to the default user space.
    fn paint(canvas: &mut Canvas, op: &DrawOp, area: Rectangle) -> PyResult<()> {
        let to_x = |x: f64| area.left + x;
        let to_y = |y: f64| area.top - y;
        match op {
            DrawOp::Text {
                x,
                y,
                text,
                font,
                size,
                color,
                opacity,
                rotation,
                align,
                middle,
                ..
            } => {
                let fail = |e| drawing_error(e, font, text);
                let width = font.text_width(*size, text).map_err(fail)?;
                let across = match align.as_str() {
                    "center" => -width / 2.0,
                    "right" => -width,
                    _ => 0.0,
                };
                let (ascent, descent) = font.ascender_descender();
                let down = if *middle {
                    -(ascent + descent) / 2.0 * size / 1000.0
                } else {
                    0.0
                };
                canvas.save();
                canvas.set_opacity(*opacity, *opacity).map_err(save_error)?;
                canvas.set_fill_color(*color);
                canvas
                    .rotate_around(to_x(*x), to_y(*y), *rotation)
                    .map_err(save_error)?;
                match font {
                    DrawFont::Standard(font) => canvas.text(across, down, text, *font, *size),
                    DrawFont::Cjk(font) => canvas.text_cjk(across, down, text, *font, *size),
                    DrawFont::File(font, (kerning, ligatures)) => {
                        canvas.text_shaped(across, down, text, font, *size, *kerning, *ligatures)
                    }
                }
                .map_err(|e| drawing_error(e, font, text))?;
                canvas.restore();
            }
            DrawOp::TextBox {
                corners: (x0, y0, x1, y1),
                text,
                font,
                size,
                color,
                opacity,
                align,
                valign,
                line_height,
                clip,
                fit,
                ..
            } => {
                let fail = |e| drawing_error(e, font, text);
                let (left, right) = (x0.min(*x1), x0.max(*x1));
                let (top, bottom) = (y0.min(*y1), y0.max(*y1));
                let (width, height) = (right - left, bottom - top);
                let fitted = match fit {
                    Some(min) => {
                        fitting_size(font, text, (width, height), (*size, *min), *line_height)?
                    }
                    None => *size,
                };
                let size = &fitted;
                let (lines, room) = area_layout(font, text, (width, height), *size, *line_height)?;
                let (ascent, descent) = font.ascender_descender();
                let (ascent, descent) = (ascent * size / 1000.0, descent * size / 1000.0);
                let pitch = size * line_height;
                let tall = ascent - descent;
                if lines.len() > room && !clip {
                    return Err(PyValueError::new_err(format!(
                        "The text doesn't fit the box: it takes {} lines and the box has room for {room} \
                         (use a bigger box or a smaller size, or overflow=\"clip\" to draw what fits)",
                        lines.len()
                    )));
                }
                let shown = &lines[..lines.len().min(room)];
                let used = if shown.is_empty() {
                    0.0
                } else {
                    (shown.len() - 1) as f64 * pitch + tall
                };
                let first =
                    top + match valign.as_str() {
                        "middle" => (height - used) / 2.0,
                        "bottom" => height - used,
                        _ => 0.0,
                    } + ascent;
                canvas.save();
                canvas.set_opacity(*opacity, *opacity).map_err(save_error)?;
                canvas.set_fill_color(*color);
                let space = font.text_width(*size, " ").map_err(fail)?;
                for (index, line) in shown.iter().enumerate() {
                    let baseline = to_y(first + index as f64 * pitch);
                    let start = line.start(*align, width);
                    let extra = if matches!(align, Align::Justify) {
                        line.extra_gap(width)
                    } else {
                        0.0
                    };
                    // A justified line is drawn a word at a time.
                    let pieces: Vec<String> = if extra > 0.0 {
                        line.words.clone()
                    } else if line.words.is_empty() {
                        Vec::new()
                    } else {
                        vec![line.text()]
                    };
                    let mut across = to_x(left + start);
                    for piece in pieces {
                        match font {
                            DrawFont::Standard(font) => {
                                canvas.text(across, baseline, &piece, *font, *size)
                            }
                            DrawFont::Cjk(font) => {
                                canvas.text_cjk(across, baseline, &piece, *font, *size)
                            }
                            DrawFont::File(font, (kerning, ligatures)) => canvas.text_shaped(
                                across, baseline, &piece, font, *size, *kerning, *ligatures,
                            ),
                        }
                        .map_err(fail)?;
                        across += font.text_width(*size, &piece).map_err(fail)? + space + extra;
                    }
                }
                canvas.restore();
            }
            DrawOp::RichText {
                corners: (x0, y0, x1, y1),
                runs,
                styles,
                opacity,
                align,
                valign,
                line_height,
                clip,
                fit,
                ..
            } => {
                let (left, right) = (x0.min(*x1), x0.max(*x1));
                let (top, bottom) = (y0.min(*y1), y0.max(*y1));
                let area = (right - left, bottom - top);
                // The scale of every size: 1, or the biggest down to `fit` that fits.
                let fits = |scale: f64| -> PyResult<bool> {
                    let (lines, _, shown, _) =
                        rich_layout(styles, runs, area, scale, *line_height)?;
                    Ok(shown == lines.len())
                };
                let scale = match fit {
                    Some(least) if !fits(1.0)? => {
                        let (mut low, mut high) = (*least, 1.0);
                        if fits(low)? {
                            for _ in 0..24 {
                                let middle = (low + high) / 2.0;
                                if fits(middle)? {
                                    low = middle;
                                } else {
                                    high = middle;
                                }
                            }
                        }
                        low
                    }
                    _ => 1.0,
                };
                let (lines, baselines, shown, used) =
                    rich_layout(styles, runs, area, scale, *line_height)?;
                if shown < lines.len() && !clip {
                    return Err(PyValueError::new_err(format!(
                        "The text doesn't fit the box: it takes {} lines and the box has room for {shown} \
                         (use a bigger box or smaller sizes, or overflow=\"clip\" to draw what fits)",
                        lines.len()
                    )));
                }
                let first = top
                    + match valign.as_str() {
                        "middle" => (area.1 - used) / 2.0,
                        "bottom" => area.1 - used,
                        _ => 0.0,
                    };
                canvas.save();
                canvas.set_opacity(*opacity, *opacity).map_err(save_error)?;
                for (line, baseline) in lines.iter().zip(&baselines).take(shown) {
                    let extra = if matches!(align, Align::Justify) {
                        line.extra_gap(area.0)
                    } else {
                        0.0
                    };
                    let mut across = to_x(left + line.start(*align, area.0));
                    let down = to_y(first + baseline);
                    for item in &line.items {
                        let style = &styles[item.style];
                        if !item.space {
                            let size = style.size * scale;
                            canvas.set_fill_color(style.color);
                            match &style.font {
                                DrawFont::Standard(font) => {
                                    canvas.text(across, down, &item.text, *font, size)
                                }
                                DrawFont::Cjk(font) => {
                                    canvas.text_cjk(across, down, &item.text, *font, size)
                                }
                                DrawFont::File(font, (kerning, ligatures)) => canvas.text_shaped(
                                    across, down, &item.text, font, size, *kerning, *ligatures,
                                ),
                            }
                            .map_err(|e| drawing_error(e, &style.font, &item.text))?;
                        }
                        across += item.width + if item.space { extra } else { 0.0 };
                    }
                }
                canvas.restore();
            }
            DrawOp::Image {
                x,
                y,
                width,
                height,
                image,
                opacity,
                rotation,
                ..
            } => {
                canvas.save();
                canvas.set_opacity(*opacity, *opacity).map_err(save_error)?;
                canvas
                    .rotate_around(to_x(*x), to_y(*y), *rotation)
                    .map_err(save_error)?;
                // (x, y) is the top left corner; the picture hangs from there.
                canvas
                    .image(0.0, -height, *width, *height, image)
                    .map_err(save_error)?;
                canvas.restore();
            }
            DrawOp::Path {
                commands, style, ..
            } => {
                canvas.save();
                canvas
                    .set_opacity(style.opacity, style.opacity)
                    .map_err(save_error)?;
                if let Some(fill) = style.fill {
                    canvas.set_fill_color(fill);
                }
                if let Some(stroke) = style.stroke {
                    canvas.set_stroke_color(stroke);
                    canvas.set_line_width(style.width).map_err(save_error)?;
                    canvas.set_dash(&style.dash, 0.0).map_err(save_error)?;
                    canvas.set_line_cap(style.cap);
                    canvas.set_line_join(style.join);
                    canvas
                        .set_miter_limit(style.miter_limit)
                        .map_err(save_error)?;
                }
                for (code, v) in commands {
                    match (code.as_str(), v.as_slice()) {
                        ("M", [x, y]) => canvas.move_to(to_x(*x), to_y(*y)),
                        ("L", [x, y]) => canvas.line_to(to_x(*x), to_y(*y)),
                        ("C", [x1, y1, x2, y2, x, y]) => canvas.curve_to(
                            to_x(*x1),
                            to_y(*y1),
                            to_x(*x2),
                            to_y(*y2),
                            to_x(*x),
                            to_y(*y),
                        ),
                        ("Z", []) => {
                            canvas.close_path();
                            Ok(())
                        }
                        _ => {
                            return Err(PyValueError::new_err(format!(
                                "Unknown path command {code:?}"
                            )));
                        }
                    }
                    .map_err(save_error)?;
                }
                match (style.fill.is_some(), style.stroke.is_some(), style.even_odd) {
                    (true, true, false) => canvas.fill_and_stroke(),
                    (true, true, true) => canvas.fill_and_stroke_even_odd(),
                    (true, false, false) => canvas.fill(),
                    (true, false, true) => canvas.fill_even_odd(),
                    (false, true, _) => canvas.stroke(),
                    (false, false, _) => canvas.end_path(),
                }
                canvas.restore();
            }
            DrawOp::Shape { shape, style, .. } => {
                canvas.save();
                canvas
                    .set_opacity(style.opacity, style.opacity)
                    .map_err(save_error)?;
                if let Some(fill) = style.fill {
                    canvas.set_fill_color(fill);
                }
                if let Some(stroke) = style.stroke {
                    canvas.set_stroke_color(stroke);
                    canvas.set_line_width(style.width).map_err(save_error)?;
                    canvas.set_dash(&style.dash, 0.0).map_err(save_error)?;
                    if style.round {
                        canvas.set_line_cap(LineCap::Round);
                        canvas.set_line_join(LineJoin::Round);
                    }
                }
                match shape {
                    Shape::Rectangle(x0, y0, x1, y1) | Shape::Ellipse(x0, y0, x1, y1) => {
                        let (left, right) = (to_x(x0.min(*x1)), to_x(x0.max(*x1)));
                        let (top, bottom) = (to_y(y0.min(*y1)), to_y(y0.max(*y1)));
                        if matches!(shape, Shape::Rectangle(..)) {
                            canvas
                                .rectangle(left, bottom, right - left, top - bottom)
                                .map_err(save_error)?;
                        } else {
                            canvas
                                .ellipse(left, bottom, right, top)
                                .map_err(save_error)?;
                        }
                    }
                    Shape::Path(points, closed) => {
                        for (index, (x, y)) in points.iter().enumerate() {
                            if index == 0 {
                                canvas.move_to(to_x(*x), to_y(*y)).map_err(save_error)?;
                            } else {
                                canvas.line_to(to_x(*x), to_y(*y)).map_err(save_error)?;
                            }
                        }
                        if *closed {
                            canvas.close_path();
                        }
                    }
                }
                match (style.fill.is_some(), style.stroke.is_some()) {
                    (true, true) => canvas.fill_and_stroke(),
                    (true, false) => canvas.fill(),
                    (false, true) => canvas.stroke(),
                    (false, false) => canvas.end_path(),
                }
                canvas.restore();
            }
        }
        Ok(())
    }

    fn op_page(op: &DrawOp) -> usize {
        match op {
            DrawOp::Text { page, .. }
            | DrawOp::TextBox { page, .. }
            | DrawOp::RichText { page, .. }
            | DrawOp::Path { page, .. }
            | DrawOp::Shape { page, .. }
            | DrawOp::Image { page, .. } => *page,
        }
    }

    // `draw` and what builds on it.
    fn draw_all(
        py: Python<'_>,
        path: Source,
        output: PathBuf,
        ops: Vec<DrawOp>,
        password: Option<String>,
        incremental: bool,
    ) -> PyResult<()> {
        run_edit(
            py,
            path,
            output,
            password,
            incremental,
            move |editor, boxes| {
                let mut canvases: Vec<(usize, Canvas)> = Vec::new();
                for op in &ops {
                    let page = op_page(op);
                    let Some(area) = boxes.get(page).copied() else {
                        return Err(PyIndexError::new_err(format!(
                            "There is no page {}: the PDF has {} pages",
                            page + 1,
                            boxes.len()
                        )));
                    };
                    let at = match canvases.iter().position(|(p, _)| *p == page) {
                        Some(at) => at,
                        None => {
                            canvases.push((page, Canvas::new()));
                            canvases.len() - 1
                        }
                    };
                    paint(&mut canvases[at].1, op, area)?;
                }
                for (page, canvas) in &canvases {
                    editor.draw(*page, canvas).map_err(save_error)?;
                }
                Ok(())
            },
        )
    }

    /// Draw on pages of the PDF and save the result to another file.
    ///
    /// `items` are `Text`, `Line`, `Rect`, `Ellipse` and `Polygon` objects, each
    /// for one page, drawn in order over what the page has. Positions are
    /// measured from the top left corner of the visible area of the page, as the
    /// boxes of words are.
    #[pyfunction]
    #[pyo3(name = "draw", signature = (path, output, items, *, password = None, incremental = false))]
    fn draw_items(
        py: Python<'_>,
        path: Source,
        output: PathBuf,
        items: Vec<Bound<'_, PyAny>>,
        password: Option<String>,
        incremental: bool,
    ) -> PyResult<()> {
        let wrong = || {
            pyo3::exceptions::PyTypeError::new_err(
                "Draw Text, TextArea, Picture, Line, Rect, Ellipse, Polygon and Shape objects",
            )
        };
        let mut dictionaries = Vec::with_capacity(items.len());
        for item in &items {
            if !item.hasattr("_op")? {
                return Err(wrong());
            }
            let described = item.call_method0("_op")?;
            dictionaries.push(described.cast_into::<PyDict>().map_err(|_| wrong())?);
        }
        let ops = draw_ops(&dictionaries)?;
        draw_all(py, path, output, ops, password, incremental)
    }

    /// Write `text` across the pages of the PDF and save the result to another
    /// file.
    ///
    /// The text is centered on each page, turned `rotation` degrees counterclockwise
    /// (45 by default), in `color` and `opacity`. `size` is in points: by default the
    /// text is as wide as 70 % of the diagonal of the page. `pages` are the pages to
    /// mark, counted from 1 (all by default).
    #[pyfunction]
    #[pyo3(signature = (path, output, text, *, pages = None, font = None, size = None, color = None, opacity = 0.3, rotation = 45.0, password = None, incremental = false))]
    #[allow(clippy::too_many_arguments)]
    fn add_watermark(
        py: Python<'_>,
        path: Source,
        output: PathBuf,
        text: String,
        pages: Option<Vec<i64>>,
        font: Option<Bound<'_, PyAny>>,
        size: Option<f64>,
        color: Option<Bound<'_, PyAny>>,
        opacity: f64,
        rotation: f64,
        password: Option<String>,
        incremental: bool,
    ) -> PyResult<()> {
        let font = resolve_font(
            &font_name(font.as_ref(), "Helvetica-Bold")?,
            &mut HashMap::new(),
        )?;
        let color: Option<Color> = match color {
            Some(color) => py
                .import("ozaru._draw")?
                .call_method1("_color", (color,))?
                .extract()?,
            None => None,
        };
        let color = color.unwrap_or([128, 128, 128]);
        if let Some(size) = size
            && !(size.is_finite() && size > 0.0)
        {
            return Err(PyValueError::new_err("The size must be a positive number"));
        }
        let unit = font
            .text_width(1.0, &text)
            .map_err(|e| drawing_error(e, &font, &text))?;
        run_edit(
            py,
            path,
            output,
            password,
            incremental,
            move |editor, boxes| {
                for index in page_indexes(pages, boxes.len())? {
                    let area = boxes[index];
                    let (width, height) = (area.width(), area.height());
                    let size = size.unwrap_or_else(|| {
                        let diagonal = width.hypot(height);
                        if unit > 0.0 {
                            0.7 * diagonal / unit
                        } else {
                            12.0
                        }
                    });
                    let op = DrawOp::Text {
                        page: index,
                        x: width / 2.0,
                        y: height / 2.0,
                        text: text.clone(),
                        font: font.clone(),
                        size,
                        color,
                        opacity,
                        rotation,
                        align: "center".to_string(),
                        middle: true,
                    };
                    let mut canvas = Canvas::new();
                    paint(&mut canvas, &op, area)?;
                    editor.draw(index, &canvas).map_err(save_error)?;
                }
                Ok(())
            },
        )
    }

    // What an annotation item says, with its positions as the item gave them:
    // points and boxes from the top left of the visible area of the page.
    type Boxes = Vec<(f64, f64, f64, f64)>;

    enum RawShape {
        Markup(MarkupKind, Boxes),
        Note(f64, f64, bool),
        Link((f64, f64, f64, f64), LinkTarget, f64),
        Square((f64, f64, f64, f64), Option<Color>, f64),
        Circle((f64, f64, f64, f64), Option<Color>, f64),
        Line((f64, f64), (f64, f64), f64, bool),
        Ink(Vec<Vec<(f64, f64)>>, f64),
        FreeText((f64, f64, f64, f64), String, f64, Option<Color>, f64),
    }

    // The shape in default user space, for the page whose visible area is `area`.
    fn engine_shape(raw: RawShape, area: Rectangle) -> AnnotationShape {
        let point = |x: f64, y: f64| [area.left + x, area.top - y];
        let rect = |(x0, y0, x1, y1): (f64, f64, f64, f64)| {
            [
                area.left + x0.min(x1),
                area.top - y0.max(y1),
                area.left + x0.max(x1),
                area.top - y0.min(y1),
            ]
        };
        match raw {
            RawShape::Markup(kind, boxes) => AnnotationShape::TextMarkup {
                kind,
                // The corners of each box: top left, top right, bottom left,
                // bottom right.
                quads: boxes
                    .iter()
                    .map(|&(x0, y0, x1, y1)| {
                        let [left, bottom, right, top] = rect((x0, y0, x1, y1));
                        [left, top, right, top, left, bottom, right, bottom]
                    })
                    .collect(),
            },
            RawShape::Note(x, y, open) => {
                let [x, y] = point(x, y);
                AnnotationShape::Note { x, y, open }
            }
            RawShape::Link(r, target, border_width) => AnnotationShape::Link {
                rect: rect(r),
                target,
                border_width,
            },
            RawShape::Square(r, fill, width) => AnnotationShape::Square {
                rect: rect(r),
                fill,
                width,
            },
            RawShape::Circle(r, fill, width) => AnnotationShape::Circle {
                rect: rect(r),
                fill,
                width,
            },
            RawShape::Line((x0, y0), (x1, y1), width, arrow) => AnnotationShape::Line {
                from: point(x0, y0),
                to: point(x1, y1),
                width,
                arrow,
            },
            RawShape::Ink(strokes, width) => AnnotationShape::Ink {
                strokes: strokes
                    .into_iter()
                    .map(|stroke| stroke.into_iter().map(|(x, y)| point(x, y)).collect())
                    .collect(),
                width,
            },
            RawShape::FreeText(r, text, size, fill, border_width) => AnnotationShape::FreeText {
                rect: rect(r),
                text,
                size,
                fill,
                border_width,
            },
        }
    }

    // The error for text the standard fonts can't draw in a text box.
    fn annotation_error(error: ozaru_engine::base::Error) -> PyErr {
        match error.kind() {
            EngineError::UnsupportedCharacter => PyValueError::new_err(
                "The text box can't draw a character of its text: the standard fonts have the \
                 letters of Western Europe only",
            ),
            EngineError::InvalidBox => PyValueError::new_err(
                "The annotation has no area or no points: a box needs different corners and a \
                 drawing needs points",
            ),
            _ => save_error(error),
        }
    }

    /// Add annotations to pages of the PDF and save the result to another file.
    ///
    /// `items` are `Highlight`, `Underline`, `StrikeOut`, `Squiggly`, `Note`, `Link`,
    /// `Box`, `Oval`, `Arrow`, `Ink` and `TextBox` objects. Their positions are
    /// measured from the top left corner of the visible area of the page, as the
    /// boxes of words and of search results are.
    #[pyfunction]
    #[pyo3(name = "annotate", signature = (path, output, items, *, password = None, incremental = false))]
    fn annotate_items(
        py: Python<'_>,
        path: Source,
        output: PathBuf,
        items: Vec<Bound<'_, PyAny>>,
        password: Option<String>,
        incremental: bool,
    ) -> PyResult<()> {
        let wrong = || {
            pyo3::exceptions::PyTypeError::new_err(
                "Annotate with Highlight, Underline, StrikeOut, Squiggly, Note, Link, Box, Oval, \
                 Arrow, Ink and TextBox objects",
            )
        };
        let mut notes: Vec<(usize, RawShape, NewAnnotation)> = Vec::new();
        for item in &items {
            if !item.hasattr("_annotation")? {
                return Err(wrong());
            }
            let d = item
                .call_method0("_annotation")?
                .cast_into::<PyDict>()
                .map_err(|_| wrong())?;
            let page: usize = field(&d, "page")?;
            if page == 0 {
                return Err(PyValueError::new_err("Pages are counted from 1"));
            }
            let kind = field::<String>(&d, "kind")?;
            let raw = match kind.as_str() {
                "highlight" | "underline" | "strikeout" | "squiggly" => {
                    let boxes: Boxes = field(&d, "boxes")?;
                    if boxes.is_empty() {
                        return Err(PyValueError::new_err(
                            "An annotation needs at least one box",
                        ));
                    }
                    let markup = match kind.as_str() {
                        "highlight" => MarkupKind::Highlight,
                        "underline" => MarkupKind::Underline,
                        "strikeout" => MarkupKind::StrikeOut,
                        _ => MarkupKind::Squiggly,
                    };
                    RawShape::Markup(markup, boxes)
                }
                "note" => RawShape::Note(field(&d, "x")?, field(&d, "y")?, field(&d, "open")?),
                "link" => {
                    let uri: Option<String> = field(&d, "uri")?;
                    let to_page: Option<usize> = field(&d, "to_page")?;
                    let target = match (uri, to_page) {
                        (Some(uri), None) => LinkTarget::Uri(uri),
                        (None, Some(page)) if page >= 1 => LinkTarget::Page(page - 1),
                        _ => {
                            return Err(PyValueError::new_err(
                                "A link needs a uri or a to_page (from 1), and not both",
                            ));
                        }
                    };
                    RawShape::Link(field(&d, "box")?, target, field(&d, "border")?)
                }
                "box" => RawShape::Square(
                    field(&d, "box")?,
                    color_field(&d, "fill")?,
                    field(&d, "width")?,
                ),
                "oval" => RawShape::Circle(
                    field(&d, "box")?,
                    color_field(&d, "fill")?,
                    field(&d, "width")?,
                ),
                "arrow" => {
                    let (p0, p1): ((f64, f64), (f64, f64)) = field(&d, "points")?;
                    RawShape::Line(p0, p1, field(&d, "width")?, field(&d, "arrow")?)
                }
                "ink" => {
                    let strokes: Vec<Vec<(f64, f64)>> = field(&d, "strokes")?;
                    if strokes.is_empty() || strokes.iter().any(Vec::is_empty) {
                        return Err(PyValueError::new_err(
                            "An ink drawing needs strokes with points",
                        ));
                    }
                    RawShape::Ink(strokes, field(&d, "width")?)
                }
                "textbox" => RawShape::FreeText(
                    field(&d, "box")?,
                    field(&d, "text")?,
                    field(&d, "size")?,
                    color_field(&d, "fill")?,
                    field(&d, "border")?,
                ),
                other => {
                    return Err(PyValueError::new_err(format!(
                        "Unknown annotation {other:?}"
                    )));
                }
            };
            let mut note = NewAnnotation::text_markup(MarkupKind::Highlight, Vec::new());
            let default_color = match &raw {
                RawShape::Markup(MarkupKind::Highlight, _) => [255, 255, 0],
                RawShape::Note(..) => [255, 220, 0],
                RawShape::Link(..) => [0, 0, 255],
                RawShape::FreeText(..) => [0, 0, 0],
                _ => [255, 0, 0],
            };
            note.color = color_field(&d, "color")?.unwrap_or(default_color);
            note.opacity = field(&d, "opacity")?;
            note.contents = field(&d, "note")?;
            note.author = field(&d, "author")?;
            note.subject = field(&d, "subject")?;
            note.date = match d.get_item("date")? {
                Some(value) if !value.is_none() => Some(from_datetime(&value)?),
                _ => None,
            };
            notes.push((page - 1, raw, note));
        }
        run_edit(
            py,
            path,
            output,
            password,
            incremental,
            move |editor, areas| {
                for (page, raw, mut note) in notes {
                    let Some(area) = areas.get(page).copied() else {
                        return Err(PyIndexError::new_err(format!(
                            "There is no page {}: the PDF has {} pages",
                            page + 1,
                            areas.len()
                        )));
                    };
                    note.shape = engine_shape(raw, area);
                    editor
                        .add_annotation(page, &note)
                        .map_err(annotation_error)?;
                }
                Ok(())
            },
        )
    }

    // The annotations a filter of Python's arguments reaches.
    fn annotation_filter(
        subtypes: Option<Vec<String>>,
        name: Option<String>,
        author: Option<String>,
        contains: Option<String>,
    ) -> AnnotationFilter {
        AnnotationFilter {
            subtypes: subtypes.unwrap_or_default(),
            name,
            author,
            contents_contain: contains,
        }
    }

    /// Remove annotations of the PDF and save the result to another file; return
    /// how many were removed.
    ///
    /// The annotations removed are those that match every argument given, on
    /// `pages` (from 1; all by default). With none given, all of them go. Form
    /// fields are never removed.
    #[pyfunction]
    #[pyo3(name = "delete_annotations", signature = (path, output, *, pages = None, subtypes = None, name = None, author = None, contains = None, password = None, incremental = false))]
    #[allow(clippy::too_many_arguments)]
    fn delete_annotations(
        py: Python<'_>,
        path: Source,
        output: PathBuf,
        pages: Option<Vec<i64>>,
        subtypes: Option<Vec<String>>,
        name: Option<String>,
        author: Option<String>,
        contains: Option<String>,
        password: Option<String>,
        incremental: bool,
    ) -> PyResult<usize> {
        let filter = annotation_filter(subtypes, name, author, contains);
        let total = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter = Arc::clone(&total);
        run_edit(
            py,
            path,
            output,
            password,
            incremental,
            move |editor, areas| {
                for index in page_indexes(pages, areas.len())? {
                    let removed = editor
                        .remove_annotations(index, &filter)
                        .map_err(save_error)?;
                    counter.fetch_add(removed, std::sync::atomic::Ordering::Relaxed);
                }
                Ok(())
            },
        )?;
        Ok(total.load(std::sync::atomic::Ordering::Relaxed))
    }

    /// Change annotations of the PDF and save the result to another file; return
    /// how many were changed.
    ///
    /// `changes` is a dictionary with any of `contents`, `author` and `subject`
    /// (text, or `None` to remove it) and `hidden` (true or false). The
    /// annotations changed are those that match every filter argument.
    #[pyfunction]
    #[pyo3(name = "update_annotations", signature = (path, output, changes, *, pages = None, subtypes = None, name = None, author = None, contains = None, password = None, incremental = false))]
    #[allow(clippy::too_many_arguments)]
    fn update_annotations(
        py: Python<'_>,
        path: Source,
        output: PathBuf,
        changes: Bound<'_, PyDict>,
        pages: Option<Vec<i64>>,
        subtypes: Option<Vec<String>>,
        name: Option<String>,
        author: Option<String>,
        contains: Option<String>,
        password: Option<String>,
        incremental: bool,
    ) -> PyResult<usize> {
        let filter = annotation_filter(subtypes, name, author, contains);
        let mut edits = AnnotationChanges::default();
        for (key, value) in &changes {
            let key: String = key.extract()?;
            let text = || -> PyResult<Option<String>> {
                if value.is_none() {
                    Ok(None)
                } else {
                    value.extract().map(Some).map_err(|_| {
                        pyo3::exceptions::PyTypeError::new_err(format!(
                            "{key} must be text or None"
                        ))
                    })
                }
            };
            match key.as_str() {
                "contents" => edits.contents = Some(text()?),
                "author" => edits.author = Some(text()?),
                "subject" => edits.subject = Some(text()?),
                "hidden" => edits.hidden = Some(value.extract()?),
                other => {
                    return Err(PyValueError::new_err(format!(
                        "Unknown change {other:?}: use contents, author, subject or hidden"
                    )));
                }
            }
        }
        let total = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter = Arc::clone(&total);
        run_edit(
            py,
            path,
            output,
            password,
            incremental,
            move |editor, areas| {
                for index in page_indexes(pages, areas.len())? {
                    let changed = editor
                        .update_annotations(index, &filter, &edits)
                        .map_err(save_error)?;
                    counter.fetch_add(changed, std::sync::atomic::Ordering::Relaxed);
                }
                Ok(())
            },
        )?;
        Ok(total.load(std::sync::atomic::Ordering::Relaxed))
    }

    /// Redact areas of pages and save the result (the Python function
    /// `ozaru.redact` calls this). `items` are `(page, (x0, y0, x1, y1), fill)`
    /// with positions from the top left of the visible area. Returns the counts
    /// of what was taken out: glyphs, images removed, images blanked, paths,
    /// forms rewritten, annotations removed and form fields left.
    #[pyfunction]
    #[pyo3(name = "_redact", signature = (path, output, items, images, graphics, annotations, password = None))]
    #[allow(clippy::type_complexity, clippy::too_many_arguments)]
    fn redact_items(
        py: Python<'_>,
        path: Source,
        output: PathBuf,
        items: Vec<(usize, (f64, f64, f64, f64), Option<Color>)>,
        images: &str,
        graphics: &str,
        annotations: bool,
        password: Option<String>,
    ) -> PyResult<[usize; 7]> {
        let options = RedactOptions {
            images: match images {
                "pixels" => ImageMode::Pixels,
                "remove" => ImageMode::Remove,
                "keep" => ImageMode::Keep,
                other => {
                    return Err(PyValueError::new_err(format!(
                        "images must be 'pixels', 'remove' or 'keep', not {other:?}"
                    )));
                }
            },
            graphics: match graphics {
                "covered" => GraphicsMode::Covered,
                "touched" => GraphicsMode::Touched,
                "keep" => GraphicsMode::Keep,
                other => {
                    return Err(PyValueError::new_err(format!(
                        "graphics must be 'covered', 'touched' or 'keep', not {other:?}"
                    )));
                }
            },
            annotations,
        };
        if items.iter().any(|(page, ..)| *page == 0) {
            return Err(PyValueError::new_err("Pages are counted from 1"));
        }
        let total = Arc::new(std::sync::Mutex::new([0_usize; 7]));
        let counts = Arc::clone(&total);
        run_edit(py, path, output, password, false, move |editor, areas| {
            let mut pages: Vec<usize> = items.iter().map(|(page, ..)| page - 1).collect();
            pages.sort_unstable();
            pages.dedup();
            for page in pages {
                let Some(visible) = areas.get(page).copied() else {
                    return Err(PyIndexError::new_err(format!(
                        "There is no page {}: the PDF has {} pages",
                        page + 1,
                        areas.len()
                    )));
                };
                let found: Vec<RedactArea> = items
                    .iter()
                    .filter(|(p, ..)| p - 1 == page)
                    .map(|&(_, (x0, y0, x1, y1), fill)| RedactArea {
                        rect: Rectangle::new(
                            visible.left + x0.min(x1),
                            visible.top - y0.max(y1),
                            visible.left + x0.max(x1),
                            visible.top - y0.min(y1),
                        ),
                        fill,
                    })
                    .collect();
                let report = editor
                    .redact(page, &found, &options)
                    .map_err(|e| match e.kind() {
                        EngineError::RedactionIncomplete => PyValueError::new_err(format!(
                            "Page {} is too complex to redact: not everything under the \
                             area could be checked, so nothing was saved",
                            page + 1
                        )),
                        _ => save_error(e),
                    })?;
                let mut counts = counts.lock().unwrap_or_else(|p| p.into_inner());
                for (slot, value) in counts.iter_mut().zip([
                    report.glyphs,
                    report.images_removed,
                    report.images_blanked,
                    report.paths,
                    report.forms,
                    report.annotations,
                    report.widgets_left,
                ]) {
                    *slot += value;
                }
            }
            Ok(())
        })?;
        let counts = total.lock().unwrap_or_else(|p| p.into_inner());
        Ok(*counts)
    }

    // What `flatten_form` and `flatten_annotations` share: runs `flatten` on
    // each page asked for and counts what it took off.
    #[allow(clippy::too_many_arguments)]
    fn flatten_pages(
        py: Python<'_>,
        path: Source,
        output: PathBuf,
        pages: Option<Vec<i64>>,
        password: Option<String>,
        incremental: bool,
        flatten: impl Fn(
            &mut Editor<'_, '_>,
            usize,
        )
            -> Result<ozaru_engine::writer::FlattenReport, ozaru_engine::base::Error>
        + Send
        + 'static,
    ) -> PyResult<usize> {
        let total = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter = Arc::clone(&total);
        run_edit(
            py,
            path,
            output,
            password,
            incremental,
            move |editor, areas| {
                for index in page_indexes(pages, areas.len())? {
                    let report = flatten(editor, index).map_err(save_error)?;
                    counter.fetch_add(report.removed, std::sync::atomic::Ordering::Relaxed);
                }
                Ok(())
            },
        )?;
        Ok(total.load(std::sync::atomic::Ordering::Relaxed))
    }

    /// Flatten the form of the PDF: the drawing of each field is put on the page,
    /// and the fields are removed. Return how many widgets were flattened.
    ///
    /// `fields` are the names of the fields to flatten (all by default) and
    /// `pages` the pages to do (from 1; all by default).
    #[pyfunction]
    #[pyo3(name = "flatten_form", signature = (path, output, *, fields = None, pages = None, password = None, incremental = false))]
    fn flatten_form(
        py: Python<'_>,
        path: Source,
        output: PathBuf,
        fields: Option<Vec<String>>,
        pages: Option<Vec<i64>>,
        password: Option<String>,
        incremental: bool,
    ) -> PyResult<usize> {
        flatten_pages(
            py,
            path,
            output,
            pages,
            password,
            incremental,
            move |editor, index| editor.flatten_widgets(index, fields.as_deref()),
        )
    }

    /// Flatten annotations of the PDF: the drawing of each is put on the page and
    /// it is removed. Return how many were flattened.
    ///
    /// Form fields and links are left (links unless `subtypes` names `Link`).
    /// `subtypes`, `name`, `author` and `contains` choose which, as for
    /// `delete_annotations`.
    #[pyfunction]
    #[pyo3(name = "flatten_annotations", signature = (path, output, *, pages = None, subtypes = None, name = None, author = None, contains = None, password = None, incremental = false))]
    #[allow(clippy::too_many_arguments)]
    fn flatten_annotations(
        py: Python<'_>,
        path: Source,
        output: PathBuf,
        pages: Option<Vec<i64>>,
        subtypes: Option<Vec<String>>,
        name: Option<String>,
        author: Option<String>,
        contains: Option<String>,
        password: Option<String>,
        incremental: bool,
    ) -> PyResult<usize> {
        let filter = annotation_filter(subtypes, name, author, contains);
        flatten_pages(
            py,
            path,
            output,
            pages,
            password,
            incremental,
            move |editor, index| editor.flatten_annotations(index, &filter),
        )
    }

    // A form field an item of `add_fields` says, with its positions as given.
    struct RawField {
        page: usize,
        field: NewField,
        // From the top left of the page: the box of the field, or the boxes of
        // the buttons of a group.
        boxed: (f64, f64, f64, f64),
        buttons: Vec<((f64, f64, f64, f64), String)>,
    }

    fn field_error(error: ozaru_engine::base::Error, name: &str) -> PyErr {
        match error.kind() {
            EngineError::InvalidField => PyValueError::new_err(format!(
                "The field {name:?} can't be added: its name must be new in the form and have no \
                 dots, and a list needs options and a group of radio buttons needs buttons with \
                 different values"
            )),
            EngineError::InvalidFieldValue => PyValueError::new_err(format!(
                "The value of the field {name:?} isn't one it can hold: a choice must be one of \
                 its options and a text can't be longer than max_length"
            )),
            EngineError::InvalidBox => PyValueError::new_err(format!(
                "The field {name:?} needs a box with different corners"
            )),
            EngineError::UnsupportedCharacter => PyValueError::new_err(format!(
                "The field {name:?} has a character the standard fonts can't draw: they have \
                 the letters of Western Europe only"
            )),
            _ => save_error(error),
        }
    }

    /// Add form fields to pages of the PDF and save the result to another file.
    ///
    /// `items` are `TextField`, `CheckBox`, `RadioGroup`, `Dropdown`, `ListBox`,
    /// `Button` and `SignatureField` objects. Their boxes are measured from the
    /// top left corner of the visible area of the page, as the boxes of words are.
    #[pyfunction]
    #[pyo3(name = "add_fields", signature = (path, output, items, *, password = None, incremental = false))]
    fn add_fields(
        py: Python<'_>,
        path: Source,
        output: PathBuf,
        items: Vec<Bound<'_, PyAny>>,
        password: Option<String>,
        incremental: bool,
    ) -> PyResult<()> {
        let wrong = || {
            pyo3::exceptions::PyTypeError::new_err(
                "Add TextField, CheckBox, RadioGroup, Dropdown, ListBox, Button and \
                 SignatureField objects",
            )
        };
        let mut raw: Vec<RawField> = Vec::new();
        for item in &items {
            if !item.hasattr("_field")? {
                return Err(wrong());
            }
            let d = item
                .call_method0("_field")?
                .cast_into::<PyDict>()
                .map_err(|_| wrong())?;
            let page: usize = field(&d, "page")?;
            if page == 0 {
                return Err(PyValueError::new_err("Pages are counted from 1"));
            }
            let kind_name: String = field(&d, "kind")?;
            let options = |key: &str| -> PyResult<Vec<(String, String)>> { field(&d, key) };
            let mut buttons = Vec::new();
            let kind = match kind_name.as_str() {
                "text" => NewFieldKind::Text {
                    value: field(&d, "value")?,
                    multiline: field(&d, "multiline")?,
                    password: field(&d, "password")?,
                    max_length: field(&d, "max_length")?,
                },
                "checkbox" => NewFieldKind::Checkbox {
                    checked: field(&d, "checked")?,
                },
                "radio" => {
                    buttons = field(&d, "buttons")?;
                    NewFieldKind::Radio {
                        buttons: Vec::new(),
                        selected: field(&d, "selected")?,
                    }
                }
                "combo" => NewFieldKind::Combo {
                    options: options("options")?,
                    value: field(&d, "value")?,
                    editable: field(&d, "editable")?,
                },
                "list" => NewFieldKind::List {
                    options: options("options")?,
                    selected: field(&d, "selected")?,
                    multiple: field(&d, "multiple")?,
                },
                "button" => NewFieldKind::Button {
                    caption: field(&d, "caption")?,
                    uri: field(&d, "uri")?,
                },
                "signature" => NewFieldKind::Signature,
                other => {
                    return Err(PyValueError::new_err(format!("Unknown field {other:?}")));
                }
            };
            let name: String = field(&d, "name")?;
            let mut new = NewField::new(name, [0.0; 4], kind);
            new.font_size = field(&d, "font_size")?;
            new.text_color = color_field(&d, "color")?.unwrap_or([0, 0, 0]);
            new.border_color = color_field(&d, "border")?;
            new.background = color_field(&d, "background")?;
            new.border_width = field(&d, "border_width")?;
            new.align = field(&d, "align")?;
            new.read_only = field(&d, "read_only")?;
            new.required = field(&d, "required")?;
            new.tooltip = field(&d, "tooltip")?;
            let boxed = if kind_name == "radio" {
                (0.0, 0.0, 1.0, 1.0)
            } else {
                field(&d, "box")?
            };
            raw.push(RawField {
                page: page - 1,
                field: new,
                boxed,
                buttons,
            });
        }
        run_edit(
            py,
            path,
            output,
            password,
            incremental,
            move |editor, areas| {
                for RawField {
                    page,
                    mut field,
                    boxed,
                    buttons,
                } in raw
                {
                    let Some(area) = areas.get(page).copied() else {
                        return Err(PyIndexError::new_err(format!(
                            "There is no page {}: the PDF has {} pages",
                            page + 1,
                            areas.len()
                        )));
                    };
                    let rect = |(x0, y0, x1, y1): (f64, f64, f64, f64)| {
                        [
                            area.left + x0.min(x1),
                            area.top - y0.max(y1),
                            area.left + x0.max(x1),
                            area.top - y0.min(y1),
                        ]
                    };
                    field.rect = rect(boxed);
                    if let NewFieldKind::Radio { buttons: group, .. } = &mut field.kind {
                        *group = buttons
                            .into_iter()
                            .map(|(boxed, export)| NewButton {
                                rect: rect(boxed),
                                export,
                            })
                            .collect();
                    }
                    let name = field.name.clone();
                    editor
                        .add_field(page, &field)
                        .map_err(|e| field_error(e, &name))?;
                }
                Ok(())
            },
        )
    }

    /// Sanitize the PDF and save the result (the Python function `ozaru.sanitize`
    /// calls this). Returns the counts of what was taken out: information
    /// entries, metadata streams, private data, scripts, attachments, bookmarks,
    /// comments, form values and structure.
    #[pyfunction]
    #[pyo3(name = "_sanitize", signature = (path, output, metadata, keep_info, scripts, attachments, bookmarks, comments, form_values, structure, password = None))]
    #[allow(clippy::too_many_arguments)]
    fn sanitize_pdf(
        py: Python<'_>,
        path: Source,
        output: PathBuf,
        metadata: bool,
        keep_info: Vec<String>,
        scripts: bool,
        attachments: bool,
        bookmarks: bool,
        comments: bool,
        form_values: bool,
        structure: bool,
        password: Option<String>,
    ) -> PyResult<[usize; 9]> {
        let options = SanitizeOptions {
            metadata,
            keep_info,
            scripts,
            attachments,
            bookmarks,
            comments,
            form_values,
            structure,
        };
        let total = Arc::new(std::sync::Mutex::new([0_usize; 9]));
        let counts = Arc::clone(&total);
        run_edit(py, path, output, password, false, move |editor, _| {
            let report = editor.sanitize(&options).map_err(save_error)?;
            *counts.lock().unwrap_or_else(|p| p.into_inner()) = [
                report.info_entries,
                report.metadata_streams,
                report.private_data,
                report.scripts,
                report.attachments,
                report.bookmarks,
                report.comments,
                report.form_values,
                report.structure,
            ];
            Ok(())
        })?;
        let counts = total.lock().unwrap_or_else(|p| p.into_inner());
        Ok(*counts)
    }

    // A report of a standard as Python gets it: the failures as rule,
    // message, count, page (from 1), object and clause.
    #[allow(clippy::type_complexity)]
    fn conformance_tuple(
        report: ozaru_engine::standards::Report,
    ) -> (
        String,
        Option<String>,
        bool,
        Vec<(String, String, usize, Option<usize>, Option<u32>, String)>,
    ) {
        let failures = report
            .failures
            .into_iter()
            .map(|failure| {
                (
                    failure.rule.to_string(),
                    failure.message,
                    failure.count,
                    failure.page.map(|page| page + 1),
                    failure.object.map(|id| id.number),
                    failure.clause.to_string(),
                )
            })
            .collect();
        (report.standard, report.claimed, report.truncated, failures)
    }

    /// Check the PDF against a level of PDF/A (the Python function
    /// `ozaru.check_pdfa` calls this). Returns the standard checked, the one
    /// the file claims, whether the report was cut, and the failures: rule,
    /// message, count, page (from 1) and object.
    #[pyfunction]
    #[pyo3(name = "_check_pdfa", signature = (path, level = None, password = None))]
    #[allow(clippy::type_complexity)]
    fn check_pdfa_file(
        py: Python<'_>,
        path: Source,
        level: Option<String>,
        password: Option<String>,
    ) -> PyResult<(
        String,
        Option<String>,
        bool,
        Vec<(String, String, usize, Option<usize>, Option<u32>, String)>,
    )> {
        let level = match level {
            None => None,
            Some(text) => Some(ozaru_engine::standards::PdfaLevel::parse(&text).ok_or_else(|| {
                PyValueError::new_err(format!(
                    "{text:?} isn't a level of PDF/A ozaru checks: use 1a, 1b, 2a, 2b, 2u, 3a, 3b or 3u"
                ))
            })?),
        };
        let password = password_candidates(py, password)?;
        work(py, || {
            let data = path.load()?;
            in_new_thread(move || {
                let mut document = unlocked_document(&data, password.as_deref())?;
                let report = ozaru_engine::standards::check_pdfa(&mut document, level);
                Ok(conformance_tuple(report))
            })
            .unwrap_or_else(|_| Err(damaged()))
        })?
    }

    /// Convert the PDF to a level of PDF/A and save it to `output` (the Python
    /// function `ozaru.convert_to_pdfa` calls this). Returns what was changed,
    /// by kind, and the check of the file written, as `_check_pdfa` gives it.
    #[pyfunction]
    #[pyo3(name = "_convert_to_pdfa", signature = (path, output, level, password = None))]
    #[allow(clippy::type_complexity)]
    fn convert_to_pdfa_file(
        py: Python<'_>,
        path: Source,
        output: PathBuf,
        level: String,
        password: Option<String>,
    ) -> PyResult<(
        Vec<(String, usize)>,
        (
            String,
            Option<String>,
            bool,
            Vec<(String, String, usize, Option<usize>, Option<u32>, String)>,
        ),
    )> {
        let level = ozaru_engine::standards::PdfaLevel::parse(&level).ok_or_else(|| {
            PyValueError::new_err(format!(
                "{level:?} isn't a level of PDF/A ozaru converts to: use 1a, 1b, 2a, 2b, 2u, 3a, 3b or 3u"
            ))
        })?;
        let password = password_candidates(py, password)?;
        work(py, || {
            let data = path.load()?;
            let conversion = in_new_thread(move || {
                let mut document = unlocked_document(&data, password.as_deref())?;
                ozaru_engine::standards::convert_to_pdfa(&mut document, level).map_err(save_error)
            })
            .unwrap_or_else(|_| Err(damaged()))?;
            write_file(&output, &conversion.data)?;
            let changes = conversion
                .changes
                .into_iter()
                .map(|(name, count)| (name.to_string(), count))
                .collect();
            Ok((changes, conformance_tuple(conversion.report)))
        })?
    }

    /// Check the PDF against PDF/UA-1 (the Python function `ozaru.check_pdfua`
    /// calls this). Returns what `_check_pdfa` does.
    #[pyfunction]
    #[pyo3(name = "_check_pdfua", signature = (path, password = None))]
    #[allow(clippy::type_complexity)]
    fn check_pdfua_file(
        py: Python<'_>,
        path: Source,
        password: Option<String>,
    ) -> PyResult<(
        String,
        Option<String>,
        bool,
        Vec<(String, String, usize, Option<usize>, Option<u32>, String)>,
    )> {
        let password = password_candidates(py, password)?;
        work(py, || {
            let data = path.load()?;
            in_new_thread(move || {
                let mut document = unlocked_document(&data, password.as_deref())?;
                let report = ozaru_engine::standards::check_pdfua(&mut document);
                Ok(conformance_tuple(report))
            })
            .unwrap_or_else(|_| Err(damaged()))
        })?
    }

    /// Check the integrity of the PDF (the Python function `ozaru.validate`
    /// calls this). Returns its version, pages, objects, whether it is encrypted
    /// and linearized, and the problems found: severity, code, message, page
    /// (from 1), object and offset.
    #[pyfunction]
    #[pyo3(name = "_validate", signature = (path, password = None))]
    #[allow(clippy::type_complexity)]
    fn validate_pdf(
        py: Python<'_>,
        path: Source,
        password: Option<String>,
    ) -> PyResult<(
        String,
        usize,
        usize,
        bool,
        bool,
        Vec<(
            String,
            String,
            String,
            Option<usize>,
            Option<u32>,
            Option<usize>,
        )>,
    )> {
        let password = password_candidates(py, password)?;
        work(py, || {
            let data = path.load()?;
            in_new_thread(move || {
                let mut document = unlocked_document(&data, password.as_deref())?;
                let report = ozaru_engine::validate::validate(&mut document);
                let issues = report
                    .issues
                    .into_iter()
                    .map(|issue| {
                        let severity = match issue.severity {
                            ozaru_engine::validate::Severity::Error => "error",
                            ozaru_engine::validate::Severity::Warning => "warning",
                        };
                        (
                            severity.to_string(),
                            issue.code,
                            issue.message,
                            issue.page.map(|page| page + 1),
                            issue.object,
                            issue.offset,
                        )
                    })
                    .collect();
                Ok((
                    report.version,
                    report.pages,
                    report.objects,
                    report.encrypted,
                    report.linearized,
                    issues,
                ))
            })
            .unwrap_or_else(|_| Err(damaged()))
        })?
    }

    /// Save the PDF smaller (the Python function `ozaru.compress` calls this).
    /// Returns the size before and after, the streams compressed, the streams
    /// compressed again, the objects merged, and the content streams cleaned,
    /// operations removed and resources removed.
    #[pyfunction]
    #[pyo3(name = "_compress", signature = (path, output, object_streams, deflate, merge_duplicates, clean, subset_fonts, linearize, max_dpi, jpeg_quality, password = None))]
    #[allow(clippy::too_many_arguments)]
    fn compress_pdf(
        py: Python<'_>,
        path: Source,
        output: PathBuf,
        object_streams: Option<bool>,
        deflate: bool,
        merge_duplicates: bool,
        clean: bool,
        subset_fonts: bool,
        linearize: bool,
        max_dpi: Option<f64>,
        jpeg_quality: Option<i64>,
        password: Option<String>,
    ) -> PyResult<[usize; 15]> {
        if max_dpi.is_some_and(|dpi| !dpi.is_finite() || dpi <= 0.0) {
            return Err(PyValueError::new_err("max_dpi must be a positive number"));
        }
        if jpeg_quality.is_some_and(|quality| !(1..=100).contains(&quality)) {
            return Err(PyValueError::new_err("jpeg_quality goes from 1 to 100"));
        }
        let images = ImageOptions {
            max_dpi,
            jpeg_quality: jpeg_quality.and_then(|quality| u8::try_from(quality).ok()),
            lossless: deflate,
        };
        let optimize = deflate || max_dpi.is_some() || jpeg_quality.is_some();
        let options = SaveOptions {
            object_streams,
            compress: deflate,
            recompress: deflate,
            merge_duplicates,
            linearize,
        };
        let password = password_candidates(py, password)?;
        let (counts, damaged) = work(py, || {
            let data = path.load()?;
            let (saved, counts, damaged) = in_new_thread(move || {
                let mut document = unlocked_document(&data, password.as_deref())?;
                let damaged = damaged_pages(&document);
                let mut editor = Editor::new(&mut document).map_err(save_error)?;
                let cleaned = if clean {
                    editor.clean_content().map_err(save_error)?
                } else {
                    CleanReport::default()
                };
                let subset = if subset_fonts {
                    editor.subset_fonts().map_err(save_error)?
                } else {
                    FontReport::default()
                };
                let optimized = if optimize {
                    editor.optimize_images(&images).map_err(save_error)?
                } else {
                    ImageReport::default()
                };
                let (saved, report) = editor.save_with_options(&options).map_err(save_error)?;
                let counts = [
                    data.len(),
                    saved.len(),
                    report.compressed,
                    report.recompressed,
                    report.merged,
                    cleaned.streams,
                    cleaned.operations,
                    cleaned.resources,
                    optimized.images,
                    optimized.downsampled,
                    optimized.jpeg,
                    optimized.bytes_before - optimized.bytes_after,
                    subset.fonts,
                    subset.bytes_before - subset.bytes_after,
                    usize::from(report.linearized),
                ];
                Ok((saved, counts, damaged))
            })
            .unwrap_or_else(|_| Err(damaged()))?;
            write_file(&output, &saved)?;
            Ok::<_, PyErr>((counts, damaged))
        })??;
        warn_damaged(py, &damaged)?;
        Ok(counts)
    }

    /// Compare two PDFs (the Python function `ozaru.compare` calls this). Returns
    /// the pages paired, with their changes, and the differences of the
    /// information, bookmarks, attachments and form fields, as plain Python values.
    #[pyfunction]
    #[pyo3(name = "_compare", signature = (path_a, path_b, visual, scale, threshold, password_a = None, password_b = None))]
    #[allow(clippy::too_many_arguments)]
    fn compare_pdfs<'py>(
        py: Python<'py>,
        path_a: Source,
        path_b: Source,
        visual: bool,
        scale: f64,
        threshold: u8,
        password_a: Option<String>,
        password_b: Option<String>,
    ) -> PyResult<Bound<'py, PyDict>> {
        if !(scale.is_finite() && scale > 0.0) {
            return Err(PyValueError::new_err("scale must be a positive number"));
        }
        let (passwords_a, passwords_b) = (
            password_candidates(py, password_a)?,
            password_candidates(py, password_b)?,
        );
        let (label_a, label_b) = (path_a.label(), path_b.label());
        let (data_a, data_b) = work(py, || Ok::<_, PyErr>((path_a.load()?, path_b.load()?)))??;
        type Boxes = Vec<(f64, f64, f64, f64)>;
        type Change = (String, String, Boxes, Boxes);
        type PagePair = (
            Option<usize>,
            Option<usize>,
            &'static str,
            Vec<Change>,
            bool,
            Option<f64>,
            Boxes,
        );
        type Pair = (String, Option<String>, Option<String>);
        let found: (Vec<PagePair>, Vec<Pair>, [Vec<String>; 4], Vec<Pair>) = work(py, || {
            in_new_thread(move || {
                let mut a = unlocked_document(&data_a, passwords_a.as_deref())
                    .map_err(|e| in_file(e, &label_a))?;
                let mut b = unlocked_document(&data_b, passwords_b.as_deref())
                    .map_err(|e| in_file(e, &label_b))?;
                let options = CompareOptions {
                    visual,
                    scale,
                    threshold,
                };
                let result = compare_documents(&mut a, &mut b, &options);
                let area = |document: &Document<'_>, index: Option<usize>| {
                    index
                        .and_then(|i| document.page(i))
                        .map_or(Rectangle::LETTER, Page::crop_box)
                };
                let pages = result
                    .pages
                    .iter()
                    .map(|p| {
                        let (area_a, area_b) = (area(&a, p.a), area(&b, p.b));
                        let changes = p
                            .changes
                            .iter()
                            .map(|c| {
                                (
                                    c.removed.clone(),
                                    c.added.clone(),
                                    c.removed_boxes
                                        .iter()
                                        .map(|r| from_top_left(*r, area_a))
                                        .collect(),
                                    c.added_boxes
                                        .iter()
                                        .map(|r| from_top_left(*r, area_b))
                                        .collect(),
                                )
                            })
                            .collect();
                        let regions = p.visual.as_ref().map_or_else(Vec::new, |v| {
                            v.regions
                                .iter()
                                .map(|r| from_top_left(*r, area_a))
                                .collect()
                        });
                        let status = match p.status {
                            PageStatus::Same => "same",
                            PageStatus::Changed => "changed",
                            PageStatus::Added => "added",
                            PageStatus::Removed => "removed",
                        };
                        (
                            p.a.map(|i| i + 1),
                            p.b.map(|i| i + 1),
                            status,
                            changes,
                            p.size_changed,
                            p.visual.as_ref().map(|v| v.fraction),
                            regions,
                        )
                    })
                    .collect();
                let info = result
                    .info
                    .iter()
                    .map(|i| (i.key.clone(), i.a.clone(), i.b.clone()))
                    .collect();
                let lists = [
                    result.bookmarks_removed.clone(),
                    result.bookmarks_added.clone(),
                    result.attachments_removed.clone(),
                    result.attachments_added.clone(),
                ];
                let fields = result
                    .fields
                    .iter()
                    .map(|f| (f.name.clone(), f.a.clone(), f.b.clone()))
                    .collect();
                Ok((pages, info, lists, fields))
            })
            .unwrap_or_else(|_| {
                Err(PyValueError::new_err(
                    "The comparison failed: a PDF is too damaged",
                ))
            })
        })??;
        let (pages, info, [marks_removed, marks_added, files_removed, files_added], fields) = found;
        let result = PyDict::new(py);
        result.set_item("pages", pages)?;
        result.set_item("info", info)?;
        result.set_item("bookmarks", (marks_removed, marks_added))?;
        result.set_item("attachments", (files_removed, files_added))?;
        result.set_item("fields", fields)?;
        Ok(result)
    }

    /// A PNG picture of how a page of a PDF differs from a page of another: what
    /// both have is faded, what only the first has is red and what only the second
    /// has is green. The pages must be the same size.
    #[pyfunction]
    #[pyo3(name = "diff_page", signature = (path_a, page_a, path_b, page_b, *, scale = 1.0, threshold = 32, password_a = None, password_b = None))]
    #[allow(clippy::too_many_arguments)]
    fn diff_page(
        py: Python<'_>,
        path_a: Source,
        page_a: i64,
        path_b: Source,
        page_b: i64,
        scale: f64,
        threshold: u8,
        password_a: Option<String>,
        password_b: Option<String>,
    ) -> PyResult<Vec<u8>> {
        let (passwords_a, passwords_b) = (
            password_candidates(py, password_a)?,
            password_candidates(py, password_b)?,
        );
        let (label_a, label_b) = (path_a.label(), path_b.label());
        let (data_a, data_b) = work(py, || Ok::<_, PyErr>((path_a.load()?, path_b.load()?)))??;
        work(py, || {
            in_new_thread(move || {
                let draw = |data: &[u8],
                            passwords: Option<&[Vec<u8>]>,
                            label: &str,
                            number: i64|
                 -> PyResult<ozaru_engine::render::Pixmap> {
                    let mut document =
                        unlocked_document(data, passwords).map_err(|e| in_file(e, label))?;
                    let index = page_indexes(Some(vec![number]), document.page_count())?[0];
                    let page = document.page(index).cloned().ok_or_else(|| {
                        PyIndexError::new_err(format!("There is no page {number}"))
                    })?;
                    let limits = document.limits();
                    let options = RenderOptions {
                        scale,
                        ..RenderOptions::default()
                    };
                    draw_page(document.resolver(), &page, &options, limits).map_err(|e| {
                        PyValueError::new_err(format!("Could not draw page {number}: {e}"))
                    })
                };
                let first = draw(&data_a, passwords_a.as_deref(), &label_a, page_a)?;
                let second = draw(&data_b, passwords_b.as_deref(), &label_b, page_b)?;
                let (width, height, rgb) = diff_image(&first, &second, threshold).ok_or_else(|| {
                    PyValueError::new_err(
                        "The pages are not the same size, so they can't be compared as pictures",
                    )
                })?;
                Ok(ozaru_engine::images::write_png(
                    width as u32,
                    height as u32,
                    ozaru_engine::images::PngColor::Rgb,
                    &rgb,
                ))
            })
            .unwrap_or_else(|_| {
                Err(PyValueError::new_err(
                    "The picture failed: a PDF is too damaged",
                ))
            })
        })?
    }

    // A PDF opened once: its bytes and password, and what has been read from it
    // so far, kept for the next page asked for.
    #[pyclass(frozen, module = "ozaru", name = "Document")]
    struct PdfDocument {
        data: Arc<Vec<u8>>,
        password: Option<String>,
        count: usize,
        texts: OnceLock<Vec<String>>,
        words: OnceLock<Vec<Py<PyList>>>,
        blocks: OnceLock<Vec<Py<PyList>>>,
        images: OnceLock<Vec<Py<PyList>>>,
        drawings: OnceLock<Vec<Py<PyList>>>,
        fonts: OnceLock<Vec<Py<PdfFont>>>,
        annotations: OnceLock<Vec<Py<PyList>>>,
        fields: OnceLock<Vec<Py<PyList>>>,
        info: OnceLock<Vec<Py<PageInfo>>>,
        navigation: OnceLock<DocumentNavigation>,
        text_blocks: OnceLock<Vec<PageOfBlocks>>,
        spans: OnceLock<Vec<Py<PyList>>>,
        tables: OnceLock<Vec<Py<PyList>>>,
        markdowns: OnceLock<Vec<String>>,
        lines: OnceLock<Vec<Py<PyList>>>,
        headings: OnceLock<Vec<Py<PyList>>>,
        regions: OnceLock<Vec<Py<PyList>>>,
    }

    // The bookmarks, labels, destinations and attachments of a `Document`.
    struct DocumentNavigation {
        bookmarks: Vec<Py<Bookmark>>,
        labels: Vec<String>,
        destinations: Vec<Py<NamedDestination>>,
        attachments: Vec<Py<Attachment>>,
    }

    // `items` grouped in a list for each of the `count` pages, by the page
    // `page` gives (counted from 1; those without one are left out).
    fn per_page<T>(
        py: Python<'_>,
        items: Vec<T>,
        count: usize,
        page: impl Fn(&T) -> Option<usize>,
    ) -> PyResult<Vec<Py<PyList>>>
    where
        T: pyo3::PyClass + Into<pyo3::pyclass_init::PyClassInitializer<T>>,
    {
        let mut groups: Vec<Vec<Py<T>>> = (0..count).map(|_| Vec::new()).collect();
        for item in items {
            let index = page(&item).and_then(|page| page.checked_sub(1));
            if let Some(index) = index.filter(|&index| index < count) {
                groups[index].push(Py::new(py, item)?);
            }
        }
        groups
            .into_iter()
            .map(|group| Ok(PyList::new(py, group)?.unbind()))
            .collect()
    }

    // The value kept in `cell`, made by `build` the first time.
    fn kept<T>(cell: &OnceLock<T>, build: impl FnOnce() -> PyResult<T>) -> PyResult<&T> {
        if let Some(value) = cell.get() {
            return Ok(value);
        }
        let _ = cell.set(build()?);
        Ok(cell.get().expect("it was just set"))
    }

    // A new list with the items of the list of every page, in order.
    fn joined<'py>(py: Python<'py>, lists: &[Py<PyList>]) -> PyResult<Bound<'py, PyList>> {
        let items: Vec<Bound<'py, PyAny>> =
            lists.iter().flat_map(|list| list.bind(py).iter()).collect();
        PyList::new(py, items)
    }

    impl PdfDocument {
        fn source(&self) -> Source {
            Source::Data(Arc::clone(&self.data))
        }

        fn page_lists<'a>(
            &'a self,
            py: Python<'_>,
            cell: &'a OnceLock<Vec<Py<PyList>>>,
            build: impl FnOnce(Python<'_>) -> PyResult<Vec<Py<PyList>>>,
        ) -> PyResult<&'a Vec<Py<PyList>>> {
            kept(cell, || build(py))
        }

        fn word_lists(&self, py: Python<'_>) -> PyResult<&Vec<Py<PyList>>> {
            self.page_lists(py, &self.words, |py| {
                let words = extract_words(py, self.source(), self.password.clone())?;
                per_page(py, words, self.count, |word| Some(word.page))
            })
        }

        fn block_lists(&self, py: Python<'_>) -> PyResult<&Vec<Py<PyList>>> {
            self.page_lists(py, &self.blocks, |py| {
                let blocks = extract_blocks(py, self.source(), self.password.clone())?;
                per_page(py, blocks, self.count, |block| Some(block.page))
            })
        }

        fn image_lists(&self, py: Python<'_>) -> PyResult<&Vec<Py<PyList>>> {
            self.page_lists(py, &self.images, |py| {
                let images = extract_images(py, self.source(), true, self.password.clone())?;
                per_page(py, images, self.count, |image| Some(image.page))
            })
        }

        fn font_list(&self, py: Python<'_>) -> PyResult<&Vec<Py<PdfFont>>> {
            kept(&self.fonts, || {
                extract_fonts(py, self.source(), self.password.clone())?
                    .into_iter()
                    .map(|font| Py::new(py, font))
                    .collect()
            })
        }

        fn drawing_lists(&self, py: Python<'_>) -> PyResult<&Vec<Py<PyList>>> {
            self.page_lists(py, &self.drawings, |py| {
                let drawings = extract_drawings(py, self.source(), self.password.clone())?;
                per_page(py, drawings, self.count, |drawing| Some(drawing.page))
            })
        }

        fn annotation_lists(&self, py: Python<'_>) -> PyResult<&Vec<Py<PyList>>> {
            self.page_lists(py, &self.annotations, |py| {
                let found = annotations(py, self.source(), self.password.clone())?;
                per_page(py, found, self.count, |found| Some(found.page))
            })
        }

        fn field_lists(&self, py: Python<'_>) -> PyResult<&Vec<Py<PyList>>> {
            self.page_lists(py, &self.fields, |py| {
                let found = form_fields(py, self.source(), self.password.clone())?;
                per_page(py, found, self.count, |field| field.page)
            })
        }

        fn page_texts(&self, py: Python<'_>) -> PyResult<&Vec<String>> {
            kept(&self.texts, || {
                let password = password_candidates(py, self.password.clone())?;
                let (pages, failures) = work(py, || {
                    let data = Arc::clone(&self.data);
                    in_new_thread(move || extract_page_texts(&data, password.as_deref()))
                        .unwrap_or_else(|_| Err(damaged()))
                })??;
                for failure in &failures {
                    warn(py, failure, "text")?;
                }
                Ok(pages)
            })
        }

        // The blocks of text of every page, read once.
        fn block_pages(&self, py: Python<'_>) -> PyResult<&Vec<PageOfBlocks>> {
            kept(&self.text_blocks, || {
                let password = password_candidates(py, self.password.clone())?;
                let (pages, failures) = work(py, || {
                    let data = Arc::clone(&self.data);
                    in_new_thread(move || extract_colored_blocks(&data, password.as_deref()))
                        .unwrap_or_else(|_| Err(damaged()))
                })??;
                for failure in &failures {
                    warn(py, failure, "text")?;
                }
                Ok(pages)
            })
        }

        fn span_lists(&self, py: Python<'_>) -> PyResult<&Vec<Py<PyList>>> {
            self.page_lists(py, &self.spans, |py| {
                let spans = spans_of(self.block_pages(py)?);
                per_page(py, spans, self.count, |span| Some(span.page))
            })
        }

        fn line_lists(&self, py: Python<'_>) -> PyResult<&Vec<Py<PyList>>> {
            self.page_lists(py, &self.lines, |py| {
                let lines = extract_lines(py, self.source(), self.password.clone())?;
                per_page(py, lines, self.count, |line| Some(line.page))
            })
        }

        fn heading_lists(&self, py: Python<'_>) -> PyResult<&Vec<Py<PyList>>> {
            self.page_lists(py, &self.headings, |py| {
                let headings = extract_headings(py, self.source(), self.password.clone())?;
                per_page(py, headings, self.count, |heading| Some(heading.page))
            })
        }

        fn region_lists(&self, py: Python<'_>) -> PyResult<&Vec<Py<PyList>>> {
            self.page_lists(py, &self.regions, |py| {
                let regions = extract_regions(py, self.source(), self.password.clone())?;
                per_page(py, regions, self.count, |region| Some(region.page))
            })
        }

        fn table_lists(&self, py: Python<'_>) -> PyResult<&Vec<Py<PyList>>> {
            self.page_lists(py, &self.tables, |py| {
                let tables = extract_tables(py, self.source(), "both", self.password.clone())?;
                per_page(py, tables, self.count, |table| Some(table.page))
            })
        }

        fn markdown_pages(&self, py: Python<'_>) -> PyResult<&Vec<String>> {
            kept(&self.markdowns, || {
                let password = password_candidates(py, self.password.clone())?;
                let (pages, failures) = work(py, || {
                    let data = Arc::clone(&self.data);
                    in_new_thread(move || {
                        page_markdowns(&data, password.as_deref(), TableStrategy::Both)
                    })
                    .unwrap_or_else(|_| Err(damaged()))
                })??;
                for failure in &failures {
                    warn(py, failure, "text")?;
                }
                Ok(pages)
            })
        }

        fn moving(&self, py: Python<'_>) -> PyResult<&DocumentNavigation> {
            kept(&self.navigation, || {
                let found = navigation(py, self.source(), self.password.clone())?;
                Ok(DocumentNavigation {
                    bookmarks: to_bookmarks(found.bookmarks)
                        .into_iter()
                        .map(|item| Py::new(py, item))
                        .collect::<PyResult<_>>()?,
                    labels: to_labels(found.labels, self.count),
                    destinations: to_destinations(found.destinations)
                        .into_iter()
                        .map(|item| Py::new(py, item))
                        .collect::<PyResult<_>>()?,
                    attachments: to_attachments(py, found.attachments)?
                        .into_iter()
                        .map(|item| Py::new(py, item))
                        .collect::<PyResult<_>>()?,
                })
            })
        }

        fn page_infos(&self, py: Python<'_>) -> PyResult<&Vec<Py<PageInfo>>> {
            kept(&self.info, || {
                page_info(py, self.source(), self.password.clone())?
                    .into_iter()
                    .map(|info| Py::new(py, info))
                    .collect()
            })
        }
    }

    #[pymethods]
    impl PdfDocument {
        #[new]
        #[pyo3(signature = (path, *, password = None))]
        fn new(py: Python<'_>, path: Source, password: Option<String>) -> PyResult<Self> {
            let data = work(py, || path.load())??;
            let count = page_count(py, Source::Data(Arc::clone(&data)), password.clone())?;
            Ok(PdfDocument {
                data,
                password,
                count,
                texts: OnceLock::new(),
                words: OnceLock::new(),
                blocks: OnceLock::new(),
                images: OnceLock::new(),
                drawings: OnceLock::new(),
                fonts: OnceLock::new(),
                annotations: OnceLock::new(),
                fields: OnceLock::new(),
                info: OnceLock::new(),
                navigation: OnceLock::new(),
                text_blocks: OnceLock::new(),
                spans: OnceLock::new(),
                tables: OnceLock::new(),
                markdowns: OnceLock::new(),
                lines: OnceLock::new(),
                headings: OnceLock::new(),
                regions: OnceLock::new(),
            })
        }

        /// The number of pages.
        #[getter]
        fn page_count(&self) -> usize {
            self.count
        }

        fn __len__(&self) -> usize {
            self.count
        }

        fn __repr__(&self) -> String {
            let s = if self.count == 1 { "" } else { "s" };
            format!("Document({} page{s})", self.count)
        }

        fn __enter__(slf: Py<Self>) -> Py<Self> {
            slf
        }

        #[pyo3(signature = (*_exception))]
        fn __exit__(&self, _exception: &Bound<'_, PyTuple>) -> bool {
            false
        }

        fn __getitem__(slf: &Bound<'_, Self>, index: &Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
            let py = slf.py();
            let count = slf.get().count;
            if let Ok(slice) = index.cast::<pyo3::types::PySlice>() {
                let indices = slice.indices(count.try_into().unwrap_or(isize::MAX))?;
                let mut pages = Vec::new();
                let mut at = indices.start;
                while (indices.step > 0 && at < indices.stop)
                    || (indices.step < 0 && at > indices.stop)
                {
                    pages.push(Py::new(
                        py,
                        PdfPage {
                            document: slf.clone().unbind(),
                            index: at as usize,
                        },
                    )?);
                    at += indices.step;
                }
                return Ok(PyList::new(py, pages)?.into_any().unbind());
            }
            let number: i64 = index.extract().map_err(|_| {
                pyo3::exceptions::PyTypeError::new_err("Pages are indexed by integers or slices")
            })?;
            let wrapped = if number < 0 {
                number + i64::try_from(count).unwrap_or(i64::MAX)
            } else {
                number
            };
            let Some(index) = usize::try_from(wrapped).ok().filter(|&i| i < count) else {
                return Err(PyIndexError::new_err(format!(
                    "There is no page {number}: the PDF has {count}"
                )));
            };
            Ok(Py::new(
                py,
                PdfPage {
                    document: slf.clone().unbind(),
                    index,
                },
            )?
            .into_any())
        }

        fn __iter__<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyAny>> {
            let py = slf.py();
            let pages = (0..slf.get().count)
                .map(|index| {
                    Py::new(
                        py,
                        PdfPage {
                            document: slf.clone().unbind(),
                            index,
                        },
                    )
                })
                .collect::<PyResult<Vec<_>>>()?;
            PyList::new(py, pages)?.try_iter().map(Bound::into_any)
        }

        /// All the text, with a form feed between pages.
        #[getter]
        fn text(&self, py: Python<'_>) -> PyResult<String> {
            Ok(self.page_texts(py)?.join("\x0c"))
        }

        /// Every word, page by page.
        #[getter]
        fn words<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
            joined(py, self.word_lists(py)?)
        }

        /// Every block of text, page by page.
        #[getter]
        fn blocks<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
            joined(py, self.block_lists(py)?)
        }

        /// Every image, page by page.
        #[getter]
        fn images<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
            joined(py, self.image_lists(py)?)
        }

        /// Every font, with the pages it is used on.
        #[getter]
        fn fonts<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
            PyList::new(py, self.font_list(py)?.iter().map(|font| font.bind(py)))
        }

        /// Every vector drawing, page by page.
        #[getter]
        fn drawings<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
            joined(py, self.drawing_lists(py)?)
        }

        /// Every annotation, page by page.
        #[getter]
        fn annotations<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
            joined(py, self.annotation_lists(py)?)
        }

        /// Every span of text, page by page: each piece of a line with one
        /// font, size and color.
        #[getter]
        fn spans<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
            joined(py, self.span_lists(py)?)
        }

        /// Every line of text, page by page, with its size and font.
        #[getter]
        fn lines<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
            joined(py, self.line_lists(py)?)
        }

        /// The headings, with their levels.
        #[getter]
        fn headings<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
            joined(py, self.heading_lists(py)?)
        }

        /// The regions: headings, paragraphs, lists, tables and images.
        #[getter]
        fn regions<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
            joined(py, self.region_lists(py)?)
        }

        /// The tables, found from their lines and from their text.
        #[getter]
        fn tables<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
            joined(py, self.table_lists(py)?)
        }

        /// The PDF as Markdown.
        #[getter]
        fn markdown(&self, py: Python<'_>) -> PyResult<String> {
            Ok(join_markdown(self.markdown_pages(py)?, false))
        }

        /// The PDF as Markdown, as `to_markdown` gives it, with a comment before
        /// each page if `page_markers`, and the tables found as `strategy` says.
        #[pyo3(signature = (*, page_markers = false, strategy = "both"))]
        fn to_markdown(
            &self,
            py: Python<'_>,
            page_markers: bool,
            strategy: &str,
        ) -> PyResult<String> {
            if strategy == "both" || strategy == "auto" {
                return Ok(join_markdown(self.markdown_pages(py)?, page_markers));
            }
            to_markdown(
                py,
                self.source(),
                page_markers,
                strategy,
                self.password.clone(),
            )
        }

        #[pyo3(signature=(*,pages=None))]
        fn audit_redactions(
            &self,
            py: Python<'_>,
            pages: Option<Vec<i64>>,
        ) -> PyResult<RedactionAudit> {
            audit_redactions(py, self.source(), pages, self.password.clone())
        }

        #[pyo3(signature = (*, patterns=None, pages=None, hidden=true))]
        fn find_sensitive(
            &self,
            py: Python<'_>,
            patterns: Option<Vec<String>>,
            pages: Option<Vec<i64>>,
            hidden: bool,
        ) -> PyResult<Vec<SensitiveMatch>> {
            find_sensitive(
                py,
                self.source(),
                patterns,
                pages,
                self.password.clone(),
                hidden,
            )
        }

        /// Find `text` and return where it is, page by page; with `hidden`,
        /// also in the layers the PDF hides.
        #[pyo3(signature = (text, *, case_sensitive = false, pages = None, hidden = false))]
        fn search(
            &self,
            py: Python<'_>,
            text: &str,
            case_sensitive: bool,
            pages: Option<Vec<i64>>,
            hidden: bool,
        ) -> PyResult<Vec<Match>> {
            if hidden {
                return search(
                    py,
                    self.source(),
                    text.to_string(),
                    case_sensitive,
                    pages,
                    self.password.clone(),
                    true,
                );
            }
            let blocks = self.block_pages(py)?;
            let only = pages
                .map(|pages| page_indexes(Some(pages), blocks.len()))
                .transpose()?;
            Ok(matches_of(
                blocks,
                text,
                case_sensitive,
                only.as_deref(),
                false,
            ))
        }

        /// The tables found as `strategy` says: `"lines"`, `"text"` or `"both"`.
        #[pyo3(signature = (*, strategy = "both"))]
        fn find_tables(&self, py: Python<'_>, strategy: &str) -> PyResult<Vec<Table>> {
            extract_tables(py, self.source(), strategy, self.password.clone())
        }

        /// The digital signatures, unverified.
        #[getter]
        fn signatures(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
            Ok(signatures(py, self.source(), self.password.clone())?
                .into_pyobject(py)?
                .into_any()
                .unbind())
        }

        /// Check the digital signatures: see `ozaru.verify_signatures`.
        #[pyo3(signature = (*, trusted = None, revocation = false, online = false))]
        fn verify_signatures(
            &self,
            py: Python<'_>,
            trusted: Option<&Bound<'_, PyAny>>,
            revocation: bool,
            online: bool,
        ) -> PyResult<Py<PyAny>> {
            Ok(verify_signatures(
                py,
                self.source(),
                trusted,
                self.password.clone(),
                revocation,
                online,
            )?
            .into_pyobject(py)?
            .into_any()
            .unbind())
        }

        /// The fields of the form.
        #[getter]
        fn form_fields(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
            Ok(form_fields(py, self.source(), self.password.clone())?
                .into_pyobject(py)?
                .into_any()
                .unbind())
        }

        /// The size and rotation of every page.
        #[getter]
        fn page_info<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
            PyList::new(
                py,
                self.page_infos(py)?.iter().map(|info| info.clone_ref(py)),
            )
        }

        /// The bookmarks, in the order a viewer shows them.
        #[getter]
        fn bookmarks<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
            PyList::new(
                py,
                self.moving(py)?.bookmarks.iter().map(|b| b.clone_ref(py)),
            )
        }

        /// The label of every page: `i`, `ii`, `1`...
        #[getter]
        fn page_labels(&self, py: Python<'_>) -> PyResult<Vec<String>> {
            Ok(self.moving(py)?.labels.clone())
        }

        /// The named destinations.
        #[getter]
        fn named_destinations<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
            PyList::new(
                py,
                self.moving(py)?
                    .destinations
                    .iter()
                    .map(|d| d.clone_ref(py)),
            )
        }

        /// The files attached to the PDF.
        #[getter]
        fn attachments<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
            PyList::new(
                py,
                self.moving(py)?.attachments.iter().map(|a| a.clone_ref(py)),
            )
        }

        /// The document information.
        #[getter]
        fn metadata(&self, py: Python<'_>) -> PyResult<Metadata> {
            metadata(py, self.source(), self.password.clone())
        }

        /// What the PDF allows, or `None` if it isn't protected.
        #[getter]
        fn permissions(&self, py: Python<'_>) -> PyResult<Option<Vec<&'static str>>> {
            permissions(py, self.source(), self.password.clone())
        }

        /// Draw page `page`, counted from 1, as a picture, as `render_page` does.
        #[pyo3(signature = (page, *, scale = 1.0, dpi = None, format = "png", quality = 85, gray = false, alpha = false, clip = None, annotations = true))]
        #[allow(clippy::too_many_arguments)]
        fn render<'py>(
            &self,
            py: Python<'py>,
            page: i64,
            scale: f64,
            dpi: Option<f64>,
            format: &str,
            quality: i64,
            gray: bool,
            alpha: bool,
            clip: Option<(f64, f64, f64, f64)>,
            annotations: bool,
        ) -> PyResult<Bound<'py, PyBytes>> {
            render_page(
                py,
                self.source(),
                page,
                scale,
                dpi,
                format,
                quality,
                gray,
                alpha,
                clip,
                annotations,
                self.password.clone(),
            )
        }

        /// Draw pages as picture files in `folder`, as `render_pages` does.
        #[pyo3(signature = (folder, *, pages = None, scale = 1.0, dpi = None, format = "png", quality = 85, gray = false, alpha = false, annotations = true, prefix = "page"))]
        #[allow(clippy::too_many_arguments)]
        fn render_pages(
            &self,
            py: Python<'_>,
            folder: PathBuf,
            pages: Option<Vec<i64>>,
            scale: f64,
            dpi: Option<f64>,
            format: &str,
            quality: i64,
            gray: bool,
            alpha: bool,
            annotations: bool,
            prefix: &str,
        ) -> PyResult<Vec<PathBuf>> {
            render_pages(
                py,
                self.source(),
                folder,
                pages,
                scale,
                dpi,
                format,
                quality,
                gray,
                alpha,
                annotations,
                prefix,
                self.password.clone(),
            )
        }

        /// Write the PDF to `output` as it is.
        fn save(&self, py: Python<'_>, output: PathBuf) -> PyResult<()> {
            work(py, || write_file(&output, &self.data))?
        }

        /// Turn pages clockwise and save the result to `output`.
        #[pyo3(signature = (output, degrees, *, pages = None, incremental = false))]
        fn rotate(
            &self,
            py: Python<'_>,
            output: PathBuf,
            degrees: i64,
            pages: Option<Vec<i64>>,
            incremental: bool,
        ) -> PyResult<()> {
            rotate(
                py,
                self.source(),
                output,
                degrees,
                pages,
                self.password.clone(),
                incremental,
            )
        }

        /// The layers (optional content): see `ozaru.layers`.
        #[getter]
        fn layers(&self, py: Python<'_>) -> PyResult<Vec<Layer>> {
            layers(py, self.source(), self.password.clone())
        }

        /// The tags (structure tree): see `ozaru.tags`.
        #[getter]
        fn tags(&self, py: Python<'_>) -> PyResult<Vec<Py<Tag>>> {
            tags(py, self.source(), self.password.clone())
        }

        /// Change the tags and save the result to `output`: see
        /// `ozaru.set_tags`.
        #[pyo3(signature = (output, changes = None, *, language = None, incremental = false))]
        fn set_tags(
            &self,
            py: Python<'_>,
            output: PathBuf,
            changes: Option<&Bound<'_, PyAny>>,
            language: Option<String>,
            incremental: bool,
        ) -> PyResult<()> {
            set_tags(
                py,
                self.source(),
                output,
                changes,
                language,
                self.password.clone(),
                incremental,
            )
        }

        /// Show and hide layers and save the result to `output`: see
        /// `ozaru.set_layers`.
        #[pyo3(signature = (output, *, show = None, hide = None, incremental = false))]
        fn set_layers(
            &self,
            py: Python<'_>,
            output: PathBuf,
            show: Option<&Bound<'_, PyAny>>,
            hide: Option<&Bound<'_, PyAny>>,
            incremental: bool,
        ) -> PyResult<()> {
            set_layers(
                py,
                self.source(),
                output,
                show,
                hide,
                self.password.clone(),
                incremental,
            )
        }

        /// Save some pages, in the order given, to `output`.
        fn extract_pages(&self, py: Python<'_>, output: PathBuf, pages: Vec<i64>) -> PyResult<()> {
            extract_pages(py, self.source(), output, pages, self.password.clone())
        }

        /// Save the PDF as several files in `folder`.
        #[pyo3(signature = (folder, *, pages_per_file = 1))]
        fn split(
            &self,
            py: Python<'_>,
            folder: PathBuf,
            pages_per_file: i64,
        ) -> PyResult<Vec<PathBuf>> {
            split(
                py,
                self.source(),
                folder,
                pages_per_file,
                self.password.clone(),
            )
        }

        /// Fill fields of the form and save the result to `output`.
        #[pyo3(signature = (output, values, *, incremental = false))]
        fn fill_form(
            &self,
            py: Python<'_>,
            output: PathBuf,
            values: &Bound<'_, PyDict>,
            incremental: bool,
        ) -> PyResult<()> {
            fill_form(
                py,
                self.source(),
                output,
                values,
                self.password.clone(),
                incremental,
            )
        }

        /// Sign the PDF and save the result to `output`: see `ozaru.sign`.
        #[pyo3(signature = (output, *, key = None, key_password = None, certificate = None, chain = None, signer = None, field = None, page = 1, rect = None, reason = None, location = None, contact = None, name = None, text = None, certify = None, pades = false, hash = "sha256", timestamp = None, ltv = false))]
        #[allow(clippy::too_many_arguments)]
        fn sign(
            &self,
            py: Python<'_>,
            output: PathBuf,
            key: Option<&Bound<'_, PyAny>>,
            key_password: Option<String>,
            certificate: Option<&Bound<'_, PyAny>>,
            chain: Option<&Bound<'_, PyAny>>,
            signer: Option<Py<PyAny>>,
            field: Option<String>,
            page: usize,
            rect: Option<(f64, f64, f64, f64)>,
            reason: Option<String>,
            location: Option<String>,
            contact: Option<String>,
            name: Option<String>,
            text: Option<String>,
            certify: Option<&str>,
            pades: bool,
            hash: &str,
            timestamp: Option<&Bound<'_, PyAny>>,
            ltv: bool,
        ) -> PyResult<()> {
            sign(
                py,
                self.source(),
                output,
                key,
                key_password,
                certificate,
                chain,
                signer,
                field,
                page,
                rect,
                reason,
                location,
                contact,
                name,
                text,
                certify,
                pades,
                hash,
                timestamp,
                ltv,
            )
        }

        /// Add a document time stamp and save the result to `output`: see
        /// `ozaru.timestamp`.
        #[pyo3(signature = (output, authority, *, field = None, hash = "sha256"))]
        fn timestamp(
            &self,
            py: Python<'_>,
            output: PathBuf,
            authority: &Bound<'_, PyAny>,
            field: Option<String>,
            hash: &str,
        ) -> PyResult<()> {
            timestamp(py, self.source(), output, authority, field, hash)
        }

        /// Keep validation data in the PDF and save the result to `output`:
        /// see `ozaru.add_validation_data`.
        #[pyo3(signature = (output, *, certificates = None, ocsps = None, crls = None, online = true))]
        fn add_validation_data(
            &self,
            py: Python<'_>,
            output: PathBuf,
            certificates: Option<&Bound<'_, PyAny>>,
            ocsps: Option<&Bound<'_, PyAny>>,
            crls: Option<&Bound<'_, PyAny>>,
            online: bool,
        ) -> PyResult<()> {
            add_validation_data(py, self.source(), output, certificates, ocsps, crls, online)
        }

        /// Save the PDF to `output` protected with passwords.
        #[pyo3(signature = (output, *, user_password = "", owner_password = None, permissions = None, encrypt_metadata = true, algorithm = "aes-256"))]
        #[allow(clippy::too_many_arguments)]
        fn encrypt(
            &self,
            py: Python<'_>,
            output: PathBuf,
            user_password: &str,
            owner_password: Option<&str>,
            permissions: Option<Vec<String>>,
            encrypt_metadata: bool,
            algorithm: &str,
        ) -> PyResult<()> {
            encrypt(
                py,
                self.source(),
                output,
                user_password,
                owner_password,
                permissions,
                encrypt_metadata,
                self.password.clone(),
                algorithm,
            )
        }

        /// Change the document information and save the result to `output`.
        #[pyo3(signature = (output, values, *, incremental = false))]
        fn set_metadata(
            &self,
            py: Python<'_>,
            output: PathBuf,
            values: &Bound<'_, PyDict>,
            incremental: bool,
        ) -> PyResult<()> {
            set_metadata(
                py,
                self.source(),
                output,
                values,
                self.password.clone(),
                incremental,
            )
        }

        /// Replace the bookmarks and save the result to `output`.
        #[pyo3(signature = (output, bookmarks, *, incremental = false))]
        fn set_bookmarks(
            &self,
            py: Python<'_>,
            output: PathBuf,
            bookmarks: Vec<Bound<'_, PyAny>>,
            incremental: bool,
        ) -> PyResult<()> {
            set_bookmarks(
                py,
                self.source(),
                output,
                bookmarks,
                self.password.clone(),
                incremental,
            )
        }

        /// Replace the page labels and save the result to `output`.
        #[pyo3(signature = (output, labels, *, incremental = false))]
        fn set_page_labels(
            &self,
            py: Python<'_>,
            output: PathBuf,
            labels: Vec<Bound<'_, PyAny>>,
            incremental: bool,
        ) -> PyResult<()> {
            set_page_labels(
                py,
                self.source(),
                output,
                labels,
                self.password.clone(),
                incremental,
            )
        }

        /// Attach a file and save the result to `output`.
        #[pyo3(signature = (output, name, data, *, filename = None, description = None, mime_type = None, incremental = false))]
        #[allow(clippy::too_many_arguments)]
        fn add_attachment(
            &self,
            py: Python<'_>,
            output: PathBuf,
            name: String,
            data: Source,
            filename: Option<String>,
            description: Option<String>,
            mime_type: Option<String>,
            incremental: bool,
        ) -> PyResult<()> {
            add_attachment(
                py,
                self.source(),
                output,
                name,
                data,
                filename,
                description,
                mime_type,
                self.password.clone(),
                incremental,
            )
        }

        /// Remove an attachment and save the result to `output`.
        #[pyo3(signature = (output, name, *, incremental = false))]
        fn remove_attachment(
            &self,
            py: Python<'_>,
            output: PathBuf,
            name: String,
            incremental: bool,
        ) -> PyResult<()> {
            remove_attachment(
                py,
                self.source(),
                output,
                name,
                self.password.clone(),
                incremental,
            )
        }

        /// Crop pages to `box` and save the result to `output`.
        #[pyo3(signature = (output, r#box, *, pages = None, incremental = false))]
        fn crop(
            &self,
            py: Python<'_>,
            output: PathBuf,
            r#box: (f64, f64, f64, f64),
            pages: Option<Vec<i64>>,
            incremental: bool,
        ) -> PyResult<()> {
            crop_pages(
                py,
                self.source(),
                output,
                r#box,
                pages,
                self.password.clone(),
                incremental,
            )
        }

        /// Draw on pages and save the result to `output`.
        #[pyo3(signature = (output, items, *, incremental = false))]
        fn draw(
            &self,
            py: Python<'_>,
            output: PathBuf,
            items: Vec<Bound<'_, PyAny>>,
            incremental: bool,
        ) -> PyResult<()> {
            draw_items(
                py,
                self.source(),
                output,
                items,
                self.password.clone(),
                incremental,
            )
        }

        /// Add annotations to pages and save the result to `output`.
        #[pyo3(signature = (output, items, *, incremental = false))]
        fn annotate(
            &self,
            py: Python<'_>,
            output: PathBuf,
            items: Vec<Bound<'_, PyAny>>,
            incremental: bool,
        ) -> PyResult<()> {
            annotate_items(
                py,
                self.source(),
                output,
                items,
                self.password.clone(),
                incremental,
            )
        }

        /// Put pages of another PDF into this one, before page `at`, and save.
        #[pyo3(signature = (output, source, *, at = None, pages = None, source_password = None))]
        fn insert_pages(
            &self,
            py: Python<'_>,
            output: PathBuf,
            source: Source,
            at: Option<i64>,
            pages: Option<Vec<i64>>,
            source_password: Option<String>,
        ) -> PyResult<()> {
            insert_pages(
                py,
                self.source(),
                output,
                source,
                at,
                pages,
                self.password.clone(),
                source_password,
            )
        }

        /// Replace pages with pages of another PDF and save the result.
        #[pyo3(signature = (output, source, *, at, count = None, pages = None, source_password = None))]
        #[allow(clippy::too_many_arguments)]
        fn replace_pages(
            &self,
            py: Python<'_>,
            output: PathBuf,
            source: Source,
            at: i64,
            count: Option<usize>,
            pages: Option<Vec<i64>>,
            source_password: Option<String>,
        ) -> PyResult<()> {
            replace_pages(
                py,
                self.source(),
                output,
                source,
                at,
                count,
                pages,
                self.password.clone(),
                source_password,
            )
        }

        /// Move pages to before page `to` and save the result.
        #[pyo3(signature = (output, pages, *, to = None))]
        fn move_pages(
            &self,
            py: Python<'_>,
            output: PathBuf,
            pages: Vec<i64>,
            to: Option<i64>,
        ) -> PyResult<()> {
            move_pages(py, self.source(), output, pages, to, self.password.clone())
        }

        /// Add form fields and save the result to `output`.
        #[pyo3(signature = (output, items, *, incremental = false))]
        fn add_fields(
            &self,
            py: Python<'_>,
            output: PathBuf,
            items: Vec<Bound<'_, PyAny>>,
            incremental: bool,
        ) -> PyResult<()> {
            add_fields(
                py,
                self.source(),
                output,
                items,
                self.password.clone(),
                incremental,
            )
        }

        /// Flatten the form and save the result to `output`; return how many widgets.
        #[pyo3(signature = (output, *, fields = None, pages = None, incremental = false))]
        fn flatten_form(
            &self,
            py: Python<'_>,
            output: PathBuf,
            fields: Option<Vec<String>>,
            pages: Option<Vec<i64>>,
            incremental: bool,
        ) -> PyResult<usize> {
            flatten_form(
                py,
                self.source(),
                output,
                fields,
                pages,
                self.password.clone(),
                incremental,
            )
        }

        /// Flatten annotations and save the result to `output`; return how many.
        #[pyo3(signature = (output, *, pages = None, subtypes = None, name = None, author = None, contains = None, incremental = false))]
        #[allow(clippy::too_many_arguments)]
        fn flatten_annotations(
            &self,
            py: Python<'_>,
            output: PathBuf,
            pages: Option<Vec<i64>>,
            subtypes: Option<Vec<String>>,
            name: Option<String>,
            author: Option<String>,
            contains: Option<String>,
            incremental: bool,
        ) -> PyResult<usize> {
            flatten_annotations(
                py,
                self.source(),
                output,
                pages,
                subtypes,
                name,
                author,
                contains,
                self.password.clone(),
                incremental,
            )
        }

        /// Remove annotations and save the result to `output`; return how many.
        #[pyo3(signature = (output, *, pages = None, subtypes = None, name = None, author = None, contains = None, incremental = false))]
        #[allow(clippy::too_many_arguments)]
        fn delete_annotations(
            &self,
            py: Python<'_>,
            output: PathBuf,
            pages: Option<Vec<i64>>,
            subtypes: Option<Vec<String>>,
            name: Option<String>,
            author: Option<String>,
            contains: Option<String>,
            incremental: bool,
        ) -> PyResult<usize> {
            delete_annotations(
                py,
                self.source(),
                output,
                pages,
                subtypes,
                name,
                author,
                contains,
                self.password.clone(),
                incremental,
            )
        }

        /// Change annotations and save the result to `output`; return how many.
        #[pyo3(signature = (output, changes, *, pages = None, subtypes = None, name = None, author = None, contains = None, incremental = false))]
        #[allow(clippy::too_many_arguments)]
        fn update_annotations(
            &self,
            py: Python<'_>,
            output: PathBuf,
            changes: Bound<'_, PyDict>,
            pages: Option<Vec<i64>>,
            subtypes: Option<Vec<String>>,
            name: Option<String>,
            author: Option<String>,
            contains: Option<String>,
            incremental: bool,
        ) -> PyResult<usize> {
            update_annotations(
                py,
                self.source(),
                output,
                changes,
                pages,
                subtypes,
                name,
                author,
                contains,
                self.password.clone(),
                incremental,
            )
        }

        /// Write `text` across the pages and save the result to `output`.
        #[pyo3(signature = (output, text, *, pages = None, font = None, size = None, color = None, opacity = 0.3, rotation = 45.0, incremental = false))]
        #[allow(clippy::too_many_arguments)]
        fn add_watermark(
            &self,
            py: Python<'_>,
            output: PathBuf,
            text: String,
            pages: Option<Vec<i64>>,
            font: Option<Bound<'_, PyAny>>,
            size: Option<f64>,
            color: Option<Bound<'_, PyAny>>,
            opacity: f64,
            rotation: f64,
            incremental: bool,
        ) -> PyResult<()> {
            add_watermark(
                py,
                self.source(),
                output,
                text,
                pages,
                font,
                size,
                color,
                opacity,
                rotation,
                self.password.clone(),
                incremental,
            )
        }

        /// Remove pages and save the result to `output`.
        fn delete_pages(&self, py: Python<'_>, output: PathBuf, pages: Vec<i64>) -> PyResult<()> {
            delete_pages(py, self.source(), output, pages, self.password.clone())
        }

        /// Add an empty page and save the result to `output`.
        #[pyo3(signature = (output, *, position = None, width = None, height = None, incremental = false))]
        fn add_blank_page(
            &self,
            py: Python<'_>,
            output: PathBuf,
            position: Option<i64>,
            width: Option<f64>,
            height: Option<f64>,
            incremental: bool,
        ) -> PyResult<()> {
            add_blank_page(
                py,
                self.source(),
                output,
                position,
                width,
                height,
                self.password.clone(),
                incremental,
            )
        }
    }

    /// One page of a `Document`.
    #[pyclass(frozen, module = "ozaru", name = "Page")]
    struct PdfPage {
        document: Py<PdfDocument>,
        index: usize,
    }

    impl PdfPage {
        fn list<'py>(
            &self,
            py: Python<'py>,
            lists: PyResult<&Vec<Py<PyList>>>,
        ) -> PyResult<Bound<'py, PyList>> {
            let list = lists?[self.index].bind(py);
            PyList::new(py, list.iter())
        }
    }

    #[pymethods]
    impl PdfPage {
        /// The page number, starting at 1.
        #[getter]
        fn number(&self) -> usize {
            self.index + 1
        }

        fn __repr__(&self) -> String {
            format!("Page({})", self.index + 1)
        }

        /// The text of the page.
        #[getter]
        fn text(&self, py: Python<'_>) -> PyResult<String> {
            let document = self.document.get();
            Ok(document.page_texts(py)?[self.index].clone())
        }

        /// The words of the page, line by line.
        #[getter]
        fn words<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
            self.list(py, self.document.get().word_lists(py))
        }

        /// The blocks of text of the page.
        #[getter]
        fn blocks<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
            self.list(py, self.document.get().block_lists(py))
        }

        /// The text inside `rect`, `(x0, y0, x1, y1)` in points from the top
        /// left corner of the page: the characters whose center is in it.
        fn text_in(&self, py: Python<'_>, rect: (f64, f64, f64, f64)) -> PyResult<String> {
            let document = self.document.get();
            Ok(selected_in(document.block_pages(py)?, self.index, rect))
        }

        /// The text from the character nearest `start` to the one nearest
        /// `end`, points in the page's points from its top left corner.
        fn text_between(
            &self,
            py: Python<'_>,
            start: (f64, f64),
            end: (f64, f64),
        ) -> PyResult<String> {
            let document = self.document.get();
            Ok(selected_between(
                document.block_pages(py)?,
                self.index,
                start,
                end,
            ))
        }

        /// The spans of text of the page: each piece of a line with one font,
        /// size and color.
        #[getter]
        fn spans<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
            self.list(py, self.document.get().span_lists(py))
        }

        /// The lines of text of the page, with their size and font.
        #[getter]
        fn lines<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
            self.list(py, self.document.get().line_lists(py))
        }

        /// The headings of the page, with their levels.
        #[getter]
        fn headings<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
            self.list(py, self.document.get().heading_lists(py))
        }

        /// The regions of the page: headings, paragraphs, lists, tables and
        /// images.
        #[getter]
        fn regions<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
            self.list(py, self.document.get().region_lists(py))
        }

        /// The tables of the page.
        #[getter]
        fn tables<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
            self.list(py, self.document.get().table_lists(py))
        }

        /// The page as Markdown.
        #[getter]
        fn markdown(&self, py: Python<'_>) -> PyResult<String> {
            Ok(self.document.get().markdown_pages(py)?[self.index].clone())
        }

        fn audit_redactions(&self, py: Python<'_>) -> PyResult<RedactionAudit> {
            self.document
                .get()
                .audit_redactions(py, Some(vec![(self.index + 1) as i64]))
        }

        #[pyo3(signature = (*, patterns=None, hidden=true))]
        fn find_sensitive(
            &self,
            py: Python<'_>,
            patterns: Option<Vec<String>>,
            hidden: bool,
        ) -> PyResult<Vec<SensitiveMatch>> {
            self.document.get().find_sensitive(
                py,
                patterns,
                Some(vec![(self.index + 1) as i64]),
                hidden,
            )
        }

        /// Find `text` on the page and return where it is.
        #[pyo3(signature = (text, *, case_sensitive = false))]
        fn search(&self, py: Python<'_>, text: &str, case_sensitive: bool) -> PyResult<Vec<Match>> {
            let blocks = self.document.get().block_pages(py)?;
            Ok(matches_of(
                blocks,
                text,
                case_sensitive,
                Some(&[self.index]),
                false,
            ))
        }

        /// The images of the page.
        #[getter]
        fn images<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
            self.list(py, self.document.get().image_lists(py))
        }

        /// The fonts in the resources of the page.
        #[getter]
        fn fonts<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
            let number = self.index + 1;
            let document = self.document.get();
            PyList::new(
                py,
                document
                    .font_list(py)?
                    .iter()
                    .filter(|font| font.get().pages.contains(&number))
                    .map(|font| font.bind(py)),
            )
        }

        /// The vector drawings of the page.
        #[getter]
        fn drawings<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
            self.list(py, self.document.get().drawing_lists(py))
        }

        /// The annotations of the page.
        #[getter]
        fn annotations<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
            self.list(py, self.document.get().annotation_lists(py))
        }

        /// The form fields whose first widget is on the page.
        #[getter]
        fn form_fields<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
            self.list(py, self.document.get().field_lists(py))
        }

        /// The label of the page, as a viewer shows it: `iv`, `12`, `A-3`...
        #[getter]
        fn label(&self, py: Python<'_>) -> PyResult<String> {
            Ok(self.document.get().moving(py)?.labels[self.index].clone())
        }

        /// The size and rotation of the page.
        #[getter]
        fn info(&self, py: Python<'_>) -> PyResult<Py<PageInfo>> {
            Ok(self.document.get().page_infos(py)?[self.index].clone_ref(py))
        }

        /// The width of the page as a viewer shows it, in points.
        #[getter]
        fn width(&self, py: Python<'_>) -> PyResult<f64> {
            Ok(self.info(py)?.get().width)
        }

        /// The height of the page as a viewer shows it, in points.
        #[getter]
        fn height(&self, py: Python<'_>) -> PyResult<f64> {
            Ok(self.info(py)?.get().height)
        }

        /// How many degrees the page is turned clockwise.
        #[getter]
        fn rotation(&self, py: Python<'_>) -> PyResult<u16> {
            Ok(self.info(py)?.get().rotation)
        }

        /// Draw the page as a picture, as `render_page` does.
        #[pyo3(signature = (*, scale = 1.0, dpi = None, format = "png", quality = 85, gray = false, alpha = false, clip = None, annotations = true))]
        #[allow(clippy::too_many_arguments)]
        fn render<'py>(
            &self,
            py: Python<'py>,
            scale: f64,
            dpi: Option<f64>,
            format: &str,
            quality: i64,
            gray: bool,
            alpha: bool,
            clip: Option<(f64, f64, f64, f64)>,
            annotations: bool,
        ) -> PyResult<Bound<'py, PyBytes>> {
            self.document.get().render(
                py,
                i64::try_from(self.index + 1).unwrap_or(i64::MAX),
                scale,
                dpi,
                format,
                quality,
                gray,
                alpha,
                clip,
                annotations,
            )
        }
    }

    /// Open a PDF once to read several things from it.
    #[pyfunction]
    #[pyo3(name = "open", signature = (path, *, password = None))]
    fn open_pdf(py: Python<'_>, path: Source, password: Option<String>) -> PyResult<PdfDocument> {
        PdfDocument::new(py, path, password)
    }
}
