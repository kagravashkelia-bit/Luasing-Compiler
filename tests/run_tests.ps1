# run_tests.ps1 - Luasing (lsgc) test suite.
#
# Usage:
#   powershell -ExecutionPolicy Bypass -File tests/run_tests.ps1
#
# Requires lsgc.exe in the repo root (or the release binary) and, for the
# bare-metal test, QEMU with edk2 firmware in C:\Program Files\qemu.
# Generated programs and temporary data go in tests/out (cleared at startup).
$ErrorActionPreference = 'Continue'
$lf = [string][char]10
$root = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
$tests = Join-Path $root 'tests'
$out = Join-Path $tests 'out'
Set-Location $root
$candidates = @((Join-Path $root 'lsgc.exe'), (Join-Path $root 'target\x86_64-pc-windows-gnu\release\lsgc.exe'))
$lsgc = $candidates | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $lsgc) { Write-Host 'lsgc.exe not found; build with cargo build --release' -ForegroundColor Red; exit 2 }
Write-Host "compiler: $lsgc"
Remove-Item $out -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force -Path $out | Out-Null

$pass = 0
$fail = 0
$failed = New-Object System.Collections.ArrayList
function Check([string]$name, [bool]$cond, [string]$detail) {
    if ($cond) { $script:pass++; Write-Host ("  OK   " + $name) -ForegroundColor Green }
    else { $script:fail++; [void]$script:failed.Add($name); Write-Host ("  FAIL  " + $name + " -> " + $detail) -ForegroundColor Red }
}
function Compile([string]$src, [string]$dst, [string]$target = 'win-x64') {
    $text = & $lsgc $src -o $dst --target $target 2>&1 | Out-String
    $code = $LASTEXITCODE
    $flat = ($text -replace '\s+', ' ').Trim()
    return [pscustomobject]@{ Ok = ($code -eq 0); Text = $flat; Code = $code }
}
function RunExe([string]$exe) {
    $text = & $exe 2>&1 | Out-String
    $code = $LASTEXITCODE
    $text = $text.Replace([string][char]13, '').TrimEnd([char[]](10, 13, 32))
    return [pscustomobject]@{ Text = $text; Code = $code }
}
function CheckLines([string]$name, [string]$actual, [string[]]$want) {
    $expected = ($want -join $lf)
    Check $name ($actual -eq $expected) ("output='" + $actual + "' expected='" + $expected + "'")
}

