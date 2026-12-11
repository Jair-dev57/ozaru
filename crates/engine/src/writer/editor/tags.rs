//! Editing the tags (the structure tree, ISO 32000-2, section 14.7): the
//! entries of an element and the document's language; and keeping the tree
//! right when pages are left out, added, or joined from another document.

use std::collections::{BTreeMap, HashMap, HashSet};

use super::Editor;
use crate::base::{Error, ErrorKind, Result, deadline};
use crate::document::Document;
use crate::syntax::{Dictionary, Name, Object, ObjectId, PdfString, StringFormat};
use crate::writer::forms::text_string;

// The most elements walked, and how deep, as the reader does; past them the
// tree is kept as it is.
const MAX_ELEMENTS: usize = 200_000;
const MAX_DEPTH: usize = 100;
// The highest MCID the parent tree holds: a page's entry has a place for each.
const MAX_MCID: i64 = 100_000;

/// Changes to an element of the tags. A field that is `Some` changes the
/// entry: `Some(Some(text))` sets it, `Some(None)` removes it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TagChanges {
    /// `/T`, its title.
    pub title: Option<Option<String>>,
    /// `/Lang`, the language of its content, such as `en-US`.
    pub language: Option<Option<String>>,
    /// `/Alt`, the alternate description.
    pub alt: Option<Option<String>>,
    /// `/ActualText`, the text that stands for its content.
    pub actual_text: Option<Option<String>>,
    /// `/E`, the expansion of an abbreviation.
    pub expansion: Option<Option<String>>,
}

impl Editor<'_, '_> {
    /// Changes the entries of element `id` of the tags. It is a `NotATag`
    /// error if `id` isn't a structure element.
    pub fn set_tag(&mut self, id: ObjectId, changes: &TagChanges) -> Result<()> {
        let mut element = match self.object(id)? {
            Object::Dictionary(element) if is_element(&element) => element,
            _ => return Err(Error::new(ErrorKind::NotATag, 0)),
        };
        for (key, change) in [
            ("T", &changes.title),
            ("Lang", &changes.language),
            ("Alt", &changes.alt),
            ("ActualText", &changes.actual_text),
            ("E", &changes.expansion),
        ] {
            match change {
                None => {}
                Some(None) => {
                    element.remove(key);
                }
                Some(Some(text)) => {
                    element.insert(Name::from(key), text_string(text));
                }
            }
        }
        self.set(id, Object::Dictionary(element));
        Ok(())
    }

    /// Sets the language of the document, the catalog's `/Lang`, such as
    /// `es-CO`; `None` removes it.
    pub fn set_language(&mut self, language: Option<&str>) -> Result<()> {
        let mut catalog = self.catalog_dictionary()?;
        match language {
            Some(language) => {
                catalog.insert(Name::from("Lang"), text_string(language));
            }
            None => {
                catalog.remove("Lang");
            }
        }
        self.set(self.catalog, Object::Dictionary(catalog));
        Ok(())
    }

