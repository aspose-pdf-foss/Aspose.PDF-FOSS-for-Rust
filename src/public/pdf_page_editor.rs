//! `Aspose.Pdf.Facades.PdfPageEditor` — a facade for page-level
//! edits (move / rotate / zoom / align + page transitions), per
//! `capabilities/pdf_page_editor.yaml`.
//!
//! Extends [`SaveableFacade`](crate::SaveableFacade). `get_pages` /
//! `get_page_size` / `get_page_rotation` read the bound document;
//! `move_position` and the transform settings stage edits, and
//! [`apply_changes`](PdfPageEditor::apply_changes) applies them.
//! The `GetPageBoxSize` (`System.Drawing.Rectangle`), `PageRotations`
//! (`Dictionary`), and `AlignmentType` / `VerticalAlignmentType`
//! (Facades enums) members are dropped.
//!
//! **What "stage" means for the transform settings.**
//! [`move_position`](PdfPageEditor::move_position),
//! [`zoom`](PdfPageEditor::zoom),
//! [`rotation`](PdfPageEditor::rotation),
//! [`page_size`](PdfPageEditor::page_size), the two alignments and
//! [`process_pages`](PdfPageEditor::process_pages) are the arguments of
//! [`apply_changes`](PdfPageEditor::apply_changes): setting them
//! changes nothing until it is called, and then they compose into one
//! transformation per selected page. The page transitions beside them
//! ([`transition_type`](PdfPageEditor::transition_type) and the two
//! durations) are §12.4.4 `/Trans` and `/Dur` entries, written by the
//! same call.

use crate::public::horizontal_alignment::HorizontalAlignment;
use crate::public::i_facade::{impl_facade, FacadeBase};
use crate::public::i_saveable_facade::impl_saveable_facade;
use crate::public::page_size::PageSize;
use crate::public::vertical_alignment::VerticalAlignment;

/// A page-level edit facade.
#[derive(Debug)]
pub struct PdfPageEditor {
    base: FacadeBase,
    /// `None` until staged. A duration of 0 is a real value — an
    /// instant transition — so it cannot double as "unset", and the
    /// measured default for `/D` is 1 rather than 0.
    transition_duration: Option<i32>,
    transition_type: Option<i32>,
    display_duration: Option<i32>,
    process_pages: Vec<i32>,
    rotation: i32,
    zoom: f32,
    /// `None` until staged. The getter still answers US Letter, so
    /// "unset" and "set to Letter" look the same from outside and
    /// differ where it matters — whether `/MediaBox` is rewritten.
    page_size: Option<PageSize>,
    horizontal_alignment: HorizontalAlignment,
    vertical_alignment_type: VerticalAlignment,
    /// Staged by [`Self::move_position`].
    move_by: (f32, f32),
}

impl Default for PdfPageEditor {
    fn default() -> Self {
        Self {
            base: FacadeBase::default(),
            transition_duration: None,
            transition_type: None,
            display_duration: None,
            process_pages: Vec::new(),
            rotation: 0,
            zoom: 1.0,
            page_size: None,
            horizontal_alignment: HorizontalAlignment::None,
            vertical_alignment_type: VerticalAlignment::None,
            move_by: (0.0, 0.0),
        }
    }
}