Write-Host '== language and execution (win-x64) =='
$lang = [ordered]@{
    'flow'       = @('19', '5', 'medium');
    'flow5'      = @('10', '8', '3', '0', '9', '1', '10', '0', '1', '2', '99', '6', 'zero', 'small', 'neg', 'other', '1', 'six', '0', '2', '12');
    'arith'      = @('3', '-3', '1', '-1', '1048576', '-4', '15', '9', '-4', '3');
    'arrays'     = @('6', '112', '7');
    'strs'       = @('11', 'equal', 'AB');
    'assignexpr' = @('7', '42');
    'recursion'  = @('3628800', '21');
    'constfold'  = @('-3', '-1', '-1', '-3', '-7', '0', '3', '-1', '1', '0', '-4', '-2', '-3', '1', '-4611686018427387904', '-2', '0', '6', '15', 'folded', '10', '0', '0', '1');
    'printargs'  = @('a1trueb', 'xfalsey', 'true', 'false', '12truez');
    'compound'   = @('22', '7', '0');
    'textops'    = @('hello world', 'true', 'true', 'n=42', 'true', 'true', 'true', '6', '-1', '01234');
    'bigframe'   = @('42', '7', '99', '0');
    'conversions' = @('x', '123', '-45', '7', '0', '7', '0', '0', '7', '9223372036854775807', '-9223372036854775808', 'true', 'true', 'true', 'true', '48', '1', '16', 'ff', '0', 'ffffffffffffffff', 'beef', 'fffffffffffffffe', '101', '0', '1010');
    'split'      = @('4', '[a][bb][][ccc]', '[]', '[a][b][]', '[abc]', '[a][b]', '[no separator]', '2', '0', '1', '2', '1');
    'compare'    = @('true', 'true', 'false', 'true', 'true', 'true', 'true', 'true', 'true', 'true', 'true', 'true', 'if ok');
    'intarrays'  = @('10', '-20', '40', '406', '107', '7', '499500');
    'reals'      = @('3.5', '3', '0.5', '0.5', '-1.5', '1.5', 'true', 'true', '150', '1234.5', '0.3');
    'mutscalar'  = @('42', '43', '2.5', 'true', 'false', '30', '2', '1', '10', '12', '105');
    'consts'     = @('42', 'luasing', 'true', '7', '7', '8', '9')
    'pointers'   = @('10', '20', '25', '26', '10', '3', '30', '2', 'false', 'true', 'true', 'true', '5', 'true', 'hola', '65', '66', 'false', 'true', '8', '8', '1', '8', '16', '24', '8')
    'heap'       = @('false', 'false', '10', '20', '30', '40', 'false', '0', '0', '200', '90', '90', '90', 'false', '18', '123', 'true', 'true')
    'advanced'   = @('7', '17', '20', '33', '1', '9', '2', '9', '1', '99', '16', '99', '2', '7', '24', '65', '16961', '11', '1', 'green', '2', '5', 'true', '42', '14', 'true', '8')
    'records'    = @('103', '1', '111', '10', '20', '30', '18', '3', '9', '11', '14', '24')
}
foreach ($name in $lang.Keys) {
    $src = Join-Path $tests "lang/$name.lsg"
    $exe = Join-Path $out "$name.exe"
    $c = Compile $src $exe
    if (-not $c.Ok) { Check "$name compiles" $false $c.Text; continue }
    $r = RunExe $exe
    Check "$name exits with 0" ($r.Code -eq 0) "code=$($r.Code)"
    CheckLines "$name output" $r.Text $lang[$name]
}

Write-Host '== filesystem, environment and time (win-x64) =='
$env:LSGTEST = 'hello'
$c = Compile (Join-Path $tests 'lang/fsenv.lsg') (Join-Path $out 'fsenv.exe')
if ($c.Ok) {
    $text = & (Join-Path $out 'fsenv.exe') 'tests/out/win_fsdir' 2>&1 | Out-String
    $code = $LASTEXITCODE
    $text = $text.Replace([string][char]13, '').TrimEnd([char[]](10, 13, 32))
    Check 'fsenv exits with 0' ($code -eq 0) "code=$code"
    CheckLines 'filesystem/env/time' $text @('0', 'true', 'true', 'true', '5', 'true', 'true', 'true', 'true', '0', '0', 'false', 'true', 'hello', '0', 'true', '5', 'true', 'true')
} else { Check 'fsenv compiles' $false $c.Text }
Remove-Item Env:LSGTEST -ErrorAction SilentlyContinue

Write-Host '== foreign tasks (win-x64) =='
$c = Compile (Join-Path $tests 'lang/ffi.lsg') (Join-Path $out 'ffi.exe')
if ($c.Ok) {
    $r = RunExe (Join-Path $out 'ffi.exe')
    CheckLines 'foreign kernel32 calls' $r.Text @('true', 'true')
} else { Check 'ffi compiles' $false $c.Text }

Write-Host '== large inputs and recursion limits =='
$c = Compile (Join-Path $tests 'security/fuzz_many_funcs.lsg') (Join-Path $out 'many.exe')
if ($c.Ok) { $r = RunExe (Join-Path $out 'many.exe'); Check '500 functions' ($r.Text -eq '500') $r.Text } else { Check '500 functions compiles' $false $c.Text }
$c = Compile (Join-Path $tests 'security/fuzz_big_string.lsg') (Join-Path $out 'bigstr.exe')
if ($c.Ok) {
    $r = RunExe (Join-Path $out 'bigstr.exe')
    Check '80 KB string' (($r.Text.Length -eq 80000) -and ($r.Text.Substring(0, 4) -eq 'abab') -and ($r.Code -eq 0)) ("length=" + $r.Text.Length)
} else { Check '80 KB string compiles' $false $c.Text }
$c = Compile (Join-Path $tests 'security/fuzz_deep_call.lsg') (Join-Path $out 'deepcall.exe')
if ($c.Ok) {
    $r = RunExe (Join-Path $out 'deepcall.exe')
    Check 'deep recursion traps with 75' ($r.Code -eq 75) "code=$($r.Code)"
} else { Check 'deep recursion compiles' $false $c.Text }