    /// Makes the tags fit the pages the editor has now: elements whose content
    /// is all on pages left out go, and the parent tree, which takes each
    /// piece of content back to its element, is written again, with new keys
    /// for the pages, annotations and forms that have tagged content. Called
    /// after pages are left out, added or joined.
    pub(super) fn keep_tags(&mut self) -> Result<()> {
        let mut catalog = self.catalog_dictionary()?;
        let (root_id, mut root) = match catalog.get("StructTreeRoot").cloned() {
            Some(Object::Reference(id)) => match self.object(id)? {
                Object::Dictionary(root) => (Some(id), root),
                _ => return Ok(()),
            },
            Some(Object::Dictionary(root)) => (None, root),
            _ => return Ok(()),
        };
        let kept: HashSet<ObjectId> = self.pages.iter().filter_map(|slot| slot.id).collect();
        let mut pruner = Pruner {
            kept,
            ..Pruner::default()
        };
        let kids = root.get("K").cloned();
        let had_kids = kids.is_some();
        let (kids, _) = self.prune_kids(&mut pruner, kids.as_ref(), None, None, 0)?;
        if pruner.whole {
            // Past the limits: the tree stays as it was.
            return Ok(());
        }
        if had_kids && kids.is_empty() {
            catalog.remove("StructTreeRoot");
            catalog.remove("MarkInfo");
            self.set(self.catalog, Object::Dictionary(catalog));
            return Ok(());
        }
        root.insert(Name::from("K"), Object::Array(kids));

        // The parent tree, made again: a key for each page with tagged
        // content, in page order, then for each form and each object.
        let mut nums = Vec::new();
        let mut next: i64 = 0;
        let mut seen_pages = HashSet::new();
        let pages: Vec<ObjectId> = self.pages.iter().filter_map(|slot| slot.id).collect();
        for page_id in pages {
            if !seen_pages.insert(page_id) {
                continue;
            }
            deadline::check();
            let mut page = self.page_dictionary(page_id)?;
            let changed = match pruner.pages.remove(&page_id) {
                Some(items) => {
                    page.insert(Name::from("StructParents"), Object::Integer(next));
                    nums.push(Object::Integer(next));
                    nums.push(by_mcid(&items));
                    next += 1;
                    true
                }
                None => page.remove("StructParents").is_some(),
            };
            // Annotations that no element has lose their key, which another
            // object may take now.
            let annotations: Vec<ObjectId> = match page.get("Annots") {
                Some(Object::Array(items)) => {
                    items.iter().filter_map(Object::as_reference).collect()
                }
                Some(Object::Reference(id)) => match self.object(*id)? {
                    Object::Array(items) => items.iter().filter_map(Object::as_reference).collect(),
                    _ => Vec::new(),
                },
                _ => Vec::new(),
            };
            for annotation in annotations {
                if !pruner.objects.contains_key(&annotation) {
                    self.set_key(annotation, "StructParent", None)?;
                }
            }
            if changed {
                self.set(page_id, Object::Dictionary(page));
            }
        }
        let streams: Vec<_> = std::mem::take(&mut pruner.streams).into_iter().collect();
        for (stream, items) in streams {
            if self.set_key(stream, "StructParents", Some(next))? {
                nums.push(Object::Integer(next));
                nums.push(by_mcid(&items));
                next += 1;
            }
        }
        let mut objects: Vec<_> = std::mem::take(&mut pruner.objects).into_iter().collect();
        objects.sort_unstable_by_key(|(object, _)| (object.number, object.generation));
        for (object, element) in objects {
            if self.dropped.contains(&object) {
                continue;
            }
            if self.set_key(object, "StructParent", Some(next))? {
                nums.push(Object::Integer(next));
                nums.push(Object::Reference(element));
                next += 1;
            }
        }
        let mut tree = Dictionary::new();
        tree.insert(Name::from("Nums"), Object::Array(nums));
        let tree = self.add(Object::Dictionary(tree));
        root.insert(Name::from("ParentTree"), Object::Reference(tree));
        root.insert(Name::from("ParentTreeNextKey"), Object::Integer(next));

        // The elements with an `/ID`, by it, each once.
        pruner.ids.sort_by(|a, b| a.0.cmp(&b.0));
        pruner.ids.dedup_by(|a, b| a.0 == b.0);
        if pruner.ids.is_empty() {
            root.remove("IDTree");
        } else {
            let mut names = Vec::with_capacity(pruner.ids.len() * 2);
            for (id, element) in pruner.ids.drain(..) {
                names.push(Object::String(PdfString::new(id, StringFormat::Literal)));
                names.push(Object::Reference(element));
            }
            let mut tree = Dictionary::new();
            tree.insert(Name::from("Names"), Object::Array(names));
            root.insert(Name::from("IDTree"), Object::Dictionary(tree));
        }
        match root_id {
            Some(id) => self.set(id, Object::Dictionary(root)),
            None => {
                catalog.insert(Name::from("StructTreeRoot"), Object::Dictionary(root));
                self.set(self.catalog, Object::Dictionary(catalog));
            }
        }
        Ok(())
    }

