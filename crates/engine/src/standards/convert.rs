//! Converting a document to PDF/A: see [`convert_to_pdfa`].
//!
//! The conversion changes what a program can change without changing how the
//! pages look: it writes the XMP metadata that says the level, adds an output
//! intent, embeds the standard fonts with the bundled fonts that have their
//! metrics, takes out what PDF/A forbids (scripts, actions that run things,
//! additional actions, attached files that aren't allowed, transfer
//! functions...), compresses LZW streams with Flate again and sets the flags
//! annotations need. What it can't change (transparency in PDF/A-1, fonts it
//! doesn't have, missing tags at level a...) is left as it is, and the check of
//! the file written says what remains.

use std::collections::{HashMap, HashSet, VecDeque};

use super::pdfa::{
    ANNOTATIONS_1, ANNOTATIONS_2, BLEND_MODES, FORBIDDEN_ACTIONS_1, FORBIDDEN_ACTIONS_2,
    NAMED_ACTIONS, RENDERING_INTENTS, embedded_is_pdfa,
};
use super::{PdfaLevel, Report, check_pdfa};
use crate::base::{Limits, Result, deadline};
use crate::document::{Date, Document, decode_text_string, parse_date};
use crate::filters::{ImageFilter, decode_data, decode_image_data, deflate_zlib};
use crate::fonts::{BaseEncoding, GlyphList, StandardFont, glyph_to_unicode};
use crate::render::standard_program;
use crate::syntax::{Dictionary, Name, Object, ObjectId, PdfString, StringFormat};
use crate::writer::{Editor, EmbeddedFont, SaveOptions};

// How deep values inside values are followed.
const MAX_DEPTH: usize = 32;

/// The keys of the information dictionary that PDF/A-1 asks the XMP metadata
/// to repeat, with the XMP property each one is.
const INFO_TEXT: [&str; 6] = [
    "Title", "Author", "Subject", "Keywords", "Creator", "Producer",
];

/// What [`convert_to_pdfa`] did, and what the file it wrote is.
#[derive(Debug, Clone)]
pub struct PdfaConversion {
    /// The file written.
    pub data: Vec<u8>,
    /// What was changed, by kind, in the order first done: a name, such as
    /// `fonts-embedded`, and how many times.
    pub changes: Vec<(&'static str, usize)>,
    /// The check of the file written against the level asked for: what the
    /// conversion couldn't fix.
    pub report: Report,
}

/// Converts `document` to the PDF/A `level`, and checks the file written.
///
/// The pages look as they did. The changes, by name:
///
/// - `metadata`: the XMP metadata, written again from the document information
///   with the part and conformance, uncompressed.
/// - `output-intent`: an output intent with an sRGB profile, when the file
///   has no usable PDF/A one.
/// - `fonts-embedded`: Helvetica, Times and Courier (and Arial, Times New
///   Roman, Courier New) that weren't embedded, embedded as the bundled
///   Liberation fonts that have their metrics.
/// - `scripts`: the document's JavaScript.
/// - `actions`: actions PDF/A forbids (launching, JavaScript, sounds...),
///   and in PDF/A-2 and 3 the actions of form fields' widgets.
/// - `additional-actions`: every `/AA`.
/// - `annotations-removed`: annotations of kinds PDF/A forbids, and hidden ones.
/// - `annotations`: annotations set to print, with only their normal
///   appearance.
/// - `attachments`: attached files PDF/A-1 forbids, or that PDF/A-2 forbids
///   since they aren't PDF/A files.
/// - `attachments-described`: attached files given the names, relationship
///   and media type PDF/A asks for.
/// - `lzw`: streams compressed with LZW, compressed with Flate instead.
/// - `graphics-states`: transfer functions, halftones and rendering intents.
/// - `images`: interpolation, alternates, OPI and rendering intents.
/// - `forms`: OPI, references to other files and PostScript.
/// - `layers`: layers taken out (PDF/A-1) or their configurations named.
/// - `interactive-form`: XFA and `/NeedAppearances` taken out.
/// - `signatures`: digital signatures, which no longer sign the file
///   written, and the permissions they gave (the fields stay, unsigned).
/// - `catalog`: presentations and `/NeedsRendering`.
/// - `information`: control characters taken out of the document information.
/// - `marked`: the tagged file said to be tagged (`/MarkInfo`).
///
/// A file saved by the conversion is not encrypted, has a file identifier, a
/// header of PDF 1.4 (PDF/A-1) or 1.7 and, for PDF/A-1, no object streams. It is an error if the document can't be
/// edited (it is locked) or the file written can't be read again.
pub fn convert_to_pdfa(document: &mut Document<'_>, level: PdfaLevel) -> Result<PdfaConversion> {
    let limits = document.limits();
    let mut editor = Editor::new(document)?;
    let mut converter = Converter {
        editor: &mut editor,
        level,
        limits,
        changes: Vec::new(),
        programs: HashMap::new(),
    };
    converter.run()?;
    let changes = converter.changes;
    // PDF/A-1 is based on PDF 1.4, PDF/A-2 and 3 on PDF 1.7: the header
    // says that version, and the catalog no other.
    if level.part == 1 {
        editor.set_version(1, 4);
    } else {
        editor.set_version(1, 7);
    }
    let options = SaveOptions {
        object_streams: (level.part == 1).then_some(false),
        ..SaveOptions::default()
    };
    let (data, _) = editor.save_with_options(&options)?;
    let report = {
        let mut converted = Document::open(&data)?;
        check_pdfa(&mut converted, Some(level))
    };
    Ok(PdfaConversion {
        data,
        changes,
        report,
    })
}

struct Converter<'e, 'd, 'a> {
    editor: &'e mut Editor<'d, 'a>,
    level: PdfaLevel,
    limits: Limits,
    changes: Vec<(&'static str, usize)>,
    // The fonts embedded already: the program read, and its stream.
    programs: HashMap<StandardFont, (EmbeddedFont, ObjectId)>,
}

fn name_of(dictionary: &Dictionary, key: &str) -> Option<Vec<u8>> {
    dictionary
        .get(key)
        .and_then(Object::as_name)
        .map(|n| n.as_bytes().to_vec())
}

fn name(text: &str) -> Object {
    Object::Name(Name::from(text))
}

fn text(value: &str) -> Object {
    let bytes = if value.is_ascii() {
        value.as_bytes().to_vec()
    } else {
        let mut bytes = vec![0xFE, 0xFF];
        for unit in value.encode_utf16() {
            bytes.extend_from_slice(&unit.to_be_bytes());
        }
        bytes
    };
    Object::String(PdfString::new(bytes, StringFormat::Literal))
}

// The references inside `object`, in the order they appear.
fn references(object: &Object, found: &mut Vec<ObjectId>) {
    match object {
        Object::Reference(id) => found.push(*id),
        Object::Array(items) => items.iter().for_each(|item| references(item, found)),
        Object::Dictionary(dictionary) => dictionary
            .iter()
            .for_each(|(_, value)| references(value, found)),
        Object::Stream(stream) => stream
            .dictionary()
            .iter()
            .for_each(|(_, value)| references(value, found)),
        _ => {}
    }
}

impl Converter<'_, '_, '_> {
    fn note(&mut self, change: &'static str) {
        match self.changes.iter_mut().find(|(name, _)| *name == change) {
            Some((_, count)) => *count += 1,
            None => self.changes.push((change, 1)),
        }
    }

