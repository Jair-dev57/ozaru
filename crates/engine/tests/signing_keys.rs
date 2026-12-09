//! Reading private keys and certificates from the files that OpenSSL writes:
//! see tests/corpus/keys.py.

use ozaru_engine::signatures::{Certificate, KeyError, PrivateKey, read_key_file};

const PASSWORD: &str = "clave-secreta";

fn file(name: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/tests/files/signatures/keys/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

fn key(name: &str, password: Option<&str>) -> PrivateKey {
    read_key_file(&file(name), password)
        .unwrap_or_else(|error| panic!("{name}: {error}"))
        .key
        .unwrap_or_else(|| panic!("{name} has no key"))
}

fn certificate(name: &str) -> Certificate {
    let file = read_key_file(&file(name), None).unwrap();
    Certificate::read(&file.certificates[0]).unwrap()
}

#[test]
fn every_form_of_a_key_gives_the_same_key() {
    let rsa = key("rsa-pkcs1.pem", None);
    assert_eq!(rsa.kind(), "RSA 2048");
    for name in [
        "rsa.p12",
        "rsa-legacy.p12",
        "rsa-pkcs8-aes.pem",
        "rsa-pkcs1-aes.pem",
    ] {
        assert_eq!(key(name, Some(PASSWORD)), rsa, "{name}");
    }
    assert_eq!(key("rsa-no-password.p12", None), rsa);
    assert_eq!(key("rsa-no-password.p12", Some("")), rsa);

    let p256 = key("p256-sec1.pem", None);
    assert_eq!(p256.kind(), "ECDSA P-256");
    for name in ["p256.pfx", "p256-pkcs8-3des.pem", "p256-sec1-3des.pem"] {
        assert_eq!(key(name, Some(PASSWORD)), p256, "{name}");
    }
    assert_eq!(key("p384-with-chain.pem", None).kind(), "ECDSA P-384");
    assert_eq!(
        key("p384-3des.p12", Some(PASSWORD)),
        key("p384-with-chain.pem", None)
    );
    assert_eq!(key("p521-pbmac1.p12", Some(PASSWORD)).kind(), "ECDSA P-521");
    assert_eq!(key("rsa4096-pkcs8.der", None).kind(), "RSA 4096");
}

#[test]
fn the_certificates_come_with_the_key_s_own_first() {
    let ca = certificate("ca.pem");
    for (name, password) in [
        ("rsa.p12", Some(PASSWORD)),
        ("rsa-legacy.p12", Some(PASSWORD)),
        ("p256.pfx", Some(PASSWORD)),
        ("p384-3des.p12", Some(PASSWORD)),
        ("p521-pbmac1.p12", Some(PASSWORD)),
        ("p384-with-chain.pem", None),
    ] {
        let read = read_key_file(&file(name), password).unwrap();
        let key = read.key.unwrap();
        assert_eq!(read.certificates.len(), 2, "{name}");
        let own = Certificate::read(&read.certificates[0]).unwrap();
        assert!(
            own.subject
                .common_name()
                .unwrap()
                .starts_with("Example Signer"),
            "{name}"
        );
        assert_eq!(
            Certificate::read(&read.certificates[1]).unwrap(),
            ca,
            "{name}"
        );
        assert_eq!(own.key, key.kind(), "{name}");
    }
    let alone = read_key_file(&file("rsa4096.der"), None).unwrap();
    assert!(alone.key.is_none());
    assert_eq!(
        Certificate::read(&alone.certificates[0]).unwrap().key,
        "RSA 4096"
    );
}

#[test]
fn a_wrong_or_missing_password_is_told_apart() {
    for name in [
        "rsa.p12",
        "rsa-legacy.p12",
        "p256.pfx",
        "p384-3des.p12",
        "p521-pbmac1.p12",
        "rsa-pkcs8-aes.pem",
        "rsa-pkcs1-aes.pem",
        "p256-pkcs8-3des.pem",
        "p256-sec1-3des.pem",
    ] {
        let data = file(name);
        assert_eq!(
            read_key_file(&data, Some("no es")).unwrap_err(),
            KeyError::WrongPassword,
            "{name}"
        );
        assert_eq!(
            read_key_file(&data, None).unwrap_err(),
            KeyError::NeedsPassword,
            "{name}"
        );
    }
}

#[test]
fn damaged_files_are_errors() {
    for data in [
        &b""[..],
        b"hello",
        b"-----BEGIN PRIVATE KEY-----\n!!\n-----END PRIVATE KEY-----\n",
        &[0x30, 0x03, 0x02, 0x01, 0x03],
    ] {
        assert!(read_key_file(data, Some(PASSWORD)).is_err());
    }
    let mut data = file("rsa.p12");
    let at = data.len() / 2;
    data[at] ^= 1;
    assert!(read_key_file(&data, Some(PASSWORD)).is_err());
    for cut in [10, 100, 1000] {
        assert!(read_key_file(&file("p256.pfx")[..cut], Some(PASSWORD)).is_err());
    }
}
