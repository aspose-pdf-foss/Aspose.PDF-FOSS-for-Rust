//! `Aspose.Pdf.Facades.PdfContentEditor` — a facade for editing page
//! content (links / annotations / attachments / text / stamps), per
//! `capabilities/pdf_content_editor.yaml`.
//!
//! Extends [`SaveableFacade`](crate::SaveableFacade). The annotation-
//! creation overloads cascade-drop (they take the BCL
//! `System.Drawing.Rectangle` / `Color`).
//!
//! What is real here: the viewer-preference accessors, the
//! document-action name constants, link extraction, image replacement
//! and deletion, attaching a file by path, deleting attachments, and
//! the two document-action members — which write the catalog's `/AA`
//! and `/OpenAction` through the `catalog_actions_io` helper.
//!
//! What is not: text replacement and the stamp operations, which need
//! real content-stream editing (a follow-on, and matching the
//! reference's base behaviour — `ReplaceText` returns `false`, the
//! void editors no-op), plus the byte-buffer attachment overload,
//! which pends on a file specification's raw contents.
//!
//! The `GetStamps` (`StampInfo[]`) method and `ReplaceTextStrategy`
//! are dropped; the three text-options properties ship as configurable
//! option bags.

use crate::public::annotation::Annotation;
use crate::public::i_facade::{impl_facade, FacadeBase};
use crate::public::i_saveable_facade::impl_saveable_facade;
use crate::public::text_edit_options::TextEditOptions;
use crate::public::text_replace_options::TextReplaceOptions;
use crate::public::text_search_options::TextSearchOptions;
use crate::public::text_state::TextState;
use crate::internal::content_text_replace::Restyle;
use crate::internal::pending::PENDING;

/// A page-content editing facade.
#[derive(Debug, Default)]
pub struct PdfContentEditor {
    base: FacadeBase,
    viewer_preference: i32,
    text_search_options: TextSearchOptions,
    text_edit_options: TextEditOptions,
    text_replace_options: TextReplaceOptions,
}

impl PdfContentEditor {
    /// Document-action event: document open.
    pub const DOCUMENT_OPEN: &'static str = "DO";
    /// Document-action event: document close.
    pub const DOCUMENT_CLOSE: &'static str = "WC";
    /// Document-action event: document will save.
    pub const DOCUMENT_WILL_SAVE: &'static str = "WS";
    /// Document-action event: document saved.
    pub const DOCUMENT_SAVED: &'static str = "DS";
    /// Document-action event: document will print.
    pub const DOCUMENT_WILL_PRINT: &'static str = "WP";
    /// Document-action event: document printed.
    pub const DOCUMENT_PRINTED: &'static str = "DP";

    /// Construct an unbound editor.
    pub fn new() -> Self {
        Self::default()
    }

    /// Construct bound to an in-memory document.
    pub fn with_document(document: crate::public::document::Document) -> Self {
        Self {
            base: FacadeBase { document: Some(document) },
            ..Self::default()
        }
    }

    /// The link annotations of the bound document, every page.
    ///
    /// Each comes back as a standalone copy carrying every entry its
    /// source would be written with — its `/A` action included — so it
    /// can be written into another document unchanged. It is not a
    /// [`LinkAnnotation`](crate::LinkAnnotation): nothing can build one
    /// of those from a `&dyn Annotation`, so the typed accessors are
    /// not there and the dictionary is.
    pub fn extract_link(&self) -> Vec<Box<dyn Annotation>> {
        let mut out: Vec<Box<dyn Annotation>> = Vec::new();
        let Some(doc) = self.base.document.as_ref() else {
            return out;
        };
        for number in 1..=doc.pages().count() {
            let Ok(page) = doc.pages().get(number) else {
                continue;
            };
            let annots = page.annotations();
            for index in 0..annots.count() {
                if let Ok(a) = annots.get(index) {
                    if a.annotation_type() == crate::public::annotation_type::AnnotationType::Link {
                        out.push(Box::new(
                            crate::public::annotation::LoadedAnnotation::from_model(&*a),
                        ));
                    }
                }
            }
        }
        out
    }

    /// Set the document's viewer-preference flags.
    pub fn change_viewer_preference(&mut self, preference: i32) {
        self.viewer_preference = preference;
    }
    /// The document's viewer-preference flags.
    pub fn get_viewer_preference(&self) -> i32 {
        self.viewer_preference
    }

