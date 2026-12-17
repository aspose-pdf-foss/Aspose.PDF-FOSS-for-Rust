//! `Aspose.Pdf.Forms.Form` — the document's interactive form
//! (AcroForm), per `capabilities/form.yaml`.
//!
//! Owns the document's form fields. Reached canonically via
//! `Document.Form`; the type has no public constructor. The .NET
//! collection infrastructure, the JSON / XFA-XML import-export
//! helpers, the field-appearance helpers, `DefaultResources`, and
//! the object-identity field operations are dropped (see
//! `targets/rust/drops.yaml`).

use crate::public::default_appearance::DefaultAppearance;
use crate::public::field::Field;
use crate::public::form_type::FormType;
use crate::public::page::Page;
use crate::public::rectangle::Rectangle;
use crate::public::xfa::XFA;

/// A staged field copy, applied at save.
///
/// `donor` holds the SOURCE FILE's bytes for an "outer" copy — the
/// facade reads the file, because the primitive does no I/O. `None`
/// means the source is a field in this document.
///
/// `new_name` is `None` for the outer family, which has NO rename:
/// the field arrives under the name it has in its own document.
#[derive(Debug, Clone)]
pub(crate) struct FieldCopy {
    pub donor: Option<Vec<u8>>,
    pub field_name: String,
    pub new_name: Option<String>,
    pub page_number: i32,
    /// The copy's new LOWER-LEFT CORNER, size carried from the source.
    /// `None` keeps the source's rectangle, stacking the copy on the
    /// source when they share a page.
    pub corner: Option<(f32, f32)>,
}


/// A document's interactive form (AcroForm).
pub struct Form {
    fields: Vec<Box<dyn Field>>,
    xfa: XFA,
    default_appearance: DefaultAppearance,
    form_type: FormType,
    auto_recalculate: bool,
    auto_restore_form: bool,
    ignore_needs_rendering: bool,
    remove_permission: bool,
    emulate_required_groups: bool,
    signatures_exist: bool,
    signatures_append_only: bool,
    /// Set when a field is added / removed, so `Document::save` knows
    /// to (re)write the catalog's `/AcroForm`.
    dirty: bool,
    /// Whether a field was REMOVED. The field's dictionary and its
    /// value stay in the file unless the save rewrites by
    /// reachability; measured.
    removed: bool,
    /// Pages whose shared widgets
    /// [`make_form_annotations_independent`](Self::make_form_annotations_independent)
    /// asked to promote, applied at save time.
    independent_pages: Vec<u64>,
    field_copies: Vec<FieldCopy>,
    /// Set by [`flatten`](Form::flatten): the save removes the catalog
    /// entry instead of writing a form with no fields.
    flattened: bool,
}

impl std::fmt::Debug for Form {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Form")
            .field("fields", &self.fields.len())
            .field("form_type", &self.form_type)
            .finish()
    }
}

impl Default for Form {
    /// An empty form. The canonical type has no public constructor;
    /// the canonical entry point is the document's form accessor, and
    /// this `Default` is the idiomatic Rust stand-in (mirroring the
    /// other AcroForm collection types).
    fn default() -> Self {
        Self {
            fields: Vec::new(),
            xfa: XFA::new(),
            default_appearance: DefaultAppearance::new(),
            form_type: FormType::Standard,
            auto_recalculate: true,
            auto_restore_form: false,
            ignore_needs_rendering: false,
            remove_permission: false,
            emulate_required_groups: false,
            signatures_exist: false,
            signatures_append_only: false,
            dirty: false,
            removed: false,
            flattened: false,
            independent_pages: Vec::new(),
            field_copies: Vec::new(),
        }
    }
}

impl Form {
    /// Add a field to the form.
    pub fn add(&mut self, field: Box<dyn Field>) {
        self.fields.push(field);
        self.dirty = true;
    }

    /// Add a field, hinting the page index it belongs to.
    pub fn add_at(&mut self, field: Box<dyn Field>, _page_number: i32) {
        self.fields.push(field);
        self.dirty = true;
    }

    /// Add a field under an explicit partial name and page index.
    pub fn add_named(&mut self, mut field: Box<dyn Field>, name: String, _page_number: i32) {
        field.set_partial_name(name);
        self.fields.push(field);
        self.dirty = true;
    }

