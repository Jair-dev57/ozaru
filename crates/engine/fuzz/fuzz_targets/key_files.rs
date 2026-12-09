#![no_main]

use libfuzzer_sys::fuzz_target;
use ozaru_engine::crypto::Hash;
use ozaru_engine::signatures::read_key_file;

// Reads the input as a key file, without a password and with the one of the
// seeds, and signs with any key found. It never panics.
fuzz_target!(|data: &[u8]| {
    for password in [None, Some("clave-secreta")] {
        if let Ok(file) = read_key_file(data, password)
            && let Some(key) = file.key
        {
            let _ = key.sign(Hash::Sha256, b"ozaru", &[7; 8]);
            for certificate in &file.certificates {
                let _ = key.matches_certificate(certificate);
            }
        }
    }
});
