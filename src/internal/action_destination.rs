//! A go-to action's destination as written: the text form of an
//! explicit destination becomes the array, and the array's page
//! becomes a reference to the page object. Anchor: `action_destination`.
//!
//! The model carries an explicit destination as its text form,
//! `"<page> <kind> <operands>"`. Written into `/D` as a string that
//! text is a NAME (§12.3.2.3) — a link to nowhere (T1). [`array`] turns
//! it into `[index /kind operands]`, the integer form; a writer that
//! knows the page tree then calls [`resolve_all`], which replaces the
//! integer with the reference §12.3.2.2 asks of a local destination
//! (T2).

use super::objects::Value;
use super::pages_tree;
use super::pdf_writer_incremental::DirtyObject;

/// The destination kinds of Table 151.
const KINDS: [&str; 8] = ["XYZ", "Fit", "FitH", "FitV", "FitR", "FitB", "FitBH", "FitBV"];

/// The array for an explicit destination's text form, its page as the
/// 0-based index; `None` when `dest` is not that form — a named
/// destination, which stays a string.
pub(crate) fn array(dest: &str) -> Option<Value> {
    let mut tokens = dest.split_whitespace();
    let page: i64 = tokens.next()?.parse().ok()?;
    let kind = tokens.next()?;
    if page < 1 || !KINDS.contains(&kind) {
        return None;
    }
    let mut out = vec![Value::Integer(page - 1), Value::Name(kind.as_bytes().to_vec())];
    for t in tokens {
        out.push(match (t.parse::<i64>(), t.parse::<f64>()) {
            (Ok(n), _) => Value::Integer(n),
            (_, Ok(x)) => Value::Real(x),
            _ => Value::Null,
        });
    }
    Some(Value::Array(out))
}

/// In every go-to action reachable from `value`, replace an integer
/// page in `/D` with a reference to that page's object, where
/// `page_ref` knows it (0-based index in, object id out).
pub(crate) fn resolve(value: &mut Value, page_ref: &dyn Fn(usize) -> Option<u32>) {
    match value {
        Value::Dict(entries) => {
            let go_to = entries
                .iter()
                .any(|(k, v)| k.as_slice() == b"S" && matches!(v, Value::Name(n) if n == b"GoTo"));
            for (key, entry) in entries.iter_mut() {
                if go_to && key.as_slice() == b"D" {
                    if let Value::Array(items) = entry {
                        if let Some(Value::Integer(index)) = items.first() {
                            if let Some(id) = usize::try_from(*index).ok().and_then(page_ref) {
                                items[0] = Value::Ref { id, gen: 0 };
                            }
                        }
                    }
                    continue;
                }
                resolve(entry, page_ref);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|item| resolve(item, page_ref)),
        _ => {}
    }
}

/// [`resolve`] over every object about to be written to `bytes`.
pub(crate) fn resolve_all(bytes: &[u8], dirty: &mut [DirtyObject]) {
    let Ok(tree) = pages_tree::parse(bytes) else {
        return;
    };
    let page_ref = |index: usize| tree.leaves.get(index).map(|leaf| leaf.id);
    for object in dirty.iter_mut() {
        resolve(&mut object.value, &page_ref);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_form_becomes_the_array() {
        assert_eq!(
            array("3 XYZ 10 700 2"),
            Some(Value::Array(vec![
                Value::Integer(2),
                Value::Name(b"XYZ".to_vec()),
                Value::Integer(10),
                Value::Integer(700),
                Value::Integer(2),
            ]))
        );
        assert_eq!(array("chap1"), None, "a name stays a name");
        assert_eq!(array("0 Fit"), None);
        assert_eq!(array("2 Foo"), None);
    }

    #[test]
    fn only_a_go_to_action_s_page_is_resolved() {
        let action = |s: &[u8]| {
            Value::Dict(vec![
                (b"S".to_vec(), Value::Name(s.to_vec())),
                (b"D".to_vec(), array("2 Fit").unwrap()),
            ])
        };
        let mut annot = Value::Dict(vec![
            (b"A".to_vec(), action(b"GoTo")),
            (b"R".to_vec(), action(b"GoToR")),
        ]);
        resolve(&mut annot, &|i| Some(100 + i as u32));
        let Value::Dict(entries) = &annot else { unreachable!() };
        let first = |v: &Value| match v {
            Value::Dict(d) => match &d[1].1 {
                Value::Array(a) => a[0].clone(),
                _ => Value::Null,
            },
            _ => Value::Null,
        };
        assert_eq!(first(&entries[0].1), Value::Ref { id: 101, gen: 0 });
        assert_eq!(first(&entries[1].1), Value::Integer(1), "a remote go-to keeps its integer");
    }
}
