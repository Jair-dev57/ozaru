//! Signing documents, checked with the engine's own verification. The files
//! are also checked by pyHanko, OpenSSL and Poppler in the Python tests.

use ozaru_engine::Document;
use ozaru_engine::crypto::Hash;
use ozaru_engine::document::Date;
use ozaru_engine::signatures::{
    Certificate, PrivateKey, read_key_file, read_signatures, verify_signature,
};
use ozaru_engine::writer::{SignError, SignatureOptions, sign_document};

const PASSWORD: &str = "clave-secreta";

fn file(path: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/files/{path}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

fn key_file(name: &str) -> (PrivateKey, Vec<Vec<u8>>) {
    let read = read_key_file(&file(&format!("signatures/keys/{name}")), Some(PASSWORD)).unwrap();
    (read.key.unwrap(), read.certificates)
}

fn ca() -> Certificate {
    let read = read_key_file(&file("signatures/keys/ca.pem"), None).unwrap();
    Certificate::read(&read.certificates[0]).unwrap()
}

fn now() -> Date {
    Date {
        year: 2026,
        month: 12,
        day: 9,
        hour: 15,
        minute: 30,
        second: 0,
        utc_offset: Some(0),
    }
}

fn sign(data: &[u8], key: &str, options: &SignatureOptions) -> Result<Vec<u8>, SignError> {
    let (key, certificates) = key_file(key);
    assert!(key.matches_certificate(&certificates[0]));
    let mut document = Document::open(data).unwrap();
    let hash = options.hash;
    sign_document(&mut document, &certificates, options, &mut |data| {
        key.sign(hash, data, &[3; 8])
            .ok_or_else(|| "no".to_string())
    })
}

// Every signature of the file intact and trusted, and the last covering it all.
fn check(signed: &[u8]) -> Vec<ozaru_engine::signatures::Signature> {
    let mut document = Document::open(signed).unwrap();
    let found = read_signatures(&mut document);
    assert!(!found.is_empty());
    for signature in &found {
        let verification = verify_signature(signature, signed, &[ca()], now());
        assert!(verification.intact, "{:?}", verification.problems);
        assert!(verification.trusted, "{:?}", verification.problems);
    }
    assert!(found.iter().any(|s| s.covers_whole_file));
    found
}

#[test]
fn a_signature_made_here_checks() {
    let original = file("report-flate.pdf");
    for (key, hash) in [
        ("rsa.p12", Hash::Sha256),
        ("rsa-legacy.p12", Hash::Sha512),
        ("p256.pfx", Hash::Sha256),
        ("p384-3des.p12", Hash::Sha384),
        ("p521-pbmac1.p12", Hash::Sha512),
    ] {
        let mut options = SignatureOptions::new(now());
        options.hash = hash;
        options.reason = Some("Estoy de acuerdo".into());
        options.location = Some("Bogotá".into());
        let signed = sign(&original, key, &options).unwrap();
        assert!(signed.starts_with(&original), "an incremental update");
        let found = check(&signed);
        assert_eq!(found.len(), 1);
        let signature = &found[0];
        assert_eq!(signature.field, "Signature1");
        assert_eq!(signature.subfilter, "adbe.pkcs7.detached");
        assert_eq!(signature.reason.as_deref(), Some("Estoy de acuerdo"));
        assert_eq!(signature.location.as_deref(), Some("Bogotá"));
        assert_eq!(signature.signing_time, Some(now()));
        assert_eq!(signature.certificates.len(), 2);
    }
}

#[test]
fn a_visible_signature_shows_on_its_page() {
    let mut options = SignatureOptions::new(now());
    options.rect = Some([50.0, 50.0, 250.0, 110.0]);
    options.name = Some("Ada Peña".into());
    let signed = sign(&file("report-flate.pdf"), "rsa.p12", &options).unwrap();
    let found = check(&signed);
    assert_eq!(found[0].page, Some(0));
    assert_eq!(found[0].name.as_deref(), Some("Ada Peña"));
    let mut document = Document::open(&signed).unwrap();
    let fields = document.form_fields();
    assert_eq!(fields.len(), 1);
    assert_eq!(
        fields[0].widgets[0].rect.right - fields[0].widgets[0].rect.left,
        200.0
    );
}

#[test]
fn signatures_follow_each_other() {
    let mut options = SignatureOptions::new(now());
    options.certify = Some(2);
    options.pades = true;
    let once = sign(&file("report-flate.pdf"), "p256.pfx", &options).unwrap();
    let options = SignatureOptions::new(now());
    let twice = sign(&once, "rsa.p12", &options).unwrap();
    let found = check(&twice);
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].certification, Some(2));
    assert_eq!(found[0].subfilter, "ETSI.CAdES.detached");
    assert!(!found[0].covers_whole_file);
    // Another signature is a change, not validation data.
    assert!(!found[0].only_validation_after);
    assert_eq!(found[1].field, "Signature2");
    assert!(found[1].covers_whole_file && found[1].only_validation_after);

    // A certification comes first, and one that allows nothing ends it.
    let mut certify = SignatureOptions::new(now());
    certify.certify = Some(1);
    assert!(matches!(
        sign(&twice, "rsa.p12", &certify),
        Err(SignError::CertifyFirst)
    ));
    let locked = sign(&file("report-flate.pdf"), "rsa.p12", &certify).unwrap();
    check(&locked);
    assert!(matches!(
        sign(&locked, "rsa.p12", &SignatureOptions::new(now())),
        Err(SignError::Locked)
    ));
}

