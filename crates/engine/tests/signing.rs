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
    assert_eq!(found[1].field, "Signature2");
    assert!(found[1].covers_whole_file);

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
