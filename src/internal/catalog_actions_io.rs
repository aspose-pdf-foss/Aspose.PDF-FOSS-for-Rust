//! Target-side helper: write the catalog's `/AA` document additional
//! actions (§12.6.4.4), set or remove its `/OpenAction` (§12.3.2).
//! Non-anchored (composes the trailer / xref / objects parsers + the
//! incremental writer).
//!
//! The public entry point takes an event name and a script, and the
//! event name chooses between TWO DIFFERENT CATALOG ENTRIES — which is
//! the thing worth knowing about this surface:
//!
//! | event | lands in |
//! |---|---|
//! | `WC` `WS` `DS` `WP` `DP` | `/AA << /<event> << /S /JavaScript /JS (…) >> >>` |
//! | `DO` | `/OpenAction << /S /JavaScript /JS (…) >>`, replacing whatever was there |
//! | anything else | nothing at all, silently |
//!
//! `DO` is not an `/AA` key — §12.6.4.4 defines no such event — and the
//! canonical implementation routes it to `/OpenAction` instead.
//! Measured: `AddDocumentAdditionalAction("DO", …)` on a document whose
//! open action was a `/GoTo` left `/AA` absent and replaced
//! `/OpenAction` with a JavaScript action.
//!
//! Every dictionary written here is DIRECT, not a reference, and no
//! action carries a `/Type` — measured against the canonical, which
//! writes `/AA<</WC<</S/JavaScript/JS(a\(\);)>>>>` straight into the
//! catalog.
//!
//! Operations are replayed IN CALL ORDER, because the order decides the
//! outcome: setting an open action and then removing it leaves none,
//! while removing and then setting leaves the action. Measured both
//! ways round.

use std::collections::HashMap;

use super::objects::{self, Value};
use super::pdf_writer_incremental::{self, DirtyObject};
use super::{trailer, xref};

/// The five event names §12.6.4.4 Table 200 defines for a document's
/// `/AA`: will-close, will-save, did-save, will-print, did-print.
pub(crate) const EVENT_NAMES: [&str; 5] = ["WC", "WS", "DS", "WP", "DP"];

/// The event name that means the catalog's `/OpenAction` rather than an
/// `/AA` entry.
pub(crate) const OPEN_EVENT: &str = "DO";

/// Whether `name` is one of the five keys the catalog's `/AA` accepts.
pub(crate) fn is_event_name(name: &str) -> bool {
    EVENT_NAMES.contains(&name)
}

/// One staged catalog edit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Op {
    /// Set `/AA`'s `event` key to a JavaScript action.
    Event { event: String, code: String },
    /// Replace `/OpenAction` with a JavaScript action.
    OpenJavaScript { code: String },
    /// Drop `/OpenAction`.
    RemoveOpenAction,
}

/// Classify an event name from the public entry point.
///
/// `None` for a name that is neither an `/AA` key nor [`OPEN_EVENT`] —
/// the caller then writes nothing, which is what the canonical does.
/// It accepts any string and silently produces no entry for one it does
/// not know: measured on "WillClose", "Open", "Nonsense" and the empty
/// string, each of which raised nothing and left the catalog alone.
pub(crate) fn op_for(event: &str, code: &str) -> Option<Op> {
    if event == OPEN_EVENT {
        Some(Op::OpenJavaScript { code: code.to_string() })
    } else if is_event_name(event) {
        Some(Op::Event { event: event.to_string(), code: code.to_string() })
    } else {
        None
    }
}

/// Replay `ops` against the document's catalog and append the result as
/// an incremental update.
///
/// Entries `ops` does not mention are preserved: an `/AA` event set in
/// an earlier session survives, and so does every other catalog key.
///
/// `None` when the document cannot be parsed far enough to find its
/// catalog, which leaves the caller's bytes untouched.
pub(crate) fn append(bytes: &[u8], ops: &[Op]) -> Option<Vec<u8>> {
    let tr = trailer::parse(bytes).ok()?;
    let objs = build_objs(bytes);
    let mut catalog = match objs.get(&tr.root_id)? {
        Value::Dict(d) => d.clone(),
        _ => return None,
    };

    for op in ops {
        match op {
            Op::RemoveOpenAction => {
                catalog.retain(|(k, _)| k.as_slice() != b"OpenAction");
            }
            Op::OpenJavaScript { code } => {
                set_entry(&mut catalog, b"OpenAction", javascript_action(code));
            }
            Op::Event { event, code } => {
                // Start from whatever /AA the file already carries so
                // events this call does not mention survive.
                let mut aa: Vec<(Vec<u8>, Value)> = match lookup(&catalog, b"AA") {
                    Some(Value::Dict(existing)) => existing.clone(),
                    _ => Vec::new(),
                };
                set_entry(&mut aa, event.as_bytes(), javascript_action(code));
                set_entry(&mut catalog, b"AA", Value::Dict(aa));
            }
        }
    }

    let dirty = [DirtyObject { id: tr.root_id, generation: 0, value: Value::Dict(catalog) }];
    pdf_writer_incremental::append_incremental(bytes, &dirty).ok()
}

