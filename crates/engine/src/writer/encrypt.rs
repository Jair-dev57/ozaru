//! Encrypting a file when it is saved with the standard security handler (ISO
//! 32000-2, section 7.6): AES-256 with revision 6, and for old readers AES-128
//! with revision 4 or 128-bit RC4 with revision 3.
//!
//! The engine has no source of randomness of its own: whoever calls it gives
//! the random bytes the file key, the salts and the initialization vectors are
//! made from, which should come from the operating system.

use crate::base::{Error, ErrorKind, Result};
use crate::crypto::Sha256;
use crate::security::{FileKey, aes256, legacy_entries, object_key, rc4};
use crate::syntax::{Dictionary, Name, Object, ObjectId, PdfString, StringFormat};

/// The cipher of an encrypted file.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Algorithm {
    /// AES with a 256-bit key, of PDF 2.0. The one to use.
    #[default]
    Aes256,
    /// AES with a 128-bit key, of PDF 1.6, for readers without AES-256.
    Aes128,
    /// RC4 with a 128-bit key, of PDF 1.4. It is broken: only for readers that
    /// have nothing else.
    Rc4,
}

impl Algorithm {
    /// The lowest PDF version that has it.
    pub(crate) fn version(self, encrypt_metadata: bool) -> (u8, u8) {
        match self {
            Self::Aes256 => (2, 0),
            Self::Aes128 => (1, 6),
            // Leaving the metadata readable takes crypt filters, of 1.5.
            Self::Rc4 if encrypt_metadata => (1, 4),
            Self::Rc4 => (1, 5),
        }
    }
}

/// How a file is encrypted when saved.
///
/// AES-256 takes passwords in UTF-8, of which 127 bytes count; the other
/// algorithms take them in PDFDocEncoding, and 32 bytes count.
#[derive(Debug, Clone)]
pub struct Encryption<'a> {
    /// What opens the file for reading. It may be empty: anyone can open the
    /// file, and only the permissions restrict what they do.
    pub user_password: &'a [u8],
    /// What opens the file with every permission.
    pub owner_password: &'a [u8],
    /// The permission bits that are allowed (section 7.6.4.2, table 22), such
    /// as 4 for printing; the bits the standard reserves are set for you.
    pub permissions: u32,
    /// Whether the XMP metadata is encrypted too.
    pub encrypt_metadata: bool,
    pub algorithm: Algorithm,
}

/// The random bytes `Encrypter::new` takes at least.
pub const RANDOM_BYTES: usize = 128;

/// Encrypts the strings and streams of the objects it is given, and has made
/// the `/Encrypt` dictionary that tells readers how to decrypt them.
pub struct Encrypter {
    algorithm: Algorithm,
    key: FileKey,
    seed: [u8; 32],
    counter: u64,
    encrypt_metadata: bool,
}

impl Encrypter {
    /// The encrypter, and the `/Encrypt` dictionary, which isn't itself
    /// encrypted. `file_id` is the first string of the `/ID` the file will
    /// have, which the keys of AES-128 and RC4 come from. It is
    /// `NotEnoughRandom` if there are fewer than [`RANDOM_BYTES`] of `random`.
    pub fn new(
        encryption: &Encryption<'_>,
        random: &[u8],
        file_id: &[u8],
    ) -> Result<(Self, Dictionary)> {
        if random.len() < RANDOM_BYTES {
            return Err(Error::new(ErrorKind::NotEnoughRandom, 0));
        }
        let seed: [u8; 32] = random[96..128].try_into().expect("32 bytes");
        let (key, dictionary) = match encryption.algorithm {
            Algorithm::Aes256 => Self::aes256(encryption, random),
            Algorithm::Aes128 | Algorithm::Rc4 => Self::legacy(encryption, file_id),
        };
        Ok((
            Self {
                algorithm: encryption.algorithm,
                key,
                seed,
                counter: 0,
                encrypt_metadata: encryption.encrypt_metadata,
            },
            dictionary,
        ))
    }

