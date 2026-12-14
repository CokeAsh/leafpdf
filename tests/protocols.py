"""Decode actual PTY graphics frames, including Rex identification and overrides."""
import base64
import fcntl
import os
from pathlib import Path
import pty
import re
import select
import signal
import struct
import sys
import tempfile
import termios
import zlib
from smoke import fixture


def picture(data, protocol):
    assert protocol.encode() in data
    if protocol == "kitty":
        chunks = re.findall(rb"\x1b_G([^;]+);([^\x1b]+)\x1b\\", data)
        assert len(chunks) > 1
        assert b"a=T,f=100,t=d," in chunks[0][0]
        assert b"C=1" in chunks[0][0]
        for index, (meta, encoded) in enumerate(chunks):
            assert len(encoded) <= 4096
            assert meta.endswith(b"m=0" if index == len(chunks)-1 else b"m=1")
        payload = b"".join(encoded for _, encoded in chunks)
    else:
        payload = re.search(rb"\x1b\]1337;File=inline=1;[^:]+:([^\x07]+)\x07", data)[1]
    png = base64.b64decode(payload, validate=True)
    assert png[:8] == b"\x89PNG\r\n\x1a\n"
    pos = 8
    compact = b" SSH" in data
    tags = [b"IHDR", b"IDAT", b"IEND"]
    if compact:
        tags.insert(1,b"PLTE")
    for tag in tags:
        n, name = struct.unpack_from(">I4s", png, pos)
        assert name == tag
        end = pos+8+n
        assert zlib.crc32(png[pos+4:end]) == struct.unpack_from(">I", png, end)[0]
        block = png[pos+8:end]
        if name == b"IHDR":
            w, h = struct.unpack_from(">II", block)
            assert block[9] == (3 if compact else 2)
        if name == b"PLTE":
            assert len(block) == 232*3
        if name == b"IDAT":
            rgb = zlib.decompress(block)
            if compact:
                assert len(rgb) == (w+1)*h
                assert set(rgb[::w+1]) == {0} and max(rgb) < 232
                assert 216 in rgb and 231 in rgb
                pos = end+4
                continue
            assert len(rgb) == (3*w+1)*h
            assert set(rgb[::3*w+1]) == {0}
            assert b"\xff\xff\xff" in rgb and b"\x00\x00\x00" in rgb
        pos = end+4
    assert pos == len(png)
    return w, h, rgb


def exercise(binary, path, env, args, protocol):
    ready,go = os.pipe()
    pid,fd = pty.fork()
    if pid == 0:
        os.close(go)
        os.read(ready,1)
        os.close(ready)
        os.execve(binary, [binary, *args, str(path)],
                  {"HOME":os.environ.get("HOME",str(path.parent)), "PATH": os.environ["PATH"], "LEAFPDF_CELL": "12x20",
                   "XDG_CACHE_HOME": os.environ.get("XDG_CACHE_HOME", str(path.parent)), **env})

    def frame(keys, expected=None, frames=1):
        if keys: os.write(fd, keys)
        data = bytearray()
        while not data.endswith(b"\x1b[?2026l") or data.count(b"\x1b[?2026l") < frames:
            assert select.select([fd], [], [], 5)[0]
            part = os.read(fd,65536)
            assert part, bytes(data[-500:])
            data.extend(part)
        assert (b" SSH" in data) == (("--ssh" in args or "SSH_CONNECTION" in env) and "--full-quality" not in args)
        if expected:
            assert data.count(b"a=T,") == frames, data[-150:]
            data = data.split(b"\x1b[?2026l")[-2]
            assert expected in data, data[-150:]
        return picture(data, protocol)

    try:
        fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", 64, 220, 0, 0))
        os.close(ready)
        os.write(go,b"1")
        os.close(go)
        first = frame(b"")
        assert first[:2] == (890, 1260), first[:2]
        second = frame(b"j")
        assert second[:2] == (1783, 1260), second[:2]
        assert frame(b"k") == first
        if "REX_BLOCK" in env and protocol == "kitty":
            down, up = b"\x1b[<65;50;20M", b"\x1b[<64;50;20M"
            third = frame(b"jj", b" 3/3 ")
            assert frame(up*2, b" 1/3 ") == first
            assert frame(down*2, b" 3/3 ") == third
            assert frame(b"kk", b" 1/3 ") == first
            # Compare a burst with individually rendered steps while zoomed.
            frame(b"+", b"zoom 2")
            for _ in range(4):
                scrolled = frame(down, b" 1/3 ")
            frame(up*4, b" 1/3 ")
            assert frame(down*4, b" 1/3 ") == scrolled
            # Three steps to the bottom, one page turn, one step on page two.
            crossed = frame(down*5, b" 2/3 ", frames=2)
            frame(b"k", b" 1/3 ")
            frame(b"j", b" 2/3 ")
            assert frame(down, b" 2/3 ") == crossed
        os.write(fd, b"q")
        # Darwin drains the slave on close. Read the reset before waiting.
        tail = bytearray()
        while b"\x1b[?1049l" not in tail:
            assert select.select([fd],[],[],5)[0], tail[-200:]
            part = os.read(fd,65536)
            assert part, tail[-200:]
            tail.extend(part)
        _, status = os.waitpid(pid, 0)
        pid = None
        assert status == 0
        return first
    finally:
        os.close(fd)
        if pid:
            try:
                os.kill(pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            os.waitpid(pid, 0)


if __name__ == "__main__":
    binary = str(Path(sys.argv[1] if len(sys.argv)>1 else "target/release/leafpdf").resolve())
    with tempfile.TemporaryDirectory() as directory:
        pdf = Path(directory)/"sample.pdf"
        fixture(pdf)
        baseline = exercise(binary, pdf, {"REX_BLOCK":"test"}, [], "kitty")
        for env, args, protocol in [
            ({"TERM":"xterm-rex"}, [], "kitty"),
            ({"TERM":"xterm-kitty"}, [], "kitty"),
            ({"TERM_PROGRAM":"ghostty"}, [], "kitty"),
            ({"TERM_PROGRAM":"iTerm.app"}, [], "iterm2"),
            ({"TERM_PROGRAM":"WezTerm"}, [], "iterm2"),
            ({"REX_BLOCK":"test"}, ["--protocol=iterm2"], "iterm2"),
            ({"LEAFPDF_PROTOCOL":"sixel"}, ["--rex"], "kitty"),
        ]:
            assert exercise(binary, pdf, env, args, protocol) == baseline
        compact = exercise(binary, pdf, {"SSH_CONNECTION":"test"}, ["--kitty"], "kitty")
        assert exercise(binary, pdf, {}, ["--iterm2","--ssh"], "iterm2") == compact
        assert exercise(binary, pdf, {"SSH_CONNECTION":"test"}, ["--kitty","--full-quality"], "kitty") == baseline
        print("PASS: Kitty and iTerm2 framing, PNG data, navigation, environment and overrides")
