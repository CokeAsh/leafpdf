"""Check the release binary and run its native terminal suites in CI."""
from pathlib import Path
import subprocess
import sys
import tomllib


def verify(binary):
    version = tomllib.loads(Path("Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
    actual = subprocess.check_output([binary, "--version"], text=True, timeout=30).strip()
    if actual != f"leafpdf {version}":
        raise SystemExit(f"Expected leafpdf {version}, got {actual!r} from {binary}")

    suites = ("windows",) if sys.platform == "win32" else (
        "smoke", "protocols", "sidebar", "navigation", "remote",
    )
    failed = []
    for suite in suites:
        print(f"Running {suite} on {actual}", flush=True)
        try:
            subprocess.run([sys.executable, "-u", f"tests/{suite}.py", binary],
                           check=True, timeout=60)
        except (subprocess.CalledProcessError, subprocess.TimeoutExpired) as error:
            print(error, file=sys.stderr)
            failed.append(suite)
    if failed:
        raise SystemExit(f"Terminal tests failed: {', '.join(failed)}")


if __name__ == "__main__":
    verify(Path(sys.argv[1]).resolve(strict=True))
