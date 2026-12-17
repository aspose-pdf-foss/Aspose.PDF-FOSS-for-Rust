// Give a document an outline, edit it, and move it to another copy —
// the bookmark panel a reader navigates by.
//
//   usage: 16_bookmarks <output-dir>
//
// Steps, each writing into <output-dir>:
//   1  report.pdf       a six-page report with no outline
//   2  bookmarked.pdf   bookmarks added with `PdfBookmarkEditor`: one per
//                       chapter by page number, and an "Appendix" built
//                       as a `Bookmark` with two children, one bold, one
//                       to a point on its page (XYZ); then read back
//   3  edited.pdf       a bookmark renamed and one deleted, by title
//   4  bookmarks.xml,   the outline exported as XML, then imported into
//      imported.pdf     the bare report — the same outline, no PDF
//                       copied
//   5  contents.html    the outline as an HTML page of links
//   6  per_page.pdf     `create_bookmarks`: one bookmark per page,
//                       "Page1" to "Page6"
//
// A bookmark is an outline item (§12.3.3): a title and a destination,
// with child items below it. Titles are matched exactly — case and
// spaces count — wherever the editor finds bookmarks by title.
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use aspose_pdf_foss::{
    Bookmark, Bookmarks, Document, Error, FontRepository, IFacade, ISaveableFacade, Page,
    PdfBookmarkEditor, Position, TextFragment,
};

const CHAPTERS: [(&str, i32); 3] = [("Introduction", 1), ("Methods", 3), ("Results", 5)];

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 2 {
        eprintln!("usage: 16_bookmarks <output-dir>");
        return ExitCode::from(2);
    }
    match run(&PathBuf::from(&args[1])) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("16_bookmarks: {e}");
            ExitCode::from(1)
        }
    }
}

fn run(dir: &Path) -> Result<(), Error> {
    std::fs::create_dir_all(dir)?;
    let out = |name: &str| dir.join(name);

    // ---- 1. a report without an outline -----------------------------
    report().save_to(out("report.pdf"))?;
    println!("1  wrote report.pdf (6 pages, no bookmarks)");

    // ---- 2. add bookmarks -------------------------------------------
    let mut editor = PdfBookmarkEditor::new();
    editor.bind_pdf(out("report.pdf"))?;
    let titles: Vec<&str> = CHAPTERS.iter().map(|(t, _)| *t).collect();
    let pages: Vec<i32> = CHAPTERS.iter().map(|(_, p)| *p).collect();
    editor.create_bookmark_of_pages(&titles, &pages);
    editor.create_bookmarks_from(appendix());
    editor.save(out("bookmarked.pdf"))?;
    println!("2  wrote bookmarked.pdf; its outline, read back from the file:");
    print_outline(&out("bookmarked.pdf"))?;

    // ---- 3. rename one, delete one ----------------------------------
    let mut editor = PdfBookmarkEditor::new();
    editor.bind_pdf(out("bookmarked.pdf"))?;
    editor.modify_bookmarks("Methods", "Method and materials");
    editor.delete_bookmarks_named("Results");
    editor.save(out("edited.pdf"))?;
    println!("3  wrote edited.pdf: \"Methods\" renamed, \"Results\" deleted");
    print_outline(&out("edited.pdf"))?;

    // ---- 4. export the outline as XML, import it elsewhere ----------
    let mut editor = PdfBookmarkEditor::new();
    editor.bind_pdf(out("edited.pdf"))?;
    editor.export_bookmarks_to_xml(out("bookmarks.xml"))?;
    let mut editor = PdfBookmarkEditor::new();
    editor.bind_pdf(out("report.pdf"))?;
    editor.import_bookmarks_with_xml(out("bookmarks.xml"))?;
    editor.save(out("imported.pdf"))?;
    println!("4  wrote bookmarks.xml and imported.pdf (the bare report plus that XML):");
    print_outline(&out("imported.pdf"))?;

    // ---- 5. the outline as HTML -------------------------------------
    // The HTML links to `<pdf name>#page=N`, so it belongs beside the
    // PDF it describes.
    PdfBookmarkEditor::new().export_bookmarks_to_html(out("imported.pdf"), out("contents.html"))?;
    let html = std::fs::read_to_string(out("contents.html"))?;
    println!("5  wrote contents.html: {} links", html.matches("<a ").count());

    // ---- 6. a bookmark for every page -------------------------------
    let mut editor = PdfBookmarkEditor::new();
    editor.bind_pdf(out("report.pdf"))?;
    editor.create_bookmarks();
    editor.save(out("per_page.pdf"))?;
    let mut back = PdfBookmarkEditor::new();
    back.bind_pdf(out("per_page.pdf"))?;
    let titles: Vec<String> = back.extract_bookmarks().iter().map(|b| b.title().to_string()).collect();
    println!("6  wrote per_page.pdf: {}", titles.join(", "));
    Ok(())
}