    // The kids `/K` that stay, and whether there were any.
    fn prune_kids(
        &mut self,
        pruner: &mut Pruner,
        value: Option<&Object>,
        page: Option<ObjectId>,
        parent: Option<ObjectId>,
        depth: usize,
    ) -> Result<(Vec<Object>, bool)> {
        let items: Vec<Object> = match value {
            None => return Ok((Vec::new(), false)),
            Some(Object::Array(items)) => items.clone(),
            Some(Object::Reference(id)) => match self.object(*id)? {
                Object::Array(items) => items,
                _ => vec![Object::Reference(*id)],
            },
            Some(other) => vec![other.clone()],
        };
        let any = !items.is_empty();
        let mut kept = Vec::with_capacity(items.len());
        for item in &items {
            deadline::check();
            if let Some(item) = self.prune_kid(pruner, item, page, parent, depth)? {
                kept.push(item);
            }
            if pruner.whole {
                break;
            }
        }
        Ok((kept, any))
    }

    // A kid as it stays, or `None` if its content is all on pages left out.
    fn prune_kid(
        &mut self,
        pruner: &mut Pruner,
        item: &Object,
        page: Option<ObjectId>,
        parent: Option<ObjectId>,
        depth: usize,
    ) -> Result<Option<Object>> {
        if let Some(mcid) = item.as_integer() {
            return Ok(match page {
                Some(page) if !pruner.kept.contains(&page) => None,
                Some(page) => {
                    if let Some(parent) = parent {
                        pruner.record(page, mcid, parent);
                    }
                    Some(item.clone())
                }
                None => Some(item.clone()),
            });
        }
        let id = item.as_reference();
        let dictionary = match item {
            Object::Reference(id) => match self.object(*id)? {
                Object::Dictionary(dictionary) => dictionary,
                // What isn't a kid the editor knows stays as it is.
                _ => return Ok(Some(item.clone())),
            },
            Object::Dictionary(dictionary) => dictionary.clone(),
            _ => return Ok(Some(item.clone())),
        };
        let own_page = dictionary.get("Pg").and_then(Object::as_reference).or(page);
        let left_out = own_page.is_some_and(|page| !pruner.kept.contains(&page));
        match type_of(&dictionary).as_deref() {
            Some(b"MCR") => {
                if left_out {
                    return Ok(None);
                }
                if let (Some(mcid), Some(parent)) =
                    (dictionary.get("MCID").and_then(Object::as_integer), parent)
                {
                    match dictionary.get("Stm").and_then(Object::as_reference) {
                        Some(stream) => {
                            if (0..=MAX_MCID).contains(&mcid) {
                                pruner
                                    .streams
                                    .entry(stream)
                                    .or_default()
                                    .insert(mcid, parent);
                            }
                        }
                        None => {
                            if let Some(page) = own_page {
                                pruner.record(page, mcid, parent);
                            }
                        }
                    }
                }
                Ok(Some(item.clone()))
            }
            Some(b"OBJR") => {
                if left_out {
                    return Ok(None);
                }
                if let (Some(object), Some(parent)) =
                    (dictionary.get("Obj").and_then(Object::as_reference), parent)
                {
                    pruner.objects.entry(object).or_insert(parent);
                }
                Ok(Some(item.clone()))
            }
            _ if is_element(&dictionary) => {
                if let Some(id) = id
                    && !pruner.seen.insert(id)
                {
                    return Ok(None);
                }
                pruner.count += 1;
                if depth >= MAX_DEPTH || pruner.count > MAX_ELEMENTS {
                    pruner.whole = true;
                    return Ok(Some(item.clone()));
                }
                if let (Some(id), Some(name)) =
                    (id, dictionary.get("ID").and_then(Object::as_string))
                {
                    pruner.ids.push((name.as_bytes().to_vec(), id));
                }
                let (kids, any) =
                    self.prune_kids(pruner, dictionary.get("K"), own_page, id, depth + 1)?;
                if any && kids.is_empty() {
                    return Ok(None);
                }
                // An element with no content stays with its page.
                if !any {
                    return Ok((!left_out).then(|| item.clone()));
                }
                let mut element = dictionary;
                element.insert(Name::from("K"), Object::Array(kids));
                Ok(Some(match id {
                    Some(id) => {
                        self.set(id, Object::Dictionary(element));
                        Object::Reference(id)
                    }
                    None => Object::Dictionary(element),
                }))
            }
            _ => Ok(Some(item.clone())),
        }
    }