    // Version 5, revision 6: a random file key, stored encrypted under hashes
    // of the passwords.
    fn aes256(encryption: &Encryption<'_>, random: &[u8]) -> (FileKey, Dictionary) {
        let take = |from: usize, length: usize| &random[from..from + length];
        let key: [u8; 32] = take(0, 32).try_into().expect("32 bytes");
        let (user_validation, user_key_salt) = (take(32, 8), take(40, 8));
        let (owner_validation, owner_key_salt) = (take(48, 8), take(56, 8));
        let cut = |password: &[u8]| password[..password.len().min(aes256::MAX_PASSWORD)].to_vec();
        let (user_password, owner_password) = (
            cut(encryption.user_password),
            cut(encryption.owner_password),
        );

        // /U: the hash of the user password with a salt, and both salts.
        let mut user = aes256::hash(6, &user_password, user_validation, &[]).to_vec();
        user.extend_from_slice(user_validation);
        user.extend_from_slice(user_key_salt);
        let user_key = aes256::hash(6, &user_password, user_key_salt, &[]);
        let user_wrapped = aes256::wrap_key(&user_key, &key);

        // /O: the same with the owner password, and the 48 bytes of /U.
        let mut owner = aes256::hash(6, &owner_password, owner_validation, &user).to_vec();
        owner.extend_from_slice(owner_validation);
        owner.extend_from_slice(owner_key_salt);
        let owner_key = aes256::hash(6, &owner_password, owner_key_salt, &user);
        let owner_wrapped = aes256::wrap_key(&owner_key, &key);

        let permissions = permission_flags(encryption);
        let mut block = [0u8; 16];
        block[..4].copy_from_slice(&permissions.to_le_bytes());
        block[4..8].copy_from_slice(&[0xFF; 4]);
        block[8] = if encryption.encrypt_metadata {
            b'T'
        } else {
            b'F'
        };
        block[9..12].copy_from_slice(b"adb");
        block[12..].copy_from_slice(take(88, 4));
        let perms = aes256::encrypt_block(&key, &block);

        let mut dictionary = Dictionary::new();
        dictionary.insert(Name::from("Filter"), Object::Name(Name::from("Standard")));
        dictionary.insert(Name::from("V"), Object::Integer(5));
        dictionary.insert(Name::from("R"), Object::Integer(6));
        dictionary.insert(Name::from("Length"), Object::Integer(256));
        crypt_filters(&mut dictionary, "AESV3", 32);
        dictionary.insert(Name::from("O"), string(owner));
        dictionary.insert(Name::from("U"), string(user));
        dictionary.insert(Name::from("OE"), string(owner_wrapped));
        dictionary.insert(Name::from("UE"), string(user_wrapped));
        dictionary.insert(
            Name::from("P"),
            Object::Integer(i64::from(permissions as i32)),
        );
        dictionary.insert(Name::from("Perms"), string(perms));
        if !encryption.encrypt_metadata {
            dictionary.insert(Name::from("EncryptMetadata"), Object::Boolean(false));
        }
        (FileKey(key.to_vec()), dictionary)
    }

    // Versions 2 and 4: a 128-bit key made from the passwords. RC4 is written
    // as version 2, the one old readers know, unless the metadata stays
    // readable, which only version 4 can say.
    fn legacy(encryption: &Encryption<'_>, file_id: &[u8]) -> (FileKey, Dictionary) {
        let crypt_filtered =
            encryption.algorithm == Algorithm::Aes128 || !encryption.encrypt_metadata;
        let (version, revision) = if crypt_filtered { (4, 4) } else { (2, 3) };
        let permissions = permission_flags(encryption);
        let (key, owner, user) = legacy_entries(
            revision,
            encryption.user_password,
            encryption.owner_password,
            permissions,
            file_id,
            encryption.encrypt_metadata,
        );

        let mut dictionary = Dictionary::new();
        dictionary.insert(Name::from("Filter"), Object::Name(Name::from("Standard")));
        dictionary.insert(Name::from("V"), Object::Integer(version));
        dictionary.insert(Name::from("R"), Object::Integer(i64::from(revision)));
        dictionary.insert(Name::from("Length"), Object::Integer(128));
        if crypt_filtered {
            let method = if encryption.algorithm == Algorithm::Aes128 {
                "AESV2"
            } else {
                "V2"
            };
            crypt_filters(&mut dictionary, method, 16);
        }
        dictionary.insert(Name::from("O"), string(owner));
        dictionary.insert(Name::from("U"), string(user));
        dictionary.insert(
            Name::from("P"),
            Object::Integer(i64::from(permissions as i32)),
        );
        if !encryption.encrypt_metadata {
            dictionary.insert(Name::from("EncryptMetadata"), Object::Boolean(false));
        }
        (key, dictionary)
    }

