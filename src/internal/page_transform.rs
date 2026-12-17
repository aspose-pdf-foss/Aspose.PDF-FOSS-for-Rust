//! Staged page transformation — `Feedstock/PDF/Spec/page_transform.yaml`
//! merged with `Feedstock/PDF/Spec/targets/rust/page_transform.yaml`.
//! Strategy lock: from_scratch, std-only.
//!
//! A page editor stages a move, a zoom, a rotation, a page size and an
//! alignment; this composes them into ONE transformation. The page's
//! original content becomes a Form XObject and the page gets a new
//! content stream that draws it through a single matrix.
//!
//! THE OLD CONTENT IS NEVER READ. It is referenced, not parsed, so a
//! content stream this crate could not interpret transforms correctly
//! anyway — which is the opposite of
//! [`content_text_replace`](super::content_text_replace), which has to
//! understand every operator it crosses.
//!
//! THE COMPOSITION, and the order is load-bearing:
//!
//! ```text
//! M = T(move) . T(align) . S(zoom) . R(rotation)
//! ```
//!
//! * `R` carries its own translation, bringing the rotated content
//!   back into the positive quadrant.
//! * `S` scales `R` ENTIRELY, translation included. Rotation 90 alone
//!   is `0 -1 1 0 0 300`; with a zoom of 2 it is `0 -2 2 0 0 600`.
//!   Scaling only a, b, c, d leaves the content off the page.
//! * The alignment is computed from the ROTATED AND SCALED extent.
//! * The move is added to `(e, f)` last and is NOT scaled.
//!
//! A staged page size REPLACES the box and wins over the rotation's
//! swap: rotating 90 degrees with A4 staged leaves the box portrait.

use std::fmt;

/// Where the content sits horizontally when the box is wider than it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Horizontal {
    /// The measured default.
    #[default]
    Left,
    Centre,
    Right,
}

/// Where the content sits vertically when the box is taller than it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Vertical {
    /// The measured default.
    #[default]
    Bottom,
    Centre,
    Top,
}

/// Everything a page editor stages.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Settings {
    pub move_by: (f64, f64),
    pub zoom: f64,
    /// Degrees. Must be a multiple of 90; negatives are accepted and
    /// `-90` is `270`.
    pub rotation: i32,
    /// A new page box as (width, height), or `None` to keep the
    /// page's own.
    pub page_size: Option<(f64, f64)>,
    pub horizontal: Horizontal,
    pub vertical: Vertical,
    /// Seconds. `None` writes no `/Dur`.
    pub display_duration: Option<i32>,
    /// `1..=16`; anything else writes no `/Trans` at all, which is a
    /// declared divergence — the canonical writes one with a
    /// valueless `/S`.
    pub transition_type: Option<i32>,
    /// Seconds. `None` with a recognised type still writes `/D 1`,
    /// which is the measured default and not an artefact.
    pub transition_duration: Option<i32>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            move_by: (0.0, 0.0),
            zoom: 1.0,
            rotation: 0,
            page_size: None,
            horizontal: Horizontal::Left,
            vertical: Vertical::Bottom,
            display_duration: None,
            transition_type: None,
            transition_duration: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Error {
    /// A rotation that is not a multiple of 90, which the canonical
    /// refuses with an error rather than rounding or ignoring.
    RotationNotRightAngle(i32),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::RotationNotRightAngle(d) => write!(
                f,
                "page_transform: rotation must be a multiple of 90 degrees, got {d}"
            ),
        }
    }
}

impl std::error::Error for Error {}

/// One `/Trans` entry value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TransValue {
    Name(&'static str),
    Int(i32),
}

/// What the page becomes.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Applied {
    /// The page's new content stream: `q <matrix> cm /<name> Do Q`.
    pub content: Vec<u8>,
    /// The Form XObject's `/BBox` — the page's ORIGINAL box.
    pub bbox: [f64; 4],
    /// The page's `/MediaBox`, which a rotation swaps and a staged
    /// page size replaces.
    pub media_box: [f64; 4],
    /// `/Trans`, in the order the entries are written.
    pub transition: Option<Vec<(&'static str, TransValue)>>,
    /// `/Dur`.
    pub duration: Option<i32>,
}

