// Stamp a finished document and correct its text in place — headers,
// footers and page numbers added to every page, then managed as stamps,
// and a word or a figure replaced without rebuilding the page.
//
//   usage: 17_stamps_and_replace_text <output-dir>
//
// Steps, each writing one file into <output-dir>:
//   1  invoice.pdf     a three-page invoice, its status "DRAFT" on every
//                      page
//   2  stamped.pdf     `PdfFileStamp`: a header (stamp id 1), a footer
//                      (id 2) and "Page i of iii" in lower-case Roman
//                      numerals, top right (id 3), on every page
//   3  managed.pdf     `PdfContentEditor` on those stamps, by id: the
//                      footer hidden on page 1, the page number moved on
//                      page 2, the header deleted on page 3
//   4  shown.pdf       the hidden footer shown again
//   5  replaced.pdf    `replace_text`: "DRAFT" becomes "FINAL" — the
//                      FIRST occurrence only, so page 2 keeps its own;
//                      page 3's is replaced by page number — and the
//                      total is corrected, the new figure alone drawn
//                      at 14 pt in the middle of its line
//
// A stamp is a Form XObject the page draws, carrying its id as
// /StampId, so it can be found again: hidden (and shown), moved, or
// deleted. Replacing text rewrites the page's own show operators in the
// page's font; text after the replacement on the same line moves with it.
// The text printed after each step is what TextAbsorber reads in drawing
// order, so the three stamps, drawn last, come out at the end of each
// page and run together.
// Render any page with 07_render_png to see the result.
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use aspose_pdf_foss::{
    Document, Error, FontRepository, IFacade, ISaveableFacade, NumberingStyle, Page,
    PdfContentEditor, PdfFileStamp, Position, TextAbsorber, TextFragment,
};

const HEADER: i32 = 1;
const FOOTER: i32 = 2;
const PAGE_NUMBER: i32 = 3;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 2 {
        eprintln!("usage: 17_stamps_and_replace_text <output-dir>");
        return ExitCode::from(2);
    }
    match run(&PathBuf::from(&args[1])) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("17_stamps_and_replace_text: {e}");
            ExitCode::from(1)
        }
    }
}

fn run(dir: &Path) -> Result<(), Error> {
    std::fs::create_dir_all(dir)?;
    let out = |name: &str| dir.join(name);

    // ---- 1. the document ---------------------------------------------
    invoice().save_to(out("invoice.pdf"))?;
    println!("1  wrote invoice.pdf");

    // ---- 2. stamp every page -----------------------------------------
    // The stamp id in force when a stamp is added is the id it carries.
    let mut stamp = PdfFileStamp::new();
    stamp.bind_pdf(out("invoice.pdf"))?;
    stamp.set_stamp_id(HEADER);
    stamp.add_header("ACME Ltd - Accounts", 40.0);
    stamp.set_stamp_id(FOOTER);
    stamp.add_footer("Printed copy - not for payment", 40.0);
    stamp.set_stamp_id(PAGE_NUMBER);
    stamp.set_numbering_style(NumberingStyle::NumeralsRomanLowercase);
    stamp.add_page_number_at("Page # of iii", 470.0, 52.0);
    stamp.save(out("stamped.pdf"))?;
    println!("2  wrote stamped.pdf: header, footer and page numbers on each page");
    print_text(&out("stamped.pdf"))?;

    // ---- 3. manage the stamps by id ------------------------------------
    let mut editor = PdfContentEditor::new();
    editor.bind_pdf(out("stamped.pdf"))?;
    editor.hide_stamp_by_id(1, FOOTER);
    editor.move_stamp_by_id(2, PAGE_NUMBER, 470.0, 60.0);
    editor.delete_stamp_by_id(3, HEADER);
    editor.save(out("managed.pdf"))?;
    println!("3  wrote managed.pdf: footer hidden on page 1, number moved on page 2, header deleted on page 3");
    print_text(&out("managed.pdf"))?;

    // ---- 4. a hidden stamp can be shown again; a deleted one cannot ---
    let mut editor = PdfContentEditor::new();
    editor.bind_pdf(out("managed.pdf"))?;
    editor.show_stamp_by_id(1, FOOTER);
    editor.show_stamp_by_id(3, HEADER);
    editor.save(out("shown.pdf"))?;
    println!("4  wrote shown.pdf: the footer is back on page 1; the deleted header stays gone");
    print_text(&out("shown.pdf"))?;

    // ---- 5. replace text in place --------------------------------------
    let mut editor = PdfContentEditor::new();
    editor.bind_pdf(out("shown.pdf"))?;
    let status = editor.replace_text("DRAFT", "FINAL");
    let total = editor.replace_text_with_font_size("1,250.00", "1,320.00", 14);
    let page3 = editor.replace_text_on_page("DRAFT", 3, "FINAL");
    editor.save(out("replaced.pdf"))?;
    println!(
        "5  wrote replaced.pdf: status replaced {status}, total replaced {total}, page 3's status replaced {page3}"
    );
    print_text(&out("replaced.pdf"))?;
    Ok(())
}

/// Three pages, each with the invoice heading and its status; the total
/// is on page 1.
fn invoice() -> Document {
    let doc = Document::new();
    for number in 1..=3 {
        let page = doc.pages().add();
        text(&page, "Invoice 2026-117", 72.0, 700.0, 20.0, "Helvetica-Bold");
        text(&page, "Status: DRAFT (please check the figures)", 72.0, 670.0, 12.0, "Helvetica");
        match number {
            1 => text(&page, "Total due: 1,250.00 EUR, payable in 30 days", 72.0, 620.0, 12.0, "Helvetica"),
            2 => text(&page, "Itemised services", 72.0, 620.0, 12.0, "Helvetica"),
            _ => text(&page, "Terms and conditions", 72.0, 620.0, 12.0, "Helvetica"),
        }
    }
    doc
}

/// Print each page's text, one line per page.
fn print_text(pdf: &Path) -> Result<(), Error> {
    let doc = Document::open(pdf)?;
    for number in 1..=doc.pages().count() {
        let mut absorber = TextAbsorber::new();
        absorber.visit_page(&doc.pages().get(number)?)?;
        let line: Vec<&str> = absorber.text().lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        println!("     page {number}: {}", line.join(" | "));
    }
    Ok(())
}

fn text(page: &Page, text: &str, x: f64, y: f64, size: f32, font: &str) {
    let mut fragment = TextFragment::with_text(text);
    fragment.text_state_mut().set_font_size(size);
    fragment.text_state_mut().set_font(FontRepository::find_font(font));
    fragment.set_position(Position::new(x, y));
    page.paragraphs().add(Box::new(fragment));
}
