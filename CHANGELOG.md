# Changelog

All notable changes to this project are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this
project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## Versioning policy

Releases are numbered **`1.YY.MM`** — the major pinned at `1`, the minor the release
year, the patch the release month, with the month not zero-padded. The first public
release is **`1.26.11`** (November 2026); January 2027 is `1.27.1`, February `1.27.2`.
The pattern follows the Aspose house style (`YY.MM`) with the major fixed so that a new
calendar year is not announced as a breaking change.

The cadence is **one release a month**, which is what makes the scheme fit: the month
*is* the patch number, so there is no component left for a second release within the same
month.

The crate ships a **deliberate, permanent subset** of the canonical Aspose.PDF public
API. A release number says *when* the crate was cut, not how much of the canonical
surface it covers.

**Where it is published.** 1.26.11 and 1.26.12 are published as source, on GitHub, under
their tags. The first release on crates.io is **`1.27.1`** (January 2027), and the promise
below is binding from it.

**What that means for a caller.** Cargo treats every `1.x` as compatible: `aspose-pdf-foss =
"1.27"` takes 1.27.2 as readily as 1.28.1 the year after. Releases are continuous — the turn
of a year is an ordinary month, neither a break nor a licence to break. Across the whole 1.x
line:

- **Names and signatures stay.** No public item is removed or renamed and no signature
  changes. An item that has to be replaced is marked `#[deprecated]`, naming its successor,
  and stays for the rest of 1.x.
- **Behaviour is corrected.** The crate mirrors a reference implementation and the PDF
  standard. Where it disagrees with either — a default, a reported value, the bytes it
  writes — that is a defect, and its fix ships in the next monthly release, listed under
  *Changed — breaking* with what it was, what it is and why. Read that section before
  `cargo update`.

Raising the MSRV is called out in the entry for the release that raises it — it cannot be
signalled in the number, the minor and patch being the date.

## [Unreleased]

Work towards 1.27.1, the first release on crates.io. Entries accumulate here, and at tag
time this heading takes that release's number and date while a fresh `[Unreleased]` opens
above it. `Cargo.toml` keeps the released number until the first change that alters
behaviour: a correction to documentation does not change what the crate does, so it ships
under the number it was released with.

## [1.26.12] — 2026-12-17

Published as source, on GitHub, under the tag `v1.26.12`; it is not on crates.io, whose
first release is 1.27.1. A delta against 1.26.11. Eight methods remain unwired, in seven
groups — down from 57 in 14 — and the README's scope note places each; the running counts
inside the entries below are as of the change that entry describes.

### Changed — breaking

Each change below corrects a value or behaviour that disagreed with the reference
implementation or the standard, as the versioning policy above provides for. One also changes
a signature — `Document::change_passwords` now returns a `Result` — which the policy rules out
from 1.27.1, the first release on crates.io; until then the source releases are where such
changes can still be made.

#### Signatures

- **`SignatureCustomAppearance::new()` now answers the reference implementation's defaults**, as
  measured: font family `Arial`, size 10, foreground `#4D80FF`, background white, reason, location
  and contact shown, labels `Digitally signed by`, `Date`, `Reason`, `Location`, `Contact`, the
  subject list CN, O, L, OU, S, C, and the date formats `yyyy.MM.dd HH:mm:ss` and
  `yyyy.MM.dd HH:mm:ss zzz`. It answered an empty family, size 0, black, an empty background,
  nothing shown and empty labels. Nothing read the options before this release — they now draw
  the signed field — so what changes is what the getters of a new object answer.
- **Signing now uses the caller's certificate, and refuses without one.** Every signature was
  made with a test key bundled in the crate — whose private key is published — whatever
  certificate the caller passed: `with_certificate` and `set_certificate` stored their arguments
  and nothing read them. In v1.26.11. The PFX given to the signature object is now read (PKCS#12:
  PBES2 with AES-128/256 or 3DES, and the legacy RC2/3DES PBE, behind an HMAC MAC), its RSA key
  signs, and its certificate — the leaf alone — is embedded. As on the reference implementation,
  a signature object without a certificate is refused when the document is saved, even when
  `set_certificate` was called; a wrong password, an unreadable file or a non-RSA key is refused
  with its reason; nothing is written in any of these cases. **Code that signed with
  `PKCS7::new()` or `Signature::new()` now gets an error from `save`**: construct the signature
  with `with_certificate`. The bundled key is now compiled into the crate's own tests only.
- **The signature type now decides the encoding**, as measured on the reference implementation:
  `PKCS7` writes `adbe.pkcs7.sha1` (the CMS encapsulates SHA-1 of the signed range), `PKCS1`
  writes `adbe.x509.rsa_sha1` (a bare PKCS#1 signature beside `/Cert`), `PKCS7Detached` and a base
  `Signature` write `adbe.pkcs7.detached`. Every type wrote `adbe.pkcs7.detached` before. The
  reference implementation verifies each as VALID.
- **The signature dictionary no longer carries `/Name`.** It named the bundled test certificate.
  The reference implementation writes none, and `get_signer_name` answers `""` there as here.
- **New: `sign_on_page_with_certificate`**, the page call without a signature object: it signs
  with the certificate given to `set_certificate`, as `adbe.x509.rsa_sha1`, and is refused when
  none was set.
- **A signature NAME now selects an existing, empty signature field, which is signed in place.**
  `sign`, `sign_simple` and `certify` read the name as the name of a NEW field. Measured on the
  reference implementation, the name selects a field already in the document; it signs that field
  where it stands and refuses an absent name ("form field not found") or an already-signed field.
  Given the name of a prepared blank field — the commonest real use — this crate created a SECOND
  field of the same name, which ISO 32000-1 §12.7.3.2 forbids, and its own verifier then found the
  blank one and reported the signature unverified. In v1.26.11. **Code that signed under a name the
  document did not have now gets an error from `save`**: create the field with the new
  `sign_on_page`, or add a `SignatureField` to the form first.
- **New: `sign_on_page` and `certify_on_page`**, the overloads that create the field — page,
  reason, contact, location, visible, rectangle, signature. As measured: the field is named
  `Signature<k>`, smallest free `k`; an invisible signature's widget is `[0 0 0 0]` on its page; a
  page that does not exist refuses. The reference implementation takes the rectangle as x, y, width,
  height; here it is the crate's `Rectangle`, the same four corners the field ends up with. The
  reference implementation reads every output of the new tests exactly as it reads its own.

#### Forms

- **A new `RadioButtonField` cannot be toggled off: `no_toggle_to_off()` answers `true`**, the
  reference implementation's default, and the group is written `/Ff 49152` (Radio |
  NoToggleToOff), as the reference writes it from its constructors and from
  `FormEditor::add_field` alike. It answered `false` and wrote `/Ff 32768`, a group whose answer
  a viewer lets the user click away. `set_no_toggle_to_off(false)` writes the clearable group as
  before.

#### Bookmarks and navigation

- **`PdfBookmarkEditor` edits the document's bookmarks.** In v1.26.11 `create_bookmark_of_page`,
  `create_bookmark_of_pages`, `create_bookmarks_from` and `modify_bookmarks` changed a list held
  inside the editor that nothing ever wrote, so a document saved after them had no new
  bookmarks, and the `extract_bookmarks` family read that list. Every member now acts on the
  bound document's outline, as measured on the reference implementation:
  - `create_bookmark_of_page` adds a bookmark showing the page from the top edge of its crop
    box. A page outside the document adds nothing — the reference throws for page 0 and moves a
    page past the end to page 1. `create_bookmark_of_pages` adds nothing when the slices differ
    in length (the reference throws) or a page is outside.
  - **`create_bookmarks()` adds one bookmark per page, `Page1` … `PageN`**, as the reference
    does. In v1.26.11 it copied the document's outline into the editor's list; reading the
    outline is now what `extract_bookmarks` does on its own.
  - `create_bookmarks_from` writes the bookmark and its children: the destination of the kind its
    page display names (`FitH` when it names none it knows), bold and italic, closed. Its page 0
    — now the default — gives a bookmark with no destination. A `GoToR` or `Launch` action gives
    a title-only bookmark.
  - `modify_bookmarks` and `delete_bookmarks_named` reach every depth and every match.
  - `extract_bookmarks` lists every bookmark depth first with its level, page, display and
    operands; `extract_bookmarks_with_children(true)` the top level only (the reference's
    `upperLevel`); `extract_bookmarks_named` every match at any depth.
  - **`Bookmark::new()` answers page 0 and level 0**, the reference's defaults; it answered 1
    and 1.
  - A title is written whole, as a text string — the reference writes a non-Latin title as
    little-endian UTF-16, which other readers show as garbage.

#### Encryption

- **`Document::open` and `Document::from_bytes` refuse an encrypted file that needs a password.**
  They opened it with every string and stream still ciphertext: text extracted as noise, pages
  rendered blank. A file whose user password is empty still opens without one, as on the reference
  implementation; any other needs `Document::open_with_password`.
