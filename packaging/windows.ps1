$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
Set-Location "$PSScriptRoot/.."
function Get-VerifiedFile($url,$path,$digest) {
    curl.exe --retry 3 -fsSL $url -o $path
    if ((Get-FileHash $path).Hash -ne $digest) { throw "Bad digest for $path" }
}
$dist = "target/leafpdf-windows-x86_64"
New-Item -Force -ItemType Directory $dist,target/pdfium | Out-Null
Get-VerifiedFile 'https://github.com/bblanchon/pdfium-binaries/releases/download/chromium/8206/pdfium-win-x64.tgz' 'target/pdfium.tgz' '6b24b1d1247e2471ef90042546ec8500bffc3d6948b03c367bc148e87dd45489'
Get-VerifiedFile 'https://github.com/ebiggers/libdeflate/releases/download/v1.27/libdeflate-1.27-windows-x86_64-bin.zip' 'target/deflate.zip' 'f83d4ed8865b7b57bee8400d4039384cd0582ac2d9619ef6751485494fadb045'
tar -xf target/pdfium.tgz -C target/pdfium
Expand-Archive -Force target/deflate.zip target/deflate
Copy-Item target/pdfium/bin/pdfium.dll,target/deflate/libdeflate.dll,README.md $dist
Copy-Item -Recurse -Force target/pdfium/licenses "$dist/licenses"
Copy-Item target/pdfium/LICENSE "$dist/licenses/PDFium.txt"
Copy-Item target/deflate/COPYING.txt "$dist/licenses/libdeflate.txt"
$env:PATH = "$(Resolve-Path $dist);$env:PATH"
$env:LEAFPDF_FIXTURE = 'target/示例.pdf'
python -c "from pathlib import Path; import sys,os; sys.path.insert(0,'tests'); from fixture import fixture; fixture(Path(os.environ['LEAFPDF_FIXTURE']),True)"
cargo test -- --nocapture
cargo build --release
Copy-Item target/release/leafpdf.exe $dist
& "$dist/leafpdf.exe" --version
Compress-Archive -Force "$dist/*" "$dist.zip"
$hash = (Get-FileHash "$dist.zip").Hash.ToLower()
Set-Content -Encoding ascii "$dist.zip.sha256" "$hash  leafpdf-windows-x86_64.zip"
