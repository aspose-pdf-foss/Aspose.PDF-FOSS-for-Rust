// Move review comments between documents — the round trip a review
// tool makes: export the annotations of a reviewed copy, bring them into
// another copy of the same document, tidy them up there.
//
//   usage: 15_annotation_exchange <output-dir>
//
// Steps, each writing into <output-dir>:
//   1  draft.pdf, reviewed.pdf   a two-page draft, and the same draft
//                                with a reviewer's comments on it: sticky
//                                notes, a square and a highlight
//   2  comments.xfdf             every annotation of reviewed.pdf as XFDF
//                                (ISO 19444-1), and notes.xfdf with only
//                                the sticky notes
//   3  from_xfdf.pdf             comments.xfdf imported into draft.pdf
//   4  from_pdf.pdf              the squares copied straight from
//                                reviewed.pdf into draft.pdf, no XFDF in
//                                between
//   5  from_fdf.pdf              an FDF file (§12.7.7) — the older,
//                                PDF-syntax exchange format — imported
//                                into draft.pdf
//   6  tidied.pdf                in from_xfdf.pdf, the reviewer renamed,
//                                one comment deleted, and the remaining
//                                notes extracted
//
// Every import APPENDS, so the target's own annotations survive. Pages
// are matched by number: XFDF and FDF count them from zero, so `page="0"`
// is page 1. An annotation carries the author as its title (`/T`), which
// is what `modify_annotations_author` renames.
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use aspose_pdf_foss::{
    Annotation, AnnotationType, Color, Document, Error, FontRepository, HighlightAnnotation,
    IFacade, ISaveableFacade, MarkupAnnotation, Page, PdfAnnotationEditor, Point, Position,
    Rectangle, SquareAnnotation, TextAnnotation, TextFragment, TextMarkupAnnotation,
};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 2 {
        eprintln!("usage: 15_annotation_exchange <output-dir>");
        return ExitCode::from(2);
    }
    match run(&PathBuf::from(&args[1])) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("15_annotation_exchange: {e}");
            ExitCode::from(1)
        }
    }
}

fn run(dir: &Path) -> Result<(), Error> {
    std::fs::create_dir_all(dir)?;
    let out = |name: &str| dir.join(name);
    let path = |name: &str| out(name).to_string_lossy().into_owned();

    // ---- 1. a draft, and a reviewed copy of it ----------------------
    draft().save_to(out("draft.pdf"))?;
    let reviewed = draft();
    review(&reviewed);
    reviewed.save_to(out("reviewed.pdf"))?;
    println!("1  wrote draft.pdf and reviewed.pdf");
    report("reviewed.pdf", &Document::open(out("reviewed.pdf"))?);

    // ---- 2. export the comments as XFDF -----------------------------
    let mut editor = PdfAnnotationEditor::new();
    editor.bind_pdf(out("reviewed.pdf"))?;
    editor.export_annotations_to_xfdf(File::create(out("comments.xfdf"))?);
    // Only the sticky notes, on pages 1 to 2: a type filter takes
    // annotation TYPES, and an empty list exports nothing.
    editor.export_annotations_xfdf_with_types(File::create(out("notes.xfdf"))?, 1, 2, &[AnnotationType::Text]);
    let xfdf = std::fs::read_to_string(out("comments.xfdf"))?;
    println!(
        "2  wrote comments.xfdf ({} bytes, {} annotations) and notes.xfdf ({} annotations)",
        xfdf.len(),
        elements(&xfdf),
        elements(&std::fs::read_to_string(out("notes.xfdf"))?)
    );

    // ---- 3. import the XFDF into the clean draft --------------------
    let mut editor = PdfAnnotationEditor::new();
    editor.bind_pdf(out("draft.pdf"))?;
    editor.import_annotations_from_xfdf(&path("comments.xfdf"));
    editor.save(out("from_xfdf.pdf"))?;
    println!("3  wrote from_xfdf.pdf");
    report("from_xfdf.pdf", &Document::open(out("from_xfdf.pdf"))?);

    // ---- 4. copy annotations from one PDF into another --------------
    let mut editor = PdfAnnotationEditor::new();
    editor.bind_pdf(out("draft.pdf"))?;
    editor.import_annotations_with_types(&[&path("reviewed.pdf")], &[AnnotationType::Square]);
    editor.save(out("from_pdf.pdf"))?;
    println!("4  wrote from_pdf.pdf: the squares only");
    report("from_pdf.pdf", &Document::open(out("from_pdf.pdf"))?);

    // ---- 5. import an FDF -------------------------------------------
    std::fs::write(out("comments.fdf"), FDF)?;
    let mut editor = PdfAnnotationEditor::new();
    editor.bind_pdf(out("draft.pdf"))?;
    editor.import_annotations_from_fdf(&path("comments.fdf"));
    editor.save(out("from_fdf.pdf"))?;
    println!("5  wrote comments.fdf and from_fdf.pdf");
    report("from_fdf.pdf", &Document::open(out("from_fdf.pdf"))?);

    // ---- 6. tidy the imported comments ------------------------------
    let mut editor = PdfAnnotationEditor::new();
    editor.bind_pdf(out("from_xfdf.pdf"))?;
    editor.modify_annotations_author(1, 2, "Reviewer A", "Editorial board");
    editor.delete_annotation("square-1");
    let notes = editor.extract_annotations_with_types(1, 2, &[AnnotationType::Text]);
    editor.save(out("tidied.pdf"))?;
    println!("6  wrote tidied.pdf: author renamed, square-1 deleted; the notes, extracted:");
    for note in &notes {
        println!("     {:<8} {:?}", note.name(), note.contents());
    }
    report("tidied.pdf", &Document::open(out("tidied.pdf"))?);
    // The author is the XFDF `title` attribute, so a fresh export shows it.
    let mut editor = PdfAnnotationEditor::new();
    editor.bind_pdf(out("tidied.pdf"))?;
    let mut exported = Vec::new();
    editor.export_annotations_to_xfdf(&mut exported);
    let exported = String::from_utf8_lossy(&exported);
    let mut authors: Vec<&str> = exported.split("title=\"").skip(1).filter_map(|r| r.split('"').next()).collect();
    authors.dedup();
    println!("   authors now: {authors:?}");
    Ok(())
}

