use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

mod annotate;
mod clean;
mod compress;
mod draw;
mod fields;
mod flatten;
mod images;
mod layers;
pub(crate) use clean::parallel_map;
pub use flatten::FlattenReport;
mod redact;
mod sign;
pub(crate) use sign::{BYTE_RANGE_PLACEHOLDER, Placeholder};
mod sanitize;
mod structure;
mod subset;
mod tags;
pub use subset::FontReport;

pub use structure::{NewAttachment, PageLabel};
pub use tags::TagChanges;

use super::compress::{SaveOptions, SaveReport};
use super::encrypt::{Encrypter, Encryption, RANDOM_BYTES};
use super::file::{FileWriter, Layout};
use crate::base::{DiagnosticKind, Error, ErrorKind, Result};
use crate::crypto::Md5;
use crate::document::{Document, Rectangle};
use crate::syntax::{Dictionary, Name, Object, ObjectId, PdfString, Stream, StringFormat};
use crate::xref::{XrefEntry, find_startxref};

/// Changes to an open [`Document`], kept apart from it until they are saved.
///
/// The document isn't changed: the editor holds the objects that were changed
/// or added, and reads the others from the document as they are. Saving writes
/// a new file with both.
///
/// Pages are numbered from 0, in the order the editor has them, which is the
/// document's until pages are moved.
///
/// An encrypted document is saved decrypted: its password was needed to open
/// it, and the file written has no `/Encrypt`.
#[derive(Debug)]
pub struct Editor<'d, 'a> {
    document: &'d mut Document<'a>,
    edits: HashMap<ObjectId, Edit>,
    next_number: u32,
    // Whether `next_number` is past every number the file refers to, not
    // only those it has.
    numbers_checked: bool,
    catalog: ObjectId,
    info: Option<ObjectId>,
    pages: Vec<PageSlot>,
    // The root of the page tree the editor made, once it made one.
    page_root: Option<ObjectId>,
    // Pages left out of the document: references to them are written as null.
    dropped: HashSet<ObjectId>,
    // The newest PDF version of the documents pages were imported from, and
    // whether any of them had object streams.
    imported_version: Option<(u8, u8)>,
    imported_object_streams: bool,
    // The PDF version to write, when it was set.
    version: Option<(u8, u8)>,
    // Streams the editor wrote without a filter, to be compressed with Flate
    // when the document is saved, on every core.
    uncompressed: HashSet<ObjectId>,
    // Streams the editor already wrote as small as it could: saving doesn't
    // compress them again.
    finished: HashSet<ObjectId>,
}

// An object changed or added by the editor.
#[derive(Debug, Clone)]
enum Edit {
    Object(Object),
    // A stream: its dictionary and its data, encoded by its filters.
    Stream(Dictionary, Arc<Vec<u8>>),
}

// An object ready to write: a stream as its dictionary and its data.
type Loaded = (Object, Option<Arc<Vec<u8>>>);

// A page of the editor: its object, and the page of the document it comes from.
#[derive(Debug, Clone, Copy)]
struct PageSlot {
    id: Option<ObjectId>,
    source: Option<usize>,
}

// The entries a page inherits from its ancestors (ISO 32000-2, section 7.7.3.4).
const INHERITED: [&str; 4] = ["MediaBox", "CropBox", "Rotate", "Resources"];

impl<'d, 'a> Editor<'d, 'a> {
    /// An editor of `document`, with no changes yet.
    ///
    /// If the page tree is damaged, the editor starts with a new one, made from
    /// the pages the engine read, so the file saved has the same pages, in a
    /// tree any reader can follow. It is a `PasswordRequired` error if the
    /// document is still locked.
    pub fn new(document: &'d mut Document<'a>) -> Result<Self> {
        if document.needs_password() {
            return Err(Error::new(ErrorKind::PasswordRequired, 0));
        }
        let resolver = document.resolver();
        let highest = resolver
            .table()
            .iter()
            .map(|(number, _)| number)
            .filter(|&number| number <= HIGHEST_NUMBER)
            .max();
        let size = resolver
            .trailer()
            .get("Size")
            .and_then(Object::as_integer)
            .and_then(|size| u32::try_from(size).ok())
            .filter(|&size| size <= HIGHEST_NUMBER)
            .unwrap_or(0);
        let next_number = highest.map_or(1, |n| n.saturating_add(1)).max(size).max(1);
        let pages = (0..document.page_count())
            .map(|index| PageSlot {
                id: document.page(index).and_then(|page| page.id()),
                source: Some(index),
            })
            .collect();
        let damaged = tree_is_damaged(document);
        let catalog_id = document.catalog().id();
        let catalog_dictionary = document.catalog().dictionary().clone();
        let info = document.resolver().trailer().get("Info").cloned();

        let mut editor = Self {
            document,
            edits: HashMap::new(),
            next_number,
            numbers_checked: false,
            catalog: ObjectId::new(0, 0),
            info: None,
            pages,
            page_root: None,
            dropped: HashSet::new(),
            imported_version: None,
            version: None,
            imported_object_streams: false,
            uncompressed: HashSet::new(),
            finished: HashSet::new(),
        };
        editor.catalog = match catalog_id {
            Some(id) => id,
            None => editor.add(Object::Dictionary(catalog_dictionary)),
        };
        // The information dictionary, an object of its own even if the
        // trailer holds it directly.
        editor.info = match info {
            Some(Object::Reference(id)) => match editor.object(id) {
                Ok(Object::Dictionary(_)) => Some(id),
                _ => None,
            },
            Some(Object::Dictionary(info)) => Some(editor.add(Object::Dictionary(info))),
            _ => None,
        };
        if damaged {
            editor.flatten_pages()?;
        } else {
            editor.complete_pages()?;
        }
        Ok(editor)
    }

    /// The number of pages.
    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    /// The catalog's object.
    pub fn catalog(&self) -> ObjectId {
        self.catalog
    }

    /// The information dictionary's object, if the document has one.
    pub fn info(&self) -> Option<ObjectId> {
        self.info
    }

    /// The object `id` refers to, with the editor's changes. A stream the
    /// editor changed or added has its dictionary, but no data in the file:
    /// its data is in [`stream_data`](Self::stream_data).
    pub fn object(&mut self, id: ObjectId) -> Result<Object> {
        match self.edits.get(&id) {
            Some(Edit::Object(object)) => Ok(object.clone()),
            Some(Edit::Stream(dictionary, _)) => {
                Ok(Object::Stream(Stream::new(dictionary.clone(), 0..0)))
            }
            None => Ok(self.document.resolver().resolve(id)?.as_ref().clone()),
        }
    }

