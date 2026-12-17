//! `Aspose.Pdf.Facades.PdfAnnotationEditor` — a facade for importing
//! / exporting / modifying / extracting annotations, per
//! `capabilities/pdf_annotation_editor.yaml`.
//!
//! Extends [`SaveableFacade`](crate::SaveableFacade).
//!
//! The three XFDF **exports** are implemented, against the `xfdf`
//! foundation primitive, and so are the four `ImportAnnotations`
//! members — which despite their name take **PDF files**, not XFDF,
//! and copy annotations from one document into another page by page.
//!
//! **FDF import** is implemented too, against the `fdf_io` helper —
//! FDF is PDF object syntax, so it reuses the frozen object parser
//! rather than needing anything new.
//!
//! What is still pending is **XFDF import**, which needs an XML reader
//! this crate does not have yet and waits on its own anchor. The
//! `ModifyAnnotations` overload taking a bare `System.Enum` is
//! dropped.

use crate::public::annotation::Annotation;
use crate::public::annotation_type::AnnotationType;
use crate::public::flatten_settings::FlattenSettings;
use crate::public::i_facade::{impl_facade, FacadeBase};
use crate::public::i_saveable_facade::impl_saveable_facade;
use std::io::Write;
use crate::internal::pending::PENDING;

/// An annotation import / export / edit facade.
#[derive(Debug, Default)]
pub struct PdfAnnotationEditor {
    base: FacadeBase,
}

impl PdfAnnotationEditor {
    /// Construct an unbound editor.
    pub fn new() -> Self {
        Self::default()
    }

    /// Construct bound to an in-memory document.
    pub fn with_document(document: crate::public::document::Document) -> Self {
        Self { base: FacadeBase { document: Some(document) } }
    }