    /// Remove the field with this name: a root field by its name, a
    /// field inside a family by its FULL name (`Name.First`). The
    /// partial name of a nested field names nothing — measured.
    pub fn delete_by_name(&mut self, name: &str) {
        let before = self.fields.len();
        self.fields.retain(|f| f.partial_name() != name);
        let nested = self.fields.len() == before && self.fields.iter_mut().any(|f| f.remove_child(name));
        if self.fields.len() != before || nested {
            self.removed = true;
        }
        self.dirty = true;
    }

    /// Append a field parsed from the document (does not mark the form
    /// dirty, so a verbatim resave keeps the original `/AcroForm`).
    pub(crate) fn add_loaded(&mut self, field: Box<dyn Field>) {
        self.fields.push(field);
    }

    /// Whether the form has been mutated since load.
    /// Whether a field was removed since load — see the field.
    pub(crate) fn has_removed(&self) -> bool {
        self.removed
    }

    /// Record a removal of something inside a field — its action — so
    /// the save compacts the superseded field object away.
    pub(crate) fn note_removal(&mut self) {
        self.dirty = true;
        self.removed = true;
    }

    pub(crate) fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Flatten the form: its fields stop being interactive.
    ///
    /// This is a **structural** flatten. Every field is dropped and the
    /// save removes the catalog's `/AcroForm`, which §12.7.2 makes the
    /// document's form — without it there is no form left. What it does
    /// NOT do is burn a field's value into the page content, because
    /// that means drawing an appearance and this crate generates none;
    /// a widget annotation already in the file therefore stays as a
    /// non-interactive annotation rather than becoming page marks.
    /// [`FlattenSettings`](crate::FlattenSettings) steers exactly the
    /// part that is missing, and says so.
    pub fn flatten(&mut self) {
        self.fields.clear();
        self.flattened = true;
        self.dirty = true;
    }

    /// Whether [`flatten`](Self::flatten) was called, which the save
    /// path reads to remove the catalog entry rather than write a form
    /// with no fields in it.
    pub(crate) fn is_flattened(&self) -> bool {
        self.flattened
    }

    /// Promote the widgets on `page` out of the multi-appearance fields
    /// they belong to, so each becomes a field of its own.
    ///
    /// A field that appears on several pages is a parent dictionary
    /// carrying `/Kids` and one widget per page (§12.7.3.1). This takes
    /// the widgets on `page` out of that arrangement: each keeps its
    /// own geometry and appearance, gains the parent's field entries,
    /// and gets a name of its own.
    ///
    /// Nothing happens until the document is saved, and nothing happens
    /// at all when the page carries no such widget — a field with a
    /// single appearance is already independent.
    ///
    /// **The names diverge from the reference implementation,
    /// deliberately.** It names every promoted field `<parent>0` with
    /// no uniqueness check, so promoting two widgets of one field
    /// produces two siblings called the same thing — which §12.7.3.1
    /// forbids, and which leaves a viewer resolving that name with two
    /// candidates. This takes `<parent>0`, then `<parent>1` and so on.
    pub fn make_form_annotations_independent(&mut self, page: &Page) {
        let number = page.number();
        if !self.independent_pages.contains(&number) {
            self.independent_pages.push(number);
        }
        self.dirty = true;
    }

    /// The pages whose widgets
    /// [`make_form_annotations_independent`](Self::make_form_annotations_independent)
    /// asked to promote, read by the save path.
    /// One staged field copy, applied at save.
    ///
    /// Staged rather than applied at the call because the members that
    /// request it return nothing, and the operation is a document
    /// transform over bytes that only exist at save time — the same
    /// arrangement `independent_pages` uses. A refusal therefore
    /// surfaces from the save rather than from the call, which is the
    /// one thing this costs.
    pub(crate) fn stage_field_copy(&mut self, copy: FieldCopy) {
        self.field_copies.push(copy);
        // WITHOUT THIS THE SAVE SHORT-CIRCUITS. `build_plain_save_bytes`
        // returns the original bytes untouched when no dirty flag is
        // set, so a staged copy that does not raise one is silently
        // dropped — which is exactly what happened until the gate
        // caught it.
        self.dirty = true;
    }