/// A two-page draft with a heading and a paragraph on each page.
fn draft() -> Document {
    let doc = Document::new();
    for (heading, body) in [
        ("1. Scope", "This proposal covers the first release of the reporting service."),
        ("2. Schedule", "Work starts in January; the first delivery is due in March."),
    ] {
        let page = doc.pages().add();
        text(&page, heading, 72.0, 720.0, 18.0, "Helvetica-Bold");
        text(&page, body, 72.0, 690.0, 12.0, "Helvetica");
    }
    doc
}

/// What a reviewer adds: a sticky note on each page, a square round the
/// heading of page 1 and a highlight over the sentence on page 2. Each
/// has a name (`/NM`) so it can be found again, and an author.
fn review(doc: &Document) {
    let pages = doc.pages();
    let (first, second) = (pages.get(1).unwrap(), pages.get(2).unwrap());

    let mut note = TextAnnotation::on_page(&first, Rectangle::new(500.0, 700.0, 520.0, 720.0, false));
    note.set_name("note-1".into());
    note.set_title("Reviewer A".into());
    note.set_contents("Name the service explicitly.".into());
    first.annotations().add(Box::new(note));

    let mut square = SquareAnnotation::on_page(&first, Rectangle::new(66.0, 712.0, 170.0, 740.0, false));
    square.set_name("square-1".into());
    square.set_title("Reviewer A".into());
    square.set_contents("Renumber the sections.".into());
    square.set_color(Color::from_argb_rgb(200, 40, 40));
    first.annotations().add(Box::new(square));

    let mut note = TextAnnotation::on_page(&second, Rectangle::new(500.0, 700.0, 520.0, 720.0, false));
    note.set_name("note-2".into());
    note.set_title("Reviewer A".into());
    note.set_contents("March is too early.".into());
    second.annotations().add(Box::new(note));

    let mut highlight = HighlightAnnotation::on_page(&second, Rectangle::new(72.0, 686.0, 420.0, 702.0, false));
    highlight.set_name("highlight-2".into());
    highlight.set_title("Reviewer B".into());
    highlight.set_color(Color::from_argb_rgb(255, 230, 0));
    highlight.set_quad_points(vec![
        Point::new(72.0, 702.0),
        Point::new(420.0, 702.0),
        Point::new(72.0, 686.0),
        Point::new(420.0, 686.0),
    ]);
    second.annotations().add(Box::new(highlight));
}

/// An FDF holding one annotation per page. `/Page` counts from zero.
const FDF: &[u8] = b"%FDF-1.2
1 0 obj
<< /FDF << /Annots [2 0 R 3 0 R] >> >>
endobj
2 0 obj
<< /Type /Annot /Subtype /Text /Page 0 /Rect [540 700 560 720] /NM (fdf-1) /T (Reviewer C) /Contents (Add a summary.) >>
endobj
3 0 obj
<< /Type /Annot /Subtype /Square /Page 1 /Rect [66 660 300 680] /NM (fdf-2) /T (Reviewer C) /C [0 0.4 0.8] >>
endobj
trailer
<< /Root 1 0 R >>
%%EOF
";

/// Print each page's annotations: type and name.
fn report(file: &str, doc: &Document) {
    for number in 1..=doc.pages().count() {
        let page = doc.pages().get(number).unwrap();
        let annotations = page.annotations();
        let list: Vec<String> = (0..annotations.count())
            .filter_map(|i| annotations.get(i).ok().map(|a| format!("{:?} {}", a.annotation_type(), a.name())))
            .collect();
        println!("     {file} page {number}: {}", if list.is_empty() { "none".into() } else { list.join(", ") });
    }
}

/// How many annotation elements an XFDF holds.
fn elements(xfdf: &str) -> usize {
    xfdf.split("<annots>").nth(1).map_or(0, |a| a.matches(" page=\"").count())
}

fn text(page: &Page, text: &str, x: f64, y: f64, size: f32, font: &str) {
    let mut fragment = TextFragment::with_text(text);
    fragment.text_state_mut().set_font_size(size);
    fragment.text_state_mut().set_font(FontRepository::find_font(font));
    fragment.set_position(Position::new(x, y));
    page.paragraphs().add(Box::new(fragment));
}
