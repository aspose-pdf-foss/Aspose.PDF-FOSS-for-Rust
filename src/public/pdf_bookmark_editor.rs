//! `Aspose.Pdf.Facades.PdfBookmarkEditor` — a facade for creating /
//! extracting / editing document bookmarks, per
//! `capabilities/pdf_bookmark_editor.yaml`.
//!
//! Extends [`SaveableFacade`](crate::SaveableFacade). Every member
//! acts on the bound document's outline: what is created, renamed or
//! deleted is in the file on save, and what is extracted is read from
//! it. A [`Bookmark`] is a descriptor of one outline item, not a
//! separate list the editor keeps.
//!
//! The XML and HTML **exports** are implemented, against the
//! `bookmark_export` foundation primitive. They read the document's
//! `/Outlines` rather than the editor's list, which is what the
//! canonical does. XML **import** is implemented too, against the
//! `bookmark_import` primitive — the writer's format read backwards,
//! plus the rules only a reader meets. The canonical's import throws
//! only for a URI destination, and the bytes to read are the ones the
//! export already writes. See the member for the three places where
//! this deliberately does not match the canonical. The `Color` create
//! overload and the `Stream` XML overloads are dropped.

use crate::public::bookmark::Bookmark;
use crate::internal::bookmark_edit;
use crate::public::bookmarks::Bookmarks;
use crate::public::document::{Document, LoadedDestination};
use crate::public::outline_item_collection::OutlineItemCollection;
use crate::public::error::Error;
use crate::public::i_facade::{impl_facade, FacadeBase};
use crate::public::i_saveable_facade::impl_saveable_facade;
use std::path::Path;

/// A document bookmark editor.
#[derive(Debug, Default)]
pub struct PdfBookmarkEditor {
    base: FacadeBase,
}

impl PdfBookmarkEditor {
    /// Construct an unbound editor.
    pub fn new() -> Self {
        Self::default()
    }

    /// Construct bound to an in-memory document.
    pub fn with_document(document: crate::public::document::Document) -> Self {
        Self { base: FacadeBase { document: Some(document) } }
    }

    /// Add one bookmark per page, titled `Page1` … `PageN`, each to the
    /// top of its page — the canonical parameterless `CreateBookmarks`.
    ///
    /// It ADDS to the bound document's outline; it does not read it
    /// (that is [`extract_bookmarks`](Self::extract_bookmarks)). Each
    /// destination is `FitH` at the top edge of the page's crop box.
    /// Nothing happens when the editor is unbound.
    pub fn create_bookmarks(&mut self) {
        let Some(doc) = self.base.document.as_ref() else {
            return;
        };
        for page in 1..=doc.pages().count() as i32 {
            let item = OutlineItemCollection::new(doc.outlines());
            item.set_title(format!("Page{page}"));
            item.set_destination(Box::new(LoadedDestination(Self::fit_h(doc, page))));
            doc.outlines().add(&item);
        }
    }

    /// `FitH` at the top edge of `page`'s crop box.
    fn fit_h(doc: &Document, page: i32) -> String {
        let display = bookmark_edit::Display {
            kind: "FitH",
            left: 0,
            bottom: 0,
            right: 0,
            top: 0,
            zoom: 0,
        };
        bookmark_edit::destination(page, &display, Self::box_top(doc, page))
    }

    /// The upper y of `page`'s crop box.
    fn box_top(doc: &Document, page: i32) -> f64 {
        doc.pages().get(page as usize).map(|p| p.crop_box().ury()).unwrap_or(0.0)
    }

    /// Whether `page` is a page of `doc`.
    fn inside(doc: &Document, page: i32) -> bool {
        (1..=doc.pages().count() as i32).contains(&page)
    }

    /// Add a top-level bookmark to `page` (1-based) of the bound
    /// document, titled `title`, showing the page from its top edge
    /// (`FitH`).
    ///
    /// A page outside the document adds nothing. The canonical throws
    /// for page 0 and silently moves a page past the end to page 1; a
    /// bookmark to a page the caller did not name is not added here.
    pub fn create_bookmark_of_page(&mut self, title: impl Into<String>, page: i32) {
        let Some(doc) = self.base.document.as_ref() else {
            return;
        };
        if !Self::inside(doc, page) {
            return;
        }
        let item = OutlineItemCollection::new(doc.outlines());
        item.set_title(title.into());
        item.set_destination(Box::new(LoadedDestination(Self::fit_h(doc, page))));
        doc.outlines().add(&item);
    }