- **`Document::change_passwords` returns `Result<(), Error>`** (it returned nothing) and refuses a
  password that is not the owner's, and a document that is not encrypted, as the reference does.
  On a document opened from an encrypted file it did nothing at all: the passwords were changed
  only for encryption staged by `encrypt` in the same session.
- **`Document::permissions` reports only the defined permission flags**: `3900` — every flag —
  for a plain document, where it reported `-1`, and the flags of a file's `/P` without its reserved
  bits, where it reported the raw value (`-7996` for a print-only file written by the reference).
  Both are the values the reference reports. Testing a flag with `&` gives the same answer as
  before.
- **A `DocumentPrivilege` that allows printing grants full-quality printing, and degraded printing
  is printing.** `allow_print` set `PRINT_DOCUMENT` alone and `allow_degraded_printing` set
  `PRINTING_QUALITY` alone, so the degraded-printing preset forbade printing and granted its
  high-quality form, and the print preset never granted full quality. Printing allowed now sets
  `PRINT_DOCUMENT`, and `PRINTING_QUALITY` unless `allow_degraded_printing` limits it; on its own
  `allow_degraded_printing` grants nothing. To match, `DocumentPrivilege::degraded_printing()`
  answers `allow_print() == true` and `DocumentPrivilege::allow_all()` answers
  `allow_degraded_printing() == false`. The presets now grant what the reference's do: print
  `2052`, degraded printing `4`, everything `3900`.

### Added

#### Examples

- Seven more runnable programs, one per workflow:
  - `13_sign_and_verify` — sign, certify and verify;
  - `14_fill_form` — build, fill and flatten a form;
  - `15_annotation_exchange` — annotations to XFDF and back;
  - `16_bookmarks` — outlines, edited and through XML;
  - `17_stamps_and_replace_text` — stamps and replacing text;
  - `18_page_transform` — page reshaping;
  - `19_encrypt` — passwords and permissions.

  Each writes its own input, so they run out of the box. Writing them found and fixed the bugs
  listed under Fixed.
- **The examples are run by the test suite.** `examples_run_test` runs every `cargo run
  --example` line of `examples/README.md` in order and checks that every PDF they wrote opens,
  so a README command that stops working fails the build. So does an example the README never
  runs.

#### Encryption

- `PdfFileInfo::with_file_and_password` opens an encrypted file with its user or owner password,
  the reference's `PdfFileInfo(string, string)`. A wrong password does not fail the construction:
  nothing is bound and the password type is `Inaccessible`, as on the reference.

#### Signatures

- **Removing signatures.** The six `remove_*` members ship against the new `signature_remove`
  foundation primitive, which edits the object graph and writes it out through
  `pdf_writer_full` — so the signature's 16 KB `/Contents` is genuinely gone rather than
  superseded. The last `signature_revision_rewrite` markers; the crate is down to **9 across 7
  slugs**.
- **The capability name promised machinery the operation does not need.** Measured, removal does
  NOT rewrite revisions: every output carries one `startxref` and one `%%EOF`. What it needed was
  a full-document writer, which arrived with the redaction fix a commit earlier.
- **Two members renamed.** `remove_signature_keep_field` and `remove_signature_by_keep_field`
  took a flag named `remove_field`, so at `true` a member called "keep field" removed the field.
  They are now `remove_signature_with_field` and `remove_signature_by_with_field`.
- **A declared divergence.** The one-argument form is the CLEAN removal here. Measured, the
  reference implementation's default removes the field from the form while leaving `/ByteRange`
  and the contents blob in the file — and its own signature-names reader then reports a name
  whose field no longer exists, reading back its own orphan. There is no observable contract to
  be faithful to there.
- `contains_usage_rights` answered a constant `false` and now reads `/Perms` `/UR3`. That was a
  wrong answer for a document loaded with usage rights, not an absent feature — and it is what
  made `remove_usage_rights` unobservable through the public surface, which by this project's own
  standard would have made its rule prose. Usage rights were NOT measured on a document that has
  any, since the oracle cannot produce one; that part is implemented from §12.8.2.3 against a
  hand-authored fixture, and the anchor says so.
- **A rewrite invalidates every signature it does not remove**, because every byte moves. So an
  operation measured to LEAVE a signature alone must not rewrite: removing usage rights from a
  document that has none now returns the file byte-identical, and the gate asserts identity
  rather than inspection. Found by the gate — the entries survive a re-serialisation and the
  signature does not, so a corpus checking only "the signature is still there" would have passed.
- Two of this beat's own bugs, both caught by the gate: a direct `/AcroForm` dictionary made the
  code write the FORM over the CATALOGUE, taking `/Pages` with it; and a refusal reported "the
  document has no form" where the caller had asked about a signature NAME, which is a question
  nobody put.

#### Forms

- **Filling a loaded form.** `Form::get_by_name_mut` and `Form::get_mut` — the mutable form of
  the canonical name and index indexers, as `Bookmarks::get_mut` is for its collection — so
  `form.get_by_name_mut("Agree")` then `set_value("Yes")` fills a field read from a document.
  There was no way to change a loaded field's value at all. A button's appearance state follows
  its value, as measured on the reference implementation: a checkbox set to `Yes` writes `/V /Yes`
  and `/AS /Yes`, a state the widget has no appearance for writes `/AS /Off`, and a radio group
  moves its buttons' `/AS`. A text field whose value changed gets a new appearance (see Fixed).
- **`Form::has_field_searching_children(name, search_children)`** — the canonical
  `HasField(String, Boolean)`. It was dropped as a case-sensitivity overload; the flag decides
  whether the lookup descends into field families, measured: `has_field_by_name("Name.First")` is
  false, as on the reference implementation, and this with `true` finds it.
- **Copying form fields.** The five `copy_*_field` members ship against a new `form_field_copy`
  foundation primitive: a copy carries the source's type and typed state, becomes a field in its
  own right rather than a kid of the source's parent, and lands on a chosen page at an optional
  position. The last five `form_field_configuration` markers; the crate is down to 15 across 8
  slugs.
- **Three of those five members described the wrong operation, and the catalogue was right all
  along.** Reflection over the pinned assembly:
  - `CopyOuterField`'s FIRST parameter is a **file name** — "outer" means *from another document*
    — and there is **no rename** in that family: the field arrives under the name it has in the
    source file. The surface here declared `(field_name, new_name)`, which is a different
    operation that would have been implemented faithfully and wrongly.
  - The two trailing numbers are **not an offset**. Measured against a source rect of
    `(50,700)-(250,720)`: `(0,0)` lands the copy at `(0,0)-(200,20)`, so they are its new
    lower-left corner with the size carried over. `copy_inner_field_with_offset` is now
    `copy_inner_field_at`, because a name is where a reader meets the lie first.
  - Neither mistake is visible to the surface audit, which matches a catalogued member by name
    PREFIX, or to the fidelity check, which only looks for the member. Same class as
    `replace_text_count`-was-really-`fontSize`. The rule it leaves behind: reflect over the
    assembly before naming an overload set.
- **The "object model cannot express it" objection was a category error** and kept these five
  unbuilt. Copying a field is dictionary work, and the crate already did it — `make_independent`
  copies a field's entries into a new object through the same `FIELD_ENTRIES` list, written a day
  earlier.
- **A declared divergence.** Copying a field onto its OWN name is refused. Measured, the canonical
  ends up with the original GONE and one field named `<name>1` — a copy operation that loses what
  it copied. A free name is taken as given, a taken one gets a counter, an empty one becomes
  `field_<n>`; all three measured.
- The naming rules deliberately do NOT share `acroform_io::unique_name`, which appends `0`
  unconditionally because the promote operation's canonical does. The anchor's own trap says the
  two disagree, and the first draft wired them together anyway, producing `txt20` for `txt2`:
  writing a trap down is not the same as implementing against it.
- Two more of the beat's own bugs were caught by assertions on the saved bytes rather than on a
  model: the staged copy raised no dirty flag, so the save short-circuited and dropped it
  silently; and the field lookup scanned every object in the file, which with a `HashMap` resolved
  a name differently from run to run.
- **Taking a shared form field apart.** `Form::make_form_annotations_independent`
  promotes the widgets on a given page out of the multi-appearance field they belong
  to, so each becomes a field of its own. One of the two `form_field_page_binding`
  markers; the crate was down to 21 across 10 slugs at that point.
- The README had claimed this needed "shared handles the model deliberately does not
  have". Measured, there are none: a field on several pages is a parent dictionary with
  `/Kids` and one widget per page, each carrying its own `/Rect`, `/P` and `/AP` —
  §12.7.3.1's own structure, and the same dictionary work the crate already does for a
  single-page field. The claim is corrected and the drop reasons for
  `AddFieldAppearance` / `RemoveFieldAppearance` now name the real obstacle: the form
  writer has no `/Kids` path.
- The promoted widget KEEPS ITS OBJECT ID, so the page's `/Annots` goes on pointing at
  it. A parent left with one kid is not merged back — that is legal PDF, and merging
  would orphan the object its page still references. A parent left with none is dropped
  from `/Fields`.
