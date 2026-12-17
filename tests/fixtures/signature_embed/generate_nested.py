#!/usr/bin/env python3
"""Hand-assembled one-page PDFs whose blank signature field is NOT a
top-level entry of /AcroForm /Fields — the shapes ISO 32000-1 §12.7.3.1
allows and a reader that walks only the top level misses.

    nested_ft_on_kid.pdf      /Fields [Parent]; Parent /Kids [Sig];
                              /FT /Sig on the kid.  Name: Parent.Sig
    nested_ft_inherited.pdf   the same, /FT /Sig on the PARENT only —
                              the kid inherits it (Table 220).
    indirect_fields.pdf       a top-level field "Sig", but /Fields is an
                              INDIRECT reference to an array object.

The widget is merged with the terminal field, at [100 100 300 160] on
page 1. Run: python3 generate_nested.py  (writes beside itself)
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


PAGE = "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << >> /Annots [6 0 R] >>"
PAGES = "<< /Type /Pages /Count 1 /Kids [3 0 R] >>"
WIDGET = "/Type /Annot /Subtype /Widget /Rect [100 100 300 160] /P 3 0 R /F 4"


def nested(ft_on_kid):
    kid_ft = "/FT /Sig " if ft_on_kid else ""
    parent_ft = "" if ft_on_kid else "/FT /Sig "
    return build([
        "<< /Type /Catalog /Pages 2 0 R /AcroForm 4 0 R >>",
        PAGES,
        PAGE,
        "<< /Fields [5 0 R] >>",
        f"<< {parent_ft}/T (Parent) /Kids [6 0 R] >>",
        f"<< {kid_ft}/T (Sig) /Parent 5 0 R {WIDGET} >>",
    ])


def indirect_fields():
    return build([
        "<< /Type /Catalog /Pages 2 0 R /AcroForm 4 0 R >>",
        PAGES,
        PAGE,
        "<< /Fields 5 0 R >>",
        "[6 0 R]",
        f"<< /FT /Sig /T (Sig) {WIDGET} >>",
    ])


for name, data in [
    ("nested_ft_on_kid.pdf", nested(True)),
    ("nested_ft_inherited.pdf", nested(False)),
    ("indirect_fields.pdf", indirect_fields()),
]:
    with open(os.path.join(HERE, name), "wb") as f:
        f.write(data)
    print(name, len(data))
