//! Making a saved document smaller: see [`Editor::save_with_options`].
//!
//! [`Editor::save_with_options`]: super::Editor::save_with_options

use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use super::Loaded;
use crate::base::deadline;
use crate::base::{DiagnosticKind, Diagnostics, Error, ErrorKind, Limits};
use crate::filters::{ImageFilter, decode_data, decode_image_data, deflate_zlib_parallel};
use crate::syntax::{Dictionary, Name, Object, ObjectId};
use crate::writer::compress::{SaveOptions, SaveReport};
use crate::writer::serialize::write_object;

// Flate at zlib's default level: level 9 makes the streams of image-heavy files
// about 3 % smaller and takes five times as long.
const LEVEL: u8 = 6;

// The filters for text, which any stream can have and are decoded without
// loss.
const TEXT_FILTERS: [&[u8]; 5] = [
    b"FlateDecode",
    b"LZWDecode",
    b"RunLengthDecode",
    b"ASCIIHexDecode",
    b"ASCII85Decode",
];

// The entries of `/DecodeParms` that belong to a predictor, the same for Flate
// and LZW (ISO 32000-2, section 7.4.4.4).
const PREDICTOR_ENTRIES: [&str; 4] = ["Predictor", "Colors", "BitsPerComponent", "Columns"];

// How many times duplicates are looked for again: objects that point at
// duplicates are the same only once those are merged, one level of the
// document at a time.
const MAX_ROUNDS: usize = 32;

// What a stream can decode to while every core recompresses one. A larger one
// is left for after, alone, so that their memory doesn't add up.
const SHARED_DECODED: usize = 32 << 20;

// A stream that decodes to more than the limit it was given.
struct TooLarge;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Change {
    Compressed,
    Recompressed,
}

/// Compresses the streams of `objects` as `options` say, on every core, and
/// counts them in `report`.
/// The streams at `pending` have no filter yet and are compressed whatever
/// the options say; they aren't counted. Those at `finished` are as small as
/// the editor could make them, and are left as they are.
pub(super) fn compress_streams(
    objects: &mut [Loaded],
    options: &SaveOptions,
    (pending, finished): (&HashSet<usize>, &HashSet<usize>),
    limits: Limits,
    report: &mut SaveReport,
) {
    if !options.compress && !options.recompress && pending.is_empty() {
        return;
    }
    // The largest first, so that none is left for one core at the end.
    let mut order: Vec<usize> = (0..objects.len())
        .filter(|&index| objects[index].1.is_some())
        .filter(|index| options.compress || options.recompress || pending.contains(index))
        .filter(|index| !finished.contains(index))
        .collect();
    order.sort_by_key(|&index| {
        std::cmp::Reverse(objects[index].1.as_ref().map_or(0, |data| data.len()))
    });
    let next = AtomicUsize::new(0);
    let threads = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(order.len().max(1));
    let shared: &[Loaded] = objects;
    let small = Limits {
        max_decoded_length: limits.max_decoded_length.min(SHARED_DECODED),
        ..limits
    };
    let attempt = |index: usize, limits: Limits| {
        let (Object::Dictionary(dictionary), Some(data)) = &shared[index] else {
            return Ok(None);
        };
        let forced;
        let options = if pending.contains(&index) {
            forced = SaveOptions {
                compress: true,
                ..*options
            };
            &forced
        } else {
            options
        };
        smaller_stream(dictionary, data, options, limits)
    };
    let deadline = deadline::current();
    let (mut results, large): (Vec<_>, Vec<usize>) = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                scope.spawn(|| {
                    let mut done = Vec::new();
                    let mut large = Vec::new();
                    while let Some(&index) = order.get(next.fetch_add(1, Ordering::Relaxed)) {
                        // The others stop too, and `run` says the time is over.
                        if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                            break;
                        }
                        match attempt(index, small) {
                            Ok(Some((dictionary, data, change))) => {
                                done.push((index, dictionary, data, change));
                            }
                            Ok(None) => {}
                            Err(TooLarge) => large.push(index),
                        }
                    }
                    (done, large)
                })
            })
            .collect();
        let mut results = Vec::new();
        let mut large = Vec::new();
        for worker in workers {
            let (done, left) = worker.join().unwrap_or_default();
            results.extend(done);
            large.extend(left);
        }
        (results, large)
    });
    for index in large {
        deadline::check();
        // Data that grows more than that is as small as it needs to be.
        let size = shared[index].1.as_ref().map_or(0, |data| data.len());
        let alone = Limits {
            max_decoded_length: limits
                .max_decoded_length
                .min(size.saturating_mul(100).saturating_add(SHARED_DECODED)),
            ..limits
        };
        if let Ok(Some((dictionary, data, change))) = attempt(index, alone) {
            results.push((index, dictionary, data, change));
        }
    }
    for (index, dictionary, data, change) in results {
        objects[index] = (Object::Dictionary(dictionary), Some(Arc::new(data)));
        if pending.contains(&index) {
            continue;
        }
        match change {
            Change::Compressed => report.compressed += 1,
            Change::Recompressed => report.recompressed += 1,
        }
    }
}