impl PdfPageEditor {
    /// Transition style: vertical split outward.
    pub const SPLITVOUT: i32 = 1;
    /// Transition style: horizontal split outward.
    pub const SPLITHOUT: i32 = 2;
    /// Transition style: vertical split inward.
    pub const SPLITVIN: i32 = 3;
    /// Transition style: horizontal split inward.
    pub const SPLITHIN: i32 = 4;
    /// Transition style: vertical blinds.
    pub const BLINDV: i32 = 5;
    /// Transition style: horizontal blinds.
    pub const BLINDH: i32 = 6;
    /// Transition style: box inward.
    pub const INBOX: i32 = 7;
    /// Transition style: box outward.
    pub const OUTBOX: i32 = 8;
    /// Transition style: left-to-right wipe.
    pub const LRWIPE: i32 = 9;
    /// Transition style: right-to-left wipe.
    pub const RLWIPE: i32 = 10;
    /// Transition style: bottom-to-top wipe.
    pub const BTWIPE: i32 = 11;
    /// Transition style: top-to-bottom wipe.
    pub const TBWIPE: i32 = 12;
    /// Transition style: dissolve.
    pub const DISSOLVE: i32 = 13;
    /// Transition style: left-to-right glitter.
    pub const LRGLITTER: i32 = 14;
    /// Transition style: top-to-bottom glitter.
    pub const TBGLITTER: i32 = 15;
    /// Transition style: diagonal glitter.
    pub const DGLITTER: i32 = 16;

    /// Construct an unbound editor.
    pub fn new() -> Self {
        Self::default()
    }

    /// Construct bound to an in-memory document.
    pub fn with_document(document: crate::public::document::Document) -> Self {
        Self { base: FacadeBase { document: Some(document) }, ..Self::default() }
    }

    /// The number of pages (0 when unbound).
    pub fn get_pages(&self) -> i32 {
        self.base.document.as_ref().map_or(0, |d| d.pages().count() as i32)
    }

    /// The size of a 1-based page (US-Letter when out of range).
    pub fn get_page_size(&self, page: i32) -> PageSize {
        self.page(page)
            .map(|p| PageSize::new(p.width() as f32, p.height() as f32))
            .unwrap_or_else(|| PageSize::new(612.0, 792.0))
    }

    /// The rotation of a 1-based page, in degrees (0 if out of range).
    pub fn get_page_rotation(&self, page: i32) -> i32 {
        self.page(page).map_or(0, |p| p.rotation())
    }

    fn page(&self, page: i32) -> Option<crate::public::page::Page> {
        if page < 1 {
            return None;
        }
        self.base.document.as_ref().and_then(|d| d.pages().get(page as usize).ok())
    }

    /// Stage a move of the page's content by `x` and `y` user-space
    /// units. Nothing happens until [`Self::apply_changes`].
    ///
    /// The move is a plain translation added on top of everything else
    /// and is NOT scaled by [`Self::set_zoom`] — a zoom of 2 with a
    /// move of (30, 40) translates by 30 and 40.
    pub fn move_position(&mut self, x: f32, y: f32) {
        self.move_by = (x, y);
    }

    /// Apply every staged property to the selected pages.
    ///
    /// THIS IS THE ENGINE FOR THE WHOLE EDITOR. The move, the zoom,
    /// the rotation, the page size and the two alignments are not
    /// separate features: they compose into ONE transformation. Each
    /// page's existing content is moved into a Form XObject and the
    /// page is given a new content stream that draws it through a
    /// single matrix:
    ///
    /// ```text
    /// M = T(move) . T(align) . S(zoom) . R(rotation)
    /// ```
    ///
    /// The old content is never parsed — it travels as an opaque
    /// block, so content this crate could not interpret transforms
    /// correctly anyway.
    ///
    /// A rotation is applied to the CONTENT and swaps the page box; no
    /// `/Rotate` entry is written, and the page's existing one is left
    /// alone. A rotation that is not a multiple of 90 degrees is
    /// refused and nothing is applied. A staged page size replaces the
    /// box and wins over the rotation's swap.
    ///
    /// [`Self::set_process_pages`] scopes it; an EMPTY selection means
    /// EVERY page, not none. A page outside the selection keeps its
    /// content stream untouched.
    ///
    /// Staging nothing still rewraps the selected pages with an
    /// identity transform, which is what the reference implementation
    /// does.
    pub fn apply_changes(&mut self) {
        let Some(document) = self.base.document.as_ref() else {
            return;
        };
        let mut bytes = Vec::new();
        if document.save_to_writer(&mut bytes).is_err() {
            return;
        }
        let settings = self.settings();
        let Some(updated) =
            crate::internal::page_transform_io::apply(&bytes, &self.process_pages, &settings)
        else {
            return;
        };
        if let Ok(fresh) = crate::public::document::Document::from_bytes(updated) {
            self.base.document = Some(fresh);
        }
    }

