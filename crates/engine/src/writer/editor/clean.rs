//! Cleaning the content of pages and forms: see [`Editor::clean_content`].

use std::collections::HashSet;
use std::panic::resume_unwind;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::Editor;
use crate::base::deadline;
use crate::base::{Limits, Result};
use crate::syntax::{Dictionary, Name, Object, ObjectId};
use crate::writer::clean::{CleanReport, UsedNames, clean_content};

// The resource dictionaries whose entries content streams name.
const NAMED: [&str; 7] = [
    "Font",
    "XObject",
    "ExtGState",
    "ColorSpace",
    "Pattern",
    "Shading",
    "Properties",
];

// Color spaces used without being named: they replace the device spaces
// (ISO 32000-2, section 8.6.5.6).
const DEFAULT_SPACES: [&[u8]; 3] = [b"DefaultGray", b"DefaultRGB", b"DefaultCMYK"];

// How deep forms inside forms are cleaned.
const MAX_DEPTH: usize = 32;

// The bytes of page content read before cleaning them.
const BATCH_BYTES: usize = 32 << 20;

// A page to clean: its place, object and dictionary, how many streams its
// content was in, and that content joined.
type PageToClean = (usize, ObjectId, Dictionary, usize, Vec<u8>);

// What cleaning keeps from page to page.
#[derive(Default)]
struct Cleaning {
    report: CleanReport,
    // The forms already cleaned.
    forms: HashSet<ObjectId>,
    // The bytes of cleaned content held until the document is saved.
    held: usize,
}

impl Cleaning {
    // Whether `size` bytes more can be held, which counts them if so.
    fn holds(&mut self, size: usize, limits: Limits) -> bool {
        let fits = self.held.saturating_add(size) <= limits.max_decoded_length;
        if fits {
            self.held += size;
        }
        fits
    }
}

impl Editor<'_, '_> {
    /// Writes the content of every page, and of the forms the pages draw,
    /// again: shorter, without the operations that change nothing, and with
    /// the resources it doesn't name left out. The pages look the same.
    ///
    /// A page's content streams become one. The content written is compressed
    /// when the document is saved, on every core. Content with syntax the engine
    /// had to work around is left as it is, and so are the resources of
    /// content that could name others in ways the engine doesn't follow:
    /// operators outside the standard, or forms and Type 3 fonts that take
    /// the resources of what draws them.
    pub fn clean_content(&mut self) -> Result<CleanReport> {
        let limits = self.document.limits();
        let mut cleaning = Cleaning::default();

        // The content of each page, joined, read a batch at a time; then
        // cleaned on every core.
        let mut pages: Vec<PageToClean> = Vec::new();
        let mut waiting = 0;
        for index in 0..self.pages.len() {
            let id = self.page_object(index)?;
            let page = self.page_dictionary(id)?;
            let mut parts = Vec::new();
            let mut readable = true;
            for item in self.content_streams(&page)? {
                match item {
                    Object::Reference(stream) => match self.decoded(stream)? {
                        Some(data) => parts.push(data),
                        None => readable = false,
                    },
                    _ => readable = false,
                }
            }
            if readable {
                let count = parts.len();
                let joined = parts.join(&b"\n"[..]);
                waiting += joined.len();
                pages.push((index, id, page, count, joined));
            }
            if waiting >= BATCH_BYTES || index + 1 == self.pages.len() {
                let batch = std::mem::take(&mut pages);
                waiting = 0;
                self.clean_pages(batch, limits, &mut cleaning)?;
            }
        }
        Ok(cleaning.report)
    }

    fn clean_pages(
        &mut self,
        pages: Vec<PageToClean>,
        limits: Limits,
        cleaning: &mut Cleaning,
    ) -> Result<()> {
        let cleaned = parallel_map(&pages, |(.., joined)| clean_content(joined, limits));

        for ((index, id, mut page, parts, joined), cleaned) in pages.into_iter().zip(cleaned) {
            let Some(cleaned) = cleaned else {
                continue;
            };
            let resources = self.page_resources(index, &page)?;
            let shared = self.clean_forms(&resources, &cleaned.names, limits, cleaning, 0)?;
            let mut changed = false;
            let size = cleaned.data.len();
            if (cleaned.data != joined || parts > 1) && cleaning.holds(size, limits) {
                let contents = self.add_stream(Dictionary::new(), cleaned.data);
                self.uncompressed.insert(contents);
                page.insert(Name::from("Contents"), Object::Reference(contents));
                cleaning.report.streams += 1;
                cleaning.report.operations += cleaned.removed;
                changed = true;
            }
            if cleaned.names.complete && !shared {
                let (pruned, removed) = self.pruned(&resources, &cleaned.names)?;
                if removed > 0 {
                    page.insert(Name::from("Resources"), Object::Dictionary(pruned));
                    cleaning.report.resources += removed;
                    changed = true;
                }
            }
            if changed {
                self.set(id, Object::Dictionary(page));
            }
        }
        Ok(())
    }