    /// Import annotations from an XFDF file (ISO 19444-1) into the
    /// bound document.
    ///
    /// Each element names its own page with a ZERO-BASED `page`, so
    /// `page="0"` reaches page 1 and an element with no `page` does
    /// too. The annotations are APPENDED, so the bound document's own
    /// survive. An `<f>` or `<ids>` block is ignored, and so is an
    /// element the format does not define.
    ///
    /// A PAGE BEYOND THE DOCUMENT REFUSES THE WHOLE CALL and imports
    /// nothing. The canonical throws an index error here; this returns
    /// `()`, so refusing is the nearest honest equivalent to an
    /// exception aborting the operation. The three import paths
    /// deliberately differ on this —
    /// [`import_annotations_from_fdf`](Self::import_annotations_from_fdf)
    /// skips the one annotation and keeps the rest, and
    /// [`import_annotations`](Self::import_annotations) refuses the
    /// whole call as this does.
    ///
    /// **Two things the format carries are read and dropped.** An
    /// element's `inreplyto` names its parent annotation, and `/IRT`
    /// needs a reference to that parent's object, which does not exist
    /// until the page is written; a nested `<popup>` is the same
    /// problem seen from the other side, so it is not materialised as
    /// its own annotation the way the canonical's importer does — an
    /// unlinked popup is worse than none. A `fileattachment`'s file
    /// metadata describes an embedded stream this does not build.
    pub fn import_annotations_from_xfdf(&mut self, path: &str) {
        let Ok(bytes) = std::fs::read(path) else {
            return;
        };
        self.import_xfdf(&bytes, None);
    }
    /// Import annotations from an FDF file (§12.7.7) into the bound
    /// document.
    ///
    /// FDF is PDF object syntax rather than XML, and each annotation
    /// names its own page with a ZERO-BASED `/Page` — so `/Page 0`
    /// reaches page 1 and an annotation with no `/Page` at all does
    /// too. The annotations are APPENDED, so the bound document's own
    /// survive. An FDF's `/Fields` are form data and are ignored here.
    ///
    /// AN ANNOTATION NAMING A PAGE THE DOCUMENT DOES NOT HAVE IS
    /// SKIPPED, and the rest still import. That is the canonical's
    /// behaviour and it differs from the two neighbouring imports on
    /// purpose: `import_annotations` refuses the whole call when a
    /// source does not fit, because there the mismatch is about whole
    /// documents, while here each annotation carries its own page
    /// number and one bad number says nothing about the others.
    ///
    /// Nothing is imported when no document is bound, when the file
    /// cannot be read, or when it is not a readable FDF.
    pub fn import_annotations_from_fdf(&mut self, path: &str) {
        let Ok(bytes) = std::fs::read(path) else {
            return;
        };
        let Some(doc) = self.base.document.as_ref() else {
            return;
        };
        let Some(annotations) = crate::internal::fdf_io::parse(&bytes) else {
            return;
        };
        let page_count = doc.pages().count();
        for annotation in annotations {
            if annotation.page_index < 0 {
                continue;
            }
            let number = annotation.page_index as usize + 1;
            if number > page_count {
                continue;
            }
            let Ok(page) = doc.pages().get(number) else {
                continue;
            };
            page.annotations().add(annotation_from_parsed(annotation.data, number as i32));
        }
    }
    /// Import annotations from an XFDF file — the deprecated
    /// predecessor of
    /// [`import_annotations_from_xfdf`](Self::import_annotations_from_xfdf),
    /// which carries the canonical's own obsolescence notice and the
    /// behaviour both share.
    #[deprecated(since = "1.26.12", note = "use import_annotations_from_xfdf")]
    pub fn import_annotation_from_xfdf(&mut self, path: &str) {
        let Ok(bytes) = std::fs::read(path) else {
            return;
        };
        self.import_xfdf(&bytes, None);
    }
    /// Import only the given annotation types from an XFDF file.
    ///
    /// An EMPTY `types` imports nothing — the canonical treats the
    /// empty filter as "none of them" and not as "no filter", which
    /// was measured rather than assumed.
    ///
    /// Deprecated alongside
    /// [`import_annotation_from_xfdf`](Self::import_annotation_from_xfdf);
    /// the canonical offers no current member that takes a type
    /// filter, so this is the only way to get one.
    #[deprecated(since = "1.26.12", note = "use import_annotations_from_xfdf")]
    pub fn import_annotation_from_xfdf_with_types(
        &mut self,
        path: &str,
        types: &[AnnotationType],
    ) {
        let Ok(bytes) = std::fs::read(path) else {
            return;
        };
        self.import_xfdf(&bytes, Some(types));
    }
    /// Import annotations from XFDF bytes — the deprecated
    /// predecessor of
    /// [`import_annotations_from_xfdf_bytes`](Self::import_annotations_from_xfdf_bytes).
    #[deprecated(since = "1.26.12", note = "use import_annotations_from_xfdf_bytes")]
    pub fn import_annotation_from_xfdf_bytes(&mut self, bytes: &[u8]) {
        self.import_xfdf(bytes, None);
    }
    /// Import only the given annotation types from XFDF bytes, as
    /// [`import_annotation_from_xfdf_with_types`](Self::import_annotation_from_xfdf_with_types)
    /// does from a file — an empty `types` included.
    #[deprecated(since = "1.26.12", note = "use import_annotations_from_xfdf_bytes")]
    pub fn import_annotation_from_xfdf_bytes_with_types(
        &mut self,
        bytes: &[u8],
        types: &[AnnotationType],
    ) {
        self.import_xfdf(bytes, Some(types));
    }
    /// Import annotations from XFDF bytes, as
    /// [`import_annotations_from_xfdf`](Self::import_annotations_from_xfdf)
    /// does from a file.
    pub fn import_annotations_from_xfdf_bytes(&mut self, bytes: &[u8]) {
        self.import_xfdf(bytes, None);
    }

    /// Every import above and below funnels through here.
    ///
    /// `types` filters by annotation type when present; an EMPTY slice
    /// imports nothing, which is what the canonical does rather than
    /// treating empty as "no filter".
    ///
    /// Everything is mapped and checked BEFORE anything is added, so a
    /// refusal leaves the document untouched instead of half-imported.
    fn import_xfdf(&mut self, bytes: &[u8], types: Option<&[AnnotationType]>) {
        let Some(document) = self.base.document.as_ref() else {
            return;
        };
        let Ok(records) = crate::internal::xfdf_import::parse(bytes) else {
            return;
        };
        let page_count = document.pages().count();

        let mut planned = Vec::new();
        for record in &records {
            let Some(data) = annot_data_from_record(record) else {
                continue;
            };
            if let Some(wanted) = types {
                if !wanted.contains(&AnnotationType::from_pdf_subtype(&data.subtype)) {
                    continue;
                }
            }
            if record.page_index < 0 {
                return;
            }
            let number = record.page_index as usize + 1;
            if number > page_count {
                return;
            }
            planned.push((number, data));
        }

        for (number, data) in planned {
            let Ok(page) = document.pages().get(number) else {
                continue;
            };
            page.annotations().add(annotation_from_parsed(data, number as i32));
        }
    }