    fn resolve(&mut self, value: Option<&Object>) -> Result<Object> {
        match value {
            Some(Object::Reference(id)) => self.editor.object(*id),
            Some(value) => Ok(value.clone()),
            None => Ok(Object::Null),
        }
    }

    fn dictionary(&mut self, value: Option<&Object>) -> Result<Dictionary> {
        Ok(match self.resolve(value)? {
            Object::Dictionary(dictionary) => dictionary,
            Object::Stream(stream) => stream.dictionary().clone(),
            _ => Dictionary::new(),
        })
    }

    // The data of stream `id` with its filters decoded, if they can be.
    fn decoded(&mut self, id: ObjectId) -> Option<Vec<u8>> {
        let Ok(Object::Stream(stream)) = self.editor.object(id) else {
            return None;
        };
        let data = self.editor.stream_data(id).ok()?;
        decode_data(stream.dictionary(), &data, 0, self.limits)
            .ok()
            .map(|decoded| decoded.data)
    }

    fn run(&mut self) -> Result<()> {
        self.metadata()?;
        self.output_intent()?;
        self.catalog()?;
        self.objects()
    }

    // The XMP metadata, written from the document information.
    fn metadata(&mut self) -> Result<()> {
        let info = match self.editor.info() {
            Some(id) => self.editor.object(id)?.as_dictionary().cloned(),
            None => None,
        }
        .unwrap_or_default();
        let mut values: Vec<(&str, String)> = Vec::new();
        for key in INFO_TEXT {
            let Some(value) = info.get(key).and_then(Object::as_string) else {
                continue;
            };
            let value = decode_text_string(value.as_bytes());
            // XML can't hold control characters.
            let clean: String = value
                .chars()
                .filter(|&c| !c.is_control() || matches!(c, '\t' | '\n' | '\r'))
                .collect();
            if clean != value {
                self.editor.set_info_text(key, Some(&clean))?;
                self.note("information");
            }
            if !clean.trim().is_empty() {
                values.push((key, clean));
            }
        }
        let mut dates: Vec<(&str, Date)> = Vec::new();
        for key in ["CreationDate", "ModDate"] {
            if let Some(date) = info
                .get(key)
                .and_then(Object::as_string)
                .and_then(|s| parse_date(&decode_text_string(s.as_bytes())))
            {
                dates.push((key, date));
            }
        }
        let xml = xmp(self.level, &values, &dates);
        self.editor.set_xmp(Some(&xml))?;
        self.note("metadata");
        Ok(())
    }

    // An output intent for PDF/A with a profile that can be read, or else one
    // with an sRGB profile in place of every output intent.
    fn output_intent(&mut self) -> Result<()> {
        let catalog_id = self.editor.catalog();
        let mut catalog = self
            .editor
            .object(catalog_id)?
            .as_dictionary()
            .cloned()
            .unwrap_or_default();
        let intents = self.resolve(catalog.get("OutputIntents"))?;
        let intents = intents.as_array().unwrap_or_default().to_vec();
        let mut usable = None;
        let mut profiles = HashSet::new();
        for intent in &intents {
            let dictionary = self.dictionary(Some(intent))?;
            let profile = dictionary
                .get("DestOutputProfile")
                .and_then(Object::as_reference);
            if let Some(profile) = profile {
                profiles.insert(profile);
            }
            let is_pdfa = name_of(&dictionary, "S").is_some_and(|s| s == b"GTS_PDFA1");
            if !is_pdfa || usable.is_some() {
                continue;
            }
            let Some(profile) = profile else { continue };
            let Some(data) = self.decoded(profile) else {
                continue;
            };
            let limit = if self.level.part == 1 { 2 } else { 4 };
            let good = data.len() >= 128
                && &data[36..40] == b"acsp"
                && data[8] <= limit
                && matches!(&data[12..16], b"prtr" | b"mntr");
            if good {
                usable = Some(intent.clone());
            }
        }
        match usable {
            // PDF/A-2 and 3 ask every output intent to have the same profile.
            Some(_) if self.level.part == 1 || profiles.len() <= 1 => return Ok(()),
            Some(intent) => {
                catalog.insert(Name::from("OutputIntents"), Object::Array(vec![intent]));
            }
            None => {
                let mut stream = Dictionary::new();
                stream.insert(Name::from("N"), Object::Integer(3));
                let profile = self.editor.add_stream(stream, srgb_profile());
                let mut intent = Dictionary::new();
                intent.insert(Name::from("Type"), name("OutputIntent"));
                intent.insert(Name::from("S"), name("GTS_PDFA1"));
                intent.insert(Name::from("OutputConditionIdentifier"), text("sRGB"));
                intent.insert(Name::from("Info"), text("ozaru sRGB"));
                intent.insert(Name::from("DestOutputProfile"), Object::Reference(profile));
                catalog.insert(
                    Name::from("OutputIntents"),
                    Object::Array(vec![Object::Dictionary(intent)]),
                );
            }
        }
        self.editor.set(catalog_id, Object::Dictionary(catalog));
        self.note("output-intent");
        Ok(())
    }

