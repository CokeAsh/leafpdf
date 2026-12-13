"""Exercise the single-argument remote mode without a network dependency."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile
from smoke import exercise, fixture

binary = str(Path(sys.argv[1] if len(sys.argv)>1 else "target/release/leafpdf").resolve())
with tempfile.TemporaryDirectory() as directory:
    root = Path(directory)
    pdf = root / "课程 O'Brien $(echo wrong).pdf"
    fixture(pdf)
    # Execute the same command string a POSIX login shell would receive.
    client = root / "ssh"
    client.write_text("""#!/bin/sh
set -eu
test "$1" = -T
if test "$#" = 6; then
    test "$2" = -p
    test "$3" = 223
    printf p >> "$CALLS"
    shift 2
fi
test "$2" = --
test "$3" = work
test "$#" = 4
printf x >> "$CALLS"
sh -c "$4"
exit "${TRANSFER_STATUS:-0}"
""")
    client.chmod(0o700)
    os.environ["PATH"] = directory + os.pathsep + os.environ["PATH"]
    calls = root / "calls"
    os.environ["CALLS"] = str(calls)
    remote = "work:" + str(pdf)
    exercise(binary, remote)
    assert calls.read_text() == "x", "page turns must not fetch the PDF again"
    exercise(binary, remote, args=["-P","223"])
    assert calls.read_text() == "xpx"
    for port in ("0", "65536", "invalid"):
        bad = subprocess.run([binary, "-P", port, remote], capture_output=True, timeout=5)
        assert bad.returncode and b"1-65535" in bad.stderr
    assert calls.read_text() == "xpx"
    # Even a valid-looking PDF must not be opened after a failed transfer.
    failed = subprocess.run([binary, remote], capture_output=True, timeout=5,
                            env={**os.environ, "TRANSFER_STATUS": "1"})
    assert failed.returncode and b"SSH transfer" in failed.stderr
    print("PASS: one transfer, quoted remote filename, failed SSH exit")