    /// The data of stream `id`, as its filters encoded it, decrypted.
    pub fn stream_data(&mut self, id: ObjectId) -> Result<Vec<u8>> {
        match self.edits.get(&id) {
            Some(Edit::Stream(_, data)) => Ok(data.as_ref().clone()),
            Some(Edit::Object(_)) => Err(Error::new(ErrorKind::NotAStream, 0)),
            None => Ok(self.document.resolver().decrypted_stream(id)?.1),
        }
    }

    /// Replaces object `id` with `object`, which must not be a stream: see
    /// [`set_stream`](Self::set_stream).
    pub fn set(&mut self, id: ObjectId, object: Object) {
        self.edits.insert(id, Edit::Object(object));
    }

    /// Replaces object `id` with a stream of `dictionary` and `data`, already
    /// encoded by the filters `dictionary` names. Its `/Length` is set when it
    /// is written.
    pub fn set_stream(&mut self, id: ObjectId, dictionary: Dictionary, data: Vec<u8>) {
        self.edits
            .insert(id, Edit::Stream(dictionary, Arc::new(data)));
    }

    /// Writes the file as PDF `major.minor`, in place of the version of the
    /// document (or the newest of the documents pages came from). The version
    /// is still raised to what object streams or encryption need.
    pub fn set_version(&mut self, major: u8, minor: u8) {
        self.version = Some((major, minor));
    }

    /// Adds `object` as a new indirect object, and returns its reference.
    pub fn add(&mut self, object: Object) -> ObjectId {
        let id = self.allocate();
        self.set(id, object);
        id
    }

    /// Adds a new stream, as [`set_stream`](Self::set_stream) does.
    pub fn add_stream(&mut self, dictionary: Dictionary, data: Vec<u8>) -> ObjectId {
        let id = self.allocate();
        self.set_stream(id, dictionary, data);
        id
    }

    fn allocate(&mut self) -> ObjectId {
        if !self.numbers_checked {
            // A damaged file may refer to objects it doesn't have, the last
            // ones of a cut file above all: a new object must not take their
            // numbers, or those references would point at it.
            self.numbers_checked = true;
            let highest = match self.document.highest_reference {
                Some(highest) => highest,
                None => {
                    let resolver = self.document.resolver();
                    let mut highest = highest_reference(resolver.file());
                    let packed: Vec<u32> = resolver
                        .table()
                        .iter()
                        .filter(|(_, entry)| matches!(entry, XrefEntry::Compressed { .. }))
                        .map(|(number, _)| number)
                        .collect();
                    let mut found = Vec::new();
                    for number in packed {
                        if let Ok(object) = resolver.resolve(ObjectId::new(number, 0)) {
                            references(object.as_ref(), &mut found);
                        }
                    }
                    let packed = found.iter().map(|id| id.number);
                    let packed = packed.filter(|&number| number <= HIGHEST_NUMBER).max();
                    highest = highest.max(packed.unwrap_or(0));
                    self.document.highest_reference = Some(highest);
                    highest
                }
            };
            self.next_number = self.next_number.max(highest.saturating_add(1));
        }
        let id = ObjectId::new(self.next_number, 0);
        self.next_number = self.next_number.saturating_add(1);
        id
    }

    /// Turns page `index` clockwise by `degrees`, which may be negative: its
    /// `/Rotate` becomes its rotation plus `degrees`, from 0 to 270.
    ///
    /// It is a `PageNotFound` error past the last page, and an
    /// `InvalidRotation` error if `degrees` isn't a multiple of 90.
    pub fn rotate_page(&mut self, index: usize, degrees: i64) -> Result<()> {
        if degrees % 90 != 0 {
            return Err(Error::new(ErrorKind::InvalidRotation, 0));
        }
        let slot = *self
            .pages
            .get(index)
            .ok_or_else(|| Error::new(ErrorKind::PageNotFound, 0))?;
        let id = match slot.id {
            Some(id) => id,
            // A page held directly by its parent can't change alone.
            None => {
                self.flatten_pages()?;
                self.pages[index].id.expect("flattened pages are objects")
            }
        };
        let mut dictionary = self.page_dictionary(id)?;
        let current = if self.edits.contains_key(&id) {
            dictionary
                .get("Rotate")
                .and_then(Object::as_integer)
                .unwrap_or(0)
        } else {
            slot.source
                .and_then(|source| self.document.page(source))
                .map_or(0, |page| i64::from(page.rotation()))
        };
        let rotation = (current + degrees % 360).rem_euclid(360);
        dictionary.insert(Name::from("Rotate"), Object::Integer(rotation));
        self.set(id, Object::Dictionary(dictionary));
        Ok(())
    }

    // Gives the pages that lack them the entries every page needs (ISO
    // 32000-2, section 7.7.3.3): the media box the engine used, US Letter if
    // none was found, and empty resources.
    fn complete_pages(&mut self) -> Result<()> {
        for index in 0..self.pages.len() {
            let slot = self.pages[index];
            let (Some(id), Some(page)) = (slot.id, slot.source.and_then(|s| self.document.page(s)))
            else {
                continue;
            };
            let media_box = page
                .attribute("MediaBox")
                .is_none()
                .then(|| rectangle(page.media_box()));
            let resources = page.attribute("Resources").is_none();
            if media_box.is_none() && !resources {
                continue;
            }
            let mut dictionary = self.page_dictionary(id)?;
            if let Some(media_box) = media_box {
                dictionary.insert(Name::from("MediaBox"), media_box);
            }
            if resources {
                dictionary.insert(
                    Name::from("Resources"),
                    Object::Dictionary(Dictionary::new()),
                );
            }
            self.set(id, Object::Dictionary(dictionary));
        }
        Ok(())
    }

    // The dictionary of page `id`.
    fn page_dictionary(&mut self, id: ObjectId) -> Result<Dictionary> {
        let object = self.object(id)?;
        object
            .as_dictionary()
            .cloned()
            .ok_or_else(|| Error::new(ErrorKind::InvalidPageTree, 0))
    }

