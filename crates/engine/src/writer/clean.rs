//! Cleaning content streams: the same drawing in fewer operations and bytes.
//!
//! [`clean_content`] rewrites a content stream (ISO 32000-2, section 7.8.2)
//! with each operation in its shortest form, and leaves out operations that
//! change nothing: a state set to the value it already has, a matrix that
//! doesn't move anything, a saved state restored with nothing drawn in
//! between, and states set where nothing is drawn after them. It also says
//! which resources the content names, so that the others can be left out.

use std::collections::HashSet;
use std::io::Write;

use crate::base::Limits;
use crate::base::deadline;
use crate::content::{ContentParser, Operation, Operator};
use crate::syntax::Object;
use crate::writer::serialize::write_object;

/// What [`Editor::clean_content`](super::Editor::clean_content) did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CleanReport {
    /// Content streams of pages and forms written again.
    pub streams: usize,
    /// Operations left out because they changed nothing.
    pub operations: usize,
    /// Resources left out because the content doesn't name them.
    pub resources: usize,
}

/// The names of resources a content stream uses, by the key of the resource
/// dictionary they are under (ISO 32000-2, section 7.8.3).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UsedNames {
    pub fonts: HashSet<Vec<u8>>,
    pub xobjects: HashSet<Vec<u8>>,
    pub states: HashSet<Vec<u8>>,
    pub color_spaces: HashSet<Vec<u8>>,
    pub patterns: HashSet<Vec<u8>>,
    pub shadings: HashSet<Vec<u8>>,
    pub properties: HashSet<Vec<u8>>,
    /// Whether these are all it may use: `false` if it has operators that
    /// aren't in the standard, or operators with operands of the wrong kind,
    /// which could name others in ways a reader may follow.
    pub complete: bool,
}

impl UsedNames {
    /// The names used under the resource dictionary key `key`, or `None` for a
    /// key that doesn't hold resources named in content.
    pub fn under(&self, key: &[u8]) -> Option<&HashSet<Vec<u8>>> {
        Some(match key {
            b"Font" => &self.fonts,
            b"XObject" => &self.xobjects,
            b"ExtGState" => &self.states,
            b"ColorSpace" => &self.color_spaces,
            b"Pattern" => &self.patterns,
            b"Shading" => &self.shadings,
            b"Properties" => &self.properties,
            _ => return None,
        })
    }
}

/// A content stream written again by [`clean_content`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CleanedContent {
    pub data: Vec<u8>,
    /// Operations left out.
    pub removed: usize,
    /// The resources the operations kept name.
    pub names: UsedNames,
}

