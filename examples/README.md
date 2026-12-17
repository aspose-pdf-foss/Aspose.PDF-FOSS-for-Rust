# Examples

Small standalone programs showing how to call into the public
`aspose-pdf-foss` API. Each `.rs` is a Cargo example — Cargo's
auto-discovery picks them up; no entries in `Cargo.toml` needed.

A handful of tiny sample PDFs (< 3 KB each) lives alongside in
`pdfs/` so the examples run out of the box.

## Run

`cargo run --example <name>` builds the lib + that one example and
runs it. The block below is also a test: `tests/public/examples_run_test.rs`
runs every line of it in order (with `/tmp/` redirected to a scratch
directory) and fails if a command stops working or an example is left
out.

```bash
SAMPLES=./examples/pdfs

# 1. Open a PDF, count its pages, iterate via the 1-based
#    pages().get(i) accessor and print each page.number().
cargo run --example 01_pages -- "$SAMPLES/two_pages.pdf"

# 2. Read the /Info dictionary (Title, Author, …).
cargo run --example 02_read_metadata -- "$SAMPLES/with_info.pdf"

# 3. Edit metadata (set_title + DocumentInfo setters + add)
#    and save. The lib appends an incremental update; original
#    bytes preserved. An input with no /Info gets one in the
#    same update.
cargo run --example 03_write_metadata -- \
    "$SAMPLES/with_info.pdf" /tmp/with_my_metadata.pdf

# 4. Read back what 03 wrote — our edits round-trip, original
#    fields the setters didn't touch are preserved verbatim.
cargo run --example 02_read_metadata -- /tmp/with_my_metadata.pdf

# 5. Extract every word of text via TextAbsorber::visit_document(&doc).
cargo run --example 04_text_extraction -- "$SAMPLES/hello_world.pdf"
cargo run --example 04_text_extraction -- "$SAMPLES/two_lines.pdf"

# 6. Save with no edits — output is byte-identical to the input.
cargo run --example 05_save_roundtrip -- \
    "$SAMPLES/two_pages.pdf" /tmp/copy.pdf

# 7. Construct rendering devices + round-trip their properties.
cargo run --example 06_devices_surface

# 8. Rasterise page 1 of two_pages.pdf to PNG (the end-to-end
#    rendering pipeline through PngDevice::process(page, sink)).
cargo run --example 07_render_png -- \
    "$SAMPLES/two_pages.pdf" 1 /tmp/page1.png

# 9. Rasterise every page of two_pages.pdf into a single multi-page
#    TIFF via TiffDevice::process_document_range(&doc, from, to, sink).
cargo run --example 08_render_tiff -- \
    "$SAMPLES/two_pages.pdf" /tmp/all_pages.tiff

# 10. Same fixture, 8-bit palettised TIFF (256-colour palette via
#     median-cut quantisation through TiffSettings::set_depth).
cargo run --example 09_indexed_tiff -- \
    "$SAMPLES/two_pages.pdf" 1 /tmp/page1_8bpp.tiff

# 11. Render a text-bearing PDF to PNG. text_hello.pdf carries an
#     embedded TrueType font, so its glyphs paint correctly.
cargo run --example 10_render_text_pdf -- \
    "$SAMPLES/text_hello.pdf" /tmp/text.png

# 12. Render a Standard14-only PDF — hello_world.pdf references
#     /BaseFont /Helvetica with NO embedded font program. The
#     internal/standard14_outlines fallback supplies bytes from
#     the bundled Liberation Sans substitute.
cargo run --example 11_render_standard14 -- \
    "$SAMPLES/hello_world.pdf" /tmp/std14.png

# 13. Build a ten-page feature showcase FROM SCRATCH — it takes no
#     input PDF. Pages cover bookmarks and a named destination, a
#     contents list, the Standard-14 font grid, the text state
#     (underline, strike-out, rise, spacing, scaling, outline,
#     invisible text), a watermark, an embedded image, seven
#     AcroForm field types, thirteen annotations, a table with a
#     spanned row, vector graphics, a bar chart and a
#     document-level attachment.
cargo run --example 12_create_features -- /tmp/showcase.pdf

#     Rasterise any of its pages to see what the engine paints:
cargo run --example 07_render_png -- /tmp/showcase.pdf 7 /tmp/showcase_p7.png

# 14. Sign a document twice, verify both signatures, catch a
#     tampered copy and remove the signatures. Writes five PDFs into
#     the directory it is given; signs with the suite's test
#     certificate unless a PKCS#12 file and password follow.
cargo run --example 13_sign_and_verify -- /tmp/signing
cargo run --example 13_sign_and_verify -- /tmp/signing my.p12 my_password

# 15. Fill in a saved form: open it, set each field by name, save;
#     adjust fields with FormEditor; fill a field family by full
#     name ("Name.First"); flatten. Writes five PDFs.
cargo run --example 14_fill_form -- /tmp/forms

# 16. Exchange review comments: export a reviewed copy's annotations
#     as XFDF, import them into a clean copy, copy annotations straight
#     from one PDF to another, import an FDF, then rename the author,
#     delete one comment and extract the notes. Writes the PDFs, the
#     XFDF files and the FDF.
cargo run --example 15_annotation_exchange -- /tmp/comments

# 17. Give a report an outline: bookmarks by page and as a tree, read
#     back, renamed and deleted by title; exported as XML and imported
#     into the bare report; exported as an HTML contents page; one
#     bookmark per page.
cargo run --example 16_bookmarks -- /tmp/bookmarks

# 18. Stamp a finished document: header, footer and Roman page numbers
#     on every page, each with a stamp id; hide, move, delete and show
#     stamps by id; then replace text in place, the first occurrence
#     and on a given page, one with a new font size.
cargo run --example 17_stamps_and_replace_text -- /tmp/stamps

# 19. Reshape pages: turn one, refit all to A4 at 90 % centred, shift
#     one page's content, add slide-show transitions; and /Rotate,
#     which turns a page only when it is displayed.
cargo run --example 18_page_transform -- /tmp/pages

# 20. Protect a document with passwords and permissions, open and edit
#     it with the user password (the protection stays), change its
#     passwords with the owner's, and take the protection off.
cargo run --example 19_encrypt -- /tmp/encrypt
```

