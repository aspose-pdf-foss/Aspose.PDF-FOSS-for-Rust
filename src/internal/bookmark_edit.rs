//! Bookmark editing: a bookmark descriptor's page and display as an
//! outline destination, and an outline destination read back into the
//! descriptor's fields. Anchor: `bookmark_edit`.
//!
//! A destination travels through the outline model as its canonical
//! string, `"<page> <kind> <operands>"` — the form the outline writer
//! turns into `[page-ref /kind operands]`.

use super::text_appearance::num;

/// A descriptor's display: its kind name and the five operands it may
/// use (trap T3).
pub(crate) struct Display<'a> {
    pub kind: &'a str,
    pub left: i32,
    pub bottom: i32,
    pub right: i32,
    pub top: i32,
    pub zoom: i32,
}

/// The destination string for `page` (1-based) displayed as `display`.
///
/// The kind is compared exactly. `FitH` and `FitBH` measure `top` down
/// from the page's top edge, `box_top` — the crop box's upper y — while
/// `XYZ` takes it as given (T3). An unknown kind is `FitH`.
pub(crate) fn destination(page: i32, display: &Display, box_top: f64) -> String {
    let from_top = num(box_top - f64::from(display.top));
    match display.kind {
        "Fit" | "FitB" => format!("{page} {}", display.kind),
        "FitV" | "FitBV" => format!("{page} {} {}", display.kind, display.left),
        "FitR" => format!(
            "{page} FitR {} {} {} {}",
            display.left, display.bottom, display.right, display.top
        ),
        "XYZ" => format!("{page} XYZ {} {} {}", display.left, display.top, display.zoom),
        "FitBH" => format!("{page} FitBH {from_top}"),
        _ => format!("{page} FitH {from_top}"),
    }
}

/// A destination string read back: the page, the kind, and the
/// operands placed where the descriptor keeps them (T5).
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Target {
    pub page: i32,
    pub kind: String,
    pub left: i32,
    pub bottom: i32,
    pub right: i32,
    pub top: i32,
    pub zoom: i32,
}

/// Parse `"<page> <kind> <operands>"`. `None` when the string names no
/// page. A `null` operand reads as 0.
pub(crate) fn target(dest: &str) -> Option<Target> {
    let mut tokens = dest.split_whitespace();
    let page = tokens.next()?.parse::<i32>().ok()?;
    let kind = tokens.next().unwrap_or_default().to_string();
    let ops: Vec<i32> =
        tokens.map(|t| t.parse::<f64>().map(|v| v.round() as i32).unwrap_or(0)).collect();
    let op = |i: usize| ops.get(i).copied().unwrap_or(0);
    let mut t = Target { page, kind, ..Target::default() };
    match t.kind.as_str() {
        "XYZ" => (t.left, t.top, t.zoom) = (op(0), op(1), op(2)),
        "FitH" | "FitBH" => t.top = op(0),
        "FitV" | "FitBV" => t.left = op(0),
        "FitR" => (t.left, t.bottom, t.right, t.top) = (op(0), op(1), op(2), op(3)),
        _ => {}
    }
    Some(t)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn display(kind: &str) -> Display<'_> {
        Display { kind, left: 7, bottom: 2, right: 3, top: 40, zoom: 2 }
    }

    #[test]
    fn each_kind_takes_its_own_operands() {
        assert_eq!(destination(2, &display("XYZ"), 842.0), "2 XYZ 7 40 2");
        assert_eq!(destination(2, &display("FitH"), 842.0), "2 FitH 802");
        assert_eq!(destination(2, &display("FitBH"), 842.0), "2 FitBH 802");
        assert_eq!(destination(2, &display("FitV"), 842.0), "2 FitV 7");
        assert_eq!(destination(2, &display("FitR"), 842.0), "2 FitR 7 2 3 40");
        assert_eq!(destination(2, &display("Fit"), 842.0), "2 Fit");
        assert_eq!(destination(2, &display("fit"), 520.0), "2 FitH 480");
    }

    #[test]
    fn a_destination_reads_back_into_the_descriptor_fields() {
        let t = target("2 FitH 300").unwrap();
        assert_eq!((t.page, t.kind.as_str(), t.top, t.left), (2, "FitH", 300, 0));
        let t = target("1 XYZ 0 792 null").unwrap();
        assert_eq!((t.left, t.top, t.zoom), (0, 792, 0));
        assert_eq!(target("1 FitR 1 2 3 4").unwrap().bottom, 2);
        assert_eq!(target(""), None);
    }
}
