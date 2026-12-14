"""Package an already built x86-64 Linux binary on a Debian/Ubuntu host."""
import hashlib
import os
from pathlib import Path
import platform
import re
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "target/release"
HERE = ROOT / "packaging"
NAME = "leafpdf-linux-x86_64"


def run(*args):
    return subprocess.check_output(args, text=True, env={**os.environ, "LC_ALL":"C", "LD_LIBRARY_PATH":""})


def libraries(binary):
    listing = run("ldd", binary)
    if "not found" in listing:
        raise RuntimeError(listing)
    for line in listing.splitlines():
        match = re.search(r"(/\S+) \(0x", line)
        if match:
            yield Path(match[1])


def notices(app, paths):
    notices = app/"licenses"
    shutil.copytree(ROOT/"licenses", notices)
    shutil.copytree("/usr/share/common-licenses", notices/"common-licenses")
    owners = run("dpkg-query", "-S", *sorted({str(p.resolve()) for p in paths}))
    packages = {line.split(":")[0] for line in owners.splitlines()}
    packages.update(["libdeflate-dev","poppler-data","fonts-droid-fallback","fonts-liberation"])
    if Path("/usr/share/doc/fonts-liberation-sans-narrow/copyright").exists():
        packages.add("fonts-liberation-sans-narrow")
    records = run("dpkg-query","-W","-f=${Package} ${Version} ${source:Package} ${source:Version}\\n",*sorted(packages))
    (notices/"packages.txt").write_text(records)
    for package in packages:
        shutil.copyfile(Path("/usr/share/doc")/package/"copyright", notices/(package+".txt"))


def assemble(app):
    for folder in ["bin","lib","tools","share/fonts","empty"]:
        (app/folder).mkdir(parents=True)
    binaries = [OUT/"leafpdf", Path("/usr/bin/pdftotext"), Path("/usr/bin/chafa")]
    deps = {p for binary in binaries for p in libraries(binary)}
    for path in binaries:
        shutil.copy2(path, app/"bin"/path.name)
    for path in deps:
        shutil.copy2(path, app/"lib"/path.name)
    # Relocate only the packaged copy's fixed-length data directory string.
    # Fail closed if another Poppler build uses a different layout.
    lib, = (app/"lib").glob("libpoppler.so.*")
    old, new = b"/usr/share/poppler\0", b"/proc/self/fd/9/./\0"
    data = lib.read_bytes()
    if len(old) != len(new) or data.count(old) != 1:
        raise RuntimeError("Unrecognized Poppler data directory layout")
    lib.write_bytes(data.replace(old,new))
    shutil.copytree("/usr/share/poppler",app/"share/poppler")
    fonts = Path("/usr/share/fonts/truetype")
    for font in [*sorted((fonts/"liberation").glob("*.ttf")), fonts/"droid/DroidSansFallbackFull.ttf"]:
        shutil.copy2(font,app/"share/fonts"/font.name)
    shutil.copy2(HERE/"fonts.conf", app/"fonts.conf")
    shutil.copy2(HERE/"launch.sh", app/"leafpdf")
    (app/"leafpdf").chmod(0o755)
    for tool in binaries[1:]:
        (app/"tools"/tool.name).symlink_to("../leafpdf")
    notices(app, [*deps,*binaries[1:]])
    for path in ["README.md","Cargo.toml","build.rs"]:
        shutil.copy2(ROOT/path,app/path)
    for directory in ["src","packaging"]:
        shutil.copytree(ROOT/directory,app/directory,ignore=shutil.ignore_patterns("__pycache__"))
    for binary in binaries:
        listing = run(app/"lib/ld-linux-x86-64.so.2","--inhibit-cache","--library-path",app/"lib",
                      "--list",app/"bin"/binary.name)
        for line in listing.splitlines():
            if " => " in line and not line.split(" => ")[1].startswith(str(app/"lib")+"/"):
                raise RuntimeError("External dependency: "+line)
    print(f"Verified {len(deps)} bundled shared objects")


def sha256(path):
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(block)
    return digest.hexdigest()


def package():
    if platform.machine() != "x86_64":
        raise RuntimeError("Expected x86_64 build machine")
    with tempfile.TemporaryDirectory(dir=OUT) as tmp:
        tmp = Path(tmp)
        assemble(tmp/NAME)
        archive = tmp/(NAME+".tar.gz")
        run("tar","--sort=name","--mtime=@0","--owner=0","--group=0","--numeric-owner",
            "-czf",archive,"-C",tmp,NAME)
        archive_digest = sha256(archive)
        header = (HERE/"portable.sh").read_text()
        header = header.replace("@SHA256@",archive_digest).replace("@LINE@",str(header.count("\n")+1))
        exe = tmp/NAME.replace("leafpdf-","portable-")
        with exe.open("wb") as output, archive.open("rb") as source:
            output.write(header.encode())
            shutil.copyfileobj(source, output, length=1024 * 1024)
        exe.chmod(0o755)
        archive.replace(OUT/archive.name)
        exe.replace(OUT/NAME)
        for file, digest in [(OUT/NAME,sha256(OUT/NAME)),(OUT/archive.name,archive_digest)]:
            (OUT/(file.name+".sha256")).write_text(f"{digest}  {file.name}\n")
            print(file,digest)


if __name__ == "__main__":
    package()