- **Names diverge from the reference implementation, deliberately.** It names every
  promoted field `<parent>0` with no uniqueness check, so promoting two widgets of one
  field — or promoting into a document that already holds a `<parent>0` — produces two
  siblings with the same partial name. §12.7.3.1 requires a fully qualified field name
  to be unique, and a viewer resolving the duplicate has two candidates. This crate
  takes `<parent>0`, then `<parent>1` and so on: identical in the single-promotion case,
  well-formed where the reference implementation is not.
- Reading a `/Kids`-based field is still a gap: `acroform_io::parse` does not look at
  `/Kids`, so a field in that shape does not appear in `Document::form` until it has
  been taken apart. The promotion runs before the field rewrite at save time for exactly
  that reason.

#### Annotations

- **Renaming an annotation author.** `PdfAnnotationEditor::modify_annotations_author` panicked; it
  now renames `old_author` to `new_author` on the markup annotations of the page range, as
  measured on the reference implementation: the comparison is exact and on the decoded text (an
  author stored in UTF-16 is found), a widget's `/T` — its field's name — and a popup's are never
  touched, an empty old author renames nothing, a range running backwards renames nothing, and a
  page outside the document refuses the whole call, where the reference implementation throws.
  The new author is written as a text string. `modify_annotations` remains unimplemented.
- **XFDF annotation import.** `PdfAnnotationEditor::import_annotations_from_xfdf` and
  `import_annotations_from_xfdf_bytes`, plus the four `import_annotation_from_xfdf*`
  members the canonical marks obsolete — now `#[deprecated]` and delegating rather than
  panicking. Six methods wired, which closes the `xfdf_serialization` capability: the
  slug now has no pending markers left. The two obsolete `*_with_types` members are the
  only way to get a type filter, and an EMPTY filter imports nothing, which was measured
  rather than assumed.
- The reader matches element names **literally, with no namespace handling**: no
  declaration imports, a wrong namespace imports, and a namespace *prefix* imports
  nothing. That is the reference implementation's behaviour measured four ways, and it is
  why the reader is hand-written — an XML library resolves namespaces and would get three
  of those four cases wrong. Attribute whitespace is likewise NOT normalised, so a
  literal tab survives a round trip; XML 1.0 §3.3.3 would fold it.
- A page beyond the document **refuses the whole call** and imports nothing, the
  canonical throwing an index error where these members return `()`. The three import
  paths now disagree deliberately: XFDF and PDF-to-PDF refuse, FDF skips the one
  annotation. Each matches the reference implementation for its own input shape.
- Known gap, measured: our own XFDF `fileattachment` output cannot be imported by the
  canonical, which requires the `<data>` payload child this crate's export does not
  write — and one such element refuses its whole document there. This reader accepts it,
  symmetric with the export's own scope, so a round trip through this crate is lossless.
  An element's `inreplyto` and a nested `<popup>` are read and dropped: both need a
  reference to another annotation's object, which does not exist until the page is
  written.
- **XFDF annotation export.** `PdfAnnotationEditor::export_annotations_to_xfdf`,
  `export_annotations_xfdf` and `export_annotations_xfdf_with_types` serialise a
  document's annotations into the XML interchange form, replacing three methods that
  panicked. Sixteen annotation element types with their attributes and child elements;
  `Link`, `Movie`, `Screen` and `Watermark` have no XFDF element and are dropped
  silently, as is a popup, which travels nested inside the annotation that owns it.
  Appearance streams and file-attachment payloads are not yet carried, so stamp and
  attachment export is lossy.
- Export honours its page range. The canonical implementation ignores its own `start`
  and `end` arguments and returns the whole document; this crate clamps the range and
  returns the pages asked for. An empty type list exports nothing, which is not a
  shorthand for every type.
- **Annotation copying between documents.** `PdfAnnotationEditor::import_annotations`,
  `import_annotations_with_types` and their two byte-buffer counterparts copy annotations
  out of other PDF documents into the bound one, replacing four methods that panicked.
  Despite sitting beside the XFDF members these take **PDF files**: the canonical rejects
  an XFDF there with an incorrect-file-header error. Annotations travel page by page and
  are appended, so the bound document's own annotations survive, and several sources merge
  in the order given. A source with more pages than the bound document imports nothing at
  all rather than part of itself — the canonical raises an index error there, and these
  members return nothing, so a whole refusal is all that can be conveyed. An empty type
  list imports nothing, matching the export side.
- **FDF annotation import.** `PdfAnnotationEditor::import_annotations_from_fdf` reads an
  FDF file (§12.7.7) and appends its annotations to the bound document, replacing a method
  that panicked. FDF is PDF object syntax rather than XML, so it reuses the frozen object
  parser; it carries no cross-reference table, so the objects are found by scanning. Each
  annotation names its own zero-based `/Page`, and one naming a page the document does not
  have is skipped while the rest still import — which differs from `import_annotations`,
  where a source that does not fit refuses the whole call. An FDF's `/Fields` are form data
  and are ignored.

#### Bookmarks and navigation

- **Reading bookmarks back from XML.** `PdfBookmarkEditor::import_bookmarks_with_xml`
  parses the format `export_bookmarks_to_xml` writes, against a new `bookmark_import`
  foundation primitive. Importing APPENDS to the document's own outline rather than
  replacing it, matching the reference implementation. The last
  `bookmark_serialization` marker; the crate is down to 20 across 9 slugs.
- **This was listed as a boundary the crate would never cross, and the reason was
  wrong.** Five places — the member's rustdoc, the module header, the README, and the
  export anchor's provenance note and out-of-scope list — all said the reference
  implementation raises `NotImplementedException` for import itself, "in both its
  overloads", and that the format has no specification, so an importer would be
  inventing it. Re-measured: only `Action="URI"` raises. Importing what the crate's own
  writer emits works, and the bytes to read were already frozen by the export anchor.
  The earlier measurement was almost certainly taken on a file holding a URI bookmark —
  which the writer does emit — and its exception read as describing the member rather
  than that one input.
- **Three deliberate divergences**, each pinned by a fixture carrying both outcomes so
  that it cannot quietly decay into an accident:
  - **Character references always decode.** The reference implementation corrupts them
    when a title holds exactly ONE DISTINCT reference value: a character above U+007F
    vanishes and `&#39;` returns as U+00A9, while two or more distinct references in the
    same title all decode correctly. `&#233;&#233;` is two occurrences of one value and
    is corrupted, which is what shows the discriminator is distinct VALUES. A bookmark
    titled `Résumé` — emitted by this crate's own writer as `R&#233;sum&#233;` — would
    read back as `Rsum`.
  - **A URI destination is read** rather than raising, and it imports WHOLE: the facade
    turns it into a `GoToURIAction`, so it reaches the saved file and re-exports. The
    rustdoc, the overlay and this entry all first said the facade could not surface it —
    written before it was checked, and wrong, since the action type existed the whole
    time. The gate therefore asserts on the SAVED BYTES: a tree-level assertion would
    have agreed with the wrong claim, because the tree was always right.
  - **The empty-document placeholder imports as nothing.** A bare `<Title />` is what
    the writer emits for a document with no bookmarks; the reference implementation reads
    it back as one nameless bookmark, so its own round trip does not close on the empty
    case. This closes it.
- **Reader rules a writer cannot teach**, all measured: a `Page` with no fit mode does
  not resolve and reads as page 0, meaning "no destination", while `0` or unparseable
  text with a fit mode normalises to page 1; a `Page` past the end of the document is
  refused, and that check lives in the facade because the primitive has no document;
  the root element's NAME is not checked, so `<Outlines>` reads exactly as `<Bookmark>`;
  and `Style` is one space-separated token list, matched case-sensitively and
  all-or-nothing — `bold wobbly` sets NOTHING, not bold.
- `Color` scales its components by 255 and refuses one outside 0..=1, but accepts a list
  of the wrong LENGTH as the default. And the format has no spelling for "no colour":
  the writer emits `Color` unconditionally, so a colourless bookmark and a black one
  produce identical bytes. The round trip therefore closes modulo that collapse — found
  by the round-trip test, the only thing positioned to see both halves.
- The primitive returns the EXPORT primitive's `Node` tree rather than a parallel record,
  which is what makes `import(export(tree)) == tree` a single assertion instead of a
  hand-written field mapping that could hide a mis-wiring.
- **Bookmark XML and HTML export.** `PdfBookmarkEditor::export_bookmarks_to_xml`,
  `export_bookmarks_to_html` and the deprecated `extract_bookmarks_to_html` serialise a
  document's outline tree into the two interchange forms the canonical facade offers,
  replacing three methods that panicked. The two writers disagree about nearly
  everything — the XML declares ISO8859-1 with no byte-order mark and escapes every
  character above U+007F, so it comes out pure ASCII; the HTML carries a UTF-8 mark and
  passes non-ASCII through. Bookmark colour reaches the XML only, and since
  `Bookmark.TitleColor` is dropped from this crate's surface the default is what gets
  written.
