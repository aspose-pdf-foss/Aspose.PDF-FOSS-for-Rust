#!/usr/bin/env python3
"""Hand-assembled one-page forms whose root field is a FAMILY — a field
with /Kids (ISO 32000-1 §12.7.3.1) — beside an ordinary merged field "X".

    form_kids.pdf     "Name" (/FT /Tx) with child FIELDS "First" and
                      "Last", each merged with its widget.
    form_radio.pdf    "Choice", a radio group: /Kids are two widgets
                      without /T, with appearance states A and B; /V /B.
    form_untyped.pdf  "Name" as in form_kids, but /FT only on the kids —
                      the parent has none of its own.
    form_opaque.pdf   "Name" as in form_kids with NO /FT anywhere — a root
                      no field model can type, which a rewrite must keep.
    form_fill.pdf     the radio group of form_radio, X, and a merged
                      checkbox "Agree" (object 10, states Yes/Off, /AS /Off)
                      — the shapes filling a form has to move /AS on.
    form_choice.pdf   a combo box "Combo" (/Opt [(A) (B)], value A) and a
                      list box "List" whose /Opt holds [export display]
                      pairs [(a) (Alpha)] [(b) (Beta)].
    form_text.pdf     text fields of every shape an appearance has to
                      follow: L (left, 12 pt, with a stale /AP showing
                      "old"), C (centred, 10 pt, red), R (right, its value
                      "Köln" stored as UTF-16BE, as another writer does), Auto
                      (size 0, /DA inherited from the form), M
                      (multiline, 10 pt), Comb (5 cells, 12 pt) and Cour
                      (a /Cour font the form's /DR defines). The form
                      dictionary carries /DR, /CO, /SigFlags and /Q.
    form_shared.pdf   "Shared", one text field with two WIDGETS as its
                      /Kids (no /T): /DA (/Helv 12 Tf 0 g) and /V (old) on
                      the field; widget 6 at 200 x 20 with a stale /AP
                      showing "old", widget 7 at 100 x 40 with its own
                      /DA (/Helv 10 Tf 1 0 0 rg) and /Q 2.

Object 5 is the family's parent in every file; its kids are 6 and 7, X
is 8. Run: python3 generate_families.py  (writes beside itself)
"""
import os

HERE = os.path.dirname(os.path.abspath(__file__))


