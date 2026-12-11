//! Showing and hiding layers: the default configuration of optional content
//! (ISO 32000-2, section 8.11.4.3).

use std::collections::HashSet;

use super::Editor;
use crate::base::Result;
use crate::syntax::{Dictionary, Name, Object, ObjectId};

// The most layers changed or listed.
const MAX_LAYERS: usize = 10_000;

impl Editor<'_, '_> {
    /// Shows the layers of `changes` marked `true` and hides those marked
    /// `false`, in the configuration a viewer opens the document with, which
    /// then lists every layer in `/ON` or `/OFF`. Returns how many layers the
    /// document has. Nothing changes in a document without layers.
    pub fn set_layers(&mut self, changes: &[(ObjectId, bool)]) -> Result<usize> {
        let catalog_id = self.catalog();
        let mut catalog = self.dictionary_at(catalog_id)?;
        let Some(entry) = catalog.get("OCProperties").cloned() else {
            return Ok(0);
        };
        let mut properties = self.follow(&entry)?;
        let ids: Vec<ObjectId> = self
            .follow_optional(properties.get("OCGs"))?
            .as_array()
            .unwrap_or_default()
            .iter()
            .filter_map(Object::as_reference)
            .take(MAX_LAYERS)
            .collect();
        let config_entry = properties.get("D").cloned();
        let mut config = match &config_entry {
            Some(entry) => self.follow(entry)?,
            None => Dictionary::new(),
        };

        // What the configuration hides now, then the changes.
        let on = self.references(config.get("ON"))?;
        let off = self.references(config.get("OFF"))?;
        let base_off = self
            .follow_optional(config.get("BaseState"))?
            .as_name()
            .is_some_and(|n| n.as_bytes() == b"OFF");
        let mut hidden: HashSet<ObjectId> = if base_off {
            ids.iter().copied().filter(|id| !on.contains(id)).collect()
        } else {
            off.into_iter().filter(|id| !on.contains(id)).collect()
        };
        for &(id, show) in changes {
            if show {
                hidden.remove(&id);
            } else {
                hidden.insert(id);
            }
        }
        let mut seen = HashSet::new();
        let unique: Vec<ObjectId> = ids.iter().copied().filter(|id| seen.insert(*id)).collect();
        let list = |show: bool| {
            Object::Array(
                unique
                    .iter()
                    .filter(|id| hidden.contains(id) != show)
                    .map(|&id| Object::Reference(id))
                    .collect(),
            )
        };
        config.insert(Name::from("BaseState"), Object::Name(Name::from("ON")));
        config.insert(Name::from("ON"), list(true));
        config.insert(Name::from("OFF"), list(false));

        // Written back where each dictionary was.
        match config_entry {
            Some(Object::Reference(id)) => self.set(id, Object::Dictionary(config)),
            _ => {
                properties.insert(Name::from("D"), Object::Dictionary(config));
            }
        }
        match entry {
            Object::Reference(id) => {
                if !matches!(properties.get("D"), Some(Object::Reference(_))) {
                    self.set(id, Object::Dictionary(properties));
                }
            }
            _ => {
                catalog.insert(Name::from("OCProperties"), Object::Dictionary(properties));
                self.set(catalog_id, Object::Dictionary(catalog));
            }
        }
        Ok(unique.len())
    }

    pub(super) fn dictionary_at(&mut self, id: ObjectId) -> Result<Dictionary> {
        Ok(self
            .object(id)?
            .as_dictionary()
            .cloned()
            .unwrap_or_default())
    }

    fn follow(&mut self, value: &Object) -> Result<Dictionary> {
        match value {
            Object::Reference(id) => self.dictionary_at(*id),
            other => Ok(other.as_dictionary().cloned().unwrap_or_default()),
        }
    }

    fn follow_optional(&mut self, value: Option<&Object>) -> Result<Object> {
        match value {
            Some(Object::Reference(id)) => self.object(*id),
            Some(other) => Ok(other.clone()),
            None => Ok(Object::Null),
        }
    }

    fn references(&mut self, value: Option<&Object>) -> Result<HashSet<ObjectId>> {
        Ok(self
            .follow_optional(value)?
            .as_array()
            .unwrap_or_default()
            .iter()
            .filter_map(Object::as_reference)
            .take(MAX_LAYERS)
            .collect())
    }
}
