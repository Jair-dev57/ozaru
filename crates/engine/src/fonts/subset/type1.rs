//! Subsetting Type 1 fonts (Adobe Type 1 Font Format): the entries of the
//! glyphs left out are taken out of `/CharStrings`, in the eexec encrypted
//! part, which is encrypted again.

use std::cell::RefCell;
use std::collections::BTreeSet;

use crate::fonts::BaseEncoding;
use crate::fonts::outline::Type1;
use crate::fonts::outline::type1_parts::{EEXEC_KEY, decrypt, find, int, strip_pfb, token};

/// A Type 1 font subset, and the lengths of its clear text, encrypted and
/// trailing parts, for `/Length1`, `/Length2` and `/Length3`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Type1Subset {
    pub data: Vec<u8>,
    pub lengths: [usize; 3],
}

fn encrypt(plain: &[u8], key: u16) -> Vec<u8> {
    let mut r = key;
    plain
        .iter()
        .map(|&byte| {
            let cipher = byte ^ (r >> 8) as u8;
            r = u16::from(cipher)
                .wrapping_add(r)
                .wrapping_mul(52845)
                .wrapping_add(22719);
            cipher
        })
        .collect()
}

fn standard_name(code: u8) -> Option<&'static str> {
    BaseEncoding::Standard.glyph_name(code)
}

/// `data`, a Type 1 font, with only the glyphs named in `keep`, those
/// accented characters among them are made of, and `.notdef`. `None` if the
/// font can't be read, nothing would be left out, or the glyphs kept wouldn't
/// come out the same.
pub(crate) fn subset_type1(data: &[u8], keep: &BTreeSet<Vec<u8>>) -> Option<Type1Subset> {
    let data = strip_pfb(data);
    let font = Type1::parse(&data)?;
    let mut kept: BTreeSet<Vec<u8>> = keep
        .iter()
        .filter(|name| font.has_glyph(name))
        .cloned()
        .collect();
    kept.insert(b".notdef".to_vec());
    let parts = RefCell::new(Vec::new());
    let recording = |code: u8| {
        let name = standard_name(code);
        if let Some(name) = name {
            parts.borrow_mut().push(name.as_bytes().to_vec());
        }
        name
    };
    for name in &kept {
        font.outline(name, &recording);
    }
    kept.extend(parts.into_inner());

    // The parts: clear text, encrypted, and the zeros and `cleartomark` after.
    let eexec = find(&data, b"eexec")?;
    let mut start = eexec + 5;
    while data
        .get(start)
        .is_some_and(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
    {
        start += 1;
    }
    // The zeros before `cleartomark` can't be told from the end of the
    // encrypted part by looking: decrypted, that part ends at `closefile`.
    let mark = data
        .windows(11)
        .rposition(|window| window == b"cleartomark");
    let encrypted = data.get(start..mark.unwrap_or(data.len()))?;
    let hex: Vec<u8>;
    let cipher = if encrypted.len() >= 4 && encrypted[..4].iter().all(u8::is_ascii_hexdigit) {
        hex = encrypted
            .iter()
            .filter_map(|&b| (b as char).to_digit(16).map(|d| d as u8))
            .collect::<Vec<u8>>()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|[high, low]| high << 4 | low)
            .collect();
        &hex[..]
    } else {
        encrypted
    };
    let mut plain = decrypt(cipher, EEXEC_KEY, 0);
    match plain.windows(9).rposition(|window| window == b"closefile") {
        Some(close) => {
            plain.truncate(close + 9);
            plain.push(b'\n');
        }
        None if mark.is_none() => {}
        None => return None,
    }
    let body = plain.get(4..)?;

    // The entries of `/CharStrings`: where each starts, and where they end.
    let mut entries: Vec<(usize, Vec<u8>)> = Vec::new();
    let mut entries_end = None;
    let mut in_chars = false;
    let mut i = 0;
    let mut history: [(&[u8], usize); 4] = [(b"", 0); 4];
    while let Some(t) = token(body, &mut i) {
        let at = t.as_ptr() as usize - body.as_ptr() as usize;
        if t == b"/CharStrings" {
            in_chars = true;
        } else if t == b"RD" || t == b"-|" {
            let length = usize::try_from(int(history[3].0)?).ok()?;
            if in_chars && history[2].0.first() == Some(&b'/') {
                entries.push((history[2].1, history[2].0[1..].to_vec()));
            }
            i = i.checked_add(1 + length)?;
            if i > body.len() {
                return None;
            }
        } else if in_chars && t == b"end" && !entries.is_empty() {
            entries_end = Some(at);
            break;
        }
        history = [history[1], history[2], history[3], (t, at)];
    }
    let entries_end = entries_end?;
    let first = entries.first()?.0;
    let mut new_body = body[..first].to_vec();
    let mut removed = 0;
    for (index, (from, name)) in entries.iter().enumerate() {
        let to = entries.get(index + 1).map_or(entries_end, |next| next.0);
        if kept.contains(name) {
            new_body.extend_from_slice(&body[*from..to]);
        } else {
            removed += 1;
        }
    }
    if removed == 0 {
        return None;
    }
    new_body.extend_from_slice(&body[entries_end..]);
    let mut new_plain = plain[..4].to_vec();
    new_plain.extend(new_body);
    let new_cipher = encrypt(&new_plain, EEXEC_KEY);

    let mut trailer = Vec::new();
    if let Some(mark) = mark {
        trailer.push(b'\n');
        for _ in 0..8 {
            trailer.extend_from_slice(&[b'0'; 64]);
            trailer.push(b'\n');
        }
        trailer.extend_from_slice(&data[mark..]);
    }
    let mut out = data[..start].to_vec();
    out.extend_from_slice(&new_cipher);
    out.extend_from_slice(&trailer);
    let lengths = [start, new_cipher.len(), trailer.len()];

    // The glyphs kept are drawn as they were.
    let subset = Type1::parse(&out)?;
    let same = kept
        .iter()
        .all(|name| font.outline(name, &standard_name) == subset.outline(name, &standard_name));
    same.then_some(Type1Subset { data: out, lengths })
}