    /// The text-search options used by content operations.
    pub fn text_search_options(&self) -> &TextSearchOptions {
        &self.text_search_options
    }

    /// The text-edit options used by content operations.
    pub fn text_edit_options(&self) -> &TextEditOptions {
        &self.text_edit_options
    }

    /// The text-replace options used by content operations.
    pub fn text_replace_options(&self) -> &TextReplaceOptions {
        &self.text_replace_options
    }

    /// Attach the file at `path`, described by `description`. The
    /// attachment reaches the document's [`EmbeddedFileCollection`](crate::EmbeddedFileCollection)
    /// and is embedded when the document is saved.
    pub fn add_document_attachment(&mut self, path: &str, description: &str) {
        let Some(doc) = self.base.document.as_mut() else { return };
        doc.embedded_files_mut()
            .add(crate::public::file_specification::FileSpecification::with_file_and_description(
                path.to_string(),
                description.to_string(),
            ));
    }
    /// Attach a file from bytes.
    ///
    /// [`FileSpecification`](crate::FileSpecification) embeds from a
    /// file path; the shipped subset carries no byte-content path onto
    /// an attachment, so there is nowhere for these bytes to go. Write
    /// them to a file and use
    /// [`add_document_attachment`](Self::add_document_attachment).
    ///
    /// Not implemented — pending `file_specification_contents`. Calling
    /// this panics.
    pub fn add_document_attachment_bytes(
        &mut self,
        _bytes: &[u8],
        _name: &str,
        _description: &str,
    ) {
        PENDING("file_specification_contents")
    }

    /// Delete every document attachment. The removal reaches the
    /// document's [`EmbeddedFileCollection`](crate::EmbeddedFileCollection) and persists on save.
    pub fn delete_attachments(&mut self) {
        let Some(doc) = self.base.document.as_mut() else { return };
        doc.embedded_files_mut().delete_all();
    }

    /// Add a document additional action: a JavaScript action the viewer
    /// runs on a document-level event (§12.6.4.4). It reaches the
    /// catalog's `/AA` when the document is saved.
    ///
    /// `event_type` is one of the five keys `/AA` defines:
    ///
    /// | `event_type` | when it runs |
    /// |---|---|
    /// | `"WC"` | before the document is closed |
    /// | `"WS"` | before it is saved |
    /// | `"DS"` | after it is saved |
    /// | `"WP"` | before it is printed |
    /// | `"DP"` | after it is printed |
    ///
    /// Any other string is **discarded silently** — nothing is written
    /// and nothing is raised. The spelled-out names (`"WillClose"` and
    /// friends) are among the strings that do nothing, which is the
    /// mistake worth knowing about; so is `"Open"`, since the open
    /// action is not an `/AA` event at all but the catalog's own
    /// `/OpenAction`. This follows the canonical implementation, which
    /// accepts any string here and writes no entry for one it does not
    /// recognise.
    ///
    /// Adding the same event twice replaces its script. An `/AA` the
    /// document already carries is added to, not replaced, so events
    /// set in an earlier session survive.
    ///
    /// Nothing happens when no document is bound.
    pub fn add_document_additional_action(&mut self, event_type: &str, code: &str) {
        if let Some(doc) = self.base.document.as_mut() {
            doc.add_additional_action(event_type, code);
        }
    }

    /// Remove the document open action — the catalog's `/OpenAction`
    /// (§12.3.2), which is what a viewer follows when the document is
    /// opened. The removal reaches the file when the document is saved.
    ///
    /// Only that one entry is dropped; the document's `/AA` event
    /// actions are a different entry and are left alone. Harmless on a
    /// document that has no open action, and nothing happens when no
    /// document is bound.
    pub fn remove_document_open_action(&mut self) {
        if let Some(doc) = self.base.document.as_mut() {
            doc.remove_open_action();
        }
    }

    /// Replace the image at **1-based** `image_index` on **1-based**
    /// `page` with the file at `path`. The replacement reaches the
    /// page's live [`XImageCollection`](crate::XImageCollection) and
    /// persists when the document is saved. A path that cannot be read
    /// leaves the page untouched.
    pub fn replace_image(&mut self, page: i32, image_index: i32, path: &str) {
        if image_index < 1 {
            return;
        }
        let Ok(bytes) = std::fs::read(path) else { return };
        let Some(doc) = self.base.document.as_ref() else { return };
        let Ok(page) = doc.pages().get(page.max(0) as usize) else { return };
        page.resources()
            .images()
            .replace((image_index - 1) as usize, &bytes);
    }

