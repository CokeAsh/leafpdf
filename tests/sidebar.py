"""Check thumbnail navigation, nested and named bookmarks across protocols."""
import fcntl
import os
from pathlib import Path
import pty
import signal
import select
import struct
import sys
import tempfile
import termios
from smoke import fixture

def exercise(binary,path,protocol,bookmarks):
    ready,go = os.pipe()
    pid,fd = pty.fork()
    if not pid:
        os.close(go)
        os.read(ready,1)
        os.close(ready)
        os.environ["LEAFPDF_CELL"] = "10x20"
        os.execv(binary,[binary,"--protocol",protocol,str(path)])

    def resize(cols,rows):
        fcntl.ioctl(fd,termios.TIOCSWINSZ,struct.pack("HHHH",rows,cols,0,0))

    def frame(key, marker):
        if key: os.write(fd,key)
        buf = bytearray()
        while not buf.endswith(b"\x1b[?2026l"):
            assert select.select([fd],[],[],5)[0], (key,buf[-200:])
            part = os.read(fd,65536)
            assert part, bytes(buf[-500:])
            buf.extend(part)
        assert marker in buf, (key,marker,buf[-450:])
        return buf
    try:
        resize(100,36)
        os.close(ready)
        os.write(go,b"1")
        os.close(go)
        frame(None,b"1/3  zoom")
        pages=frame(b"t",b"Pages")
        assert b"Page 3" in pages
        token={"kitty":b"a=T,","sixel":b"\x1bP","iterm2":b"1337;File="}.get(protocol)
        if token: assert pages.count(token)==4
        moved=frame(b"j",b"2/3")
        if token: assert token not in moved
        frame(b"\r",b"2/3  zoom")
        frame(b"\x1b[<0;6;25M",b"3/3  zoom")
        title=b"Chapter Two" if bookmarks else b"No bookmarks"
        outline=frame(b"o",title)
        if bookmarks: assert b"2   Chapter Two" in outline
        frame(b"\x1b[A",b"2/3" if bookmarks else b"Page 2")
        frame(b"\r",b"2/3  zoom")
        frame(b"\x1b[<0;5;3M",b"1/3  zoom")
        frame(b"\t",b"Enter jump")
        frame(b"\x1b[D",b"Pages")
        frame(b"\x1b[<65;2;8M",b"2/3")
        frame(b"\r",b"2/3  zoom")
        resize(22,10)
        assert b"Pages" not in frame(None,b"2/3")
        resize(100,36)
        frame(None,b"Pages")
        frame(b"\x1b",b"2/3  zoom")
        os.write(fd, b"q")
        # Darwin drains the slave on close. Read the reset before waiting.
        tail = bytearray()
        while b"\x1b[?1049l" not in tail:
            assert select.select([fd],[],[],5)[0], tail[-200:]
            part = os.read(fd,65536)
            assert part, tail[-200:]
            tail.extend(part)
        _,status=os.waitpid(pid,0)
        pid=None
        assert status==0
        print("PASS",protocol,"bookmarks" if bookmarks else "fallback")
    finally:
        os.close(fd)
        if pid:
            try: os.kill(pid,signal.SIGKILL)
            except ProcessLookupError: pass
            os.waitpid(pid,0)

if __name__=="__main__":
    binary=str(Path(sys.argv[1] if len(sys.argv)>1 else "target/release/leafpdf").resolve())
    with tempfile.TemporaryDirectory() as tmp:
        pdf=Path(tmp)/"test.pdf"
        fixture(pdf,True)
        for protocol in ["sixel","kitty","iterm2","symbols"]:
            exercise(binary,pdf,protocol,True)
        fixture(pdf)
        exercise(binary,pdf,"sixel",False)