- `extract_bookmarks_to_html` is marked deprecated, as it is in the canonical. Its
  `css_file` argument does nothing: no stylesheet is produced and the output is written
  beside the PDF as `<stem>-index.html`.

#### Content, stamps and pages

- **Stamp manipulation by id.** `PdfContentEditor`'s nine stamp members — delete by id,
  by ids, by index, on a page or across the document; hide; show; move by id or by
  index — which closes the `stamp_authoring` capability. The crate is down to 22 markers
  across 10 slugs. New `src/internal/stamp_block.rs` (finding and rewriting the blocks)
  and `stamp_block_io.rs` (the document-level glue), plus a 14-case freeze-gate corpus.
- **A stamp is now an object.** `PdfFileStamp` writes each stamp as a Form XObject
  carrying `/StampId`, drawn inside an `/Artifact … BDC … EMC` block, with the position
  in the block's matrix. Before this it was text drawn straight into the page — marks,
  with nothing to find afterwards. The README said so, and said the object model could
  not express stamp manipulation; both are now false by construction.
- Hiding is REVERSIBLE and deleting is not. A hide replaces the draw with a tag that
  records which form it hid, which is what a show reads to put it back; a delete removes
  the draw and the form name with it. A deleted stamp cannot be shown again, and that
  difference is the point of having both.
- The stamp's form object is never removed, by either operation. Two blocks may draw the
  same form, so collecting it would blank an unrelated stamp — and only sometimes.
- `delete_stamp` takes a slice of INDICES, not identifiers, and they resolve against the
  numbering BEFORE the call. Deleting `[0, 2]` of three stamps reaches the first and the
  third; deleting `[0]` twice reaches the first and then the second. An implementation
  that applied the slice one index at a time would agree only when the targets are
  consecutive. The parameter was previously named `ids`, which it never was.
- An absent id or an out-of-range index is a silent no-op: no panic, no partial
  application. These members return nothing, so a caller cannot tell "done" from "nothing
  matched" — the reference implementation's behaviour, measured.
- A move rewrites only the translation of the block's matrix, so a rotation or scale
  already there survives. Declared divergence for a rotated stamp: the reference
  implementation places the rotated bounding box's lower-left corner on the given point,
  which needs the stamp's drawn extent — not something a content stream carries.
- **Text inside a Form XObject is now extracted.** `text_extractor` follows `Do` into a
  form and extracts recursively, with the form's own resources shadowing the page's.
  Previously the text of every form was invisible; the stamp change above made that a
  visible regression, which five tests caught.
- **Staged page transformation.** `PdfPageEditor::move_position` and `apply_changes`,
  the last two markers under `content_stream_authoring` — the slug now has none and the
  crate is down to 31 markers across 11 slugs. New
  `src/internal/page_transform.rs` (the composition) and `page_transform_io.rs` (the
  document-level glue), plus a 27-case freeze-gate corpus.
- **It is a property rescue, not one new method.** Nine `PdfPageEditor` fields — the two
  alignments, the page size, the rotation, the zoom, the page selection and the three
  durations — were stored and read by nothing at all: the only method that would have
  consumed them was the one that panicked. They all reach the document now, and a test
  asserts each one does.
- The transformation composes as `M = T(move) . T(align) . S(zoom) . R(rotation)`. The
  zoom multiplies the rotation matrix whole, its translation included; the alignment is
  computed from the rotated AND scaled extent; and the move is added last and is NOT
  scaled, so a zoom of 2 with a move of (30, 40) translates by 30 and 40.
- Each page's existing content moves into a Form XObject carrying the page's own
  resources, and the page's content stream becomes `q <matrix> cm /Fm0 Do Q`. The old
  content is never parsed — it travels as an opaque block, which is why a content stream
  this crate could not interpret still transforms correctly.
- A rotation turns the CONTENT and swaps the page box. No `/Rotate` entry is written and
  an existing one is left alone, because the two are independent and a viewer applies
  both. A rotation that is not a multiple of 90 degrees is refused and nothing is
  applied. A staged page size replaces the box and wins over the rotation's swap.
- `set_process_pages` scopes the transform, and an EMPTY selection means EVERY page — the
  measured behaviour, and the opposite of the sentinel reading. A page outside the
  selection keeps its content stream untouched rather than being wrapped with an identity
  transform.
- Staging nothing still rewraps the selected pages with an identity transform, matching
  the reference implementation; the obvious test for the opposite would pass for the
  wrong reason.
- Transition types 1 to 16 write the `/Trans` style they name, with `/D` defaulting to one
  second. An unrecognised type writes NO `/Trans` at all — a declared divergence, since
  the reference implementation writes one with a valueless `/S`.
- Known divergence, cosmetic: negative zero never reaches the output. The reference
  implementation prints `-0` at 180 and 270 degrees but `0` at -90, the same
  transformation, so there is no single form to reproduce.