#[test]
fn an_empty_signature_field_is_filled() {
    let original = file("signatures/unsigned-field.pdf");
    let mut document = Document::open(&original).unwrap();
    let empty: Vec<String> = document
        .form_fields()
        .into_iter()
        .filter(|f| f.kind == ozaru_engine::document::FieldKind::Signature)
        .map(|f| f.name)
        .collect();
    let mut options = SignatureOptions::new(now());
    options.field = Some(empty[0].clone());
    let signed = sign(&original, "rsa.p12", &options).unwrap();
    let found = check(&signed);
    assert!(found.iter().any(|s| s.field == empty[0]));
    // Signed, it can't be signed again.
    assert!(matches!(
        sign(&signed, "rsa.p12", &options),
        Err(SignError::AlreadySigned(_))
    ));
}

#[test]
fn a_bad_request_is_refused() {
    let original = file("report-flate.pdf");
    let mut options = SignatureOptions::new(now());
    options.certify = Some(4);
    assert!(matches!(
        sign(&original, "rsa.p12", &options),
        Err(SignError::Invalid(_))
    ));
    let mut options = SignatureOptions::new(now());
    options.rect = Some([10.0, 10.0, 10.0, 50.0]);
    assert!(matches!(
        sign(&original, "rsa.p12", &options),
        Err(SignError::Invalid(_))
    ));
    let mut options = SignatureOptions::new(now());
    options.page = 99;
    assert!(matches!(
        sign(&original, "rsa.p12", &options),
        Err(SignError::Pdf(_))
    ));
    // An encrypted file can't take an incremental update.
    let encrypted = file("report-rc4-128.pdf");
    assert!(matches!(
        sign(&encrypted, "rsa.p12", &SignatureOptions::new(now())),
        Err(SignError::Pdf(_))
    ));
    // The function that signs can fail.
    let (_, certificates) = key_file("rsa.p12");
    let mut document = Document::open(&original).unwrap();
    let result = sign_document(
        &mut document,
        &certificates,
        &SignatureOptions::new(now()),
        &mut |_| Err("the token was removed".into()),
    );
    assert!(matches!(result, Err(SignError::Signer(why)) if why.contains("token")));
    // Without a certificate there is nobody to sign.
    let mut document = Document::open(&original).unwrap();
    let result = sign_document(
        &mut document,
        &[],
        &SignatureOptions::new(now()),
        &mut |_| Ok(vec![]),
    );
    assert!(matches!(result, Err(SignError::Certificate)));
}