    /// Delete images by **1-based** index on a **1-based** page. The
    /// removals reach the page's live [`XImageCollection`](crate::XImageCollection) (so a bound
    /// [`PdfExtractor`](crate::PdfExtractor) sees the lower count) and
    /// persist when the document is saved.
    pub fn delete_image(&mut self, page: i32, indices: &[i32]) {
        let Some(doc) = self.base.document.as_ref() else { return };
        let Ok(page) = doc.pages().get(page.max(0) as usize) else { return };
        let images = page.resources().images();
        // Remove highest index first so earlier indices stay valid.
        let mut ordered: Vec<i32> = indices.to_vec();
        ordered.sort_unstable();
        ordered.dedup();
        for &idx in ordered.iter().rev() {
            if idx >= 1 {
                images.delete_at((idx - 1) as usize);
            }
        }
    }

    /// Delete every image on every page. The removals reach each page's
    /// live [`XImageCollection`](crate::XImageCollection) and persist on save.
    pub fn delete_image_all(&mut self) {
        let Some(doc) = self.base.document.as_ref() else { return };
        let pages = doc.pages();
        for n in 1..=pages.count() {
            if let Ok(page) = pages.get(n) {
                page.resources().images().delete_all();
            }
        }
    }

    /// Replace every occurrence of `old` with `new`.
    ///
    /// Every `replace_text*` member funnels through here.
    ///
    /// EAGER, because the return value says whether something WAS
    /// replaced. The other save-through edits in this crate stage a
    /// request and apply it when the document is written, which costs
    /// nothing because they report no outcome; a `bool` cannot be
    /// answered that way without claiming an outcome before the work.
    /// So this serialises the bound document, splices, and rebinds from
    /// the result. One save-and-reload per call is the price of an
    /// honest answer.
    fn replace(
        &mut self,
        old: &str,
        new: &str,
        page: Option<i32>,
        restyle: Restyle,
    ) -> bool {
        let Some(document) = self.base.document.as_ref() else {
            return false;
        };
        let mut bytes = Vec::new();
        if document.save_to_writer(&mut bytes).is_err() {
            return false;
        }
        // Measured: a page beyond the document replaces nothing, and
        // page 0 behaves exactly as page 1.
        let page = page.map(|n| n.max(1) as usize);
        let Some(updated) =
            crate::internal::content_replace_io::replace(&bytes, page, old, new, &restyle)
        else {
            return false;
        };
        match crate::public::document::Document::from_bytes(updated) {
            Ok(fresh) => {
                self.base.document = Some(fresh);
                true
            }
            Err(_) => false,
        }
    }

    /// A [`TextState`] as the primitive's restyle.
    ///
    /// ONLY THE SIZE TRAVELS IN v1. A font change needs the page's
    /// `/Resources /Font` to already name that font — the canonical
    /// ADDS a resource and shows the text in it, which needs the font
    /// embedded first and is out of scope here. When the state names a
    /// font the page does not already carry, the size is applied and
    /// the font is left alone rather than the call failing: the
    /// replacement still happens, which is what the caller asked for.
    fn restyle_from(&self, state: &TextState) -> Restyle {
        let size = state.font_size();
        Restyle {
            font: None,
            size: if size > 0.0 { Some(f64::from(size)) } else { None },
        }
    }