Write-Host '== compiler rejections =='
$rejects = [ordered]@{
    'sec_ptr'           = 'is not an array';
    'sec_ffi'           = "only 'task' functions";
    'sec_asm'           = 'unknown function: asm';
    'sec_cmd'           = '__rt_vault_login';
    'sec_import'        = 'unknown function: import';
    'sec_syscall'       = 'unknown function: syscall';
    'sec_builtin_name'  = 'reserved';
    'sec_deep'          = 'nesting too deep';
    'sec_huge'          = 'array too large';
    'sec_bigframe'      = 'stack frame';
    'err_imut'          = 'not mutable';
    'err_param'         = 'not mutable';
    'fuzz_huge2'        = 'out of range';
    'fuzz_bad_escape'   = 'unknown escape';
    'fuzz_nul_str'      = 'NUL';
    'fuzz_unterminated' = 'unclosed';
    'fuzz_index_nonint' = 'index must be';
    'fuzz_empty_file'   = 'has no functions';
    'fuzz_only_comment' = 'has no functions';
    'sec_dup_fn'        = 'duplicate function';
    'sec_rt_name'       = 'unknown function: __rt_trap';
    'sec_fn_internal'   = 'unknown function: __fn_0';
    'sec_assign_const'  = 'is ''constant''';
    'sec_nothing_arg'   = 'expected an expression';
    'sec_wrong_return'  = 'return value: expected integer';
    'sec_if_int'        = "the 'if' condition must be 'boolean'";
    'sec_bool_shift'    = 'only accept ''integer''';
    'sec_text_cmp'      = 'same type';
    'sec_text_lt'       = 'ordering comparisons only accept'
}
foreach ($name in $rejects.Keys) {
    $src = Join-Path $tests "security/$name.lsg"
    $exe = Join-Path $out "$name.exe"
    Remove-Item $exe -Force -ErrorAction SilentlyContinue
    $c = Compile $src $exe
    $msg = $c.Text -match [regex]::Escape($rejects[$name])
    Check "rejects $name" ((-not $c.Ok) -and $msg -and -not (Test-Path $exe)) $c.Text
}
$bad = Join-Path $out 'bad_utf8.lsg'
[System.IO.File]::WriteAllBytes($bad, [byte[]](0x66, 0x6e, 0x20, 0x6d, 0xff, 0xfe, 0x00, 0x7b, 0x7d))
$c = Compile $bad (Join-Path $out 'bad_utf8.exe')
Check 'rejects non-UTF-8 source' ((-not $c.Ok) -and ($c.Text -match 'UTF-8')) $c.Text

Write-Host '== runtime security =='
$traps = [ordered]@{ 'sec_index_text' = 70; 'sec_oob' = 70; 'sec_oob_neg' = 70; 'sec_div0' = 71; 'sec_shift' = 72; 'sec_div0_const' = 71; 'sec_rem0_const' = 71; 'sec_shift_const' = 72; 'sec_min_div' = 71; 'sec_const_oob' = 70; 'sec_const_oob_neg' = 70; 'sec_idx_overflow' = 70; 'sec_compound_div0' = 71; 'sec_compound_shift' = 72; 'sec_int_oob' = 70; 'sec_int_oob_neg' = 70; 'sec_int_store_oob' = 70; 'sec_null' = 76; 'sec_double_free' = 77 }
foreach ($name in $traps.Keys) {
    $exe = Join-Path $out "$name.exe"
    $c = Compile (Join-Path $tests "security/$name.lsg") $exe
    if (-not $c.Ok) { Check "$name compiles" $false $c.Text; continue }
    $r = RunExe $exe
    Check "$name aborts with $($traps[$name])" ($r.Code -eq $traps[$name]) "code=$($r.Code)"
}

