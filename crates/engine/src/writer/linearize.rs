//! Linearized files, for fast web view (ISO 32000-2, Annex F): the first
//! page can be shown before the rest of the file has arrived.
//!
//! The file is laid out as the standard says, in parts: the linearization
//! dictionary and the cross-reference section of the first page, the
//! catalog and what opening the document needs, the hint stream, the
//! objects of the first page, those of each other page in order, the
//! objects pages share, everything else, and the main cross-reference
//! table. The hint tables are written as qpdf writes them, so that its
//! checker finds nothing to say.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Write as _;
use std::sync::Arc;

use super::serialize::{write_dictionary, write_indirect};
use crate::filters::deflate_zlib;
use crate::syntax::{Dictionary, Name, Object, ObjectId};

// Catalog entries a reader needs to open the document, before any page.
const INHERITED: [&str; 4] = ["Resources", "MediaBox", "CropBox", "Rotate"];

const OPEN_DOCUMENT: [&str; 5] = [
    "ViewerPreferences",
    "PageMode",
    "Threads",
    "OpenAction",
    "AcroForm",
];

// The width the numbers of the linearization dictionary are padded to, so
// that its length is known before they are.
const PADDED: usize = 10;

/// Writes `objects`, where object `n` is at index `n - 1`, as a linearized
/// file with a classic cross-reference table. `root` and `info` are the
/// numbers of the catalog and the information dictionary, and `id` the file
/// identifier. `None` if the document has no pages to put first.
pub(crate) fn linearize(
    objects: &[(Object, Option<Arc<Vec<u8>>>)],
    root: u32,
    info: Option<u32>,
    id: Object,
    version: &str,
) -> Option<Vec<u8>> {
    let objects = &with_inherited(objects, root);
    let count = objects.len();
    let get = |number: u32| -> Option<&Object> {
        let index = usize::try_from(number).ok()?.checked_sub(1)?;
        objects.get(index).map(|(object, _)| object)
    };
    let (pages, tree) = page_order(&get, root);
    if pages.is_empty() {
        return None;
    }
    let is_page = |number: u32| tree.contains(&number) || get(number).is_some_and(is_page_node);

    // What each page uses, and what opening the document does.
    let reached = |start: u32, first_keys: Option<&[&str]>| -> Vec<u32> {
        let mut order = vec![start];
        let mut seen = HashSet::from([start]);
        let mut queue = VecDeque::from([start]);
        while let Some(number) = queue.pop_front() {
            let Some(object) = get(number) else {
                continue;
            };
            let mut found = Vec::new();
            match (number == start, first_keys) {
                (true, Some(keys)) => {
                    if let Some(dictionary) = dictionary_of(object) {
                        for key in keys {
                            if let Some(value) = dictionary.get(key) {
                                references(value, &mut found);
                            }
                        }
                    }
                }
                _ => children(object, is_page(number), &mut found),
            }
            for next in found {
                if is_page(next) || !seen.insert(next) || get(next).is_none() {
                    continue;
                }
                order.push(next);
                queue.push_back(next);
            }
        }
        order
    };
    let uses: Vec<Vec<u32>> = pages.iter().map(|&page| reached(page, None)).collect();
    let mut users: HashMap<u32, Vec<usize>> = HashMap::new();
    for (index, used) in uses.iter().enumerate() {
        for &number in used {
            users.entry(number).or_default().push(index);
        }
    }
    let keys: Vec<&str> = OPEN_DOCUMENT.to_vec();
    let outlines_open = get(root)
        .and_then(dictionary_of)
        .and_then(|catalog| catalog.get("PageMode"))
        .and_then(Object::as_name)
        .is_some_and(|mode| mode.as_bytes() == b"UseOutlines");
    // What opening the document needs comes first, even what pages use too,
    // as qpdf has it.
    let open: Vec<u32> = reached(root, Some(&keys));

    // The parts, in the order they are written.
    let mut placed: HashSet<u32> = open.iter().copied().collect();
    let mut first: Vec<u32> = uses[0]
        .iter()
        .copied()
        .filter(|number| placed.insert(*number))
        .collect();
    // The bookmarks, together: after the first page if opening the document
    // shows them, else at the start of what is left.
    let outline_root = get(root)
        .and_then(dictionary_of)
        .and_then(|catalog| catalog.get("Outlines"))
        .and_then(Object::as_reference)
        .map(|id| id.number)
        .filter(|number| get(*number).is_some() && !is_page(*number));
    let outline_objects: Vec<u32> = outline_root
        .map(|start| reached(start, None))
        .unwrap_or_default()
        .into_iter()
        .filter(|number| !users.contains_key(number))
        .collect();
    if outlines_open {
        first.extend(
            outline_objects
                .iter()
                .copied()
                .filter(|number| placed.insert(*number)),
        );
    }
    let mut groups: Vec<Vec<u32>> = Vec::new();
    for used in &uses[1..] {
        let group: Vec<u32> = used
            .iter()
            .copied()
            .filter(|number| users[number].len() == 1 && placed.insert(*number))
            .collect();
        groups.push(group);
    }
    let mut shared: Vec<u32> = Vec::new();
    for used in &uses[1..] {
        shared.extend(used.iter().copied().filter(|number| placed.insert(*number)));
    }
    let mut rest: Vec<u32> = outline_objects
        .iter()
        .copied()
        .filter(|number| placed.insert(*number))
        .collect();
    rest.extend((1..=count as u32).filter(|number| placed.insert(*number)));

    // New numbers: the main section first, then the first page's section,
    // which starts with the linearization dictionary.
    let mut numbers: HashMap<u32, u32> = HashMap::new();
    let main: Vec<u32> = groups
        .iter()
        .flatten()
        .chain(&shared)
        .chain(&rest)
        .copied()
        .collect();
    for (index, &number) in main.iter().enumerate() {
        numbers.insert(number, index as u32 + 1);
    }
    let main_count = main.len() as u32;
    let linearization = main_count + 1;
    for (index, &number) in open.iter().enumerate() {
        numbers.insert(number, linearization + 1 + index as u32);
    }
    let hint = linearization + 1 + open.len() as u32;
    for (index, &number) in first.iter().enumerate() {
        numbers.insert(number, hint + 1 + index as u32);
    }
    let size = hint + 1 + first.len() as u32;

    // Every object written out, renumbered.
    let mut bytes: HashMap<u32, Vec<u8>> = HashMap::new();
    for (index, (object, data)) in objects.iter().enumerate() {
        let old = index as u32 + 1;
        let Some(&new) = numbers.get(&old) else {
            continue;
        };
        let mut object = object.clone();
        renumber(&mut object, &numbers);
        let mut out = Vec::new();
        write_indirect(
            &mut out,
            ObjectId::new(new, 0),
            &object,
            data.as_deref().map(Vec::as_slice),
        );
        bytes.insert(old, out);
    }
    let length = |numbers: &[u32]| -> usize { numbers.iter().map(|n| bytes[n].len()).sum() };

    // The first part, whose length doesn't depend on the numbers it holds.
    let mut trailer = Dictionary::new();
    trailer.insert(Name::from("Size"), Object::Integer(i64::from(size)));
    trailer.insert(
        Name::from("Root"),
        Object::Reference(ObjectId::new(numbers[&root], 0)),
    );
    if let Some(info) = info.and_then(|info| numbers.get(&info)) {
        trailer.insert(
            Name::from("Info"),
            Object::Reference(ObjectId::new(*info, 0)),
        );
    }
    trailer.insert(Name::from("ID"), id.clone());
    let header = {
        let mut out = Vec::new();
        let _ = writeln!(out, "%PDF-{version}");
        out.extend_from_slice(b"%\xE2\xE3\xCF\xD3\n");
        out
    };
    let parameters = |values: &Parameters| -> Vec<u8> {
        let mut out = Vec::new();
        let _ = write!(
            out,
            "{linearization} 0 obj\n<< /Linearized 1 /L {:<w$} /H [ {:<w$} {:<w$} ] /O {} /E {:<w$} /N {} /T {:<w$} >>\nendobj\n",
            values.length,
            values.hint_offset,
            values.hint_length,
            numbers[&pages[0]],
            values.first_end,
            pages.len(),
            values.main_entry,
            w = PADDED,
        );
        out
    };
    let first_section = |offsets: &[usize], previous: usize| -> Vec<u8> {
        let mut out = Vec::new();
        let _ = write!(out, "xref\n{linearization} {}\n", size - linearization);
        for offset in offsets {
            let _ = write!(out, "{offset:010} 00000 n\r\n");
        }
        out.extend_from_slice(b"trailer\n");
        let mut dictionary = Vec::new();
        write_dictionary(&mut dictionary, &trailer);
        let _ = write!(out, "<< /Prev {previous:<w$} ", w = PADDED);
        out.extend_from_slice(&dictionary[2..]);
        out.extend_from_slice(b"\nstartxref\n0\n%%EOF\n");
        out
    };
    let start = header.len()
        + parameters(&Parameters::default()).len()
        + first_section(&vec![0; (size - linearization) as usize], 0).len();

    // Where each object goes, as if there were no hint stream: the hint
    // tables count so (section F.4).
    let mut at = start + length(&open);
    let hint_at = at;
    let mut offsets: HashMap<u32, usize> = HashMap::new();
    for &number in first.iter().chain(&main) {
        offsets.insert(number, at);
        at += bytes[&number].len();
    }
    let first_end = hint_at + length(&first);
    let shared_end = first_end + length(&groups.concat()) + length(&shared);
    let end_of = |list: &[u32], index: usize, end: usize| {
        list.get(index + 1).map_or(end, |next| offsets[next])
    };

    // The page offset hint table (section F.4.1).
    let shared_ids: HashMap<u32, usize> = first
        .iter()
        .chain(&shared)
        .enumerate()
        .map(|(index, &number)| (number, index))
        .collect();
    let first_page_at = *offsets.get(&pages[0])?;
    let mut page_objects = vec![first.len()];
    let mut page_lengths = vec![first_end - first_page_at];
    let mut page_shared: Vec<Vec<usize>> = vec![Vec::new()];
    let mut group_end = first_end;
    for (index, group) in groups.iter().enumerate() {
        let start = group.first().map_or(group_end, |number| offsets[number]);
        let end = start + length(group);
        page_objects.push(group.len());
        page_lengths.push(end - start);
        let mut ids: Vec<usize> = uses[index + 1]
            .iter()
            .filter(|number| !group.contains(number))
            .filter_map(|number| shared_ids.get(number).copied())
            .collect();
        ids.sort_unstable();
        page_shared.push(ids);
        group_end = end;
    }
    let mut hints = Bits::default();
    let least_objects = *page_objects.iter().min()?;
    let least_length = *page_lengths.iter().min()?;
    let object_bits = bits(page_objects.iter().max()? - least_objects);
    let length_bits = bits(page_lengths.iter().max()? - least_length);
    let shared_bits = bits(page_shared.iter().map(Vec::len).max()?);
    let total_shared = first.len() + shared.len();
    let id_bits = bits(total_shared.saturating_sub(1));
    for (value, width) in [
        (least_objects, 32),
        (first_page_at, 32),
        (object_bits, 16),
        (least_length, 32),
        (length_bits, 16),
        (0, 32),
        (0, 16),
        (least_length, 32),
        (length_bits, 16),
        (shared_bits, 16),
        (id_bits, 16),
        (0, 16),
        (4, 16),
    ] {
        hints.put(value, width);
    }
    hints.items(
        page_objects
            .iter()
            .map(|n| (n - least_objects, object_bits)),
    );
    hints.items(page_lengths.iter().map(|n| (n - least_length, length_bits)));
    hints.items(page_shared.iter().map(|ids| (ids.len(), shared_bits)));
    hints.items(page_shared.iter().flatten().map(|&id| (id, id_bits)));
    // The numerators of where shared objects are needed, and where content
    // streams start, take no bits; content streams are as long as their
    // pages, as qpdf counts them.
    hints.items(page_lengths.iter().map(|n| (n - least_length, length_bits)));

    // The shared object hint table (section F.4.2): every object of the
    // first page, then the objects pages share.
    let shared_table = hints.bytes.len();
    let mut lengths: Vec<usize> = Vec::new();
    for (index, _) in first.iter().enumerate() {
        lengths.push(end_of(&first, index, first_end) - offsets[&first[index]]);
    }
    for (index, number) in shared.iter().enumerate() {
        lengths.push(end_of(&shared, index, shared_end) - offsets[number]);
    }
    let least_shared = lengths.iter().copied().min().unwrap_or(0);
    let shared_length_bits = bits(lengths.iter().max().map_or(0, |max| max - least_shared));
    let (first_shared, first_shared_at) = match shared.first() {
        Some(number) => (groups.concat().len() as u32 + 1, offsets[number]),
        None => (0, 0),
    };
    for (value, width) in [
        (first_shared as usize, 32),
        (first_shared_at, 32),
        (first.len(), 32),
        (total_shared, 32),
        (0, 16),
        (least_shared, 32),
        (shared_length_bits, 16),
    ] {
        hints.put(value, width);
    }
    hints.items(
        lengths
            .iter()
            .map(|n| (n - least_shared, shared_length_bits)),
    );
    hints.items(lengths.iter().map(|_| (0, 1)));

    // The outline hint table (section F.4.3), if there are bookmarks: where
    // their objects are, all together.
    let outline_table = hints.bytes.len();
    let outlines: Vec<u32> = outline_objects
        .iter()
        .copied()
        .filter(|number| first.contains(number) || rest.contains(number))
        .collect();
    let outlines_at = |number: &u32| -> usize {
        match offsets.get(number) {
            Some(&offset) => offset,
            None => {
                let index = open.iter().position(|n| n == number).unwrap_or(0);
                start + length(&open[..index])
            }
        }
    };
    if let Some(first_outline) = outlines.first() {
        for (value, width) in [
            (numbers[first_outline] as usize, 32),
            (outlines_at(first_outline), 32),
            (outlines.len(), 32),
            (length(&outlines), 32),
        ] {
            hints.put(value, width);
        }
    }

    let mut hint_dictionary = Dictionary::new();
    hint_dictionary.insert(Name::from("S"), Object::Integer(shared_table as i64));
    if !outlines.is_empty() {
        hint_dictionary.insert(Name::from("O"), Object::Integer(outline_table as i64));
    }
    hint_dictionary.insert(
        Name::from("Filter"),
        Object::Name(Name::from("FlateDecode")),
    );
    let hint_data = deflate_zlib(&hints.bytes, 6);
    let mut hint_object = Vec::new();
    write_indirect(
        &mut hint_object,
        ObjectId::new(hint, 0),
        &Object::Dictionary(hint_dictionary),
        Some(&hint_data),
    );

    // The real offsets: everything after the hint stream moves by its length.
    let shift = hint_object.len();
    let mut out = header;
    let mut first_offsets = Vec::new();
    let mut place = start;
    first_offsets.push(out.len());
    for &number in &open {
        first_offsets.push(place);
        place += bytes[&number].len();
    }
    first_offsets.push(hint_at);
    for number in &first {
        first_offsets.push(offsets[number] + shift);
    }
    let main_xref = at + shift;
    let main_header = format!("xref\n0 {}\n", main_count + 1);
    let mut main_section = main_header.clone().into_bytes();
    main_section.extend_from_slice(b"0000000000 65535 f\r\n");
    for number in &main {
        let _ = write!(main_section, "{:010} 00000 n\r\n", offsets[number] + shift);
    }
    let mut main_trailer = Dictionary::new();
    main_trailer.insert(
        Name::from("Size"),
        Object::Integer(i64::from(main_count + 1)),
    );
    main_trailer.insert(Name::from("ID"), id);
    main_section.extend_from_slice(b"trailer\n");
    write_dictionary(&mut main_section, &main_trailer);
    let first_xref = out.len() + parameters(&Parameters::default()).len();
    let _ = write!(main_section, "\nstartxref\n{first_xref}\n%%EOF\n");
    let total = main_xref + main_section.len();

    let values = Parameters {
        length: total,
        hint_offset: hint_at,
        hint_length: shift,
        first_end: first_end + shift,
        main_entry: main_xref + main_header.len() - 1,
    };
    out.extend(parameters(&values));
    out.extend(first_section(&first_offsets, main_xref));
    for number in &open {
        out.extend_from_slice(&bytes[number]);
    }
    out.extend(hint_object);
    for number in first.iter().chain(&main) {
        out.extend_from_slice(&bytes[number]);
    }
    out.extend(main_section);
    (out.len() == total).then_some(out)
}