- **Content-stream text replacement.** `PdfContentEditor::replace_text` and its four
  overloads rewrite the text a page shows, replacing five methods that panicked and
  leaving `content_stream_authoring` with two markers — a staged content *move*, a
  different capability that shares the slug. New `src/internal/content_text_replace.rs`
  (the splice), `font_encode.rs` (characters back to a font's codes) and
  `content_replace_io.rs` (the document-level glue), plus a 23-case freeze-gate corpus.
- The rewrite is a SPLICE: every operator the edit does not touch comes out
  byte-identical. That dictated the input — the primitive walks `lexer` tokens, which
  keep their original bytes, not `content_stream` operations, which fold a literal
  `(text)` and a hex `<74657874>` into the same decoded bytes and so cannot be re-emitted
  without silently re-spelling every string in the stream.
- A match is the text drawn on ONE LINE. It may span several show operators, a `TJ`
  array's elements, a kern, a horizontal `Td` or a `Tm` that keeps the same `y`; only a
  change of vertical position ends it. Measured seven ways — the weaker reading "a
  positioning operator ends the match" passes six of those seven and is wrong.
- Text after the replacement is re-anchored with an absolute `Tm` at its own position plus
  the width the replacement gained or lost, from real glyph metrics. **Measured in the
  state the replacement is actually drawn in, which is a declared divergence**: the
  reference implementation measures in the state it had before the call, so when an
  overload changes the font or size its own output draws the trailing text under the
  replacement. Both figures are pinned in the corpus.
- `replace_text` is not a replace-all: it rewrites the first occurrence in the document
  and stops, leaving later pages alone. The page argument is one-based and 0 behaves as 1.
  The search is case sensitive. An empty replacement writes an empty operand; an empty
  search replaces the whole run.
- A replacement the page's font cannot represent is REFUSED — `false`, with the document
  untouched — rather than encoding what fits and mangling the rest, which would render as
  mojibake and report success. The same applies when a glyph's real width is unknown: the
  text extractor's 500-unit fallback is deliberately absent here, because that number
  becomes an absolute position rather than an estimate.
- Out of scope for v1: composite (Type0 / CID) fonts, and font substitution for a
  character the current font lacks. A `TextState` passed to the styled overloads
  contributes its size; a font change needs a resource the page already carries.
- **Document additional actions.** `PdfContentEditor::add_document_additional_action` and
  `remove_document_open_action` write the catalog's `/AA` (PDF 32000-1 §12.6.4.4) and
  `/OpenAction` (§12.3.2), replacing two methods that panicked. The six
  `PdfContentEditor::DOCUMENT_*` constants reach **two different catalog entries**:
  `DOCUMENT_OPEN` is `"DO"`, which is not an `/AA` key at all and replaces `/OpenAction`,
  while the other five are `/AA` events. An unrecognised event name is discarded in
  silence, with no entry written and nothing raised, which is what the canonical does.
  Order is honoured: setting an open action and then removing it leaves none, and removing
  then setting leaves the action.

### Fixed

#### Signatures

- **`get_revision` numbers the signatures.** It answered 1 for every signed field. Measured on the
  reference implementation, a signature's revision is its place among the document's signatures in
  the order they were made — by where each `/ByteRange` ends — so of two signatures the second is
  2; `%%EOF` sections the document had before it was signed do not count. An unsigned field or an
  absent name is 0. `get_signer_name` answering an empty string is faithful: the reference returns
  the same for its own signatures, since neither writes `/Name`.
- **A signed field shows its signature.** Every signature gave its widget no appearance stream, and
  a viewer draws a widget from its appearance, so a visible signature was an empty box on the
  page. A signature now draws, as measured on the reference implementation: `Digitally signed by
  '<subject>'`, the date, then the reason, location and contact that are not empty — in that
  order — in the font, size, colours and labels of the signature's `custom_appearance`. The
  subject is the certificate's, most specific attribute first (`E=…, CN=…, OU=…, O=…, C=…`), or the
  attributes `digital_subject_format` lists. An empty field signed in place is drawn at its own
  rectangle, `show_properties` off leaves the appearance empty, and a font family other than
  Arial, Helvetica, Courier (New) and Times (New Roman) refuses the signature. Declared: the text
  is drawn in the standard font the family stands for, so a character outside WinAnsiEncoding
  shows as `?`; a signature with no date shows no date line; leading scales with the size where
  the reference implementation keeps 12; and a quarter turn keeps the text inside a box that is
  not square, where the reference implementation's leaves it outside.
- **A signature's reason, location and contact survive in other readers.** They were written as
  UTF-8 bytes without a byte-order mark, which every other reader takes as PDFDocEncoding: "Grüße"
  read as "GrÃ¼ÃŸe". They are now text strings as the reference implementation writes them, and
  read back through the same decoder.
- **A signature field anywhere in the form is found.** A signature field under another field's
  `/Kids`, one inheriting `/FT /Sig` from its parent, or one listed by an indirect `/Fields`
  array was signed and then lost: `get_sign_names` and `get_blank_sign_names` did not list it,
  `verify_signature` answered false, `remove_signature` reported it missing,
  `remove_signatures` left it, and a save that rewrites the file did not refuse and so voided
  the signature. Every one of these now walks the whole field hierarchy, and names a field by
  its fully qualified name (`Parent.Sig`), the name `sign` takes. A field with child fields is
  refused as a signing target. Two divergences from the reference implementation are
  declared: it lists the partial name, then cannot verify or remove a nested signature by that
  name; and it refuses to sign a nested field at all.
- **`verify_signature` now reads `adbe.pkcs7.sha1` and `adbe.x509.rsa_sha1`.** It answered false
  for every valid signature in those forms — measured on the reference implementation's own
  output — because it read every signature as detached. It now checks the encapsulated SHA-1
  against the signed range, and verifies a PKCS#1 signature with the `/Cert` key. ECDSA
  signatures remain unverified (false).
- Saving to a writer after a refused signing now returns the refusal; it wrote the unsigned
  document.
- **RSA signing is about four hundred times faster.** Each modular product was reduced by binary
  long division, one bit at a time: an RSA-4096 signature took 5.5 s in an optimised build, 85 s
  in a debug one. Exponentiation is now Montgomery multiplication under a fixed window, and the
  private operation uses the key's CRT form (RFC 8017 §5.1.2): about 13 ms. The signature is
  byte-for-byte openssl's for the same key. The window multiplies on every step and selects its
  table entry and final subtraction under masks, so the private exponent does not steer the work
  at the level of the source; the compiled code has not been measured to be constant-time.
- A verification under a certificate whose RSA modulus is zero no longer hangs.
- **A second signature is now an incremental revision, and the first one stays valid.** The
  signer rewrote the whole document, which voided any earlier signature. Measured on the reference
  implementation: a second signature APPENDS — the input remains a byte prefix of the output, the
  earlier signature keeps its range and keeps verifying, the new one covers the whole file. The
  signer now appends one revision for every signature, first included, and never touches a byte
  already written. The reference implementation verifies the result as VALID for a second and a
  third signature over ours, and for ours over one of its own.
- **Signing a document with a form no longer throws the form away.** The signer replaced the
  catalogue's `/AcroForm` with a fresh dictionary holding only the signature field: a filled-in
  text field before signing, nothing but the signature after. In v1.26.11. The field now joins the
  existing `/Fields`, wherever `/AcroForm` and `/Fields` live, and `/SigFlags` gains its two bits
  without losing others. A negative control restoring the replacement fails both the form test and
  the second-signature test, since a second signature dropped the first from the form the same way.
- Signing an ENCRYPTED document now refuses with that reason: the new objects would be written in
  the clear.
- **`verify_signature` now verifies.** It was `has_signature && covers_whole` — no digest, no RSA,
  no CMS parsing — in v1.26.11 too. Measured: with ONE bit flipped inside the signed range
  (`12 Tf` → `12!Tf` in a content stream), the reference implementation and `openssl` both said
  invalid, and this crate said verified. It also called a valid earlier-revision signature
  unverified. It now parses the CMS, finds the signer's certificate by issuer and serial, checks the
  `messageDigest` attribute when signed attributes are present, and compares the full RSA PKCS#1
  v1.5 encoding; the byte range must start at 0, fit the file, and leave out exactly the `/Contents`
  string. Integrity, not trust: the certificate is not judged, and `covers_whole_document` stays a
  separate question. Both independent verifiers agree with it on every fixture, and each of seven
  wrong implementations named by the new `pkcs7_verify` anchor fails at least one test.
- **Removing one of several signatures now refuses, naming the survivors.** Measured once
  multiply-signed documents existed: removing either of two signatures rewrote the file and voided
  the other — on the reference implementation too, which reported it INVALID, silently. The choice
  was between refusing and removing incrementally, which keeps the survivor valid but leaves the
  removed signature in the file; refusal follows from the rest of the removal work. Removing ALL
  signatures together still works. `remove_usage_rights` on a signed document refuses for the same
  reason, since it rewrites.
- **Signing a document with an annotation no longer destroys it.** The signer rewrites the file
  and then located its `/Contents` and `/ByteRange` placeholders by searching the WHOLE output
  for the first match. Its own rewrite serialises every string as hex, so a text annotation's
  `/Contents (note)` became `/Contents <6E6F7465>` — found first. The 16 KB signature was then
  written over the annotation, overrunning every object after it, the signature dictionary
  included. Measured: cross-reference entries pointing into the signature's hex, no `/ByteRange`
  left in the file, and the reference implementation finding no signature at all. Annotations are
  common; the call succeeded; nothing said so. In v1.26.11.
- The placeholders are now found inside the signature dictionary, from the offset the signer
  itself recorded, and nowhere else. The file-wide search is removed rather than left unused, so
  it cannot be reached for again. A negative control restoring it fails exactly the annotation
  case.
- **An earlier note blamed multiple revisions, and was wrong.** Documents edited and saved by this
  crate, built by it, or compacted to one revision all sign cleanly and verify — measured against
  the reference implementation. The broken file had carried an annotation, which is what a
  six-input probe isolated.
- **Signing an already signed document** collided the same way — the earlier signature's
  placeholders were found first — and even with that fixed, a rewrite would have moved every byte
  of the earlier signature's range and voided it. For one commit it refused; it now APPENDS — see
  the entry above.
- **A failed signature is no longer silent.** The signer answered `None` when it could not sign,
  and the facade dropped it: the save wrote the UNSIGNED document as though nothing had happened.
  The failure is now held and returned by the save.
- New `signature_embed` anchor for the PDF side of signing — placeholders, byte range, and where
  to find them — which `pkcs7_sign` left to its callers and nothing had specified.
- **A signed document is refused, not silently invalidated.** A rewrite moves every byte, so a
  signature stops verifying. Measured: the reference implementation turns a VALID signature
  INVALID on ANY save — even an unchanged one — with no warning. Here a removal from a signed
  document refuses and names the field; an ADDITION still appends, which keeps the signature
  valid, so only an operation that can remove pays that price.

#### Forms

- **A radio group built with option rectangles is written as one widget per option.**
  `RadioButtonField::add_option_at` and `add` dropped each option's rectangle, and the group was
  written as ONE merged widget at the group's own empty rectangle — a group no viewer could click,
  its options present only as names. Measured on the reference implementation, the group is a field
  with `/Opt` and `/Kids`, and each option a widget at its own rectangle whose normal appearance has
  two states, `/Off` and the option's name, with `/AS` on the chosen one. That is what is written
  now: each button drawn as a circle, with a dot for the ON state, so the group paints in this
  crate's own rasteriser too. Read back by the reference, the group has its two options at their
  rectangles and its value. Saved and reopened, it is a family, and filling it moves the buttons'
  states as before. A new group is written `/Ff 49152`, as the reference writes it (see Changed —
  breaking, Forms).

- **A text field shows its new value.** Changing a text field's value wrote `/V` and left the
  appearance a viewer draws — so this crate's own renderer, a flattener, and any viewer that does
  not rebuild appearances went on showing the old text, or nothing for a field created with a
  value. A changed text field now gets a new normal appearance laid out as the reference
  implementation's is: the field's or the form's `/DA` font, size and colour, the form's `/DR`
  fonts, left, centred or right by the text's width, comb fields one character per cell, multiline
  fields broken at line breaks and wrapped at words. A field shown in several places — one value,
  several widgets — gets a new appearance in each, at the widget's own size and with the widget's
  own `/DA` and alignment where it has them. Two declared differences: an appearance the
  field already had is replaced, where the reference implementation draws the new text over the
  old; and a field with no alignment of its own takes the form's, as the standard says, where the
  reference implementation draws it at the left.
- **Saving a form no longer loses the form's resources, its calculation order or its text.**
  Every save that touched a form wrote a new form dictionary holding only `/Fields` and `/DA`:
  `/DR` — the fonts each field's appearance names — went, and with it `/CO`, `/SigFlags`, `/Q`
  and `/XFA`. Each field merged with its widget was also written under a NEW object number, so
  `/CO`, and anything else that named a field by number, pointed at an object no longer in the
  form. A field's name, tooltip and value were written as bare UTF-8 bytes, which every other
  reader shows as `GrÃ¼ÃŸe`, and read the same way, so a value another writer stored as UTF-16 came
  back garbled. As on the reference implementation: the form dictionary is the document's own
  with the new `/Fields`, every field read from the document keeps its number, and text is ASCII
  or UTF-16BE behind its byte-order mark — option labels and button captions included.
- **A field inside a family is reached by its full name.** `Form::get_by_name("Name.First")`
  found nothing — the model did not read child fields at all — and neither did
  `delete_by_name` or any `FormEditor` operation addressed to one. A family's child fields are
  now read; they are found and deleted by their full name (`Name.First`; the partial `First`
  names nothing, as on the reference implementation), an edited one is written back in place
  under its own object number, and a deleted one leaves its parent's `/Kids` and its widget the
  page. `full_name()` on a loaded field answered `""`, and on a field the caller named stayed `""`; it
  now follows the partial name as on the reference implementation — a root's full name is its
  partial name, a kid's is its parent's and its own, and renaming a family renames its
  children's. Declared
  divergence: `fields()` still lists the root fields, where the reference implementation's
  `Fields` lists terminal fields by full name — changing it would change a released signature.
- **`FormEditor`'s text settings now apply to a field loaded from a document.**
  `set_field_limit`, `set_field_comb_number` and the multiline setting answered `false` for
  every loaded field and changed nothing; on a text field they now write `/MaxLen` and the
  `/Ff` bits, on a root, a child field or a text family's parent alike (measured on the
  reference implementation). `add_list_item` and `del_list_item` now edit a loaded choice
  field's `/Opt` as the reference implementation's form editor does: an added item is a plain
  string, a deleted one matches a string or either element of an `[export display]` pair, and
  the field's value is left alone. The caption setting still applies only to a button the editor
  creates.