    /// Replace the first occurrence of `old` with `new`, sweeping the
    /// pages in order and stopping at the first page that yields one.
    ///
    /// NOT a replace-all: measured on a two-page document carrying the
    /// same text twice, the canonical rewrites page 1 and leaves page 2
    /// alone. Within a page, a match may span several show operators, a
    /// `TJ` array's elements, a kern or a horizontal move — a run is
    /// the text drawn on ONE LINE, and only a change of vertical
    /// position ends it. The search is case sensitive.
    ///
    /// Text after the replacement is re-anchored so it does not shift:
    /// each following show operator on the same line gets an absolute
    /// `Tm` at its own position plus the width the replacement gained
    /// or lost. **Measured in the state the replacement is actually
    /// drawn in**, which is a declared divergence — the canonical
    /// measures in the state it had before the call, and so draws the
    /// trailing text under the replacement whenever a style changes
    /// its width.
    ///
    /// Returns `false`, leaving the document untouched, when there is
    /// no match, when the font cannot represent `new`, or when a glyph
    /// width is unknown. An unrepresentable replacement REFUSES rather
    /// than encoding what fits: the alternative is a page that renders
    /// as mojibake and reports success.
    pub fn replace_text(&mut self, old: &str, new: &str) -> bool {
        self.replace(old, new, None, Restyle::default())
    }
    /// Replace on a specific 1-based page.
    ///
    /// Replace the first occurrence on `page`, as
    /// [`replace_text`](Self::replace_text) does across the document.
    ///
    /// `page` is ONE-BASED, and 0 behaves exactly as 1 — measured, not
    /// assumed; it does not mean "every page", which is the reading an
    /// implementer reaching for a sentinel would pick. A page beyond
    /// the document replaces nothing and returns `false`.
    pub fn replace_text_on_page(&mut self, old: &str, page: i32, new: &str) -> bool {
        self.replace(old, new, Some(page), Restyle::default())
    }
    /// Replace with a styling state.
    ///
    /// Replace the first occurrence and draw it in `state`.
    ///
    /// Only the SIZE of the state travels in v1; see
    /// [`Self::replace_text`] for the rest of the behaviour and
    /// `restyle_from` for why a font change needs work this crate has
    /// not done. The replaced run is wrapped in its own `Tf`, with the
    /// original font and size restored immediately after, so nothing
    /// else on the page is restyled.
    pub fn replace_text_styled(&mut self, old: &str, new: &str, state: TextState) -> bool {
        let restyle = self.restyle_from(&state);
        self.replace(old, new, None, restyle)
    }
    /// Replace on a page with a styling state.
    ///
    /// Replace the first occurrence on `page` and draw it in `state` —
    /// [`replace_text_on_page`](Self::replace_text_on_page) and
    /// [`replace_text_styled`](Self::replace_text_styled) together.
    pub fn replace_text_on_page_styled(
        &mut self,
        old: &str,
        page: i32,
        new: &str,
        state: TextState,
    ) -> bool {
        let restyle = self.restyle_from(&state);
        self.replace(old, new, Some(page), restyle)
    }
    /// Replace the first occurrence of `old` with `new`, drawing the
    /// replacement at `font_size` instead of the size already in
    /// effect.
    ///
    /// **This was `replace_text_count` until 1.26.12, and the name was
    /// wrong.** The canonical's fourth `ReplaceText` overload takes a
    /// FONT SIZE, not an occurrence count — the shared API catalogue
    /// names the parameter `fontSize`, and no counting overload
    /// exists. The old name invented behaviour this library never
    /// agreed to implement; nothing could depend on it, because the
    /// body panics.
    ///
    pub fn replace_text_with_font_size(
        &mut self,
        old: &str,
        new: &str,
        font_size: i32,
    ) -> bool {
        // Measured: the size is emitted verbatim before the replaced
        // run and the ORIGINAL size restored after it, and 0 is
        // accepted without complaint.
        let restyle = Restyle { font: None, size: Some(f64::from(font_size)) };
        self.replace(old, new, None, restyle)
    }

    /// Delete stamps by id on a page.
    ///
    /// Every stamp member funnels through here.
    ///
    /// EAGER, like the text-replacement path and for the same reason:
    /// the document has to be read to find the stamps at all, so there
    /// is nothing to gain by staging. One save-and-reload per call.
    ///
    /// A stamp this does not find is a SILENT NO-OP — no panic, no
    /// partial application. These members return nothing, so a caller
    /// cannot tell "done" from "nothing matched"; that is the
    /// reference implementation's behaviour, measured.
    fn stamp_op(
        &mut self,
        page: Option<i32>,
        select: crate::internal::stamp_block_io::Select,
        action: crate::internal::stamp_block_io::Action,
    ) {
        let Some(document) = self.base.document.as_ref() else {
            return;
        };
        let mut bytes = Vec::new();
        if document.save_to_writer(&mut bytes).is_err() {
            return;
        }
        let page = page.map(|n| n.max(1) as usize);
        let Some(updated) =
            crate::internal::stamp_block_io::apply(&bytes, page, &select, action)
        else {
            return;
        };
        if let Ok(fresh) = crate::public::document::Document::from_bytes(updated) {
            // A DELETED stamp's form XObject stays in the file behind the
            // block rewrite unless the save compacts — measured. The
            // document was just reloaded and so is "clean"; tell it.
            if matches!(action, crate::internal::stamp_block_io::Action::Delete) {
                fresh.note_removal();
            }
            self.base.document = Some(fresh);
        }
    }

