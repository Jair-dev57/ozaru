//! Subsetting the fonts embedded in a document: see [`Editor::subset_fonts`].

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use super::Editor;
use super::clean::parallel_map;
use super::compress::complete;
use crate::base::{Diagnostics, Limits, Result};
use crate::content::{ContentParser, Operator};
use crate::filters::{decode_data, deflate_zlib};
use crate::fonts::{Code, Font, SubsetProgram, read_render_program, subset_program};
use crate::syntax::{Dictionary, Name, Object, ObjectId};

// How deep forms, patterns and glyphs inside one another are followed.
const MAX_DEPTH: usize = 32;

/// What [`Editor::subset_fonts`] did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FontReport {
    /// Font programs written with fewer glyphs.
    pub fonts: usize,
    /// The bytes those programs took in the file, and take now.
    pub bytes_before: usize,
    pub bytes_after: usize,
}

// What the content of the document shows with each font.
#[derive(Default)]
struct Uses {
    fonts: HashMap<ObjectId, Option<Arc<Font>>>,
    codes: HashMap<ObjectId, HashSet<Code>>,
    // Fonts that something the walk can't follow may use.
    excluded: HashSet<ObjectId>,
    forms: HashSet<(ObjectId, Option<ObjectId>)>,
    walked: HashSet<ObjectId>,
    excluded_walked: HashSet<ObjectId>,
}

// Where a font's program is, and the dictionaries that name it.
struct Holder {
    program: ObjectId,
}

impl Editor<'_, '_> {
    /// Writes the embedded font programs again with only the glyphs the
    /// document shows: on its pages, in the forms, patterns and soft masks
    /// they draw, in Type 3 glyphs and in the appearances of annotations.
    /// Their names get the subset prefix (`ABCDEF+`).
    ///
    /// TrueType, OpenType and CFF fonts keep their glyph numbers, and Type 1
    /// fonts their glyph names, so nothing else in the file changes. Left as
    /// they are: the fonts of the interactive form (`/DR`), which filling a
    /// field may need whole; fonts used by content with errors, or that the
    /// editor changed; font collections; and fonts whose glyphs wouldn't come
    /// out the same.
    pub fn subset_fonts(&mut self) -> Result<FontReport> {
        let limits = self.document.limits();
        let mut uses = Uses::default();
        self.form_fonts(&mut uses)?;

        for index in 0..self.pages.len() {
            let id = self.page_object(index)?;
            let page = self.page_dictionary(id)?;
            let resources = self.page_resources(index, &page)?;
            let mut parts = Vec::new();
            let mut readable = true;
            for item in self.content_streams(&page)? {
                match item {
                    Object::Reference(stream) => match self.decoded(stream, limits)? {
                        Some(data) => parts.push(data),
                        None => readable = false,
                    },
                    _ => readable = false,
                }
            }
            if readable {
                let joined = parts.join(&b"\n"[..]);
                self.walk_content(&mut uses, &joined, &resources, None, 0, limits)?;
            } else {
                self.exclude(&mut uses, &resources, 0)?;
            }
            self.walk_annotations(&mut uses, &page, limits)?;
        }

        // The programs, each with the fonts that use it.
        let mut programs: BTreeMap<ObjectId, Vec<ObjectId>> = BTreeMap::new();
        let mut blocked: HashSet<ObjectId> = HashSet::new();
        let mut font_ids: Vec<ObjectId> = uses.fonts.keys().copied().collect();
        font_ids.extend(uses.excluded.iter().copied());
        font_ids.sort_unstable();
        font_ids.dedup();
        for id in font_ids {
            let Some(holder) = self.holder(id)? else {
                continue;
            };
            let shown = uses.codes.get(&id).is_some_and(|codes| !codes.is_empty());
            if uses.excluded.contains(&id)
                || self.edits.contains_key(&id)
                || self.edits.contains_key(&holder.program)
                || uses.fonts.get(&id).is_none_or(Option::is_none)
            {
                blocked.insert(holder.program);
            } else if shown {
                programs.entry(holder.program).or_default().push(id);
            }
        }

        let mut jobs = Vec::new();
        for (program, fonts) in programs {
            if blocked.contains(&program) {
                continue;
            }
            let Object::Stream(stream) = self.object(program)? else {
                continue;
            };
            let Ok(raw) = self.stream_data(program) else {
                continue;
            };
            let data = match decode_data(stream.dictionary(), &raw, 0, limits) {
                Ok(decoded) if complete(&decoded.diagnostics) => decoded.data,
                _ => continue,
            };
            let users: Vec<(Arc<Font>, &HashSet<Code>)> = fonts
                .iter()
                .filter_map(|id| Some((uses.fonts.get(id)?.clone()?, uses.codes.get(id)?)))
                .collect();
            jobs.push((
                program,
                stream.dictionary().clone(),
                raw.len(),
                data,
                users,
                fonts,
            ));
        }
        let results = parallel_map(&jobs, |(_, _, _, data, users, _)| {
            let users: Vec<(&Font, &HashSet<Code>)> = users
                .iter()
                .map(|(font, codes)| (font.as_ref(), *codes))
                .collect();
            let subset = subset_program(data, &users, limits)?;
            let compressed = deflate_zlib(&subset.data, 6);
            Some((subset, compressed))
        });

        let mut report = FontReport::default();
        let mut renamed = Vec::new();
        for ((program, mut dictionary, before, _, _, fonts), result) in
            jobs.into_iter().zip(results)
        {
            let Some((subset, compressed)) = result else {
                continue;
            };
            if compressed.len() >= before {
                continue;
            }
            report.fonts += 1;
            report.bytes_before += before;
            report.bytes_after += compressed.len();
            set_program_entries(&mut dictionary, &subset);
            self.set_stream(program, dictionary, compressed);
            self.finished.insert(program);
            renamed.push((tag(&subset.data), fonts));
        }
        for (tag, fonts) in renamed {
            for id in fonts {
                self.rename(id, &tag)?;
            }
        }
        Ok(report)
    }