    // A new initialization vector, unpredictable without the seed.
    fn iv(&mut self) -> [u8; 16] {
        self.counter += 1;
        let mut hash = Sha256::new();
        hash.update(self.seed);
        hash.update(self.counter.to_be_bytes());
        let digest = hash.finalize();
        digest[..16].try_into().expect("16 bytes")
    }

    fn encrypt(&mut self, id: ObjectId, data: &[u8]) -> Vec<u8> {
        match self.algorithm {
            // The file key itself; before it, each object has a key of its own.
            Algorithm::Aes256 => {
                let iv = self.iv();
                aes256::encrypt_cbc(self.key.as_bytes(), &iv, data)
            }
            Algorithm::Aes128 => {
                let iv = self.iv();
                aes256::encrypt_cbc(&object_key(&self.key, id, true), &iv, data)
            }
            Algorithm::Rc4 => rc4(&object_key(&self.key, id, false), data),
        }
    }

    /// Encrypts every string of `object`, which is written as object `id`,
    /// and, if there is one, the data of the stream it is the dictionary of.
    pub fn encrypt_object(
        &mut self,
        id: ObjectId,
        object: &mut Object,
        data: Option<Vec<u8>>,
    ) -> Option<Vec<u8>> {
        let metadata = matches!(object, Object::Dictionary(d)
            if d.get("Type").and_then(Object::as_name).is_some_and(|t| t.as_bytes() == b"Metadata"));
        self.strings(id, object);
        if metadata && !self.encrypt_metadata {
            return data;
        }
        data.map(|data| self.encrypt(id, &data))
    }

    fn strings(&mut self, id: ObjectId, object: &mut Object) {
        match object {
            Object::String(string) => {
                let encrypted = self.encrypt(id, string.as_bytes());
                string.set_bytes(encrypted);
            }
            Object::Array(items) => items.iter_mut().for_each(|item| self.strings(id, item)),
            Object::Dictionary(dictionary) => {
                // The signature of a signature dictionary is never encrypted
                // (section 7.6.2).
                let signature = dictionary.contains_key("ByteRange");
                for (name, value) in dictionary.iter_mut() {
                    if !signature || name.as_bytes() != b"Contents" {
                        self.strings(id, value);
                    }
                }
            }
            Object::Stream(stream) => {
                for value in stream.dictionary_mut().values_mut() {
                    self.strings(id, value);
                }
            }
            _ => {}
        }
    }
}

// `/P`: what is allowed, with the bits the standard fixes: 7 and 8 set, and 13
// to 32 set.
fn permission_flags(encryption: &Encryption<'_>) -> u32 {
    encryption.permissions | 0xFFFF_F0C0
}

fn string(bytes: Vec<u8>) -> Object {
    Object::String(PdfString::new(bytes, StringFormat::Hexadecimal))
}

// The crypt filter of versions 4 and 5, for streams and strings alike.
fn crypt_filters(dictionary: &mut Dictionary, method: &str, key_length: i64) {
    let mut filter = Dictionary::new();
    filter.insert(Name::from("AuthEvent"), Object::Name(Name::from("DocOpen")));
    filter.insert(Name::from("CFM"), Object::Name(Name::from(method)));
    filter.insert(Name::from("Length"), Object::Integer(key_length));
    let mut filters = Dictionary::new();
    filters.insert(Name::from("StdCF"), Object::Dictionary(filter));
    dictionary.insert(Name::from("CF"), Object::Dictionary(filters));
    dictionary.insert(Name::from("StmF"), Object::Name(Name::from("StdCF")));
    dictionary.insert(Name::from("StrF"), Object::Name(Name::from("StdCF")));
}