    // The catalog's own entries: scripts, files, presentations, forms, layers.
    fn catalog(&mut self) -> Result<()> {
        let id = self.editor.catalog();
        let mut catalog = self
            .editor
            .object(id)?
            .as_dictionary()
            .cloned()
            .unwrap_or_default();
        let part = self.level.part;

        if let Some(names) = catalog.get("Names").cloned() {
            let mut dictionary = self.dictionary(Some(&names))?;
            if dictionary.remove("JavaScript").is_some() {
                self.note("scripts");
            }
            if part == 1 && dictionary.remove("EmbeddedFiles").is_some() {
                self.note("attachments");
            }
            if part >= 2 && dictionary.remove("AlternatePresentations").is_some() {
                self.note("catalog");
            }
            self.put(&mut catalog, "Names", &names, dictionary)?;
        }
        catalog.remove("Version");
        // Signatures: what they signed is no longer the file, so they are
        // taken out (the fields stay, unsigned), with the permissions they
        // gave.
        if catalog.remove("Perms").is_some() {
            self.note("signatures");
        }
        if part >= 2 && catalog.remove("NeedsRendering").is_some() {
            self.note("catalog");
        }
        if let Some(form) = catalog.get("AcroForm").cloned() {
            let mut dictionary = self.dictionary(Some(&form))?;
            let xfa = dictionary.remove("XFA").is_some();
            let need = dictionary.remove("NeedAppearances").is_some();
            if xfa || need {
                self.note("interactive-form");
                self.put(&mut catalog, "AcroForm", &form, dictionary)?;
            }
        }
        if let Some(properties) = catalog.get("OCProperties").cloned() {
            if part == 1 {
                catalog.remove("OCProperties");
                self.note("layers");
            } else {
                self.layers(&mut catalog, &properties)?;
            }
        }
        if self.level.conformance == 'a' && catalog.contains_key("StructTreeRoot") {
            let mut marked = self.dictionary(catalog.get("MarkInfo"))?;
            if marked.get("Marked").and_then(Object::as_bool) != Some(true) {
                marked.insert(Name::from("Marked"), Object::Boolean(true));
                catalog.insert(Name::from("MarkInfo"), Object::Dictionary(marked));
                self.note("marked");
            }
        }
        self.editor.set(id, Object::Dictionary(catalog));
        Ok(())
    }

    // Writes `dictionary` back where `value` (the entry `key` of `holder`) was:
    // into its object, or into `holder` if it was written there. An empty
    // dictionary takes the entry out.
    fn put(
        &mut self,
        holder: &mut Dictionary,
        key: &str,
        value: &Object,
        dictionary: Dictionary,
    ) -> Result<()> {
        if dictionary.is_empty() {
            holder.remove(key);
            return Ok(());
        }
        match value {
            Object::Reference(id) => self.editor.set(*id, Object::Dictionary(dictionary)),
            _ => {
                holder.insert(Name::from(key), Object::Dictionary(dictionary));
            }
        }
        Ok(())
    }

    // PDF/A-2 and 3: each configuration of the layers has a name and no
    // automatic states.
    fn layers(&mut self, catalog: &mut Dictionary, properties: &Object) -> Result<()> {
        let mut dictionary = self.dictionary(Some(properties))?;
        let mut changed = false;
        let configuration =
            |converter: &mut Self, value: &Object, index: usize| -> Result<Option<Object>> {
                let mut config = converter.dictionary(Some(value))?;
                let mut fixed = false;
                if !config.contains_key("Name") {
                    let label = if index == 0 {
                        "Default".to_string()
                    } else {
                        format!("Configuration {index}")
                    };
                    config.insert(Name::from("Name"), text(&label));
                    fixed = true;
                }
                fixed |= config.remove("AS").is_some();
                if !fixed {
                    return Ok(None);
                }
                match value {
                    Object::Reference(id) => {
                        converter.editor.set(*id, Object::Dictionary(config));
                        Ok(Some(value.clone()))
                    }
                    _ => Ok(Some(Object::Dictionary(config))),
                }
            };
        if let Some(default) = dictionary.get("D").cloned()
            && let Some(fixed) = configuration(self, &default, 0)?
        {
            dictionary.insert(Name::from("D"), fixed);
            changed = true;
        }
        if let Some(configs) = dictionary.get("Configs").cloned() {
            let items = self.resolve(Some(&configs))?;
            let mut items = items.as_array().unwrap_or_default().to_vec();
            let mut any = false;
            for (index, item) in items.iter_mut().enumerate() {
                if let Some(fixed) = configuration(self, item, index + 1)? {
                    *item = fixed;
                    any = true;
                }
            }
            if any {
                dictionary.insert(Name::from("Configs"), Object::Array(items));
                changed = true;
            }
        }
        if changed {
            self.note("layers");
            self.put(catalog, "OCProperties", properties, dictionary)?;
        }
        Ok(())
    }

    // Every object the catalog reaches, each changed as its kind asks.
    fn objects(&mut self) -> Result<()> {
        let catalog = self.editor.catalog();
        let mut queue = VecDeque::from([catalog]);
        let mut seen = HashSet::from([catalog]);
        while let Some(id) = queue.pop_front() {
            deadline::check();
            let object = match self.editor.object(id) {
                Ok(object) => object,
                Err(_) => continue,
            };
            let object = match object {
                Object::Stream(stream) => {
                    let mut dictionary = stream.dictionary().clone();
                    let mut changed = self.fix_dictionary(&mut dictionary, 0)?;
                    let mut data = None;
                    if let Some(recoded) = self.recode(id, &mut dictionary)? {
                        data = Some(recoded);
                        changed = true;
                    }
                    if changed {
                        let data = match data {
                            Some(data) => data,
                            None => self.editor.stream_data(id)?,
                        };
                        self.editor.set_stream(id, dictionary.clone(), data);
                    }
                    Object::Dictionary(dictionary)
                }
                mut object => {
                    if self.fix_value(&mut object, 0)? {
                        self.editor.set(id, object.clone());
                    }
                    object
                }
            };
            let mut found = Vec::new();
            references(&object, &mut found);
            for reference in found {
                if seen.insert(reference) {
                    queue.push_back(reference);
                }
            }
        }
        Ok(())
    }