/// Compose the staged settings into one transformation.
///
/// `page_box` is the page's current box as `[llx, lly, urx, ury]`, and
/// `name` the resource name the caller will register the Form XObject
/// under.
pub(crate) fn apply(
    page_box: [f64; 4],
    settings: &Settings,
    name: &str,
) -> Result<Applied, Error> {
    let width = page_box[2] - page_box[0];
    let height = page_box[3] - page_box[1];

    let (rotation, swapped) = rotation_matrix(settings.rotation, width, height)?;

    // The zoom multiplies the rotation matrix WHOLE — its translation
    // included. See the module note.
    let zoom = settings.zoom;
    let mut matrix = [
        rotation[0] * zoom,
        rotation[1] * zoom,
        rotation[2] * zoom,
        rotation[3] * zoom,
        rotation[4] * zoom,
        rotation[5] * zoom,
    ];

    // What the content now occupies.
    let (extent_w, extent_h) = if swapped {
        (height * zoom, width * zoom)
    } else {
        (width * zoom, height * zoom)
    };

    // A staged page size replaces the box and wins over the swap.
    let media_box = match settings.page_size {
        Some((w, h)) => [0.0, 0.0, w, h],
        None if swapped => [page_box[0], page_box[1], page_box[0] + height, page_box[1] + width],
        None => page_box,
    };

    matrix[4] += horizontal_offset(media_box[2] - media_box[0], extent_w, settings.horizontal);
    matrix[5] += vertical_offset(media_box[3] - media_box[1], extent_h, settings.vertical);

    // The move is last and unscaled.
    matrix[4] += settings.move_by.0;
    matrix[5] += settings.move_by.1;

    let mut content = Vec::with_capacity(48 + name.len());
    content.extend_from_slice(b"q ");
    for value in matrix {
        content.extend_from_slice(number(value).as_bytes());
        content.push(b' ');
    }
    content.extend_from_slice(b"cm /");
    content.extend_from_slice(name.as_bytes());
    content.extend_from_slice(b" Do Q");

    Ok(Applied {
        content,
        bbox: page_box,
        media_box,
        transition: transition(settings.transition_type, settings.transition_duration),
        duration: settings.display_duration,
    })
}

/// The rotation matrix for a `w` by `h` block, and whether the page box
/// swaps. Written out rather than derived from sin and cos: the
/// translation column is what keeps the rotated content inside the box,
/// and a sign error there renders as a blank page.
fn rotation_matrix(degrees: i32, w: f64, h: f64) -> Result<([f64; 6], bool), Error> {
    if degrees % 90 != 0 {
        return Err(Error::RotationNotRightAngle(degrees));
    }
    // `-90` is `270`. `%` keeps the sign in Rust, so this needs
    // euclidean remainder rather than the usual one.
    let normalised = degrees.rem_euclid(360);
    Ok(match normalised {
        0 => ([1.0, 0.0, 0.0, 1.0, 0.0, 0.0], false),
        90 => ([0.0, -1.0, 1.0, 0.0, 0.0, w], true),
        180 => ([-1.0, 0.0, 0.0, -1.0, w, h], false),
        _ => ([0.0, 1.0, -1.0, 0.0, h, 0.0], true),
    })
}

fn horizontal_offset(box_size: f64, extent: f64, setting: Horizontal) -> f64 {
    let slack = box_size - extent;
    match setting {
        Horizontal::Left => 0.0,
        Horizontal::Centre => slack / 2.0,
        Horizontal::Right => slack,
    }
}

fn vertical_offset(box_size: f64, extent: f64, setting: Vertical) -> f64 {
    let slack = box_size - extent;
    match setting {
        Vertical::Bottom => 0.0,
        Vertical::Centre => slack / 2.0,
        Vertical::Top => slack,
    }
}