    /// Copy annotations into the bound document from other PDF
    /// documents, named by path.
    ///
    /// Despite sitting beside the XFDF members, this one takes **PDF
    /// files**, not XFDF: the canonical rejects an XFDF here with an
    /// incorrect-file-header error. It is a document-to-document copy.
    ///
    /// Annotations travel PAGE BY PAGE — a source's page 1 reaches the
    /// bound document's page 1, and so on — and are APPENDED, so
    /// annotations the bound document already carries survive. Several
    /// sources merge in the order given. A source with fewer pages than
    /// the bound document leaves the remaining pages untouched.
    ///
    /// Nothing is imported at all when no document is bound, when a
    /// source cannot be read or parsed, or when any source has MORE
    /// pages than the bound document — the canonical raises an
    /// index error there, and since this member returns nothing the
    /// refusal is all that can be conveyed. The check runs over every
    /// source before anything is added, so a refusal never leaves a
    /// half-finished import.
    pub fn import_annotations(&mut self, files: &[&str]) {
        self.import_annotation_sources(&read_all(files), None);
    }

    /// Copy annotations of the given types from other PDF documents.
    ///
    /// As [`import_annotations`](Self::import_annotations), but only
    /// annotations whose type is listed travel. An EMPTY list imports
    /// nothing — it is not a shorthand for every type, which matches
    /// the export side and the canonical.
    pub fn import_annotations_with_types(&mut self, files: &[&str], types: &[AnnotationType]) {
        self.import_annotation_sources(&read_all(files), Some(types));
    }

    /// Copy annotations into the bound document from other PDF
    /// documents held in memory.
    ///
    /// The byte-buffer counterpart of
    /// [`import_annotations`](Self::import_annotations), identical in
    /// every other respect.
    pub fn import_annotations_bytes(&mut self, buffers: &[&[u8]]) {
        let owned: Vec<Vec<u8>> = buffers.iter().map(|b| b.to_vec()).collect();
        self.import_annotation_sources(&owned, None);
    }

    /// Copy annotations of the given types from in-memory PDF
    /// documents. An empty type list imports nothing.
    pub fn import_annotations_bytes_with_types(
        &mut self,
        buffers: &[&[u8]],
        types: &[AnnotationType],
    ) {
        let owned: Vec<Vec<u8>> = buffers.iter().map(|b| b.to_vec()).collect();
        self.import_annotation_sources(&owned, Some(types));
    }

    /// The shared body of the four document-to-document imports.
    ///
    /// Every source is parsed and checked BEFORE anything is added, so
    /// a source that does not fit refuses the whole operation rather
    /// than importing part of it.
    fn import_annotation_sources(
        &mut self,
        sources: &[Vec<u8>],
        types: Option<&[AnnotationType]>,
    ) {
        let Some(doc) = self.base.document.as_ref() else {
            return;
        };
        let target_pages = doc.pages().count();

        let mut parsed: Vec<Vec<Vec<Box<dyn Annotation>>>> = Vec::with_capacity(sources.len());
        for bytes in sources {
            let by_page = annotations_by_page(bytes);
            if by_page.is_empty() || by_page.len() > target_pages {
                // Unreadable, or more pages than there is room for.
                return;
            }
            parsed.push(by_page);
        }

        for source in parsed {
            for (index, annotations) in source.into_iter().enumerate() {
                let Ok(page) = doc.pages().get(index + 1) else {
                    continue;
                };
                for annotation in annotations {
                    if let Some(wanted) = types {
                        if !wanted.contains(&annotation.annotation_type()) {
                            continue;
                        }
                    }
                    // `add` rather than `add_loaded`: these are new to
                    // the bound document and have to be written out.
                    page.annotations().add(annotation);
                }
            }
        }
    }

