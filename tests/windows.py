"""Drive the packaged executable through a Windows pseudoconsole."""
from pathlib import Path
import os
from winpty import PtyProcess

os.environ["LEAFPDF_CELL"] = "10x20"
binary = Path("target/leafpdf-windows-x86_64/leafpdf.exe").resolve()
pdf = Path(os.environ["LEAFPDF_FIXTURE"]).resolve()
proc = PtyProcess.spawn([str(binary), "--symbols", str(pdf)], dimensions=(38, 104))

def expect(marker, key=""):
    if key:
        proc.write(key)
    data = ""
    while marker not in data:
        data = (data + proc.read(8192))[-16384:]
    print("PASS", marker, flush=True)

try:
    expect("1/3")
    expect("2/3", "j")
    expect("Pages", "t")
    expect("Chapter Two", "o")
    proc.write("q")
    assert proc.wait() == 0
finally:
    if proc.isalive():
        proc.terminate(force=True)