    pub(crate) fn field_copies(&self) -> &[FieldCopy] {
        &self.field_copies
    }

    pub(crate) fn independent_pages(&self) -> &[u64] {
        &self.independent_pages
    }

    /// Whether a ROOT field with this name exists. A field inside a
    /// family is not a root, so its full name answers false here —
    /// measured; [`has_field_searching_children`](Self::has_field_searching_children)
    /// looks inside families.
    pub fn has_field_by_name(&self, name: &str) -> bool {
        self.fields.iter().any(|f| f.partial_name() == name)
    }

    /// Whether a field with this name exists — among the roots, and,
    /// when `search_children` is set, inside families by FULL name.
    pub fn has_field_searching_children(&self, name: &str, search_children: bool) -> bool {
        self.has_field_by_name(name) || (search_children && self.get_by_name(name).is_some())
    }

    /// The number of fields.
    pub fn count(&self) -> usize {
        self.fields.len()
    }

    /// The field at a 0-based index.
    pub fn get(&self, index: usize) -> std::option::Option<&dyn Field> {
        self.fields.get(index).map(|b| b.as_ref())
    }

    /// The root field at a 0-based index, mutably — the canonical index
    /// indexer, for filling. Marks the form dirty.
    pub fn get_mut(&mut self, index: usize) -> std::option::Option<&mut dyn Field> {
        let field = self.fields.get_mut(index)?;
        self.dirty = true;
        Some(field.as_mut())
    }