## What each example shows

| File | API surfaces | Sample input |
|---|---|---|
| `01_pages.rs` | `Document::open(path)`, `doc.pages().count()`, `doc.pages().get(i)` (1-based), `Page::number()` | any |
| `02_read_metadata.rs` | `doc.info()` accessor + 6 read-only `DocumentInfo` getters | `with_info.pdf` (or any) |
| `03_write_metadata.rs` | `doc.set_title`, `DocumentInfo` setters, `info.add`, `doc.save_to` (incremental update) | `with_info.pdf` |
| `04_text_extraction.rs` | `TextAbsorber`, `visit_document(&doc)`, `text()`, `has_errors()` | `hello_world.pdf`, `two_lines.pdf` |
| `05_save_roundtrip.rs` | `doc.save_to` byte-verbatim path | any |
| `06_devices_surface.rs` | `PngDevice` / `JpegDevice` / `BmpDevice` / `TextDevice` ctors + properties | none (no input) |
| `07_render_png.rs` | `doc.pages().get(N)` + `PngDevice::process(page, sink)` end-to-end | any |
| `08_render_tiff.rs` | `TiffDevice::process_document_range(&doc, from, to, sink)` — multi-page TIFF | any |
| `09_indexed_tiff.rs` | `TiffSettings::set_depth(ColorDepth::Format8bpp)` + `TiffDevice::process(page, sink)` — palettised TIFF (median-cut palette) | any |
| `10_render_text_pdf.rs` | Same `process`, on a text-bearing page (embedded TrueType font) | `text_hello.pdf` |
| `11_render_standard14.rs` | Same `process`, but on a PDF that references `/Helvetica` without an embedded font program — exercises the `internal/standard14_outlines` fallback (bundled Liberation Sans) | `hello_world.pdf` |
| `12_create_features.rs` | The creation surface end to end: `Document::new`, `pages().add()`, `Page::paragraphs()` (`TextFragment` / `Table` / `Graph`), `TextFragmentState` (underline, strike-out, superscript, subscript, character spacing, horizontal scaling, stroking colour, invisible) placed run after run by `measure_string`, `TextBuilder` + `TextParagraph`, `Page::artifacts()` (`WatermarkArtifact`), `Page::add_image`, `doc.form_mut()` with seven field types (an empty `SignatureField` among them), `Page::annotations()` with thirteen annotation types (free text, highlight with `/QuadPoints`, polyline and caret among them), `doc.outlines()` bookmarks with destinations, `doc.named_destinations_mut()` with a `GoToAction` link to it, and `doc.embedded_files_mut()` | none — writes its own |
| `13_sign_and_verify.rs` | `PdfFileSignature`: `sign` into an existing empty `SignatureField` by name with `PKCS7Detached`, `sign_on_page` creating a visible field with `PKCS7` and a `SignatureCustomAppearance`, `get_sign_names`, `get_total_revision`, `get_revision`, `get_reason` / `get_location` / `get_contact_info`, `covers_whole_document`, `verify_signature`, the refusal to remove one signature of two, and `remove_signatures` | none — writes its own; optional PKCS#12 and password |
| `14_fill_form.rs` | A loaded form filled through `Form::get_by_name_mut` + `Field::set_value` (text, multi-line text, check box, radio group, combo box) and read back with `get_by_name`; `FormEditor` (`set_field_limit`, `add_list_item`, `rename_field`) on the loaded form; `has_field_by_name` vs `has_field_searching_children` and filling `Name.First` in a field family; `Form::flatten` | none — builds its own form; reads `tests/fixtures/acroform_io/form_kids.pdf` for the family |
| `15_annotation_exchange.rs` | `PdfAnnotationEditor`: `export_annotations_to_xfdf` and `export_annotations_xfdf_with_types`; `import_annotations_from_xfdf`; `import_annotations_with_types` (PDF to PDF); `import_annotations_from_fdf`; `modify_annotations_author`, `delete_annotation`, `extract_annotations_with_types`; `bind_pdf` + `save` | none — writes its own draft, review and FDF |
| `16_bookmarks.rs` | `PdfBookmarkEditor`: `create_bookmark_of_pages`, `create_bookmarks_from` (a `Bookmark` tree: children, bold/italic, `FitH` and `XYZ` destinations), `extract_bookmarks_with_children`, `modify_bookmarks`, `delete_bookmarks_named`, `export_bookmarks_to_xml` + `import_bookmarks_with_xml`, `export_bookmarks_to_html`, `create_bookmarks` | none — writes its own report |
| `17_stamps_and_replace_text.rs` | `PdfFileStamp`: `set_stamp_id`, `add_header`, `add_footer`, `set_numbering_style` + `add_page_number_at`; `PdfContentEditor`: `hide_stamp_by_id`, `show_stamp_by_id`, `move_stamp_by_id`, `delete_stamp_by_id`, `replace_text`, `replace_text_on_page`, `replace_text_with_font_size`; `TextAbsorber` to read each result | none — writes its own invoice |
| `18_page_transform.rs` | `PdfPageEditor`: `set_process_pages`, `set_rotation`, `set_page_size` + `set_zoom` + the two alignments, `move_position`, `set_transition_type` / `set_transition_duration` / `set_display_duration`, `apply_changes`, `get_pages` / `get_page_size` / `get_page_rotation`; `Page::set_rotate` | none — writes its own pages |
| `19_encrypt.rs` | `Document::encrypt`, `open_with_password`, `change_passwords`, `decrypt`, `permissions`; `PdfFileInfo::with_file_and_password` / `password_type` / `is_encrypted`; `PdfFileSecurity::encrypt_file_with_cipher` / `change_password` / `decrypt_file`; `DocumentPrivilege` | none — writes its own document |