    /// Replace the annotation across a page range.
    ///
    /// Not implemented — pending `annotation_parse_back`. Calling this
    /// panics.
    ///
    /// What it waits on, precisely: the canonical call takes one
    /// annotation and applies it to the matching ones across the range,
    /// and what "matching" means — same name, same subtype, same
    /// rectangle — is not something this crate can read off the
    /// signature. Guessing it would silently rewrite the wrong
    /// annotations, which is worse than refusing.
    pub fn modify_annotations(
        &mut self,
        _page_from: i32,
        _page_to: i32,
        _annotation: Box<dyn Annotation>,
    ) {
        PENDING("annotation_parse_back")
    }
    /// Rename the author `old_author` to `new_author` on the markup
    /// annotations of pages `page_from` to `page_to`, inclusive and
    /// 1-based.
    ///
    /// The author is a markup annotation's `/T` (§12.5.6.2); a widget's
    /// `/T` is its field's name and a popup's is not an author, so
    /// neither is touched. The comparison is exact — case and spaces
    /// count — on the decoded text, so an author written in UTF-16 is
    /// found like one written in PDFDocEncoding. An empty `old_author`
    /// renames nothing, as on the reference implementation; an empty
    /// `new_author` leaves an empty `/T`. A range running backwards
    /// renames nothing, and a page outside the document refuses the
    /// whole call — the reference implementation throws an index error
    /// there, and this returns `()`.
    pub fn modify_annotations_author(&mut self, page_from: i32, page_to: i32, old_author: &str, new_author: &str) {
        let Some(doc) = self.base.document.as_ref() else {
            return;
        };
        let count = doc.pages().count() as i32;
        let inside = |p: i32| (1..=count).contains(&p);
        if !inside(page_from) || !inside(page_to) {
            return;
        }
        for number in page_from..=page_to {
            if let Ok(page) = doc.pages().get(number as usize) {
                crate::public::annotation_collection::rename_author(page.annotations(), old_author, new_author);
            }
        }
    }

    /// Flatten every annotation on the bound document: each stops
    /// being an interactive object.
    ///
    /// This is a **structural** flatten, the same shape as
    /// [`Form::flatten`](crate::Form::flatten). The annotations are
    /// removed and the save writes the pages' `/Annots` without them.
    /// What it does NOT do is draw each annotation's appearance into
    /// the page content first, because that means generating an
    /// appearance and this crate generates none — so a flattened
    /// annotation leaves no marks behind.
    pub fn flattening_annotations(&mut self) {
        self.flatten_where(1, i32::MAX, |_| true);
    }

    /// The same, with settings.
    ///
    /// [`FlattenSettings`] steers exactly the part a structural flatten
    /// does not do — regenerating appearances, firing field events — so
    /// the settings are accepted and change nothing. Their own note
    /// says so.
    pub fn flattening_annotations_with_settings(&mut self, _settings: FlattenSettings) {
        self.flattening_annotations();
    }

    /// Flatten only the given annotation types, and only on pages
    /// `page_from` to `page_to` inclusive (1-based). An empty type list
    /// flattens nothing.
    pub fn flattening_annotations_range(
        &mut self,
        page_from: i32,
        page_to: i32,
        types: &[AnnotationType],
    ) {
        self.flatten_where(page_from, page_to, |t| types.contains(&t));
    }

    /// Remove every annotation the predicate accepts, on the pages in
    /// `[page_from, page_to]`.
    fn flatten_where(
        &mut self,
        page_from: i32,
        page_to: i32,
        flatten: impl Fn(AnnotationType) -> bool,
    ) {
        let Some(doc) = self.base.document.as_ref() else {
            return;
        };
        let count = doc.pages().count() as i32;
        let first = page_from.max(1);
        let last = page_to.min(count);
        for number in first..=last {
            if let Ok(page) = doc.pages().get(number as usize) {
                page.annotations().retain_types(|t| !flatten(t));
            }
        }
    }

    /// Delete every annotation on every page of the bound document.
    pub fn delete_annotations(&mut self) {
        self.for_each_page(|page| page.annotations().delete_all());
    }
    /// Delete every annotation whose `/NM` name is `name`.
    pub fn delete_annotations_named(&mut self, name: &str) {
        self.for_each_page(|page| {
            crate::public::annotation_collection::retain_other_names(page.annotations(), name)
        });
    }

    /// Delete the annotation called `name`. An annotation name is meant
    /// to be unique (§12.5.2 `/NM`), so this is the singular spelling
    /// of [`delete_annotations_named`](Self::delete_annotations_named)
    /// and does the same thing.
    pub fn delete_annotation(&mut self, name: &str) {
        self.delete_annotations_named(name);
    }

    /// Export annotations of the named types, on pages `page_from` to
    /// `page_to` inclusive (1-based), as XFDF.
    ///
    /// `annot_types` holds annotation TYPE names — `"Square"`,
    /// `"Highlight"` — not annotation `/NM` names. The canonical
    /// overload taking strings parses them as the annotation-type
    /// enumeration and rejects anything else, which is why passing an
    /// existing annotation's name exports nothing rather than that
    /// annotation. An empty list exports nothing at all; it is not a
    /// shorthand for "every type".
    ///
    /// Nothing is written when no document is bound, when a name in
    /// `annot_types` is not an annotation type, or when the write
    /// fails — a half-written XFDF file would be worse than none.
    pub fn export_annotations_xfdf(
        &self,
        writer: impl Write,
        page_from: i32,
        page_to: i32,
        annot_types: &[&str],
    ) {
        self.write_xfdf(writer, Some((page_from, page_to)), Some(annot_types));
    }