    // Fixes `value` and the values inside it. Whether anything changed.
    fn fix_value(&mut self, value: &mut Object, depth: usize) -> Result<bool> {
        if depth > MAX_DEPTH {
            return Ok(false);
        }
        match value {
            Object::Dictionary(dictionary) => self.fix_dictionary(dictionary, depth),
            Object::Array(items) => {
                let mut changed = false;
                for item in items.iter_mut() {
                    changed |= self.fix_value(item, depth + 1)?;
                }
                Ok(changed)
            }
            _ => Ok(false),
        }
    }

    // Fixes a dictionary as its kind asks, then the dictionaries inside it.
    fn fix_dictionary(&mut self, dictionary: &mut Dictionary, depth: usize) -> Result<bool> {
        let mut changed = false;
        if dictionary.remove("AA").is_some() {
            self.note("additional-actions");
            changed = true;
        }
        if name_of(dictionary, "FT").is_some_and(|t| t == b"Sig")
            && dictionary.remove("V").is_some()
        {
            self.note("signatures");
            changed = true;
        }
        changed |= self.actions(dictionary)?;
        let kind = name_of(dictionary, "Type");
        let subtype = name_of(dictionary, "Subtype");
        if kind.as_deref() == Some(b"Page") {
            changed |= self.page(dictionary)?;
        }
        if dictionary.contains_key("Rect")
            && subtype.is_some()
            && kind.as_deref().is_none_or(|k| k == b"Annot")
        {
            changed |= self.annotation(dictionary, subtype.as_deref().unwrap_or_default())?;
        }
        if kind.as_deref() == Some(b"Font") || dictionary.contains_key("BaseFont") {
            changed |= self.font(dictionary)?;
            changed |= self.font_entries(dictionary)?;
        }
        match subtype.as_deref() {
            Some(b"Image") => changed |= self.image(dictionary),
            Some(b"Form") => changed |= self.form(dictionary),
            _ => {}
        }
        if kind.as_deref().is_none_or(|k| k == b"ExtGState") {
            changed |= self.graphics_state(dictionary)?;
        }
        if dictionary.contains_key("HalftoneType") && dictionary.remove("HalftoneName").is_some() {
            self.note("graphics-states");
            changed = true;
        }
        if dictionary.contains_key("EF") {
            changed |= self.file_specification(dictionary)?;
        }
        if kind.as_deref() == Some(b"EmbeddedFile")
            && self.level.part >= 3
            && !dictionary.contains_key("Subtype")
        {
            dictionary.insert(Name::from("Subtype"), name("application/octet-stream"));
            self.note("attachments-described");
            changed = true;
        }
        for value in dictionary.values_mut() {
            if matches!(value, Object::Dictionary(_) | Object::Array(_)) {
                changed |= self.fix_value(value, depth + 1)?;
            }
        }
        Ok(changed)
    }

    // Whether the action `value` is one PDF/A forbids.
    fn forbidden(&mut self, value: &Object) -> Result<bool> {
        let action = self.dictionary(Some(value))?;
        let Some(kind) = name_of(&action, "S") else {
            return Ok(false);
        };
        if action.contains_key("K") || name_of(&action, "Type").is_some_and(|t| t != b"Action") {
            return Ok(false);
        }
        if FORBIDDEN_ACTIONS_1.contains(&kind.as_slice())
            || (self.level.part >= 2 && FORBIDDEN_ACTIONS_2.contains(&kind.as_slice()))
        {
            return Ok(true);
        }
        if kind == b"Named" {
            let named = name_of(&action, "N").unwrap_or_default();
            return Ok(!NAMED_ACTIONS.contains(&named.as_slice()));
        }
        Ok(false)
    }

    // Takes out the actions PDF/A forbids that `dictionary` runs.
    fn actions(&mut self, dictionary: &mut Dictionary) -> Result<bool> {
        let mut changed = false;
        for key in ["A", "OpenAction", "Next"] {
            let Some(value) = dictionary.get(key).cloned() else {
                continue;
            };
            let resolved = self.resolve(Some(&value))?;
            if let Object::Array(items) = &resolved {
                // A list of actions to run one after another.
                if key != "Next" {
                    continue;
                }
                let mut kept = Vec::new();
                for item in items {
                    if self.forbidden(item)? {
                        self.note("actions");
                    } else {
                        kept.push(item.clone());
                    }
                }
                if kept.len() != items.len() {
                    dictionary.insert(Name::from(key), Object::Array(kept));
                    changed = true;
                }
            } else if self.forbidden(&value)? {
                dictionary.remove(key);
                self.note("actions");
                changed = true;
            }
        }
        Ok(changed)
    }

    // A page: its resources its own, no presentation steps, and only the
    // annotations PDF/A allows, without hidden ones.
    fn page(&mut self, page: &mut Dictionary) -> Result<bool> {
        let mut changed = false;
        if !page.contains_key("Resources") {
            // PDF/A-2 asks each content stream for resources of its own: those
            // the page inherits are written in it.
            let mut parent = page.get("Parent").cloned();
            for _ in 0..MAX_DEPTH {
                let Some(Object::Reference(id)) = parent else {
                    break;
                };
                let Ok(Object::Dictionary(node)) = self.editor.object(id) else {
                    break;
                };
                if let Some(resources) = node.get("Resources") {
                    page.insert(Name::from("Resources"), resources.clone());
                    self.note("resources");
                    changed = true;
                    break;
                }
                parent = node.get("Parent").cloned();
            }
        }
        if self.level.part >= 2 && page.remove("PresSteps").is_some() {
            self.note("catalog");
            changed = true;
        }
        let Some(annotations) = page.get("Annots").cloned() else {
            return Ok(changed);
        };
        let items = self.resolve(Some(&annotations))?;
        let items = items.as_array().unwrap_or_default().to_vec();
        let mut kept = Vec::with_capacity(items.len());
        for item in &items {
            let annotation = self.dictionary(Some(item))?;
            let subtype = name_of(&annotation, "Subtype").unwrap_or_default();
            let allowed = ANNOTATIONS_1.contains(&subtype.as_slice())
                || (self.level.part >= 2 && ANNOTATIONS_2.contains(&subtype.as_slice()));
            let flags = annotation
                .get("F")
                .and_then(Object::as_integer)
                .unwrap_or(0);
            // Hidden: shown neither on screen nor printed, so the pages look
            // the same without it.
            let hidden = subtype != b"Popup" && flags & (2 | 32) != 0;
            if allowed && !hidden {
                kept.push(item.clone());
            } else {
                self.note("annotations-removed");
            }
        }
        if kept.len() != items.len() {
            if kept.is_empty() {
                page.remove("Annots");
            } else {
                page.insert(Name::from("Annots"), Object::Array(kept));
            }
            changed = true;
        }
        Ok(changed)
    }