/// Six pages; chapters start on pages 1, 3 and 5, the appendix is 6.
fn report() -> Document {
    let doc = Document::new();
    let headings = ["1 Introduction", "", "2 Methods", "", "3 Results", "Appendix"];
    for (index, heading) in headings.iter().enumerate() {
        let page = doc.pages().add();
        if !heading.is_empty() {
            text(&page, heading, 72.0, 720.0, 20.0, "Helvetica-Bold");
        }
        text(&page, &format!("Page {}", index + 1), 290.0, 40.0, 10.0, "Helvetica");
        if index == 5 {
            text(&page, "A.1 Raw data", 72.0, 400.0, 14.0, "Helvetica-Bold");
        }
    }
    doc
}

/// "Appendix" on page 6, with two children: "Glossary", in bold, to
/// the top of the page, and "Raw data" to the point where its heading
/// is — XYZ keeps the left and top as given.
fn appendix() -> Bookmark {
    let mut appendix = Bookmark::new();
    appendix.set_title("Appendix");
    appendix.set_page_number(6);
    appendix.set_page_display("FitH");

    let mut glossary = Bookmark::new();
    glossary.set_title("Glossary");
    glossary.set_page_number(6);
    glossary.set_page_display("FitH");
    glossary.set_bold_flag(true);
    appendix.child_items_mut().add(glossary);

    let mut raw = Bookmark::new();
    raw.set_title("Raw data");
    raw.set_page_number(6);
    raw.set_page_display("XYZ");
    raw.set_page_display_left(72);
    raw.set_page_display_top(420);
    raw.set_italic_flag(true);
    appendix.child_items_mut().add(raw);
    appendix
}

/// Print a document's outline as a tree.
fn print_outline(pdf: &Path) -> Result<(), Error> {
    let mut editor = PdfBookmarkEditor::new();
    editor.bind_pdf(pdf)?;
    print_level(&editor.extract_bookmarks_with_children(true), 1);
    Ok(())
}

fn print_level(bookmarks: &Bookmarks, depth: usize) {
    for b in bookmarks.iter() {
        let mut style = Vec::new();
        if b.bold_flag() {
            style.push("bold");
        }
        if b.italic_flag() {
            style.push("italic");
        }
        let position = match b.page_display() {
            "XYZ" => format!("XYZ left {} top {}", b.page_display_left(), b.page_display_top()),
            other => other.to_string(),
        };
        println!(
            "     {:indent$}{:<22} page {} {position}{}",
            "",
            b.title(),
            b.page_number(),
            if style.is_empty() { String::new() } else { format!(" ({})", style.join(", ")) },
            indent = (depth - 1) * 2,
        );
        print_level(b.child_items(), depth + 1);
    }
}

fn text(page: &Page, text: &str, x: f64, y: f64, size: f32, font: &str) {
    let mut fragment = TextFragment::with_text(text);
    fragment.text_state_mut().set_font_size(size);
    fragment.text_state_mut().set_font(FontRepository::find_font(font));
    fragment.set_position(Position::new(x, y));
    page.paragraphs().add(Box::new(fragment));
}