    /// Add a bookmark per `(title, page)` pair, as
    /// [`create_bookmark_of_page`](Self::create_bookmark_of_page) does.
    ///
    /// Adds nothing at all when the two slices differ in length, where
    /// the canonical throws, or when any page is outside the document.
    pub fn create_bookmark_of_pages(&mut self, titles: &[&str], pages: &[i32]) {
        let Some(doc) = self.base.document.as_ref() else {
            return;
        };
        if titles.len() != pages.len() || !pages.iter().all(|p| Self::inside(doc, *p)) {
            return;
        }
        for (t, p) in titles.iter().zip(pages.iter()) {
            self.create_bookmark_of_page(*t, *p);
        }
    }

    /// Add `bookmark`, with its child bookmarks below it, to the bound
    /// document's outline.
    ///
    /// The destination is on its page number, of the kind its page
    /// display names — `Fit`, `FitB`, `FitH`, `FitBH`, `FitV`, `FitBV`,
    /// `FitR` or `XYZ`, exactly; any other name is `FitH`. `FitH` and
    /// `FitBH` measure the top operand DOWN from the page's top edge;
    /// `XYZ` takes it as given — both as the canonical does. A page
    /// outside the document, 0 included (a new bookmark's default),
    /// gives a bookmark with a title and no destination. The bold and
    /// italic flags are written; the level and the open flag are not —
    /// the canonical ignores them too, and the nesting is the children.
    ///
    /// Two differences from the canonical: a `GoTo` action is written
    /// as the destination itself, which navigates the same, and a
    /// `GoToR` or `Launch` action gives a title-only bookmark, there
    /// being no remote or launch action to write it with.
    pub fn create_bookmarks_from(&mut self, bookmark: Bookmark) {
        let Some(doc) = self.base.document.as_ref() else {
            return;
        };
        doc.outlines().add(&Self::item_from(doc, &bookmark));
    }

    /// One descriptor as an outline item, its children below it.
    fn item_from(doc: &Document, bookmark: &Bookmark) -> OutlineItemCollection {
        let item = OutlineItemCollection::new(doc.outlines());
        item.set_title(bookmark.title().to_string());
        item.set_bold(bookmark.bold_flag());
        item.set_italic(bookmark.italic_flag());
        item.set_open(false);
        let page = bookmark.page_number();
        let elsewhere = matches!(bookmark.action(), "GoToR" | "Launch");
        if !elsewhere && Self::inside(doc, page) {
            let display = bookmark_edit::Display {
                kind: bookmark.page_display(),
                left: bookmark.page_display_left(),
                bottom: bookmark.page_display_bottom(),
                right: bookmark.page_display_right(),
                top: bookmark.page_display_top(),
                zoom: bookmark.page_display_zoom(),
            };
            let dest = bookmark_edit::destination(page, &display, Self::box_top(doc, page));
            item.set_destination(Box::new(LoadedDestination(dest)));
        }
        for child in bookmark.child_items().iter() {
            item.add(&Self::item_from(doc, child));
        }
        item
    }

    /// Remove every bookmark of the bound document.
    pub fn delete_bookmarks(&mut self) {
        if let Some(doc) = self.base.document.as_ref() {
            doc.outlines().delete();
        }
    }

    /// Remove every bookmark titled `title`, at any depth, with the
    /// bookmarks below it. The title is compared exactly.
    pub fn delete_bookmarks_named(&mut self, title: &str) {
        let Some(doc) = self.base.document.as_ref() else {
            return;
        };
        let root = doc.outlines();
        for item in (1..=root.count() as i32).map(|i| root.get(i)).collect::<Vec<_>>() {
            if item.title() == title {
                root.remove(&item);
            } else {
                Self::delete_below(&item, title);
            }
        }
    }

    fn delete_below(parent: &OutlineItemCollection, title: &str) {
        for item in (1..=parent.count() as i32).map(|i| parent.get(i)).collect::<Vec<_>>() {
            if item.title() == title {
                parent.remove(&item);
            } else {
                Self::delete_below(&item, title);
            }
        }
    }