/// The content stream `data`, decoded, written again in its shortest form
/// without the operations that change nothing. `None` if it has syntax the
/// parser had to skip or work around: what other readers make of it is not
/// for the cleaner to decide.
///
/// The state a content stream starts with is taken as unknown, so it works
/// for forms and for the streams of a page alike; a page's streams must be
/// given joined, since an operation may start in one and end in the next.
pub fn clean_content(data: &[u8], limits: Limits) -> Option<CleanedContent> {
    let mut parser = ContentParser::new(data, limits);
    let mut items: Vec<Item> = Vec::new();
    let mut states: Vec<State> = Vec::new();
    let mut state = State::default();
    let mut names = UsedNames {
        complete: true,
        ..UsedNames::default()
    };
    while let Some(operation) = parser.next_operation() {
        deadline::check();
        let mut item = Item {
            bytes: write_operation(&operation),
            kind: Kind::Other,
            kept: true,
            names: Vec::new(),
        };
        let operands = operation.operands;
        let known = has_operands(&operation);
        if !known {
            names.complete = false;
            state = State::default();
            items.push(item);
            continue;
        }
        match operation.operator {
            Operator::Save => {
                item.kind = Kind::Save;
                states.push(state.clone());
            }
            Operator::Restore => {
                item.kind = Kind::Restore;
                state = states.pop().unwrap_or_default();
            }
            Operator::Transform => {
                item.kind = Kind::Setter;
                let identity = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
                if operands
                    .iter()
                    .zip(identity)
                    .all(|(operand, value)| operand.as_number() == Some(value))
                {
                    item.kept = false;
                }
            }
            Operator::SetExtGState => {
                item.kind = Kind::Setter;
                item.names = name_of(operands.first(), Resource::State);
                // A graphics state dictionary may set these.
                for key in [
                    Key::LineWidth,
                    Key::Cap,
                    Key::Join,
                    Key::Miter,
                    Key::Dash,
                    Key::Intent,
                    Key::Flatness,
                    Key::Font,
                ] {
                    state.values[key as usize] = None;
                }
            }
            Operator::NextLineShowTextSpaced => {
                state.values[Key::WordSpacing as usize] = None;
                state.values[Key::CharacterSpacing as usize] = None;
            }
            Operator::SetFillGray | Operator::SetFillRgb | Operator::SetFillCmyk => {
                item.kind = Kind::Setter;
                item.kept = state.set_color(Key::FillSpace, operation.operator.keyword(), &item);
            }
            Operator::SetStrokeGray | Operator::SetStrokeRgb | Operator::SetStrokeCmyk => {
                item.kind = Kind::Setter;
                item.kept = state.set_color(Key::StrokeSpace, operation.operator.keyword(), &item);
            }
            Operator::SetFillColorSpace | Operator::SetStrokeColorSpace => {
                item.kind = Kind::Setter;
                item.names = name_of(operands.first(), Resource::ColorSpace);
                let key = if operation.operator == Operator::SetFillColorSpace {
                    Key::FillSpace
                } else {
                    Key::StrokeSpace
                };
                // The color becomes the initial color of the space.
                item.kept = state.set_color(key, &item.bytes.clone(), &Item::empty());
            }
            Operator::SetFillColor
            | Operator::SetFillColorExtended
            | Operator::SetStrokeColor
            | Operator::SetStrokeColorExtended => {
                item.kind = Kind::Setter;
                if let Some(Object::Name(_)) = operands.last() {
                    item.names = name_of(operands.last(), Resource::Pattern);
                }
                let space = match operation.operator {
                    Operator::SetFillColor | Operator::SetFillColorExtended => Key::FillSpace,
                    _ => Key::StrokeSpace,
                };
                let color = space as usize + 1;
                if state.values[space as usize].is_some()
                    && state.values[color].as_deref() == Some(&item.bytes[..])
                {
                    item.kept = false;
                } else {
                    state.values[color] = Some(item.bytes.clone());
                }
            }
            operator => {
                if let Some(key) = setter_key(operator) {
                    item.kind = Kind::Setter;
                    if operator == Operator::SetFont {
                        item.names = name_of(operands.first(), Resource::Font);
                    }
                    let slot = &mut state.values[key as usize];
                    if slot.as_deref() == Some(&item.bytes[..]) {
                        item.kept = false;
                    } else {
                        *slot = Some(item.bytes.clone());
                    }
                } else {
                    item.names = match operator {
                        Operator::PaintXObject => name_of(operands.first(), Resource::XObject),
                        Operator::PaintShading => name_of(operands.first(), Resource::Shading),
                        Operator::MarkPointWithProperties
                        | Operator::BeginMarkedContentWithProperties => {
                            name_of(operands.get(1), Resource::Properties)
                        }
                        Operator::InlineImage => inline_color_spaces(&operation),
                        _ => Vec::new(),
                    };
                }
            }
        }
        // Each operation takes far more memory than its bytes: past this,
        // the content is left as it is.
        if items.len() >= limits.max_content_operations / 4 {
            return None;
        }
        items.push(item);
    }
    let diagnostics = parser.take_diagnostics();
    if !diagnostics.is_empty() {
        return None;
    }

    remove_dead_states(&mut items);

    let mut out = Vec::with_capacity(data.len());
    let mut removed = 0;
    let mut inline_images = false;
    for item in &items {
        if !item.kept {
            removed += 1;
            continue;
        }
        for (resource, name) in &item.names {
            let set = match resource {
                Resource::Font => &mut names.fonts,
                Resource::XObject => &mut names.xobjects,
                Resource::State => &mut names.states,
                Resource::ColorSpace => &mut names.color_spaces,
                Resource::Pattern => &mut names.patterns,
                Resource::Shading => &mut names.shadings,
                Resource::Properties => &mut names.properties,
            };
            set.insert(name.clone());
        }
        inline_images |= item.bytes.starts_with(b"BI");
        out.extend_from_slice(&item.bytes);
        out.push(b'\n');
    }
    // Where the data of an inline image ends is told by what comes after it,
    // which cleaning moves closer: what was written must read the same.
    if inline_images && !reads_as(&out, items.len() - removed, limits) {
        return None;
    }
    out.shrink_to_fit();
    Some(CleanedContent {
        data: out,
        removed,
        names,
    })
}