    // The fonts of the interactive form, which filling a field may need whole.
    fn form_fonts(&mut self, uses: &mut Uses) -> Result<()> {
        let catalog = self.catalog_dictionary()?;
        let form = self.dictionary_of(catalog.get("AcroForm").cloned())?;
        let resources = self.dictionary_of(form.get("DR").cloned())?;
        let fonts = self.sub_dictionary(&resources, "Font")?;
        uses.excluded
            .extend(fonts.iter().filter_map(|(_, font)| font.as_reference()));
        Ok(())
    }

    // Follows the content `data`, drawn with `resources`, with `font` the font
    // of what draws it.
    fn walk_content(
        &mut self,
        uses: &mut Uses,
        data: &[u8],
        resources: &Dictionary,
        font: Option<ObjectId>,
        depth: usize,
        limits: Limits,
    ) -> Result<()> {
        if depth > MAX_DEPTH {
            return self.exclude(uses, resources, depth);
        }
        self.walk_resources(uses, resources, depth, limits)?;
        let fonts = self.sub_dictionary(resources, "Font")?;
        let xobjects = self.sub_dictionary(resources, "XObject")?;
        let mut parser = ContentParser::new(data, limits);
        let mut saved = Vec::new();
        let mut current = font;
        let mut shown: Vec<(ObjectId, Vec<u8>)> = Vec::new();
        let mut forms: Vec<(ObjectId, Option<ObjectId>)> = Vec::new();
        let mut set: Vec<ObjectId> = Vec::new();
        while let Some(operation) = parser.next_operation() {
            let operands = operation.operands;
            let mut strings: Vec<&[u8]> = Vec::new();
            match operation.operator {
                Operator::Save => saved.push(current),
                Operator::Restore => {
                    if let Some(font) = saved.pop() {
                        current = font;
                    }
                }
                Operator::SetFont => {
                    current = operands
                        .first()
                        .and_then(Object::as_name)
                        .and_then(|name| fonts.get(name.as_bytes()))
                        .and_then(Object::as_reference);
                    set.extend(current);
                }
                Operator::ShowText | Operator::NextLineShowText => {
                    strings.extend(
                        operands
                            .last()
                            .and_then(Object::as_string)
                            .map(|s| s.as_bytes()),
                    );
                }
                Operator::NextLineShowTextSpaced => {
                    strings.extend(
                        operands
                            .get(2)
                            .and_then(Object::as_string)
                            .map(|s| s.as_bytes()),
                    );
                }
                Operator::ShowTextAdjusted => {
                    if let Some(items) = operands.first().and_then(Object::as_array) {
                        strings.extend(
                            items
                                .iter()
                                .filter_map(Object::as_string)
                                .map(|s| s.as_bytes()),
                        );
                    }
                }
                Operator::PaintXObject => {
                    if let Some(id) = operands
                        .first()
                        .and_then(Object::as_name)
                        .and_then(|name| xobjects.get(name.as_bytes()))
                        .and_then(Object::as_reference)
                    {
                        forms.push((id, current));
                    }
                }
                _ => {}
            }
            if let Some(font) = current {
                for string in strings {
                    shown.push((font, string.to_vec()));
                }
            }
        }
        let damaged = !parser.diagnostics().is_empty();
        set.sort_unstable();
        set.dedup();
        for id in set {
            self.load_font(uses, id, resources, depth, limits)?;
        }
        for (font, bytes) in shown {
            self.load_font(uses, font, resources, depth, limits)?;
            if let Some(Some(loaded)) = uses.fonts.get(&font) {
                let codes = uses.codes.entry(font).or_default();
                let mut rest = &bytes[..];
                while let Some((code, length)) = loaded.next_code(rest) {
                    codes.insert(code);
                    rest = rest.get(length.max(1)..).unwrap_or_default();
                }
            }
        }
        for (form, font) in forms {
            self.walk_form(uses, form, resources, font, depth + 1, limits)?;
        }
        if damaged {
            self.exclude(uses, resources, depth)?;
        }
        Ok(())
    }

