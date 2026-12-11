//! Checking a file against a standard that restricts PDF for a purpose: PDF/A
//! (ISO 19005), for files kept for the long term, and PDF/UA (ISO 14289), for
//! files everyone can read, with a screen reader too.
//!
//! A check reports each rule the file breaks once, with how many times and
//! where it first breaks it. The rules have names of their own, such as
//! `font-not-embedded`, and each says the clause of the standard it comes
//! from, such as 6.2.11.4.1.

mod convert;
mod pdfa;
mod pdfua;

use std::collections::HashMap;

pub use convert::{PdfaConversion, convert_to_pdfa};
pub use pdfa::{PdfaLevel, check_pdfa};
pub use pdfua::check_pdfua;

use crate::syntax::ObjectId;

/// The most different failures a report keeps: past them it is truncated.
const MAX_FAILURES: usize = 1_000;

/// A rule of a standard that the file breaks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    /// The rule's name, such as `font-not-embedded`.
    pub rule: &'static str,
    /// The clause of the standard the rule comes from, such as `6.2.11.4.1`.
    pub clause: &'static str,
    /// What is wrong, in a sentence.
    pub message: String,
    /// How many times the file breaks it so.
    pub count: usize,
    /// The first page where it does, from 0, if it is on a page.
    pub page: Option<usize>,
    /// The first object where it does, if known.
    pub object: Option<ObjectId>,
}

/// What checking a file against a standard found.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Report {
    /// The standard checked, such as `PDF/A-2b`.
    pub standard: String,
    /// The standard the file says it meets, in its metadata, if it says.
    pub claimed: Option<String>,
    pub failures: Vec<Failure>,
    /// Whether there were more different failures than a report keeps.
    pub truncated: bool,
}

impl Report {
    /// Whether the file breaks none of the rules checked.
    pub fn is_compliant(&self) -> bool {
        self.failures.is_empty()
    }
}

// The failures found so far, each rule and message once.
#[derive(Default)]
pub(crate) struct Findings {
    failures: Vec<Failure>,
    places: HashMap<(&'static str, String), usize>,
    truncated: bool,
}

impl Findings {
    pub(crate) fn add(
        &mut self,
        rule: &'static str,
        message: impl Into<String>,
        page: Option<usize>,
        object: Option<ObjectId>,
    ) {
        let message = message.into();
        if let Some(&at) = self.places.get(&(rule, message.clone())) {
            let failure = &mut self.failures[at];
            failure.count += 1;
            if failure.page.is_none() {
                failure.page = page;
            }
            if failure.object.is_none() {
                failure.object = object;
            }
            return;
        }
        if self.failures.len() >= MAX_FAILURES {
            self.truncated = true;
            return;
        }
        self.places
            .insert((rule, message.clone()), self.failures.len());
        self.failures.push(Failure {
            rule,
            clause: "",
            message,
            count: 1,
            page,
            object,
        });
    }

    /// Keeps a failure found by another check, with its count.
    pub(crate) fn absorb(&mut self, failure: Failure) {
        let key = (failure.rule, failure.message.clone());
        self.add(failure.rule, failure.message, failure.page, failure.object);
        if let Some(&at) = self.places.get(&key) {
            self.failures[at].count += failure.count - 1;
        }
    }

    /// The report, each failure given its clause by `clause`.
    pub(crate) fn report(
        self,
        standard: String,
        claimed: Option<String>,
        clause: impl Fn(&str) -> &'static str,
    ) -> Report {
        let mut failures = self.failures;
        for failure in &mut failures {
            failure.clause = clause(failure.rule);
        }
        Report {
            standard,
            claimed,
            failures,
            truncated: self.truncated,
        }
    }
}
