#![no_main]

use libfuzzer_sys::fuzz_target;
use ozaru_engine::signatures::read_signatures;
use ozaru_engine::Document;

// Puts the input as the signature of a PDF, so that the reader of signed data
// and certificates gets all of it. It never panics.
fuzz_target!(|data: &[u8]| {
    let hex: String = data.iter().map(|byte| format!("{byte:02x}")).collect();
    let file = format!(
        "%PDF-1.7\n\
         1 0 obj << /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [3 0 R] >> >> endobj\n\
         2 0 obj << /Type /Pages /Kids [] /Count 0 >> endobj\n\
         3 0 obj << /FT /Sig /T (s) /V 4 0 R >> endobj\n\
         4 0 obj << /Type /Sig /SubFilter /adbe.pkcs7.detached /ByteRange [0 1 2 3] \
         /Contents <{hex}> >> endobj\n\
         trailer << /Root 1 0 R >>\n%%EOF"
    );
    if let Ok(mut document) = Document::open(file.as_bytes()) {
        read_signatures(&mut document);
    }
});