    // An annotation: printed, only its normal appearance, opaque in PDF/A-1.
    fn annotation(&mut self, annotation: &mut Dictionary, subtype: &[u8]) -> Result<bool> {
        let mut changed = false;
        // PDF/A-2 and 3 don't let a form field's widget run an action.
        if self.level.part >= 2 && subtype == b"Widget" && annotation.remove("A").is_some() {
            self.note("actions");
            changed = true;
        }
        if subtype != b"Popup" {
            let flags = annotation
                .get("F")
                .and_then(Object::as_integer)
                .unwrap_or(0);
            let mut wanted = (flags | 4) & !1;
            if self.level.part >= 2 {
                wanted &= !256;
                if subtype == b"Text" {
                    wanted |= 8 | 16;
                }
            }
            if wanted != flags {
                annotation.insert(Name::from("F"), Object::Integer(wanted));
                changed = true;
            }
        }
        if self.level.part == 1
            && annotation
                .get("CA")
                .and_then(Object::as_number)
                .is_some_and(|alpha| alpha != 1.0)
        {
            annotation.remove("CA");
            changed = true;
        }
        if let Some(appearance) = annotation.get("AP").cloned() {
            let mut dictionary = self.dictionary(Some(&appearance))?;
            let down = dictionary.remove("D").is_some();
            let rollover = dictionary.remove("R").is_some();
            if down || rollover {
                if dictionary.is_empty() {
                    annotation.remove("AP");
                } else if let Object::Reference(id) = appearance {
                    self.editor.set(id, Object::Dictionary(dictionary));
                } else {
                    annotation.insert(Name::from("AP"), Object::Dictionary(dictionary));
                }
                changed = true;
            }
        }
        if changed {
            self.note("annotations");
        }
        Ok(changed)
    }

    // A graphics state: no transfer functions, halftones PDF/A allows, known
    // rendering intents and blend modes.
    fn graphics_state(&mut self, state: &mut Dictionary) -> Result<bool> {
        let mut changed = false;
        if state.remove("TR").is_some() {
            changed = true;
        }
        if let Some(tr2) = state.get("TR2")
            && tr2.as_name().is_none_or(|n| n.as_bytes() != b"Default")
        {
            state.insert(Name::from("TR2"), name("Default"));
            changed = true;
        }
        if let Some(intent) = state.get("RI")
            && intent
                .as_name()
                .is_some_and(|n| !RENDERING_INTENTS.contains(&n.as_bytes()))
        {
            state.insert(Name::from("RI"), name("RelativeColorimetric"));
            changed = true;
        }
        if state.remove("HTP").is_some() {
            changed = true;
        }
        if self.level.part >= 2 {
            if let Some(halftone) = state.get("HT").cloned() {
                let dictionary = self.dictionary(Some(&halftone))?;
                let kind = dictionary.get("HalftoneType").and_then(Object::as_integer);
                if halftone.as_name().is_none() && !matches!(kind, Some(1) | Some(5)) {
                    state.remove("HT");
                    changed = true;
                }
            }
            // Blend modes no reader knows draw as Normal.
            if let Some(Object::Name(mode)) = state.get("BM")
                && !BLEND_MODES.contains(&mode.as_bytes())
            {
                state.insert(Name::from("BM"), name("Normal"));
                changed = true;
            }
        }
        if changed {
            self.note("graphics-states");
        }
        Ok(changed)
    }

    fn image(&mut self, image: &mut Dictionary) -> bool {
        let mut changed = false;
        if image.get("Interpolate").and_then(Object::as_bool) == Some(true) {
            image.remove("Interpolate");
            changed = true;
        }
        changed |= image.remove("Alternates").is_some();
        changed |= image.remove("OPI").is_some();
        if image
            .get("Intent")
            .and_then(Object::as_name)
            .is_some_and(|n| !RENDERING_INTENTS.contains(&n.as_bytes()))
        {
            image.insert(Name::from("Intent"), name("RelativeColorimetric"));
            changed = true;
        }
        if changed {
            self.note("images");
        }
        changed
    }

    fn form(&mut self, form: &mut Dictionary) -> bool {
        let mut changed = form.remove("OPI").is_some();
        // A reference to a page of another file: the form's own content,
        // its proxy, is what readers draw.
        changed |= form.remove("Ref").is_some();
        changed |= form.remove("PS").is_some();
        if name_of(form, "Subtype2").is_some_and(|s| s == b"PS") {
            form.remove("Subtype2");
            changed = true;
        }
        if changed {
            self.note("forms");
        }
        changed
    }

    // An attached file: taken out where PDF/A doesn't allow it, described
    // where it does.
    fn file_specification(&mut self, specification: &mut Dictionary) -> Result<bool> {
        let part = self.level.part;
        let keep = match part {
            1 => false,
            2 => {
                let files = self.dictionary(specification.get("EF"))?;
                files
                    .get("F")
                    .or_else(|| files.get("UF"))
                    .and_then(Object::as_reference)
                    .and_then(|stream| self.decoded(stream))
                    .is_some_and(|data| embedded_is_pdfa(&data))
            }
            _ => true,
        };
        if !keep {
            specification.remove("EF");
            specification.remove("RF");
            self.note("attachments");
            return Ok(true);
        }
        let mut changed = false;
        match (
            specification.get("F").cloned(),
            specification.get("UF").cloned(),
        ) {
            (Some(file), None) => {
                specification.insert(Name::from("UF"), file);
                changed = true;
            }
            (None, Some(file)) => {
                specification.insert(Name::from("F"), file);
                changed = true;
            }
            (None, None) => {
                specification.insert(Name::from("F"), text("attachment"));
                specification.insert(Name::from("UF"), text("attachment"));
                changed = true;
            }
            _ => {}
        }
        if part >= 3 && !specification.contains_key("AFRelationship") {
            specification.insert(Name::from("AFRelationship"), name("Unspecified"));
            changed = true;
        }
        if changed {
            self.note("attachments-described");
        }
        Ok(changed)
    }