/// The `/Trans` entries for a transition type, or `None`.
///
/// The table is the anchor's `data_tables.transitions`. A type outside
/// `1..=16` yields `None` — the declared divergence. `/D` defaults to
/// 1 second, which is measured behaviour rather than an artefact.
fn transition(kind: Option<i32>, duration: Option<i32>) -> Option<Vec<(&'static str, TransValue)>> {
    let kind = kind?;
    let style: &[(&'static str, TransValue)] = match kind {
        1 => &[("S", TransValue::Name("Split")), ("Dm", TransValue::Name("V")), ("M", TransValue::Name("O"))],
        2 => &[("S", TransValue::Name("Split")), ("Dm", TransValue::Name("H")), ("M", TransValue::Name("O"))],
        3 => &[("S", TransValue::Name("Split")), ("Dm", TransValue::Name("V")), ("M", TransValue::Name("I"))],
        4 => &[("S", TransValue::Name("Split")), ("Dm", TransValue::Name("H")), ("M", TransValue::Name("I"))],
        5 => &[("S", TransValue::Name("Blinds")), ("Dm", TransValue::Name("V"))],
        6 => &[("S", TransValue::Name("Blinds")), ("Dm", TransValue::Name("H"))],
        7 => &[("S", TransValue::Name("Box")), ("M", TransValue::Name("I"))],
        8 => &[("S", TransValue::Name("Box")), ("M", TransValue::Name("O"))],
        9 => &[("S", TransValue::Name("Wipe")), ("Di", TransValue::Int(0))],
        10 => &[("S", TransValue::Name("Wipe")), ("Di", TransValue::Int(180))],
        11 => &[("S", TransValue::Name("Wipe")), ("Di", TransValue::Int(90))],
        12 => &[("S", TransValue::Name("Wipe")), ("Di", TransValue::Int(270))],
        13 => &[("S", TransValue::Name("Dissolve"))],
        14 => &[("S", TransValue::Name("Glitter")), ("Di", TransValue::Int(0))],
        15 => &[("S", TransValue::Name("Glitter")), ("Di", TransValue::Int(270))],
        16 => &[("S", TransValue::Name("Glitter")), ("Di", TransValue::Int(315))],
        _ => return None,
    };
    let mut out = vec![
        ("Type", TransValue::Name("Trans")),
        ("D", TransValue::Int(duration.unwrap_or(1))),
    ];
    out.extend_from_slice(style);
    Some(out)
}

/// A number as the content stream writes it.
///
/// NEGATIVE ZERO NEVER REACHES THE OUTPUT. The canonical prints `-0` at
/// 180 and 270 degrees but `0` at -90, the same transformation, so
/// there is no single form to reproduce.
///
/// The `as i64` cast below is what actually normalises it — `-0.0 as
/// i64` is `0` — and the explicit clamp is belt and braces for a
/// non-integral path that cannot produce a signed zero anyway. A
/// negative control confirmed the clamp is unreachable: removing it
/// changes no output. It stays because the intent is worth stating at
/// the point a reader looks for it.
pub(crate) fn number(value: f64) -> String {
    let rounded = (value * 1e6).round() / 1e6;
    let rounded = if rounded == 0.0 { 0.0 } else { rounded };
    if rounded == rounded.trunc() && rounded.abs() < 1e15 {
        format!("{}", rounded as i64)
    } else {
        format!("{rounded}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOX: [f64; 4] = [0.0, 0.0, 300.0, 200.0];
    const A4: (f64, f64) = (595.0, 842.0);

    fn run(settings: Settings) -> Applied {
        apply(BOX, &settings, "Fm0").expect("composes")
    }

    fn matrix_of(a: &Applied) -> String {
        let text = String::from_utf8_lossy(&a.content);
        text.trim_start_matches("q ").split(" cm ").next().unwrap().to_string()
    }

    /// Every figure the canonical produced. The corpus driver checks
    /// these too; having them here means a change to the composition
    /// fails fast, before the corpus is even read.
    #[test]
    fn the_measured_matrices_are_reproduced() {
        let cases: Vec<(&str, Settings, &str, [f64; 4])> = vec![
            ("nothing", Settings::default(), "1 0 0 1 0 0", BOX),
            (
                "move",
                Settings { move_by: (30.0, 40.0), ..Settings::default() },
                "1 0 0 1 30 40",
                BOX,
            ),
            (
                "move negative",
                Settings { move_by: (-10.0, -5.0), ..Settings::default() },
                "1 0 0 1 -10 -5",
                BOX,
            ),
            ("zoom 2", Settings { zoom: 2.0, ..Settings::default() }, "2 0 0 2 0 0", BOX),
            (
                "rotation 90",
                Settings { rotation: 90, ..Settings::default() },
                "0 -1 1 0 0 300",
                [0.0, 0.0, 200.0, 300.0],
            ),
            (
                "rotation 180",
                Settings { rotation: 180, ..Settings::default() },
                "-1 0 0 -1 300 200",
                BOX,
            ),
            (
                "rotation 270",
                Settings { rotation: 270, ..Settings::default() },
                "0 1 -1 0 200 0",
                [0.0, 0.0, 200.0, 300.0],
            ),
            (
                "rotation -90",
                Settings { rotation: -90, ..Settings::default() },
                "0 1 -1 0 200 0",
                [0.0, 0.0, 200.0, 300.0],
            ),
            (
                "A4 centre",
                Settings { page_size: Some(A4), horizontal: Horizontal::Centre, ..Settings::default() },
                "1 0 0 1 147.5 0",
                [0.0, 0.0, 595.0, 842.0],
            ),
            (
                "A4 right",
                Settings { page_size: Some(A4), horizontal: Horizontal::Right, ..Settings::default() },
                "1 0 0 1 295 0",
                [0.0, 0.0, 595.0, 842.0],
            ),
            (
                "A4 top",
                Settings { page_size: Some(A4), vertical: Vertical::Top, ..Settings::default() },
                "1 0 0 1 0 642",
                [0.0, 0.0, 595.0, 842.0],
            ),
            (
                "A4 centre middle",
                Settings {
                    page_size: Some(A4),
                    horizontal: Horizontal::Centre,
                    vertical: Vertical::Centre,
                    ..Settings::default()
                },
                "1 0 0 1 147.5 321",
                [0.0, 0.0, 595.0, 842.0],
            ),
            (
                "zoom .5 centre",
                Settings { zoom: 0.5, horizontal: Horizontal::Centre, ..Settings::default() },
                "0.5 0 0 0.5 75 0",
                BOX,
            ),
            (
                "zoom 2 A4 centre",
                Settings {
                    zoom: 2.0,
                    page_size: Some(A4),
                    horizontal: Horizontal::Centre,
                    ..Settings::default()
                },
                "2 0 0 2 -2.5 0",
                [0.0, 0.0, 595.0, 842.0],
            ),
            (
                "rotation 90 zoom 2",
                Settings { rotation: 90, zoom: 2.0, ..Settings::default() },
                "0 -2 2 0 0 600",
                [0.0, 0.0, 200.0, 300.0],
            ),
            (
                "rotation 90 move",
                Settings { rotation: 90, move_by: (30.0, 40.0), ..Settings::default() },
                "0 -1 1 0 30 340",
                [0.0, 0.0, 200.0, 300.0],
            ),
            (
                "rotation 90 A4 centre",
                Settings {
                    rotation: 90,
                    page_size: Some(A4),
                    horizontal: Horizontal::Centre,
                    ..Settings::default()
                },
                "0 -1 1 0 197.5 300",
                [0.0, 0.0, 595.0, 842.0],
            ),
            (
                "rotation 180 A4 centre",
                Settings {
                    rotation: 180,
                    page_size: Some(A4),
                    horizontal: Horizontal::Centre,
                    ..Settings::default()
                },
                "-1 0 0 -1 447.5 200",
                [0.0, 0.0, 595.0, 842.0],
            ),
        ];
        for (label, settings, want_matrix, want_box) in cases {
            let applied = run(settings);
            assert_eq!(matrix_of(&applied), want_matrix, "{label}: matrix");
            assert_eq!(applied.media_box, want_box, "{label}: media box");
        }
    }

    #[test]
    fn the_content_stream_references_the_named_form() {
        let applied = apply(BOX, &Settings::default(), "Fm7").expect("composes");
        assert_eq!(String::from_utf8_lossy(&applied.content), "q 1 0 0 1 0 0 cm /Fm7 Do Q");
        assert_eq!(applied.bbox, BOX, "the BBox is the page's ORIGINAL box");
    }

    /// Trap 1: staging nothing still produces a transform.
    #[test]
    fn staging_nothing_still_produces_an_identity_transform() {
        let applied = run(Settings::default());
        assert!(String::from_utf8_lossy(&applied.content).contains("1 0 0 1 0 0 cm"));
    }

    #[test]
    fn a_rotation_that_is_not_a_right_angle_is_refused() {
        for bad in [45, 1, -17, 91] {
            let got = apply(BOX, &Settings { rotation: bad, ..Settings::default() }, "Fm0");
            assert_eq!(got, Err(Error::RotationNotRightAngle(bad)), "{bad} must be refused");
        }
        for good in [0, 90, 180, 270, 360, -90, -180, 720] {
            assert!(
                apply(BOX, &Settings { rotation: good, ..Settings::default() }, "Fm0").is_ok(),
                "{good} must be accepted"
            );
        }
    }

    #[test]
    fn negative_zero_never_reaches_the_output() {
        for rotation in [0, 90, 180, 270, -90] {
            let applied = run(Settings { rotation, ..Settings::default() });
            let text = String::from_utf8_lossy(&applied.content);
            assert!(!text.contains("-0"), "rotation {rotation} wrote a negative zero: {text}");
        }
        assert_eq!(number(-0.0), "0");
        assert_eq!(number(0.0), "0");
    }

    #[test]
    fn every_transition_type_in_range_has_entries_and_the_rest_have_none() {
        for kind in 1..=16 {
            let applied = run(Settings { transition_type: Some(kind), ..Settings::default() });
            let entries = applied.transition.unwrap_or_else(|| panic!("type {kind} has entries"));
            assert_eq!(entries[0], ("Type", TransValue::Name("Trans")));
            assert_eq!(entries[1], ("D", TransValue::Int(1)), "type {kind}: /D defaults to 1");
            assert_eq!(entries[2].0, "S", "type {kind}: the style comes third");
        }
        for kind in [0, 17, 20, 99, -1] {
            let applied = run(Settings { transition_type: Some(kind), ..Settings::default() });
            assert!(
                applied.transition.is_none(),
                "type {kind} must write no /Trans — the canonical writes a valueless /S"
            );
        }
        assert!(run(Settings::default()).transition.is_none(), "unset writes nothing");
    }

    #[test]
    fn the_staged_duration_overrides_the_default_of_one() {
        let applied = run(Settings {
            transition_type: Some(3),
            transition_duration: Some(5),
            ..Settings::default()
        });
        let entries = applied.transition.expect("entries");
        assert_eq!(entries[1], ("D", TransValue::Int(5)));
    }

    #[test]
    fn the_transition_table_matches_the_anchor() {
        type Row = (i32, &'static str, &'static [(&'static str, TransValue)]);
        let expect: [Row; 5] = [
            (1, "Split", &[("Dm", TransValue::Name("V")), ("M", TransValue::Name("O"))]),
            (6, "Blinds", &[("Dm", TransValue::Name("H"))]),
            (12, "Wipe", &[("Di", TransValue::Int(270))]),
            (13, "Dissolve", &[]),
            (16, "Glitter", &[("Di", TransValue::Int(315))]),
        ];
        for (kind, style, rest) in expect {
            let entries = run(Settings { transition_type: Some(kind), ..Settings::default() })
                .transition
                .expect("entries");
            assert_eq!(entries[2], ("S", TransValue::Name(style)), "type {kind}");
            assert_eq!(&entries[3..], rest, "type {kind}: the rest of the entries");
        }
    }

    #[test]
    fn display_duration_travels_and_absent_means_absent() {
        assert_eq!(run(Settings { display_duration: Some(7), ..Settings::default() }).duration, Some(7));
        assert_eq!(run(Settings::default()).duration, None);
    }

    /// A page box that does not start at the origin: the rotation's
    /// swap has to keep the origin, not move it to zero.
    #[test]
    fn an_offset_page_box_keeps_its_origin_through_a_rotation() {
        let offset = [10.0, 20.0, 310.0, 220.0];
        let applied = apply(offset, &Settings { rotation: 90, ..Settings::default() }, "Fm0")
            .expect("composes");
        assert_eq!(applied.media_box, [10.0, 20.0, 210.0, 320.0]);
        assert_eq!(applied.bbox, offset);
    }
}