// The numbers of the linearization dictionary.
#[derive(Debug, Default)]
struct Parameters {
    length: usize,
    hint_offset: usize,
    hint_length: usize,
    first_end: usize,
    main_entry: usize,
}

// How many bits `value` takes.
fn bits(value: usize) -> usize {
    (usize::BITS - value.leading_zeros()) as usize
}

// Hint table data: numbers of any width, most significant bit first.
#[derive(Debug, Default)]
struct Bits {
    bytes: Vec<u8>,
    used: usize,
}

impl Bits {
    fn put(&mut self, value: usize, width: usize) {
        for bit in (0..width).rev() {
            if self.used == 0 {
                self.bytes.push(0);
            }
            if value >> bit & 1 != 0 {
                *self.bytes.last_mut().expect("a byte was pushed") |= 0x80 >> self.used;
            }
            self.used = (self.used + 1) % 8;
        }
    }

    fn align(&mut self) {
        self.used = 0;
    }

    // One item of a table: a number for each entry, then the next byte.
    fn items(&mut self, values: impl Iterator<Item = (usize, usize)>) {
        for (value, width) in values {
            self.put(value, width);
        }
        self.align();
    }
}

// The pages in order, by walking the page tree from the catalog.
// The pages in order, and every node of the page tree, pages among them.
fn page_order<'o>(get: &dyn Fn(u32) -> Option<&'o Object>, root: u32) -> (Vec<u32>, HashSet<u32>) {
    let mut pages = Vec::new();
    let mut tree = HashSet::new();
    let Some(Object::Reference(tree_root)) = get(root)
        .and_then(dictionary_of)
        .and_then(|c| c.get("Pages"))
    else {
        return (pages, tree);
    };
    let mut stack = vec![tree_root.number];
    let mut seen = HashSet::new();
    while let Some(number) = stack.pop() {
        if !seen.insert(number) {
            continue;
        }
        let Some(node) = get(number).and_then(dictionary_of) else {
            continue;
        };
        tree.insert(number);
        match node.get("Kids").and_then(Object::as_array) {
            Some(kids) => {
                for kid in kids.iter().rev() {
                    if let Object::Reference(id) = kid {
                        stack.push(id.number);
                    }
                }
            }
            None => pages.push(number),
        }
    }
    (pages, tree)
}

