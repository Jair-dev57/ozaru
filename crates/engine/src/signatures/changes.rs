//! Whether what was added to a file after a signature only keeps signatures
//! checkable: validation data (`/DSS`) and document time stamps, which PAdES
//! adds after signing (ETSI EN 319 142-1, ISO 32000-2 sections 12.8.4.3 and
//! 12.8.5). Anything else, or anything not understood, counts as a change.

use crate::base::{Limits, deadline};
use crate::document::{Xmp, read_xmp};
use crate::syntax::{Dictionary, Object, ObjectId};
use crate::xref::{Resolver, XrefEntry, find_startxref, load_xref, load_xref_tracking_streams};
use std::collections::HashSet;
use std::sync::Arc;

// The most objects compared. A larger file counts as changed.
const MAX_OBJECTS: usize = 200_000;

/// Whether everything `file` has past its first `signed_length` bytes, the
/// revision a signature covers, is validation data or document time stamps:
/// no object of that revision changed but to point at them, and nothing new
/// shows on a page.
pub(crate) fn only_validation_after(file: &[u8], signed_length: usize, limits: Limits) -> bool {
    let Some(old_file) = file.get(..signed_length) else {
        return false;
    };
    // Both read as they are, never repaired: a repair could find objects
    // that the file's own tables don't list. The last table is a new one.
    let added_a_revision = find_startxref(file, limits).is_ok_and(|s| s.offset >= signed_length);
    let mut xref_streams = HashSet::new();
    let (true, Ok(old), Ok(new)) = (
        added_a_revision,
        load_xref(old_file, limits),
        load_xref_tracking_streams(file, limits, |offset| {
            xref_streams.insert(offset);
        }),
    ) else {
        return false;
    };
    let mut old = Resolver::new(old_file, old.table, limits);
    let mut new = Resolver::new(file, new.table, limits);
    if new.trailer().get("Encrypt").is_some() || new.table().len() > MAX_OBJECTS {
        return false;
    }
    // The trailer keeps its catalog.
    if old.trailer().get("Root") != new.trailer().get("Root") {
        return false;
    }
    let info = old.trailer().get("Info").and_then(Object::as_reference);
    let Some(root) = new.trailer().get("Root").and_then(Object::as_reference) else {
        return false;
    };
    Comparison {
        old: &mut old,
        new: &mut new,
        root,
        info,
        xref_streams,
    }
    .run()
    .unwrap_or(false)
}

struct Comparison<'r, 'a> {
    old: &'r mut Resolver<'a>,
    new: &'r mut Resolver<'a>,
    root: ObjectId,
    info: Option<ObjectId>,
    xref_streams: HashSet<usize>,
}

