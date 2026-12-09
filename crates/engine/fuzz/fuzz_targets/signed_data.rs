#![no_main]

use libfuzzer_sys::fuzz_target;
use ozaru_engine::Document;
use ozaru_engine::document::Date;
use ozaru_engine::signatures::{Certificate, read_signatures, verify_signature};

// Puts the input as the signature of a PDF, so that the reader of signed data
// and certificates gets all of it, and checks it, trusting the certificate the
// input may be. It never panics.
fuzz_target!(|data: &[u8]| {
    let hex: String = data.iter().map(|byte| format!("{byte:02x}")).collect();
    // The first byte picks the format, and the byte range leaves out the
    // signature exactly, so that checking reaches the signed data.
    let format = [
        "adbe.pkcs7.detached",
        "adbe.pkcs7.sha1",
        "ETSI.RFC3161",
        "adbe.x509.rsa_sha1",
    ][data.first().map_or(0, |&b| usize::from(b >> 6))];
    let before = format!(
        "%PDF-1.7\n\
         1 0 obj << /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [3 0 R] >> >> endobj\n\
         2 0 obj << /Type /Pages /Kids [] /Count 0 >> endobj\n\
         3 0 obj << /FT /Sig /T (s) /V 4 0 R >> endobj\n\
         4 0 obj << /Type /Sig /SubFilter /{format} /Contents "
    );
    let after = " /ByteRange [0 AAAAAAAAAA BBBBBBBBBB CCCCCCCCCC] >> endobj\n\
                 trailer << /Root 1 0 R >>\n%%EOF";
    let start = before.len();
    let end = start + hex.len() + 2;
    let after = after
        .replace("AAAAAAAAAA", &format!("{start:010}"))
        .replace("BBBBBBBBBB", &format!("{end:010}"))
        .replace("CCCCCCCCCC", &format!("{:010}", after.len()));
    let file = format!("{before}<{hex}>{after}");
    let trusted: Vec<Certificate> = Certificate::read(data).into_iter().collect();
    let now = Date {
        year: 2027,
        month: 1,
        day: 1,
        hour: 0,
        minute: 0,
        second: 0,
        utc_offset: Some(0),
    };
    if let Ok(mut document) = Document::open(file.as_bytes()) {
        for signature in read_signatures(&mut document) {
            verify_signature(&signature, file.as_bytes(), &trusted, now);
        }
    }
});