    // Sets `key` of object `id`, a dictionary or a stream, to `value`, or
    // removes it; whether the object is one of them.
    fn set_key(&mut self, id: ObjectId, key: &str, value: Option<i64>) -> Result<bool> {
        let change = |dictionary: &mut Dictionary| match value {
            Some(value) => {
                dictionary.insert(Name::from(key), Object::Integer(value));
                true
            }
            None => dictionary.remove(key).is_some(),
        };
        match self.object(id) {
            Ok(Object::Dictionary(mut dictionary)) => {
                if change(&mut dictionary) {
                    self.set(id, Object::Dictionary(dictionary));
                }
                Ok(true)
            }
            Ok(Object::Stream(stream)) => {
                let mut dictionary = stream.dictionary().clone();
                if change(&mut dictionary) {
                    let data = self.stream_data(id)?;
                    self.set_stream(id, dictionary, data);
                }
                Ok(true)
            }
            Ok(_) => Ok(false),
            Err(error) if error.kind() == ErrorKind::PasswordRequired => Err(error),
            Err(_) => Ok(false),
        }
    }

    /// Copies into the editor the part of `other`'s tags that has content on
    /// the pages `imported` (`other`'s objects), as the last kids of the
    /// editor's tree, which is made if there is none. `copies` already holds
    /// the new objects of the pages, which go before page `at`.
    pub(super) fn graft_tags(
        &mut self,
        other: &mut Document<'_>,
        imported: &HashSet<ObjectId>,
        copies: &mut HashMap<ObjectId, ObjectId>,
        other_pages: &HashSet<ObjectId>,
        pending: &mut Vec<(ObjectId, ObjectId)>,
        at: usize,
    ) -> Result<()> {
        let other_catalog = other.catalog().dictionary().clone();
        let Some(entry) = other_catalog.get("StructTreeRoot") else {
            return Ok(());
        };
        let Some(other_root) = resolve(other, entry)?.as_dictionary().cloned() else {
            return Ok(());
        };
        let root = self.tree_root()?;
        let mut grafter = Grafter {
            imported,
            seen: HashSet::new(),
            count: 0,
        };
        let kids = other_root.get("K").cloned();
        let grafted = self.graft_kids(
            other,
            &mut grafter,
            kids.as_ref(),
            None,
            root,
            0,
            copies,
            other_pages,
            pending,
        )?;
        if grafted.is_empty() {
            return Ok(());
        }
        // Where they go: into the editor's one top element if it has one, such
        // as its `Document`, rather than next to it; and in the place of the
        // pages they come with.
        let mut tree = match self.object(root)? {
            Object::Dictionary(tree) => tree,
            _ => Dictionary::new(),
        };
        let top = self.kid_list(tree.get("K"))?;
        let target = match top.as_slice() {
            [Object::Reference(id)]
                if self.object(*id)?.as_dictionary().is_some_and(is_element) =>
            {
                Some(*id)
            }
            _ => None,
        };
        let mut grafted = grafted;
        // The other document's language goes on its elements, if it isn't
        // the editor's; and the other's own `Document` is opened, its
        // elements set in the editor's.
        let mut language = match resolve_optional(other, other_catalog.get("Lang"))? {
            language @ Object::String(_) => Some(language),
            _ => None,
        };
        if let (Some(_), [Object::Reference(id)]) = (target, grafted.as_slice())
            && let Object::Dictionary(document) = self.object(*id)?
            && document
                .get("S")
                .and_then(Object::as_name)
                .is_some_and(|kind| kind.as_bytes() == b"Document")
        {
            let inside = self.kid_list(document.get("K"))?;
            let mut elements = true;
            for kid in &inside {
                elements &= match kid {
                    Object::Reference(id) => {
                        self.object(*id)?.as_dictionary().is_some_and(is_element)
                    }
                    _ => false,
                };
            }
            if elements && !inside.is_empty() {
                if let Some(own @ Object::String(_)) = document.get("Lang") {
                    language = Some(own.clone());
                }
                grafted = inside;
            }
        }
        let ours = self.catalog_dictionary()?.get("Lang").cloned();
        let language = language.filter(|language| ours.as_ref() != Some(language));
        let parent = target.unwrap_or(root);
        for kid in &grafted {
            if let Some(id) = kid.as_reference()
                && let Object::Dictionary(mut element) = self.object(id)?
            {
                element.insert(Name::from("P"), Object::Reference(parent));
                if let Some(language) = &language
                    && !element.contains_key("Lang")
                {
                    element.insert(Name::from("Lang"), language.clone());
                }
                self.set(id, Object::Dictionary(element));
            }
        }
        let place: HashMap<ObjectId, usize> = self
            .pages
            .iter()
            .enumerate()
            .filter_map(|(index, slot)| Some((slot.id?, index)))
            .collect();
        match target {
            Some(target) => {
                let mut element = self.dictionary_at(target)?;
                let mut kids = self.kid_list(element.get("K"))?;
                let page = element.get("Pg").and_then(Object::as_reference);
                let at = self.place_for(&kids, page, &place, at)?;
                kids.splice(at..at, grafted);
                element.insert(Name::from("K"), Object::Array(kids));
                self.set(target, Object::Dictionary(element));
            }
            None => {
                let mut kids = top;
                let at = self.place_for(&kids, None, &place, at)?;
                kids.splice(at..at, grafted);
                tree.insert(Name::from("K"), Object::Array(kids));
            }
        }
        // The other's role map and classes, where the editor's has no entry
        // of the name.
        for key in ["RoleMap", "ClassMap"] {
            let theirs = resolve_optional(other, other_root.get(key))?;
            let Some(theirs) = theirs.as_dictionary() else {
                continue;
            };
            let mut ours = match tree.get(key).cloned() {
                Some(Object::Reference(id)) => self.object(id)?.as_dictionary().cloned(),
                Some(Object::Dictionary(ours)) => Some(ours),
                _ => None,
            }
            .unwrap_or_default();
            for (name, value) in theirs.iter() {
                if !ours.contains_key(name.as_bytes()) {
                    let mut value = value.clone();
                    self.copy_references(&mut value, copies, other_pages, pending);
                    ours.insert(name.clone(), value);
                }
            }
            tree.insert(Name::from(key), Object::Dictionary(ours));
        }
        self.set(root, Object::Dictionary(tree));
        Ok(())
    }