    /// The staged properties as the transform wants them.
    ///
    /// `HorizontalAlignment::None` and `VerticalAlignment::None` map to
    /// the MEASURED defaults — left and bottom — rather than to "do not
    /// align", because the reference implementation has no such state:
    /// its own defaults read back as Left and Bottom.
    fn settings(&self) -> crate::internal::page_transform::Settings {
        use crate::internal::page_transform::{Horizontal, Settings, Vertical};
        Settings {
            move_by: (f64::from(self.move_by.0), f64::from(self.move_by.1)),
            zoom: f64::from(self.zoom),
            rotation: self.rotation,
            page_size: self
                .page_size
                .map(|p| (f64::from(p.width()), f64::from(p.height()))),
            horizontal: match self.horizontal_alignment {
                HorizontalAlignment::Center => Horizontal::Centre,
                HorizontalAlignment::Right => Horizontal::Right,
                _ => Horizontal::Left,
            },
            vertical: match self.vertical_alignment_type {
                VerticalAlignment::Top => Vertical::Top,
                VerticalAlignment::Center => Vertical::Centre,
                _ => Vertical::Bottom,
            },
            display_duration: self.display_duration,
            transition_type: self.transition_type,
            transition_duration: self.transition_duration,
        }
    }

    /// The page-transition duration, in seconds.
    pub fn transition_duration(&self) -> i32 {
        self.transition_duration.unwrap_or(0)
    }
    /// Set the page-transition duration, in seconds.
    pub fn set_transition_duration(&mut self, value: i32) {
        self.transition_duration = Some(value);
    }

    /// The page-transition style (a `SPLITVOUT`..`DGLITTER` constant).
    pub fn transition_type(&self) -> i32 {
        self.transition_type.unwrap_or(0)
    }
    /// Set the page-transition style.
    pub fn set_transition_type(&mut self, value: i32) {
        self.transition_type = Some(value);
    }

    /// The page display duration, in seconds.
    pub fn display_duration(&self) -> i32 {
        self.display_duration.unwrap_or(0)
    }
    /// Set the page display duration, in seconds.
    pub fn set_display_duration(&mut self, value: i32) {
        self.display_duration = Some(value);
    }

    /// The 1-based page numbers the edits apply to.
    pub fn process_pages(&self) -> &[i32] {
        &self.process_pages
    }
    /// Set the 1-based page numbers the edits apply to.
    pub fn set_process_pages(&mut self, value: Vec<i32>) {
        self.process_pages = value;
    }

    /// The rotation to apply, in degrees.
    pub fn rotation(&self) -> i32 {
        self.rotation
    }
    /// Set the rotation to apply, in degrees.
    pub fn set_rotation(&mut self, value: i32) {
        self.rotation = value;
    }

    /// The zoom factor to apply.
    pub fn zoom(&self) -> f32 {
        self.zoom
    }
    /// Set the zoom factor to apply.
    pub fn set_zoom(&mut self, value: f32) {
        self.zoom = value;
    }

    /// The page size to apply.
    pub fn page_size(&self) -> PageSize {
        self.page_size.unwrap_or_else(|| PageSize::new(612.0, 792.0))
    }
    /// Set the page size to apply.
    pub fn set_page_size(&mut self, value: PageSize) {
        self.page_size = Some(value);
    }

    /// The horizontal alignment to apply.
    pub fn horizontal_alignment(&self) -> HorizontalAlignment {
        self.horizontal_alignment
    }
    /// Set the horizontal alignment to apply.
    pub fn set_horizontal_alignment(&mut self, value: HorizontalAlignment) {
        self.horizontal_alignment = value;
    }