Write-Host '== vault: correctness and tampering =='
$vaultOk = @('0', '0', '1', '1', '1', '-5', '-5', '-5', '-1', '-5')
$c = Compile (Join-Path $tests 'vault/vault_ok.lsg') (Join-Path $out 'vault_ok.exe')
if ($c.Ok) {
    $r = RunExe (Join-Path $out 'vault_ok.exe')
    CheckLines 'vault: passwords and lengths' $r.Text $vaultOk
    $file = Join-Path $out 'vault_ok.bin'
    Check 'vault: 124-byte file' ((Test-Path $file) -and ((Get-Item $file).Length -eq 124)) 'wrong size'
    if (Test-Path $file) {
        $bytes = [System.IO.File]::ReadAllBytes($file)
        $magic = [System.Text.Encoding]::ASCII.GetString($bytes, 0, 8)
        Check 'vault: LSGVAULT header' ($magic -eq 'LSGVAULT') $magic
        $plain = New-Object byte[] 64
        $plain[0] = 97; $plain[1] = 98; $plain[2] = 99
        $leak = $false
        for ($i = 0; $i + 64 -le $bytes.Length; $i++) {
            $same = $true
            for ($k = 0; $k -lt 64; $k++) { if ($bytes[$i + $k] -ne $plain[$k]) { $same = $false; break } }
            if ($same) { $leak = $true }
        }
        Check 'vault: no plaintext password' (-not $leak) 'plaintext password found'
    }
} else { Check 'vault_ok compiles' $false $c.Text }

$vaultTamper = @('0', '124', '1', '1', '-7', '-7', '-6', '-6')
$c = Compile (Join-Path $tests 'vault/vault_tamper.lsg') (Join-Path $out 'vault_tamper.exe')
if ($c.Ok) {
    $r = RunExe (Join-Path $out 'vault_tamper.exe')
    CheckLines 'vault: tag, ciphertext, format and size' $r.Text $vaultTamper
} else { Check 'vault_tamper compiles' $false $c.Text }

Write-Host '== security audit (attack.lsg) =='
$c = Compile (Join-Path $tests 'attack/attack.lsg') (Join-Path $out 'attack.exe')
if ($c.Ok) {
    $t = [System.Diagnostics.Stopwatch]::StartNew()
    $r = RunExe (Join-Path $out 'attack.exe')
    $t.Stop()
    Write-Host ("  duration: " + [int]$t.Elapsed.TotalSeconds + " s")
    $need = @(
        'create: 0', 'correct: 0', 'bit_flipped: 1', 'empty: -5', '64_bytes: 1',
        'extra_nul: 1', 'bytes_read: 124', 'missing: -1', 'garbage: -6', 'bruteforce_512: 0')
    $missing = @($need | Where-Object { $r.Text -notmatch [regex]::Escape($_) })
    Check 'audit: only the correct password enters' ($missing.Count -eq 0) ($r.Text -replace $lf, ' | ')
} else { Check 'attack compiles' $false $c.Text }

Write-Host '== repository examples =='
$c = Compile (Join-Path $root 'examples/hola.lsg') (Join-Path $out 'hola.exe')
if ($c.Ok) {
    $r = RunExe (Join-Path $out 'hola.exe')
    $size = (Get-Item (Join-Path $out 'hola.exe')).Length
    Check 'hello example compiles and runs' (($r.Text -match '2 \+ 3 = 5') -and ($r.Code -eq 0)) $r.Text
    Check 'minimal binary (< 16 KiB)' ($size -lt 16384) "size=$$size"
} else { Check 'hello example compiles' $false $c.Text }
$c = Compile (Join-Path $root 'examples/caja.lsg') (Join-Path $out 'caja.exe')
Check 'vault example compiles' $c.Ok $c.Text

