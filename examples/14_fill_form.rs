// Fill in a form that was saved earlier — the everyday form task: open
// the file, find each field by its name, give it a value, save.
//
//   usage: 14_fill_form <output-dir>
//
// Steps, each writing one file into <output-dir>:
//   1  blank_form.pdf   an application form built here and saved empty:
//                       text, multi-line text, check box, radio group and
//                       combo box
//   2  filled_form.pdf  that file reopened and filled field by field
//                       through `Form::get_by_name_mut`; the values are
//                       then read back from the saved file
//   3  edited_form.pdf  `FormEditor` adjusts fields of the loaded form by
//                       name: a length limit, one more choice in the
//                       combo box, a renamed field
//   4  family_form.pdf  a field family — "Name" with the child fields
//                       "First" and "Last" (§12.7.3.1) — filled by full
//                       name, "Name.First"; the input is a small form from
//                       the crate's test fixtures
//   5  flat_form.pdf    the filled form flattened: no field is
//                       interactive any more
//
// A text field whose value changes gets an appearance drawn for it, in
// its own font, size and alignment, so the value shows in any viewer and
// in this crate's own rasteriser (render a page with 07_render_png). The
// radio group built in step 1 is written as one widget per option, each
// drawn as a circle with an /Off state and one of its own; filling the
// group moves each widget to the state its value names, which is also
// what happens to a check box that has an appearance for that state.
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use aspose_pdf_foss::{
    CheckboxField, ChoiceField, ComboBoxField, Document, Error, Field, FontRepository, FormEditor,
    Page, Position, RadioButtonField, Rectangle, TextBoxField, TextFragment,
};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 2 {
        eprintln!("usage: 14_fill_form <output-dir>");
        return ExitCode::from(2);
    }
    match run(&PathBuf::from(&args[1])) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("14_fill_form: {e}");
            ExitCode::from(1)
        }
    }
}

fn run(dir: &Path) -> Result<(), Error> {
    std::fs::create_dir_all(dir)?;
    let out = |name: &str| dir.join(name);

    // ---- 1. an empty form -------------------------------------------
    blank_form()?.save_to(out("blank_form.pdf"))?;
    println!("1  wrote blank_form.pdf");

    // ---- 2. open it again and fill it by field name -----------------
    let mut doc = Document::open(out("blank_form.pdf"))?;
    let values = [
        ("applicant", "Ada Lovelace"),
        ("address", "12 St James's Square\nLondon"),
        ("newsletter", "Yes"),
        ("plan", "yearly"),
        ("country", "Norway"),
    ];
    for (name, value) in values {
        match doc.form_mut().get_by_name_mut(name) {
            Some(field) => field.set_value(value.into()),
            None => eprintln!("   no field named {name}"),
        }
    }
    doc.save_to(out("filled_form.pdf"))?;
    println!("2  wrote filled_form.pdf; read back from the file:");
    let back = Document::open(out("filled_form.pdf"))?;
    for (name, _) in values {
        if let Some(field) = back.form().get_by_name(name) {
            println!("     {name:<10} = {:?}", field.value());
        }
    }

    // ---- 3. adjust fields with FormEditor ---------------------------
    let mut editor = FormEditor::with_document_and_dest(
        Document::open(out("filled_form.pdf"))?,
        out("edited_form.pdf").to_string_lossy().into_owned(),
    );
    editor.set_field_limit("applicant", 40);
    editor.add_list_item("country", "Iceland");
    editor.rename_field("newsletter", "updates");
    editor.save()?;
    let edited = Document::open(out("edited_form.pdf"))?;
    println!(
        "3  wrote edited_form.pdf: \"newsletter\" is now \"updates\": {}, \"applicant\" kept its value {:?}",
        edited.form().has_field_by_name("updates"),
        edited.form().get_by_name("applicant").map(|f| f.value().to_string()).unwrap_or_default(),
    );

    // ---- 4. a field family, filled by full name ---------------------
    // "First" is a child of "Name", so its fully qualified name is
    // "Name.First" (§12.7.3.2) — the name it is found by.
    let family = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/acroform_io/form_kids.pdf");
    let mut doc = Document::open(&family)?;
    // `has_field_by_name` looks at the top-level fields only; asked to
    // search the children, the form looks inside families by full name.
    println!(
        "4  form_kids.pdf: \"Name.First\" among the top-level fields: {}; searching the children too: {}",
        doc.form().has_field_by_name("Name.First"),
        doc.form().has_field_searching_children("Name.First", true),
    );
    for (name, value) in [("Name.First", "Ada"), ("Name.Last", "Lovelace")] {
        if let Some(field) = doc.form_mut().get_by_name_mut(name) {
            field.set_value(value.into());
        }
    }
    doc.save_to(out("family_form.pdf"))?;
    let back = Document::open(out("family_form.pdf"))?;
    for name in ["Name.First", "Name.Last"] {
        if let Some(field) = back.form().get_by_name(name) {
            println!("     {name:<10} = {:?}", field.value());
        }
    }
    println!("   wrote family_form.pdf");

    // ---- 5. flatten -------------------------------------------------
    // Flattening removes the form: the catalog's /AcroForm goes, so no
    // field can be edited. The widgets stay on the page as plain
    // annotations, which is how a filled text field keeps showing its
    // value; nothing is burned into the page content.
    let mut doc = Document::open(out("filled_form.pdf"))?;
    doc.form_mut().flatten();
    doc.save_to(out("flat_form.pdf"))?;
    let flat = Document::open(out("flat_form.pdf"))?;
    println!("5  wrote flat_form.pdf: fields left: {}", flat.form().count());
    Ok(())
}