    // The data of stream `id` compressed with Flate in place of LZW, its
    // dictionary changed to say so. `None` if it has no LZW, or it can't be
    // decoded.
    fn recode(&mut self, id: ObjectId, dictionary: &mut Dictionary) -> Result<Option<Vec<u8>>> {
        let filters: Vec<Vec<u8>> = match dictionary.get("Filter") {
            Some(Object::Name(filter)) => vec![filter.as_bytes().to_vec()],
            Some(Object::Array(items)) => items
                .iter()
                .filter_map(|i| i.as_name().map(|n| n.as_bytes().to_vec()))
                .collect(),
            _ => return Ok(None),
        };
        if !filters.iter().any(|f| f == b"LZWDecode") {
            return Ok(None);
        }
        let data = self.editor.stream_data(id)?;
        let Ok((decoded, image)) = decode_image_data(dictionary, &data, 0, self.limits) else {
            return Ok(None);
        };
        dictionary.remove("DecodeParms");
        match image {
            None => {
                dictionary.insert(Name::from("Filter"), name("FlateDecode"));
            }
            Some(encoding) => {
                let filter = match encoding.filter {
                    ImageFilter::Dct => "DCTDecode",
                    ImageFilter::Jpx => "JPXDecode",
                    ImageFilter::CcittFax => "CCITTFaxDecode",
                    ImageFilter::Jbig2 => "JBIG2Decode",
                };
                dictionary.insert(
                    Name::from("Filter"),
                    Object::Array(vec![name("FlateDecode"), name(filter)]),
                );
                if let Some(parameters) = encoding.parameters {
                    dictionary.insert(
                        Name::from("DecodeParms"),
                        Object::Array(vec![Object::Null, Object::Dictionary(parameters)]),
                    );
                }
            }
        }
        self.note("lzw");
        Ok(Some(deflate_zlib(&decoded.data, 6)))
    }

    // A standard font that isn't embedded, embedded as the bundled font with
    // its metrics: a TrueType font in WinAnsiEncoding, with the glyphs of the
    // codes the font had in differences.
    fn font(&mut self, font: &mut Dictionary) -> Result<bool> {
        let subtype = name_of(font, "Subtype").unwrap_or_default();
        if !matches!(subtype.as_slice(), b"Type1" | b"MMType1" | b"TrueType") {
            return Ok(false);
        }
        let Some(base) = name_of(font, "BaseFont") else {
            return Ok(false);
        };
        let Some(standard) = StandardFont::from_base_font(&base) else {
            return Ok(false);
        };
        let Some(program) = standard_program(standard) else {
            return Ok(false);
        };
        let descriptor = self.dictionary(font.get("FontDescriptor"))?;
        if ["FontFile", "FontFile2", "FontFile3"]
            .iter()
            .any(|key| descriptor.contains_key(key))
        {
            return Ok(false);
        }

        // The glyph name of each code, as the font has it now.
        let built_in = standard.built_in_encoding();
        let encoding = self.resolve(font.get("Encoding"))?;
        let (base_encoding, differences) = match &encoding {
            Object::Name(n) => (
                BaseEncoding::from_name(n.as_bytes()).unwrap_or(built_in),
                Vec::new(),
            ),
            Object::Dictionary(d) => {
                let base = name_of(d, "BaseEncoding")
                    .and_then(|n| BaseEncoding::from_name(&n))
                    .unwrap_or(built_in);
                let differences = self.resolve(d.get("Differences"))?;
                (base, differences.as_array().unwrap_or_default().to_vec())
            }
            _ => (built_in, Vec::new()),
        };
        let mut names: Vec<Option<Vec<u8>>> = (0..=255u8)
            .map(|code| {
                base_encoding
                    .glyph_name(code)
                    .map(|n| n.as_bytes().to_vec())
            })
            .collect();
        let mut code: Option<usize> = None;
        for item in &differences {
            match item {
                Object::Integer(start) => code = usize::try_from(*start).ok(),
                Object::Name(glyph) => {
                    if let Some(at) = code.filter(|&c| c < 256) {
                        names[at] = Some(glyph.as_bytes().to_vec());
                    }
                    code = code.map(|c| c + 1);
                }
                _ => {}
            }
        }

        if !self.programs.contains_key(&standard) {
            let Ok(embedded) = EmbeddedFont::parse(program) else {
                return Ok(false);
            };
            let mut stream = Dictionary::new();
            stream.insert(Name::from("Length1"), Object::Integer(program.len() as i64));
            stream.insert(Name::from("Filter"), name("FlateDecode"));
            let file = self.editor.add_stream(stream, deflate_zlib(program, 6));
            self.programs.insert(standard, (embedded, file));
        }
        let (embedded, file) = &self.programs[&standard];
        let win = BaseEncoding::WinAnsi;
        let mut written: Vec<Object> = Vec::new();
        let mut last: Option<usize> = None;
        let mut widths: Vec<(usize, f64)> = Vec::new();
        for (code, glyph) in names.iter().enumerate() {
            let Some(glyph) = glyph else { continue };
            let Some(unicode) = glyph_to_unicode(glyph, GlyphList::Adobe) else {
                continue;
            };
            let mut chars = unicode.chars();
            let (Some(character), None) = (chars.next(), chars.next()) else {
                continue;
            };
            let Some(gid) = embedded.glyph(character) else {
                continue;
            };
            widths.push((code, embedded.advance(gid).round()));
            if win.glyph_name(code as u8).map(str::as_bytes) != Some(glyph.as_slice()) {
                if last.is_none_or(|l| l + 1 != code) {
                    written.push(Object::Integer(code as i64));
                }
                written.push(Object::Name(Name::new(glyph)));
                last = Some(code);
            }
        }
        let serif = matches!(
            standard,
            StandardFont::TimesRoman
                | StandardFont::TimesBold
                | StandardFont::TimesItalic
                | StandardFont::TimesBoldItalic
        );
        let font_name = String::from_utf8_lossy(&base).into_owned();
        let descriptor = embedded.simple_descriptor(&font_name, serif, Object::Reference(*file));
        let descriptor = self.editor.add(Object::Dictionary(descriptor));

        font.insert(Name::from("Subtype"), name("TrueType"));
        font.insert(Name::from("FontDescriptor"), Object::Reference(descriptor));
        if written.is_empty() {
            font.insert(Name::from("Encoding"), name("WinAnsiEncoding"));
        } else {
            let mut encoding = Dictionary::new();
            encoding.insert(Name::from("Type"), name("Encoding"));
            encoding.insert(Name::from("BaseEncoding"), name("WinAnsiEncoding"));
            encoding.insert(Name::from("Differences"), Object::Array(written));
            font.insert(Name::from("Encoding"), Object::Dictionary(encoding));
        }
        let has_widths = font.contains_key("Widths")
            && font.contains_key("FirstChar")
            && font.contains_key("LastChar");
        if !has_widths
            && let (Some(&(first, _)), Some(&(last, _))) = (widths.first(), widths.last())
        {
            let mut row = vec![Object::Integer(0); last - first + 1];
            for &(code, width) in &widths {
                row[code - first] = Object::Integer(width as i64);
            }
            font.insert(Name::from("FirstChar"), Object::Integer(first as i64));
            font.insert(Name::from("LastChar"), Object::Integer(last as i64));
            font.insert(Name::from("Widths"), Object::Array(row));
        }
        self.note("fonts-embedded");
        Ok(true)
    }
}