    /// Rename every bookmark titled `old_title`, at any depth, to
    /// `new_title`. The title is compared exactly.
    pub fn modify_bookmarks(&mut self, old_title: &str, new_title: &str) {
        let Some(doc) = self.base.document.as_ref() else {
            return;
        };
        for item in Self::items(doc) {
            if item.title() == old_title {
                item.set_title(new_title.to_string());
            }
        }
    }

    /// Every outline item of `doc`, depth first, with its level.
    fn items_with_levels(doc: &Document) -> Vec<(OutlineItemCollection, i32)> {
        fn walk(item: OutlineItemCollection, level: i32, out: &mut Vec<(OutlineItemCollection, i32)>) {
            let children: Vec<_> = (1..=item.count() as i32).map(|i| item.get(i)).collect();
            out.push((item, level));
            for child in children {
                walk(child, level + 1, out);
            }
        }
        let root = doc.outlines();
        let mut out = Vec::new();
        for i in 1..=root.count() as i32 {
            walk(root.get(i), 1, &mut out);
        }
        out
    }

    fn items(doc: &Document) -> Vec<OutlineItemCollection> {
        Self::items_with_levels(doc).into_iter().map(|(item, _)| item).collect()
    }

    /// One outline item as a [`Bookmark`], its children included.
    ///
    /// The page, the display kind and its operands come from the
    /// destination, as written: a `FitH 300` reports a top of 300. An
    /// item with no destination reports page 0. The action is `GoTo`
    /// for every item, as the canonical reports it.
    fn bookmark_of(item: &OutlineItemCollection, level: i32) -> Bookmark {
        let mut bm = Bookmark::new();
        bm.set_title(item.title());
        bm.set_bold_flag(item.bold());
        bm.set_italic_flag(item.italic());
        bm.set_open(item.open());
        bm.set_level(level);
        bm.set_action("GoTo");
        if let Some(t) = item.destination().and_then(|d| bookmark_edit::target(&d.to_string())) {
            bm.set_page_number(t.page);
            bm.set_destination(t.page.to_string());
            bm.set_page_display(t.kind);
            bm.set_page_display_left(t.left);
            bm.set_page_display_bottom(t.bottom);
            bm.set_page_display_right(t.right);
            bm.set_page_display_top(t.top);
            bm.set_page_display_zoom(t.zoom);
        }
        let mut children = Bookmarks::new();
        for index in 1..=item.count() as i32 {
            children.add(Self::bookmark_of(&item.get(index), level + 1));
        }
        bm.set_child_items(children);
        bm
    }

    /// Every bookmark of the bound document, depth first, each with
    /// its level (1-based) and its children. Empty when unbound.
    pub fn extract_bookmarks(&self) -> Bookmarks {
        self.extract_where(|_, _| true)
    }

    /// With `upper_level` true, the top-level bookmarks only, each
    /// still carrying its children; with it false, every bookmark, as
    /// [`extract_bookmarks`](Self::extract_bookmarks) lists them.
    pub fn extract_bookmarks_with_children(&self, upper_level: bool) -> Bookmarks {
        self.extract_where(|_, level| !upper_level || level == 1)
    }

    /// Every bookmark titled `title`, at any depth. The title is
    /// compared exactly.
    pub fn extract_bookmarks_named(&self, title: &str) -> Bookmarks {
        self.extract_where(|item, _| item.title() == title)
    }

    /// The child bookmarks of `parent`, as an extract reported them.
    pub fn extract_bookmarks_under(&self, parent: &Bookmark) -> Bookmarks {
        parent.child_items().clone()
    }

    fn extract_where(&self, keep: impl Fn(&OutlineItemCollection, i32) -> bool) -> Bookmarks {
        let mut out = Bookmarks::new();
        if let Some(doc) = self.base.document.as_ref() {
            for (item, level) in Self::items_with_levels(doc) {
                if keep(&item, level) {
                    out.add(Self::bookmark_of(&item, level));
                }
            }
        }
        out
    }

    // -- XML / HTML export ------------------------------------------