    /// Export annotations of the given types, on pages `page_from` to
    /// `page_to` inclusive (1-based), as XFDF.
    ///
    /// The typed counterpart of
    /// [`export_annotations_xfdf`](Self::export_annotations_xfdf) and
    /// identical in output; an empty list exports nothing here too.
    pub fn export_annotations_xfdf_with_types(
        &self,
        writer: impl Write,
        page_from: i32,
        page_to: i32,
        types: &[AnnotationType],
    ) {
        let names: Vec<&str> = types.iter().map(|t| t.pdf_subtype()).collect();
        self.write_xfdf(writer, Some((page_from, page_to)), Some(&names));
    }

    /// Export every annotation in the document as XFDF.
    ///
    /// Nothing is written when no document is bound or when the write
    /// fails.
    pub fn export_annotations_to_xfdf(&self, writer: impl Write) {
        self.write_xfdf(writer, None, None);
    }

    /// The shared body of the three XFDF exports.
    ///
    /// The annotations are collected whole before anything is
    /// serialised: the collection hands out `Ref` guards over a
    /// `RefCell`, so what the serialiser needs has to be owned first.
    /// Each record carries
    /// [`snapshot_entries`](crate::public::annotation_collection::snapshot_entries),
    /// the crate's only merged view of an annotation's dictionary —
    /// the model's named entries for an annotation built here, plus
    /// whatever a loaded one carried and could not name.
    ///
    /// The page index comes from the traversal, not from
    /// [`Annotation::page_index`], which a loaded annotation does not
    /// necessarily know.
    fn write_xfdf(
        &self,
        mut writer: impl Write,
        page_range: Option<(i32, i32)>,
        annot_types: Option<&[&str]>,
    ) {
        let Some(doc) = self.base.document.as_ref() else {
            return;
        };
        struct Collected {
            page_index: i32,
            subtype: &'static str,
            rect: [f64; 4],
            contents: String,
            name: String,
            entries: Vec<(Vec<u8>, crate::internal::objects::Value)>,
        }
        let page_count = doc.pages().count();
        let mut collected: Vec<Collected> = Vec::new();
        for number in 1..=page_count {
            let Ok(page) = doc.pages().get(number) else {
                continue;
            };
            let annots = page.annotations();
            for index in 0..annots.count() {
                let Ok(a) = annots.get(index) else {
                    continue;
                };
                let rect = a.rect();
                collected.push(Collected {
                    page_index: number as i32 - 1,
                    subtype: a.annotation_type().pdf_subtype(),
                    rect: [rect.llx(), rect.lly(), rect.urx(), rect.ury()],
                    contents: a.contents().to_string(),
                    name: a.name().to_string(),
                    entries: crate::public::annotation_collection::snapshot_entries(&*a),
                });
            }
        }

        let records: Vec<crate::internal::xfdf::AnnotRecord<'_>> = collected
            .iter()
            .map(|c| crate::internal::xfdf::AnnotRecord {
                page_index: c.page_index,
                subtype: c.subtype,
                rect: c.rect,
                contents: &c.contents,
                name: &c.name,
                entries: &c.entries,
            })
            .collect();

        let href = doc
            .source_path()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let id = doc.id();
        let params = crate::internal::xfdf::Params {
            source_href: &href,
            id_original: id.original(),
            id_modified: id.modified(),
            page_range,
            page_count: page_count as i32,
            type_filter: annot_types,
            document_bytes: doc.internal_bytes(),
        };
        if let Ok(bytes) = crate::internal::xfdf::serialize(&records, &params) {
            let _ = writer.write_all(&bytes);
        }
    }

    /// The annotations named in `names`, on pages `page_from` to
    /// `page_to` inclusive (1-based). An empty name list extracts
    /// nothing.
    ///
    /// Each comes back as a standalone copy carrying every entry its
    /// source would be written with, so it can be written into another
    /// document unchanged. It is not of the source's concrete type —
    /// nothing can build one of those from a `&dyn Annotation` — so the
    /// subtype's typed accessors are not there; the dictionary is.
    pub fn extract_annotations(
        &self,
        page_from: i32,
        page_to: i32,
        names: &[&str],
    ) -> Vec<Box<dyn Annotation>> {
        self.extract_where(page_from, page_to, |a| names.contains(&a.name()))
    }