impl Comparison<'_, '_> {
    fn run(&mut self) -> Option<bool> {
        let old_catalog = self.old.resolve(self.root).ok()?;
        let new_catalog = self.new.resolve(self.root).ok()?;
        let (old_catalog, new_catalog) =
            (old_catalog.as_dictionary()?, new_catalog.as_dictionary()?);

        // The objects whose change is understood: the catalog, the form, its
        // list of fields, the store and the pages' lists of annotations; and
        // the information dictionary and the XMP metadata, which tools that
        // add validation data update and which show nothing.
        let mut allowed: HashSet<ObjectId> = HashSet::from([self.root]);
        let mut aside: HashSet<ObjectId> = HashSet::new();
        aside.extend(self.info);
        if let Some(Object::Reference(id)) = old_catalog.get("Metadata") {
            aside.insert(*id);
        }
        // Only if nothing else points at them: one could be a page's content
        // too.
        if !aside.is_empty() && !self.only_trailer_and_catalog_point_at(&aside) {
            aside.clear();
        }
        allowed.extend(aside);
        let old_form = self.follow_old(old_catalog.get("AcroForm"));
        let new_form = self.follow_new(new_catalog.get("AcroForm"));
        let mut old_fields = Vec::new();
        let mut new_fields = Vec::new();
        if let Some(Object::Reference(id)) = new_catalog.get("AcroForm") {
            allowed.insert(*id);
        }
        if let Some(form) = new_form.as_dictionary() {
            if let Some(Object::Reference(id)) = form.get("Fields") {
                allowed.insert(*id);
            }
            new_fields = self.follow_new(form.get("Fields")).as_array()?.to_vec();
        }
        if let Some(form) = old_form.as_dictionary() {
            old_fields = self.follow_old(form.get("Fields")).as_array()?.to_vec();
        }
        if let Some(Object::Reference(id)) = old_catalog.get("DSS") {
            allowed.insert(*id);
        }

        // Every object of the old revision is unchanged, or is one of those
        // and changed only as they may.
        let numbers: Vec<(u32, XrefEntry)> = self.old.table().iter().collect();
        let mut pages: Vec<(ObjectId, Arc<Object>, Arc<Object>)> = Vec::new();
        for (number, entry) in numbers {
            deadline::check();
            let generation = match entry {
                XrefEntry::InUse { generation, .. } => generation,
                XrefEntry::Compressed { .. } => 0,
                XrefEntry::Free { .. } => continue,
            };
            let id = ObjectId::new(number, generation);
            let (Ok(before), Ok(after)) = (self.old.resolve(id), self.new.resolve(id)) else {
                return Some(false);
            };
            if before == after {
                continue;
            }
            let is_page = before
                .as_dictionary()
                .and_then(|d| d.get("Type"))
                .and_then(Object::as_name)
                .is_some_and(|n| n.as_bytes() == b"Page");
            if is_page {
                pages.push((id, before, after));
            } else if !allowed.contains(&id) && !self.is_annotation_list(id) {
                return Some(false);
            }
        }

        // The information dictionary and the XMP metadata change only in what
        // says when and by which program: a new title is a change people see.
        let old_info = self.old.trailer().get("Info").cloned();
        let new_info = self.new.trailer().get("Info").cloned();
        let old_info = self.follow_old(old_info.as_ref());
        let new_info = self.follow_new(new_info.as_ref());
        let empty = Dictionary::new();
        let kept = ["ModDate", "Producer"];
        if !same_but(
            old_info.as_dictionary().unwrap_or(&empty),
            new_info.as_dictionary().unwrap_or(&empty),
            &kept,
        ) {
            return Some(false);
        }
        let said = |xmp: Option<Xmp>| {
            xmp.map(|x| [x.title(), x.author(), x.subject(), x.keywords()])
                .unwrap_or_default()
        };
        if said(read_xmp(self.old, old_catalog)) != said(read_xmp(self.new, new_catalog)) {
            return Some(false);
        }

        // The catalog changes only in its form, store, metadata and the
        // extensions it declares.
        if !same_but(
            old_catalog,
            new_catalog,
            &["AcroForm", "DSS", "Metadata", "Extensions"],
        ) {
            return Some(false);
        }
        if let Some(store) = new_catalog.get("DSS") {
            let store = self.follow_new(Some(store));
            let keys = ["Type", "Certs", "OCSPs", "CRLs", "VRI"];
            if !store
                .as_dictionary()?
                .iter()
                .all(|(key, _)| keys.iter().any(|k| key.as_bytes() == k.as_bytes()))
            {
                return Some(false);
            }
        }
        // The form gets fields, and may say that it has signatures.
        match (old_form.as_dictionary(), new_form.as_dictionary()) {
            (None, None) => {}
            (None, Some(form)) => {
                if !same_but(
                    &Dictionary::new(),
                    form,
                    &["Fields", "SigFlags", "DA", "DR"],
                ) {
                    return Some(false);
                }
            }
            (Some(before), Some(after)) => {
                if !same_but(before, after, &["Fields", "SigFlags"]) {
                    return Some(false);
                }
            }
            (Some(_), None) => return Some(false),
        }
        if !new_fields.starts_with(&old_fields) {
            return Some(false);
        }
        let added: Vec<Object> = new_fields[old_fields.len()..].to_vec();
        let mut new_widgets = Vec::new();
        for field in &added {
            let id = field.as_reference()?;
            if !self.is_document_timestamp(id) {
                return Some(false);
            }
            new_widgets.push(Object::Reference(id));
        }
        // A page changes only in getting the widgets of those fields.
        for (_, before, after) in pages {
            let (before, after) = (before.as_dictionary()?, after.as_dictionary()?);
            if !same_but(before, after, &["Annots"]) {
                return Some(false);
            }
            let old_list = self.follow_old(before.get("Annots"));
            let new_list = self.follow_new(after.get("Annots"));
            let old_list = old_list.as_array().unwrap_or_default();
            let new_list = new_list.as_array()?;
            if !new_list.starts_with(old_list)
                || !new_list[old_list.len()..]
                    .iter()
                    .all(|w| new_widgets.contains(w))
            {
                return Some(false);
            }
        }
        Some(true)
    }

    // Whether no object of the new file points at `ids`, but the catalog with
    // its `/Metadata` and actual cross-reference trailers with their `/Info`.
    fn only_trailer_and_catalog_point_at(&mut self, ids: &HashSet<ObjectId>) -> bool {
        let numbers: Vec<(u32, XrefEntry)> = self.new.table().iter().collect();
        for (number, entry) in numbers {
            deadline::check();
            let generation = match entry {
                XrefEntry::InUse { generation, .. } => generation,
                XrefEntry::Compressed { .. } => 0,
                XrefEntry::Free { .. } => continue,
            };
            let id = ObjectId::new(number, generation);
            let Ok(object) = self.new.resolve(id) else {
                continue;
            };
            let found = if id == self.root {
                let mut catalog = object.as_dictionary().cloned().unwrap_or_default();
                catalog.remove("Metadata");
                points_at(&Object::Dictionary(catalog), ids, 0)
            } else if let XrefEntry::InUse { offset, .. } = entry
                && self.xref_streams.contains(&offset)
                && let Object::Stream(stream) = object.as_ref()
            {
                // A cross-reference stream doubles as a trailer. Ignore only
                // its direct reference to the same information dictionary.
                stream.dictionary().iter().any(|(key, value)| {
                    if key.as_bytes() == b"Info"
                        && let Some(info) = self.info
                        && value.as_reference() == Some(info)
                    {
                        return false;
                    }
                    points_at(value, ids, 1)
                })
            } else {
                points_at(&object, ids, 0)
            };
            if found {
                return false;
            }
        }
        true
    }