    /// Replaces the page tree with a new one, with every page as a kid of its
    /// root, in the editor's order.
    ///
    /// Each page gets the attributes it inherited as its own entries, so it
    /// looks the same without its old ancestors, and becomes an indirect
    /// object if its parent held it directly. A damaged page becomes an empty
    /// page of its size.
    fn flatten_pages(&mut self) -> Result<()> {
        let root = self.allocate();
        for index in 0..self.pages.len() {
            let slot = self.pages[index];
            let source = slot
                .source
                .and_then(|source| self.document.page(source))
                .cloned();
            let damaged = source.as_ref().is_some_and(|page| page.is_damaged());
            let mut dictionary = match (slot.id, &source) {
                (Some(id), _) if !damaged || self.edits.contains_key(&id) => {
                    self.page_dictionary(id)?
                }
                (_, Some(page)) => page.dictionary().clone(),
                (_, None) => Dictionary::new(),
            };
            if let Some(page) = &source {
                for key in INHERITED {
                    if !dictionary.contains_key(key)
                        && let Some(value) = page.attribute(key)
                    {
                        dictionary.insert(Name::from(key), value.clone());
                    }
                }
                if !dictionary.contains_key("MediaBox") {
                    let media_box = rectangle(page.media_box());
                    dictionary.insert(Name::from("MediaBox"), media_box);
                }
            }
            if !dictionary.contains_key("Resources") {
                dictionary.insert(
                    Name::from("Resources"),
                    Object::Dictionary(Dictionary::new()),
                );
            }
            dictionary.insert(Name::from("Type"), Object::Name(Name::from("Page")));
            dictionary.insert(Name::from("Parent"), Object::Reference(root));
            let id = match slot.id {
                Some(id) if !damaged => id,
                _ => self.allocate(),
            };
            self.set(id, Object::Dictionary(dictionary));
            self.pages[index].id = Some(id);
        }
        self.page_root = Some(root);
        self.write_page_tree(root)?;

        let mut catalog = self.catalog_dictionary()?;
        catalog.insert(Name::from("Pages"), Object::Reference(root));
        self.set(self.catalog, Object::Dictionary(catalog));
        Ok(())
    }

    // Writes the root of a flat page tree: the editor's pages, in order.
    fn write_page_tree(&mut self, root: ObjectId) -> Result<()> {
        let kids: Vec<Object> = self
            .pages
            .iter()
            .filter_map(|slot| slot.id.map(Object::Reference))
            .collect();
        let count = i64::try_from(kids.len()).unwrap_or(i64::MAX);
        let mut tree = Dictionary::new();
        tree.insert(Name::from("Type"), Object::Name(Name::from("Pages")));
        tree.insert(Name::from("Kids"), Object::Array(kids));
        tree.insert(Name::from("Count"), Object::Integer(count));
        self.set(root, Object::Dictionary(tree));
        Ok(())
    }

    fn catalog_dictionary(&mut self) -> Result<Dictionary> {
        Ok(match self.object(self.catalog)? {
            Object::Dictionary(catalog) => catalog,
            _ => self.document.catalog().dictionary().clone(),
        })
    }

    /// Keeps only the pages at `indexes`, in that order: pages can be left
    /// out, moved and repeated. A page repeated is copied, sharing its
    /// content and resources with the first.
    ///
    /// Pages left out aren't written when saving, nor what only they use, and
    /// references to them become null. The document-wide entries of the
    /// catalog that point at pages are removed, as they would point at the
    /// wrong ones: the outline, the forms, the named destinations, the
    /// structure tree, the page labels, the article threads and an opening
    /// destination.
    ///
    /// It is a `PageNotFound` error if an index is past the last page; the
    /// pages are then left as they were.
    pub fn select_pages(&mut self, indexes: &[usize]) -> Result<()> {
        if indexes.iter().any(|&index| index >= self.pages.len()) {
            return Err(Error::new(ErrorKind::PageNotFound, 0));
        }
        let root = match self.page_root {
            Some(root) => root,
            None => {
                self.flatten_pages()?;
                self.page_root.expect("flattening makes a root")
            }
        };
        let old = std::mem::take(&mut self.pages);
        let mut used = HashSet::new();
        for &index in indexes {
            let slot = old[index];
            let id = slot.id.expect("flattened pages are objects");
            let id = if used.insert(id) {
                id
            } else {
                let copy = self.page_dictionary(id)?;
                self.add(Object::Dictionary(copy))
            };
            self.dropped.remove(&id);
            self.pages.push(PageSlot {
                id: Some(id),
                source: slot.source,
            });
        }
        for slot in old {
            let id = slot.id.expect("flattened pages are objects");
            if !used.contains(&id) {
                self.dropped.insert(id);
            }
        }
        self.write_page_tree(root)?;
        self.remove_page_references()
    }

    /// Adds the pages at `indexes` of `other`, another document, after the
    /// editor's pages, in that order, with everything they use: their
    /// contents, fonts, images and annotations, copied as new objects. An
    /// object several of them use is copied once.
    ///
    /// Each page gets the attributes it inherited as its own entries.
    /// References to pages of `other` that aren't imported become null, and
    /// the entries of the catalog that point at pages are removed, as
    /// [`select_pages`](Self::select_pages) does. A damaged page becomes an
    /// empty page of its size. Pages imported twice are copied twice.
    ///
    /// It is a `PageNotFound` error if an index is past the last page of
    /// `other`, and a `PasswordRequired` error if `other` is locked; the
    /// editor is then left as it was.
    pub fn import_pages(&mut self, other: &mut Document<'_>, indexes: &[usize]) -> Result<()> {
        self.import_pages_raw(other, indexes, self.pages.len())?;
        self.remove_page_references()
    }