    /// The annotations of the given types, on pages `page_from` to
    /// `page_to` inclusive. Copies are made the same way
    /// [`extract_annotations`](Self::extract_annotations) makes them.
    pub fn extract_annotations_with_types(
        &self,
        page_from: i32,
        page_to: i32,
        types: &[AnnotationType],
    ) -> Vec<Box<dyn Annotation>> {
        self.extract_where(page_from, page_to, |a| types.contains(&a.annotation_type()))
    }

    /// Every annotation the predicate accepts, on the pages in
    /// `[page_from, page_to]`, as standalone copies.
    fn extract_where(
        &self,
        page_from: i32,
        page_to: i32,
        accept: impl Fn(&dyn Annotation) -> bool,
    ) -> Vec<Box<dyn Annotation>> {
        let mut out: Vec<Box<dyn Annotation>> = Vec::new();
        let Some(doc) = self.base.document.as_ref() else {
            return out;
        };
        let count = doc.pages().count() as i32;
        for number in page_from.max(1)..=page_to.min(count) {
            let Ok(page) = doc.pages().get(number as usize) else {
                continue;
            };
            let annots = page.annotations();
            for index in 0..annots.count() {
                if let Ok(a) = annots.get(index) {
                    if accept(&*a) {
                        out.push(Box::new(
                            crate::public::annotation::LoadedAnnotation::from_model(&*a),
                        ));
                    }
                }
            }
        }
        out
    }

    /// Run `visit` for every page of the bound document.
    fn for_each_page(&self, visit: impl Fn(&crate::public::page::Page)) {
        let Some(doc) = self.base.document.as_ref() else {
            return;
        };
        for number in 1..=doc.pages().count() {
            if let Ok(page) = doc.pages().get(number) {
                visit(&page);
            }
        }
    }
}

/// Read every path, giving up entirely if any one cannot be read — a
/// partial set would import part of what was asked for.
fn read_all(files: &[&str]) -> Vec<Vec<u8>> {
    let mut out = Vec::with_capacity(files.len());
    for path in files {
        match std::fs::read(path) {
            Ok(bytes) => out.push(bytes),
            Err(_) => return Vec::new(),
        }
    }
    out
}

/// One parsed annotation dictionary as an annotation the model can hold.
///
/// `/Subtype` becomes an [`AnnotationType`](crate::AnnotationType), the
/// five printer marks being told apart by `/MN`, and the parsed entries
/// travel whole so an entry this model does not name is not dropped on
/// the way across. Shared by the document-to-document copy and the FDF
/// import, which differ only in where the dictionaries came from.
fn annotation_from_parsed(
    data: crate::internal::annotation_io::AnnotData,
    page_number: i32,
) -> Box<dyn Annotation> {
    let rect = crate::public::rectangle::Rectangle::new(
        data.rect[0], data.rect[1], data.rect[2], data.rect[3], false,
    );
    let mut kind = AnnotationType::from_pdf_subtype(&data.subtype);
    if !data.marks_name.is_empty() {
        kind = AnnotationType::from_printer_mark_name(&data.marks_name);
    }
    Box::new(crate::public::annotation::LoadedAnnotation::from_parsed(kind, rect, data, page_number))
}

