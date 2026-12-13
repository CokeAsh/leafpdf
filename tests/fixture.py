def fixture(path, bookmarks=False):
    objs = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Count 3 /Kids [4 0 R 6 0 R 8 0 R] >>",
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    ]
    for n, label in enumerate(("ALPHA", "BRAVO", "CHARLIE")):
        media = "595 842" if n != 1 else "842 595"
        objs.append(f"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {media}] /Resources << /Font << /F1 3 0 R >> >> /Contents {5+2*n} 0 R >>".encode())
        stream = f"1 1 1 rg 0 0 900 900 re f 0 0.3 0.9 rg 40 380 160 60 re f 150 660 260 35 re f 0 0 0 rg BT /F1 34 Tf 40 500 Td ({label}) Tj ET\n".encode()
        objs.append(f"<< /Length {len(stream)} >>\nstream\n".encode()+stream+b"\nendstream")
    if bookmarks:
        objs[0] = b"<< /Type /Catalog /Pages 2 0 R /Outlines 10 0 R /Dests << /chapter [6 0 R /Fit] >> >>"
        objs.extend([
            b"<< /Type /Outlines /First 11 0 R /Last 13 0 R /Count 3 >>",
            b"<< /Title (Start) /Parent 10 0 R /Dest [4 0 R /Fit] /First 12 0 R /Last 12 0 R /Count 1 /Next 13 0 R >>",
            b"<< /Title (Chapter Two) /Parent 11 0 R /Dest /chapter >>",
            b"<< /Title (Last) /Parent 10 0 R /Prev 11 0 R /Dest [8 0 R /Fit] >>",
        ])
    buf = bytearray(b"%PDF-1.4\n")
    offsets = []
    for i, obj in enumerate(objs, 1):
        offsets.append(len(buf))
        buf.extend(f"{i} 0 obj\n".encode()+obj+b"\nendobj\n")
    xref = len(buf)
    buf.extend(f"xref\n0 {len(objs)+1}\n0000000000 65535 f \n".encode())
    for off in offsets:
        buf.extend(f"{off:010d} 00000 n \n".encode())
    buf.extend(f"trailer << /Size {len(objs)+1} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n".encode())
    path.write_bytes(buf)
