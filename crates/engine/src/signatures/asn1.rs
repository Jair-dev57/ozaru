//! Reading ASN.1 in its DER and BER encodings (ITU-T X.690), as certificates and
//! signatures are written: only what they use.
//!
//! Nothing is trusted: a value that doesn't fit where it says, or is nested too
//! deeply, is `None`.

use crate::document::Date;

pub(crate) const BOOLEAN: u8 = 0x01;
pub(crate) const INTEGER: u8 = 0x02;
pub(crate) const OID: u8 = 0x06;
pub(crate) const SEQUENCE: u8 = 0x30;
pub(crate) const SET: u8 = 0x31;

/// The tag of the constructed context-specific value `[number]`.
pub(crate) const fn context(number: u8) -> u8 {
    0xA0 | number
}

// The deepest values nested inside values with lengths left open.
const MAX_DEPTH: usize = 32;

/// One value: its tag, what it holds and all its bytes.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Value<'a> {
    pub tag: u8,
    pub content: &'a [u8],
    pub raw: &'a [u8],
}

/// The value at the start of `data`, and what follows it. Tags of more than one
/// byte, which certificates don't use, are `None`.
pub(crate) fn read(data: &[u8]) -> Option<(Value<'_>, &[u8])> {
    read_at(data, 0)
}

fn read_at(data: &[u8], depth: usize) -> Option<(Value<'_>, &[u8])> {
    let (&tag, rest) = data.split_first()?;
    if tag & 0x1F == 0x1F || tag == 0 {
        return None;
    }
    let (&first, mut rest) = rest.split_first()?;
    let (content, after) = match first {
        0..=0x7F => rest.split_at_checked(usize::from(first))?,
        // A length left open (BER): the values inside, then two zeros.
        0x80 => {
            if tag & 0x20 == 0 || depth >= MAX_DEPTH {
                return None;
            }
            let start = rest;
            while !rest.starts_with(&[0, 0]) {
                rest = read_at(rest, depth + 1)?.1;
            }
            (&start[..start.len() - rest.len()], &rest[2..])
        }
        _ => {
            let (digits, rest) = rest.split_at_checked(usize::from(first & 0x7F))?;
            let length = digits.iter().try_fold(0usize, |length, &digit| {
                length.checked_mul(256)?.checked_add(usize::from(digit))
            })?;
            rest.split_at_checked(length)?
        }
    };
    let raw = &data[..data.len() - after.len()];
    Some((Value { tag, content, raw }, after))
}

impl<'a> Value<'a> {
    /// The values a constructed one holds, up to the first that can't be read.
    pub fn children(&self) -> Children<'a> {
        Children {
            rest: if self.tag & 0x20 != 0 {
                self.content
            } else {
                &[]
            },
        }
    }

    /// The bytes of an octet string, which BER may cut into pieces.
    pub fn octets(&self) -> Vec<u8> {
        if self.tag & 0x20 == 0 {
            return self.content.to_vec();
        }
        let mut bytes = Vec::new();
        let mut pending: Vec<Children<'a>> = vec![self.children()];
        while let Some(children) = pending.last_mut() {
            match children.next() {
                Some(child) if child.tag & 0x20 == 0 => bytes.extend_from_slice(child.content),
                Some(child) if pending.len() < MAX_DEPTH => pending.push(child.children()),
                Some(_) => {}
                None => {
                    pending.pop();
                }
            }
        }
        bytes
    }

    /// An object identifier as its numbers joined by dots.
    pub fn oid(&self) -> Option<String> {
        if self.tag != OID || self.content.is_empty() || self.content.len() > 64 {
            return None;
        }
        let mut numbers: Vec<u64> = Vec::new();
        let mut value = 0u64;
        for &byte in self.content {
            value = value.checked_mul(128)? | u64::from(byte & 0x7F);
            if byte & 0x80 == 0 {
                if numbers.is_empty() {
                    let first = (value / 40).min(2);
                    numbers.extend([first, value - first * 40]);
                } else {
                    numbers.push(value);
                }
                value = 0;
            }
        }
        let numbers: Vec<String> = numbers.iter().map(u64::to_string).collect();
        (!numbers.is_empty()).then(|| numbers.join("."))
    }

    /// The text of one of the string types.
    pub fn text(&self) -> Option<String> {
        let content = self.content;
        Some(match self.tag {
            // UTF8String, and the types that are ASCII.
            0x0C | 0x12 | 0x13 | 0x16 | 0x1A => String::from_utf8_lossy(content).into_owned(),
            // TeletexString, read as Latin-1, which is what is written in it.
            0x14 => content.iter().map(|&byte| char::from(byte)).collect(),
            // UniversalString: UTF-32.
            0x1C => content
                .as_chunks::<4>()
                .0
                .iter()
                .map(|&c| u32::from_be_bytes(c))
                .map(|c| char::from_u32(c).unwrap_or(char::REPLACEMENT_CHARACTER))
                .collect(),
            // BMPString: UTF-16.
            0x1E => char::decode_utf16(
                content
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|&c| u16::from_be_bytes(c)),
            )
            .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect(),
            _ => return None,
        })
    }

    /// A UTCTime or GeneralizedTime, in UTC.
    pub fn time(&self) -> Option<Date> {
        let text = std::str::from_utf8(self.content).ok()?;
        let text = text.strip_suffix('Z')?;
        // A fraction of a second is dropped.
        let text = text.split('.').next()?;
        if !text.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        let full = match (self.tag, text.len()) {
            // UTCTime has two digits for the year: 1950 to 2049.
            (0x17, 10 | 12) => {
                let century = if &text[..2] < "50" { "20" } else { "19" };
                format!("{century}{text}")
            }
            (0x18, 10 | 12 | 14) => text.to_string(),
            _ => return None,
        };
        crate::document::parse_date(&format!("{full}Z"))
    }
}

/// The values inside a constructed one.
pub(crate) struct Children<'a> {
    rest: &'a [u8],
}

impl<'a> Iterator for Children<'a> {
    type Item = Value<'a>;

    fn next(&mut self) -> Option<Value<'a>> {
        let (value, rest) = read(self.rest)?;
        self.rest = rest;
        Some(value)
    }
}
