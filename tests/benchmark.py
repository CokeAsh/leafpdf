"""Compare time to first complete frame and its bytes across LeafPDF builds."""
import argparse
import fcntl
import math
import os
from pathlib import Path
import pty
import select
import signal
from statistics import median
import struct
import tempfile
import termios
import time
from smoke import fixture

def bench(binary, path, pause, drag, protocol, mbps=0, rtt=0, wheel=False):
    pid, fd = pty.fork()
    if pid == 0:
        if mbps or rtt:
            os.environ["SSH_TTY"] = os.ttyname(0)
        os.environ["LEAFPDF_PROTOCOL"] = protocol
        os.environ["LEAFPDF_CELL"] = "12x20"
        # Start after the parent has set this PTY size, never at fallback 80x24.
        os.read(0, 1)
        os.execv(binary, [binary, str(path)])
    prefix, suffix = {"sixel": (b"\x1bP", b"\x1b\\"),
                      "kitty": (b"\x1b_G", b"\x1b\\"),
                      "iterm2": (b"\x1b]1337;", b"\x07")}[protocol]
    def frame(key, marker):
        start = time.monotonic()
        if rtt:
            time.sleep(rtt/2000)
        os.write(fd, key)
        delivery = 0
        buf = bytearray()
        while not buf.endswith(b"\x1b[?2026l") or marker not in buf:
            if not select.select([fd], [], [], 8)[0]:
                raise TimeoutError(marker)
            data = os.read(fd, 65536)
            buf.extend(data)
            # Serialize PTY bytes at the selected rate, overlapping rendering
            # and delivery. This models a link, not encryption or client GPU.
            if mbps:
                delivery = max(delivery, time.monotonic()) + len(data)*8/(mbps*1e6)
                time.sleep(max(0, delivery-time.monotonic()))
        if rtt:
            time.sleep(rtt/2000)
        elapsed = (time.monotonic()-start)*1000
        start_image = buf.index(prefix)
        end_image = buf.rindex(suffix) + len(suffix)
        return (elapsed, end_image-start_image, buf.count(b"\x1b[2J"))
    try:
        fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", 64, 220, 0, 0))
        first = frame(b"\n", b" 1/")
        if pause: time.sleep(pause)
        next_frame = frame(b"j", b" 2/")
        zoom = frame(b"+", b"zoom 2")
        moves = []
        if drag:
            os.write(fd, b"\x1b[<0;110;45M")
            for y in range(44, 29, -1):
                moves.append(frame(f"\x1b[<32;110;{y}M".encode(), prefix))
            os.write(fd, b"\x1b[<0;110;30m")
        burst = None
        if wheel:
            # The synthetic landscape page overflows vertically at zoom 2.
            # Seven steps reach its bottom and the eighth turns to page 3.
            burst = frame(b"\x1b[<65;50;20M"*8, b" 3/3 ")
        os.write(fd, b"q")
        os.waitpid(pid,0)
        pid = None
        return (first,next_frame,zoom,moves,burst)
    finally:
        os.close(fd)
        if pid is not None:
            try: os.kill(pid,signal.SIGKILL)
            except ProcessLookupError: pass
            os.waitpid(pid,0)

if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("binaries", nargs="+")
    parser.add_argument("--pdf", type=Path, help="PDF with at least two pages")
    parser.add_argument("--runs", type=int, default=20)
    parser.add_argument("--pause", type=float, default=0, help="seconds before next page")
    parser.add_argument("--wheel", action="store_true", help="measure an eight-tick wheel burst on the synthetic PDF")
    parser.add_argument("--drag", action="store_true", help="measure 15 consecutive pointer moves")
    parser.add_argument("--protocol", choices=["sixel","kitty","iterm2"], default="sixel")
    parser.add_argument("--mbps", type=float, default=0, help="simulate SSH link in Mbit/s")
    parser.add_argument("--rtt", type=float, default=0, help="simulate round trip in ms")
    args = parser.parse_args()
    if args.wheel and (args.pdf or args.drag):
        parser.error("--wheel uses the default fixture without --drag")
    if args.mbps < 0 or args.rtt < 0:
        parser.error("link speed and latency must be nonnegative")
    with tempfile.TemporaryDirectory() as directory:
        pdf = args.pdf or Path(directory)/"benchmark.pdf"
        if not args.pdf:
            fixture(pdf)
        for arg in args.binaries:
            binary = str(Path(arg).resolve())
            runs = [bench(binary, pdf, args.pause, args.drag, args.protocol, args.mbps, args.rtt, args.wheel) for _ in range(args.runs)]
            print(binary, len(runs), "runs")
            cases = [(0,"first"), (1,"next"), (2,"zoom")]
            if args.wheel:
                cases.append((4,"wheel"))
            for i, name in cases:
                times = sorted(run[i][0] for run in runs)
                p95 = times[math.ceil(len(times)*0.95)-1]
                size = median(run[i][1] for run in runs)
                print(f"{name:6} median {median(times):5.1f} ms  p95 {p95:5.1f} ms  "
                      f"{size:8.0f} {args.protocol} bytes")
            if args.drag:
                moves = [m for run in runs for m in run[3]]
                times = sorted(m[0] for m in moves)
                clears = sum(m[2] for m in moves)
                print(f"drag   median {median(times):5.1f} ms  p95 {times[math.ceil(len(times)*.95)-1]:5.1f} ms  "
                      f"{clears} full clears in {len(moves)} moves")