Write-Host '== bare metal (UEFI) =='
$qemu = 'C:\Program Files\qemu\qemu-system-x86_64.exe'
$fw = 'C:\Program Files\qemu\share\edk2-x86_64-code.fd'
$efi = Compile (Join-Path $tests 'uefi/uefi_input.lsg') (Join-Path $out 'uefi_input.efi') 'uefi-x64'
Check 'uefi-x64 target compiles' $efi.Ok $efi.Text
$efi2 = Compile (Join-Path $tests 'uefi/uefi_pointers.lsg') (Join-Path $out 'uefi_pointers.efi') 'uefi-x64'
Check 'uefi-x64 pointers/heap compiles' $efi2.Ok $efi2.Text
if ($efi.Ok -and (Test-Path $qemu) -and (Test-Path $fw)) {
    $boot = Join-Path $out 'uefi_boot'
    New-Item -ItemType Directory -Force -Path (Join-Path $boot 'EFI/BOOT') | Out-Null
    Copy-Item (Join-Path $out 'uefi_input.efi') (Join-Path $boot 'EFI/BOOT/BOOTX64.EFI') -Force
    Copy-Item 'C:\Program Files\qemu\share\edk2-x86_64-code.fd' (Join-Path $out 'edk2-code.fd') -Force
    Copy-Item 'C:\Program Files\qemu\share\edk2-i386-vars.fd' (Join-Path $out 'edk2-vars.fd') -Force
    $log = Join-Path $out 'uefi_serial.log'
    $port = Get-Random -Minimum 5600 -Maximum 5699
    $args = @(
        '-drive', ('if=pflash,format=raw,unit=0,readonly=on,file=' + (Join-Path $out 'edk2-code.fd')),
        '-drive', ('if=pflash,format=raw,unit=1,file=' + (Join-Path $out 'edk2-vars.fd')),
        '-drive', ('file=fat:rw:' + $boot + ',format=raw'),
        '-net', 'none', '-display', 'none',
        '-serial', ('file:' + $log),
        '-monitor', ('tcp:127.0.0.1:' + $port + ',server,nowait'),
        '-no-reboot')
    $p = Start-Process -FilePath $qemu -PassThru -WindowStyle Hidden -ArgumentList $args
    try {
        Start-Sleep -Seconds 10
        $cl = New-Object System.Net.Sockets.TcpClient('127.0.0.1', $port)
        $st = $cl.GetStream()
        $wr = New-Object System.IO.StreamWriter($st)
        $wr.AutoFlush = $true
        foreach ($key in @('sendkey h', 'sendkey i', 'sendkey ret')) { $wr.WriteLine($key); Start-Sleep -Milliseconds 200 }
        Start-Sleep -Seconds 2
        $wr.WriteLine('quit')
        Start-Sleep -Milliseconds 500
        $cl.Close()
    } catch { Write-Host ("  warning: could not inject keys: " + $_) }
    Start-Sleep -Seconds 2
    if ($p.HasExited -and $p.ExitCode -ne 0) {
        Write-Host ('  warning: QEMU exited with code ' + $p.ExitCode)
        $err = Join-Path $out 'qemu.log'
        if (Test-Path $err) { (Get-Content $err -Raw).Split([char]10) | Select-Object -Last 5 | ForEach-Object { Write-Host ('    qemu: ' + $_) } }
    }
    if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue }
    $text = ''
    if (Test-Path $log) { $text = (Get-Content $log -Raw).Replace([string][char]13, '') }
    Check 'uefi: writes to console' ($text -match 'Name\? ') ($text -replace $lf, ' | ')
    Check 'uefi: read_line reads the keyboard' ($text -match 'Hi hi len=2') ($text -replace $lf, ' | ')
} else { Write-Host '  (no QEMU or edk2: skipping real boot)' }

Write-Host ''
Write-Host ("result: " + $pass + " passed, " + $fail + " failed")
if ($fail -gt 0) { foreach ($n in $failed) { Write-Host ("  failure: " + $n) -ForegroundColor Red }; exit 1 }
exit 0