// The stream with `dictionary` and `data` (encoded by its filters) written
// smaller, with its new dictionary, or `None` if it can't be.
fn smaller_stream(
    dictionary: &Dictionary,
    data: &[u8],
    options: &SaveOptions,
    limits: Limits,
) -> Result<Option<(Dictionary, Vec<u8>, Change)>, TooLarge> {
    let kind = dictionary.get("Type").and_then(Object::as_name);
    // Metadata stays readable as it is, and data in another file is not
    // this file's to change.
    if kind.is_some_and(|kind| kind.as_bytes() == b"Metadata") || dictionary.contains_key("F") {
        return Ok(None);
    }
    let filters = one_or_many(dictionary.get("Filter"));
    if filters.is_empty() {
        if !options.compress || data.is_empty() {
            return Ok(None);
        }
        let compressed = deflate_zlib_parallel(data, LEVEL);
        if compressed.len() >= data.len() {
            return Ok(None);
        }
        let mut dictionary = dictionary.clone();
        dictionary.remove("DecodeParms");
        dictionary.insert(
            Name::from("Filter"),
            Object::Name(Name::from("FlateDecode")),
        );
        return Ok(Some((dictionary, compressed, Change::Compressed)));
    }
    if !options.recompress {
        return Ok(None);
    }
    let names: Option<Vec<&[u8]>> = filters
        .iter()
        .map(|filter| filter.as_name().map(Name::as_bytes))
        .collect();
    let Some(names) = names else {
        return Ok(None);
    };
    let text_only = names.iter().all(|name| TEXT_FILTERS.contains(name));
    let best = if text_only {
        recompressed_text(dictionary, data, limits)
    } else {
        without_text_filters(dictionary, data, limits)
    }?;
    Ok(best
        .filter(|best| best.1.len() < data.len())
        .map(|best| (best.0, best.1, Change::Recompressed)))
}

// A stream with only text filters, decoded and compressed again with Flate.
// If its last filter has a predictor, the predicted data is compressed with
// the same predictor too, and the smaller of the two is kept.
fn recompressed_text(
    dictionary: &Dictionary,
    data: &[u8],
    limits: Limits,
) -> Result<Option<(Dictionary, Vec<u8>)>, TooLarge> {
    let decoded = match decode_data(dictionary, data, 0, limits) {
        Ok(decoded) => decoded,
        Err(error) => return too_large(&error),
    };
    if !complete(&decoded.diagnostics) {
        return Ok(None);
    }
    let mut plain = dictionary.clone();
    plain.remove("DecodeParms");
    plain.insert(
        Name::from("Filter"),
        Object::Name(Name::from("FlateDecode")),
    );
    let mut best = (plain, deflate_zlib_parallel(&decoded.data, LEVEL));

    let filters = one_or_many(dictionary.get("Filter"));
    let parameters = one_or_many(dictionary.get("DecodeParms"));
    let predictor = parameters
        .get(filters.len() - 1)
        .and_then(Object::as_dictionary)
        .filter(|last| {
            last.get("Predictor")
                .and_then(Object::as_integer)
                .is_some_and(|predictor| predictor > 1)
        });
    if let Some(last) = predictor {
        // The data before the last filter's predictor is undone.
        let mut without = dictionary.clone();
        let mut kept = Dictionary::new();
        for key in PREDICTOR_ENTRIES {
            if let Some(value) = last.get(key) {
                kept.insert(Name::from(key), value.clone());
            }
        }
        let mut stripped = last.clone();
        stripped.remove("Predictor");
        let mut all = parameters.to_vec();
        if let Some(slot) = all.last_mut() {
            *slot = Object::Dictionary(stripped);
        }
        without.insert(Name::from("DecodeParms"), Object::Array(all));
        if let Ok(predicted) = decode_data(&without, data, 0, limits)
            && complete(&predicted.diagnostics)
        {
            let compressed = deflate_zlib_parallel(&predicted.data, LEVEL);
            if compressed.len() < best.1.len() {
                let mut with = dictionary.clone();
                with.insert(
                    Name::from("Filter"),
                    Object::Name(Name::from("FlateDecode")),
                );
                with.insert(Name::from("DecodeParms"), Object::Dictionary(kept));
                best = (with, compressed);
            }
        }
    }
    Ok(Some(best))
}