    /// Export the bound document's bookmarks to an XML file.
    ///
    /// The document's own `/Outlines` are read, not the editor's
    /// in-memory list: the canonical exports a bound document without
    /// `CreateBookmarks` having been called, which is what this
    /// mirrors.
    ///
    /// Errors when no document is bound or when the file cannot be
    /// written.
    pub fn export_bookmarks_to_xml(&self, xml_file: impl AsRef<Path>) -> Result<(), Error> {
        let Some(doc) = self.base.document.as_ref() else {
            return Err(Error::InvalidPdf("facade has no bound document".into()));
        };
        let nodes = Self::export_tree(doc.internal_bytes());
        std::fs::write(xml_file, crate::internal::bookmark_export::to_xml(&nodes))?;
        Ok(())
    }

    /// Import bookmarks from an XML file, ADDING them to the
    /// document's own outline.
    ///
    /// The format is the one [`export_bookmarks_to_xml`][Self::export_bookmarks_to_xml]
    /// writes, read per `bookmark_import`. Importing APPENDS: a
    /// document that already has bookmarks keeps them, which is what
    /// the canonical does — the name says "import", not "set".
    ///
    /// # Refusals
    ///
    /// * Bytes that are not well-formed XML, matching the canonical,
    ///   which raises an XML exception rather than recovering.
    /// * A `Color` component outside 0..=1.
    /// * A `Page` past the end of the bound document. This check lives
    ///   here rather than in the primitive, which parses bytes and has
    ///   no document to measure against.
    ///
    /// # Three declared divergences
    ///
    /// Each is argued in the primitive's overlay and pinned by a
    /// fixture holding both outcomes:
    ///
    /// 1. **Character references always decode.** The canonical
    ///    corrupts them when a title holds exactly one DISTINCT
    ///    reference value — a character above U+007F vanishes, `&#39;`
    ///    comes back as U+00A9 — so a bookmark titled `Résumé`, which
    ///    this crate's own writer emits as `R&#233;sum&#233;`, reads
    ///    back from the canonical as `Rsum`. This reads it whole.
    /// 2. **`Action="URI"` is read.** The canonical raises
    ///    `NotImplementedException`, while its writer emits URI
    ///    destinations happily. The primitive parses the URI; see the
    ///    note below for what this facade can do with it.
    /// 3. **The empty-document placeholder yields nothing.** A bare
    ///    `<Title />` is what the writer emits for a document with no
    ///    bookmarks, and the canonical imports it as one nameless
    ///    entry. This recognises it and imports nothing, closing the
    ///    round trip on the empty case.
    ///
    /// # What is carried but not surfaced
    ///
    /// A bookmark's COLOUR is written to the outline item's `/C`, so it
    /// reaches the PDF and a later export, but no member of this
    /// track's [`Bookmark`] model reads it: `Bookmark.TitleColor` is not
    /// part of this track.
    ///
    /// A URI address imports whole: the item gets a
    /// [`GoToURIAction`] as its `/A`, which the export reads back.
    ///
    /// [`GoToURIAction`]: crate::GoToURIAction
    pub fn import_bookmarks_with_xml(&mut self, path: impl AsRef<Path>) -> Result<(), Error> {
        let bytes = std::fs::read(path)?;
        let nodes = crate::internal::bookmark_import::parse(&bytes)
            .map_err(|e| Error::InvalidPdf(e.to_string()))?;

        let Some(doc) = self.base.document.as_mut() else {
            return Err(Error::InvalidPdf("facade has no bound document".into()));
        };

        // Trap 3: a page past the end of the document is a refusal,
        // and it is checked BEFORE anything is added, so a rejected
        // import leaves the outline untouched rather than half done.
        let page_count = doc.pages().count() as i32;
        if let Some(bad) = first_page_past_end(&nodes, page_count) {
            return Err(Error::InvalidPdf(format!(
                "bookmark_import: page {bad} is past the end of a {page_count}-page document"
            )));
        }

        let root = doc.outlines();
        for node in &nodes {
            root.add(&Self::item_of(root, node));
        }
        Ok(())
    }