    // The kids of `/K` as a list.
    fn kid_list(&mut self, value: Option<&Object>) -> Result<Vec<Object>> {
        Ok(match value {
            None => Vec::new(),
            Some(Object::Array(items)) => items.clone(),
            Some(Object::Reference(id)) => match self.object(*id)? {
                Object::Array(items) => items,
                _ => vec![Object::Reference(*id)],
            },
            Some(other) => vec![other.clone()],
        })
    }

    // The place among `kids` for content of the pages put before page `at`:
    // before the first kid whose content starts on that page or later.
    fn place_for(
        &mut self,
        kids: &[Object],
        page: Option<ObjectId>,
        place: &HashMap<ObjectId, usize>,
        at: usize,
    ) -> Result<usize> {
        if at >= self.pages.len() {
            return Ok(kids.len());
        }
        let mut budget = MAX_ELEMENTS;
        for (index, kid) in kids.iter().enumerate() {
            if let Some(first) = self.first_page(kid, page, &mut budget, 0)?
                && place.get(&first).is_some_and(|&first| first >= at)
            {
                return Ok(index);
            }
        }
        Ok(kids.len())
    }

    // The page the content of `item` starts on, as far as `budget` reaches.
    fn first_page(
        &mut self,
        item: &Object,
        page: Option<ObjectId>,
        budget: &mut usize,
        depth: usize,
    ) -> Result<Option<ObjectId>> {
        if *budget == 0 || depth > MAX_DEPTH {
            return Ok(None);
        }
        *budget -= 1;
        if item.as_integer().is_some() {
            return Ok(page);
        }
        let dictionary = match item {
            Object::Reference(id) => match self.object(*id)? {
                Object::Dictionary(dictionary) => dictionary,
                _ => return Ok(None),
            },
            Object::Dictionary(dictionary) => dictionary.clone(),
            _ => return Ok(None),
        };
        let own = dictionary.get("Pg").and_then(Object::as_reference).or(page);
        if !is_element(&dictionary) {
            return Ok(own);
        }
        for kid in self.kid_list(dictionary.get("K"))? {
            if let Some(first) = self.first_page(&kid, own, budget, depth + 1)? {
                return Ok(Some(first));
            }
        }
        Ok(None)
    }

