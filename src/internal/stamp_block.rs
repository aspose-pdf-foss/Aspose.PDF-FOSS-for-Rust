//! Stamp blocks in a page content stream —
//! `Feedstock/PDF/Spec/stamp_block.yaml` merged with
//! `Feedstock/PDF/Spec/targets/rust/stamp_block.yaml`. Strategy lock:
//! from_scratch, std-only.
//!
//! A stamp is a Form XObject carrying `/StampId`, drawn inside a
//! marked-content block:
//!
//! ```text
//! /Artifact <<>> BDC q /GS0 gs 1 0 0 1 20 150 cm /Fm0 Do Q EMC
//! ```
//!
//! This finds those blocks and rewrites them — to stop a stamp
//! drawing, to hide it reversibly, to show it again, or to move it.
//! Every byte outside the touched block comes through unchanged, so it
//! walks [`lexer`](super::lexer) tokens for their original bytes and
//! offsets, the same reason
//! [`content_text_replace`](super::content_text_replace) does.
//!
//! THE FORM OBJECT IS NEVER TOUCHED HERE, and not only because this
//! module cannot see it: two blocks may draw the SAME form, so removing
//! the object on a delete would blank an unrelated stamp — and only
//! sometimes, which is the failure that survives a test suite.
//!
//! `/Artifact` IS NOT A STAMP TAG. §14.8.2.2 gives it to any page
//! artifact, and a page number is marked with it too. A stamp block is
//! an artifact block that draws a form whose name is in the caller's
//! identifier map; nothing else is.

use std::ops::Range;

use super::lexer::{self, Token, TokenKind};

/// One stamp block found in a content stream.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Block {
    /// Position among the page's STAMPS, zero-based. A block whose
    /// draw was deleted is not a stamp and takes no index.
    pub index: usize,
    /// The `/StampId` of the form it draws.
    pub id: i32,
    /// The form's resource name, e.g. `Fm1`.
    pub form: Vec<u8>,
    pub visible: bool,
    /// The translation of the block's `cm`.
    pub origin: (f64, f64),
    /// Byte range of the whole `/Artifact … EMC` block.
    pub span: Range<usize>,
    /// Byte range of the draw — `/Fm1 Do Q` when visible, the
    /// `/HiddenStamp … BDC` tag when not. This is the only part any
    /// operation rewrites.
    draw: Range<usize>,
    /// Byte range of the `cm`'s two translation operands.
    translation: Range<usize>,
}

/// What to do to a block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Op {
    /// Remove the draw, leaving the block in place and empty.
    Delete,
    /// Replace the draw with a `/HiddenStamp` tag naming the form.
    Hide,
    /// Put the draw back from that tag.
    Show,
}

/// Every stamp block in `stream`, in document order.
///
/// `ids` maps a form resource name to its `/StampId`; the caller reads
/// it out of the page's `/XObject` resources, because this module does
/// not open a document.
pub(crate) fn blocks(stream: &[u8], ids: &[(Vec<u8>, i32)]) -> Vec<Block> {
    let tokens = lexer::lex(stream);
    let ops = operations(&tokens);
    let mut out = Vec::new();
    let mut index = 0usize;

    let mut i = 0usize;
    while i < ops.len() {
        // An artifact block opens with a `BDC` whose tag is /Artifact.
        if !is_artifact_bdc(&ops[i], &tokens) {
            i += 1;
            continue;
        }
        let Some(end) = ops[i + 1..].iter().position(|o| tokens[o.operator].bytes == b"EMC")
        else {
            break;
        };
        let end = i + 1 + end;
        let span = ops[i].start..ops[end].end;

        if let Some(mut block) = read_block(&ops[i + 1..end], &tokens, stream, ids) {
            block.span = span;
            block.index = index;
            index += 1;
            out.push(block);
        }
        i = end + 1;
    }
    out
}

/// Apply `op` to `targets`, which are RESOLVED blocks rather than
/// indices — the caller selects them from [`blocks`], so the pre-call
/// numbering the anchor's index-array trap describes is settled before
/// any byte moves.
pub(crate) fn rewrite(stream: &[u8], targets: &[Block], op: Op) -> Vec<u8> {
    let mut edits: Vec<(Range<usize>, Vec<u8>)> = Vec::new();
    for block in targets {
        let replacement = match op {
            Op::Delete => b"Q".to_vec(),
            Op::Hide => {
                if !block.visible {
                    continue;
                }
                let mut bytes = b"/HiddenStamp << /Name /".to_vec();
                bytes.extend_from_slice(&block.form);
                bytes.extend_from_slice(b" >> BDC");
                bytes
            }
            Op::Show => {
                if block.visible {
                    continue;
                }
                let mut bytes = b"/".to_vec();
                bytes.extend_from_slice(&block.form);
                bytes.extend_from_slice(b" Do Q");
                bytes
            }
        };
        edits.push((block.draw.clone(), replacement));
    }
    apply(stream, edits)
}

/// Move one block's draw to an absolute position, rewriting ONLY the
/// translation of its `cm`.
///
/// The four other components survive, so a rotation or a scale already
/// there is untouched. The coordinates are written as given: the
/// reference implementation instead places the ROTATED BOUNDING BOX's
/// lower-left corner on them, which needs the stamp's drawn extent —
/// not something a content stream carries. That divergence is declared
/// and bounded in the anchor's move trap; it is exact for an unrotated
/// block, which is every block this crate writes.
pub(crate) fn move_to(stream: &[u8], target: &Block, x: f64, y: f64) -> Vec<u8> {
    let text = format!("{} {}", number(x), number(y));
    apply(stream, vec![(target.translation.clone(), text.into_bytes())])
}