#[cfg(test)]
mod tests {
    use super::*;

    // A small Type 1 font of three glyphs, with charstrings that draw
    // nothing but are told apart by their width.
    pub(crate) fn sample(hex: bool) -> Vec<u8> {
        let charstring = |width: u8| {
            // hsbw with 0 and `width`, then endchar, encrypted with lenIV 4.
            let plain = [0, 0, 0, 0, 139, 139 + width, 13, 14];
            encrypt(&plain, 4330)
        };
        let mut private = b"xxxx dup /Private 8 dict dup begin /lenIV 4 def /Subrs 0 array\n\
            2 index /CharStrings 3 dict dup begin\n"
            .to_vec();
        for (name, width) in [(".notdef", 0), ("A", 10), ("B", 20)] {
            let code = charstring(width);
            private.extend_from_slice(format!("/{name} {} RD ", code.len()).as_bytes());
            private.extend_from_slice(&code);
            private.extend_from_slice(b" ND\n");
        }
        private.extend_from_slice(b"end\nend\nmark currentfile closefile\n");
        let cipher = encrypt(&private, EEXEC_KEY);
        let mut font =
            b"%!PS-AdobeFont-1.0: Test\n/FontMatrix [0.001 0 0 0.001 0 0] readonly def\n\
            currentfile eexec\n"
                .to_vec();
        if hex {
            for byte in cipher {
                font.extend_from_slice(format!("{byte:02x}").as_bytes());
            }
        } else {
            font.extend(cipher);
        }
        font.extend_from_slice(b"\n");
        font.extend_from_slice(&[b'0'; 64]);
        font.extend_from_slice(b"\ncleartomark\n");
        font
    }

    #[test]
    fn glyphs_not_kept_leave_the_charstrings() {
        for hex in [false, true] {
            let font = sample(hex);
            let keep = BTreeSet::from([b"A".to_vec()]);
            let subset = subset_type1(&font, &keep).unwrap();
            let read = Type1::parse(&subset.data).unwrap();
            assert!(read.has_glyph(b"A") && read.has_glyph(b".notdef"));
            assert!(!read.has_glyph(b"B"));
            assert_eq!(subset.lengths.iter().sum::<usize>(), subset.data.len());
            assert!(subset.data[..subset.lengths[0]].ends_with(b"eexec\n"));
            assert!(subset.data.ends_with(b"cleartomark\n"));
        }
    }

    #[test]
    fn nothing_comes_out_when_every_glyph_is_kept() {
        let keep = BTreeSet::from([b"A".to_vec(), b"B".to_vec()]);
        assert!(subset_type1(&sample(false), &keep).is_none());
        assert!(subset_type1(b"not a font", &keep).is_none());
    }
}