- **A form whose `/Fields` is an indirect array is read.** It read as empty, and since the save
  path did resolve it, the next form edit took every field for deleted.
- **Saving a form no longer damages a field with `/Kids`.** A radio-button group, or any field
  whose kids are child fields or widgets, was written back on every save that touched the form
  as a widget annotation with a zero rectangle: it was added to its page's annotations and given
  a new object number, so every kid's `/Parent` pointed at the old one — and a viewer resolving
  the value upward from a button read the stale value. A family whose parent had no `/FT` of its
  own was not read at all and the rewrite dropped it from the form. Now a family keeps its object
  number and is written as a field, not a widget; deleting it removes its widgets from the page;
  setting a button family's value moves the kids' `/AS`; a root the model cannot read is kept
  unchanged. A family also reads as the reference implementation reports it: its rectangle is
  the union of its widgets', its page is theirs, and `count` is its number of kids (it was 0).
  Declared divergence: a root with no `/FT` anywhere beneath it is kept but not listed.
- **The form writer duplicated every widget on every rewrite.** It re-emits each field as a new
  object and EXTENDED the page's `/Annots`, keeping the old widgets: adding one field to a
  two-field document left five widgets on the page, each old one drawing twice with its old value
  underneath. Found because a removed field stayed reachable through its page, so compaction
  rightly kept it. The superseded widgets now leave the pages; `/Kids` families are untouched,
  since the parser does not read them yet.
- **A form rewrite no longer drops what it never parsed.** Any change to a form rewrites ALL of
  it from the public model, and the model never read `/Opt` or `/MK` — so opening a document that
  held a choice field, touching the form at all, and saving LOST the options. The parser now keeps
  every entry it does not name and the writer emits them verbatim, the way the outline writer
  already carries an action it cannot describe; naming the two keys that were noticed would have
  left the next one to be found the same way.
- It stayed invisible because an incremental save leaves the pre-rewrite object in the file, so a
  text search for `/Opt` still found one. The regression test names the live OBJECT instead of
  counting occurrences, which is the only assertion that can see it. Found by the field-copy gate
  below, not by looking for it.

#### Annotations

- **XFDF reply types are words, and the reference implementation imports our XFDF again.** The
  export lowercased the stored `/RT` name, so every ordinary reply — and every markup annotation
  this crate creates, which stores the default `/RT /R` — was written `replyType="r"`. Measured: the
  reference implementation refuses a WHOLE XFDF file carrying that value, importing nothing. The
  import made the mirror mistake, turning `replyType="reply"` into `/RT /Reply`, a name ISO 32000
  does not define. Now `/R` exports as `reply` and `/Group` as `group`, and the import maps them
  back to `/R` and `/Group`; any other word imports the annotation without `/RT`.

- **An annotation read from a document reports its own properties.** `color()`, `modified()`,
  `flags()`, `border()`, `active_state()` and `page_index()` on a loaded annotation answered their
  defaults — no colour, no date, no flags, width 0, page 0 — whatever the file said. They now
  report `/C`, `/M`, `/F`, `/BS` or `/Border`, `/AS` and the page, as the reference implementation
  does, and an annotation nobody changed is saved with the entries it was read with, byte for
  byte. Two declared differences: a combination of flags (`/F 6`, Hidden and Print) reads as
  `Default`, because `AnnotationFlags` holds one flag at a time, and is written back unchanged; and
  an annotation with no `/C` reports the empty colour, where the reference implementation reports
  black. The `page_index()` documentation said 0-based; the value has always been the page number.
- **An annotation's text survives a save.** `/Contents`, `/NM`, and a markup annotation's author
  and subject — with the rich text, captions, overlay text, measurement labels and file
  descriptions besides — were written as bare UTF-8, and read back, correctly, as PDFDocEncoding:
  a comment "Grüße" came back from one save as `GrÃ¼ÃŸe`, in this crate and in every other reader.
  They are now written as the reference implementation writes them: PDFDocEncoding when the text
  fits it, UTF-16 otherwise. Bookmark titles, the document information dictionary, annotations and
  the form now all read text strings one way — through the PDFDocEncoding table, not as Latin-1
  or UTF-8 — so typographic quotes, dashes and the euro sign written by other tools read right.
- **Annotation text is decoded properly.** `/Contents` and `/NM` were read as if they
  were UTF-8; a PDF text string is UTF-16BE behind a byte-order mark, UTF-8 behind one,
  or PDFDocEncoded. Any annotation written by a producer using the UTF-16BE form came
  back as mojibake, and the mojibake reached every surface that reads annotation text.

#### Bookmarks and navigation

- **Bookmark XML keeps where a bookmark goes, and its colour.** `export_bookmarks_to_xml` wrote
  only the page and the fit name — `Page="6 XYZ"` — and dropped the destination's numbers, so a
  bookmark to a point on its page came back from `import_bookmarks_with_xml` pointing at the page's
  corner. Measured on the reference implementation, `Page` carries the numbers as the destination
  stores them: `"1 FitH 792"`, `"6 XYZ 72 420 0"`. The colour went wrong both ways: the export
  printed `Color="0 0 0"` for every bookmark, whatever its `/C` said and whether or not it had one,
  and the import read `Color` and dropped it. Now `Color` is the item's `/C`, absent when the item
  has none, as the reference writes it; the import writes it to the item's `/C`; and an outline
  rewritten by any bookmark change keeps the `/C` of the items it rewrites, which it silently
  dropped before. `Bookmark` still has no colour property — `TitleColor` is not part of this
  crate — so the colour travels only through the file and the XML.

- **Go-to actions lead to their page.** A `GoToAction` built from a page or an explicit
  destination wrote `/D (2 Fit)` — the destination's text form as a string, which a reader takes
  for the NAME of a destination (§12.3.2.3). There was no such name, so every link, form button
  and bookmark action made this way went nowhere; the reference implementation reads the file
  that way too. `/D` is now the destination array, its page a reference to the page object
  (§12.3.2.2): `[<page> /Fit]`, `[<page> /XYZ 10 700 2]`. A named destination is still written
  as its name.
- **A page deleted while a bookmark targets it no longer survives through the bookmark.** Measured,
  it did — and so does the reference implementation, whose bookmark then reports going to page 0
  while its bytes still name the deleted page. A new `reference_sever` foundation primitive nulls
  every remaining reference to a removed page before compaction: the bookmark STAYS and goes
  nowhere, which is what the canonical reports, and the page leaves. Holders are never deleted —
  that would be a second edit nobody asked for.
- The test that checked the open action's removal looked only at the final catalog, with a comment
  that an incremental update leaves the earlier bytes in place: it was looking past the leak on
  purpose. It now checks the whole file.

#### Content, stamps and pages

- **A resized replacement restyles the replacement only.** `replace_text_with_font_size`,
  `replace_text_styled` and `replace_text_on_page_styled` put the new font size before the whole
  show operator that held the match, so replacing `1,250.00` in
  `(Total due: 1,250.00 EUR, payable in 30 days)` drew the entire line at the new size. Measured
  on the reference implementation, the operator is split around the match and only the
  replacement is drawn in the new size; the text after it follows on from where the larger (or
  smaller) replacement ends. That is what is written now. A replacement without a new style still
  rewrites the operator in place, which draws the same thing.

