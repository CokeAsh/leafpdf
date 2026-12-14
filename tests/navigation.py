"""Exercise terminal navigation and page history against a real PTY."""
import fcntl
import os
from pathlib import Path
import pty
import select
import signal
import struct
import sys
import tempfile
import termios
from fixture import fixture


def exercise(binary, pdf):
    ready, go = os.pipe()
    pid, fd = pty.fork()
    if pid == 0:
        os.close(go)
        os.read(ready, 1)
        os.close(ready)
        os.environ["LEAFPDF_CELL"] = "10x20"
        os.execv(binary, [binary, "--rex", "--full-quality", str(pdf)])

    def send(key, marker, end=b"\x1b[?2026l"):
        if key:
            os.write(fd, key)
        buf = bytearray()
        while marker not in buf or not buf.endswith(end):
            assert select.select([fd], [], [], 5)[0], (key, marker, buf[-180:])
            data = os.read(fd, 65536)
            assert data, (key, marker, buf[-180:])
            buf.extend(data)
        return buf

    try:
        fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", 40, 120, 0, 0))
        os.close(ready)
        os.write(go, b"1")
        os.close(go)
        send(None, b"1/3  zoom")
        send(b"[", b"1/3  zoom")
        send(b"f", b"f:width")
        send(b"+", b"1/3  zoom 2")
        scrolled = send(b"J", b"1/3  zoom 2")
        send(b"\x1b[6~", b"2/3  zoom 2")
        send(b"=", b"f:page")
        # History restores the entire scrolled viewport even across fit changes.
        assert send(b"[", b"1/3  zoom 2") == scrolled
        send(b"]", b"2/3  zoom 1")
        send(b"\x1b[5~", b"1/3  zoom 1")
        send(b"\x1b[F", b"3/3  zoom")
        send(b"\x1bOH", b"1/3  zoom")
        send(b"\x1b[4~", b"3/3  zoom")
        send(b"\x1b[H", b"1/3  zoom")
        send(b"/bravo\r", b"1 matched page")
        send(b"[", b"1/3  zoom")
        send(b"]", b"2/3  zoom")
        send(b"[", b"1/3  zoom")
        send(b"3G", b"3/3  zoom")
        send(b"]", b"3/3  zoom")  # navigating elsewhere discards forward visits
        send(b"o", b"Chapter Two")
        send(b"\x1b[A", b"2/3")
        send(b"\r", b"2/3  zoom")
        send(b"b", b" SSH")
        restored = send(b"[", b"3/3  zoom")
        assert b" SSH" in restored and b"Outline" in restored
        send(b"]", b"2/3  zoom")
        send(b"q", b"\x1b[?1049l", b"\x1b[?1049l")
        _, status = os.waitpid(pid, 0)
        pid = None
        assert status == 0
    finally:
        os.close(fd)
        if pid:
            try:
                os.kill(pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            os.waitpid(pid, 0)


if __name__ == "__main__":
    binary = str(Path(sys.argv[1] if len(sys.argv) > 1 else "target/release/leafpdf").resolve())
    with tempfile.TemporaryDirectory() as directory:
        pdf = Path(directory) / "navigation.pdf"
        fixture(pdf, bookmarks=True)
        exercise(binary, pdf)
        print("PASS: terminal keys, history, search, outline, view restoration")