    // Whether `id`, which changed, is a page's list of annotations that only
    // grew. What it grew by is checked with the page.
    fn is_annotation_list(&mut self, id: ObjectId) -> bool {
        let (Ok(before), Ok(after)) = (self.old.resolve(id), self.new.resolve(id)) else {
            return false;
        };
        let (Some(before), Some(after)) = (before.as_array(), after.as_array()) else {
            return false;
        };
        // Only widgets of new document time stamps may be added to an array:
        // anything else, such as a content array, fails here.
        if !after.starts_with(before) {
            return false;
        }
        let added: Vec<Object> = after[before.len()..].to_vec();
        added.iter().all(|item| {
            item.as_reference()
                .is_some_and(|widget| self.is_document_timestamp(widget))
        })
    }

    // Whether `id` is a new field, with its widget, of a document time stamp
    // that shows nothing.
    fn is_document_timestamp(&mut self, id: ObjectId) -> bool {
        if self
            .old
            .table()
            .get(id.number)
            .is_some_and(|e| !matches!(e, XrefEntry::Free { .. }))
        {
            return false;
        }
        let Ok(field) = self.new.resolve(id) else {
            return false;
        };
        let Some(field) = field.as_dictionary() else {
            return false;
        };
        if field.get("Kids").is_some()
            || field
                .get("FT")
                .and_then(Object::as_name)
                .map(|n| n.as_bytes())
                != Some(b"Sig")
        {
            return false;
        }
        let value = self.follow_new(field.get("V"));
        let is_stamp = value
            .as_dictionary()
            .and_then(|v| v.get("Type"))
            .and_then(Object::as_name)
            .is_some_and(|n| n.as_bytes() == b"DocTimeStamp");
        // An empty box, or a hidden widget (flag 2), shows nothing.
        let rect = self.follow_new(field.get("Rect"));
        let numbers: Vec<f64> = rect
            .as_array()
            .unwrap_or_default()
            .iter()
            .filter_map(Object::as_number)
            .collect();
        let empty = match numbers.as_slice() {
            [x0, y0, x1, y1] => x0 == x1 || y0 == y1,
            [] => field.get("Rect").is_none(),
            _ => false,
        };
        let hidden = field
            .get("F")
            .and_then(Object::as_integer)
            .is_some_and(|f| f & 2 != 0);
        is_stamp && (empty || hidden)
    }

    fn follow_old(&mut self, value: Option<&Object>) -> Arc<Object> {
        follow(self.old, value)
    }

    fn follow_new(&mut self, value: Option<&Object>) -> Arc<Object> {
        follow(self.new, value)
    }
}

fn follow(resolver: &mut Resolver<'_>, value: Option<&Object>) -> Arc<Object> {
    match value {
        Some(Object::Reference(id)) => resolver
            .resolve(*id)
            .unwrap_or_else(|_| Arc::new(Object::Null)),
        Some(other) => Arc::new(other.clone()),
        None => Arc::new(Object::Null),
    }
}

// Whether `object` refers to one of `ids`, looking this deep and no deeper.
fn points_at(object: &Object, ids: &HashSet<ObjectId>, depth: usize) -> bool {
    if depth > 64 {
        return true;
    }
    match object {
        Object::Reference(id) => ids.contains(id),
        Object::Array(items) => items.iter().any(|item| points_at(item, ids, depth + 1)),
        Object::Dictionary(dictionary) => dictionary
            .iter()
            .any(|(_, value)| points_at(value, ids, depth + 1)),
        Object::Stream(stream) => stream
            .dictionary()
            .iter()
            .any(|(_, value)| points_at(value, ids, depth + 1)),
        _ => false,
    }
}

// Whether two dictionaries are the same but for the keys of `except`.
fn same_but(before: &Dictionary, after: &Dictionary, except: &[&str]) -> bool {
    let skipped = |key: &[u8]| except.iter().any(|k| k.as_bytes() == key);
    let kept = |d: &Dictionary| -> Vec<(Vec<u8>, Object)> {
        let mut entries: Vec<(Vec<u8>, Object)> = d
            .iter()
            .filter(|(k, _)| !skipped(k.as_bytes()))
            .map(|(k, v)| (k.as_bytes().to_vec(), v.clone()))
            .collect();
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        entries
    };
    kept(before) == kept(after)
}
