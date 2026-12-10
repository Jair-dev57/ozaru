//! The objects of a new signature: its field and widget, the signature
//! dictionary with room left for the signature, and its look.

use super::Editor;
use crate::base::Result;
use crate::fonts::StandardFont;
use crate::syntax::{Dictionary, Name, Object, ObjectId, PdfString, StringFormat};
use crate::writer::canvas::{Canvas, text_width};
use crate::writer::forms::text_string;

/// The number written in each place of `/ByteRange` until the file is laid
/// out, as wide as any offset will be.
pub(crate) const BYTE_RANGE_PLACEHOLDER: i64 = 9_999_999_999;

/// Where a signature goes and what its dictionary says.
pub(crate) struct Placeholder<'a> {
    /// The field to sign: one that exists, unsigned, or a new one with this
    /// name on `page`, at `rect` or invisible.
    pub existing: Option<(ObjectId, Option<ObjectId>)>,
    pub name: &'a str,
    pub page: usize,
    pub rect: Option<[f64; 4]>,
    /// What the dictionary says besides the signature.
    pub entries: Dictionary,
    /// How many bytes the signature may take.
    pub room: usize,
    /// `/P` of a certification signature.
    pub certify: Option<u8>,
    /// The lines drawn in the box, if it shows.
    pub text: Vec<String>,
}

fn name(text: &str) -> Object {
    Object::Name(Name::from(text))
}

impl Editor<'_, '_> {
    /// Adds the objects of a signature, ready for an incremental update whose
    /// placeholders are then filled in.
    pub(crate) fn add_signature(&mut self, place: &Placeholder<'_>) -> Result<()> {
        let mut signature = place.entries.clone();
        if !signature.contains_key("Type") {
            signature.insert(Name::from("Type"), name("Sig"));
        }
        signature.insert(
            Name::from("ByteRange"),
            Object::Array(vec![
                Object::Integer(0),
                Object::Integer(BYTE_RANGE_PLACEHOLDER),
                Object::Integer(BYTE_RANGE_PLACEHOLDER),
                Object::Integer(BYTE_RANGE_PLACEHOLDER),
            ]),
        );
        signature.insert(
            Name::from("Contents"),
            Object::String(PdfString::new(
                vec![0; place.room],
                StringFormat::Hexadecimal,
            )),
        );
        if let Some(level) = place.certify {
            let mut parameters = Dictionary::new();
            parameters.insert(Name::from("Type"), name("TransformParams"));
            parameters.insert(Name::from("P"), Object::Integer(i64::from(level)));
            parameters.insert(Name::from("V"), name("1.2"));
            let mut reference = Dictionary::new();
            reference.insert(Name::from("Type"), name("SigRef"));
            reference.insert(Name::from("TransformMethod"), name("DocMDP"));
            reference.insert(
                Name::from("TransformParams"),
                Object::Dictionary(parameters),
            );
            signature.insert(
                Name::from("Reference"),
                Object::Array(vec![Object::Dictionary(reference)]),
            );
        }
        let signature = self.add(Object::Dictionary(signature));

        self.ensure_form()?;
        let widget = match place.existing {
            Some((field, widget)) => {
                let mut dictionary = self.dictionary_of(Some(Object::Reference(field)))?;
                dictionary.insert(Name::from("V"), Object::Reference(signature));
                self.set(field, Object::Dictionary(dictionary));
                widget
            }
            None => {
                let page_id = self.page_object(place.page)?;
                let rect = place.rect.unwrap_or([0.0; 4]);
                let mut dictionary = Dictionary::new();
                dictionary.insert(Name::from("Type"), name("Annot"));
                dictionary.insert(Name::from("Subtype"), name("Widget"));
                dictionary.insert(Name::from("FT"), name("Sig"));
                dictionary.insert(Name::from("T"), text_string(place.name));
                dictionary.insert(
                    Name::from("Rect"),
                    Object::Array(rect.iter().map(|&v| Object::Real(v)).collect()),
                );
                // Printed and locked.
                dictionary.insert(Name::from("F"), Object::Integer(132));
                dictionary.insert(Name::from("P"), Object::Reference(page_id));
                dictionary.insert(Name::from("V"), Object::Reference(signature));
                let id = self.add(Object::Dictionary(dictionary));
                self.register_field(page_id, id, id)?;
                Some(id)
            }
        };

        // The look, in the widget's box. A document time stamp shows nothing
        // and has none, as readers that check what changed after a signature
        // expect.
        let is_stamp = place
            .entries
            .get("Type")
            .and_then(Object::as_name)
            .is_some_and(|n| n.as_bytes() == b"DocTimeStamp");
        if let Some(widget) = widget.filter(|_| !is_stamp) {
            let mut dictionary = self.dictionary_of(Some(Object::Reference(widget)))?;
            let rect: Vec<f64> = dictionary
                .get("Rect")
                .and_then(Object::as_array)
                .map(|r| r.iter().filter_map(Object::as_number).collect())
                .unwrap_or_default();
            if let [x0, y0, x1, y1] = rect[..] {
                let (width, height) = ((x1 - x0).abs(), (y1 - y0).abs());
                let look = self.signature_look(&place.text, width, height)?;
                let mut appearance = Dictionary::new();
                appearance.insert(Name::from("N"), Object::Reference(look));
                dictionary.insert(Name::from("AP"), Object::Dictionary(appearance));
                self.set(widget, Object::Dictionary(dictionary));
            }
        }

        // The form says that it has signatures and must be updated by
        // appending, and the catalog names a certification.
        let (form_id, mut form) = self.acro_form()?;
        form.insert(Name::from("SigFlags"), Object::Integer(3));
        self.save_form(form_id, form)?;
        if place.certify.is_some() {
            let mut catalog = self.catalog_dictionary()?;
            let mut permissions = self.dictionary_of(catalog.get("Perms").cloned())?;
            permissions.insert(Name::from("DocMDP"), Object::Reference(signature));
            catalog.insert(Name::from("Perms"), Object::Dictionary(permissions));
            let id = self.catalog;
            self.set(id, Object::Dictionary(catalog));
        }
        Ok(())
    }