    /// One parsed node as an outline item — the inverse of
    /// [`node_of`][Self::node_of], and deliberately shaped like it so
    /// that the two can be read side by side.
    fn item_of(
        root: &crate::public::outline_collection::OutlineCollection,
        node: &crate::internal::bookmark_export::Node,
    ) -> crate::public::outline_item_collection::OutlineItemCollection {
        let item = crate::public::outline_item_collection::OutlineItemCollection::new(root);
        item.set_title(node.title.clone());
        item.set_bold(node.bold);
        item.set_italic(node.italic);
        item.set_open(node.open);
        if let Some(colour) = node.colour {
            item.set_carried_colour(colour.map(f64::from));
        }
        // A URI destination becomes an ACTION, which is how the
        // outline writer carries one; `node_of` reads it back out of
        // `/A` the same way. The canonical refuses this input
        // entirely — see the member's rustdoc.
        if let Some(uri) = node.uri.as_deref() {
            item.set_action(Box::new(crate::public::go_to_uri_action::GoToURIAction::new(
                uri.to_string(),
            )));
        }
        // Otherwise a destination, rendered as "<page> <fit>" plus the
        // fit's operands — the same spelling `node_of` reads. Page 0 means the format
        // carried NO destination, so none is set: a bookmark without
        // one is a legitimate heading and inventing one would be
        // wrong.
        else if let (Some(page), Some(fit)) = (node.page_number, node.page_display.as_deref()) {
            if page >= 1 {
                item.set_destination(Box::new(crate::public::document::LoadedDestination(
                    format!("{page} {fit}"),
                )));
            }
        }
        for child in &node.children {
            item.add(&Self::item_of(root, child));
        }
        item
    }

    /// Export `in_pdf_file`'s bookmarks to `out_html_file` as a
    /// standalone HTML page.
    ///
    /// Reads the PDF named in the first argument rather than the bound
    /// document — the canonical member is static and takes the path,
    /// so a bound document plays no part.
    ///
    /// Two things follow the canonical rather than being helpful. The
    /// page's `<title>` is the stem of `out_html_file`, so exporting
    /// one document to two names gives two different titles. And every
    /// link is `<in_pdf_file's base name>#page=N`, never a path
    /// relative to where the HTML lands — an HTML written into another
    /// directory therefore links to a file that is not there.
    ///
    /// Errors when either file cannot be read or written.
    pub fn export_bookmarks_to_html(
        &self,
        in_pdf_file: impl AsRef<Path>,
        out_html_file: impl AsRef<Path>,
    ) -> Result<(), Error> {
        Self::write_html(in_pdf_file.as_ref(), out_html_file.as_ref())
    }

