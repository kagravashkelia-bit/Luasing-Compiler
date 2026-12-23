# Smoke test a Windows lsgc release asset:
#   powershell -File scripts/smoke_windows.ps1 <asset> <x86_64|arm64> <version>
# Runs `--version` and compiles + runs a small hello program with the asset.
# The arm64 asset cannot run on an x86-64 runner, so execution is reported as
# a skip there (scripts/verify_asset.py still inspects the PE image).
param(
    [Parameter(Mandatory = $true)][string]$Asset,
    [Parameter(Mandatory = $true)][string]$Arch,
    [Parameter(Mandatory = $true)][string]$Version
)
$ErrorActionPreference = 'Stop'
if ($Arch -ne 'x86_64') {
    Write-Host "smoke: SKIP $Arch execution (no $Arch emulator on this runner)"
    exit 0
}
$tmp = Join-Path ([System.IO.Path]::GetTempPath()) ("lsgc-smoke-" + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Force -Path $tmp | Out-Null
try {
    $assetPath = (Resolve-Path $Asset).Path
    $got = (& $assetPath --version 2>&1 | Out-String).Trim()
    Write-Host "smoke: --version -> $got"
    if ($got -ne "lsgc $Version") {
        Write-Host "smoke: expected [lsgc $Version], got [$got]"
        exit 1
    }
    $src = Join-Path $tmp 'hello.lsg'
    $exe = Join-Path $tmp 'hello.exe'
    @(
        'task main()',
        '    say("hola")',
        '    say(2 + 3)',
        'end'
    ) | Set-Content -Encoding Ascii -Path $src
    & $assetPath $src --target win-x64 -o $exe 2>&1 | Out-String | Write-Host
    if (-not (Test-Path $exe)) {
        Write-Host 'smoke: compiling hello produced no executable'
        exit 1
    }
    $out = (& $exe 2>&1 | Out-String).Replace("`r", "").TrimEnd("`n")
    if ($out -ne "hola`n5") {
        Write-Host ("smoke: hello printed [" + $out + "], expected [hola / 5]")
        exit 1
    }
    Write-Host "smoke: OK windows-$Arch"
    exit 0
} finally {
    Remove-Item $tmp -Recurse -Force -ErrorAction SilentlyContinue
}