    // A form XObject with the lines of text, as large as fits the box. An
    // empty box, as of an invisible signature, gets an empty drawing.
    fn signature_look(&mut self, lines: &[String], width: f64, height: f64) -> Result<ObjectId> {
        let mut canvas = Canvas::new();
        let margin = (height.min(width) * 0.06).clamp(0.0, 4.0);
        let usable = (width - 2.0 * margin, height - 2.0 * margin);
        if !lines.is_empty() && usable.0 > 1.0 && usable.1 > 1.0 {
            let mut size = (usable.1 / (lines.len() as f64 * 1.2)).min(12.0);
            for line in lines {
                let across = text_width(StandardFont::Helvetica, 1.0, line)?;
                if across > 0.0 {
                    size = size.min(usable.0 / across);
                }
            }
            if size >= 1.0 {
                canvas.set_fill_color([0, 0, 0]);
                for (index, line) in lines.iter().enumerate() {
                    let y = height - margin - size * (index as f64 * 1.2 + 0.9);
                    canvas.text(margin, y, line, StandardFont::Helvetica, size)?;
                }
            }
        }
        Ok(self.canvas_form(&canvas, [0.0, 0.0, width, height]))
    }
}

impl Editor<'_, '_> {
    /// Puts `new` in the document security store (`/DSS`), keeping what it
    /// has. `known` is what it already holds, so nothing is stored twice.
    pub(crate) fn add_validation_data(
        &mut self,
        new: &crate::signatures::ValidationData,
        known: &crate::signatures::ValidationData,
    ) -> Result<()> {
        let mut catalog = self.catalog_dictionary()?;
        let store_entry = catalog.get("DSS").cloned();
        let mut store = self.dictionary_of(store_entry.clone())?;
        for (key, items, have) in [
            ("Certs", &new.certificates, &known.certificates),
            ("OCSPs", &new.ocsps, &known.ocsps),
            ("CRLs", &new.crls, &known.crls),
        ] {
            let mut list = match store.get(key).cloned() {
                Some(Object::Reference(id)) => match self.object(id)? {
                    Object::Array(list) => list,
                    _ => Vec::new(),
                },
                Some(Object::Array(list)) => list,
                _ => Vec::new(),
            };
            let mut added = Vec::new();
            for item in items {
                if have.contains(item) || added.contains(&item) {
                    continue;
                }
                added.push(item);
                let id = self.add_stream(Dictionary::new(), item.clone());
                list.push(Object::Reference(id));
            }
            if !list.is_empty() {
                store.insert(Name::from(key), Object::Array(list));
            }
        }
        match store_entry {
            Some(Object::Reference(id)) => self.set(id, Object::Dictionary(store)),
            _ => {
                let id = self.add(Object::Dictionary(store));
                catalog.insert(Name::from("DSS"), Object::Reference(id));
                let catalog_id = self.catalog;
                self.set(catalog_id, Object::Dictionary(catalog));
            }
        }
        Ok(())
    }
}