- **A deleted stamp's form stayed registered in the page's `/Resources /XObject`** after its draw
  was removed — reachable, so compaction rightly kept it, text and all. A delete now unregisters a
  form no remaining content draws; a hidden stamp keeps its registration, since showing it again
  needs it.
- **A redaction now actually removes the text.** `RedactionAnnotation::redact` + save went
  through the incremental writer, which supersedes the old content stream and LEAVES ITS BYTES IN
  THE FILE. Measured: the saved document contained its entire source verbatim — both redacted
  words plainly present — at 789 bytes against a 592-byte source, with two `startxref` and two
  `%%EOF`.
- **No test could have caught it.** The suite asserted the redacted text was not *extractable*,
  and extraction follows the live cross-reference table, so the leftovers sat behind it. The
  test file's own header claimed a redaction "must genuinely REMOVE the underlying text (not
  merely cover it)" — a false statement, in a published crate, about the one function whose
  purpose is removal. It now asserts on the BYTES, that the file is one revision, and that the
  output does not contain its own source.
- The fix is a new `pdf_writer_full` foundation primitive: a complete rewrite — header, body,
  cross-reference table, trailer — from an object graph, carrying nothing of any previous file.
  Redaction flattens through it after applying, and **the flattening REFUSES** on a document
  whose objects live in object streams, because a rewrite from a graph that cannot see them would
  drop them. That refusal is propagated, not swallowed: a caller who asked for a redaction and
  cannot be given one has to hear it.
- The incremental writer stays, and the rule for choosing is one a reviewer can apply: appending
  is right for an operation that only ADDS; an operation that can REMOVE must rewrite. The same
  hole still sits under signature removal, annotation deletion and field removal, each of which
  can now be fixed by routing through the new writer.
- Measured against the reference implementation, which rewrites on EVERY save: object numbers are
  preserved including their gaps, so the table carries a subsection per contiguous run and
  `/Size` is the highest id plus one rather than the object count. Cross-reference entries are
  exactly 20 bytes with a two-byte line ending — a single newline makes 19-byte entries that a
  scanning reader forgives and a seeking one reads as garbage.
- Three of this primitive's own bugs were caught by its gate: a top-level stream hit the shared
  value serialiser, which rejects streams because the incremental writer frames them separately;
  and twice a test helper indexed a `from_utf8_lossy` string as though its indices were byte
  offsets. They are not, once the file contains invalid UTF-8 — and the header's binary comment
  line, which the specification wants and this writer emits, guarantees it does. The marker the
  anchor requires is what broke the naive indexing.

#### Removal and saving

- **Ten more removal paths now take their content out of the file**, each probed before it was
  fixed: outline deletion, named destinations, XMP metadata, page labels, images, stamps, the
  document's open action, a field's JavaScript action, and the bookmark editor's two deletes —
  plus a page deleted while something still targets it.
- **The probe had to be run twice, and the second run changed the diagnosis.** The first asked
  only whether the content was still in the bytes, and so could not tell "removed, but the bytes
  remain" from "never removed at all". Asked of the MODEL as well, three of the ten were the second
  kind:
  - `PdfBookmarkEditor::delete_bookmarks` and `delete_bookmarks_named` cleared the editor's own
    list and never touched the document — every bookmark survived. They now delete the document's.
  - `PageLabelCollection::remove_label` took the label out of the model and raised no flag, so the
    save saw a clean collection — while returning `true`.
  - `FormEditor::remove_field_action` cleared nothing a loaded field had: the model never parsed
    `/A`, and the verbatim carry added earlier the same day to stop a form rewrite dropping actions
    put the script straight back. **A regression from the previous commit**, unpushed when found.
    The canonical removes the activation action only and leaves `/AA` scripts; so does this.
- **Not fixed, recorded:** artifacts of a LOADED document are never read into the model, so they
  cannot be deleted through it — the probe's model control failed, which is the only way that was
  visible. A test pins the gap. And `XImageCollection::replace` does not trigger a rewrite: a
  replacement served by an append keeps a signature valid, and changing that is its own decision.
- **Deleting something now takes it out of the file.** Measured before this change: an
  annotation, a page, an embedded file and a form field, each deleted and saved, each still in
  the file — every save appended, so the removed objects sat behind the new cross-reference
  table. A save that follows a removal now ends in ONE rewrite by REACHABILITY, through a new
  `document_compact` foundation primitive: only objects the trailer reaches are written.
- **A rewrite alone would not have fixed it.** Measured on the reference implementation, which
  rewrites on every save: delete an annotation and the output still holds it, as an object with
  zero references. An object that loses its last reference stays in-use in the cross-reference
  table, so a rewrite that copies the table carries it over. Yesterday's redaction fix worked only
  because a redaction REPLACES a stream under the same id; `pdf_writer_full::flatten`, which
  copied the table, is gone, and redaction now uses the same end-of-save compaction.
- **`Document::info_mut()` edits were silently discarded.** Only `set_title` raised the document's
  dirty flag, so `set_author`, `remove`, `add` and every custom key changed the model and the file
  came back byte-identical — while the setters' own documentation pointed at `Document::set_<key>`
  conveniences that did not exist. The info model now tracks its changes, a removed key's value
  leaves the bytes, and a document without `/Info` gets one instead of raising
  `NoInfoForUpdate`, as the reference implementation does.
- **A test found to be blind, twice.** The first probe for the info leak reported nothing only
  because the edit had never reached the file — its control failed, which is what exposed the
  discard. And a persistence test searched plain text for a value this crate writes as
  octal-escaped UTF-16BE, and reported a stored author as missing. Absence checks now pair with a
  control and search every spelling a value can take.

#### Rendering

- **A page under `/Rotate 90` or `270` renders landscape, in proportion.** The raster took its size
  from the page box as stored, so a turned Letter page came out 1275 × 1650 at 150 dpi with its
  turned content squeezed sideways and stretched lengthways to fill it — a square drawn on it
  rendered as a tall rectangle. The renderer's specification already said the displayed page is
  landscape and its width takes the page's height; the raster is now sized that way, 1650 × 1275,
  and the content keeps its shape. Both `PngDevice` and `TiffDevice` render through it.
- **The raster covers a page of fractional size.** Each side was rounded to the nearest pixel, so a
  page whose size in pixels has a fraction below one half lost its last row or column; the
  specification asks for the size rounded UP, so that row is drawn. An exact size is unaffected —
  Letter is 1275 × 1650 at 150 dpi as before — but a page whose height is a fraction of a pixel
  over a whole number gains a row: A4 built from whole points (595 × 842) at 150 dpi is now
  1240 × 1755, not 1240 × 1754.

#### Encryption

- **An encrypted document opened with its password is decrypted in memory.**
  `open_with_password` checked the password and then built the document over the encrypted bytes:
  its text extracted as noise or not at all, its pages rendered blank, its fields and outlines
  read ciphertext. It now reads like a plain file, and still reports itself encrypted, with the
  file's permissions.
- **Saving it keeps its protection, and both of its passwords.** The saved file is encrypted under
  the source's security handler — the same `/Encrypt` dictionary, key and `/ID` — so it opens with
  the user password AND the owner password, whichever one opened it for editing. Re-encrypting with
  the one known password would have broken the other.
- **`decrypt` then save writes a readable file.** It removed `/Encrypt` from the trailer and left
  every string and stream encrypted: a file every reader opened and none could read. It is accepted
  after opening with either password, as on the reference, and the file keeps its `/ID`.
- **`PdfFileSecurity::change_password` keeps the file's permissions and cipher, and needs the
  owner password.** It re-encrypted under AES-128 with every permission allowed, so a print-only
  file came out unrestricted; and it accepted the user password, which opens the file but does not
  authorise changing its security. A password that is both the user's and the owner's is the
  owner's: the check runs the owner path alone.
- **`PdfFileInfo` answers for encrypted files.** `is_encrypted`, `password_type`,
  `has_open_password` and `has_edit_password` were constants — not encrypted, no password — and
  `with_file` on an encrypted file read it as plain. Each now reports the file, with the values the
  reference gives: a file with an empty user password has an owner password but needs none to open.
- **Text extraction reads a decrypted document a password change left a second handler in.** Its
  encryption check took any security-handler dictionary in the file for encryption; the reference
  leaves the superseded one behind when it changes a document's passwords, so that document,
  decrypted, was refused as still encrypted. The check now asks the trailer, as the standard says.
- **`/P` carries its reserved bits.** An encrypted file was written with the permission flags alone
  — `/P 4` for a print-only file — where the standard requires the reserved bits set and bits 1-2
  clear. It is now `/P -3900` for that file (`-60` under RC4-40, where bits 9-12 are reserved too
  and so read back as granted, as on the reference). The reference writes the same values except
  that it leaves bit 13 clear (`-7996`); this crate sets it, as the standard requires. Both read
  the other's files with the same permissions.

### Known issues

Found while writing the examples and not fixed in this release:

- **Text extraction runs separate Form XObjects together.** Text drawn by two XObjects on the
  same page — two stamps, say — can come out joined on one line, where the reference
  implementation lays each out by its position.