    // Follows the form `id`, drawn by content with `inherited` resources.
    fn walk_form(
        &mut self,
        uses: &mut Uses,
        id: ObjectId,
        inherited: &Dictionary,
        font: Option<ObjectId>,
        depth: usize,
        limits: Limits,
    ) -> Result<()> {
        if !uses.forms.insert((id, font)) {
            return Ok(());
        }
        let Object::Stream(stream) = self.object(id)? else {
            return Ok(());
        };
        let form = stream.dictionary();
        let is_form = form
            .get("Subtype")
            .and_then(Object::as_name)
            .is_none_or(|subtype| subtype.as_bytes() == b"Form");
        if !is_form {
            return Ok(());
        }
        let resources = match form.get("Resources").cloned() {
            Some(entry) => self.dictionary_of(Some(entry))?,
            None => inherited.clone(),
        };
        match self.decoded(id, limits)? {
            Some(data) => self.walk_content(uses, &data, &resources, font, depth, limits),
            None => self.exclude(uses, &resources, depth),
        }
    }

    // Follows what `resources` holds that draws on its own: tiling patterns,
    // and the forms of soft masks.
    fn walk_resources(
        &mut self,
        uses: &mut Uses,
        resources: &Dictionary,
        depth: usize,
        limits: Limits,
    ) -> Result<()> {
        let patterns = self.sub_dictionary(resources, "Pattern")?;
        for (_, entry) in patterns.iter() {
            let Some(id) = entry.as_reference() else {
                continue;
            };
            if !uses.walked.insert(id) {
                continue;
            }
            if let Object::Stream(stream) = self.object(id)? {
                let own = self.dictionary_of(stream.dictionary().get("Resources").cloned())?;
                match self.decoded(id, limits)? {
                    Some(data) => self.walk_content(uses, &data, &own, None, depth + 1, limits)?,
                    None => self.exclude(uses, &own, depth + 1)?,
                }
            }
        }
        let states = self.sub_dictionary(resources, "ExtGState")?;
        for (_, entry) in states.iter() {
            let state = self.dictionary_of(Some(entry.clone()))?;
            let mask = self.dictionary_of(state.get("SMask").cloned())?;
            if let Some(group) = mask.get("G").and_then(Object::as_reference) {
                self.walk_form(uses, group, resources, None, depth + 1, limits)?;
            }
        }
        Ok(())
    }

    // Reads font `id` once; a Type 3 font's glyphs are followed too.
    fn load_font(
        &mut self,
        uses: &mut Uses,
        id: ObjectId,
        resources: &Dictionary,
        depth: usize,
        limits: Limits,
    ) -> Result<()> {
        if uses.fonts.contains_key(&id) {
            return Ok(());
        }
        let Object::Dictionary(dictionary) = self.object(id)? else {
            uses.fonts.insert(id, None);
            return Ok(());
        };
        let mut diagnostics = Diagnostics::new(limits.max_diagnostics);
        let resolver = self.document.resolver();
        let font =
            Font::read(resolver, &dictionary, limits, 0, &mut diagnostics).map(|mut font| {
                font.set_render_program(read_render_program(self.document.resolver(), &dictionary));
                Arc::new(font)
            });
        let type3 = font.as_ref().is_some_and(|font| font.is_type3());
        uses.fonts.insert(id, font);
        if type3 {
            let own = match dictionary.get("Resources").cloned() {
                Some(entry) => self.dictionary_of(Some(entry))?,
                None => resources.clone(),
            };
            let procedures = self.dictionary_of(dictionary.get("CharProcs").cloned())?;
            for (_, entry) in procedures.iter() {
                let Some(glyph) = entry.as_reference() else {
                    continue;
                };
                match self.decoded(glyph, limits)? {
                    Some(data) => self.walk_content(uses, &data, &own, None, depth + 1, limits)?,
                    None => self.exclude(uses, &own, depth + 1)?,
                }
            }
        }
        Ok(())
    }