    /// The field with this name: a root field by its name, a field
    /// inside a family by its FULL name (`Name.First`, §12.7.3.2).
    pub fn get_by_name(&self, name: &str) -> std::option::Option<&dyn Field> {
        fn nested<'a>(fields: Vec<&'a dyn Field>, name: &str) -> std::option::Option<&'a dyn Field> {
            fields.into_iter().find_map(|f| if f.full_name() == name { Some(f) } else { nested(f.child_fields(), name) })
        }
        self.fields
            .iter()
            .find(|f| f.partial_name() == name)
            .map(|b| b.as_ref())
            .or_else(|| nested(self.fields.iter().flat_map(|f| f.child_fields()).collect(), name))
    }

    /// The field with this name, mutably — the canonical name indexer
    /// used to FILL a form: `form.get_by_name_mut("Agree")` then
    /// `set_value("Yes")`. Named as [`get_by_name`](Self::get_by_name)
    /// names; marks the form dirty, since the change has to reach the
    /// file.
    pub fn get_by_name_mut(&mut self, name: &str) -> std::option::Option<&mut dyn Field> {
        fn nested<'a>(fields: Vec<&'a mut dyn Field>, name: &str) -> std::option::Option<&'a mut dyn Field> {
            for f in fields {
                if f.full_name() == name {
                    return Some(f);
                }
                if let Some(found) = nested(f.child_fields_mut(), name) {
                    return Some(found);
                }
            }
            None
        }
        self.get_by_name(name)?;
        self.dirty = true;
        match self.fields.iter().position(|f| f.partial_name() == name) {
            Some(i) => Some(self.fields[i].as_mut()),
            None => nested(self.fields.iter_mut().flat_map(|f| f.child_fields_mut()).collect(), name),
        }
    }

    /// All fields.
    pub fn fields(&self) -> &[Box<dyn Field>] {
        &self.fields
    }

    /// The fields whose rectangle intersects `rect`.
    pub fn get_fields_in_rect(&self, rect: Rectangle) -> Vec<&dyn Field> {
        self.fields
            .iter()
            .filter(|f| f.rect().is_intersect(&rect))
            .map(|b| b.as_ref())
            .collect()
    }

    /// The XFA form data.
    pub fn xfa(&self) -> &XFA {
        &self.xfa
    }

    /// Whether the document has XFA data.
    pub fn has_xfa(&self) -> bool {
        !self.xfa.field_names().is_empty()
    }

    /// Whether any field needs its appearance regenerated.
    pub fn needs_rendering(&self) -> bool {
        false
    }

    /// The default text appearance for the form.
    pub fn default_appearance(&self) -> &DefaultAppearance {
        &self.default_appearance
    }
    /// Set the default text appearance.
    pub fn set_default_appearance(&mut self, value: DefaultAppearance) {
        self.default_appearance = value;
    }

    /// The form type (standard / static / dynamic XFA).
    pub fn form_type(&self) -> FormType {
        self.form_type
    }
    /// Set the form type.
    pub fn set_form_type(&mut self, value: FormType) {
        self.form_type = value;
    }

    /// Whether calculated fields auto-recalculate.
    pub fn auto_recalculate(&self) -> bool {
        self.auto_recalculate
    }
    /// Set whether calculated fields auto-recalculate.
    pub fn set_auto_recalculate(&mut self, value: bool) {
        self.auto_recalculate = value;
    }

    /// Whether the form is auto-restored on load.
    pub fn auto_restore_form(&self) -> bool {
        self.auto_restore_form
    }
    /// Set whether the form is auto-restored on load.
    pub fn set_auto_restore_form(&mut self, value: bool) {
        self.auto_restore_form = value;
    }

    /// Whether the needs-rendering flag is ignored.
    pub fn ignore_needs_rendering(&self) -> bool {
        self.ignore_needs_rendering
    }
    /// Set whether the needs-rendering flag is ignored.
    pub fn set_ignore_needs_rendering(&mut self, value: bool) {
        self.ignore_needs_rendering = value;
    }

    /// Whether the form removal permission is granted.
    pub fn remove_permission(&self) -> bool {
        self.remove_permission
    }
    /// Set the form removal permission.
    pub fn set_remove_permission(&mut self, value: bool) {
        self.remove_permission = value;
    }

    /// Whether required radio groups are emulated.
    pub fn emulate_requierd_groups(&self) -> bool {
        self.emulate_required_groups
    }
    /// Set whether required radio groups are emulated.
    pub fn set_emulate_requierd_groups(&mut self, value: bool) {
        self.emulate_required_groups = value;
    }

    /// Whether the form contains signatures.
    pub fn signatures_exist(&self) -> bool {
        self.signatures_exist
    }
    /// Set whether the form contains signatures.
    pub fn set_signatures_exist(&mut self, value: bool) {
        self.signatures_exist = value;
    }

    /// Whether signatures are append-only.
    pub fn signatures_append_only(&self) -> bool {
        self.signatures_append_only
    }
    /// Set whether signatures are append-only.
    pub fn set_signatures_append_only(&mut self, value: bool) {
        self.signatures_append_only = value;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::public::annotation::Annotation;
    use crate::public::document::Document;
    use crate::public::text_box_field::TextBoxField;

    #[test]
    fn add_query_and_delete_fields() {
        let doc = Document::new();
        let mut form = Form::default();
        assert_eq!(form.count(), 0);
        assert_eq!(form.form_type(), FormType::Standard);
        assert!(form.auto_recalculate());

        let mut a = TextBoxField::new(&doc);
        a.set_partial_name("name".into());
        form.add(Box::new(a));
        form.add_named(Box::new(TextBoxField::new(&doc)), "addr".into(), 1);

        assert_eq!(form.count(), 2);
        assert!(form.has_field_by_name("name"));
        assert!(form.has_field_by_name("addr"));
        assert!(!form.has_field_by_name("missing"));
        assert_eq!(form.get(0).unwrap().partial_name(), "name");
        assert!(form.get_by_name("addr").is_some());
        assert_eq!(form.fields().len(), 2);

        form.delete_by_name("name");
        assert_eq!(form.count(), 1);
        assert_eq!(form.get(0).unwrap().partial_name(), "addr");
    }

    #[test]
    fn fields_in_rect_and_props() {
        let doc = Document::new();
        let mut form = Form::default();
        form.set_form_type(FormType::Dynamic);
        form.set_signatures_exist(true);
        assert_eq!(form.form_type(), FormType::Dynamic);
        assert!(form.signatures_exist());
        assert!(!form.has_xfa());
        assert!(!form.needs_rendering());

        let mut t = TextBoxField::new(&doc);
        t.set_rect(Rectangle::new(0.0, 0.0, 100.0, 100.0, false));
        form.add(Box::new(t));
        let hits = form.get_fields_in_rect(Rectangle::new(50.0, 50.0, 150.0, 150.0, false));
        assert_eq!(hits.len(), 1);
    }
}