/// A number as the content stream writes it; negative zero normalised.
pub(crate) fn number(value: f64) -> String {
    let rounded = (value * 1e6).round() / 1e6;
    let rounded = if rounded == 0.0 { 0.0 } else { rounded };
    if rounded == rounded.trunc() && rounded.abs() < 1e15 {
        format!("{}", rounded as i64)
    } else {
        format!("{rounded}")
    }
}

// ---- reading ---------------------------------------------------------

struct Operation {
    operator: usize,
    operands: Vec<usize>,
    start: usize,
    end: usize,
}

const OPERAND_KEYWORDS: [&[u8]; 3] = [b"true", b"false", b"null"];

fn operations(tokens: &[Token<'_>]) -> Vec<Operation> {
    let mut out = Vec::new();
    let mut operands: Vec<usize> = Vec::new();
    for (i, token) in tokens.iter().enumerate() {
        match token.kind {
            TokenKind::Whitespace | TokenKind::Eol | TokenKind::Comment => continue,
            TokenKind::Keyword if !OPERAND_KEYWORDS.contains(&token.bytes) => {
                let start =
                    operands.first().map(|&f| tokens[f].offset).unwrap_or(token.offset);
                out.push(Operation {
                    operator: i,
                    operands: std::mem::take(&mut operands),
                    start,
                    end: token.offset + token.bytes.len(),
                });
            }
            _ => operands.push(i),
        }
    }
    out
}

fn is_artifact_bdc(op: &Operation, tokens: &[Token<'_>]) -> bool {
    tokens[op.operator].bytes == b"BDC"
        && op
            .operands
            .first()
            .is_some_and(|&i| tokens[i].kind == TokenKind::Name && tokens[i].bytes == b"/Artifact")
}

/// Read one artifact block's inside. `None` when it is not a stamp
/// block: no `cm`, or no draw, or a form the caller does not know.
fn read_block(
    inner: &[Operation],
    tokens: &[Token<'_>],
    stream: &[u8],
    ids: &[(Vec<u8>, i32)],
) -> Option<Block> {
    let mut translation: Option<Range<usize>> = None;
    let mut origin = (0.0, 0.0);
    let mut draw: Option<(Range<usize>, Vec<u8>, bool)> = None;

    for (position, op) in inner.iter().enumerate() {
        let operator = tokens[op.operator].bytes;
        if operator == b"cm" && op.operands.len() >= 6 {
            let e = op.operands[4];
            let f = op.operands[5];
            origin = (number_of(tokens, e)?, number_of(tokens, f)?);
            translation = Some(tokens[e].offset..tokens[f].offset + tokens[f].bytes.len());
            continue;
        }
        // A visible stamp: `/FmN Do`, followed by the `Q` that closes
        // the draw. The whole `/FmN Do Q` is what an operation
        // rewrites, so the replacement is self-contained.
        if operator == b"Do" {
            let &name = op.operands.first()?;
            if tokens[name].kind != TokenKind::Name {
                continue;
            }
            let form = tokens[name].bytes.strip_prefix(b"/")?.to_vec();
            let mut end = op.end;
            if let Some(next) = inner.get(position + 1) {
                if tokens[next.operator].bytes == b"Q" {
                    end = next.end;
                }
            }
            draw = Some((tokens[name].offset..end, form, true));
            continue;
        }
        // A hidden stamp: `/HiddenStamp << /Name /FmN >> BDC`.
        if operator == b"BDC" {
            let &tag = op.operands.first()?;
            if tokens[tag].bytes != b"/HiddenStamp" {
                continue;
            }
            let form = hidden_form_name(&op.operands, tokens)?;
            draw = Some((tokens[tag].offset..op.end, form, false));
        }
    }

    let (draw, form, visible) = draw?;
    let translation = translation?;
    let id = ids.iter().find(|(name, _)| *name == form).map(|(_, id)| *id)?;
    let _ = stream;
    Some(Block {
        index: 0,
        id,
        form,
        visible,
        origin,
        span: 0..0,
        draw,
        translation,
    })
}

/// The form name inside a `/HiddenStamp << /Name /FmN >>` property
/// list: the Name token that follows the `/Name` key.
fn hidden_form_name(operands: &[usize], tokens: &[Token<'_>]) -> Option<Vec<u8>> {
    let mut seen_key = false;
    for &i in operands {
        if tokens[i].kind != TokenKind::Name {
            continue;
        }
        if seen_key {
            return tokens[i].bytes.strip_prefix(b"/").map(|b| b.to_vec());
        }
        if tokens[i].bytes == b"/Name" {
            seen_key = true;
        }
    }
    None
}

fn number_of(tokens: &[Token<'_>], index: usize) -> Option<f64> {
    std::str::from_utf8(tokens[index].bytes).ok()?.parse().ok()
}

/// Apply byte-range replacements, left to right.
fn apply(stream: &[u8], mut edits: Vec<(Range<usize>, Vec<u8>)>) -> Vec<u8> {
    edits.sort_by_key(|(range, _)| range.start);
    let mut out = Vec::with_capacity(stream.len());
    let mut cursor = 0usize;
    for (range, bytes) in edits {
        if range.start < cursor {
            continue;
        }
        out.extend_from_slice(&stream[cursor..range.start]);
        out.extend_from_slice(&bytes);
        cursor = range.end;
    }
    out.extend_from_slice(&stream[cursor..]);
    out
}
