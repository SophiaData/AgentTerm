# Inspect the MSVC application binary's embedded manifest.
# This does not launch agentterm.exe and is not GUI acceptance.
$ErrorActionPreference = "Stop"

Write-Output "---- rustc -vV ----"
rustc -vV
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

cargo build --manifest-path src-tauri/Cargo.toml --bin agentterm
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$exe = Join-Path (Get-Location) "src-tauri\target\debug\agentterm.exe"
if (-not (Test-Path -LiteralPath $exe)) {
    throw "missing $exe"
}

$kits = Join-Path ${env:ProgramFiles(x86)} "Windows Kits\10\bin"
$mt = Get-ChildItem -Path $kits -Recurse -Filter mt.exe -ErrorAction SilentlyContinue |
    Where-Object { $_.FullName -match '\\x64\\mt.exe$' } |
    Sort-Object FullName -Descending |
    Select-Object -First 1
if (-not $mt) {
    throw "mt.exe not found under $kits"
}

$out = Join-Path ([System.IO.Path]::GetTempPath()) "agentterm.manifest.xml"
& $mt.FullName -nologo "-inputresource:$exe;#1" "-out:$out"
if ($LASTEXITCODE -ne 0) { throw "mt.exe exit $LASTEXITCODE" }

$text = Get-Content -Raw -LiteralPath $out
if ($text -notmatch 'Microsoft\.Windows\.Common-Controls' -or $text -notmatch 'version="6\.0\.0\.0"') {
    throw "Common Controls v6 is missing from the manifest of $exe"
}
Write-Output "PASS: $exe embeds Common Controls v6. The executable was not started."

$vswhere = Join-Path ${env:ProgramFiles(x86)} "Microsoft Visual Studio\Installer\vswhere.exe"
if (-not (Test-Path -LiteralPath $vswhere)) {
    throw "vswhere.exe not found"
}
$dumpbin = & $vswhere -latest -find "VC\Tools\MSVC\*\bin\Hostx64\x64\dumpbin.exe" | Select-Object -First 1
if (-not $dumpbin) {
    throw "dumpbin.exe not found"
}
$imports = & $dumpbin /DEPENDENTS $exe
if ($LASTEXITCODE -ne 0) { throw "dumpbin exit $LASTEXITCODE" }
$loader = $imports | Select-String -Pattern "WebView2Loader.dll" -SimpleMatch
if ($loader) {
    throw "agentterm.exe imports WebView2Loader.dll; an isolated copy must include that DLL"
}
Write-Output "PASS: agentterm.exe does not import WebView2Loader.dll. This is not a GUI launch."
