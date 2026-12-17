#!/usr/bin/env python3
"""Hand-assembled one-page PDF whose annotations carry the common entries
a loaded annotation has to report (ISO 32000-1 §12.5.2, Table 164):

    object 5  Text    /C [1 0 0]  /M (D:20240102030405+01'00')  /F 4
                      /Border [0 0 2]  /NM (note-1)  /Contents (hello)
                      /T (Jörg) /Subj (Café) in PDFDocEncoding, /CA 0.5
    object 6  Square  /C [0 0 1]  /BS << /W 3 >>  /F 6  /M (D:20231231235959Z)
    object 7  Widget  /AS /Off — a checkbox's appearance state
                      (no /C, /M, /F: the defaults)

authors.pdf (annotation_io trap 4), two pages:

    page 1  6 Text /T (Alice) /NM (t1)       7 Square /T (alice)
            8 Widget /T (Alice) — a field's name
            9 FreeText /T (Alice ) — a trailing space
            10 Popup /T (Alice)              11 Highlight /T in UTF-16
    page 2  12 Text /T (Alice) /NM (t2)      13 Circle with no /T

Run: python3 generate.py  (writes annots.pdf and authors.pdf beside itself)
"""
import os

HERE = os.path.dirname(os.path.abspath(__file__))


def build(objects):
    out = bytearray(b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n")
    offsets = []
    for i, body in enumerate(objects, start=1):
        offsets.append(len(out))
        out += f"{i} 0 obj\n".encode() + body + b"\nendobj\n"
    xref = len(out)
    out += f"xref\n0 {len(objects) + 1}\n0000000000 65535 f\r\n".encode()
    for off in offsets:
        out += f"{off:010} 00000 n\r\n".encode()
    out += f"trailer\n<< /Size {len(objects) + 1} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n".encode()
    return bytes(out)


data = build([
    b"<< /Type /Catalog /Pages 2 0 R >>",
    b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>",
    b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << >> /Annots [5 0 R 6 0 R 7 0 R] >>",
    b"<< /Length 0 >>\nstream\n\nendstream",
    b"<< /Type /Annot /Subtype /Text /Rect [100 700 120 720] /P 3 0 R /C [1 0 0] "
    b"/M (D:20240102030405+01'00') /F 4 /Border [0 0 2] /NM (note-1) /Contents (hello) "
    b"/T (J\xf6rg) /Subj (Caf\xe9) /CA 0.5 >>",
    b"<< /Type /Annot /Subtype /Square /Rect [100 600 200 650] /P 3 0 R /C [0 0 1] "
    b"/BS << /W 3 >> /F 6 /M (D:20231231235959Z) >>",
    b"<< /Type /Annot /Subtype /Widget /Rect [100 500 120 520] /P 3 0 R /AS /Off >>",
])
with open(os.path.join(HERE, "annots.pdf"), "wb") as f:
    f.write(data)
print("annots.pdf", len(data))

A = b"/Type /Annot /P 3 0 R"
authors = build([
    b"<< /Type /Catalog /Pages 2 0 R >>",
    b"<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] >>",
    b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 5 0 R /Resources << >> "
    b"/Annots [6 0 R 7 0 R 8 0 R 9 0 R 10 0 R 11 0 R] >>",
    b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 5 0 R /Resources << >> /Annots [12 0 R 13 0 R] >>",
    b"<< /Length 0 >>\nstream\n\nendstream",
    b"<< " + A + b" /Subtype /Text /Rect [100 700 120 720] /T (Alice) /NM (t1) /Contents (one) /Popup 10 0 R >>",
    b"<< " + A + b" /Subtype /Square /Rect [100 600 200 650] /T (alice) /NM (s1) >>",
    b"<< " + A + b" /Subtype /Widget /FT /Tx /Rect [100 500 300 520] /T (Alice) >>",
    b"<< " + A + b" /Subtype /FreeText /Rect [300 700 500 720] /T (Alice ) /NM (f1) /DA (/Helv 12 Tf 0 g) >>",
    b"<< " + A + b" /Subtype /Popup /Rect [130 650 250 720] /T (Alice) /NM (p1) /Parent 6 0 R >>",
    b"<< " + A + b" /Subtype /Highlight /Rect [100 400 200 420] /QuadPoints [100 420 200 420 100 400 200 400] "
    b"/T <FEFF0041006C006900630065> /NM (h1) >>",
    b"<< /Type /Annot /P 4 0 R /Subtype /Text /Rect [100 700 120 720] /T (Alice) /NM (t2) >>",
    b"<< /Type /Annot /P 4 0 R /Subtype /Circle /Rect [100 600 200 650] /NM (c2) >>",
])
with open(os.path.join(HERE, "authors.pdf"), "wb") as f:
    f.write(authors)
print("authors.pdf", len(authors))
