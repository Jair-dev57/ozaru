//! The hashes, ciphers and signature checks that PDF uses, written for the
//! engine: MD5, RC4 and AES in CBC mode for encryption (ISO 32000-2, section
//! 7.6), SHA-1 and SHA-2, and the checking of RSA and ECDSA signatures. They are
//! only for PDF's own algorithms: MD5, RC4 and SHA-1 are weak, and are here
//! because old files were protected or signed with them. Nothing here works with
//! private keys.

mod aes;
mod des;
mod ecdsa;
mod hash;
mod hmac;
mod md5;
mod modular;
mod rc4;
mod rsa;
mod sha1;
mod sha2;

pub use aes::{Aes, cbc_decrypt, cbc_encrypt};
pub use des::{rc2_cbc_decrypt, triple_des_cbc_decrypt};
pub use ecdsa::Curve;
pub use hash::Hash;
pub use hmac::{hmac, pbkdf2, pkcs12_key};
pub use md5::Md5;
pub use rc4::{Rc4, rc4};
pub use rsa::{RsaKey, RsaPrivateKey};
pub use sha1::sha1;
pub use sha2::{Sha256, Sha384, Sha512};
