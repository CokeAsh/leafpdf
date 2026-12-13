"""Exercise the real TUI in a pseudo-terminal using a synthetic three-page PDF."""
import errno
import fcntl
import os
from pathlib import Path
import re
import pty
import select
import signal
import struct
import sys
import tempfile
import termios
import time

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

def exercise(binary, path, symbols=False, remote_pixels=False, piped=False, args=()):
    pid, fd = pty.fork()
    if pid == 0:
        os.environ.pop("LEAFPDF_CELL", None)
        os.environ["LEAFPDF_PROTOCOL"] = "sixel"
        if piped:
            read_fd, write_fd = os.pipe()
            os.write(write_fd, path.read_bytes())
            os.close(write_fd)
            os.dup2(read_fd, 0)
            os.close(read_fd)
            path = "-"
            os.environ["SSH_TTY"] = "/dev/pts/test"
        os.execv(binary, [binary, *args, *(["--symbols"] if symbols else []), str(path)])
    done = False
    def expect(marker):
        out = bytearray()
        end = time.monotonic()+10
        while marker not in out and time.monotonic()<end:
            if select.select([fd], [], [], 0.2)[0]:
                try:
                    out.extend(os.read(fd, 65536))
                except OSError as e:
                    if e.errno == errno.EIO: break
                    raise
        assert marker in out, (marker, bytes(out[-500:]))
        return out
    def raster(buf):
        found = re.findall(rb'q"1;1;(\d+);(\d+)', buf)
        assert found, buf[:100]
        return tuple(map(int, found[-1]))
    def key(k, wanted):
        os.write(fd, k)
        return expect(wanted)
    try:
        fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", 38, 104, 0, 0))
        if remote_pixels:
            expect(b"\x1b[16t")
            os.write(fd, b"\x1b[6;27;14t")
        first = expect(b"1/3  zoom 1")
        if piped:
            assert b" SSH" in first
            jumped = key(b"jj", b"3/3  zoom 1")
            assert jumped.count(b"\x1bP") == 1
            key(b"gg", b"1/3  zoom 1")
            normal = key(b"b", b"1/3  zoom 1")
            assert b" SSH" not in normal and raster(normal) == raster(first)
            key(b"b", b" SSH")
        if not symbols:
            # Require an actual Sixel frame.
            assert b"\x1bP" in first, first[:80]
        if not symbols and not remote_pixels:
            # Reply only after the fallback frame has been displayed.
            assert raster(first)[1] == 740
            corrected = key(b"\x1b[6;24;12t", b"1/3  zoom 1")
            assert raster(corrected)[1] == 888
        if remote_pixels:
            w,h = raster(first)
            assert (w,h) == (706,999), (w,h)
            zoomed = key(b"++++", b"1/3  zoom 5")
            w,h = raster(zoomed)
            assert (w,h) == (1456,999), (w,h)
            moved = key(b"\x1b[B", b"1/3  zoom 5")
            assert raster(moved) == (w,h)
            assert moved.rsplit(b"\x1bP",1)[1] != zoomed.rsplit(b"\x1bP",1)[1], (len(first),len(zoomed),len(moved),moved[:160])
            key(b"=", b"1/3  zoom 1")
        key(b"j", b"2/3  zoom 1")
        key(b"+", b"2/3  zoom 2")
        key(b"J", b"2/3  zoom 2")
        key(b"=", b"2/3  zoom 1")
        key(b"G", b"3/3  zoom 1")
        key(b"gg", b"1/3  zoom 1")
        key(b"2G", b"2/3  zoom 1")
        key(b"/charlie\r", b"1 matched page(s)")
        key(b"n", b"3/3  zoom 1")
        fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", 34, 88, 0, 0))
        if remote_pixels:
            expect(b"\x1b[16t")
            os.write(fd, b"\x1b[6;30;16t")
        resized = expect(b"\x1b[34;1H")
        if remote_pixels:
            assert raster(resized)[0] > 660, raster(resized)
        if not symbols:
            def resize(cols, rows, cw, ch):
                size = struct.pack("HHHH", rows, cols, cols*cw, rows*ch)
                fcntl.ioctl(fd, termios.TIOCSWINSZ, size)
                return raster(expect(f"\x1b[{rows};1H".encode()))
            assert resize(60, 16, 10, 20) == (600, 300)
            down = key(b"\x1b[B", b"3/3  zoom 1")
            assert raster(down) == (600, 300)
            shrunk = key(b"f", b"3/3  zoom 1")
            assert raster(shrunk) == (212, 300)
            assert b"\x1b[2J" not in shrunk and b"\x1b[19X" in shrunk
            assert raster(key(b"=", b"3/3  zoom 1")) == (600, 300)
            # A font change can leave the character grid unchanged.
            assert resize(60, 16, 8, 16) == (480, 240)
            assert resize(10, 4, 8, 16) == (80, 48)
            assert resize(100, 40, 10, 20) == (551, 780)
            # Simulate a physical grid smaller than the Sixel grid.
            assert resize(98, 35, 6, 13) == (588, 442)
            assert raster(key(b"\x1b[6;20;10t", b"3/3  zoom 1")) == (980, 680)
            before = key(b"\x1b[<80;25;11M", b"3/3  zoom 2")
            assert raster(before) == (980, 680)
            def picture(data):
                return data.split(b"\x1bP",1)[1].split(b"\x1b\\",1)[0]
            dragged = key(b"\x1b[<0;50;20M\x1b[<32;45;14M", b"3/3  zoom 2")
            assert b"\x1b[2J" not in dragged
            assert picture(dragged) != picture(before)
            restored = key(b"\x1b[<0;50;20m", b"3/3  zoom 2")
            assert picture(restored) == picture(before)
            ignored = key(b"\x1b[<32;41;10M?", b"Ctrl+")
            assert b"\x1bP" not in ignored
            key(b"\x1b[<81;25;11M", b"3/3  zoom 1")
            assert raster(key(b"\x1b[<65;25;11M", b"3/3  zoom 1")) == (980, 680)
            key(b"z", b"Wheel: zoom")
            key(b"\x1b[<64;25;11M", b"3/3  zoom 2")
            burst = key(b"+"*11, b"3/3  zoom 13")
            assert burst.count(b"\x1bP") == 1 and b"\x1b[2J" not in burst
            key(b"=", b"3/3  zoom 1")
            assert raster(key(b"\x1b[6;13;6t", b"3/3  zoom 1")) == (588, 442)
            assert raster(key(b"w", b"WT 10x20")) == (980, 680)
        assert b"\x1b[?1006l\x1b[?1002l" in key(b"q", b"\x1b[?1049l")
        _, status = os.waitpid(pid,0)
        done = True
        assert os.waitstatus_to_exitcode(status) == 0, status
        flags = termios.tcgetattr(fd)[3]
        assert flags & termios.ICANON and flags & termios.ECHO
    finally:
        os.close(fd)
        if not done:
            try:
                os.kill(pid,signal.SIGKILL)
            except ProcessLookupError:
                pass
            os.waitpid(pid,0)
    print("PASS:", "symbols" if symbols else "Sixel", "render, navigation, zoom, search, resize and exit")

if __name__ == "__main__":
    binary = str(Path(sys.argv[1] if len(sys.argv)>1 else "target/release/leafpdf").resolve())
    with tempfile.TemporaryDirectory() as dir:
        pdf = Path(dir)/"示例.pdf"
        fixture(pdf)
        exercise(binary, pdf)
        exercise(binary, pdf, True)
        exercise(binary, pdf, remote_pixels=True)
        exercise(binary, pdf, piped=True)