    /// Extract `pdf_file`'s bookmarks to HTML — the deprecated
    /// predecessor of
    /// [`export_bookmarks_to_html`](Self::export_bookmarks_to_html),
    /// which carries the canonical's own obsolescence notice.
    ///
    /// **`css_file` does nothing.** No stylesheet is produced and the
    /// argument does not steer the output, which is written beside the
    /// PDF as `<pdf stem>-index.html`. That is the canonical's
    /// measured behaviour, parameter name notwithstanding; the
    /// argument is kept only because the canonical signature has it.
    ///
    /// Errors when the PDF cannot be read or the HTML cannot be
    /// written.
    #[deprecated(
        since = "1.26.12",
        note = "use export_bookmarks_to_html — this writes <pdf stem>-index.html and ignores css_file"
    )]
    pub fn extract_bookmarks_to_html(
        &self,
        pdf_file: impl AsRef<Path>,
        _css_file: impl AsRef<Path>,
    ) -> Result<(), Error> {
        let pdf = pdf_file.as_ref();
        let stem = pdf.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let out = pdf.with_file_name(format!("{stem}-index.html"));
        Self::write_html(pdf, &out)
    }

    /// The shared body of both HTML exports.
    fn write_html(pdf: &Path, out: &Path) -> Result<(), Error> {
        let bytes = std::fs::read(pdf)?;
        let nodes = Self::export_tree(&bytes);
        let pdf_name =
            pdf.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let page_title =
            out.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let html = crate::internal::bookmark_export::to_html(&nodes, &pdf_name, &page_title);
        std::fs::write(out, html)?;
        Ok(())
    }

    /// A PDF's outline tree, in the shape the serialiser takes.
    ///
    /// Read through `outline_io` rather than the public
    /// [`Bookmark`] model, which cannot carry all of it: a non-`GoTo`
    /// action survives the parse only as `OutlineData::carried_action`,
    /// so a URI bookmark's `Action` and `URI` are reachable here and
    /// nowhere else.
    fn export_tree(bytes: &[u8]) -> Vec<crate::internal::bookmark_export::Node> {
        crate::internal::outline_io::parse(bytes).iter().map(Self::node_of).collect()
    }

    /// One parsed outline item as an export node.
    ///
    /// The colour is the item's `/C`, read here even though
    /// `Bookmark.TitleColor` is not part of this track's model: an item
    /// without `/C` exports with no `Color` at all, as the canonical's
    /// does (`bookmark_export` trap 9).
    fn node_of(
        data: &crate::internal::outline_io::OutlineData,
    ) -> crate::internal::bookmark_export::Node {
        use crate::internal::objects::Value;
        let mut node = crate::internal::bookmark_export::Node {
            title: data.title.clone(),
            bold: data.bold,
            italic: data.italic,
            open: data.open,
            colour: data.colour.map(|c| c.map(|v| v as f32)),
            children: data.children.iter().map(Self::node_of).collect(),
            ..Default::default()
        };
        // A destination renders as "<page> <fit> <operands>", e.g.
        // "1 FitH 792" or "6 XYZ 72 420 0" (`bookmark_export` trap 9):
        // the fit name and its operands are taken as written, so a
        // destination kind beyond page-plus-fit travels through rather
        // than being normalised.
        if let Some(dest) = data.dest.as_deref() {
            let mut tokens = dest.split_whitespace();
            if let Some(page) = tokens.next().and_then(|t| t.parse::<i32>().ok()) {
                let rest: Vec<&str> = tokens.collect();
                node.page_number = Some(page);
                node.page_display = Some(if rest.is_empty() { "Fit".to_string() } else { rest.join(" ") });
                node.action = Some("GoTo".to_string());
            }
        }
        // Anything that is not a GoTo survived the parse verbatim; a
        // URI action is the one kind this format names.
        if let Some(Value::Dict(entries)) = data.carried_action.as_ref() {
            let get = |key: &[u8]| entries.iter().find(|(k, _)| k.as_slice() == key).map(|(_, v)| v);
            if let Some(Value::Name(subtype)) = get(b"S") {
                if subtype.as_slice() == b"URI" {
                    node.action = Some("URI".to_string());
                    node.page_number = None;
                    node.page_display = None;
                    if let Some(Value::String(uri)) = get(b"URI") {
                        node.uri = Some(crate::internal::xfdf::decode_text_string(uri));
                    }
                }
            }
        }
        node
    }
}

impl_facade!(PdfBookmarkEditor);
impl_saveable_facade!(PdfBookmarkEditor);

/// The first page number in `nodes` that the document does not have,
/// searching children too.
///
/// Returns `None` when every destination fits. A node with page 0
/// carries no destination and is never past the end.
fn first_page_past_end(
    nodes: &[crate::internal::bookmark_export::Node],
    page_count: i32,
) -> Option<i32> {
    for node in nodes {
        if let (Some(page), Some(_)) = (node.page_number, node.page_display.as_deref()) {
            if page > page_count {
                return Some(page);
            }
        }
        if let Some(bad) = first_page_past_end(&node.children, page_count) {
            return Some(bad);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_extract_delete_modify() {
        let doc = Document::new();
        doc.pages().add();
        doc.pages().add();
        let mut ed = PdfBookmarkEditor::with_document(doc);
        assert!(ed.extract_bookmarks().is_empty());

        ed.create_bookmark_of_page("Chapter 1", 1);
        ed.create_bookmark_of_page("Chapter 2", 2);
        assert_eq!(ed.extract_bookmarks().count(), 2);
        assert_eq!(ed.extract_bookmarks().get(0).unwrap().title(), "Chapter 1");

        ed.modify_bookmarks("Chapter 1", "Intro");
        assert_eq!(ed.extract_bookmarks_named("Intro").count(), 1);

        ed.delete_bookmarks_named("Chapter 2");
        assert_eq!(ed.extract_bookmarks().count(), 1);

        ed.delete_bookmarks();
        assert!(ed.extract_bookmarks().is_empty());
    }
}