/// One XFDF record as the annotation model's parsed form — the inverse
/// of the `xfdf` writer's attribute emission.
///
/// Lives here rather than in `internal::xfdf_import` on purpose: the
/// reader's contract is that it knows nothing about annotations, so
/// turning `color="#FF0000"` into `/C [1 0 0]` and `flags="print"` into
/// `/F 4` belongs where the model does. It sits beside
/// [`annotation_from_parsed`] because the two together are the whole
/// path from a record to an annotation on a page.
///
/// `None` when the element is not one of the sixteen the format
/// defines, which the caller treats as nothing to import.
///
/// TWO ATTRIBUTES ARE READ AND DROPPED, both for want of a target:
/// `inreplyto` names the parent annotation and `/IRT` needs a
/// reference to its object, which does not exist until the page is
/// written; and a `fileattachment`'s `size`, `modification`,
/// `creation` and `file` describe an embedded file stream the writer
/// does not emit and this does not build. Both are declared in the
/// anchor's scope rather than silently absorbed.
fn annot_data_from_record(
    record: &crate::internal::xfdf_import::Record,
) -> Option<crate::internal::annotation_io::AnnotData> {
    use crate::internal::annotation_io::{AnnotData, Entry};

    let subtype = crate::internal::xfdf_import::subtype_of(&record.element)?;

    let attribute = |want: &str| -> Option<&str> {
        record.attributes.iter().find(|(key, _)| key == want).map(|(_, value)| value.as_str())
    };

    let mut data = AnnotData {
        subtype: subtype.to_string(),
        rect: attribute("rect").map(numbers).and_then(four).unwrap_or([0.0; 4]),
        contents: record.contents.clone().unwrap_or_default(),
        name: attribute("name").unwrap_or_default().to_string(),
        marks_name: String::new(),
        entries: Vec::new(),
        carried: Vec::new(),
    };

    // Into `carried`, NOT `entries`. `LoadedAnnotation::from_parsed`
    // takes `carried` and ignores `entries`, which is how the FDF
    // reader feeds it too — a mapping built on `entries` compiles,
    // populates a field nothing reads and writes an annotation with
    // six keys. Found by asserting on the WRITTEN BYTES; no signature
    // or type check can see it.
    let mut push = |key: &[u8], entry: Entry| data.carried.push((key.to_vec(), entry.to_value()));

    if let Some(components) = attribute("color").map(colour_components) {
        if !components.is_empty() {
            push(b"C", Entry::Reals(components));
        }
    }
    if let Some(components) = attribute("interior-color").map(colour_components) {
        if !components.is_empty() {
            push(b"IC", Entry::Reals(components));
        }
    }
    if let Some(value) = attribute("date") {
        push(b"M", Entry::Text(value.to_string()));
    }
    if let Some(value) = attribute("creationdate") {
        push(b"CreationDate", Entry::Text(value.to_string()));
    }
    if let Some(value) = attribute("title") {
        push(b"T", Entry::TextString(value.to_string()));
    }
    if let Some(value) = attribute("subject") {
        push(b"Subj", Entry::TextString(value.to_string()));
    }
    if let Some(bits) = attribute("flags").map(flag_bits) {
        if bits != 0 {
            push(b"F", Entry::Int(bits));
        }
    }
    if let Some(value) = attribute("opacity").and_then(|v| v.trim().parse::<f64>().ok()) {
        push(b"CA", Entry::Real(value));
    }
    if let Some(value) = attribute("width").and_then(|v| v.trim().parse::<f64>().ok()) {
        push(b"BS", Entry::Dict(vec![("W", Entry::Real(value))]));
    }
    if let Some(points) = attribute("coords").map(numbers) {
        if !points.is_empty() {
            push(b"QuadPoints", Entry::Reals(points));
        }
    }
    if let Some(value) = attribute("icon") {
        push(b"Name", Entry::Name(value.to_string()));
    }
    // `start` and `end` are the two halves of one `/L`, so neither
    // alone is enough to write it.
    if let (Some(start), Some(end)) = (attribute("start"), attribute("end")) {
        let mut flat = numbers(start);
        flat.extend(numbers(end));
        if flat.len() >= 4 {
            push(b"L", Entry::Reals(flat));
        }
    }
    if let (Some(head), Some(tail)) = (attribute("head"), attribute("tail")) {
        push(b"LE", Entry::Names(vec![head.to_string(), tail.to_string()]));
    }
    // `replyType` is a word and `/RT` a name: "reply" is /R, "group"
    // is /Group (§12.5.6.2). Any other word stores nothing.
    let reply_type = match attribute("replyType") {
        Some("reply") => Some("R"),
        Some("group") => Some("Group"),
        _ => None,
    };
    if let Some(name) = reply_type {
        push(b"RT", Entry::Name(name.to_string()));
    }
    if let Some(value) = attribute("overlay-text") {
        push(b"OverlayText", Entry::TextString(value.to_string()));
    }
    if let Some(text) = &record.rich_text {
        push(b"RC", Entry::TextString(text.clone()));
    }
    if let Some(text) = &record.default_style {
        push(b"DS", Entry::TextString(text.clone()));
    }
    if let Some(text) = &record.default_appearance {
        push(b"DA", Entry::Text(text.clone()));
    }
    if !record.point_lists.is_empty() {
        // One list is a polygon or polyline's `/Vertices`; several are
        // an ink annotation's strokes. A single `<gesture>` is still
        // an `/InkList`, so the element decides, not the count.
        let flat: Vec<Vec<f64>> = record
            .point_lists
            .iter()
            .map(|points| points.iter().flat_map(|(x, y)| [*x, *y]).collect())
            .collect();
        if record.element == "ink" {
            push(b"InkList", Entry::RealGroups(flat));
        } else if let Some(first) = flat.into_iter().next() {
            push(b"Vertices", Entry::Reals(first));
        }
    }

    Some(data)
}