    // `import_pages` without taking out the entries of the catalog that point
    // at pages: the imported pages are the last of the editor's.
    // Their tags go before page `at`.
    fn import_pages_raw(
        &mut self,
        other: &mut Document<'_>,
        indexes: &[usize],
        at: usize,
    ) -> Result<()> {
        if other.needs_password() {
            return Err(Error::new(ErrorKind::PasswordRequired, 0));
        }
        if indexes.iter().any(|&index| index >= other.page_count()) {
            return Err(Error::new(ErrorKind::PageNotFound, 0));
        }
        if self.page_root.is_none() {
            self.flatten_pages()?;
        }
        let root = self.page_root.expect("flattening makes a root");

        // The pages of `other` that are imported, each the first time, get
        // their new objects first, so references between them follow.
        let mut copies: HashMap<ObjectId, ObjectId> = HashMap::new();
        let other_pages: HashSet<ObjectId> =
            other.pages().iter().filter_map(|page| page.id()).collect();
        let mut new_pages = Vec::with_capacity(indexes.len());
        for &index in indexes {
            let page = other.page(index).expect("checked above").clone();
            let id = self.allocate();
            if let Some(original) = page.id()
                && !page.is_damaged()
            {
                copies.entry(original).or_insert(id);
            }
            new_pages.push((id, page));
        }

        let mut pending: Vec<(ObjectId, ObjectId)> = Vec::new();
        // The tags of the pages come along with them.
        let originals: HashSet<ObjectId> = copies.keys().copied().collect();
        self.graft_tags(
            other,
            &originals,
            &mut copies,
            &other_pages,
            &mut pending,
            at,
        )?;
        let mut imported = Vec::with_capacity(new_pages.len());
        for (id, page) in new_pages {
            let mut dictionary = if page.is_damaged() {
                Dictionary::new()
            } else {
                page.dictionary().clone()
            };
            for key in INHERITED {
                if !dictionary.contains_key(key)
                    && let Some(value) = page.attribute(key)
                {
                    dictionary.insert(Name::from(key), value.clone());
                }
            }
            if !dictionary.contains_key("MediaBox") {
                dictionary.insert(Name::from("MediaBox"), rectangle(page.media_box()));
            }
            if !dictionary.contains_key("Resources") {
                dictionary.insert(
                    Name::from("Resources"),
                    Object::Dictionary(Dictionary::new()),
                );
            }
            dictionary.remove("Parent");
            dictionary.remove("B");
            let mut object = Object::Dictionary(dictionary);
            self.copy_references(&mut object, &mut copies, &other_pages, &mut pending);
            let Object::Dictionary(mut dictionary) = object else {
                unreachable!("a page stays a dictionary");
            };
            dictionary.insert(Name::from("Type"), Object::Name(Name::from("Page")));
            dictionary.insert(Name::from("Parent"), Object::Reference(root));
            self.set(id, Object::Dictionary(dictionary));
            imported.push(PageSlot {
                id: Some(id),
                source: None,
            });
        }
        // Then everything they use, each object once. A page tree node isn't
        // copied: its kids are pages of the other document.
        while let Some((original, id)) = pending.pop() {
            let object = match other.resolver().resolve(original) {
                Ok(object) => object,
                Err(error) if error.kind() == ErrorKind::PasswordRequired => return Err(error),
                Err(_) => Arc::new(Object::Null),
            };
            let is_tree_node = object.as_dictionary().is_some_and(|dictionary| {
                dictionary
                    .get("Type")
                    .and_then(Object::as_name)
                    .is_some_and(|kind| kind.as_bytes() == b"Pages")
            });
            if is_tree_node {
                self.set(id, Object::Null);
                continue;
            }
            match object.as_ref() {
                Object::Stream(stream) => {
                    let mut dictionary = Object::Dictionary(stream.dictionary().clone());
                    self.copy_references(&mut dictionary, &mut copies, &other_pages, &mut pending);
                    let Object::Dictionary(mut dictionary) = dictionary else {
                        unreachable!("a stream dictionary stays a dictionary");
                    };
                    dictionary.remove("Length");
                    let data = match other.resolver().decrypted_stream(original) {
                        Ok((_, data)) => data,
                        Err(error) if error.kind() == ErrorKind::PasswordRequired => {
                            return Err(error);
                        }
                        Err(_) => {
                            for key in ["Filter", "DecodeParms", "DL"] {
                                dictionary.remove(key);
                            }
                            Vec::new()
                        }
                    };
                    self.set_stream(id, dictionary, data);
                }
                object => {
                    let mut object = object.clone();
                    self.copy_references(&mut object, &mut copies, &other_pages, &mut pending);
                    self.set(id, object);
                }
            }
        }

        self.imported_version = self.imported_version.max(file_version(other));
        self.imported_object_streams |= uses_object_streams(other);
        self.pages.extend(imported);
        self.write_page_tree(root)
    }

    /// Adds the pages at `indexes` of `other`, as [`import_pages`](Self::import_pages)
    /// does, before page `at` of the editor (`at` equal to the number of pages
    /// adds them at the end).
    ///
    /// The pages that were there stay as they are, and so do the bookmarks,
    /// forms and destinations that point at them; only the page labels, which
    /// count pages by their place, are removed if the new pages come before
    /// others.
    ///
    /// It is a `PageNotFound` error if `at` is past the end or an index is past
    /// the last page of `other`, and a `PasswordRequired` error if `other` is
    /// locked; the editor is then left as it was.
    pub fn insert_pages(
        &mut self,
        at: usize,
        other: &mut Document<'_>,
        indexes: &[usize],
    ) -> Result<()> {
        if at > self.pages.len() {
            return Err(Error::new(ErrorKind::PageNotFound, 0));
        }
        let before = self.pages.len();
        self.import_pages_raw(other, indexes, at)?;
        let moved: Vec<PageSlot> = self.pages.drain(before..).collect();
        self.pages.splice(at..at, moved);
        let root = self.page_root.expect("importing makes a root");
        self.write_page_tree(root)?;
        if at < before {
            self.remove_catalog_entries(&["PageLabels"])?;
        }
        self.keep_tags()
    }

    /// Replaces the `count` pages from page `at` of the editor with the pages at
    /// `indexes` of `other`, as [`insert_pages`](Self::insert_pages) adds them.
    ///
    /// The pages taken out aren't written when saving, nor what only they use,
    /// and references to them become null; as in
    /// [`select_pages`](Self::select_pages), the entries of the catalog that
    /// point at pages are removed. With `count` 0 it only inserts.
    ///
    /// It is a `PageNotFound` error if the pages to replace or an index of
    /// `other` are past the end, and an `InvalidBox` error with no pages to put
    /// in their place; the editor is then left as it was.
    pub fn replace_pages(
        &mut self,
        at: usize,
        count: usize,
        other: &mut Document<'_>,
        indexes: &[usize],
    ) -> Result<()> {
        if at
            .checked_add(count)
            .is_none_or(|end| end > self.pages.len())
        {
            return Err(Error::new(ErrorKind::PageNotFound, 0));
        }
        if indexes.is_empty() {
            return Err(Error::new(ErrorKind::InvalidBox, 0));
        }
        let before = self.pages.len();
        self.import_pages_raw(other, indexes, at)?;
        let moved: Vec<PageSlot> = self.pages.drain(before..).collect();
        let new = moved.len();
        self.pages.splice(at..at, moved);
        let removed: Vec<PageSlot> = self.pages.drain(at + new..at + new + count).collect();
        for slot in removed {
            if let Some(id) = slot.id {
                self.dropped.insert(id);
            }
        }
        let root = self.page_root.expect("importing makes a root");
        self.write_page_tree(root)?;
        if count > 0 {
            self.remove_page_references()?;
        } else {
            if at < before {
                self.remove_catalog_entries(&["PageLabels"])?;
            }
            self.keep_tags()?;
        }
        Ok(())
    }