    // The root of the editor's tags as an object of its own, made if there is
    // none.
    fn tree_root(&mut self) -> Result<ObjectId> {
        let mut catalog = self.catalog_dictionary()?;
        let root = match catalog.get("StructTreeRoot").cloned() {
            Some(Object::Reference(id)) if self.object(id)?.as_dictionary().is_some() => {
                return Ok(id);
            }
            Some(Object::Dictionary(root)) => root,
            _ => {
                let mut root = Dictionary::new();
                root.insert(
                    Name::from("Type"),
                    Object::Name(Name::from("StructTreeRoot")),
                );
                root
            }
        };
        let id = self.add(Object::Dictionary(root));
        catalog.insert(Name::from("StructTreeRoot"), Object::Reference(id));
        self.set(self.catalog, Object::Dictionary(catalog));
        Ok(id)
    }

    #[allow(clippy::too_many_arguments)]
    fn graft_kids(
        &mut self,
        other: &mut Document<'_>,
        grafter: &mut Grafter<'_>,
        value: Option<&Object>,
        page: Option<ObjectId>,
        parent: ObjectId,
        depth: usize,
        copies: &mut HashMap<ObjectId, ObjectId>,
        other_pages: &HashSet<ObjectId>,
        pending: &mut Vec<(ObjectId, ObjectId)>,
    ) -> Result<Vec<Object>> {
        let items: Vec<Object> = match value {
            None => return Ok(Vec::new()),
            Some(value @ Object::Reference(_)) => match resolve(other, value)? {
                Object::Array(items) => items,
                _ => vec![value.clone()],
            },
            Some(Object::Array(items)) => items.clone(),
            Some(other) => vec![other.clone()],
        };
        let mut kept = Vec::new();
        for item in &items {
            deadline::check();
            if let Some(mcid) = item.as_integer() {
                if page.is_some_and(|page| grafter.imported.contains(&page)) {
                    kept.push(Object::Integer(mcid));
                }
                continue;
            }
            let Some(dictionary) = resolve(other, item)?.as_dictionary().cloned() else {
                continue;
            };
            let own_page = dictionary.get("Pg").and_then(Object::as_reference).or(page);
            let on_imported = own_page.is_some_and(|page| grafter.imported.contains(&page));
            match type_of(&dictionary).as_deref() {
                Some(b"MCR") | Some(b"OBJR") => {
                    if on_imported {
                        let mut kid = Object::Dictionary(dictionary);
                        self.copy_references(&mut kid, copies, other_pages, pending);
                        kept.push(kid);
                    }
                }
                _ if is_element(&dictionary) => {
                    if let Some(id) = item.as_reference()
                        && !grafter.seen.insert(id)
                    {
                        continue;
                    }
                    grafter.count += 1;
                    if depth >= MAX_DEPTH || grafter.count > MAX_ELEMENTS {
                        continue;
                    }
                    let id = self.allocate();
                    let kids = self.graft_kids(
                        other,
                        grafter,
                        dictionary.get("K"),
                        own_page,
                        id,
                        depth + 1,
                        copies,
                        other_pages,
                        pending,
                    )?;
                    // An element with no content anywhere comes along only
                    // with the first page.
                    let empty_kept = !dictionary.contains_key("K")
                        && own_page.is_none_or(|page| grafter.imported.contains(&page));
                    if kids.is_empty() && !empty_kept {
                        continue;
                    }
                    let mut element = dictionary;
                    for key in ["P", "K", "Ref"] {
                        element.remove(key);
                    }
                    let mut element = Object::Dictionary(element);
                    self.copy_references(&mut element, copies, other_pages, pending);
                    let Object::Dictionary(mut element) = element else {
                        unreachable!("an element stays a dictionary");
                    };
                    if !kids.is_empty() {
                        element.insert(Name::from("K"), Object::Array(kids));
                    }
                    element.insert(Name::from("P"), Object::Reference(parent));
                    self.set(id, Object::Dictionary(element));
                    kept.push(Object::Reference(id));
                }
                _ => {}
            }
        }
        Ok(kept)
    }
}