- **`FormEditor::set_field_alignment` does not redraw the field.** It writes the new `/Q`, but the
  field's appearance stream keeps the old alignment until the value is changed, so a viewer that
  does not rebuild appearances shows the text where it was.
- **A `DateField`'s value is not written.** The field is saved as a text field without `/V`.
- **Every markup annotation this crate creates carries `/RT /R`**, the reply type's default,
  though the entry only has a meaning next to an `/IRT`. Readers ignore it on an annotation that
  replies to nothing.

### Deprecated

- `PdfBookmarkEditor::extract_bookmarks_to_html` — use `export_bookmarks_to_html`.

## [1.26.11] — 2026-11-11

The first public release, so this entry describes the whole shipping surface rather
than a delta against a previous version; every later entry is a delta against this one.

### Added

- **Document model** — open, inspect and save PDFs. Saving preserves the original bytes
  and appends an incremental update (PDF 32000-1:2008 §7.5.6), so a load/save round-trip
  is byte-verbatim for the untouched part of the file.
- **Pages** — page collection, per-page geometry (`MediaBox` and friends), rotation,
  resources, page-level annotation and image access.
- **Creation** — a document built from nothing: `Document::new`, appended or inserted
  pages, and content authored onto them through `Page::paragraphs` (text fragments,
  tables, drawings), `TextBuilder`, `Page::artifacts`, annotations, form fields,
  bookmarks and attachments. `Page::add_image` places an image and draws it.
  `examples/12_create_features.rs` is the tour.
- **Annotations** — the markup, geometry, printer-mark and widget families, with the
  appearance, state and flag types they carry. Saving writes the entries §12.5.2 and
  §12.5.6 give an annotation: the colour and flags, the border with its style, dash and
  cloudy effect, the markup author, subject and opacity, and the entry that gives each
  type its shape — an ink annotation's `/InkList`, a line's `/L` and the rest of its
  Table 177, a polygon's `/Vertices`, a text-markup annotation's `/QuadPoints`, a free
  text annotation's required `/DA`, a file attachment's required `/FS`, the `/A` action a
  link or widget runs, and the `/MN` that tells five printer marks apart. §12.9's
  `/Measure` dictionary is written for the three annotations the format gives one — a
  line, a polygon and a polyline — including the per-axis `/NumberFormat` arrays, where
  Table 262's single `/D` carries a decimal format's precision and a fractional one's
  denominator. The two dates, `/M` (§12.5.2) and a markup annotation's `/CreationDate`
  (§12.5.6.2), are written only when the caller gave them, so no annotation is stamped
  with a time it was never told. An annotation
  loaded from a document keeps the entries this model does not name, so rewriting a page
  does not strip them. What is not written is an appearance stream: a viewer draws from
  the entries, which is why the ones that *declare* an appearance rather than contain it
  (a stamp's `/Name`, a note's icon, a check box's mark) are written and the streams are
  not.
- **Forms** — AcroForm field types (text, checkbox, radio, choice, list, combo, date,
  barcode, signature) plus the field-level appearance and characteristic types. A field
  is written as the merged field / widget object of §12.7.3.1, carrying the `/Ff` flags
  its type is defined by — DoNotSpellCheck among them, written for the `false` state
  because the flag is a negation, and only on an editable combo box as Table 230
  requires — a choice field's `/Opt` options and both entries §12.7.4.4 gives a
  selection, the `/V` a viewer displays and the `/I` indices it was chosen by, a text
  field's `/MaxLen` and comb cells, the `/MK` captions and check-box mark, `/DA`, `/BS`,
  the user-facing and export names and the action it runs. `FormEditor` configures a
  field by name — flags, limits, geometry, options, scripts, submit target, alignment —
  and `Form::flatten` drops the form structurally, removing the catalog's `/AcroForm`.
- **Facades** — the task-oriented layer: `PdfFileEditor`, `PdfFileSecurity`,
  `PdfFileSignature`, `FormEditor`, `PdfAnnotationEditor`, `PdfBookmarkEditor`,
  `PdfExtractor`, `PdfPageEditor`, `PdfFileInfo`, `PdfXmpMetadata`, `PdfFileStamp`,
  `PdfContentEditor`, `PdfConverter`.
- **Text** — `TextAbsorber` and `TextFragmentAbsorber` over a document or a single page,
  with the fragment, paragraph, segment-state and search-option types. A phrase search
  can be scoped to a rectangle or to the visible page; a search asked for as a regular
  expression refuses rather than answering a pattern with a literal match. Written text
  carries the font, size and fill colour, character and word spacing, horizontal
  scaling, invisibility, a stroked outline, the baseline shift of sub- and superscript,
  and underline / strike-out rules drawn at the position and thickness the Standard-14
  metrics state.
- **Rendering** — page-to-image through `PngDevice`, `JpegDevice`, `BmpDevice` and
  `TiffDevice` (single- and multi-page), plus `TextDevice`. TIFF output covers 1/4/8/24
  bpp with median-cut palette quantisation, and the palette generator is pluggable.
  The page engine covers fills and strokes with dash patterns, rectangular clipping,
  constant alpha, Form XObjects and the annotation appearance streams built on them,
  axial and radial shadings as both `sh` and pattern fills, tiling patterns, and images
  from JPEG, raw samples and inline `BI` / `ID` / `EI` data, honouring `/SMask` soft
  masks and `/Mask` stencils. What falls outside that is left unpainted rather than
  substituted: colour-key `/Mask` arrays, JBIG2 stencils, function-based and mesh
  shadings, uncoloured tiling patterns, soft-mask groups and non-Normal blend modes.
- **Text rendering** — embedded TrueType, the Standard-14 substitutes, composite Type0 /
  CID fonts with `/CIDToGIDMap` and `/W` metrics, and Type3 fonts whose glyph procedures
  execute like nested forms. CIDFontType0's CFF program is not rendered.
- **Font substitution** — *any* simple font with no embedded program paints. The
  `/BaseFont` name is mapped onto the nearest of the twelve resolvable Standard-14 faces
  by family, weight and slope, with the `/FontDescriptor` serif bit deciding a name that
  names no family, so a document's `/Arial` or `/Verdana` renders in a metric class
  rather than coming out blank. Platform fonts are probed first, then the bundled
  Liberation faces. Symbol and ZapfDingbats have no text-face substitute and are left
  unpainted rather than drawn with the wrong glyphs.
- **Encryption** — RC4-40, RC4-128, AES-128 and AES-256 (security-handler revisions 2, 3,
  4 and 6), read and write.
- **Signing** — PKCS#1, PKCS#7 and detached PKCS#7 signatures and DocMDP permissions.
  The signature dictionary carries the signer, the reason, the location, the contact and
  the time of signing taken from the signature object, with the `/Contents` placeholder
  sized from it; a PKCS#7 too long for that placeholder is refused rather than truncated
  into a signature that looks well-formed and fails to verify. A custom signature
  *appearance* is carried and not drawn — it is an appearance stream.
- **Metadata** — `DocumentInfo` typed accessors with custom-key add/remove/clear, and XMP
  read and written through `Metadata`.
- **Attachments** — a file embedded into the document's `/Names /EmbeddedFiles` with its
  description, MIME type, associated-file relationship and file system, and its bytes
  read back out through `PdfExtractor`, undoing a Flate, LZW, ASCII85 or ASCIIHex filter
  chain.
- **Drawing** — the graph and shape value types.
- **Image placement** — an absorber reporting where each image is drawn on a page, with
  its matrix, rectangle, rotation, effective resolution and compositing state.
- **Minimum supported Rust version: 1.86.** Proved by a CI job that builds and runs the
  suite against it, not asserted in metadata alone.
- **Robustness against untrusted input.** Every fixture PDF round-trips through
  open/save/reopen, including a second pass over the library's own output. A sweep of
  deliberately corrupted documents asserts the parser returns an error rather than
  aborting; the crate is built with `#![forbid(unsafe_code)]`, so a memory-safety defect
  cannot become undefined behaviour.
- **No dependencies.** `[dependencies]` and `[dev-dependencies]` are both empty. Every
  foundation primitive — inflate, LZW, CCITT, JBIG2, DCT, PNG/BMP/TIFF codecs, CFF and
  TrueType parsing, the rasteriser, the crypto stack — is authored from its specification
  rather than delegated to a crate.

### Notes on scope

The crate mirrors canonical API *names and shapes*; method casing follows Rust idiom
(`snake_case` methods, `PascalCase` types). Some operations ship their public surface
without being wired to the engine — those panic, naming the capability that would
unblock them, and each says so in its rustdoc. They never report a quiet success.

That set is not arbitrary. The README's scope note places every one of them, and says
which are work the crate intends to do rather than a boundary it has drawn — that note
is the single place those positions are kept, so this entry does not restate them.
Where a property is carried but not written, its rustdoc says so and says what
is missing — a second object the writer has no place for, a stage an encoder does not
have, an entry the format supersedes — and a test holds each of those notes down.