fn dictionary_of(object: &Object) -> Option<&Dictionary> {
    match object {
        Object::Dictionary(dictionary) => Some(dictionary),
        Object::Stream(stream) => Some(stream.dictionary()),
        _ => None,
    }
}

// A page or a node of the page tree.
fn is_page_node(object: &Object) -> bool {
    dictionary_of(object)
        .and_then(|dictionary| dictionary.get("Type"))
        .and_then(Object::as_name)
        .is_some_and(|kind| matches!(kind.as_bytes(), b"Page" | b"Pages"))
}

// The objects `object` refers to, but not a page's parent nor its thumbnail,
// which is no part of the page (section F.3, part 9).
fn children(object: &Object, in_tree: bool, found: &mut Vec<u32>) {
    match dictionary_of(object) {
        Some(dictionary) if in_tree || is_page_node(object) => {
            for (key, value) in dictionary.iter() {
                if !matches!(key.as_bytes(), b"Parent" | b"Thumb") {
                    references(value, found);
                }
            }
        }
        _ => references(object, found),
    }
}

// `objects` with the attributes each page inherits (section 7.7.3.4)
// written on the page itself, as qpdf does: then what a page uses is all
// found from it. A value written directly in a node becomes an object of its
// own, which the pages share.
fn with_inherited(
    objects: &[(Object, Option<Arc<Vec<u8>>>)],
    root: u32,
) -> Vec<(Object, Option<Arc<Vec<u8>>>)> {
    let mut out = objects.to_vec();
    let get = |number: u32| -> Option<&Object> {
        let index = usize::try_from(number).ok()?.checked_sub(1)?;
        objects.get(index).map(|(object, _)| object)
    };
    let mut made: HashMap<(u32, &str), u32> = HashMap::new();
    for page in page_order(&get, root).0 {
        let Some(Object::Dictionary(dictionary)) = get(page) else {
            continue;
        };
        let mut missing: Vec<&str> = INHERITED
            .iter()
            .copied()
            .filter(|key| dictionary.get(key).is_none())
            .collect();
        let mut found = Vec::new();
        let mut parent = dictionary.get("Parent").and_then(Object::as_reference);
        let mut seen = HashSet::new();
        while let Some(id) = parent {
            if missing.is_empty() || !seen.insert(id.number) {
                break;
            }
            let Some(node) = get(id.number).and_then(dictionary_of) else {
                break;
            };
            // Only page tree nodes give attributes: a damaged /Parent may
            // point at anything, and readers don't inherit from it.
            let is_node = node
                .get("Type")
                .and_then(Object::as_name)
                .is_none_or(|kind| kind.as_bytes() == b"Pages");
            if !is_node {
                break;
            }
            missing.retain(|&key| match node.get(key) {
                Some(value) => {
                    let value = match value {
                        Object::Dictionary(_) | Object::Array(_) => {
                            let number = *made.entry((id.number, key)).or_insert_with(|| {
                                out.push((value.clone(), None));
                                out.len() as u32
                            });
                            Object::Reference(ObjectId::new(number, 0))
                        }
                        other => other.clone(),
                    };
                    found.push((Name::from(key), value));
                    false
                }
                None => true,
            });
            parent = node.get("Parent").and_then(Object::as_reference);
        }
        if let Some((Object::Dictionary(dictionary), _)) = out.get_mut(page as usize - 1) {
            for (key, value) in found {
                dictionary.insert(key, value);
            }
        }
    }
    out
}

fn references(object: &Object, found: &mut Vec<u32>) {
    match object {
        Object::Reference(id) => found.push(id.number),
        Object::Array(items) => items.iter().for_each(|item| references(item, found)),
        Object::Dictionary(dictionary) => {
            dictionary
                .iter()
                .for_each(|(_, value)| references(value, found));
        }
        Object::Stream(stream) => stream
            .dictionary()
            .iter()
            .for_each(|(_, value)| references(value, found)),
        _ => {}
    }
}

fn renumber(object: &mut Object, numbers: &HashMap<u32, u32>) {
    match object {
        Object::Reference(id) => {
            *object = match numbers.get(&id.number) {
                Some(&number) => Object::Reference(ObjectId::new(number, 0)),
                None => Object::Null,
            };
        }
        Object::Array(items) => items.iter_mut().for_each(|item| renumber(item, numbers)),
        Object::Dictionary(dictionary) => {
            dictionary
                .values_mut()
                .for_each(|value| renumber(value, numbers));
        }
        Object::Stream(stream) => stream
            .dictionary_mut()
            .values_mut()
            .for_each(|value| renumber(value, numbers)),
        _ => {}
    }
}