// A file that writes the placeholders itself, in an object that the signature
// changes, doesn't mislead where the signature goes.
#[test]
fn a_file_that_imitates_the_placeholders_is_signed_right() {
    use ozaru_engine::syntax::{Name, Object};
    let original = file("report-flate.pdf");
    let mut document = Document::open(&original).unwrap();
    let mut editor = ozaru_engine::writer::Editor::new(&mut document).unwrap();
    let catalog = editor.catalog();
    let Object::Dictionary(mut dictionary) = editor.object(catalog).unwrap() else {
        panic!("a catalog");
    };
    let fake = Object::Array(vec![
        Object::Integer(0),
        Object::Integer(9_999_999_999),
        Object::Integer(9_999_999_999),
        Object::Integer(9_999_999_999),
    ]);
    dictionary.insert(Name::from("Fake"), fake);
    editor.set(catalog, Object::Dictionary(dictionary));
    let tricky = editor.save().unwrap();
    let signed = sign(&tricky, "rsa.p12", &SignatureOptions::new(now())).unwrap();
    check(&signed);
}

#[test]
fn a_key_knows_its_certificate() {
    let (rsa, rsa_certificates) = key_file("rsa.p12");
    let (p256, p256_certificates) = key_file("p256.pfx");
    assert!(rsa.matches_certificate(&rsa_certificates[0]));
    assert!(!rsa.matches_certificate(&p256_certificates[0]));
    assert!(!p256.matches_certificate(&rsa_certificates[0]));
    assert!(!p256.matches_certificate(&rsa_certificates[1]));
}

// With OZARU_SIGNED_OUT, writes signed files there for other programs to check.
#[test]
fn signed_files_for_other_programs() {
    let Ok(out) = std::env::var("OZARU_SIGNED_OUT") else {
        return;
    };
    let original = file("report-flate.pdf");
    for (name, key, pades, rect, certify) in [
        ("rsa", "rsa.p12", false, None, None),
        (
            "rsa-visible",
            "rsa-legacy.p12",
            false,
            Some([50.0, 50.0, 250.0, 110.0]),
            None,
        ),
        ("p256-pades", "p256.pfx", true, None, None),
        (
            "p384-certified",
            "p384-3des.p12",
            true,
            Some([300.0, 50.0, 500.0, 100.0]),
            Some(2),
        ),
        ("p521", "p521-pbmac1.p12", false, None, None),
    ] {
        let mut options = SignatureOptions::new(now());
        options.pades = pades;
        options.rect = rect;
        options.certify = certify;
        options.reason = Some("Prueba".into());
        let signed = sign(&original, key, &options).unwrap();
        std::fs::write(format!("{out}/{name}.pdf"), &signed).unwrap();
        if name == "p384-certified" {
            let twice = sign(&signed, "rsa.p12", &SignatureOptions::new(now())).unwrap();
            std::fs::write(format!("{out}/twice.pdf"), &twice).unwrap();
        }
    }
}