// Whether `data` reads as `count` operations without problems, and no inline
// image could end at more than one place.
fn reads_as(data: &[u8], count: usize, limits: Limits) -> bool {
    let mut parser = ContentParser::new(data, limits);
    let mut found = 0;
    while let Some(operation) = parser.next_operation() {
        deadline::check();
        found += 1;
        if let Some(image) = &operation.inline_image
            && image.data.windows(2).any(|pair| pair == b"EI")
        {
            return false;
        }
    }
    found == count && parser.take_diagnostics().is_empty()
}

// An operation of the stream, written in its shortest form.
struct Item {
    bytes: Vec<u8>,
    kind: Kind,
    kept: bool,
    names: Vec<(Resource, Vec<u8>)>,
}

impl Item {
    // Stands for the initial color a color space operator sets.
    fn empty() -> Self {
        Self {
            bytes: Vec::new(),
            kind: Kind::Other,
            kept: true,
            names: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Save,
    Restore,
    // An operation that only changes the graphics state: dead if nothing is
    // drawn before the state is restored or the content ends.
    Setter,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Resource {
    Font,
    XObject,
    State,
    ColorSpace,
    Pattern,
    Shading,
    Properties,
}

// The parameters of the graphics and text state the cleaner follows. Each
// color space is followed by its color, which is reached as the space's index
// plus one.
#[derive(Debug, Clone, Copy)]
#[allow(dead_code)]
enum Key {
    LineWidth,
    Cap,
    Join,
    Miter,
    Dash,
    Intent,
    Flatness,
    CharacterSpacing,
    WordSpacing,
    Scale,
    Leading,
    Font,
    Rendering,
    Rise,
    FillSpace,
    FillColor,
    StrokeSpace,
    StrokeColor,
}

const KEYS: usize = Key::StrokeColor as usize + 1;

// What each parameter is known to be: the operation that set it, or `None`
// when it isn't known, as at the start.
#[derive(Debug, Clone, Default)]
struct State {
    values: [Option<Vec<u8>>; KEYS],
}

impl State {
    // Sets a color space (`space`) with a color (`color`), and whether the
    // operation is kept: not when both are what they were.
    fn set_color(&mut self, key: Key, space: &[u8], color: &Item) -> bool {
        let space_slot = key as usize;
        let same = self.values[space_slot].as_deref() == Some(space)
            && self.values[space_slot + 1].as_deref() == Some(&color.bytes[..]);
        self.values[space_slot] = Some(space.to_vec());
        self.values[space_slot + 1] = Some(color.bytes.clone());
        !same
    }
}

// The parameter a simple state operator sets.
fn setter_key(operator: Operator<'_>) -> Option<Key> {
    Some(match operator {
        Operator::SetLineWidth => Key::LineWidth,
        Operator::SetLineCap => Key::Cap,
        Operator::SetLineJoin => Key::Join,
        Operator::SetMiterLimit => Key::Miter,
        Operator::SetDashPattern => Key::Dash,
        Operator::SetRenderingIntent => Key::Intent,
        Operator::SetFlatness => Key::Flatness,
        Operator::SetCharacterSpacing => Key::CharacterSpacing,
        Operator::SetWordSpacing => Key::WordSpacing,
        Operator::SetHorizontalScaling => Key::Scale,
        Operator::SetLeading => Key::Leading,
        Operator::SetFont => Key::Font,
        Operator::SetTextRenderingMode => Key::Rendering,
        Operator::SetTextRise => Key::Rise,
        _ => return None,
    })
}

// Whether the operation is one the standard defines, with the operands it
// takes. Others are kept as they are, and make the cleaner forget the state.
fn has_operands(operation: &Operation<'_>) -> bool {
    let operands = operation.operands;
    let numbers = |count: usize| {
        operands.len() == count && operands.iter().all(|operand| operand.as_number().is_some())
    };
    let name = || matches!(operands, [Object::Name(_)]);
    match operation.operator {
        Operator::Unknown(_) => false,
        Operator::SetLineWidth
        | Operator::SetLineCap
        | Operator::SetLineJoin
        | Operator::SetMiterLimit
        | Operator::SetFlatness
        | Operator::SetCharacterSpacing
        | Operator::SetWordSpacing
        | Operator::SetHorizontalScaling
        | Operator::SetLeading
        | Operator::SetTextRenderingMode
        | Operator::SetTextRise
        | Operator::SetStrokeGray
        | Operator::SetFillGray => numbers(1),
        Operator::SetStrokeRgb | Operator::SetFillRgb => numbers(3),
        Operator::SetStrokeCmyk | Operator::SetFillCmyk => numbers(4),
        Operator::Transform => numbers(6),
        Operator::SetDashPattern => {
            matches!(operands, [Object::Array(_), phase] if phase.as_number().is_some())
        }
        Operator::SetFont => {
            matches!(operands, [Object::Name(_), size] if size.as_number().is_some())
        }
        Operator::SetRenderingIntent
        | Operator::SetExtGState
        | Operator::SetFillColorSpace
        | Operator::SetStrokeColorSpace
        | Operator::PaintXObject
        | Operator::PaintShading => name(),
        Operator::SetFillColor | Operator::SetStrokeColor => {
            !operands.is_empty() && operands.iter().all(|operand| operand.as_number().is_some())
        }
        Operator::SetFillColorExtended | Operator::SetStrokeColorExtended => match operands {
            [] => false,
            [numbers @ .., last] => {
                numbers.iter().all(|operand| operand.as_number().is_some())
                    && (last.as_number().is_some() || matches!(last, Object::Name(_)))
            }
        },
        Operator::NextLineShowTextSpaced => operands.len() == 3,
        Operator::MarkPointWithProperties | Operator::BeginMarkedContentWithProperties => {
            matches!(operands, [Object::Name(_), _])
        }
        Operator::Save | Operator::Restore => operands.is_empty(),
        _ => true,
    }
}

// The resource `operand` names, if it is a name.
fn name_of(operand: Option<&Object>, resource: Resource) -> Vec<(Resource, Vec<u8>)> {
    match operand {
        Some(Object::Name(name)) => vec![(resource, name.as_bytes().to_vec())],
        _ => Vec::new(),
    }
}

// The color spaces an inline image names: any name in its `/CS` entry, which
// is either a resource or a device space.
fn inline_color_spaces(operation: &Operation<'_>) -> Vec<(Resource, Vec<u8>)> {
    let Some(image) = &operation.inline_image else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for key in ["CS", "ColorSpace"] {
        if let Some(value) = image.dictionary.get(key) {
            collect_names(value, &mut found);
        }
    }
    found
}

fn collect_names(object: &Object, found: &mut Vec<(Resource, Vec<u8>)>) {
    match object {
        Object::Name(name) => found.push((Resource::ColorSpace, name.as_bytes().to_vec())),
        Object::Array(items) => items.iter().for_each(|item| collect_names(item, found)),
        _ => {}
    }
}

// Leaves out states nothing is drawn with: a saved state restored with only
// state changes in between goes whole, and so do the state changes before a
// restore or the end of the content, and a save at the end.
fn remove_dead_states(items: &mut [Item]) {
    let mut saves: Vec<usize> = Vec::new();
    for index in 0..items.len() {
        match items[index].kind {
            Kind::Save => saves.push(index),
            Kind::Restore => {
                let Some(save) = saves.pop() else {
                    continue;
                };
                // The state changes just before the restore.
                for before in (save + 1..index).rev() {
                    match (items[before].kept, items[before].kind) {
                        (false, _) => {}
                        (true, Kind::Setter) => items[before].kept = false,
                        _ => break,
                    }
                }
                if items[save + 1..index].iter().all(|item| !item.kept) {
                    items[save].kept = false;
                    items[index].kept = false;
                }
            }
            _ => {}
        }
    }
    for item in items.iter_mut().rev() {
        match (item.kept, item.kind) {
            (false, _) => {}
            (true, Kind::Setter | Kind::Save) => item.kept = false,
            _ => break,
        }
    }
}

// An operation written in its shortest form: its operands with only the
// spaces they need, then its operator.
fn write_operation(operation: &Operation<'_>) -> Vec<u8> {
    let mut out = Vec::new();
    if let (Operator::InlineImage, Some(image)) = (operation.operator, &operation.inline_image) {
        out.extend_from_slice(b"BI");
        for (key, value) in image.dictionary.iter() {
            push_token(&mut out, |out| {
                write_object(out, &Object::Name(key.clone()))
            });
            push_token(&mut out, |out| write_operand(out, value));
        }
        out.extend_from_slice(b" ID ");
        out.extend_from_slice(image.data);
        out.extend_from_slice(b"\nEI");
        return out;
    }
    for operand in operation.operands {
        push_token(&mut out, |out| write_operand(out, operand));
    }
    let keyword = operation.operator.keyword();
    push_token(&mut out, |out| out.extend_from_slice(keyword));
    out
}

// Appends a token written by `write`, after a space if the token before and
// this one would otherwise run together.
fn push_token(out: &mut Vec<u8>, write: impl FnOnce(&mut Vec<u8>)) {
    let start = out.len();
    write(out);
    let (Some(&last), Some(&first)) = (start.checked_sub(1).map(|i| &out[i]), out.get(start))
    else {
        return;
    };
    let ends = matches!(last, b')' | b'>' | b']' | b'}' | b'[' | b'{');
    let starts = matches!(first, b'/' | b'(' | b'<' | b'[' | b'{');
    if !ends && !starts {
        out.insert(start, b' ');
    }
}

// An operand, with numbers in their shortest form: whole reals as integers,
// and no zero before the point.
fn write_operand(out: &mut Vec<u8>, object: &Object) {
    match object {
        Object::Real(value) if value.is_finite() => write_number(out, *value),
        Object::Array(items) => {
            out.push(b'[');
            for item in items {
                push_token(out, |out| write_operand(out, item));
            }
            out.push(b']');
        }
        other => write_object(out, other),
    }
}

fn write_number(out: &mut Vec<u8>, value: f64) {
    if value.fract() == 0.0 && value.abs() < 1e15 {
        let _ = write!(out, "{}", value as i64);
        return;
    }
    let start = out.len();
    let _ = write!(out, "{value}");
    // A large real is written without a point, which would read as an
    // integer too large to be one.
    if !out[start..].contains(&b'.') {
        out.extend_from_slice(b".0");
    }
    // `0.5` as `.5` and `-0.5` as `-.5`.
    let digits = if out[start] == b'-' { start + 1 } else { start };
    if out.get(digits..digits + 2) == Some(b"0.") {
        out.remove(digits);
    }
}