impl Converter<'_, '_, '_> {
    // What an embedded font may lack or have too much of, where the fix
    // doesn't change the glyphs drawn: a TrueType CIDFont's /CIDToGIDMap,
    // Identity when it isn't there, written; and the /Encoding of a symbolic
    // TrueType font. A program with a Unicode (3,1) cmap and a Latin
    // encoding is read through that encoding by readers already: the font is
    // said to be non-symbolic. A program with a symbol (3,0) or Macintosh
    // (1,0) cmap is read by its codes: the encoding, if it has no
    // differences, is taken out.
    fn font_entries(&mut self, font: &mut Dictionary) -> Result<bool> {
        let subtype = name_of(font, "Subtype").unwrap_or_default();
        let mut changed = false;
        if subtype == b"CIDFontType2" && !font.contains_key("CIDToGIDMap") {
            font.insert(Name::from("CIDToGIDMap"), name("Identity"));
            changed = true;
        }
        let descriptor_value = font.get("FontDescriptor").cloned();
        let mut descriptor = self.dictionary(descriptor_value.as_ref())?;
        let flags = descriptor
            .get("Flags")
            .and_then(Object::as_integer)
            .unwrap_or(0);
        let program = descriptor.get("FontFile2").and_then(Object::as_reference);
        if subtype == b"TrueType"
            && flags & 4 != 0
            && font.contains_key("Encoding")
            && let Some(program) = program
        {
            let encoding = self.resolve(font.get("Encoding"))?;
            let (base, differences) = match &encoding {
                Object::Name(n) => (Some(n.as_bytes().to_vec()), false),
                Object::Dictionary(d) => {
                    (name_of(d, "BaseEncoding"), d.contains_key("Differences"))
                }
                _ => (None, false),
            };
            let latin = base
                .as_deref()
                .is_some_and(|b| matches!(b, b"WinAnsiEncoding" | b"MacRomanEncoding"));
            let tables = self
                .decoded(program)
                .map(|data| cmap_encodings(&data))
                .unwrap_or_default();
            if latin && tables.contains(&(3, 1)) {
                descriptor.insert(Name::from("Flags"), Object::Integer((flags & !4) | 32));
                match &descriptor_value {
                    Some(Object::Reference(id)) => {
                        self.editor.set(*id, Object::Dictionary(descriptor));
                    }
                    _ => {
                        font.insert(Name::from("FontDescriptor"), Object::Dictionary(descriptor));
                    }
                }
                changed = true;
            } else if !differences && (tables.contains(&(3, 0)) || tables.contains(&(1, 0))) {
                font.remove("Encoding");
                changed = true;
            }
        }
        if changed {
            self.note("fonts");
        }
        Ok(changed)
    }
}

// The platform and encoding of each subtable of the cmap of TrueType program
// `data`.
fn cmap_encodings(data: &[u8]) -> Vec<(u16, u16)> {
    let u16_at = |at: usize| {
        data.get(at..at + 2)
            .map(|b| u16::from_be_bytes([b[0], b[1]]))
    };
    let u32_at = |at: usize| {
        data.get(at..at + 4)
            .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize)
    };
    let Some(count) = u16_at(4) else {
        return Vec::new();
    };
    let Some(cmap) = (0..usize::from(count)).find_map(|i| {
        let entry = 12 + 16 * i;
        (data.get(entry..entry + 4)? == b"cmap")
            .then(|| u32_at(entry + 8))
            .flatten()
    }) else {
        return Vec::new();
    };
    let tables = u16_at(cmap + 2).unwrap_or(0);
    (0..usize::from(tables))
        .filter_map(|i| Some((u16_at(cmap + 4 + 8 * i)?, u16_at(cmap + 6 + 8 * i)?)))
        .collect()
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
    out
}

fn xmp_date(date: &Date) -> String {
    let mut text = format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
        date.year, date.month, date.day, date.hour, date.minute, date.second
    );
    match date.utc_offset {
        None => {}
        Some(0) => text.push('Z'),
        Some(minutes) => {
            let sign = if minutes < 0 { '-' } else { '+' };
            let minutes = minutes.unsigned_abs();
            text.push_str(&format!("{sign}{:02}:{:02}", minutes / 60, minutes % 60));
        }
    }
    text
}