// A time stamping authority played by `openssl ts`, with the test keys. `None`
// where OpenSSL isn't installed.
fn openssl_tsa(request: &[u8]) -> Result<Vec<u8>, String> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let keys = format!("{}/tests/files/signatures/keys", env!("CARGO_MANIFEST_DIR"));
    let work = std::env::temp_dir().join(format!(
        "ozaru-tsa-{}-{}",
        std::process::id(),
        COUNT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    let config = format!(
        "[tsa]\ndefault_tsa = here\n[here]\nserial = {0}/serial\nsigner_cert = {1}/tsa.pem\n\
         signer_key = {1}/tsa.key\ncerts = {1}/ca.pem\ndefault_policy = 1.2.3.4.1\n\
         digests = sha256, sha384, sha512\naccuracy = secs:1\ness_cert_id_alg = sha256\n\
         signer_digest = sha256\n",
        // OpenSSL reads `\` in its configuration as an escape: Windows paths
        // go with `/`, which it takes too.
        work.display().to_string().replace('\\', "/"),
        keys.replace('\\', "/")
    );
    std::fs::write(work.join("tsa.cnf"), config).map_err(|e| e.to_string())?;
    std::fs::write(work.join("serial"), "01\n").map_err(|e| e.to_string())?;
    std::fs::write(work.join("request.der"), request).map_err(|e| e.to_string())?;
    let run = std::process::Command::new("openssl")
        .args(["ts", "-reply", "-config"])
        .arg(work.join("tsa.cnf"))
        .arg("-queryfile")
        .arg(work.join("request.der"))
        .arg("-out")
        .arg(work.join("response.der"))
        .output()
        .map_err(|e| e.to_string())?;
    if !run.status.success() {
        return Err(String::from_utf8_lossy(&run.stderr).into_owned());
    }
    let answer = std::fs::read(work.join("response.der")).map_err(|e| e.to_string());
    let _ = std::fs::remove_dir_all(&work);
    answer
}

fn has_openssl() -> bool {
    std::process::Command::new("openssl")
        .arg("version")
        .output()
        .is_ok_and(|o| o.status.success())
}

#[test]
fn a_signature_gets_a_time_stamp() {
    if !has_openssl() {
        return;
    }
    let (key, certificates) = key_file("rsa.p12");
    let original = file("report-flate.pdf");
    let mut options = SignatureOptions::new(now());
    options.pades = true;
    options.nonce = [9, 8, 7, 6, 5, 4, 3, 2];
    let mut document = Document::open(&original).unwrap();
    let signed = ozaru_engine::writer::sign_document_stamped(
        &mut document,
        &certificates,
        &options,
        &mut |data| {
            key.sign(Hash::Sha256, data, &[1; 8])
                .ok_or_else(String::new)
        },
        Some(&mut openssl_tsa),
    )
    .unwrap();
    let mut reopened = Document::open(&signed).unwrap();
    let found = read_signatures(&mut reopened);
    assert!(found[0].timestamped);
    // The stamp's time is now, after `now()` of the tests: checked then.
    let later = Date {
        year: 2099,
        ..now()
    };
    let check = verify_signature(&found[0], &signed, &[ca()], later);
    assert!(
        check.intact && check.timestamp_trusted,
        "{:?}",
        check.problems
    );
    if let Ok(out) = std::env::var("OZARU_SIGNED_OUT") {
        std::fs::write(format!("{out}/stamped.pdf"), &signed).unwrap();
    }

    // An answer to another request is refused.
    let mut document = Document::open(&original).unwrap();
    let other = openssl_tsa(&ozaru_engine::signatures::timestamp_request(
        Hash::Sha256,
        &[0; 32],
        &[9, 8, 7, 6, 5, 4, 3, 2],
    ))
    .unwrap();
    let result = ozaru_engine::writer::sign_document_stamped(
        &mut document,
        &certificates,
        &options,
        &mut |data| {
            key.sign(Hash::Sha256, data, &[1; 8])
                .ok_or_else(String::new)
        },
        Some(&mut |_: &[u8]| Ok(other.clone())),
    );
    assert!(matches!(result, Err(SignError::Timestamp(_))));
}

#[test]
fn a_document_gets_a_time_stamp() {
    if !has_openssl() {
        return;
    }
    let signed = sign(
        &file("report-flate.pdf"),
        "p256.pfx",
        &SignatureOptions::new(now()),
    )
    .unwrap();
    let mut document = Document::open(&signed).unwrap();
    let options = ozaru_engine::writer::TimestampOptions {
        field: None,
        hash: Hash::Sha256,
        nonce: [1, 2, 3, 4, 5, 6, 7, 8],
    };
    let stamped =
        ozaru_engine::writer::timestamp_document(&mut document, &options, &mut openssl_tsa)
            .unwrap();
    let mut reopened = Document::open(&stamped).unwrap();
    let found = read_signatures(&mut reopened);
    assert_eq!(found.len(), 2);
    assert!(found[1].is_document_timestamp);
    assert_eq!(found[1].field, "Timestamp1");
    assert!(found[1].covers_whole_file);
    assert!(!found[0].covers_whole_file && found[0].only_validation_after);
    for signature in &found {
        let check = verify_signature(signature, &stamped, &[ca()], now());
        assert!(check.intact && check.trusted, "{:?}", check.problems);
    }
    if let Ok(out) = std::env::var("OZARU_SIGNED_OUT") {
        std::fs::write(format!("{out}/document-stamp.pdf"), &stamped).unwrap();
    }
}

fn key_bytes(name: &str) -> Vec<u8> {
    file(&format!("signatures/keys/{name}"))
}

#[test]
fn validation_data_shows_a_revoked_signer() {
    use ozaru_engine::signatures::{
        ValidationData, read_validation_data, revocation_pairs, verify_signature_with,
    };
    use ozaru_engine::writer::add_validation_data;
    let ca_der = ca().der;
    for (key, answer, revoked) in [
        ("rsa.p12", "rsa.ocsp", false),
        ("revoked.p12", "revoked.ocsp", true),
    ] {
        let signed = sign(
            &file("report-flate.pdf"),
            key,
            &SignatureOptions::new(now()),
        )
        .unwrap();
        let mut document = Document::open(&signed).unwrap();
        let signature = read_signatures(&mut document).remove(0);
        let pairs = revocation_pairs(&signature, &ValidationData::default());
        assert_eq!(pairs.len(), 1);
        assert_eq!(pairs[0].1.der, ca_der);

        // Without answers, revocation isn't known.
        let empty = ValidationData::default();
        let check = verify_signature_with(&signature, &signed, &[ca()], now(), &empty, true);
        assert!(check.trusted && !check.revocation_checked && !check.revoked);

        // With the answers kept in the file, it is.
        let data = ValidationData {
            certificates: vec![ca_der.clone()],
            ocsps: vec![key_bytes(answer)],
            crls: vec![key_bytes("ca.crl")],
        };
        let kept = add_validation_data(&mut document, &data).unwrap();
        assert!(kept.starts_with(&signed));
        let mut again = Document::open(&kept).unwrap();
        assert_eq!(read_validation_data(&mut again), data);
        // Adding the same again stores nothing twice.
        let twice = add_validation_data(&mut again, &data).unwrap();
        assert_eq!(
            read_validation_data(&mut Document::open(&twice).unwrap()),
            data
        );

        let signature = read_signatures(&mut again).remove(0);
        assert!(!signature.covers_whole_file && signature.only_validation_after);
        let stored = read_validation_data(&mut again);
        let check = verify_signature_with(&signature, &kept, &[ca()], now(), &stored, true);
        assert!(check.intact);
        assert_eq!(check.revoked, revoked, "{:?}", check.problems);
        assert_eq!(check.revocation_checked, !revoked);
        assert_eq!(check.trusted, !revoked);
        if let Ok(out) = std::env::var("OZARU_SIGNED_OUT") {
            std::fs::write(format!("{out}/ltv-{key}.pdf"), &kept).unwrap();
        }
    }
}

#[test]
fn other_changes_after_signing_are_changes() {
    use ozaru_engine::writer::{AnnotationShape, Editor, NewAnnotation};
    let signed = sign(
        &file("report-flate.pdf"),
        "rsa.p12",
        &SignatureOptions::new(now()),
    )
    .unwrap();
    // A note on the page.
    let mut document = Document::open(&signed).unwrap();
    let mut editor = Editor::new(&mut document).unwrap();
    editor
        .add_annotation(
            0,
            &NewAnnotation::new(AnnotationShape::Note {
                x: 10.0,
                y: 10.0,
                open: false,
            }),
        )
        .unwrap();
    let noted = editor.save_incremental().unwrap();
    let found = read_signatures(&mut Document::open(&noted).unwrap());
    assert!(!found[0].covers_whole_file && !found[0].only_validation_after);
    // Bytes that aren't a revision at all.
    let mut tail = signed.clone();
    tail.extend_from_slice(b"\n1 0 obj\n(x)\nendobj\n");
    let found = read_signatures(&mut Document::open(&tail).unwrap());
    assert!(!found[0].only_validation_after);
}

// `file` with an incremental update that writes `objects` and points the
// trailer's `/Info` at `info`.
fn append_update(file: &[u8], objects: &[(u32, &str)], info: u32) -> Vec<u8> {
    append_revision(file, objects, info, None)
}

fn append_revision(
    file: &[u8],
    objects: &[(u32, &str)],
    info: u32,
    stream_extra: Option<&str>,
) -> Vec<u8> {
    let text = String::from_utf8_lossy(file);
    let at = text.rfind("startxref").unwrap();
    let prev: usize = text[at + 9..]
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    let size = Document::open(file).unwrap().resolver().table().len();
    let mut out = file.to_vec();
    let mut offsets = Vec::new();
    for (number, body) in objects {
        out.push(b'\n');
        offsets.push((*number, out.len()));
        out.extend_from_slice(format!("{number} 0 obj\n{body}\nendobj\n").as_bytes());
    }
    let xref = out.len();
    if let Some(extra) = stream_extra {
        offsets.push((size as u32, xref));
        let mut index = String::new();
        let mut data = Vec::new();
        for (number, offset) in offsets {
            index.push_str(&format!("{number} 1 "));
            data.extend_from_slice(&(offset as u32).to_be_bytes());
        }
        out.extend_from_slice(
            format!(
                "{size} 0 obj\n<< /Type /XRef /Size {} /Root 1 0 R /Info {info} 0 R /Prev {prev} \
             /W [0 4 0] /Index [{index}] /Length {} {extra} >>\nstream\n",
                size + 1,
                data.len()
            )
            .as_bytes(),
        );
        out.extend(data);
        out.extend_from_slice(
            format!("\nendstream\nendobj\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        return out;
    }
    out.extend_from_slice(b"xref\n");
    for (number, offset) in offsets {
        out.extend_from_slice(format!("{number} 1\n{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {size} /Root 1 0 R /Info {info} 0 R /Prev {prev} >>\nstartxref\n{xref}\n%%EOF\n"
        )
        .as_bytes(),
    );
    out
}

#[test]
fn the_information_dictionary_may_change_but_not_be_a_disguise() {
    let signed = sign(
        &file("report-flate.pdf"),
        "rsa.p12",
        &SignatureOptions::new(now()),
    )
    .unwrap();
    let mut document = Document::open(&signed).unwrap();
    let info = document
        .resolver()
        .trailer()
        .get("Info")
        .unwrap()
        .as_reference()
        .unwrap();
    let contents = document.pages()[0]
        .dictionary()
        .get("Contents")
        .and_then(|c| c.as_reference())
        .unwrap();

    let same = "/CreationDate (D:20261103094507-05'00') /Author (ozaru) /Subject (unspecified) \
                /Keywords () /Creator (anonymous)";
    let dated = format!(
        "<< {same} /Title (ozaru sample report) /ModDate (D:20261209) /Producer (other) >>"
    );
    // A stream is both an indirect object and the trailer. Its /Info
    // reference is equivalent to the one in a traditional trailer.
    let revision = |body: &str, extra: &str| {
        let bytes = append_revision(&signed, &[(info.number, body)], info.number, Some(extra));
        let found = read_signatures(&mut Document::open(&bytes).unwrap());
        assert!(!found[0].covers_whole_file);
        found[0].only_validation_after
    };
    assert!(revision(&dated, ""));
    assert!(!revision(&dated, &format!("/Other {} 0 R", info.number)));
    // An unrelated stream declaring /Type /XRef isn't a trailer.
    let other = format!(
        "<< /Type /XRef /Info {} 0 R /Length 0 >>\nstream\n\nendstream",
        info.number
    );
    let extra = document.resolver().table().len() as u32;
    let unrelated = append_update(
        &signed,
        &[(info.number, &dated), (extra, &other)],
        info.number,
    );
    assert!(!read_signatures(&mut Document::open(&unrelated).unwrap())[0].only_validation_after);
    let dated = append_update(&signed, &[(info.number, &dated)], info.number);
    let found = read_signatures(&mut Document::open(&dated).unwrap());
    assert!(!found[0].covers_whole_file && found[0].only_validation_after);
    // A new title is a change people see.
    let titled = format!("<< {same} /Title (Paid in full) >>");
    assert!(!revision(&titled, ""));
    let titled = append_update(&signed, &[(info.number, &titled)], info.number);
    let found = read_signatures(&mut Document::open(&titled).unwrap());
    assert!(!found[0].only_validation_after);

    // The page's content, named the information dictionary and changed.
    let content = "<< /Length 20 >>\nstream\nBT /F1 40 Tf (x) Tj ET\nendstream";
    let disguised = append_update(&signed, &[(contents.number, content)], contents.number);
    let found = read_signatures(&mut Document::open(&disguised).unwrap());
    assert!(!found[0].only_validation_after);
}