// An image whose data is in JPEG, JPEG 2000, JBIG2 or fax under other filters,
// with those filters decoded: the image filter alone stays.
fn without_text_filters(
    dictionary: &Dictionary,
    data: &[u8],
    limits: Limits,
) -> Result<Option<(Dictionary, Vec<u8>)>, TooLarge> {
    if one_or_many(dictionary.get("Filter")).len() < 2 {
        return Ok(None);
    }
    let (decoded, encoding) = match decode_image_data(dictionary, data, 0, limits) {
        Ok(decoded) => decoded,
        Err(error) => return too_large(&error),
    };
    let Some(encoding) = encoding else {
        return Ok(None);
    };
    if !complete(&decoded.diagnostics) {
        return Ok(None);
    }
    let name = match encoding.filter {
        ImageFilter::Dct => "DCTDecode",
        ImageFilter::Jpx => "JPXDecode",
        ImageFilter::CcittFax => "CCITTFaxDecode",
        ImageFilter::Jbig2 => "JBIG2Decode",
    };
    let mut dictionary = dictionary.clone();
    dictionary.insert(Name::from("Filter"), Object::Name(Name::from(name)));
    match encoding.parameters {
        Some(parameters) => {
            dictionary.insert(Name::from("DecodeParms"), Object::Dictionary(parameters));
        }
        None => {
            dictionary.remove("DecodeParms");
        }
    }
    Ok(Some((dictionary, decoded.data)))
}

// Nothing to write, or the stream to try again with more room.
fn too_large<T>(error: &Error) -> Result<Option<T>, TooLarge> {
    match error.kind() {
        ErrorKind::LimitExceeded(_) => Err(TooLarge),
        _ => Ok(None),
    }
}

/// For each of `objects`, numbered from 1 in that order, the index of the one
/// written in its place: itself, or an earlier one that is the same, byte for
/// byte, once the duplicates it points at are merged too.
pub(super) fn duplicates(objects: &[Loaded]) -> Vec<usize> {
    let mergeable: Vec<bool> = objects
        .iter()
        .map(|(object, _)| can_merge(object))
        .collect();
    let mut kept: Vec<usize> = (0..objects.len()).collect();
    for _ in 0..MAX_ROUNDS {
        let mut seen: HashMap<Vec<u8>, Vec<usize>> = HashMap::new();
        let mut changed = false;
        for index in 0..objects.len() {
            if kept[index] != index || !mergeable[index] {
                continue;
            }
            let (object, data) = &objects[index];
            let mut object = object.clone();
            point_at_kept(&mut object, &kept);
            let mut key = Vec::new();
            write_object(&mut key, &object);
            if let Some(data) = data {
                let mut hasher = DefaultHasher::new();
                data.hash(&mut hasher);
                key.extend_from_slice(b"\0stream");
                key.extend_from_slice(&hasher.finish().to_le_bytes());
            }
            let same = seen.entry(key).or_default();
            let found = same
                .iter()
                .copied()
                .find(|&other| objects[other].1.as_deref() == data.as_deref());
            match found {
                Some(other) => {
                    kept[index] = other;
                    changed = true;
                }
                None => same.push(index),
            }
        }
        // Each points at the one finally kept.
        for index in 0..kept.len() {
            kept[index] = kept_of(&kept, index);
        }
        if !changed {
            break;
        }
    }
    kept
}

// The index finally kept for `index`.
fn kept_of(kept: &[usize], mut index: usize) -> usize {
    while kept[index] != index {
        index = kept[index];
    }
    index
}

// The references of `object`, numbered from 1, pointed at the objects kept.
fn point_at_kept(object: &mut Object, kept: &[usize]) {
    match object {
        Object::Reference(id) => {
            let index = (id.number as usize).wrapping_sub(1);
            if index < kept.len() {
                let number = u32::try_from(kept_of(kept, index) + 1).unwrap_or(u32::MAX);
                *id = ObjectId::new(number, 0);
            }
        }
        Object::Array(items) => items.iter_mut().for_each(|item| point_at_kept(item, kept)),
        Object::Dictionary(dictionary) => dictionary
            .values_mut()
            .for_each(|value| point_at_kept(value, kept)),
        _ => {}
    }
}

// The kinds of dictionary that have a place of their own in the document:
// two of them that are the same are still two.
const OWN_PLACE: [&[u8]; 8] = [
    b"Catalog",
    b"Pages",
    b"Page",
    b"Annot",
    b"StructTreeRoot",
    b"StructElem",
    b"OCG",
    b"Sig",
];

// Whether `object` can be written once for others that are the same.
fn can_merge(object: &Object) -> bool {
    let Object::Dictionary(dictionary) = object else {
        return true;
    };
    let own = dictionary
        .get("Type")
        .and_then(Object::as_name)
        .is_some_and(|kind| OWN_PLACE.contains(&kind.as_bytes()));
    // Children of a tree (fields, bookmarks, structure) and annotations name
    // their parent or page.
    !own && !["Parent", "P", "FT", "T", "Kids"]
        .iter()
        .any(|key| dictionary.contains_key(key))
}

// Whether data decoded with `diagnostics` is all there: a missing end marker
// or zlib header loses nothing, damage does.
pub(super) fn complete(diagnostics: &Diagnostics) -> bool {
    diagnostics.iter().all(|diagnostic| {
        matches!(
            diagnostic.kind(),
            DiagnosticKind::MissingEndOfDataMarker | DiagnosticKind::MissingZlibHeader
        )
    })
}

fn one_or_many(value: Option<&Object>) -> &[Object] {
    match value {
        None => &[],
        Some(Object::Array(items)) => items,
        Some(value) => std::slice::from_ref(value),
    }
}