def build(objects):
    """objects: list of bodies for ids 1..n. Returns the file bytes."""
    out = bytearray(b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n")
    offsets = []
    for i, body in enumerate(objects, start=1):
        offsets.append(len(out))
        out += f"{i} 0 obj\n{body}\nendobj\n".encode("latin-1")
    xref = len(out)
    out += f"xref\n0 {len(objects) + 1}\n0000000000 65535 f\r\n".encode()
    for off in offsets:
        out += f"{off:010} 00000 n\r\n".encode()
    out += f"trailer\n<< /Size {len(objects) + 1} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n".encode()
    return bytes(out)


W = "/Type /Annot /Subtype /Widget /P 3 0 R /F 4"
HEAD = [
    "<< /Type /Catalog /Pages 2 0 R /AcroForm 4 0 R >>",
    "<< /Type /Pages /Count 1 /Kids [3 0 R] >>",
    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << >> /Annots [6 0 R 7 0 R 8 0 R] >>",
    "<< /Fields [5 0 R 8 0 R] /DA (/Helv 0 Tf 0 g) >>",
]
X = f"<< /FT /Tx /T (X) /V (x) {W} /Rect [100 640 300 660] >>"


def text_family(parent_ft, kid_ft):
    return build(HEAD + [
        f"<< /T (Name) {parent_ft}/Kids [6 0 R 7 0 R] >>",
        f"<< /T (First) {kid_ft}/Parent 5 0 R /V (Ada) {W} /Rect [100 700 300 720] >>",
        f"<< /T (Last) {kid_ft}/Parent 5 0 R /V (Lovelace) {W} /Rect [100 670 300 690] >>",
        X,
    ])


def radio():
    return build(HEAD + [
        "<< /T (Choice) /FT /Btn /Ff 49152 /V /B /Kids [6 0 R 7 0 R] >>",
        f"<< /Parent 5 0 R /AS /Off /AP << /N << /A 9 0 R /Off 9 0 R >> >> {W} /Rect [100 700 120 720] >>",
        f"<< /Parent 5 0 R /AS /B /AP << /N << /B 9 0 R /Off 9 0 R >> >> {W} /Rect [100 670 120 690] >>",
        X,
        "<< /Type /XObject /Subtype /Form /BBox [0 0 20 20] /Length 0 >>\nstream\n\nendstream",
    ])


def fill():
    objs = HEAD[:2] + [
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << >> /Annots [6 0 R 7 0 R 8 0 R 10 0 R] >>",
        "<< /Fields [5 0 R 8 0 R 10 0 R] /DA (/Helv 0 Tf 0 g) >>",
    ]
    objs += [
        "<< /T (Choice) /FT /Btn /Ff 49152 /V /B /Kids [6 0 R 7 0 R] >>",
        f"<< /Parent 5 0 R /AS /Off /AP << /N << /A 9 0 R /Off 9 0 R >> >> {W} /Rect [100 700 120 720] >>",
        f"<< /Parent 5 0 R /AS /B /AP << /N << /B 9 0 R /Off 9 0 R >> >> {W} /Rect [100 670 120 690] >>",
        X,
        "<< /Type /XObject /Subtype /Form /BBox [0 0 20 20] /Length 0 >>\nstream\n\nendstream",
        f"<< /FT /Btn /T (Agree) /V /Off /AS /Off /AP << /N << /Yes 9 0 R /Off 9 0 R >> >> {W} /Rect [100 600 120 620] >>",
    ]
    return build(objs)


def choice():
    return build(HEAD[:2] + [
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << >> /Annots [5 0 R 6 0 R] >>",
        "<< /Fields [5 0 R 6 0 R] /DA (/Helv 0 Tf 0 g) >>",
        f"<< /FT /Ch /T (Combo) /Ff 131072 /Opt [(A) (B)] /V (A) {W} /Rect [100 700 300 720] >>",
        f"<< /FT /Ch /T (List) /Opt [[(a) (Alpha)] [(b) (Beta)]] /V (b) {W} /Rect [100 600 300 680] >>",
    ])


def text():
    fields = [
        ("L", "/DA (/Helv 12 Tf 0 g) /V (old) /AP << /N 13 0 R >>", "100 700 300 720"),
        ("C", "/DA (/Helv 10 Tf 1 0 0 rg) /Q 1", "100 670 300 690"),
        ("R", "/DA (/Helv 12 Tf 0 g) /Q 2 /V <FEFF004B00F6006C006E>", "100 640 300 660"),
        ("Auto", "", "100 610 300 630"),
        ("M", "/DA (/Helv 10 Tf 0 g) /Ff 4096", "100 530 300 590"),
        ("Comb", "/DA (/Helv 12 Tf 0 g) /Ff 16777216 /MaxLen 5", "100 500 200 520"),
        ("Cour", "/DA (/Cour 12 Tf 0 g)", "100 470 300 490"),
    ]
    refs = " ".join(f"{5 + i} 0 R" for i in range(len(fields)))
    old = "BT /Helv 12 Tf 2 5 Td (old) Tj ET"
    return build(HEAD[:2] + [
        f"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << >> /Annots [{refs}] >>",
        f"<< /Fields [{refs}] /DA (/Helv 0 Tf 0 g) /DR << /Font << /Helv 12 0 R /Cour 14 0 R >> >> /CO [6 0 R] /SigFlags 1 /Q 1 >>",
    ] + [f"<< /FT /Tx /T ({t}) {extra} {W} /Rect [{r}] >>" for t, extra, r in fields] + [
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
        f"<< /Type /XObject /Subtype /Form /BBox [0 0 200 20] /Resources << /Font << /Helv 12 0 R >> >> /Length {len(old)} >>\nstream\n{old}\nendstream",
        "<< /Type /Font /Subtype /Type1 /BaseFont /Courier /Encoding /WinAnsiEncoding >>",
    ])


def shared():
    old = "BT /Helv 12 Tf 2 5 Td (old) Tj ET"
    return build(HEAD[:3] + [
        "<< /Fields [5 0 R 8 0 R] /DA (/Helv 0 Tf 0 g) /DR << /Font << /Helv 9 0 R >> >> >>",
        "<< /FT /Tx /T (Shared) /DA (/Helv 12 Tf 0 g) /V (old) /Kids [6 0 R 7 0 R] >>",
        f"<< /Parent 5 0 R {W} /Rect [100 700 300 720] /AP << /N 10 0 R >> >>",
        f"<< /Parent 5 0 R {W} /Rect [100 600 200 640] /DA (/Helv 10 Tf 1 0 0 rg) /Q 2 >>",
        X,
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
        f"<< /Type /XObject /Subtype /Form /BBox [0 0 200 20] /Resources << /Font << /Helv 9 0 R >> >> /Length {len(old)} >>\nstream\n{old}\nendstream",
    ])


for name, data in [
    ("form_kids.pdf", text_family("/FT /Tx ", "")),
    ("form_radio.pdf", radio()),
    ("form_untyped.pdf", text_family("", "/FT /Tx ")),
    ("form_opaque.pdf", text_family("", "")),
    ("form_fill.pdf", fill()),
    ("form_choice.pdf", choice()),
    ("form_text.pdf", text()),
    ("form_shared.pdf", shared()),
]:
    with open(os.path.join(HERE, name), "wb") as f:
        f.write(data)
    print(name, len(data))