    /// Moves the pages at `indexes` (in that order) to just before page `to`, the
    /// page that was there before they moved (`to` equal to the number of pages
    /// moves them to the end). The other pages keep their order, and nothing is
    /// left out, so bookmarks, forms and destinations stay right; only the page
    /// labels, which count pages by their place, are removed.
    ///
    /// An index given twice counts once. It is a `PageNotFound` error if an
    /// index or `to` is past the end.
    pub fn move_pages(&mut self, indexes: &[usize], to: usize) -> Result<()> {
        let count = self.pages.len();
        if to > count || indexes.iter().any(|&index| index >= count) {
            return Err(Error::new(ErrorKind::PageNotFound, 0));
        }
        if self.page_root.is_none() {
            self.flatten_pages()?;
        }
        let root = self.page_root.expect("flattening makes a root");
        let mut moved: Vec<usize> = Vec::with_capacity(indexes.len());
        for &index in indexes {
            if !moved.contains(&index) {
                moved.push(index);
            }
        }
        let rest: Vec<usize> = (0..count).filter(|i| !moved.contains(i)).collect();
        let position = rest.iter().filter(|&&i| i < to).count();
        let mut order: Vec<usize> = Vec::with_capacity(count);
        order.extend(&rest[..position]);
        order.extend(&moved);
        order.extend(&rest[position..]);
        if order
            .iter()
            .enumerate()
            .all(|(place, &index)| place == index)
        {
            return Ok(());
        }
        let old = self.pages.clone();
        self.pages = order.into_iter().map(|index| old[index]).collect();
        self.write_page_tree(root)?;
        self.remove_catalog_entries(&["PageLabels"])
    }

    // Takes `keys` out of the catalog.
    fn remove_catalog_entries(&mut self, keys: &[&str]) -> Result<()> {
        let mut catalog = self.catalog_dictionary()?;
        let mut changed = false;
        for key in keys {
            changed |= catalog.remove(key).is_some();
        }
        if changed {
            self.set(self.catalog, Object::Dictionary(catalog));
        }
        Ok(())
    }

    // Replaces each reference of `object`, to an object of another document,
    // with a reference to its copy. An object not copied yet gets its new
    // object now, in `copies`, and waits in `pending` to be copied, so it is
    // copied once even if it refers back to itself. References to pages not
    // imported become null.
    fn copy_references(
        &mut self,
        object: &mut Object,
        copies: &mut HashMap<ObjectId, ObjectId>,
        other_pages: &HashSet<ObjectId>,
        pending: &mut Vec<(ObjectId, ObjectId)>,
    ) {
        match object {
            Object::Reference(original) => {
                *object = match copies.get(original) {
                    Some(&copy) => Object::Reference(copy),
                    None if other_pages.contains(original) => Object::Null,
                    None => {
                        let id = self.allocate();
                        copies.insert(*original, id);
                        pending.push((*original, id));
                        Object::Reference(id)
                    }
                };
            }
            Object::Array(items) => {
                for item in items {
                    self.copy_references(item, copies, other_pages, pending);
                }
            }
            Object::Dictionary(dictionary) => {
                for value in dictionary.values_mut() {
                    self.copy_references(value, copies, other_pages, pending);
                }
            }
            Object::Stream(stream) => {
                for value in stream.dictionary_mut().values_mut() {
                    self.copy_references(value, copies, other_pages, pending);
                }
            }
            _ => {}
        }
    }

    // Removes the entries that point at pages by their place or object, which
    // would point at the wrong pages or at none.
    fn remove_page_references(&mut self) -> Result<()> {
        // The tags stay, with what is on the pages there are now.
        self.keep_tags()?;
        let mut catalog = self.catalog_dictionary()?;
        for key in ["Outlines", "AcroForm", "Dests", "PageLabels", "Threads"] {
            catalog.remove(key);
        }
        // An opening action that isn't a destination, such as JavaScript,
        // stays.
        let opens_a_page = match catalog.get("OpenAction") {
            Some(Object::Array(_)) => true,
            Some(Object::Dictionary(action)) => action
                .get("S")
                .and_then(Object::as_name)
                .is_some_and(|kind| kind.as_bytes() == b"GoTo"),
            _ => false,
        };
        if opens_a_page {
            catalog.remove("OpenAction");
        }
        if catalog
            .get("PageMode")
            .and_then(Object::as_name)
            .is_some_and(|mode| mode.as_bytes() == b"UseOutlines")
        {
            catalog.remove("PageMode");
        }
        // The name tree of destinations; embedded files and scripts stay.
        let names = match catalog.get("Names") {
            Some(Object::Reference(id)) => self.object(*id)?.as_dictionary().cloned(),
            Some(Object::Dictionary(names)) => Some(names.clone()),
            _ => None,
        };
        if let Some(mut names) = names
            && names.remove("Dests").is_some()
        {
            catalog.insert(Name::from("Names"), Object::Dictionary(names));
        }
        self.set(self.catalog, Object::Dictionary(catalog));

        // The beads of article threads.
        for index in 0..self.pages.len() {
            let Some(id) = self.pages[index].id else {
                continue;
            };
            let mut page = self.page_dictionary(id)?;
            if page.remove("B").is_some() {
                self.set(id, Object::Dictionary(page));
            }
        }
        Ok(())
    }

    /// Writes the document, with the editor's changes, as a new, complete
    /// file (ISO 32000-2, section 7.5).
    ///
    /// Only the objects the document uses are written, the ones reached from
    /// its catalog and information dictionary, numbered again from 1. Streams
    /// keep their data as it is, still compressed. If the original packed its
    /// objects into object streams, the new file does too, with a
    /// cross-reference stream; otherwise it has a classic table. An object that can't be read
    /// is written as null, and a stream whose data can't be read, empty.
    ///
    /// It is a `PasswordRequired` error if an object can't be decrypted.
    pub fn save(&mut self) -> Result<Vec<u8>> {
        Ok(self.save_with(None, &SaveOptions::default())?.0)
    }

    /// Writes the document as [`save`](Self::save) does, made smaller as
    /// `options` say, and what they did. Nothing the pages show changes.
    ///
    /// Streams are compressed on every core. It is a `PasswordRequired` error
    /// if an object can't be decrypted.
    pub fn save_with_options(&mut self, options: &SaveOptions) -> Result<(Vec<u8>, SaveReport)> {
        self.save_with(None, options)
    }