/// A one-page application form, saved before anything is filled in.
fn blank_form() -> Result<Document, Error> {
    let mut doc = Document::new();
    let page = doc.pages().add();
    label(&page, "Application", 64.0, 720.0, 18.0, "Helvetica-Bold");
    for (text, y) in [
        ("Applicant", 664.0),
        ("Address", 624.0),
        ("Newsletter", 554.0),
        ("Plan", 514.0),
        ("Country", 474.0),
    ] {
        label(&page, text, 64.0, y, 11.0, "Helvetica");
    }

    let mut applicant = TextBoxField::on_page(&page, Rectangle::new(160.0, 658.0, 460.0, 678.0, false));
    applicant.set_partial_name("applicant".into());

    let mut address = TextBoxField::on_page(&page, Rectangle::new(160.0, 578.0, 460.0, 638.0, false));
    address.set_partial_name("address".into());
    address.set_multiline(true);

    let mut newsletter = CheckboxField::on_page(&page, Rectangle::new(160.0, 550.0, 176.0, 566.0, false));
    newsletter.set_partial_name("newsletter".into());

    let mut plan = RadioButtonField::from_page(&page);
    plan.set_partial_name("plan".into());
    plan.add_option_at("monthly".into(), Rectangle::new(160.0, 510.0, 176.0, 526.0, false));
    plan.add_option_at("yearly".into(), Rectangle::new(260.0, 510.0, 276.0, 526.0, false));
    label(&page, "monthly", 182.0, 514.0, 10.0, "Helvetica");
    label(&page, "yearly", 282.0, 514.0, 10.0, "Helvetica");

    let mut country = ComboBoxField::on_page(&page, Rectangle::new(160.0, 468.0, 320.0, 488.0, false));
    country.set_partial_name("country".into());
    for option in ["United Kingdom", "Norway", "Japan"] {
        country.add_option(option.into());
    }

    doc.form_mut().add(Box::new(applicant));
    doc.form_mut().add(Box::new(address));
    doc.form_mut().add(Box::new(newsletter));
    doc.form_mut().add(Box::new(plan));
    doc.form_mut().add(Box::new(country));
    Ok(doc)
}

fn label(page: &Page, text: &str, x: f64, y: f64, size: f32, font: &str) {
    let mut fragment = TextFragment::with_text(text);
    fragment.text_state_mut().set_font_size(size);
    fragment.text_state_mut().set_font(FontRepository::find_font(font));
    fragment.set_position(Position::new(x, y));
    page.paragraphs().add(Box::new(fragment));
}