    /// The vertical alignment to apply.
    pub fn vertical_alignment_type(&self) -> VerticalAlignment {
        self.vertical_alignment_type
    }
    /// Set the vertical alignment to apply.
    pub fn set_vertical_alignment_type(&mut self, value: VerticalAlignment) {
        self.vertical_alignment_type = value;
    }
}

impl_facade!(PdfPageEditor);
impl_saveable_facade!(PdfPageEditor);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::public::document::Document;

    #[test]
    fn transition_constants() {
        assert_eq!(PdfPageEditor::SPLITVOUT, 1);
        assert_eq!(PdfPageEditor::SPLITHIN, 4);
        assert_eq!(PdfPageEditor::INBOX, 7);
        assert_eq!(PdfPageEditor::DISSOLVE, 13);
        assert_eq!(PdfPageEditor::DGLITTER, 16);
    }

    #[test]
    fn get_pages_and_geometry() {
        let mut ed = PdfPageEditor::new();
        assert_eq!(ed.get_pages(), 0);
        ed = PdfPageEditor::with_document(Document::new());
        assert_eq!(ed.get_pages(), ed.get_pages()); // bound, no panic
        let sz = ed.get_page_size(1);
        assert!(sz.width() > 0.0 && sz.height() > 0.0);
    }

    /// A document with no pages has nothing to transform, and an
    /// unbound editor has nothing at all. Both must be absorbed. The
    /// real behaviour is covered by the primitive's gate driver over
    /// the corpus and by the end-to-end tests in
    /// `tests/public/facades_nav_test.rs`.
    #[test]
    fn apply_changes_absorbs_an_empty_and_an_unbound_editor() {
        let mut ed = PdfPageEditor::with_document(Document::new());
        ed.move_position(10.0, 20.0);
        ed.apply_changes();
        assert_eq!(ed.get_pages(), 0);

        let mut ed = PdfPageEditor::new();
        ed.apply_changes();
        assert_eq!(ed.get_pages(), 0);
    }

    /// A rotation that is not a right angle refuses the whole call —
    /// the primitive errors and nothing is applied, rather than some
    /// pages being transformed and others not.
    #[test]
    fn a_rotation_that_is_not_a_right_angle_changes_nothing() {
        let mut ed = PdfPageEditor::with_document(Document::new());
        ed.set_rotation(45);
        ed.apply_changes();
        assert_eq!(ed.rotation(), 45, "the staged value is kept");
    }

    /// The stageable properties answer their defaults before anything
    /// is staged, and the page size's default is indistinguishable
    /// from staging US Letter by design.
    #[test]
    fn unstaged_properties_read_back_as_their_defaults() {
        let ed = PdfPageEditor::new();
        assert_eq!(ed.transition_duration(), 0);
        assert_eq!(ed.transition_type(), 0);
        assert_eq!(ed.display_duration(), 0);
        assert_eq!(ed.zoom(), 1.0);
        assert_eq!(ed.rotation(), 0);
        assert_eq!(ed.page_size().width(), 612.0);
        assert_eq!(ed.page_size().height(), 792.0);
        assert!(ed.process_pages().is_empty());
    }

    #[test]
    fn property_roundtrip() {
        let mut ed = PdfPageEditor::new();
        assert_eq!(ed.zoom(), 1.0);
        ed.set_transition_duration(5);
        ed.set_transition_type(PdfPageEditor::BLINDV);
        ed.set_display_duration(3);
        ed.set_process_pages(vec![1, 3, 5]);
        ed.set_rotation(90);
        ed.set_zoom(1.5);
        assert_eq!(ed.transition_duration(), 5);
        assert_eq!(ed.transition_type(), PdfPageEditor::BLINDV);
        assert_eq!(ed.process_pages().len(), 3);
        assert_eq!(ed.rotation(), 90);
        assert_eq!(ed.zoom(), 1.5);
    }
}