    /// Writes the document as [`save`](Self::save) does, encrypted with AES-256
    /// as `encryption` says. `random` is where the keys come from: at least
    /// [`RANDOM_BYTES`](super::RANDOM_BYTES) bytes from the operating system's
    /// source of randomness. Objects aren't packed into object streams, since
    /// each object is encrypted on its own. It is `NotEnoughRandom` if there
    /// are too few of them.
    pub fn save_encrypted(
        &mut self,
        encryption: &Encryption<'_>,
        random: &[u8],
    ) -> Result<Vec<u8>> {
        if random.len() < RANDOM_BYTES {
            return Err(Error::new(ErrorKind::NotEnoughRandom, 0));
        }
        let encryption = Some((encryption, random));
        Ok(self.save_with(encryption, &SaveOptions::default())?.0)
    }

    fn save_with(
        &mut self,
        encryption: Option<(&Encryption<'_>, &[u8])>,
        options: &SaveOptions,
    ) -> Result<(Vec<u8>, SaveReport)> {
        // The file is written as the original was, unless the options say
        // otherwise: with object streams if it had them, which needs PDF 1.5.
        let packed = options
            .object_streams
            .unwrap_or_else(|| uses_object_streams(self.document) || self.imported_object_streams);
        let linearized = options.linearize && encryption.is_none();
        let layout = if encryption.is_none() && packed && !linearized {
            Layout::Compressed
        } else {
            Layout::Classic
        };
        let mut version = self
            .version
            .or_else(|| file_version(self.document).max(self.imported_version))
            .unwrap_or((1, 7));
        if layout == Layout::Compressed {
            version = version.max((1, 5));
        }
        if let Some((encryption, _)) = encryption {
            let needed = encryption.algorithm.version(encryption.encrypt_metadata);
            version = version.max(needed);
        }
        let version = format!("{}.{}", version.0, version.1);
        let info = self.info;

        // Every object reached from the roots, in the order found.
        let mut numbers: HashMap<ObjectId, u32> = HashMap::new();
        let mut loaded: Vec<Loaded> = Vec::new();
        let mut seen: HashSet<ObjectId> = HashSet::new();
        let mut queue: VecDeque<ObjectId> = VecDeque::new();
        for root in std::iter::once(self.catalog).chain(info) {
            if seen.insert(root) {
                queue.push_back(root);
            }
        }
        while let Some(id) = queue.pop_front() {
            let Some((object, data)) = self.load(id)? else {
                continue;
            };
            let mut found = Vec::new();
            references(&object, &mut found);
            for reference in found {
                if !self.dropped.contains(&reference) && seen.insert(reference) {
                    queue.push_back(reference);
                }
            }
            let number = u32::try_from(loaded.len() + 1).unwrap_or(u32::MAX);
            numbers.insert(id, number);
            loaded.push((object, data));
        }

        for (object, _) in &mut loaded {
            renumber(object, &numbers);
        }
        let mut report = SaveReport::default();
        let limits = self.document.limits();
        let pending: HashSet<usize> = self
            .uncompressed
            .iter()
            .filter_map(|id| numbers.get(id))
            .map(|&number| number as usize - 1)
            .collect();
        let finished: HashSet<usize> = self
            .finished
            .iter()
            .filter_map(|id| numbers.get(id))
            .map(|&number| number as usize - 1)
            .collect();
        compress::compress_streams(
            &mut loaded,
            options,
            (&pending, &finished),
            limits,
            &mut report,
        );
        if options.merge_duplicates {
            // The objects kept are numbered again from 1, and references to
            // the others point at the ones kept in their place.
            let kept = compress::duplicates(&loaded);
            let mut final_numbers: HashMap<ObjectId, u32> = HashMap::new();
            let mut next = 0u32;
            for (index, &keep) in kept.iter().enumerate() {
                if keep == index {
                    next += 1;
                    final_numbers.insert(ObjectId::new(index_number(index), 0), next);
                }
            }
            for (index, &keep) in kept.iter().enumerate() {
                if keep != index {
                    let number = final_numbers[&ObjectId::new(index_number(keep), 0)];
                    final_numbers.insert(ObjectId::new(index_number(index), 0), number);
                }
            }
            report.merged = kept.len() - next as usize;
            loaded = loaded
                .into_iter()
                .zip(&kept)
                .enumerate()
                .filter(|(index, (_, keep))| *index == **keep)
                .map(|(_, (mut loaded, _))| {
                    renumber(&mut loaded.0, &final_numbers);
                    loaded
                })
                .collect();
            for number in numbers.values_mut() {
                *number = final_numbers[&ObjectId::new(*number, 0)];
            }
        }

        if linearized {
            let id = match self.document.resolver().trailer().get("ID") {
                Some(Object::Array(id))
                    if id.len() == 2 && id.iter().all(|i| i.as_string().is_some()) =>
                {
                    Object::Array(id.clone())
                }
                _ => {
                    let mut digest = Md5::new();
                    let mut syntax = Vec::new();
                    for (object, data) in &loaded {
                        syntax.clear();
                        super::serialize::write_object(&mut syntax, object);
                        digest.update(&syntax);
                        if let Some(data) = data {
                            digest.update(data.as_slice());
                        }
                    }
                    let hash =
                        PdfString::new(digest.finalize().to_vec(), StringFormat::Hexadecimal);
                    Object::Array(vec![Object::String(hash.clone()), Object::String(hash)])
                }
            };
            let info = info.and_then(|info| numbers.get(&info).copied());
            if let Some(out) =
                super::linearize::linearize(&loaded, numbers[&self.catalog], info, id, &version)
            {
                report.linearized = true;
                return Ok((out, report));
            }
        }

        let original_id = match self.document.resolver().trailer().get("ID") {
            Some(Object::Array(id))
                if id.len() == 2 && id.iter().all(|i| i.as_string().is_some()) =>
            {
                Some(id.clone())
            }
            _ => None,
        };
        // The keys of some algorithms come from the identifier, so an encrypted
        // file has it before it is written. A new one is made from the random
        // bytes, which says nothing about the content.
        let (mut encrypter, original_id) = match encryption {
            Some((encryption, random)) => {
                let id = original_id.unwrap_or_else(|| {
                    let mut digest = Md5::new();
                    digest.update(b"ID");
                    digest.update(random);
                    let hash = digest.finalize().to_vec();
                    let hash = Object::String(PdfString::new(hash, StringFormat::Hexadecimal));
                    vec![hash.clone(), hash]
                });
                let first = id[0].as_string().map_or(&[][..], PdfString::as_bytes);
                let encrypter = Encrypter::new(encryption, random, first)?;
                (Some(encrypter), Some(id))
            }
            None => (None, original_id),
        };

        let mut file = FileWriter::new(&version, layout);
        let written = loaded.len();
        for (index, (object, data)) in loaded.into_iter().enumerate() {
            let mut object = object;
            let number = index_number(index);
            let data = data.map(|data| data.as_ref().clone());
            let data = match encrypter.as_mut() {
                Some((encrypter, _)) => {
                    encrypter.encrypt_object(ObjectId::new(number, 0), &mut object, data)
                }
                None => data,
            };
            file.add(ObjectId::new(number, 0), &object, data.as_deref());
        }
        // The dictionary that says how to decrypt isn't encrypted itself.
        let encrypt_id = encrypter.take().map(|(_, dictionary)| {
            let id = ObjectId::new(index_number(written), 0);
            file.add(id, &Object::Dictionary(dictionary), None);
            id
        });

        let mut trailer = Dictionary::new();
        trailer.insert(
            Name::from("Root"),
            Object::Reference(ObjectId::new(numbers[&self.catalog], 0)),
        );
        if let Some(info) = info.filter(|info| numbers.contains_key(info)) {
            trailer.insert(
                Name::from("Info"),
                Object::Reference(ObjectId::new(numbers[&info], 0)),
            );
        }
        let id = match original_id {
            Some(id) => Object::Array(id),
            // A new file gets an identifier made from its content (section
            // 14.4).
            None => {
                let mut digest = Md5::new();
                file.bytes().for_each(|bytes| digest.update(bytes));
                let hash = PdfString::new(digest.finalize().to_vec(), StringFormat::Hexadecimal);
                Object::Array(vec![Object::String(hash.clone()), Object::String(hash)])
            }
        };
        trailer.insert(Name::from("ID"), id);
        if let Some(id) = encrypt_id {
            trailer.insert(Name::from("Encrypt"), Object::Reference(id));
        }
        Ok((file.finish(trailer), report))
    }

    /// Writes the editor's changes as an incremental update of the original
    /// file (ISO 32000-2, section 7.5.6): the file's bytes, as they are, then
    /// the objects changed or added, and a cross-reference section that
    /// points back at the file's.
    ///
    /// The file keeps every byte it had, so digital signatures stay valid,
    /// and earlier versions of the document can still be recovered from it. Its last cross-reference section
    /// decides the new one's form: a table, or a stream. Pages left out by
    /// [`select_pages`](Self::select_pages) are still in the file, unused.
    ///
    /// It is an `EncryptedUpdate` error for an encrypted file, and a
    /// `DamagedUpdate` error if the file's cross-reference data had to be
    /// repaired.
    pub fn save_incremental(&mut self) -> Result<Vec<u8>> {
        if self.document.is_encrypted() {
            return Err(Error::new(ErrorKind::EncryptedUpdate, 0));
        }
        let diagnostics = self.document.diagnostics();
        let damaged = diagnostics.dropped() > 0
            || diagnostics.iter().any(|diagnostic| {
                matches!(
                    diagnostic.kind(),
                    DiagnosticKind::XrefRebuilt
                        | DiagnosticKind::ObjectRelocated
                        | DiagnosticKind::BrokenXrefSection
                        | DiagnosticKind::XrefLoop
                )
            });
        let file = self.document.resolver().file();
        let limits = self.document.limits();
        let (Ok(startxref), false) = (find_startxref(file, limits), damaged) else {
            return Err(Error::new(ErrorKind::DamagedUpdate, 0));
        };
        let original = self.document.resolver().trailer().clone();
        let is_stream = original
            .get("Type")
            .and_then(Object::as_name)
            .is_some_and(|kind| kind.as_bytes() == b"XRef");
        let layout = if is_stream {
            Layout::Compressed
        } else {
            Layout::Classic
        };
        let size = original
            .get("Size")
            .and_then(Object::as_integer)
            .and_then(|size| u32::try_from(size).ok())
            .filter(|&size| size <= HIGHEST_NUMBER)
            .unwrap_or(0);

        let mut writer = FileWriter::update(file, layout, startxref.offset, size);
        let mut ids: Vec<ObjectId> = self.edits.keys().copied().collect();
        ids.sort_unstable();
        for id in ids {
            let (object, data) = match &self.edits[&id] {
                Edit::Object(object) => (object.clone(), None),
                Edit::Stream(dictionary, data) => {
                    let mut dictionary = dictionary.clone();
                    dictionary.remove("Length");
                    (Object::Dictionary(dictionary), Some(data.clone()))
                }
            };
            writer.add(id, &object, data.as_deref().map(Vec::as_slice));
        }

        // The trailer keeps the original's entries, but those of its own
        // cross-reference section.
        let mut trailer = Dictionary::new();
        for (key, value) in original.iter() {
            let own = matches!(
                key.as_bytes(),
                b"Size"
                    | b"Prev"
                    | b"XRefStm"
                    | b"Type"
                    | b"W"
                    | b"Index"
                    | b"Filter"
                    | b"DecodeParms"
                    | b"Length"
                    | b"DL"
                    | b"F"
                    | b"FFilter"
                    | b"FDecodeParms"
            );
            if !own {
                trailer.insert(key.clone(), value.clone());
            }
        }
        trailer.insert(Name::from("Root"), Object::Reference(self.catalog));
        if let Some(info) = self.info {
            trailer.insert(Name::from("Info"), Object::Reference(info));
        }
        // The first identifier stays; the second changes with the content.
        let mut digest = Md5::new();
        writer.bytes().for_each(|bytes| digest.update(bytes));
        let changed = Object::String(PdfString::new(
            digest.finalize().to_vec(),
            StringFormat::Hexadecimal,
        ));
        let first = match original.get("ID") {
            Some(Object::Array(id)) if id.first().is_some_and(|i| i.as_string().is_some()) => {
                id[0].clone()
            }
            _ => changed.clone(),
        };
        trailer.insert(Name::from("ID"), Object::Array(vec![first, changed]));
        Ok(writer.finish(trailer))
    }

    // The object `id` refers to, ready to write: a stream as its dictionary,
    // without `/Length`, and its data. `None` for an object that is null or
    // can't be read, and for the cross-reference and object streams of the
    // file, which the new file doesn't use.
    fn load(&mut self, id: ObjectId) -> Result<Option<Loaded>> {
        match self.edits.get(&id) {
            // A null object, such as one that couldn't be copied, is null
            // where it is referred to.
            Some(Edit::Object(Object::Null)) => return Ok(None),
            Some(Edit::Object(object)) => return Ok(Some((object.clone(), None))),
            Some(Edit::Stream(dictionary, data)) => {
                let mut dictionary = dictionary.clone();
                dictionary.remove("Length");
                return Ok(Some((Object::Dictionary(dictionary), Some(data.clone()))));
            }
            None => {}
        }
        let resolver = self.document.resolver();
        let object = match resolver.resolve(id) {
            Ok(object) => object,
            Err(error) if error.kind() == ErrorKind::PasswordRequired => return Err(error),
            Err(_) => return Ok(None),
        };
        match object.as_ref() {
            Object::Null => Ok(None),
            Object::Stream(stream) => {
                let mut dictionary = stream.dictionary().clone();
                let kind = dictionary.get("Type").and_then(Object::as_name);
                if kind.is_some_and(|kind| matches!(kind.as_bytes(), b"XRef" | b"ObjStm")) {
                    return Ok(None);
                }
                dictionary.remove("Length");
                let data = match resolver.decrypted_stream(id) {
                    Ok((_, data)) => data,
                    Err(error) if error.kind() == ErrorKind::PasswordRequired => {
                        return Err(error);
                    }
                    // Without data, the filters would have nothing to decode.
                    Err(_) => {
                        for key in ["Filter", "DecodeParms", "DL"] {
                            dictionary.remove(key);
                        }
                        Vec::new()
                    }
                };
                Ok(Some((Object::Dictionary(dictionary), Some(Arc::new(data)))))
            }
            object => Ok(Some((object.clone(), None))),
        }
    }
}

// The PDF version of `document`: the newer of its header and its catalog's
// `/Version`, if either says.
fn file_version(document: &mut Document<'_>) -> Option<(u8, u8)> {
    let catalog = document
        .catalog()
        .dictionary()
        .get("Version")
        .and_then(Object::as_name)
        .and_then(|name| parse_version(name.as_bytes()));
    let file = document.resolver().file();
    let header = file.get(..file.len().min(1024)).and_then(|start| {
        let at = start.windows(5).position(|window| window == b"%PDF-")?;
        parse_version(&start[at + 5..])
    });
    header.max(catalog)
}

// The highest object number a file is taken at its word for. Only a damaged or
// hostile file has larger ones, and counting new numbers from them would run
// out, giving every new object the same one.
const HIGHEST_NUMBER: u32 = i32::MAX as u32;

// The highest object number written in `file` as a reference, `n g R`, a
// token of its own. Streams are read as they are, so a number in their data
// may count too: that only skips numbers.
fn highest_reference(file: &[u8]) -> u32 {
    let delimiter = |byte: u8| byte.is_ascii_whitespace() || b"()<>[]{}/%".contains(&byte);
    let mut highest = 0u32;
    for (at, _) in file.iter().enumerate().filter(|&(_, &byte)| byte == b'R') {
        if file.get(at + 1).is_some_and(|&byte| !delimiter(byte)) {
            continue;
        }
        // Back over a space, the generation, a space and the number.
        let mut index = at;
        let mut parts = [0u64; 2];
        let mut valid = true;
        for part in &mut parts {
            let spaces = index;
            while index > 0 && file[index - 1].is_ascii_whitespace() {
                index -= 1;
            }
            let digits_end = index;
            while index > 0 && file[index - 1].is_ascii_digit() && digits_end - index < 10 {
                index -= 1;
            }
            if spaces == digits_end || digits_end == index {
                valid = false;
                break;
            }
            *part = file[index..digits_end]
                .iter()
                .fold(0, |value, &digit| value * 10 + u64::from(digit - b'0'));
        }
        let starts = index == 0 || delimiter(file[index - 1]);
        if valid
            && starts
            && let Ok(number) = u32::try_from(parts[1])
            && number <= HIGHEST_NUMBER
        {
            highest = highest.max(number);
        }
    }
    highest
}

// The number of the object written at `index`, from 1.
fn index_number(index: usize) -> u32 {
    u32::try_from(index + 1).unwrap_or(u32::MAX)
}

// Whether `document` packs objects into object streams.
fn uses_object_streams(document: &mut Document<'_>) -> bool {
    document
        .resolver()
        .table()
        .iter()
        .any(|(_, entry)| matches!(entry, XrefEntry::Compressed { .. }))
}

// A version such as `1.7` at the start of `bytes`.
fn parse_version(bytes: &[u8]) -> Option<(u8, u8)> {
    match bytes {
        [major @ b'1'..=b'2', b'.', minor @ b'0'..=b'9', ..] => Some((major - b'0', minor - b'0')),
        _ => None,
    }
}

// Whether the engine had to work around a damaged page tree, so saving it as
// it is would give other readers other pages.
fn tree_is_damaged(document: &Document<'_>) -> bool {
    let diagnostics = document.diagnostics();
    document.catalog().id().is_none()
        || document
            .pages()
            .iter()
            .any(|page| page.id().is_none() || page.is_damaged())
        || diagnostics.dropped() > 0
        || diagnostics.iter().any(|diagnostic| {
            matches!(
                diagnostic.kind(),
                DiagnosticKind::PageTreeCycle
                    | DiagnosticKind::InvalidPageTreeNode
                    | DiagnosticKind::DamagedPage
                    | DiagnosticKind::WrongPageCount
                    | DiagnosticKind::PageTreeRebuilt
                    | DiagnosticKind::PageTreeFound
            )
        })
}

// The references inside `object`, in the order they appear.
fn references(object: &Object, found: &mut Vec<ObjectId>) {
    match object {
        Object::Reference(id) => found.push(*id),
        Object::Array(items) => items.iter().for_each(|item| references(item, found)),
        Object::Dictionary(dictionary) => {
            dictionary
                .iter()
                .for_each(|(_, value)| references(value, found));
        }
        Object::Stream(stream) => {
            stream
                .dictionary()
                .iter()
                .for_each(|(_, value)| references(value, found));
        }
        _ => {}
    }
}

// Replaces each reference in `object` with the new number of its object, or
// with null if it wasn't written.
fn renumber(object: &mut Object, numbers: &HashMap<ObjectId, u32>) {
    match object {
        Object::Reference(id) => {
            *object = match numbers.get(id) {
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
        Object::Stream(stream) => {
            stream
                .dictionary_mut()
                .values_mut()
                .for_each(|value| renumber(value, numbers));
        }
        _ => {}
    }
}

fn rectangle(rectangle: Rectangle) -> Object {
    let corners = [
        rectangle.left,
        rectangle.bottom,
        rectangle.right,
        rectangle.top,
    ];
    Object::Array(corners.into_iter().map(number).collect())
}

// An integer when the number is one, as writers usually have page sizes.
fn number(value: f64) -> Object {
    if value.fract() == 0.0 && value.abs() < 1e15 {
        Object::Integer(value as i64)
    } else {
        Object::Real(value)
    }
}