    /// Stop the stamps at `indices` on `page` from drawing.
    ///
    /// **These are INDICES, not identifiers** — positions among the
    /// page's stamps, zero-based. The canonical names this parameter
    /// `index`; an earlier signature here called it `ids`, which it
    /// never was.
    ///
    /// THE INDICES RESOLVE AGAINST THE NUMBERING BEFORE THE CALL, which
    /// is why this takes a slice at all: deleting a stamp renumbers the
    /// ones after it, so `[0, 2]` in one call reaches the first and the
    /// third, while two calls of `[0]` reach the first and then the
    /// second. Applying the slice one index at a time agrees with the
    /// canonical only when the targets are consecutive.
    ///
    /// The stamp's Form XObject is left in the file; only the draw is
    /// removed. Two blocks may draw the same form, so deleting the
    /// object could blank an unrelated stamp.
    pub fn delete_stamp(&mut self, page: i32, indices: &[i32]) {
        self.stamp_op(
            Some(page),
            crate::internal::stamp_block_io::Select::Indices(indices.to_vec()),
            crate::internal::stamp_block_io::Action::Delete,
        );
    }
    /// Delete stamps by id across the document.
    ///
    /// Stop the stamps with these identifiers from drawing, ON EVERY
    /// PAGE. The page-less variant sweeps the document.
    pub fn delete_stamp_by_ids(&mut self, ids: &[i32]) {
        self.stamp_op(
            None,
            crate::internal::stamp_block_io::Select::Ids(ids.to_vec()),
            crate::internal::stamp_block_io::Action::Delete,
        );
    }
    /// Delete stamps by id on a page.
    ///
    /// Stop the stamps with these identifiers from drawing, on `page`.
    pub fn delete_stamp_by_ids_on_page(&mut self, page: i32, ids: &[i32]) {
        self.stamp_op(
            Some(page),
            crate::internal::stamp_block_io::Select::Ids(ids.to_vec()),
            crate::internal::stamp_block_io::Action::Delete,
        );
    }
    /// Delete a stamp by id on a page.
    ///
    /// Stop the stamp with this identifier from drawing, on `page`.
    pub fn delete_stamp_by_id(&mut self, page: i32, id: i32) {
        self.stamp_op(
            Some(page),
            crate::internal::stamp_block_io::Select::Ids(vec![id]),
            crate::internal::stamp_block_io::Action::Delete,
        );
    }
    /// Delete a stamp by id across the document.
    ///
    /// Stop the stamp with this identifier from drawing, ON EVERY
    /// PAGE — the page-less overload.
    pub fn delete_stamp_by_id_global(&mut self, id: i32) {
        self.stamp_op(
            None,
            crate::internal::stamp_block_io::Select::Ids(vec![id]),
            crate::internal::stamp_block_io::Action::Delete,
        );
    }
    /// Hide a stamp by id.
    ///
    /// Hide a stamp REVERSIBLY: the draw is replaced by a marked-content
    /// tag naming the form, which is what
    /// [`show_stamp_by_id`](Self::show_stamp_by_id) reads to put it
    /// back. A hidden stamp is still a stamp — it keeps its index and
    /// can be found again; a deleted one is not.
    pub fn hide_stamp_by_id(&mut self, page: i32, id: i32) {
        self.stamp_op(
            Some(page),
            crate::internal::stamp_block_io::Select::Ids(vec![id]),
            crate::internal::stamp_block_io::Action::Hide,
        );
    }
    /// Show a stamp by id.
    ///
    /// Put a hidden stamp's draw back, from the form name its tag
    /// carries. A stamp that was DELETED rather than hidden cannot be
    /// shown: the form name is gone from the stream, which is the
    /// difference between the two operations.
    pub fn show_stamp_by_id(&mut self, page: i32, id: i32) {
        self.stamp_op(
            Some(page),
            crate::internal::stamp_block_io::Select::Ids(vec![id]),
            crate::internal::stamp_block_io::Action::Show,
        );
    }
    /// Move a stamp by id.
    ///
    /// Move a stamp to absolute `(x, y)`.
    ///
    /// Only the translation of the block's matrix is rewritten, so a
    /// rotation or a scale already there survives.
    ///
    /// **Declared divergence for a ROTATED stamp.** The canonical
    /// places the rotated bounding box's lower-left corner on
    /// `(x, y)`, which needs the stamp's drawn extent — nothing a
    /// content stream carries. This writes `(x, y)` as the
    /// translation: exact for an unrotated stamp, which is every stamp
    /// this crate writes, and off by the rotated box's offset
    /// otherwise.
    pub fn move_stamp_by_id(&mut self, page: i32, id: i32, x: f64, y: f64) {
        self.stamp_op(
            Some(page),
            crate::internal::stamp_block_io::Select::Ids(vec![id]),
            crate::internal::stamp_block_io::Action::MoveTo(x, y),
        );
    }
    /// Move a stamp by index.
    ///
    /// Move the stamp at `stamp_index` on `page` to absolute `(x, y)`
    /// — [`move_stamp_by_id`](Self::move_stamp_by_id) addressed by
    /// position instead. The index is zero-based and counts only
    /// stamps, so a deleted one is not among them.
    pub fn move_stamp(&mut self, page: i32, stamp_index: i32, x: f64, y: f64) {
        self.stamp_op(
            Some(page),
            crate::internal::stamp_block_io::Select::Indices(vec![stamp_index]),
            crate::internal::stamp_block_io::Action::MoveTo(x, y),
        );
    }
}