// ---- helpers ---------------------------------------------------------

/// `<< /S /JavaScript /JS (code) >>` — no `/Type`, matching the
/// canonical.
fn javascript_action(code: &str) -> Value {
    Value::Dict(vec![
        (b"S".to_vec(), Value::Name(b"JavaScript".to_vec())),
        (b"JS".to_vec(), Value::String(code.as_bytes().to_vec())),
    ])
}

fn lookup<'a>(dict: &'a [(Vec<u8>, Value)], key: &[u8]) -> Option<&'a Value> {
    dict.iter().find(|(k, _)| k.as_slice() == key).map(|(_, v)| v)
}

/// Replace `key`'s value in place, or append it. In place matters: the
/// canonical writes `/AA`'s events in the order they were added, and a
/// re-set event keeps its position rather than moving to the end.
fn set_entry(dict: &mut Vec<(Vec<u8>, Value)>, key: &[u8], value: Value) {
    match dict.iter_mut().find(|(k, _)| k.as_slice() == key) {
        Some(slot) => slot.1 = value,
        None => dict.push((key.to_vec(), value)),
    }
}

fn build_objs(bytes: &[u8]) -> HashMap<u32, Value> {
    let mut objs = HashMap::new();
    if let Ok(table) = xref::parse(bytes) {
        for entry in &table.entries {
            if let xref::Entry::InUse { id, offset, .. } = *entry {
                if let Ok(o) = objects::parse_object(bytes, offset as usize) {
                    objs.insert(id, o.value);
                }
            }
        }
    }
    objs
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A one-page document whose catalog carries an `/OpenAction`, so
    /// removal is observable.
    fn base_pdf() -> Vec<u8> {
        let objs: [&str; 4] = [
            "<< /Type /Catalog /Pages 2 0 R /OpenAction [4 0 R /Fit] >>",
            "<< /Type /Pages /Kids [4 0 R] /Count 1 >>",
            "<< /Type /Outlines >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << >> >>",
        ];
        let mut out = String::from("%PDF-1.7\n");
        let mut offsets = Vec::new();
        for (i, body) in objs.iter().enumerate() {
            offsets.push(out.len());
            out.push_str(&format!("{} 0 obj\n{body}\nendobj\n", i + 1));
        }
        let xref_at = out.len();
        out.push_str(&format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1));
        for off in &offsets {
            out.push_str(&format!("{off:010} 00000 n \n"));
        }
        out.push_str(&format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_at}\n%%EOF\n",
            objs.len() + 1
        ));
        out.into_bytes()
    }

    /// The catalog of the LAST revision in `bytes`, read with the
    /// crate's own parsers rather than by scanning text.
    fn catalog_of(bytes: &[u8]) -> Vec<(Vec<u8>, Value)> {
        let tr = trailer::parse(bytes).expect("trailer");
        match build_objs(bytes).remove(&tr.root_id).expect("catalog") {
            Value::Dict(d) => d,
            other => panic!("catalog is not a dictionary: {other:?}"),
        }
    }

    fn aa_of(bytes: &[u8]) -> Vec<(Vec<u8>, Value)> {
        match lookup(&catalog_of(bytes), b"AA") {
            Some(Value::Dict(d)) => d.clone(),
            other => panic!("no /AA dictionary: {other:?}"),
        }
    }

    fn js_of(aa: &[(Vec<u8>, Value)], event: &[u8]) -> String {
        match lookup(aa, event) {
            Some(Value::Dict(action)) => {
                assert_eq!(
                    lookup(action, b"S"),
                    Some(&Value::Name(b"JavaScript".to_vec())),
                    "the action's /S must be /JavaScript"
                );
                assert!(lookup(action, b"Type").is_none(), "the canonical writes no /Type");
                match lookup(action, b"JS") {
                    Some(Value::String(s)) => String::from_utf8_lossy(s).into_owned(),
                    other => panic!("/JS is not a string: {other:?}"),
                }
            }
            other => panic!("no action for the event: {other:?}"),
        }
    }

    #[test]
    fn the_base_fixture_really_has_an_open_action() {
        // Without this the removal test below would pass vacuously.
        assert!(lookup(&catalog_of(&base_pdf()), b"OpenAction").is_some());
    }

    #[test]
    fn each_of_the_five_events_is_written_under_its_own_key() {
        for event in EVENT_NAMES {
            let ops = vec![Op::Event { event: event.to_string(), code: format!("run_{event}();") }];
            let out = append(&base_pdf(), &ops).expect("append");
            let aa = aa_of(&out);
            assert_eq!(aa.len(), 1, "{event}: exactly one entry");
            assert_eq!(js_of(&aa, event.as_bytes()), format!("run_{event}();"));
        }
    }

    #[test]
    fn an_unknown_event_writes_nothing_and_does_not_disturb_a_known_one() {
        // The classifier is what drops them; nothing unknown reaches
        // the writer at all.
        for bogus in ["WillClose", "Open", "Nonsense", "", "wc", "AA"] {
            assert!(op_for(bogus, "x();").is_none(), "{bogus} must classify as nothing");
        }
        let ops: Vec<Op> = ["WC", "WillClose", "Nonsense", ""]
            .iter()
            .filter_map(|e| op_for(e, "good();"))
            .collect();
        let out = append(&base_pdf(), &ops).expect("append");
        let aa = aa_of(&out);
        assert_eq!(aa.len(), 1, "only the known event survives: {aa:?}");
        assert_eq!(js_of(&aa, b"WC"), "good();");
    }

    #[test]
    fn only_unknown_events_leaves_the_catalog_without_an_aa() {
        let ops: Vec<Op> = ["WillPrint"].iter().filter_map(|e| op_for(e, "x();")).collect();
        assert!(ops.is_empty());
        let out = append(&base_pdf(), &ops).expect("append");
        assert!(
            lookup(&catalog_of(&out), b"AA").is_none(),
            "an /AA must not be created for an unknown event alone"
        );
    }

    #[test]
    fn events_keep_the_order_they_were_added_in() {
        let out = append(
            &base_pdf(),
            &[
                Op::Event { event: "WP".into(), code: "p();".into() },
                Op::Event { event: "WC".into(), code: "c();".into() },
            ],
        )
        .expect("append");
        let keys: Vec<Vec<u8>> = aa_of(&out).iter().map(|(k, _)| k.clone()).collect();
        assert_eq!(keys, vec![b"WP".to_vec(), b"WC".to_vec()]);
    }

    #[test]
    fn a_second_session_adds_to_the_existing_aa_rather_than_replacing_it() {
        let first = append(&base_pdf(), &[Op::Event { event: "WC".into(), code: "c();".into() }])
            .expect("first");
        let second = append(&first, &[Op::Event { event: "WP".into(), code: "p();".into() }])
            .expect("second");
        let aa = aa_of(&second);
        assert_eq!(aa.len(), 2, "both events present: {aa:?}");
        assert_eq!(js_of(&aa, b"WC"), "c();", "the earlier event survives");
        assert_eq!(js_of(&aa, b"WP"), "p();");
    }

    #[test]
    fn re_setting_an_event_replaces_its_script_and_keeps_its_place() {
        let first = append(
            &base_pdf(),
            &[
                Op::Event { event: "WC".into(), code: "old();".into() },
                Op::Event { event: "WP".into(), code: "p();".into() },
            ],
        )
        .expect("first");
        let second = append(&first, &[Op::Event { event: "WC".into(), code: "new();".into() }])
            .expect("second");
        let aa = aa_of(&second);
        assert_eq!(js_of(&aa, b"WC"), "new();");
        let keys: Vec<Vec<u8>> = aa.iter().map(|(k, _)| k.clone()).collect();
        assert_eq!(keys, vec![b"WC".to_vec(), b"WP".to_vec()], "WC stays first");
    }

    #[test]
    fn removing_the_open_action_drops_only_that_entry() {
        let out = append(&base_pdf(), &[Op::RemoveOpenAction]).expect("append");
        let catalog = catalog_of(&out);
        assert!(lookup(&catalog, b"OpenAction").is_none(), "/OpenAction is gone");
        assert!(lookup(&catalog, b"Pages").is_some(), "/Pages survives");
        assert!(lookup(&catalog, b"Type").is_some(), "/Type survives");
    }

    #[test]
    fn removal_and_an_action_compose_in_one_pass() {
        let out = append(
            &base_pdf(),
            &[Op::RemoveOpenAction, Op::Event { event: "DS".into(), code: "saved();".into() }],
        )
        .expect("append");
        let catalog = catalog_of(&out);
        assert!(lookup(&catalog, b"OpenAction").is_none());
        assert_eq!(js_of(&aa_of(&out), b"DS"), "saved();");
    }

    #[test]
    fn a_javascript_string_with_parentheses_survives_the_round_trip() {
        // A literal string's own delimiters have to be escaped on the
        // way out; the point of reading back with the real parser is
        // that this is checked rather than assumed.
        let code = "app.alert('a(b)c'); if (x) { y(); }";
        let out = append(&base_pdf(), &[Op::Event { event: "WS".into(), code: code.into() }])
            .expect("append");
        assert_eq!(js_of(&aa_of(&out), b"WS"), code);
    }

    /// `DO` is the trap: it is not an `/AA` key at all. It replaces the
    /// catalog's `/OpenAction`, and the base fixture's existing `/GoTo`
    /// open action is what proves the replacement happened.
    #[test]
    fn the_open_event_writes_open_action_and_not_aa() {
        let op = op_for(OPEN_EVENT, "opened();").expect("DO must classify");
        assert_eq!(op, Op::OpenJavaScript { code: "opened();".to_string() });
        let out = append(&base_pdf(), &[op]).expect("append");
        let catalog = catalog_of(&out);
        assert!(lookup(&catalog, b"AA").is_none(), "DO must not create an /AA");
        match lookup(&catalog, b"OpenAction") {
            Some(Value::Dict(action)) => {
                assert_eq!(lookup(action, b"S"), Some(&Value::Name(b"JavaScript".to_vec())));
                assert!(lookup(action, b"Type").is_none(), "no /Type");
                assert_eq!(
                    lookup(action, b"JS"),
                    Some(&Value::String(b"opened();".to_vec())),
                    "the /GoTo open action must have been replaced"
                );
            }
            other => panic!("/OpenAction is not a JavaScript action: {other:?}"),
        }
    }

    #[test]
    fn the_open_event_and_an_aa_event_reach_different_entries() {
        let out = append(
            &base_pdf(),
            &[
                Op::OpenJavaScript { code: "o();".into() },
                Op::Event { event: "WC".into(), code: "c();".into() },
            ],
        )
        .expect("append");
        assert_eq!(js_of(&aa_of(&out), b"WC"), "c();");
        assert!(lookup(&catalog_of(&out), b"OpenAction").is_some());
    }

    /// Order decides the outcome, measured both ways round against the
    /// canonical. A model that kept a removal as a flag rather than a
    /// step in the sequence would get one of these wrong.
    #[test]
    fn setting_then_removing_the_open_action_leaves_none() {
        let out = append(
            &base_pdf(),
            &[Op::OpenJavaScript { code: "o();".into() }, Op::RemoveOpenAction],
        )
        .expect("append");
        assert!(lookup(&catalog_of(&out), b"OpenAction").is_none());
    }

    #[test]
    fn removing_then_setting_the_open_action_leaves_the_action() {
        let out = append(
            &base_pdf(),
            &[Op::RemoveOpenAction, Op::OpenJavaScript { code: "o();".into() }],
        )
        .expect("append");
        match lookup(&catalog_of(&out), b"OpenAction") {
            Some(Value::Dict(a)) => {
                assert_eq!(lookup(a, b"JS"), Some(&Value::String(b"o();".to_vec())));
            }
            other => panic!("expected the action to survive: {other:?}"),
        }
    }

    #[test]
    fn the_open_event_twice_keeps_the_last_script() {
        let out = append(
            &base_pdf(),
            &[
                Op::OpenJavaScript { code: "first();".into() },
                Op::OpenJavaScript { code: "second();".into() },
            ],
        )
        .expect("append");
        match lookup(&catalog_of(&out), b"OpenAction") {
            Some(Value::Dict(a)) => {
                assert_eq!(lookup(a, b"JS"), Some(&Value::String(b"second();".to_vec())));
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn an_unparseable_document_is_left_alone() {
        assert!(append(b"not a pdf at all", &[Op::Event { event: "WC".into(), code: "x();".into() }])
            .is_none());
    }
}