// The XMP packet of a PDF/A file of `level`, with the document information
// `values` and `dates`.
fn xmp(level: PdfaLevel, values: &[(&str, String)], dates: &[(&str, Date)]) -> String {
    let mut body = String::new();
    body.push_str(&format!("   <pdfaid:part>{}</pdfaid:part>\n", level.part));
    body.push_str(&format!(
        "   <pdfaid:conformance>{}</pdfaid:conformance>\n",
        level.conformance.to_ascii_uppercase()
    ));
    for (key, value) in values {
        let value = escape(value);
        let line = match *key {
            "Title" => format!(
                "   <dc:title><rdf:Alt><rdf:li xml:lang=\"x-default\">{value}</rdf:li></rdf:Alt></dc:title>\n"
            ),
            "Author" => {
                format!("   <dc:creator><rdf:Seq><rdf:li>{value}</rdf:li></rdf:Seq></dc:creator>\n")
            }
            "Subject" => format!(
                "   <dc:description><rdf:Alt><rdf:li xml:lang=\"x-default\">{value}</rdf:li></rdf:Alt></dc:description>\n"
            ),
            "Keywords" => format!("   <pdf:Keywords>{value}</pdf:Keywords>\n"),
            "Creator" => format!("   <xmp:CreatorTool>{value}</xmp:CreatorTool>\n"),
            "Producer" => format!("   <pdf:Producer>{value}</pdf:Producer>\n"),
            _ => continue,
        };
        body.push_str(&line);
    }
    for (key, date) in dates {
        let property = if *key == "CreationDate" {
            "CreateDate"
        } else {
            "ModifyDate"
        };
        body.push_str(&format!(
            "   <xmp:{property}>{}</xmp:{property}>\n",
            xmp_date(date)
        ));
    }
    format!(
        "<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n\
<x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\n\
 <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n\
  <rdf:Description rdf:about=\"\"\n\
    xmlns:pdfaid=\"http://www.aiim.org/pdfa/ns/id/\"\n\
    xmlns:dc=\"http://purl.org/dc/elements/1.1/\"\n\
    xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\"\n\
    xmlns:pdf=\"http://ns.adobe.com/pdf/1.3/\">\n\
{body}  </rdf:Description>\n\
 </rdf:RDF>\n\
</x:xmpmeta>\n\
<?xpacket end=\"w\"?>"
    )
}

fn s15(value: f64) -> [u8; 4] {
    ((value * 65536.0).round() as i32).to_be_bytes()
}

/// A display profile in RGB, ICC version 2.1: white D50, the sRGB primaries
/// adapted to D50, and a gamma of 2.2.
pub(crate) fn srgb_profile() -> Vec<u8> {
    let xyz = |x: f64, y: f64, z: f64| {
        let mut tag = b"XYZ \0\0\0\0".to_vec();
        tag.extend_from_slice(&s15(x));
        tag.extend_from_slice(&s15(y));
        tag.extend_from_slice(&s15(z));
        tag
    };
    let curve = |gamma: f64| {
        let mut tag = b"curv\0\0\0\0".to_vec();
        tag.extend_from_slice(&1u32.to_be_bytes());
        tag.extend_from_slice(&((gamma * 256.0).round() as u16).to_be_bytes());
        tag.extend_from_slice(b"\0\0");
        tag
    };
    let name = b"ozaru sRGB\0";
    let mut description = b"desc\0\0\0\0".to_vec();
    description.extend_from_slice(&(name.len() as u32).to_be_bytes());
    description.extend_from_slice(name);
    description.extend_from_slice(&[0; 8]);
    description.extend_from_slice(&[0; 3]);
    description.extend_from_slice(&[0; 67]);
    description.resize(description.len().div_ceil(4) * 4, 0);
    let mut copyright = b"text\0\0\0\0No copyright, use freely\0".to_vec();
    copyright.resize(copyright.len().div_ceil(4) * 4, 0);
    let tags: [(&[u8; 4], Vec<u8>); 9] = [
        (b"desc", description),
        (b"cprt", copyright),
        (b"wtpt", xyz(0.9642, 1.0, 0.8249)),
        (b"rXYZ", xyz(0.4361, 0.2225, 0.0139)),
        (b"gXYZ", xyz(0.3851, 0.7169, 0.0971)),
        (b"bXYZ", xyz(0.1431, 0.0606, 0.7141)),
        (b"rTRC", curve(2.2)),
        (b"gTRC", curve(2.2)),
        (b"bTRC", curve(2.2)),
    ];
    let offset = 128 + 4 + 12 * tags.len();
    let mut table = (tags.len() as u32).to_be_bytes().to_vec();
    let mut data = Vec::new();
    for (signature, body) in &tags {
        table.extend_from_slice(*signature);
        table.extend_from_slice(&((offset + data.len()) as u32).to_be_bytes());
        table.extend_from_slice(&(body.len() as u32).to_be_bytes());
        data.extend_from_slice(body);
    }
    let size = offset + data.len();
    let mut header = (size as u32).to_be_bytes().to_vec();
    header.extend_from_slice(&[0; 4]);
    header.extend_from_slice(&[2, 0x10, 0, 0]);
    header.extend_from_slice(b"mntrRGB XYZ ");
    for value in [2026u16, 12, 10, 0, 0, 0] {
        header.extend_from_slice(&value.to_be_bytes());
    }
    header.extend_from_slice(b"acsp");
    header.extend_from_slice(&[0; 24]);
    header.extend_from_slice(&[0; 4]);
    header.extend_from_slice(&s15(0.9642));
    header.extend_from_slice(&s15(1.0));
    header.extend_from_slice(&s15(0.8249));
    header.extend_from_slice(&[0; 48]);
    debug_assert_eq!(header.len(), 128);
    header.extend_from_slice(&table);
    header.extend_from_slice(&data);
    header
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_is_a_display_profile_of_version_2() {
        let profile = srgb_profile();
        assert_eq!(
            profile.len(),
            u32::from_be_bytes(profile[..4].try_into().unwrap()) as usize
        );
        assert_eq!(&profile[36..40], b"acsp");
        assert_eq!(&profile[12..20], b"mntrRGB ");
        assert_eq!(profile[8], 2);
    }

    #[test]
    fn dates_are_written_as_xmp_dates() {
        let date = Date {
            year: 2026,
            month: 12,
            day: 10,
            hour: 9,
            minute: 5,
            second: 0,
            utc_offset: Some(-300),
        };
        assert_eq!(xmp_date(&date), "2026-12-10T09:05:00-05:00");
    }

    #[test]
    fn xmp_says_the_level_and_escapes_text() {
        let level = PdfaLevel::new(1, 'b').unwrap();
        let xml = xmp(level, &[("Title", "A & B".to_string())], &[]);
        assert!(xml.contains("<pdfaid:part>1</pdfaid:part>"));
        assert!(xml.contains("<pdfaid:conformance>B</pdfaid:conformance>"));
        assert!(xml.contains("A &amp; B"));
    }
}