    // Follows the appearances of the annotations of `page`.
    fn walk_annotations(
        &mut self,
        uses: &mut Uses,
        page: &Dictionary,
        limits: Limits,
    ) -> Result<()> {
        let annotations = match page.get("Annots") {
            Some(Object::Reference(id)) => self.object(*id)?,
            Some(other) => other.clone(),
            None => return Ok(()),
        };
        for entry in annotations.as_array().unwrap_or_default() {
            let annotation = self.dictionary_of(Some(entry.clone()))?;
            let appearances = self.dictionary_of(annotation.get("AP").cloned())?;
            for key in ["N", "R", "D"] {
                let streams = match appearances.get(key) {
                    Some(Object::Reference(id)) => match self.object(*id)? {
                        Object::Stream(_) => vec![*id],
                        Object::Dictionary(states) => states
                            .iter()
                            .filter_map(|(_, s)| s.as_reference())
                            .collect(),
                        _ => Vec::new(),
                    },
                    Some(Object::Dictionary(states)) => states
                        .iter()
                        .filter_map(|(_, s)| s.as_reference())
                        .collect(),
                    _ => Vec::new(),
                };
                for id in streams {
                    self.walk_form(uses, id, &Dictionary::new(), None, 1, limits)?;
                }
            }
        }
        Ok(())
    }

    // Marks the fonts `resources` holds, and those of the forms, patterns and
    // Type 3 fonts in it, as ones not to subset.
    fn exclude(&mut self, uses: &mut Uses, resources: &Dictionary, depth: usize) -> Result<()> {
        if depth > MAX_DEPTH {
            return Ok(());
        }
        let fonts = self.sub_dictionary(resources, "Font")?;
        let mut inner = Vec::new();
        for (_, entry) in fonts.iter() {
            let Some(id) = entry.as_reference() else {
                continue;
            };
            uses.excluded.insert(id);
            if uses.excluded_walked.insert(id)
                && let Object::Dictionary(font) = self.object(id)?
                && let Some(own) = font.get("Resources").cloned()
            {
                inner.push(own);
            }
        }
        for key in ["XObject", "Pattern"] {
            let entries = self.sub_dictionary(resources, key)?;
            for (_, entry) in entries.iter() {
                let Some(id) = entry.as_reference() else {
                    continue;
                };
                if uses.excluded_walked.insert(id)
                    && let Object::Stream(stream) = self.object(id)?
                    && let Some(own) = stream.dictionary().get("Resources").cloned()
                {
                    inner.push(own);
                }
            }
        }
        for own in inner {
            let own = self.dictionary_of(Some(own))?;
            self.exclude(uses, &own, depth + 1)?;
        }
        Ok(())
    }

    // Where the program of font `id` is: for a composite font, in its
    // descendant's descriptor. `None` if it has none, or not as a stream of
    // its own.
    fn holder(&mut self, id: ObjectId) -> Result<Option<Holder>> {
        let Object::Dictionary(font) = self.object(id)? else {
            return Ok(None);
        };
        let holder = match self.descendant(&font)? {
            Some(descendant) => descendant,
            None => font,
        };
        let descriptor = self.dictionary_of(holder.get("FontDescriptor").cloned())?;
        let program = ["FontFile", "FontFile2", "FontFile3"]
            .iter()
            .find_map(|key| descriptor.get(key))
            .and_then(Object::as_reference);
        Ok(program.map(|program| Holder { program }))
    }

    // The descendant font of a composite font.
    fn descendant(&mut self, font: &Dictionary) -> Result<Option<Dictionary>> {
        let composite = font
            .get("Subtype")
            .and_then(Object::as_name)
            .is_some_and(|subtype| subtype.as_bytes() == b"Type0");
        if !composite {
            return Ok(None);
        }
        let descendants = match font.get("DescendantFonts") {
            Some(Object::Reference(id)) => self.object(*id)?,
            Some(other) => other.clone(),
            None => return Ok(None),
        };
        let first = descendants
            .as_array()
            .and_then(|items| items.first())
            .cloned();
        Ok(Some(self.dictionary_of(first)?))
    }