/// `#RRGGBB` and friends back to components in 0.0..=1.0, one per hex
/// pair. QUANTISED: the writer scaled each component to a byte, so a
/// round trip through XFDF lands on the nearest 1/255 and not on the
/// original real. That is the format's loss, not this reader's.
fn colour_components(text: &str) -> Vec<f64> {
    let digits = text.trim().trim_start_matches('#');
    if digits.is_empty() || digits.len() % 2 != 0 || !digits.chars().all(|c| c.is_ascii_hexdigit())
    {
        return Vec::new();
    }
    digits
        .as_bytes()
        .chunks(2)
        .filter_map(|pair| {
            let text = std::str::from_utf8(pair).ok()?;
            Some(f64::from(u8::from_str_radix(text, 16).ok()?) / 255.0)
        })
        .collect()
}

/// Lowercase flag names back to `/F` bits, sharing the writer's table
/// so the two directions cannot drift. An unknown name is ignored
/// rather than refused, the same way an unknown element is skipped.
fn flag_bits(text: &str) -> i64 {
    let mut bits = 0i64;
    for name in text.split(',') {
        let name = name.trim();
        if let Some(index) = crate::internal::xfdf::FLAG_NAMES.iter().position(|n| *n == name) {
            bits |= 1 << index;
        }
    }
    bits
}

/// A comma- or semicolon-separated coordinate list, flattened.
fn numbers(text: &str) -> Vec<f64> {
    text.split([',', ';'])
        .filter_map(|part| part.trim().parse::<f64>().ok())
        .collect()
}

fn four(values: Vec<f64>) -> Option<[f64; 4]> {
    if values.len() < 4 {
        return None;
    }
    Some([values[0], values[1], values[2], values[3]])
}

/// A source PDF's annotations, page by page: entry `i` holds the
/// annotations on the source's page `i + 1`.
///
/// Empty when the document cannot be parsed, which the caller treats as
/// a refusal rather than as a document with no annotations — a source
/// with no pages at all is not a thing a PDF can be.
///
/// The conversion mirrors the one the document's own page collection
/// does on load: `/Subtype` becomes an
/// [`AnnotationType`](crate::AnnotationType), the five printer marks
/// being told apart by `/MN`, and the parsed entries travel whole so an
/// entry this model does not name is not dropped on the way across.
fn annotations_by_page(bytes: &[u8]) -> Vec<Vec<Box<dyn Annotation>>> {
    let Ok(tree) = crate::internal::pages_tree::parse(bytes) else {
        return Vec::new();
    };
    tree.leaves
        .iter()
        .enumerate()
        .map(|(index, leaf)| {
            crate::internal::annotation_io::parse_page_annots(bytes, leaf.id)
                .into_iter()
                .map(|data| annotation_from_parsed(data, index as i32 + 1))
                .collect()
        })
        .collect()
}

impl_facade!(PdfAnnotationEditor);
impl_saveable_facade!(PdfAnnotationEditor);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::public::document::Document;

    /// The unbound and unreadable cases, which the facade must absorb
    /// rather than panic on. The import's real behaviour is covered by
    /// the primitive's gate driver over the corpus and by the facade
    /// tests in `tests/public/facades_nav_test.rs`.
    #[test]
    fn xfdf_import_absorbs_a_missing_file_and_an_empty_document() {
        let mut ed = PdfAnnotationEditor::with_document(Document::new());
        ed.import_annotations_from_xfdf("no/such/file.xfdf");
        assert_eq!(ed.document().unwrap().pages().count(), 0);

        // A valid document against a target with no pages at all: every
        // element names a page that does not exist, so the whole call
        // is refused and nothing is left behind.
        let mut ed = PdfAnnotationEditor::with_document(Document::new());
        ed.import_annotations_from_xfdf_bytes(
            b"<xfdf><annots><square page=\"0\" name=\"x\" rect=\"0,0,1,1\" /></annots></xfdf>",
        );
        assert_eq!(ed.document().unwrap().pages().count(), 0);
    }

    #[test]
    fn extracting_from_a_document_with_no_annotations_is_empty() {
        let ed = PdfAnnotationEditor::with_document(Document::new());
        assert!(ed.extract_annotations(1, 1, &["any"]).is_empty());
        assert!(ed.extract_annotations_with_types(1, 1, &[]).is_empty());
    }

    #[test]
    fn flattening_an_empty_document_is_harmless() {
        // Nothing to flatten and no page range to walk: the structural
        // flatten is a no-op rather than a panic, and an unbound editor
        // is the same.
        let mut ed = PdfAnnotationEditor::with_document(Document::new());
        ed.flattening_annotations();
        ed.flattening_annotations_range(1, 10, &[]);
        PdfAnnotationEditor::new().flattening_annotations();
    }
}