    // Cleans the forms that content with `resources` draws by the names in
    // `names`, and whether any of them, or a Type 3 font it uses, takes the
    // resources of what draws it, so they can't be pruned.
    fn clean_forms(
        &mut self,
        resources: &Dictionary,
        names: &UsedNames,
        limits: Limits,
        cleaning: &mut Cleaning,
        depth: usize,
    ) -> Result<bool> {
        let mut shared = false;
        let fonts = self.sub_dictionary(resources, "Font")?;
        for name in &names.fonts {
            let Some(Object::Reference(id)) = fonts.get(name) else {
                continue;
            };
            if let Object::Dictionary(font) = self.object(*id)? {
                let type3 = font
                    .get("Subtype")
                    .and_then(Object::as_name)
                    .is_some_and(|subtype| subtype.as_bytes() == b"Type3");
                shared |= type3 && !font.contains_key("Resources");
            }
        }
        let xobjects = self.sub_dictionary(resources, "XObject")?;
        for name in &names.xobjects {
            let Some(Object::Reference(id)) = xobjects.get(name) else {
                // A form held directly can't be a stream: nothing to clean.
                continue;
            };
            let Object::Stream(stream) = self.object(*id)? else {
                continue;
            };
            let form = stream.dictionary().clone();
            let is_form = form
                .get("Subtype")
                .and_then(Object::as_name)
                .is_some_and(|subtype| subtype.as_bytes() == b"Form");
            if !is_form {
                continue;
            }
            if !form.contains_key("Resources") {
                shared = true;
            }
            if depth < MAX_DEPTH && cleaning.forms.insert(*id) {
                self.clean_form(*id, form, limits, cleaning, depth + 1)?;
            }
        }
        Ok(shared)
    }

    // Cleans form `id`, whose dictionary is `form`, and the forms it draws.
    fn clean_form(
        &mut self,
        id: ObjectId,
        mut form: Dictionary,
        limits: Limits,
        cleaning: &mut Cleaning,
        depth: usize,
    ) -> Result<()> {
        let Some(data) = self.decoded(id)? else {
            return Ok(());
        };
        let Some(cleaned) = clean_content(&data, limits) else {
            return Ok(());
        };
        let mut changed = false;
        if let Some(entry) = form.get("Resources").cloned() {
            let resources = self.dictionary_of(Some(entry))?;
            let shared = self.clean_forms(&resources, &cleaned.names, limits, cleaning, depth)?;
            if cleaned.names.complete && !shared {
                let (pruned, removed) = self.pruned(&resources, &cleaned.names)?;
                if removed > 0 {
                    form.insert(Name::from("Resources"), Object::Dictionary(pruned));
                    cleaning.report.resources += removed;
                    changed = true;
                }
            }
        }
        if cleaned.data != data {
            cleaning.report.streams += 1;
            cleaning.report.operations += cleaned.removed;
            changed = true;
        }
        let size = cleaned.data.len();
        if changed && cleaning.holds(size, limits) {
            for key in ["Filter", "DecodeParms", "DL", "Length"] {
                form.remove(key);
            }
            self.set_stream(id, form, cleaned.data);
            self.uncompressed.insert(id);
        }
        Ok(())
    }

    // The decoded data of stream `id`, or `None` if it isn't a stream or its
    // data can't be decoded whole. Cross-reference and object streams, which
    // a damaged file may point at, aren't content: saving leaves them out.
    pub(super) fn decoded(&mut self, id: ObjectId) -> Result<Option<Vec<u8>>> {
        let Object::Stream(stream) = self.object(id)? else {
            return Ok(None);
        };
        let kind = stream.dictionary().get("Type").and_then(Object::as_name);
        if kind.is_some_and(|kind| matches!(kind.as_bytes(), b"XRef" | b"ObjStm")) {
            return Ok(None);
        }
        let Ok(raw) = self.stream_data(id) else {
            return Ok(None);
        };
        Ok(self
            .document
            .resolver()
            .decode(stream.dictionary(), &raw, 0)
            .ok()
            .filter(|decoded| decoded.diagnostics.is_empty())
            .map(|decoded| decoded.data))
    }

    // `resources` with only what `names` names, and how many entries went.
    // Dictionaries with nothing left out stay as they were, shared.
    fn pruned(&mut self, resources: &Dictionary, names: &UsedNames) -> Result<(Dictionary, usize)> {
        let mut pruned = resources.clone();
        let mut removed = 0;
        for key in NAMED {
            let Some(used) = names.under(key.as_bytes()) else {
                continue;
            };
            if resources.get(key).is_none() {
                continue;
            }
            let entries = self.sub_dictionary(resources, key)?;
            let mut kept = Dictionary::new();
            for (name, value) in entries.iter() {
                let default = key == "ColorSpace" && DEFAULT_SPACES.contains(&name.as_bytes());
                if default || used.contains(name.as_bytes()) {
                    kept.insert(name.clone(), value.clone());
                }
            }
            if kept.len() == entries.len() {
                continue;
            }
            removed += entries.len() - kept.len();
            if kept.is_empty() {
                pruned.remove(key);
            } else {
                pruned.insert(Name::from(key), Object::Dictionary(kept));
            }
        }
        Ok((pruned, removed))
    }
}

// `f` of each of `items`, in their order, worked out on every core.
pub(crate) fn parallel_map<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let threads = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(items.len().max(1));
    let deadline = deadline::current();
    let (next, f) = (&next, &f);
    let mut results: Vec<(usize, R)> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                scope.spawn(move || {
                    deadline::within(deadline, || {
                        let mut done = Vec::new();
                        loop {
                            deadline::check();
                            let index = next.fetch_add(1, Ordering::Relaxed);
                            let Some(item) = items.get(index) else {
                                break;
                            };
                            done.push((index, f(item)));
                        }
                        done
                    })
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|worker| worker.join().unwrap_or_else(|panic| resume_unwind(panic)))
            .collect()
    });
    results.sort_by_key(|(index, _)| *index);
    results.into_iter().map(|(_, result)| result).collect()
}
