//! Optional content, which viewers call layers (ISO 32000-2, section 8.11):
//! the groups a document names, which of them its default configuration
//! shows, and whether a piece of content, marked with `/OC`, is hidden.

use std::collections::HashSet;
use std::sync::Arc;

use super::text::decode_text_string;
use crate::syntax::{Dictionary, Object, ObjectId};
use crate::xref::Resolver;

// The most groups read, and the deepest a visibility expression is followed.
const MAX_GROUPS: usize = 10_000;
const MAX_DEPTH: usize = 32;

/// An optional content group: a layer a viewer can show or hide.
#[derive(Debug, Clone, PartialEq)]
pub struct Layer {
    pub id: ObjectId,
    /// The name a viewer shows. Several layers can share a name.
    pub name: String,
    /// Whether the document's default configuration shows it.
    pub visible: bool,
    /// Whether the default configuration says it can't be switched in a viewer.
    pub locked: bool,
    /// What it is for: `View`, `Design`, or both. It doesn't change whether it
    /// shows: Poppler and MuPDF hide a layer for designing that the
    /// configuration hides, though section 8.11.2.1 would ignore it.
    pub intents: Vec<String>,
}

/// Which layers are hidden: what decides whether content marked with `/OC`
/// shows.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Visibility {
    hidden: HashSet<ObjectId>,
}

impl Visibility {
    /// No layer hidden.
    pub fn all_visible() -> Self {
        Self::default()
    }

    /// The layers of `hidden` hidden, and every other one shown.
    pub fn hiding(hidden: impl IntoIterator<Item = ObjectId>) -> Self {
        Self {
            hidden: hidden.into_iter().collect(),
        }
    }

    pub fn is_hidden(&self, layer: ObjectId) -> bool {
        self.hidden.contains(&layer)
    }

    /// Whether content marked with `oc`, an optional content group or
    /// membership dictionary (or a reference to one), is hidden. What can't be
    /// read shows, as viewers do.
    pub fn hides(&self, resolver: &mut Resolver<'_>, oc: &Object) -> bool {
        !self.hidden.is_empty() && self.hides_at(resolver, oc, 0)
    }

    fn hides_at(&self, resolver: &mut Resolver<'_>, oc: &Object, depth: usize) -> bool {
        if depth > MAX_DEPTH {
            return false;
        }
        let (id, object) = match oc {
            Object::Reference(id) => match resolver.resolve(*id) {
                Ok(object) => (Some(*id), object),
                Err(_) => return false,
            },
            other => (None, Arc::new(other.clone())),
        };
        let Some(dictionary) = object.as_dictionary() else {
            return false;
        };
        match name_of(dictionary, "Type").as_deref() {
            Some("OCG") => id.is_some_and(|id| self.hidden.contains(&id)),
            Some("OCMD") => !self.membership_shows(resolver, dictionary, depth),
            _ => false,
        }
    }

    // Whether a membership dictionary shows its content: by its visibility
    // expression `/VE` if it has one, else by its policy `/P` over `/OCGs`.
    fn membership_shows(
        &self,
        resolver: &mut Resolver<'_>,
        dictionary: &Dictionary,
        depth: usize,
    ) -> bool {
        if let Some(expression) = dictionary.get("VE") {
            let expression = follow(resolver, expression);
            if let Some(shows) = self.expression_shows(resolver, &expression, depth + 1) {
                return shows;
            }
        }
        let groups: Vec<ObjectId> = match dictionary.get("OCGs") {
            Some(Object::Reference(id)) => match resolver.resolve(*id) {
                Ok(object) => match object.as_array() {
                    Some(items) => items.iter().filter_map(Object::as_reference).collect(),
                    None => vec![*id],
                },
                Err(_) => Vec::new(),
            },
            Some(Object::Array(items)) => items.iter().filter_map(Object::as_reference).collect(),
            _ => Vec::new(),
        };
        // Without groups, the content shows (section 8.11.2.2).
        if groups.is_empty() {
            return true;
        }
        let on = |id: &ObjectId| !self.hidden.contains(id);
        match name_of(dictionary, "P").as_deref() {
            Some("AllOn") => groups.iter().all(on),
            Some("AnyOff") => !groups.iter().all(on),
            Some("AllOff") => !groups.iter().any(on),
            _ => groups.iter().any(on),
        }
    }

    // `[/And e1 e2...]`, `[/Or ...]`, `[/Not e]` or a group. `None` if it isn't
    // one of these.
    fn expression_shows(
        &self,
        resolver: &mut Resolver<'_>,
        expression: &Object,
        depth: usize,
    ) -> Option<bool> {
        if depth > MAX_DEPTH {
            return None;
        }
        if let Some(id) = expression.as_reference() {
            return Some(!self.hidden.contains(&id));
        }
        let items = expression.as_array()?;
        let (operator, operands) = items.split_first()?;
        let mut values = Vec::new();
        for operand in operands.iter().take(MAX_GROUPS) {
            let value = match operand {
                Object::Reference(id) => match resolver.resolve(*id) {
                    Ok(object) if object.as_array().is_some() => {
                        self.expression_shows(resolver, &object, depth + 1)?
                    }
                    _ => !self.hidden.contains(id),
                },
                other => self.expression_shows(resolver, other, depth + 1)?,
            };
            values.push(value);
        }
        match operator.as_name()?.as_bytes() {
            b"And" => Some(values.iter().all(|&v| v)),
            b"Or" => Some(values.iter().any(|&v| v)),
            b"Not" if values.len() == 1 => Some(!values[0]),
            _ => None,
        }
    }
}