#[derive(Default)]
struct Pruner {
    kept: HashSet<ObjectId>,
    seen: HashSet<ObjectId>,
    count: usize,
    // Past the limits: nothing is changed.
    whole: bool,
    // What the parent tree needs: the element of each MCID of a page and of a
    // form, and of each object.
    pages: HashMap<ObjectId, BTreeMap<i64, ObjectId>>,
    streams: BTreeMap<ObjectId, BTreeMap<i64, ObjectId>>,
    objects: HashMap<ObjectId, ObjectId>,
    ids: Vec<(Vec<u8>, ObjectId)>,
}

impl Pruner {
    fn record(&mut self, page: ObjectId, mcid: i64, element: ObjectId) {
        if (0..=MAX_MCID).contains(&mcid) {
            self.pages.entry(page).or_default().insert(mcid, element);
        }
    }
}

struct Grafter<'i> {
    imported: &'i HashSet<ObjectId>,
    seen: HashSet<ObjectId>,
    count: usize,
}

// The array of a parent tree entry: the element of each MCID, by its place.
fn by_mcid(items: &BTreeMap<i64, ObjectId>) -> Object {
    let length = items.keys().next_back().map_or(0, |&last| last + 1) as usize;
    let mut array = vec![Object::Null; length];
    for (&mcid, &element) in items {
        array[mcid as usize] = Object::Reference(element);
    }
    Object::Array(array)
}

fn type_of(dictionary: &Dictionary) -> Option<Vec<u8>> {
    dictionary
        .get("Type")
        .and_then(Object::as_name)
        .map(|name| name.as_bytes().to_vec())
}

// Whether `dictionary` is a structure element: it has a type `/S` and isn't
// a reference to content.
fn is_element(dictionary: &Dictionary) -> bool {
    dictionary.get("S").and_then(Object::as_name).is_some()
        && type_of(dictionary).is_none_or(|kind| kind == b"StructElem")
}

fn resolve(document: &mut Document<'_>, value: &Object) -> Result<Object> {
    match value {
        Object::Reference(id) => match document.resolver().resolve(*id) {
            Ok(object) => Ok(object.as_ref().clone()),
            Err(error) if error.kind() == ErrorKind::PasswordRequired => Err(error),
            Err(_) => Ok(Object::Null),
        },
        other => Ok(other.clone()),
    }
}

fn resolve_optional(document: &mut Document<'_>, value: Option<&Object>) -> Result<Object> {
    match value {
        Some(value) => resolve(document, value),
        None => Ok(Object::Null),
    }
}
