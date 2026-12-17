//! `Aspose.Pdf.DocumentInfo` — typed accessor over a
//! `Document`'s `/Info` dictionary (PDF 32000-1:2008 §14.3.3).
//!
//! Predefined keys are exposed as named accessors;
//! arbitrary keys are managed via [`add`](DocumentInfo::add) /
//! [`remove`](DocumentInfo::remove) / [`clear`](DocumentInfo::clear) /
//! [`clear_custom_data`](DocumentInfo::clear_custom_data).
//!
//! Mutations through this type stay in-memory: they are visible
//! to subsequent getter calls on the same instance, but do NOT
//! mark the owning [`Document`](crate::Document) for incremental
//! save. The persisted-on-save path is
//! [`Document::set_title`](crate::Document::set_title); future
//! beats add typed `set_<key>` shortcuts for the rest of the
//! predefined surface.

use super::error::Error;

/// Predefined keys exposed as named typed accessors. Order
/// matches the canonical .NET enumeration. Custom keys land
/// after these in insertion order.
const PREDEFINED_KEYS: &[&str] = &[
    "Title",
    "Author",
    "Subject",
    "Keywords",
    "Creator",
    "Producer",
    "Trapped",
    "CreationDate",
    "ModDate",
    "CreationTimeZone",
    "ModTimeZone",
];

/// Typed accessor over a [`Document`](crate::Document)'s
/// `/Info` dictionary.
///
/// `DocumentInfo` carries a list of `(key, value)` pairs in
/// insertion order. Reading a key that is absent returns the
/// empty string `""` (the canonical "unset" representation).
#[derive(Debug, Clone, Default)]
pub struct DocumentInfo {
    entries: Vec<(String, String)>,
    /// Whether any entry changed since load.
    ///
    /// Raised by EVERY edit through `Document::info_mut()` — `add`,
    /// `remove`, the setters, a custom key — and read by
    /// `Document::save`. An edit that does not raise it is silently
    /// discarded on save: the file comes back byte-identical.
    dirty: bool,
    /// Whether an entry was REMOVED. The removed value stays in the
    /// superseded `/Info` object unless the save compacts — measured.
    removed: bool,
}

/// Equal when the ENTRIES are equal. The change-tracking flags are
/// bookkeeping about the save, not part of the information.
impl PartialEq for DocumentInfo {
    fn eq(&self, other: &Self) -> bool {
        self.entries == other.entries
    }
}

impl DocumentInfo {
    /// Construct an empty `DocumentInfo`. Equivalent to a
    /// document with no `/Info` dictionary.
    pub fn new() -> Self {
        Self::default()
    }

    /// True iff `key` backs one of the predefined named
    /// accessors below.
    pub fn is_predefined_key(key: &str) -> bool {
        PREDEFINED_KEYS.contains(&key)
    }

    /// Add a custom `(key, value)` pair. Returns
    /// [`Error::DuplicateInfoKey`] when `key` is already
    /// present.
    ///
    /// To set a predefined key, prefer the typed
    /// `set_<name>` methods — they overwrite rather than error.
    pub fn add(
        &mut self,
        key: impl Into<String>,
        value: impl Into<String>,
    ) -> Result<(), Error> {
        let key = key.into();
        if self.entries.iter().any(|(k, _)| *k == key) {
            return Err(Error::DuplicateInfoKey(key));
        }
        self.entries.push((key, value.into()));
        self.dirty = true;
        Ok(())
    }

    /// Remove the entry under `key`, if any. No-op when absent.
    pub fn remove(&mut self, key: &str) {
        let before = self.entries.len();
        self.entries.retain(|(k, _)| k != key);
        self.mark_removed_if(before);
    }

    /// Remove every entry — both predefined and custom.
    pub fn clear(&mut self) {
        let before = self.entries.len();
        self.entries.clear();
        self.mark_removed_if(before);
    }

    /// Remove only the custom (non-predefined) keys; leaves
    /// the predefined named entries intact.
    pub fn clear_custom_data(&mut self) {
        let before = self.entries.len();
        self.entries
            .retain(|(k, _)| Self::is_predefined_key(k));
        self.mark_removed_if(before);
    }

    fn mark_removed_if(&mut self, before: usize) {
        if self.entries.len() != before {
            self.dirty = true;
            self.removed = true;
        }
    }

    /// Whether any entry changed since load.
    pub(crate) fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Whether an entry was removed since load.
    pub(crate) fn has_removed(&self) -> bool {
        self.removed
    }

    /// Forget the change flags — for a model built from a file, whose
    /// entries were loaded, not edited.
    pub(crate) fn mark_clean(&mut self) {
        self.dirty = false;
        self.removed = false;
    }

    /// Read-only view of every `(key, value)` pair in
    /// insertion order.
    pub fn entries(&self) -> &[(String, String)] {
        &self.entries
    }

    fn get(&self, key: &str) -> &str {
        self.entries
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
            .unwrap_or("")
    }

    pub(crate) fn set_entry(
        &mut self,
        key: impl Into<String>,
        value: impl Into<String>,
    ) {
        let key = key.into();
        let value = value.into();
        if let Some(slot) = self.entries.iter_mut().find(|(k, _)| *k == key) {
            if slot.1 == value {
                return;
            }
            slot.1 = value;
        } else {
            self.entries.push((key, value));
        }
        self.dirty = true;
    }
}

// ============================================================
// Typed accessors for the predefined keys.
// ============================================================

macro_rules! predefined_accessor {
    ($key:literal, $getter:ident, $setter:ident, $doc:literal) => {
        impl DocumentInfo {
            #[doc = $doc]
            ///
            /// Returns `""` when the entry is absent.
            pub fn $getter(&self) -> &str {
                self.get($key)
            }

            #[doc = $doc]
            #[doc = ""]
            #[doc = "Overwrites any existing value for this key. The change"]
            #[doc = "is written on the next save of the document this came"]
            #[doc = "from via `Document::info_mut`."]
            pub fn $setter(&mut self, value: impl Into<String>) {
                self.set_entry($key, value);
            }
        }
    };
}

predefined_accessor!("Title", title, set_title, "PDF `/Info /Title`.");
predefined_accessor!("Author", author, set_author, "PDF `/Info /Author`.");
predefined_accessor!("Subject", subject, set_subject, "PDF `/Info /Subject`.");
predefined_accessor!(
    "Keywords",
    keywords,
    set_keywords,
    "PDF `/Info /Keywords`."
);
predefined_accessor!("Creator", creator, set_creator, "PDF `/Info /Creator`.");
predefined_accessor!(
    "Producer",
    producer,
    set_producer,
    "PDF `/Info /Producer`."
);
predefined_accessor!(
    "Trapped",
    trapped,
    set_trapped,
    "PDF `/Info /Trapped` — conventionally `True` / `False` / `Unknown`."
);
predefined_accessor!(
    "CreationDate",
    creation_date,
    set_creation_date,
    "PDF `/Info /CreationDate` — typically `D:YYYYMMDDHHmmSSOHH'mm'`."
);
predefined_accessor!(
    "ModDate",
    mod_date,
    set_mod_date,
    "PDF `/Info /ModDate` — typically `D:YYYYMMDDHHmmSSOHH'mm'`."
);
