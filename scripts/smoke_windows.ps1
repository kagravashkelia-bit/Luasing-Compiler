# Smoke test a Windows lsgc release asset:
#   powershell -File scripts/smoke_windows.ps1 <asset> <x86_64|arm64> <version>
# Runs `--version` and compiles + runs a small hello program with the asset.
# Every execution of the asset is bounded by a hard timeout and its exit code
# is checked, so an asset that hangs or crashes fails the smoke in seconds
# instead of consuming the job timeout.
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
function QuoteArg([string]$a) {
    if ($a -eq '' -or $a -match '[\s"]') { return '"' + ($a -replace '"', '\"') + '"' }
    return $a
}
# Run one child process under a timeout. On timeout the whole process tree is
# killed and Code is -1; the async output readers get their own bound so a
# killed child holding the pipes cannot block this function either.
function Invoke-Smoke([string]$exe, [string]$argLine, [int]$timeoutMs) {
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $exe
    $psi.Arguments = $argLine
    $psi.UseShellExecute = $false
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $p = New-Object System.Diagnostics.Process
    $p.StartInfo = $psi
    [void]$p.Start()
    $outTask = $p.StandardOutput.ReadToEndAsync()
    $errTask = $p.StandardError.ReadToEndAsync()
    $timedOut = $false
    if (-not $p.WaitForExit($timeoutMs)) {
        $timedOut = $true
        try { & taskkill.exe /PID $p.Id /T /F 2>&1 | Out-Null } catch {}
        try { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue } catch {}
        try { [void]$p.WaitForExit(2000) } catch {}
        $code = -1
    } else {
        $p.WaitForExit()
        $code = $p.ExitCode
    }
    $so = ''
    $se = ''
    try { if ($outTask.Wait(2000)) { $so = $outTask.Result } } catch {}
    try { if ($errTask.Wait(2000)) { $se = $errTask.Result } } catch {}
    return [pscustomobject]@{ Out = $so; Err = $se; Code = $code; TimedOut = $timedOut }
}
$tmp = Join-Path ([System.IO.Path]::GetTempPath()) ("lsgc-smoke-" + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Force -Path $tmp | Out-Null
try {
    $assetPath = (Resolve-Path $Asset).Path
    $v = Invoke-Smoke $assetPath '--version' 30000
    if ($v.TimedOut) {
        Write-Host 'smoke: --version timed out after 30s'
        exit 1
    }
    $got = (($v.Out + $v.Err) -replace "`r", '').Trim()
    Write-Host "smoke: --version -> $got"
    if ($v.Code -ne 0) {
        Write-Host "smoke: --version failed (exit $($v.Code))"
        exit 1
    }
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
    $c = Invoke-Smoke $assetPath ((QuoteArg $src) + ' --target win-x64 -o ' + (QuoteArg $exe)) 30000
    if ($c.TimedOut) {
        Write-Host 'smoke: compiling hello timed out after 30s'
        exit 1
    }
    if ($c.Code -ne 0) {
        Write-Host "smoke: compiling hello failed (exit $($c.Code)):"
        Write-Host ($c.Out + $c.Err)
        exit 1
    }
    if (-not (Test-Path $exe)) {
        Write-Host 'smoke: compiling hello produced no executable'
        exit 1
    }
    $h = Invoke-Smoke $exe '' 10000
    if ($h.TimedOut) {
        Write-Host 'smoke: hello timed out after 10s'
        exit 1
    }
    $out = ($h.Out + $h.Err).Replace("`r", '').TrimEnd("`n")
    if ($h.Code -ne 0) {
        Write-Host "smoke: hello failed (exit $($h.Code)): [$out]"
        exit 1
    }
    if ($out -ne "hola`n5") {
        Write-Host ("smoke: hello printed [" + $out + "], expected [hola / 5]")
        exit 1
    }
    Write-Host "smoke: OK windows-$Arch"
    exit 0
} finally {
    Remove-Item $tmp -Recurse -Force -ErrorAction SilentlyContinue
}