/// The layers of the document whose catalog is `catalog`, in the order of its
/// `/OCGs`, with what its default configuration (`/D`) says of each.
pub fn read_layers(resolver: &mut Resolver<'_>, catalog: &Dictionary) -> Vec<Layer> {
    let Some(properties) = catalog.get("OCProperties").map(|p| follow(resolver, p)) else {
        return Vec::new();
    };
    let Some(properties) = properties.as_dictionary() else {
        return Vec::new();
    };
    let groups = follow_optional(resolver, properties.get("OCGs"));
    let ids: Vec<ObjectId> = groups
        .as_array()
        .unwrap_or_default()
        .iter()
        .filter_map(Object::as_reference)
        .take(MAX_GROUPS)
        .collect();
    let config = follow_optional(resolver, properties.get("D"));
    let config = config.as_dictionary().cloned().unwrap_or_default();
    let hidden = hidden_by(resolver, &config, &ids);
    let locked = references(resolver, config.get("Locked"));

    let mut layers = Vec::new();
    let mut seen = HashSet::new();
    for id in ids {
        if !seen.insert(id) {
            continue;
        }
        let Ok(object) = resolver.resolve(id) else {
            continue;
        };
        let Some(group) = object.as_dictionary() else {
            continue;
        };
        let name = follow_optional(resolver, group.get("Name"));
        let name = name
            .as_string()
            .map(|s| decode_text_string(s.as_bytes()))
            .unwrap_or_default();
        let intents = intents(resolver, group.get("Intent"));
        layers.push(Layer {
            id,
            name,
            visible: !hidden.contains(&id),
            locked: locked.contains(&id),
            intents,
        });
    }
    layers
}

/// What the document's default configuration hides.
pub fn default_visibility(resolver: &mut Resolver<'_>, catalog: &Dictionary) -> Visibility {
    Visibility::hiding(
        read_layers(resolver, catalog)
            .into_iter()
            .filter(|layer| !layer.visible)
            .map(|layer| layer.id),
    )
}

// The groups a configuration hides: those of `/OFF`, or with `/BaseState
// /OFF` all but those of `/ON`.
fn hidden_by(
    resolver: &mut Resolver<'_>,
    config: &Dictionary,
    ids: &[ObjectId],
) -> HashSet<ObjectId> {
    let on = references(resolver, config.get("ON"));
    let off = references(resolver, config.get("OFF"));
    let base = follow_optional(resolver, config.get("BaseState"));
    if base.as_name().is_some_and(|n| n.as_bytes() == b"OFF") {
        ids.iter().copied().filter(|id| !on.contains(id)).collect()
    } else {
        off.into_iter().filter(|id| !on.contains(id)).collect()
    }
}

fn references(resolver: &mut Resolver<'_>, value: Option<&Object>) -> HashSet<ObjectId> {
    follow_optional(resolver, value)
        .as_array()
        .unwrap_or_default()
        .iter()
        .filter_map(Object::as_reference)
        .take(MAX_GROUPS)
        .collect()
}

// The intents of `/Intent`, a name or an array of names; `View` if absent.
fn intents(resolver: &mut Resolver<'_>, value: Option<&Object>) -> Vec<String> {
    let value = follow_optional(resolver, value);
    let names: Vec<String> = match value.as_ref() {
        Object::Name(name) => vec![String::from_utf8_lossy(name.as_bytes()).into_owned()],
        Object::Array(items) => items
            .iter()
            .filter_map(Object::as_name)
            .take(16)
            .map(|n| String::from_utf8_lossy(n.as_bytes()).into_owned())
            .collect(),
        _ => Vec::new(),
    };
    if names.is_empty() {
        vec!["View".to_string()]
    } else {
        names
    }
}

fn name_of(dictionary: &Dictionary, key: &str) -> Option<String> {
    dictionary
        .get(key)
        .and_then(Object::as_name)
        .map(|n| String::from_utf8_lossy(n.as_bytes()).into_owned())
}

fn follow(resolver: &mut Resolver<'_>, value: &Object) -> Arc<Object> {
    match value {
        Object::Reference(id) => resolver
            .resolve(*id)
            .unwrap_or_else(|_| Arc::new(Object::Null)),
        other => Arc::new(other.clone()),
    }
}

fn follow_optional(resolver: &mut Resolver<'_>, value: Option<&Object>) -> Arc<Object> {
    value.map_or_else(|| Arc::new(Object::Null), |v| follow(resolver, v))
}

/// What `resolver`'s document hides: what was set with
/// [`set_visibility`], or else what its default configuration hides, read
/// once.
pub fn visibility(resolver: &mut Resolver<'_>) -> Arc<Visibility> {
    if let Some(known) = &resolver.layers {
        return known.clone();
    }
    let catalog = resolver
        .trailer()
        .get("Root")
        .cloned()
        .map(|root| follow(resolver, &root))
        .and_then(|root| root.as_dictionary().cloned())
        .unwrap_or_default();
    let found = Arc::new(default_visibility(resolver, &catalog));
    resolver.layers = Some(found.clone());
    found
}

/// Makes `visibility` what `resolver`'s document hides, for what is read of
/// it after.
pub fn set_visibility(resolver: &mut Resolver<'_>, visibility: Visibility) {
    resolver.layers = Some(Arc::new(visibility));
}