impl_facade!(PdfContentEditor);
impl_saveable_facade!(PdfContentEditor);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::public::document::Document;

    #[test]
    fn document_action_constants() {
        assert_eq!(PdfContentEditor::DOCUMENT_OPEN, "DO");
        assert_eq!(PdfContentEditor::DOCUMENT_CLOSE, "WC");
        assert_eq!(PdfContentEditor::DOCUMENT_WILL_SAVE, "WS");
        assert_eq!(PdfContentEditor::DOCUMENT_SAVED, "DS");
        assert_eq!(PdfContentEditor::DOCUMENT_WILL_PRINT, "WP");
        assert_eq!(PdfContentEditor::DOCUMENT_PRINTED, "DP");
    }

    #[test]
    fn viewer_preference_round_trips() {
        let mut ed = PdfContentEditor::with_document(Document::new());
        ed.change_viewer_preference(4);
        assert_eq!(ed.get_viewer_preference(), 4);
        ed.delete_image_all();
        ed.delete_attachments();
    }

    /// The unbound case, which must be absorbed rather than panic.
    /// The real behaviour is covered by the primitive's gate driver
    /// over the corpus and by the end-to-end tests in
    /// `tests/public/facades_content_test.rs`.
    #[test]
    fn replace_text_on_an_unbound_editor_is_false() {
        let mut ed = PdfContentEditor::new();
        assert!(!ed.replace_text("a", "b"));
        assert!(!ed.replace_text_on_page("a", 1, "b"));
        assert!(!ed.replace_text_with_font_size("a", "b", 12));
    }

    /// The unbound case, which must be absorbed. The real behaviour is
    /// covered by the primitive's gate driver over the corpus and by
    /// the end-to-end tests in
    /// `tests/public/facades_content_test.rs`.
    #[test]
    fn the_stamp_members_absorb_an_unbound_editor() {
        let mut ed = PdfContentEditor::new();
        ed.delete_stamp(1, &[0]);
        ed.delete_stamp_by_id(1, 101);
        ed.delete_stamp_by_id_global(101);
        ed.delete_stamp_by_ids(&[101]);
        ed.delete_stamp_by_ids_on_page(1, &[101]);
        ed.hide_stamp_by_id(1, 101);
        ed.show_stamp_by_id(1, 101);
        ed.move_stamp(1, 0, 10.0, 10.0);
        ed.move_stamp_by_id(1, 101, 10.0, 10.0);
        assert!(ed.document().is_none());
    }
}
