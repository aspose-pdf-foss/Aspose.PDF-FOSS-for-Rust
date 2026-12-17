// Reshape the pages of an existing document — turn a page, refit the
// whole document to another paper size, shift content, and make it
// play as a slide show — without touching what is drawn on them.
//
//   usage: 18_page_transform <output-dir>
//
// Steps, each writing one file into <output-dir>:
//   1  letter.pdf       four US-Letter pages, each with a frame inset
//                       36 pt from the edge and its number
//   2  turned.pdf       `PdfPageEditor` rotation 90 on page 2 only: the
//                       content turns and the page becomes landscape
//   3  a4.pdf           every page refitted to A4 — zoomed to 90 % and
//                       centred both ways
//   4  shifted.pdf      page 3's content moved 72 pt right and 72 pt
//                       down
//   5  slides.pdf       a dissolve transition into every page, each
//                       shown for 3 seconds in a viewer's full-screen
//                       mode
//   6  flagged.pdf      the other way to turn a page: `Page::set_rotate`
//                       writes /Rotate and leaves the content and the
//                       page box alone; a viewer turns it when it
//                       displays it
//
// The editor stages its settings and `apply_changes` applies them all
// at once, as one transformation per page: the page's old content is
// kept whole and drawn through a single matrix (move, alignment, zoom,
// rotation), so nothing it draws needs to be understood. An empty
// `set_process_pages` list means every page. Render any page with
// 07_render_png to see the result.
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use aspose_pdf_foss::{
    Color, Document, DrawingRectangle, Error, FontRepository, Graph, GraphInfo, HorizontalAlignment,
    IFacade, ISaveableFacade, Page, PageSize, PdfPageEditor, Position, Rotation, Shape, TextFragment,
    VerticalAlignment,
};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 2 {
        eprintln!("usage: 18_page_transform <output-dir>");
        return ExitCode::from(2);
    }
    match run(&PathBuf::from(&args[1])) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("18_page_transform: {e}");
            ExitCode::from(1)
        }
    }
}

fn run(dir: &Path) -> Result<(), Error> {
    std::fs::create_dir_all(dir)?;
    let out = |name: &str| dir.join(name);

    // ---- 1. the source ---------------------------------------------
    letter().save_to(out("letter.pdf"))?;
    println!("1  wrote letter.pdf");
    report(&out("letter.pdf"))?;

    // ---- 2. turn one page --------------------------------------------
    let mut editor = PdfPageEditor::new();
    editor.bind_pdf(out("letter.pdf"))?;
    editor.set_process_pages(vec![2]);
    editor.set_rotation(90);
    editor.apply_changes();
    editor.save(out("turned.pdf"))?;
    println!("2  wrote turned.pdf: page 2 turned");
    report(&out("turned.pdf"))?;

    // ---- 3. refit everything to A4 -----------------------------------
    let mut editor = PdfPageEditor::new();
    editor.bind_pdf(out("letter.pdf"))?;
    editor.set_page_size(PageSize::a4());
    editor.set_zoom(0.9);
    editor.set_horizontal_alignment(HorizontalAlignment::Center);
    editor.set_vertical_alignment_type(VerticalAlignment::Center);
    editor.apply_changes();
    editor.save(out("a4.pdf"))?;
    println!("3  wrote a4.pdf: every page A4, content at 90 % and centred");
    report(&out("a4.pdf"))?;

    // ---- 4. shift one page's content ----------------------------------
    let mut editor = PdfPageEditor::new();
    editor.bind_pdf(out("letter.pdf"))?;
    editor.set_process_pages(vec![3]);
    editor.move_position(72.0, -72.0);
    editor.apply_changes();
    editor.save(out("shifted.pdf"))?;
    println!("4  wrote shifted.pdf: page 3's content 72 pt right and 72 pt down");

    // ---- 5. a slide show --------------------------------------------
    let mut editor = PdfPageEditor::new();
    editor.bind_pdf(out("letter.pdf"))?;
    editor.set_transition_type(PdfPageEditor::DISSOLVE);
    editor.set_transition_duration(1);
    editor.set_display_duration(3);
    editor.apply_changes();
    editor.save(out("slides.pdf"))?;
    println!("5  wrote slides.pdf: dissolve in, 3 seconds per page");

    // ---- 6. /Rotate instead -----------------------------------------
    let doc = Document::open(out("letter.pdf"))?;
    doc.pages().get(2)?.set_rotate(Rotation::On90);
    doc.save_to(out("flagged.pdf"))?;
    println!("6  wrote flagged.pdf: page 2 marked /Rotate 90, box and content unchanged");
    report(&out("flagged.pdf"))?;
    Ok(())
}

/// Four Letter pages, each framed 36 pt in from the edge and numbered,
/// so a turn, a zoom or a move shows at a glance.
fn letter() -> Document {
    let doc = Document::new();
    for number in 1..=4 {
        let page = doc.pages().add();
        let mut graph = Graph::new(540.0, 720.0);
        graph.set_left(36.0);
        graph.set_top(36.0);
        let mut frame = DrawingRectangle::new(0.0, 0.0, 540.0, 720.0);
        let mut info = GraphInfo::new();
        info.set_color(Color::from_argb_rgb(0, 90, 160));
        info.set_line_width(3.0);
        frame.set_graph_info(info);
        graph.add_shape(Box::new(frame));
        page.paragraphs().add(Box::new(graph));
        text(&page, &format!("Page {number}"), 72.0, 700.0, 36.0, "Helvetica-Bold");
        text(&page, "The top of the page is here.", 72.0, 660.0, 14.0, "Helvetica");
    }
    doc
}

/// Each page's size and /Rotate, as the editor reads them.
fn report(pdf: &Path) -> Result<(), Error> {
    let mut editor = PdfPageEditor::new();
    editor.bind_pdf(pdf)?;
    let pages: Vec<String> = (1..=editor.get_pages())
        .map(|n| {
            let size = editor.get_page_size(n);
            format!("{n}: {} x {} /Rotate {}", size.width(), size.height(), editor.get_page_rotation(n))
        })
        .collect();
    println!("     {}", pages.join("   "));
    Ok(())
}

fn text(page: &Page, text: &str, x: f64, y: f64, size: f32, font: &str) {
    let mut fragment = TextFragment::with_text(text);
    fragment.text_state_mut().set_font_size(size);
    fragment.text_state_mut().set_font(FontRepository::find_font(font));
    fragment.set_position(Position::new(x, y));
    page.paragraphs().add(Box::new(fragment));
}