## Notes

* **Example 03 takes any input.** When the file has an `/Info`
  dictionary the incremental update patches it; when it has none,
  the same update adds one. `with_info.pdf` is bundled so that
  example 02 has fields to show before the edit.

* **Example 06 doesn't drive a device end-to-end** — it only
  constructs them and round-trips properties. Examples 07 and 08
  are the end-to-end rendering ones: `Document → pages().get(N) →
  PngDevice::process → PNG bytes` (single page) and
  `Document → TiffDevice::process_document_range(&doc, from, to,
  sink) → multi-page TIFF` (page range).

* **Standard14 fonts render via fallback** — PDFs that reference
  Helvetica / Times-Roman / Courier (× 4 styles each — 12 of the
  14 in v1 scope) without embedding font data paint correctly
  through `internal/standard14_outlines`. The 4 MB Liberation
  substitute (SIL OFL 1.1) is bundled into the lib. Symbol and
  ZapfDingbats are deferred.

* **Caller-pluggable palette quantisation** — `TiffDevice` has
  ctor overloads that take a trait object implementing
  `IIndexBitmapConverter` for callers who want their own
  palette-generation algorithm. Implement the trait and pass an
  `Arc<dyn IIndexBitmapConverter>` to one of those ctors.
  Default median-cut (used by example 09) is the no-converter path.

* The examples are intentionally small + comment-light — the `.rs`
  source itself is the documentation. Read them top to bottom in
  numeric order for a tour of the public API.

* **Example 12 is the exception on length** — it is the creation
  tour, so it is long by design, and it needs no input. It covers
  what a document can be given before it is first saved; editing
  an existing file through the facades is not part of it. Its
  header comment lists what each page exercises and which parts of
  those pages are structure rather than paint: fields (other than a
  filled text field and the radio buttons) and annotations without
  an appearance stream, the watermark's
  opacity, and three text-state properties (`Ts`, `Tz`, `2 Tr`)
  that a viewer draws and this crate's rasteriser does not.

## Sample PDFs

Tiny synthetic fixtures shared with the cpp + csharp + ts lib
repos. Each is hand-written PDF source — no glyphs from licensed
fonts, no compressed streams.

| File | Size | What it carries |
|---|---|---|
| `two_pages.pdf` | 687 B | A two-page document, no metadata, no text |
| `with_info.pdf` | 688 B | One blank page + a populated `/Info` dictionary (Title, Author, Producer, Keywords) |
| `hello_world.pdf` | 592 B | One page rendering "Hello World" via Helvetica-equivalent encoding |
| `two_lines.pdf` | 630 B | One page with two text lines on separate Tj operators |
| `text_hello.pdf` | 2.0 KB | One page with a 442-byte embedded TrueType font; glyphs render correctly via `PngDevice::process` |
| `red_rect.pdf` | 0.5 KB | One 100 × 100 pt page with a filled red square — a minimal input for the rendering examples |

If you want richer inputs (real-world PDFs with images, fonts,
encryption, …), drop them anywhere and pass the path as the first
argv. The examples don't depend on the bundled samples.