    // Gives font `id`, its descendant font and their descriptors the subset
    // prefix `tag`, and takes out the lists of glyphs descriptors may have,
    // which no longer hold.
    fn rename(&mut self, id: ObjectId, tag: &str) -> Result<()> {
        let Object::Dictionary(mut font) = self.object(id)? else {
            return Ok(());
        };
        retag(&mut font, "BaseFont", tag);
        let composite = font
            .get("Subtype")
            .and_then(Object::as_name)
            .is_some_and(|subtype| subtype.as_bytes() == b"Type0");
        if composite {
            let (array_id, mut descendants) = match font.get("DescendantFonts") {
                Some(Object::Reference(array)) => (Some(*array), self.object(*array)?),
                Some(other) => (None, other.clone()),
                None => (None, Object::Null),
            };
            if let Object::Array(items) = &mut descendants
                && let Some(first) = items.first_mut()
            {
                match first {
                    Object::Reference(descendant) => {
                        let descendant = *descendant;
                        if let Object::Dictionary(mut dictionary) = self.object(descendant)? {
                            retag(&mut dictionary, "BaseFont", tag);
                            self.retag_descriptor(&mut dictionary, tag)?;
                            self.set(descendant, Object::Dictionary(dictionary));
                        }
                    }
                    Object::Dictionary(dictionary) => {
                        retag(dictionary, "BaseFont", tag);
                        self.retag_descriptor(dictionary, tag)?;
                    }
                    _ => {}
                }
                match array_id {
                    Some(array) => self.set(array, descendants),
                    None => {
                        font.insert(Name::from("DescendantFonts"), descendants);
                    }
                }
            }
        } else {
            self.retag_descriptor(&mut font, tag)?;
        }
        self.set(id, Object::Dictionary(font));
        Ok(())
    }

    fn retag_descriptor(&mut self, font: &mut Dictionary, tag: &str) -> Result<()> {
        let fix = |descriptor: &mut Dictionary| {
            retag(descriptor, "FontName", tag);
            descriptor.remove("CIDSet");
            descriptor.remove("CharSet");
        };
        match font.get("FontDescriptor").cloned() {
            Some(Object::Reference(id)) => {
                if let Object::Dictionary(mut descriptor) = self.object(id)? {
                    fix(&mut descriptor);
                    self.set(id, Object::Dictionary(descriptor));
                }
            }
            Some(Object::Dictionary(mut descriptor)) => {
                fix(&mut descriptor);
                font.insert(Name::from("FontDescriptor"), Object::Dictionary(descriptor));
            }
            _ => {}
        }
        Ok(())
    }
}

// The entries of a font program stream for `subset`, compressed with Flate.
fn set_program_entries(dictionary: &mut Dictionary, subset: &SubsetProgram) {
    for key in ["Filter", "DecodeParms", "DL", "Length"] {
        dictionary.remove(key);
    }
    dictionary.insert(
        Name::from("Filter"),
        Object::Name(Name::from("FlateDecode")),
    );
    match subset.lengths {
        Some(lengths) => {
            for (key, length) in ["Length1", "Length2", "Length3"].into_iter().zip(lengths) {
                dictionary.insert(Name::from(key), Object::Integer(length as i64));
            }
        }
        None if dictionary.contains_key("Length1") => {
            dictionary.insert(
                Name::from("Length1"),
                Object::Integer(subset.data.len() as i64),
            );
        }
        None => {}
    }
}

// Six capital letters made from `data`, the same for the same subset.
fn tag(data: &[u8]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &byte in data {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
    }
    (0..6)
        .map(|i| (b'A' + ((hash >> (i * 8)) % 26) as u8) as char)
        .collect()
}

// `name` with the subset prefix `tag`, unless it has one already.
fn retag(dictionary: &mut Dictionary, key: &str, tag: &str) {
    let Some(Object::Name(name)) = dictionary.get(key) else {
        return;
    };
    let bytes = name.as_bytes();
    let tagged =
        bytes.len() > 7 && bytes[6] == b'+' && bytes[..6].iter().all(u8::is_ascii_uppercase);
    if tagged {
        return;
    }
    let mut new = tag.as_bytes().to_vec();
    new.push(b'+');
    new.extend_from_slice(bytes);
    dictionary.insert(Name::from(key), Object::Name(Name::new(new)));
}
