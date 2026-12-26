# run_tests.ps1 - Luasing (lsgc) test suite for the win-x64 target.
#
# Usage (from anywhere):
#   powershell -ExecutionPolicy Bypass -File tests/run_tests.ps1
#
# Compiler selection: LSGC (if set, resolved against the directory the script
# is invoked from and required to exist), then target\release\lsgc.exe,
# target\x86_64-pc-windows-gnu\release\lsgc.exe, target\debug\lsgc.exe and
# .\lsgc.exe under the repository root.
#
# Covers the language, syntax, security and rejection tables, stdin/CRLF
# pipes, vault, FFI, the attack audit, uefi-x64 compiles and, when QEMU with
# edk2 firmware is installed in C:\Program Files\qemu, the bare-metal UEFI
# boot. Generated programs and temporary data go in tests/out (cleared at
# startup). The run ends with the orphan-test guard.
$ErrorActionPreference = 'Continue'
$lf = [string][char]10
$invokeDir = (Get-Location).Path
$scriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$root = Split-Path -Parent $scriptDir
if (-not [System.IO.Path]::IsPathRooted($root)) { $root = Join-Path $invokeDir $root }
$root = [System.IO.Path]::GetFullPath($root)
$tests = Join-Path $root 'tests'
$out = Join-Path $tests 'out'
Set-Location $root
$candidates = @(
    (Join-Path $root 'target\release\lsgc.exe'),
    (Join-Path $root 'target\x86_64-pc-windows-gnu\release\lsgc.exe'),
    (Join-Path $root 'target\debug\lsgc.exe'),
    (Join-Path $root 'lsgc.exe')
)
if ($env:LSGC) {
    # Resolve a relative LSGC against the invocation directory (not the repo
    # root we just changed into) and fail loudly when it does not exist:
    # silently trying another compiler would test the wrong binary.
    $given = $env:LSGC
    if (-not [System.IO.Path]::IsPathRooted($given)) { $given = Join-Path $invokeDir $given }
    $given = [System.IO.Path]::GetFullPath($given)
    if (-not (Test-Path -LiteralPath $given -PathType Leaf)) {
        Write-Host "LSGC=$($env:LSGC) was not found (resolved to $given)" -ForegroundColor Red
        exit 2
    }
    $lsgc = $given
} else {
    $lsgc = $candidates | Where-Object { Test-Path $_ } | Select-Object -First 1
}
if (-not $lsgc) { Write-Host 'lsgc.exe not found; build with cargo build --release' -ForegroundColor Red; exit 2 }
Write-Host "compiler: $lsgc"
Remove-Item $out -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force -Path $out | Out-Null

$pass = 0
$fail = 0
$skip = 0
$failed = New-Object System.Collections.ArrayList
function Check([string]$name, [bool]$cond, [string]$detail) {
    if ($cond) { $script:pass++; Write-Host ("  OK   " + $name) -ForegroundColor Green }
    else { $script:fail++; [void]$script:failed.Add($name); Write-Host ("  FAIL  " + $name + " -> " + $detail) -ForegroundColor Red }
}
function Skip([string]$name, [string]$reason) {
    $script:skip++
    Write-Host ("  SKIP " + $name + " -> " + $reason) -ForegroundColor Yellow
}
function QuoteArg([string]$a) {
    if ($a -eq '' -or $a -match '[\s"]') { return '"' + ($a -replace '"', '\"') + '"' }
    return $a
}
# Kill a process and every child it started. Killing only the direct child
# leaves grandchildren (the suite runs lsgc, which runs the program it just
# compiled) holding the redirected pipes, so the async reads below would
# block forever. taskkill /T walks the tree; Stop-Process is the fallback.
function Stop-Tree([int]$targetPid) {
    # taskkill itself is bounded: if it hangs, the job must not hang with it.
    # After 5 s the process is killed directly with Stop-Process instead.
    try {
        $psi = New-Object System.Diagnostics.ProcessStartInfo
        $psi.FileName = (Join-Path $env:SystemRoot 'System32	askkill.exe')
        $psi.Arguments = "/PID $targetPid /T /F"
        $psi.UseShellExecute = $false
        $psi.RedirectStandardOutput = $true
        $psi.RedirectStandardError = $true
        $psi.CreateNoWindow = $true
        $tk = New-Object System.Diagnostics.Process
        $tk.StartInfo = $psi
        [void]$tk.Start()
        if (-not $tk.WaitForExit(5000)) {
            try { Stop-Process -Id $tk.Id -Force -ErrorAction SilentlyContinue } catch {}
        }
    } catch {}
    try { Stop-Process -Id $targetPid -Force -ErrorAction SilentlyContinue } catch {}
}
# Every child process goes through RunProcess so nothing can hang the job:
# a child that outlives its timeout is killed with its whole process tree
# and reported with code -1.
function RunProcess([string]$exe, [string]$argLine = '', [int]$timeoutMs = 15000, [string]$workdir = '') {
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $exe
    $psi.Arguments = $argLine
    $psi.UseShellExecute = $false
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    if ($workdir) { $psi.WorkingDirectory = $workdir } else { $psi.WorkingDirectory = $root }
    $p = New-Object System.Diagnostics.Process
    $p.StartInfo = $psi
    [void]$p.Start()
    $outTask = $p.StandardOutput.ReadToEndAsync()
    $errTask = $p.StandardError.ReadToEndAsync()
    if (-not $p.WaitForExit($timeoutMs)) {
        Stop-Tree $p.Id
        try { [void]$p.WaitForExit(2000) } catch {}
        $code = -1
    } else {
        $p.WaitForExit()
        $code = $p.ExitCode
    }
    $so = ''
    $se = ''
    # The async readers are bounded too: after a tree kill a grandchild that
    # has not exited yet can hold the pipes open, and an unbounded .Result
    # would block this function (and the job) forever.
    try { if ($outTask.Wait(2000)) { $so = $outTask.Result } } catch {}
    try { if ($errTask.Wait(2000)) { $se = $errTask.Result } } catch {}
    return [pscustomobject]@{
        Out = $so.Replace([string][char]13, '')
        Err = $se.Replace([string][char]13, '')
        Code = $code
    }
}
function Compile([string]$src, [string]$dst, [string]$target = 'win-x64', [string]$extra = '') {
    $argLine = (QuoteArg $src) + ' -o ' + (QuoteArg $dst) + ' --target ' + $target
    if ($extra) { $argLine += ' ' + $extra }
    $r = RunProcess $lsgc $argLine 60000
    $flat = (($r.Out + $r.Err) -replace '\s+', ' ').Trim()
    return [pscustomobject]@{ Ok = ($r.Code -eq 0); Text = $flat; Code = $r.Code }
}
function RunExe([string]$exe, [string]$argLine = '', [int]$timeoutMs = 15000) {
    $r = RunProcess $exe $argLine $timeoutMs
    $outText = $r.Out.TrimEnd([char[]](10, 13, 32))
    $text = ($r.Out + $r.Err).TrimEnd([char[]](10, 13, 32))
    $err = $r.Err.TrimEnd([char[]](10, 13, 32))
    return [pscustomobject]@{ Text = $text; Out = $outText; Err = $err; Code = $r.Code }
}
# Feed stdin through a file instead of ProcessStartInfo.StandardInput: that
# StreamWriter encodes with Console.InputEncoding and emits a UTF-8 BOM when
# the console code page is UTF-8 (as on GitHub's windows-latest runners), so
# the child would read EF BB BF before the test input.
function RunExeStdin([string]$exe, [byte[]]$inputBytes, [int]$timeoutMs = 15000) {
    $stem = Join-Path $out ('.stdin-' + [guid]::NewGuid().ToString('N'))
    $inFile = $stem + '.in'
    $outFile = $stem + '.out'
    $errFile = $stem + '.err'
    [System.IO.File]::WriteAllBytes($inFile, $inputBytes)
    $p = Start-Process -FilePath $exe -WorkingDirectory $root -PassThru -WindowStyle Hidden `
        -RedirectStandardInput $inFile -RedirectStandardOutput $outFile -RedirectStandardError $errFile
    $null = $p.Handle
    if (-not $p.WaitForExit($timeoutMs)) {
        Stop-Tree $p.Id
        try { [void]$p.WaitForExit(2000) } catch {}
        $code = -1
    } else {
        $p.WaitForExit()
        $code = $p.ExitCode
    }
    $so = ''
    try { $so = [System.IO.File]::ReadAllText($outFile) } catch {}
    $text = $so.Replace([string][char]13, '').TrimEnd([char[]](10, 13, 32))
    Remove-Item $inFile, $outFile, $errFile -Force -ErrorAction SilentlyContinue
    return [pscustomobject]@{ Text = $text; Code = $code }
}
function RunCli([string[]]$cliArgs) {
    $argLine = (($cliArgs | ForEach-Object { QuoteArg $_ }) -join ' ')
    $r = RunProcess $lsgc $argLine 30000
    $flat = (($r.Out + $r.Err) -replace '\s+', ' ').Trim()
    return [pscustomobject]@{ Ok = ($r.Code -eq 0); Text = $flat; Code = $r.Code; Err = $r.Err }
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
    'casts_more' = @('255', '255', 'true', 'false', 'false', 'true', '65', 'ff', 'ab', 'A');
    'split'      = @('4', '[a][bb][][ccc]', '[]', '[a][b][]', '[abc]', '[a][b]', '[no separator]', '2', '0', '1', '2', '1');
    'compare'    = @('true', 'true', 'false', 'true', 'true', 'true', 'true', 'true', 'true', 'true', 'true', 'true', 'false', 'false', 'true', 'true', 'if ok');
    'nested_arith' = @('-126', '100', '363', '14', '12', '14', '13', '5000000021', '5000000011', '55000000000', '-3', '-3', '-249', '-3', '-3', '-249', 'true', '0');
    'global_nest' = @('7');
    'local_later_type' = @('2');
    'ptr_compound_order' = @('11', '9', '10', '10', '11', '3.5', '7');
    'record_selfref' = @('3', '16', '42', '7');
    'enum_alias' = @('3', '7', '10', '20', '10');
    'initializers' = @('3', '7', '7', '5', 'hi', '0', '0', 'false', '0', 'true', '9');
    'and_or_not' = @('false', 'false', 'true', 'false', 'true', '42');
    'fixed_widths' = @('44', '100', '156', '-56', '-128', '0', '0', '2147483647', 'true', '-3', '-1', '10', '-5', '44', '255', '-1', '128', '0', '15', 'true', '-12345', 'true', '37856');
    'packed_record' = @('8', '12', '65535', '4660', '86', '154', '207', '171', '154', '200', '70000', '50000');
    'nan_bool' = @('true', 'true', 'false', 'false', 'true');
    'trailing_commas' = @('3', '7', '6', '9', 'true');
    'real_format' = @('1.7976931348623157e+308', '4.9406564584124654e-324', '-1.7976931348623157e+308', '1e-300', '1e+308', '1e+16', '0.0001', '-0', '1.2345678901234567e+20', '2.2250738585072009e-308', 'NaN', 'inf', '-inf');
    'utf8_invalid' = @('2', '255', '97', '1', '255', 'a', '1', '2', '128', '97', '128', '1', '3', '195', '40', '120', '2', 'x', '(', '3', '3', '128', '128', '97', '2', '97', '195', '195', '0', '3', '237', '160', '128', '2', '225', '128512', '1', '6', '192', '128', '244', '128', '1', '255', 'SECRET-0123456789-abcdefghij');
    'intarrays'  = @('10', '-20', '40', '406', '107', '7', '499500');
    'reals'      = @('3.5', '3', '0.5', '0.5', '-1.5', '1.5', 'true', 'true', '150', '1234.5', '0.3');
    'mutscalar'  = @('42', '43', '2.5', 'true', 'false', '30', '2', '1', '10', '12', '105');
    'mutindex'   = @('100');
    'global_bool' = @('true', 'false', 'yes');
    'expr_limit_ok' = @('400');
    'nested_when' = @('42');
    'big_record' = @('15728640');
    'give_literals' = @('42', '1.5', '-1.5', 'true', 'hi', 'v=3', 'true');
    'record_many' = @('5', '10', '65');
    'taskptr4' = @('100', '10', 'true');
    'consts'     = @('42', 'luasing', 'true', '7', '7', '8', '9')
    'pointers'   = @('10', '20', '25', '26', '10', '3', '30', '2', 'false', 'true', 'true', 'true', '5', 'true', 'hola', '65', '66', 'false', 'true', '8', '8', '1', '8', '16', '24', '8')
    'heap'       = @('false', 'false', '10', '20', '30', '40', 'false', '0', '0', '200', '90', '90', '90', 'false', '18', '123', 'true', 'true', '0', '0');
    'heap_only_helpers' = @('65', 'true', 'true');
    'mem_negative' = @('0', '0', '1');
    'mut_record_escape' = @('42', '7', '99');
    'advanced'   = @('7', '17', '20', '33', '1', '9', '2', '9', '1', '99', '16', '99', '2', '7', '24', '65', '16961', '11', '1', 'green', '2', '5', 'true', '42', '14', 'true', '8')
    'records'    = @('103', '1', '111', '10', '20', '30', '18', '3', '9', '11', '14', '24');
    'stack_align' = @('3', 'v=3', '532');
    'features_doc' = @('7', 'a=3', '5', 'two');
    'records_extra' = @('9', 'true', '258', '1', '2', '1');
    'record_mutual' = @('10', '20', '10', '16', '16', '4', '20', '3');
    'record_local_frame' = @('7', '42');
    'enum_extra' = @('20', 'blue');
    'heap_more' = @('true', '0', 'true', 'true', 'true', '55', 'true', 'true', '1');
    'taskptr_more' = @('42');
    'taskptr_mut' = @('42', '3', 'true');
    'params_stack' = @('55', '204', '650', '11440');
    'params_mut_stack' = @('15', '15', '11', '8', '21', '7', '102', '70', '21', '13', '59', '13', '16', '481', '101', '202');
    'params_record_stack' = @('12', '24', '451', '2511', '24', '144');
    'params_nested' = @('92', '171', '294', '191', '15');
    'params_real_text' = @('2.5', 'true', 'hola', '77', '10', '0.5', 'false', 'x', '77', '10', '4', 'true', '', '77', '10');
    'params_indirect' = @('654321', '654321', '654321', '10', '15', '26', 'true');
    'readonly_chain' = @('A', '129');
    'const_array_readonly' = @('60', '64', 'true');
    'global_misc' = @('2', 'hi!', 'true', '9', '7', '99', '7');
    'io_more' = @('0', 'hello', '0', '3', 'ABC');
    'global_array' = @('65', 'AB', '5', '2', '65', '3', '0', '1', '2', '2', '5', '3');
    'advanced_alias' = @('65', '66', '67', '5', '12', '20', '3');
    'ffi_args' = @('3', 'false', 'false', 'false')
}
foreach ($name in $lang.Keys) {
    $src = Join-Path $tests "lang/$name.lsg"
    $exe = Join-Path $out "$name.exe"
    $c = Compile $src $exe
    if (-not $c.Ok) {
        # Two checks per test in every run: a compile failure fails the same
        # two checks (with the compiler message as detail) instead of adding
        # a 'compiles' check that only exists in the failing run, so
        # pass + fail + skip is identical whether the suite is green or red.
        Check "$name exits with 0" $false ("compile failed: " + $c.Text)
        CheckLines "$name output" '' $lang[$name]
        continue
    }
    $r = RunExe $exe
    Check "$name exits with 0" ($r.Code -eq 0) "code=$($r.Code)"
    CheckLines "$name output" $r.Text $lang[$name]
}

Write-Host '== --triton division parity (win-x64) =='
$off = Compile (Join-Path $tests 'lang/triton_div.lsg') (Join-Path $out 'triton_off.exe')
$on = Compile (Join-Path $tests 'lang/triton_div.lsg') (Join-Path $out 'triton_on.exe') 'win-x64' '--triton'
if ($off.Ok -and $on.Ok) {
    $roff = RunExe (Join-Path $out 'triton_off.exe')
    $ron = RunExe (Join-Path $out 'triton_on.exe')
    Check 'triton sweep exits with 0' (($roff.Code -eq 0) -and ($ron.Code -eq 0)) ("off=" + $roff.Code + " on=" + $ron.Code)
    Check 'triton division matches default' ($roff.Text -eq $ron.Text) 'outputs differ'
    Check 'triton sweep result count' (($roff.Text -split "`n").Count -eq 232) ("lines=" + ($roff.Text -split "`n").Count)
    $goldenPath = Join-Path $tests 'lang/triton_div.expected'
    $golden = ([System.IO.File]::ReadAllText($goldenPath)).Replace([string][char]13, '').TrimEnd([char[]](10, 13, 32))
    Check 'triton division matches golden (default)' ($roff.Out -eq $golden) 'output differs from triton_div.expected'
    Check 'triton division matches golden (--triton)' ($ron.Out -eq $golden) 'output differs from triton_div.expected'
} else {
    Check 'triton sweep compiles' $false ($off.Text + ' ' + $on.Text)
}

$cfOff = Compile (Join-Path $tests 'lang/constfold.lsg') (Join-Path $out 'cfold_off.exe')
$cfOn = Compile (Join-Path $tests 'lang/constfold.lsg') (Join-Path $out 'cfold_on.exe') 'win-x64' '--triton'
if ($cfOff.Ok -and $cfOn.Ok) {
    $r1 = RunExe (Join-Path $out 'cfold_off.exe')
    $r2 = RunExe (Join-Path $out 'cfold_on.exe')
    Check 'triton constfold matches default' ($r1.Text -eq $r2.Text) 'outputs differ'
} else { Check 'triton constfold compiles' $false ($cfOff.Text + ' ' + $cfOn.Text) }

$toOff = Compile (Join-Path $tests 'lang/triton_opt.lsg') (Join-Path $out 'triton_opt_off.exe')
$toOn = Compile (Join-Path $tests 'lang/triton_opt.lsg') (Join-Path $out 'triton_opt_on.exe') 'win-x64' '--triton'
if ($toOff.Ok -and $toOn.Ok) {
    $t1 = RunExe (Join-Path $out 'triton_opt_off.exe')
    $t2 = RunExe (Join-Path $out 'triton_opt_on.exe')
    Check 'triton opt exits with 0' (($t1.Code -eq 0) -and ($t2.Code -eq 0)) ("off=" + $t1.Code + " on=" + $t2.Code)
    Check 'triton opt matches default' ($t1.Text -eq $t2.Text) 'outputs differ'
    $toGolden = ([System.IO.File]::ReadAllText((Join-Path $tests 'lang/triton_opt.expected'))).Replace([string][char]13, '').TrimEnd([char[]](10, 13, 32))
    Check 'triton opt matches golden (default)' ($t1.Out -eq $toGolden) 'output differs from triton_opt.expected'
    Check 'triton opt matches golden (--triton)' ($t2.Out -eq $toGolden) 'output differs from triton_opt.expected'
} else { Check 'triton opt compiles' $false ($toOff.Text + ' ' + $toOn.Text) }

Write-Host '== ownership and unsafe (win-x64) =='
$memoryOk = [ordered]@{
    'move_reinit'      = @('ok');
    'reuse_after_free' = @('ok');
    'unsafe_block'     = @('false', 'ok');
    'valid_borrow'     = @('7', '7');
    'realloc_reassign' = @('ok');
    'loop_reassign_free' = @('false', 'false', 'false', 'ok');
    'loop_local_owned'   = @('false', 'false', 'false', 'ok');
    'loop_free_break'    = @('ok');
}
foreach ($name in $memoryOk.Keys) {
    $c = Compile (Join-Path $tests "memory/$name.lsg") (Join-Path $out "mem_$name.exe")
    Check "memory $name compiles" $c.Ok $c.Text
    if ($c.Ok) {
        $r = RunExe (Join-Path $out "mem_$name.exe")
        Check "memory $name exits with 0" ($r.Code -eq 0) "code=$($r.Code)"
        CheckLines "memory $name output" $r.Text $memoryOk[$name]
    }
}
$memoryRejects = [ordered]@{
    'borrow_conflict' = "cannot move 'owning' while it is borrowed by 'q'";
    'double_free'     = "double free of pointer 'p'";
    'move_use'        = "use of moved pointer 'p'";
    'use_after_free'  = "use of freed pointer 'p'";
    'realloc_old_invalid'      = "use of moved pointer 'p'";
    'realloc_ignored_invalid'  = "use of moved pointer 'p'";
    'param_free_twice'         = "cannot free borrowed parameter 'p'";
    'param_free_callee'        = "cannot free borrowed parameter 'p'";
    'loop_double_free' = "double free of pointer 'p' on a later loop iteration";
    'loop_move_reuse'  = "use of moved pointer 'p' on a later loop iteration";
}
foreach ($name in $memoryRejects.Keys) {
    $c = Compile (Join-Path $tests "memory/$name.lsg") (Join-Path $out "mem_$name.exe")
    Check "memory $name rejects" (-not $c.Ok) 'compiled unexpectedly'
    Check "memory $name diagnostic" ($c.Text -match [regex]::Escape($memoryRejects[$name])) $c.Text
}
$leak = Compile (Join-Path $tests 'memory/leak.lsg') (Join-Path $out 'mem_leak.exe')
Check 'memory leak compiles with warning' ($leak.Ok -and ($leak.Text -match "owned pointer 'p' is never freed")) $leak.Text
if ($leak.Ok) {
    $r = RunExe (Join-Path $out 'mem_leak.exe')
    Check 'memory leak exits with 0' ($r.Code -eq 0) "code=$($r.Code)"
    CheckLines 'memory leak output' $r.Text @('ok')
}

Write-Host '== read_line CRLF, LF and buffer full (win-x64) =='
$c = Compile (Join-Path $tests 'lang/read_line.lsg') (Join-Path $out 'read_line.exe')
if ($c.Ok) {
    $rl = Join-Path $out 'read_line.exe'
    $crlfIn = [byte[]](117, 110, 111, 13, 10, 100, 111, 115, 13, 10)
    $lfIn = [byte[]](117, 110, 111, 10, 100, 111, 115, 10)
    $want = '3' + $lf + 'uno' + $lf + '3' + $lf + 'dos' + $lf + '-1'
    $r = RunExeStdin $rl $crlfIn
    Check 'read_line CRLF exit code' ($r.Code -eq 0) "code=$($r.Code)"
    Check 'read_line CRLF pipe' ($r.Text -eq $want) $r.Text
    $r = RunExeStdin $rl $lfIn
    Check 'read_line LF exit code' ($r.Code -eq 0) "code=$($r.Code)"
    Check 'read_line LF pipe' ($r.Text -eq $want) $r.Text
} else { Check 'read_line compiles' $false $c.Text }
$c = Compile (Join-Path $tests 'lang/global_read_line.lsg') (Join-Path $out 'global_read_line.exe')
if ($c.Ok) {
    $r = RunExeStdin (Join-Path $out 'global_read_line.exe') ([byte[]](104, 111, 108, 97, 10))
    Check 'global read_line exit code' ($r.Code -eq 0) "code=$($r.Code)"
    Check 'global read_line reads into a global buffer' ($r.Text -eq ('4' + $lf + 'hola')) $r.Text
} else { Check 'global_read_line compiles' $false $c.Text }
$c = Compile (Join-Path $tests 'lang/read_line_full.lsg') (Join-Path $out 'read_line_full.exe')
if ($c.Ok) {
    $fullIn = [byte[]](97, 98, 99, 100, 101, 102, 10)
    $r = RunExeStdin (Join-Path $out 'read_line_full.exe') $fullIn
    $wantFull = '3' + $lf + 'abc' + $lf + '3' + $lf + 'def' + $lf + '0'
    Check 'read_line buffer full exit code' ($r.Code -eq 0) "code=$($r.Code)"
    Check 'read_line buffer full continues' ($r.Text -eq $wantFull) $r.Text
} else { Check 'read_line_full compiles' $false $c.Text }

Write-Host '== sleep clamp (win-x64) =='
$c = Compile (Join-Path $tests 'lang/sleep_clamp.lsg') (Join-Path $out 'sleep_clamp.exe')
if ($c.Ok) {
    $p = Start-Process -FilePath (Join-Path $out 'sleep_clamp.exe') -PassThru -WindowStyle Hidden
    $exited = $p.WaitForExit(700)
    if (-not $exited) {
        Stop-Tree $p.Id
        try { [void]$p.WaitForExit(2000) } catch {}
    }
    Check 'sleep clamps huge delays instead of wrapping to 0' (-not $exited) 'returned immediately'
} else { Check 'sleep_clamp compiles' $false $c.Text }

Write-Host '== filesystem, environment and time (win-x64) =='
$env:LSGTEST = 'hello'
$c = Compile (Join-Path $tests 'lang/fsenv.lsg') (Join-Path $out 'fsenv.exe')
if ($c.Ok) {
    $r = RunExe (Join-Path $out 'fsenv.exe') 'tests/out/win_fsdir'
    Check 'fsenv exits with 0' ($r.Code -eq 0) "code=$($r.Code)"
    CheckLines 'filesystem/env/time' $r.Text @('0', 'true', 'true', 'true', '5', 'true', 'true', 'true', 'true', '0', '-1', '-1', '0', 'false', 'true', 'hello', '0', 'true', '5', 'true', 'true')
} else { Check 'fsenv compiles' $false $c.Text }
Remove-Item Env:LSGTEST -ErrorAction SilentlyContinue

Write-Host '== foreign tasks (win-x64) =='
$c = Compile (Join-Path $tests 'lang/ffi.lsg') (Join-Path $out 'ffi.exe')
if ($c.Ok) {
    $r = RunExe (Join-Path $out 'ffi.exe')
    Check 'ffi exits with 0' ($r.Code -eq 0) "code=$($r.Code)"
    CheckLines 'foreign kernel32 calls' $r.Text @('true', 'true')
} else { Check 'ffi compiles' $false $c.Text }

# CreateFileW has seven parameters: the 5th, 6th and 7th go on the stack
# (Windows x64 ABI). It creates and closes a real file under tests/out.
# Two checks in both outcomes so the count stays fixed on a compile failure.
$c = Compile (Join-Path $tests 'lang/ffi_createfile.lsg') (Join-Path $out 'ffi_createfile.exe')
if ($c.Ok) {
    $r = RunExe (Join-Path $out 'ffi_createfile.exe')
    Check 'ffi CreateFileW exits with 0' ($r.Code -eq 0) ("code=" + $r.Code)
    CheckLines 'ffi CreateFileW seven arguments' $r.Text @('true', 'true', 'true', '0')
} else {
    Check 'ffi CreateFileW exits with 0' $false ("compile failed: " + $c.Text)
    CheckLines 'ffi CreateFileW seven arguments' '' @('true', 'true', 'true', '0')
}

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
    'sec_dup_fn'        = 'duplicate task';
    'sec_rt_name'       = 'unknown function: __rt_trap';
    'sec_fn_internal'   = 'unknown function: __fn_0';
    'sec_assign_const'  = 'not mutable';
    'sec_nothing_arg'   = 'expected an expression';
    'sec_wrong_return'  = 'return value: expected integer';
    'sec_if_int'        = "the 'when' condition must be 'boolean'";
    'sec_bool_shift'    = 'only accept ''integer''';
    'sec_text_cmp'      = 'same type';
    'sec_text_lt'       = 'ordering comparisons only accept'
    'sec_expr_long'     = 'expression too long (compiler limit: 512)';
    'sec_cast_long'     = 'expression too long (compiler limit: 512)';
    'sec_when_long'     = 'expression too long (compiler limit: 512)'
    'sec_bad_hex'       = 'invalid \xNN escape';
    'sec_huge_record'   = 'too large (compiler limit: 16 MiB)';
    'err_record_many'   = 'P expects 5 initializer value(s)';
    'err_record_few'    = 'P expects 5 initializer value(s)';
    'sec_tasktype_many' = 'at most 32 parameters per task type';
    'sec_tasktype_void' = 'a parameter cannot have type ''nothing''';
    'sec_tasktype_retarr' = 'a task type cannot return an array';
    'sec_call_main'     = 'main cannot be called from the program';
    'sec_ffi_record'    = 'foreign parameters support integer, real, boolean, text and pointer types';
    'sec_ffi_mut'       = '''mut'' is not supported on foreign "dll" tasks';
    'sec_foreign_dll_mut_real' = '''mut'' is not supported on foreign "dll" tasks';
    'sec_foreign_dll_mut_record' = '''mut'' is not supported on foreign "dll" tasks';
    'sec_foreign_dll_mut_array' = '''mut'' is not supported on foreign "dll" tasks';
    'sec_foreign_mut_bool' = 'a `mut` boolean cannot cross the C ABI boundary';
    'sec_mut_record'    = '''mut'' records are not supported';
    'sec_dup_case'      = 'is already handled by another ''case''';
    'sec_invalid_cast'  = 'cannot cast text to integer';
    'sec_taskptr_arith' = 'function pointers do not support arithmetic';
    'sec_global_taskptr' = 'a global pointer needs ''null'' or ''zero''';
    'sec_too_many_params' = 'at most 32 parameters per function';
    'sec_main_params'   = 'main cannot take parameters';
    'sec_missing_return' = 'must return a value on every path';
    'sec_old_fn'        = 'use ''task'' for functions';
    'sec_old_return'    = 'use ''give''';
    'sec_old_if'        = 'use ''when''';
    'sec_old_else'      = 'use ''otherwise''';
    'sec_old_loop'      = 'use ''repeat''';
    'sec_old_var'       = 'use ''make'' to declare a variable';
    'sec_old_function'  = 'use ''task'' for functions';
    'sec_alias_blowup'  = 'expands to';
    'sec_alias_depth'   = 'nested 65 levels deep (compiler limit: 64)';
    'sec_global_nest'   = 'global initializer is nested too deeply (compiler limit: 96)';
    'sec_local_enum_name' = "cannot be the enum 'Color'";
    'sec_local_record_name' = "cannot be the record 'P'";
    'sec_record_selfvalue' = 'a record cannot contain itself by value; use pointer[P]';
    'sec_global_enum_int' = "expected a member of enum 'E'";
    'sec_local_enum_int' = "must be a member like 'E.<member>'";
    'sec_const_unsupported' = "constants of type 'R' are not supported";
    'sec_union_init' = "initialize a union through its first field 'i'";
    'sec_ffi_dup_param' = "duplicate parameter 'a'";
    'sec_ffi_empty_dll' = "the DLL name after 'foreign' cannot be empty";
    'sec_array_literal_size' = 'the array type declares 2 element(s) but the literal has 3';
    'sec_cast_bytes_type' = 'cannot cast bytes[4] to integer';
    'sec_fn_ret_array' = "use a 'mut' array parameter";
    'sec_reserved_name' = "'bool' is a reserved word and cannot be used as a name";
    'sec_foreign_type' = "use 'boolean' as the type name";
    'sec_underscore' = 'underscores in numeric literals must be between two digits';
    'sec_real_underflow' = 'real literal underflows (out of range)';
    'sec_temp_assign' = 'cannot assign to a field of a temporary value';
    'sec_unicode_ident' = 'identifiers are ASCII only';
    'sec_record_mutual_value' = 'a record cannot contain itself by value; use pointer[A]';
    'sec_record_forward_value' = 'is defined later; move its declaration above';
    'sec_local_builtin_name' = "a local name cannot be the builtin 'say'";
    'sec_param_builtin_name' = "a local name cannot be the builtin 'upper'";
    'sec_read_line_buffer' = 'read_line needs a buffer of at least bytes[2]';
    'sec_global_union_init' = "initialize a union through its first field 'i'";
    'sec_compound_bool_ptr' = 'compound assignment is not supported for this type';
    'sec_type_keyword' = "'let' is a reserved word and cannot be used as a type";
    'sec_say_empty' = 'say expects at least 1 argument';
    'sec_enum_member' = 'unknown enum value Color.b';
    'sec_taskptr_mut_scalar' = 'expected task(integer) but got task(mut integer)';
    'sec_taskptr_mut_const' = 'passing an array to a function requires a mutable array';
    'sec_taskptr_mut_readonly' = 'passing an array to a function requires a mutable array';
    'sec_taskptr_mut_localconst' = 'passing an array to a function requires a mutable array';
    'sec_taskptr_mut_alias' = 'expected task(integer[3]) but got task(mut integer[3])';
    'sec_taskptr_mut_param' = 'expected task(integer) but got task(mut integer)';
    'sec_taskptr_mut_call' = "a 'mut' parameter needs somewhere to write back to";
    'sec_readonly_to_mut' = 'passing an array to a function requires a mutable array';
    'sec_readonly_readline' = 'read_line requires a mutable array';
    'sec_const_array_to_mut' = 'passing an array to a function requires a mutable array';
    'sec_field_array' = '`b` is `bytes[64]`, which has no fields';
    'sec_field_unknown' = 'unknown name `Nope` in `Nope.b`';
    'sec_say_array_hint' = "index the array or use 'len_bytes'/'to_text'";
    'sec_read_line_text' = 'must be a bytes[N] buffer, not text';
    'sec_abs_args' = 'abs expects 1 argument, got 0';
    'sec_call_many_args' = 'say accepts at most 4 arguments per call'
    'sec_export_direct' = '`export task` is only valid in object mode'
    'sec_fixed_u8_range' = 'does not fit in u8'
    'sec_fixed_neg_unsigned' = 'does not fit in u8'
    'sec_fixed_mix' = 'cast explicitly (as u8)'
    'sec_fixed_assign' = 'expected u16 but got u8'
    'sec_fixed_to_int' = 'expected integer but got u8'
    'sec_fixed_boundary' = 'fixed-width integer cannot cross the C ABI v1 boundary'
    'sec_hosted_mmio' = 'only the baremetal-x64 target allows'
    'sec_hosted_port' = 'only the baremetal-x64 target allows'
    'sec_hosted_heapdecl' = 'only valid on baremetal-x64'
    'sec_foreign_nodll' = '`foreign task` without a DLL resolves through the system linker'
    'sec_export_record' = 'a record or array cannot cross the C ABI boundary by value'
    'sec_export_callback' = 'a task-pointer cannot cross from C into an exported task'
    'sec_foreign_callback' = 'callback parameters support integer, real, boolean, text and pointer types'
    'sec_boundary_dup' = "duplicate exported task 'c_add': already declared as a foreign task"
    'sec_export_mut_array' = 'a record or array cannot cross the C ABI boundary by value'
    'sec_triton_dead_branch' = "arithmetic and bit operations only accept 'integer'"
    'sec_triton_dead_while' = "arithmetic and bit operations only accept 'integer'"
    'sec_triton_dead_tail' = "arithmetic and bit operations only accept 'integer'"
}
foreach ($name in $rejects.Keys) {
    $src = Join-Path $tests "security/$name.lsg"
    $exe = Join-Path $out "$name.exe"
    Remove-Item $exe -Force -ErrorAction SilentlyContinue
    $c = Compile $src $exe
    $msg = $c.Text -match [regex]::Escape($rejects[$name])
    $noOut = -not (Test-Path $exe)
    Check "rejects $name" (($c.Code -eq 1) -and $msg -and $noOut) ("code=" + $c.Code + " " + $c.Text)
}
$bad = Join-Path $out 'bad_utf8.lsg'
[System.IO.File]::WriteAllBytes($bad, [byte[]](0x66, 0x6e, 0x20, 0x6d, 0xff, 0xfe, 0x00, 0x7b, 0x7d))
$c = Compile $bad (Join-Path $out 'bad_utf8.exe')
Check 'rejects non-UTF-8 source exit code' ($c.Code -eq 1) "code=$($c.Code)"
Check 'rejects non-UTF-8 source message' ($c.Text -match 'UTF-8') $c.Text
Check 'rejects non-UTF-8 source no output' (-not (Test-Path (Join-Path $out 'bad_utf8.exe'))) 'output file created'

Write-Host '== runtime security =='
function TrapPhrase([int]$code) {
    switch ($code) {
        70 { return 'index out of range' }
        71 { return 'invalid division' }
        72 { return 'invalid shift' }
        73 { return 'text memory exhausted' }
        74 { return 'integer overflow' }
        75 { return 'call stack exhausted' }
        76 { return 'null pointer dereference' }
        77 { return 'invalid heap pointer' }
    }
    return ''
}
$traps = [ordered]@{ 'sec_index_text' = 70; 'sec_oob' = 70; 'sec_oob_neg' = 70; 'sec_div0' = 71; 'sec_shift' = 72; 'sec_div0_const' = 71; 'sec_rem0_const' = 71; 'sec_shift_const' = 72; 'sec_min_div' = 71; 'sec_const_oob' = 70; 'sec_const_oob_neg' = 70; 'sec_idx_overflow' = 70; 'sec_compound_div0' = 71; 'sec_compound_shift' = 72; 'sec_int_oob' = 70; 'sec_int_oob_neg' = 70; 'sec_int_store_oob' = 70; 'sec_mut_oob' = 70; 'sec_mut_oob_neg' = 70; 'sec_overflow' = 74; 'sec_stack' = 75; 'sec_recursion' = 75; 'sec_arena' = 73; 'sec_null' = 76; 'sec_double_free' = 77; 'sec_null_call' = 76; 'sec_free_only' = 77; 'sec_bad_capacity' = 77; 'sec_zero_capacity' = 77; 'sec_zero_capacity_realloc' = 77; 'sec_forged_free' = 77; 'sec_forged_alloc' = 77; 'sec_forged_alloc_small' = 77; 'sec_forged_realloc' = 77; 'sec_forged_capacity' = 77; 'sec_forged_capacity_neg' = 77; 'sec_forged_capacity_odd' = 77; 'sec_forged_capacity_realloc' = 77; 'sec_forged_capacity_coalesce' = 77; 'sec_forged_capacity_live' = 77; 'sec_forged_cycle' = 77; 'sec_forged_cycle_calloc' = 77; 'sec_forged_cycle_free' = 77; 'sec_forged_cycle_free_self' = 77; 'sec_abs_overflow' = 74 }
foreach ($name in $traps.Keys) {
    $exe = Join-Path $out "$name.exe"
    $c = Compile (Join-Path $tests "security/$name.lsg") $exe
    if (-not $c.Ok) {
        # Three checks per trap test in every run: a compile failure fails the
        # same three checks with the compiler message as detail.
        $failedRun = "compile failed: " + $c.Text
        Check "$name aborts with $($traps[$name])" $false $failedRun
        Check "$name prints one message" $false $failedRun
        Check "$name trap message" $false $failedRun
        continue
    }
    $r = RunExe $exe
    Check "$name aborts with $($traps[$name])" ($r.Code -eq $traps[$name]) "code=$($r.Code)"
    Check "$name prints one message" (($r.Err -ne '') -and ($r.Err -notmatch "`n")) ("lines=" + ($r.Err -split "`n").Count)
    Check "$name trap message" (($r.Err -match '^error: ') -and ($r.Err -match [regex]::Escape((TrapPhrase $traps[$name])))) $r.Err
}

# Trap messages must carry the failing line and task (abs overflow used to
# print a bare 'integer overflow').
$absExe = Join-Path $out 'sec_abs_overflow.exe'
if (Test-Path $absExe) {
    $r = RunExe $absExe
    Check 'sec_abs_overflow names line and task' ($r.Err -match 'integer overflow \(line 4 in task main\)') $r.Err
} else { Check 'sec_abs_overflow names line and task' $false 'sec_abs_overflow.exe missing' }

Write-Host '== diagnostic wording (win-x64) =='
$kwProg = Join-Path $out 'type_kw.lsg'
foreach ($kw in @('let', 'var', 'if', 'else', 'return', 'si')) {
    Set-Content -Encoding Ascii -Path $kwProg -Value @('task main()', "    make x: $kw = 5", 'end')
    $c = Compile $kwProg (Join-Path $out 'type_kw.exe')
    Check "type keyword $kw is rejected" ($c.Code -eq 1) ("code=" + $c.Code)
    $okHelp = ($c.Text -match 'help: use a type name') -and ($c.Text -notmatch 'replace') -and ($c.Text -notmatch "use 'make' to declare") -and ($c.Text -notmatch "use 'when'") -and ($c.Text -notmatch "use 'give'") -and ($c.Text -notmatch "use 'otherwise'")
    Check "type keyword $kw help names types" $okHelp $c.Text
}
# The bytes[1] read_line hint must talk about the minimum buffer size, not
# about switching away from text (the buffer is already bytes[1]).
$c = Compile (Join-Path $tests 'security/sec_read_line_buffer.lsg') (Join-Path $out 'rl_hint.exe')
Check 'read_line bytes[1] hint names bytes[2]' (($c.Text -match 'declare the buffer with at least') -and ($c.Text -notmatch 'instead of')) $c.Text
$nulProg = Join-Path $out 'nul_text.lsg'
Set-Content -Encoding Ascii -Path $nulProg -Value @('task main()', '    say("a\x00b")', 'end')
$c = Compile $nulProg (Join-Path $out 'nul_text.exe')
Check 'NUL in text still suggests bytes[N]' ($c.Text -match 'bytes\[N\]') $c.Text
$c = Compile (Join-Path $tests 'security/sec_enum_member.lsg') (Join-Path $out 'enum_member.exe')
Check 'enum member diagnostic names enum and member' (($c.Text -match 'unknown enum value Color\.b') -and ($c.Text -match 'has no member')) $c.Text
# Many deprecation warnings stay bounded: at most 20 warning lines plus one
# '... and K more warnings' line; three warnings still show all three.
function New-WarnProgram([string]$path, [int]$blocks) {
    $lines = New-Object System.Collections.Generic.List[string]
    $lines.Add('task main()')
    $lines.Add(' make b: boolean = true')
    for ($i = 0; $i -lt $blocks; $i++) {
        $lines.Add(' when b == 1')
        $lines.Add('  say(0)')
        $lines.Add(' end')
    }
    $lines.Add('end')
    Set-Content -Encoding Ascii -Path $path -Value $lines
}
$warnProg = Join-Path $out 'many_warn.lsg'
New-WarnProgram $warnProg 100
$r = RunProcess $lsgc ((QuoteArg $warnProg) + ' -o ' + (QuoteArg (Join-Path $out 'many_warn.exe')) + ' --target win-x64') 60000
$warnCount = ([regex]::Matches($r.Err, '(?m)^warning: ')).Count
Check 'many warnings exit 0' ($r.Code -eq 0) ("code=" + $r.Code)
Check 'many warnings capped at 20' ($warnCount -eq 20) ("count=" + $warnCount)
Check 'many warnings summary names the rest' ($r.Err -match '\.\.\. and 80 more warnings') $r.Err
Check 'many warnings stderr under 4 KiB' ($r.Err.Length -lt 4096) ("bytes=" + $r.Err.Length)
$warnProg = Join-Path $out 'three_warn.lsg'
New-WarnProgram $warnProg 3
$r = RunProcess $lsgc ((QuoteArg $warnProg) + ' -o ' + (QuoteArg (Join-Path $out 'three_warn.exe')) + ' --target win-x64') 60000
$warnCount = ([regex]::Matches($r.Err, '(?m)^warning: ')).Count
Check 'three warnings exit 0' ($r.Code -eq 0) ("code=" + $r.Code)
Check 'three warnings shown individually' ($warnCount -eq 3) ("count=" + $warnCount)
Check 'three warnings no summary line' ($r.Err -notmatch 'more warnings') $r.Err
# Control characters in a CLI argument are escaped, never written raw to
# stderr (a terminal-escape injection through `--target=`).
$esc = [string][char]27 + '[2J' + [string][char]7 + 'x'
$r = RunProcess $lsgc ((QuoteArg $kwProg) + ' --target=' + $esc) 30000
Check 'control chars in --target= exit 2' ($r.Code -eq 2) ("code=" + $r.Code)
Check 'control chars in --target= are escaped' (($r.Err.Contains('\x1b[2J\x07x')) -and ($r.Err.IndexOf([char]27) -lt 0)) $r.Err
# Giant CLI option values and paths must keep stderr under 2 KiB. Kept
# shorter than on Linux to stay well inside the 32 KiB Windows command line.
$kwArg = QuoteArg $kwProg
$longTarget = ('x ' * 8000)
$r = RunProcess $lsgc ($kwArg + ' --target=' + $longTarget) 30000
Check 'giant --target= exits with 2' ($r.Code -eq 2) "code=$($r.Code)"
Check 'giant --target= stderr under 2 KiB' ($r.Err.Length -lt 2048) ("bytes=" + $r.Err.Length)
$longTarget = ("x`n" * 8000)
$r = RunProcess $lsgc ($kwArg + ' --target=' + $longTarget) 30000
Check 'giant --target= with newlines stderr under 2 KiB' ($r.Err.Length -lt 2048) ("bytes=" + $r.Err.Length)
$longPath = 'tests/out/' + ('z' * 8000)
$r = RunProcess $lsgc ((QuoteArg (Join-Path $tests 'lang/flow.lsg')) + ' --target win-x64 -o ' + $longPath) 30000
Check 'giant -o path exits with 1' ($r.Code -eq 1) "code=$($r.Code)"
Check 'giant -o path stderr under 2 KiB' ($r.Err.Length -lt 2048) ("bytes=" + $r.Err.Length)

# verify_asset.py: a PE that only delay-imports a forbidden DLL (or an
# unknown DLL) is rejected, while a system DLL in the delay-import directory
# is accepted. The script builds synthetic PE images, so no compiler is used.
$va = RunProcess 'python' (QuoteArg (Join-Path $root 'scripts/test_verify_asset.py')) 60000
Check 'verify_asset.py rejects forbidden delay-imports' ($va.Code -eq 0) ($va.Out + $va.Err)

Write-Host '== syntax tests (win-x64) =='
$syn = [ordered]@{
    'a1_multiline' = @('line one', 'line "two" with a quote', "`tline three (tab)", 'true', 'a', 'b', 'hello world!');
    'a2_read_text' = @('true', 'true', 'hola mundo', '10', 'false', '0', '0', 'hola mundo!', 'exists', 'missing', 'false', 'true', 'false');
    'a4_text_fns'  = @('hola', '', '', 'x  ', '  x', 'hola', 'hola', 'hola', '', 'a:b:c', 'abc', 'abc', 'HOLA, MUNDO!', 'hola, mundo!', 'true', 'true', 'false', '97', '99');
    'a5_bool'      = @('yes', 'no', 'false', 'true', 'false', 'true', '1', 'legacy')
}
foreach ($name in $syn.Keys) {
    $c = Compile (Join-Path $tests "syntax/$name.lsg") (Join-Path $out "syn_$name.exe")
    if (-not $c.Ok) {
        # Two checks per syntax test in every run, as in the green path.
        Check "syntax $name exits with 0" $false ("compile failed: " + $c.Text)
        CheckLines "syntax $name output" '' $syn[$name]
        continue
    }
    $r = RunExe (Join-Path $out "syn_$name.exe")
    Check "syntax $name exits with 0" ($r.Code -eq 0) "code=$($r.Code)"
    CheckLines "syntax $name output" $r.Text $syn[$name]
}
$a4trap = Compile (Join-Path $tests 'syntax/a4_text_index_trap.lsg') (Join-Path $out 'syn_a4_trap.exe')
if ($a4trap.Ok) {
    $r = RunExe (Join-Path $out 'syn_a4_trap.exe')
    Check 'a4_text_index_trap aborts with 70' ($r.Code -eq 70) "code=$($r.Code)"
    Check 'a4_text_index_trap prints one message' (($r.Err -ne '') -and ($r.Err -notmatch "`n")) ("lines=" + ($r.Err -split "`n").Count)
    Check 'a4_text_index_trap trap message' (($r.Err -match '^error: ') -and ($r.Err -match [regex]::Escape((TrapPhrase 70)))) $r.Err
} else { Check 'a4_text_index_trap compiles' $false $a4trap.Text }

Write-Host '== extra builtins (win-x64) =='
$bp = Join-Path $out 'builtins.lsg'
[System.IO.File]::WriteAllText($bp, "task main()`n    eprint(`"E`")`n    eprintln(`"P`")`n    say(`"out`")`n    sleep(-1)`n    sleep(0)`n    exit(7)`nend`n")
$c = Compile $bp (Join-Path $out 'builtins.exe')
if ($c.Ok) {
    $r = RunExe (Join-Path $out 'builtins.exe')
    Check 'eprint/exit code' ($r.Code -eq 7) "code=$($r.Code)"
    Check 'eprint stdout' ($r.Out -eq 'out') $r.Out
    Check 'eprint stderr' ($r.Err -eq 'EP') $r.Err
} else { Check 'builtins compiles' $false $c.Text }

Write-Host '== read_password (win-x64) =='
$pwExe = Join-Path $out 'readpwd.exe'
$c = Compile (Join-Path $tests 'lang/readpwd.lsg') $pwExe
if ($c.Ok) {
    $pwBytes = [System.Text.Encoding]::ASCII.GetBytes("secret`n")
    $r = RunExeStdin $pwExe $pwBytes
    $pwFlat = ($r.Text -split "`n") -join '|'
    Check 'read_password (pipe) exit code' ($r.Code -eq 0) "code=$($r.Code)"
    Check 'read_password (pipe)' ($pwFlat -eq '|6|secret') $pwFlat
} else { Check 'read_password compiles' $false $c.Text }

Write-Host '== CLI behaviour (win-x64) =='
$r = RunCli -cliArgs @('--help')
Check 'cli --help exit 0' ($r.Code -eq 0) "code=$($r.Code)"
Check 'cli --help text' ($r.Text -match 'USAGE:') $r.Text
# The version string comes from Cargo.toml so a version bump cannot leave
# the suite asserting the previous one.
$crateVersion = ([regex]::Match((Get-Content -Raw (Join-Path $root 'Cargo.toml')), '(?m)^version\s*=\s*"([^"]+)"')).Groups[1].Value
$r = RunCli -cliArgs @('--version')
Check 'cli --version exit 0' ($r.Code -eq 0) "code=$($r.Code)"
Check 'cli --version text' ($r.Text -match ('lsgc ' + [regex]::Escape($crateVersion))) $r.Text
$r = RunCli -cliArgs @('--target', 'bogus', 'x.lsg')
Check 'cli invalid target exit 2' ($r.Code -eq 2) "code=$($r.Code)"
$r = RunCli -cliArgs @('--target', 'bogus', '--help')
Check 'cli invalid target before --help exit 2' ($r.Code -eq 2) "code=$($r.Code)"
Copy-Item (Join-Path $root 'examples/hola.lsg') (Join-Path $out 'cli_hello.lsg') -Force
$r = RunCli -cliArgs @((Join-Path $out 'cli_hello.lsg'), '--target', 'linux-x64', '--target', 'win-x64')
Check 'cli duplicate target exit 2' ($r.Code -eq 2) "code=$($r.Code)"
$r = RunCli -cliArgs @('--help', '--target', 'bogus')
Check 'cli --help with invalid target exit 2' ($r.Code -eq 2) "code=$($r.Code)"
$r = RunCli -cliArgs @('--version', '--target', 'bogus')
Check 'cli --version with invalid target exit 2' ($r.Code -eq 2) "code=$($r.Code)"
$r = RunCli -cliArgs @((Join-Path $out 'cli_hello.lsg'), '--triton', '--triton')
Check 'cli duplicate --triton exit 2' ($r.Code -eq 2) "code=$($r.Code)"
$r = RunCli -cliArgs @((Join-Path $out 'cli_hello.lsg'), '--target', 'linux-x64', '--output=')
Check 'cli empty --output= exit 2' ($r.Code -eq 2) "code=$($r.Code)"
$r = RunCli -cliArgs @((Join-Path $out 'cli_hello.lsg'), '--target', 'linux-x64', '-o', '--triton')
Check 'cli -o rejects option-like path exit 2' ($r.Code -eq 2) "code=$($r.Code)"
$r = RunCli -cliArgs @((Join-Path $out 'no_such_input.lsg'), '--target', 'linux-x64')
Check 'cli missing input exit 2' ($r.Code -eq 2) "code=$($r.Code)"
$r = RunCli -cliArgs @($out, '--target', 'linux-x64')
Check 'cli directory input exit 2' ($r.Code -eq 2) "code=$($r.Code)"
Copy-Item (Join-Path $root 'examples/hola.lsg') (Join-Path $out 'same_name') -Force
$r = RunCli -cliArgs @((Join-Path $out 'same_name'), '--target', 'linux-x64')
Check 'cli output same as input exit 2' ($r.Code -eq 2) "code=$($r.Code)"
Check 'cli output same as input suggests -o' (($r.Text -match 'same file') -and ($r.Text -match '-o')) $r.Text
$hugeName = Join-Path $out 'huge_name.lsg'
$bigText = "task main()`n    say(" + ('a' * 1048576) + "())`nend`n"
[System.IO.File]::WriteAllText($hugeName, $bigText)
$hugeRes = RunProcess $lsgc ((QuoteArg $hugeName) + ' --target linux-x64 -o ' + (QuoteArg (Join-Path $out 'huge_name'))) 60000
Check 'cli huge identifier exit 1' ($hugeRes.Code -eq 1) "code=$($hugeRes.Code)"
Check 'cli huge identifier diagnostic under 2 KiB' ($hugeRes.Err.Length -lt 2048) ("bytes=" + $hugeRes.Err.Length)
# Windows caps a whole command line at 32767 characters, so the Windows
# option check uses 30000 characters (the Linux suite uses a full 1 MiB).
$bigOption = 'a' * 30000
$r = RunCli -cliArgs @('--target=' + $bigOption)
Check 'cli huge target value exit 2' ($r.Code -eq 2) "code=$($r.Code)"
Check 'cli huge target value stderr under 2 KiB' ($r.Err.Length -lt 2048) ("bytes=" + $r.Err.Length)
$r = RunCli -cliArgs @('--' + $bigOption)
Check 'cli huge unknown option exit 2' ($r.Code -eq 2) "code=$($r.Code)"
Check 'cli huge unknown option stderr under 2 KiB' ($r.Err.Length -lt 2048) ("bytes=" + $r.Err.Length)
$r = RunCli -cliArgs @((Join-Path $out 'cli_hello.lsg'), '--target=win-x64', ('--output=' + (Join-Path $out 'cli_hello.exe')))
Check 'cli --output= compiles' ($r.Code -eq 0) $r.Text
Copy-Item (Join-Path $root 'examples/hola.lsg') (Join-Path $out 'ext_win.lsg') -Force
$null = RunCli -cliArgs @((Join-Path $out 'ext_win.lsg'), '--target', 'win-x64')
Check 'cli default win extension' (Test-Path (Join-Path $out 'ext_win.exe')) 'missing .exe'
Copy-Item (Join-Path $root 'examples/hola.lsg') (Join-Path $out 'ext_uefi.lsg') -Force
$null = RunCli -cliArgs @((Join-Path $out 'ext_uefi.lsg'), '--target', 'uefi-x64')
Check 'cli default uefi extension' (Test-Path (Join-Path $out 'ext_uefi.efi')) 'missing .efi'
Copy-Item (Join-Path $root 'examples/hola.lsg') (Join-Path $out 'ext_lin.lsg') -Force
$null = RunCli -cliArgs @((Join-Path $out 'ext_lin.lsg'), '--target', 'linux-x64')
Check 'cli default linux extension' (Test-Path (Join-Path $out 'ext_lin')) 'missing no-ext'
$huge = Join-Path $out 'huge.lsg'
[System.IO.File]::WriteAllText($huge, (' ' * 9000000))
$r = RunCli -cliArgs @($huge, '--target', 'linux-x64', '-o', (Join-Path $out 'huge'))
Check 'cli >8 MiB exit 1' ($r.Code -eq 1) "code=$($r.Code)"
Check 'cli >8 MiB message' ($r.Text -match '8 MiB') $r.Text
$srcHard = Join-Path $out 'cli_src.lsg'
Copy-Item (Join-Path $root 'examples/hola.lsg') $srcHard -Force
$hl = Join-Path $out 'cli_hardlink'
Remove-Item $hl -Force -ErrorAction SilentlyContinue
try { New-Item -ItemType HardLink -Path $hl -Target $srcHard -ErrorAction Stop | Out-Null } catch {}
if (Test-Path $hl) {
    $r = RunCli -cliArgs @($srcHard, '--target', 'win-x64', '-o', $hl)
    Check 'cli hardlink rejected' ($r.Code -eq 2) "code=$($r.Code)"
    Check 'cli hardlink source intact' ((Get-Content $srcHard -Raw) -match 'task main') 'source changed'
} else {
    Skip 'cli hardlink rejected' 'hard links are not available on this volume'
    Skip 'cli hardlink source intact' 'hard links are not available on this volume'
}
$badCli = Join-Path $out 'bad_cli.lsg'
[System.IO.File]::WriteAllText($badCli, "task main()`n    say(nope)`nend`n")
$keep = Join-Path $out 'cli_hello.exe'
if (Test-Path $keep) {
    $before = (Get-FileHash $keep -Algorithm SHA256).Hash
    $r = RunCli -cliArgs @($badCli, '--target', 'win-x64', '-o', $keep)
    $after = (Get-FileHash $keep -Algorithm SHA256).Hash
    Check 'failed compile keeps existing output' ($before -eq $after) 'output changed'
} else {
    Check 'failed compile keeps existing output' $false 'prerequisite output cli_hello.exe missing'
}

Write-Host '== text helpers and file API (win-x64) =='
$textSrc = Join-Path $out 'text.lsg'
[System.IO.File]::WriteAllText($textSrc, "task main()`n    make u: text = `"hola`" + `" mundo`"`n    say(trim(`"  x  `"))`n    say(u)`n    say(len(u))`n    say(to_string(12345))`n    say(replace(`"a-b-c`", `"-`", `":`"))`n    say(upper(`"abc`"))`n    say(lower(`"ABC`"))`n    say(substr(u, 1, 4))`n    say(slice(u, 5, 10))`nend`n")
$c = Compile $textSrc (Join-Path $out 'text.exe')
if ($c.Ok) {
    $r = RunExe (Join-Path $out 'text.exe')
    Check 'text helpers exit code' ($r.Code -eq 0) "code=$($r.Code)"
    CheckLines 'text helpers' $r.Text @('x', 'hola mundo', '10', '12345', 'a:b:c', 'ABC', 'abc', 'ola ', 'mundo')
} else { Check 'text helpers compiles' $false $c.Text }

$apiSrc = Join-Path $out 'api.lsg'
[System.IO.File]::WriteAllText($apiSrc, "task main()`n    make path: text = `"tests/out/api.txt`"`n    say(write_text_file(path, `"hola mundo`"))`n    say(file_exists(path))`n    make t: text = read_text(path)`n    say(t)`n    say(len(t))`n    say(append_text(path, `"!`"))`n    say(read_text(path))`n    say(len(read_text(`"tests/out/api_missing.txt`")))`n    make buf: bytes[32] = zero`n    make n: integer = read_file(path, buf)`n    say(n)`n    say(to_text(buf))`n    say(file_exists(`"tests/out/api_missing.txt`"))`nend`n")
$c = Compile $apiSrc (Join-Path $out 'api.exe')
if ($c.Ok) {
    $r = RunExe (Join-Path $out 'api.exe')
    Check 'file/text API exit code' ($r.Code -eq 0) "code=$($r.Code)"
    CheckLines 'file/text API' $r.Text @('true', 'true', 'hola mundo', '10', 'true', 'hola mundo!', '0', '11', 'hola mundo!', 'false')
} else { Check 'file/text API compiles' $false $c.Text }

Write-Host '== pointer print format (win-x64) =='
$c = Compile (Join-Path $tests 'lang/ptr_format.lsg') (Join-Path $out 'ptr_format.exe')
if ($c.Ok) {
    $r = RunExe (Join-Path $out 'ptr_format.exe')
    Check 'pointer format exit code' ($r.Code -eq 0) "code=$($r.Code)"
    Check 'pointer prints lowercase hex without 0x' ($r.Text -match '^[0-9a-f]{1,16}$') $r.Text
} else { Check 'pointer format compiles' $false $c.Text }

Write-Host '== vault: correctness and tampering =='
$vaultOk = @('0', '0', '1', '1', '1', '-5', '-5', '-5', '-1', '-5')
$c = Compile (Join-Path $tests 'vault/vault_ok.lsg') (Join-Path $out 'vault_ok.exe')
if ($c.Ok) {
    $r = RunExe (Join-Path $out 'vault_ok.exe')
    Check 'vault_ok exits with 0' ($r.Code -eq 0) "code=$($r.Code)"
    CheckLines 'vault: passwords and lengths' $r.Text $vaultOk
    $file = Join-Path $out 'vault_ok.bin'
    Check 'vault: 124-byte file' ((Test-Path $file) -and ((Get-Item $file).Length -eq 124)) 'wrong size'
    if (Test-Path $file) {
        $bytes = [System.IO.File]::ReadAllBytes($file)
        $magic = [System.Text.Encoding]::ASCII.GetString($bytes, 0, 8)
        Check 'vault: LSGVAULT header' ($magic -eq 'LSGVAULT') $magic
        $leak = $false
        for ($i = 0; $i + 3 -le $bytes.Length; $i++) {
            if ($bytes[$i] -eq 97 -and $bytes[$i + 1] -eq 98 -and $bytes[$i + 2] -eq 99) { $leak = $true }
        }
        Check 'vault: no plaintext password' (-not $leak) 'plaintext password found'
    } else {
        Check 'vault: LSGVAULT header' $false 'vault_ok.bin missing'
        Check 'vault: no plaintext password' $false 'vault_ok.bin missing'
    }
} else { Check 'vault_ok compiles' $false $c.Text }

$cap1 = Join-Path $out 'vault_cap1.bin'
$cap2 = Join-Path $out 'vault_cap2.bin'
Remove-Item $cap1, $cap2 -Force -ErrorAction SilentlyContinue
$vaultCap = @('-5', 'false', '0', '0', '-5', '1')
$c = Compile (Join-Path $tests 'vault/vault_capacity.lsg') (Join-Path $out 'vault_capacity.exe')
if ($c.Ok) {
    $r = RunExe (Join-Path $out 'vault_capacity.exe')
    Check 'vault_capacity exits with 0' ($r.Code -eq 0) "code=$($r.Code)"
    CheckLines 'vault: length must fit the buffer' $r.Text $vaultCap
    Check 'vault: rejected create wrote no file' (-not (Test-Path $cap1)) 'vault_cap1.bin exists'
} else { Check 'vault_capacity compiles' $false $c.Text }

$vaultTamper = @('0', '124', '1', '1', '-6', '-6', '-6', '-6')
$c = Compile (Join-Path $tests 'vault/vault_tamper.lsg') (Join-Path $out 'vault_tamper.exe')
if ($c.Ok) {
    $r = RunExe (Join-Path $out 'vault_tamper.exe')
    Check 'vault_tamper exits with 0' ($r.Code -eq 0) "code=$($r.Code)"
    CheckLines 'vault: tag, ciphertext, format and size' $r.Text $vaultTamper
} else { Check 'vault_tamper compiles' $false $c.Text }

Write-Host '== security audit (attack.lsg) =='
$c = Compile (Join-Path $tests 'attack/attack.lsg') (Join-Path $out 'attack.exe')
if ($c.Ok) {
    $t = [System.Diagnostics.Stopwatch]::StartNew()
    $r = RunExe (Join-Path $out 'attack.exe') '' 480000
    $t.Stop()
    Write-Host ("  duration: " + [int]$t.Elapsed.TotalSeconds + " s")
    Check 'attack exits with 0' ($r.Code -eq 0) "code=$($r.Code)"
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
    Check 'hello example exits with 0' ($r.Code -eq 0) "code=$($r.Code)"
    CheckLines 'hello example output' $r.Text @('hello, world', '2 + 3 = 5')
    Check 'minimal binary (< 16 KiB)' ($size -lt 16384) "size=$size"
} else { Check 'hello example compiles' $false $c.Text }
$c = Compile (Join-Path $root 'examples/caja.lsg') (Join-Path $out 'caja.exe')
Check 'vault example compiles' $c.Ok $c.Text
if ($c.Ok) {
    $r = RunExe (Join-Path $out 'caja.exe')
    Check 'vault example usage exit 2' ($r.Code -eq 2) "code=$($r.Code)"
    Check 'vault example usage text' ($r.Text -match 'usage:') $r.Text
}
$c = Compile (Join-Path $root 'examples/library/main.lsg') (Join-Path $out 'geometry_demo.exe') 'win-x64' (QuoteArg (Join-Path $root 'examples/library/geometry.lsg'))
Check 'library example (.lsgh) compiles' $c.Ok $c.Text
if ($c.Ok) {
    $r = RunExe (Join-Path $out 'geometry_demo.exe')
    Check 'library example exits with 0' ($r.Code -eq 0) "code=$($r.Code)"
    CheckLines 'library example output' $r.Text @('25', '6', '8', '0')
} else {
    Check 'library example exits with 0' $false $c.Text
    Check 'library example output' $false $c.Text
}

Write-Host '== bare metal (UEFI) =='
$qemu = 'C:\Program Files\qemu\qemu-system-x86_64.exe'
$fw = 'C:\Program Files\qemu\share\edk2-x86_64-code.fd'
$efi = Compile (Join-Path $tests 'uefi/uefi_input.lsg') (Join-Path $out 'uefi_input.efi') 'uefi-x64'
Check 'uefi-x64 target compiles' $efi.Ok $efi.Text
$efi2 = Compile (Join-Path $tests 'uefi/uefi_pointers.lsg') (Join-Path $out 'uefi_pointers.efi') 'uefi-x64'
Check 'uefi-x64 pointers/heap compiles' $efi2.Ok $efi2.Text
$efi3 = Compile (Join-Path $root 'examples/arranque.lsg') (Join-Path $out 'arranque.efi') 'uefi-x64'
Check 'uefi-x64 arranque example compiles' $efi3.Ok $efi3.Text
$efi4 = Compile (Join-Path $tests 'security/sec_ffi_linux.lsg') (Join-Path $out 'ffi_uefi.efi') 'uefi-x64'
Check 'uefi-x64 rejects foreign tasks exit code' ($efi4.Code -eq 1) "code=$($efi4.Code)"
Check 'uefi-x64 rejects foreign tasks message' ($efi4.Text -match 'win-x64') $efi4.Text
Check 'uefi-x64 rejects foreign tasks no output' (-not (Test-Path (Join-Path $out 'ffi_uefi.efi'))) 'output file created'
if (-not ($efi.Ok -and $efi2.Ok)) {
    Check 'uefi boot prerequisite compiles' $false ($efi.Text + ' ' + $efi2.Text)
} elseif (-not (Test-Path $qemu) -or -not (Test-Path $fw)) {
    Write-Host '  SKIP: QEMU or edk2 firmware not installed; real UEFI boot checks not run'
    Skip 'uefi: writes to console' 'QEMU or edk2 firmware not installed'
    Skip 'uefi: read_line reads the keyboard' 'QEMU or edk2 firmware not installed'
} else {
    $boot = Join-Path $out 'uefi_boot'
    New-Item -ItemType Directory -Force -Path (Join-Path $boot 'EFI/BOOT') | Out-Null
    Copy-Item (Join-Path $out 'uefi_input.efi') (Join-Path $boot 'EFI/BOOT/BOOTX64.EFI') -Force
    Copy-Item 'C:\Program Files\qemu\share\edk2-x86_64-code.fd' (Join-Path $out 'edk2-code.fd') -Force
    Copy-Item 'C:\Program Files\qemu\share\edk2-i386-vars.fd' (Join-Path $out 'edk2-vars.fd') -Force
    $log = Join-Path $out 'uefi_serial.log'
    $port = Get-Random -Minimum 5600 -Maximum 5699
    $qemuArgs = @(
        '-drive', ('if=pflash,format=raw,unit=0,readonly=on,file=' + (Join-Path $out 'edk2-code.fd')),
        '-drive', ('if=pflash,format=raw,unit=1,file=' + (Join-Path $out 'edk2-vars.fd')),
        '-drive', ('file=fat:rw:' + $boot + ',format=raw'),
        '-net', 'none', '-display', 'none',
        '-serial', ('file:' + $log),
        '-monitor', ('tcp:127.0.0.1:' + $port + ',server,nowait'),
        '-no-reboot')
    # QEMU runs under the same rule as every other child: the whole session
    # is bounded (about 20 s) and the process tree is killed at the end, so a
    # stuck QEMU cannot keep the job alive or hold its log handles open.
    $qemuDeadline = (Get-Date).AddSeconds(45)
    $p = Start-Process -FilePath $qemu -PassThru -WindowStyle Hidden -ArgumentList $qemuArgs
    try {
        Start-Sleep -Seconds 10
        # Bound the monitor connection: a QEMU that never opens the monitor
        # port must not block the suite on TcpClient's own long timeout.
        $cl = New-Object System.Net.Sockets.TcpClient
        $iar = $cl.BeginConnect('127.0.0.1', $port, $null, $null)
        if (-not $iar.AsyncWaitHandle.WaitOne(3000)) {
            $cl.Close()
            throw 'connect to the QEMU monitor timed out after 3s'
        }
        $cl.EndConnect($iar)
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
    if (-not $p.HasExited) {
        Stop-Tree $p.Id
        try { [void]$p.WaitForExit(3000) } catch {}
    }
    if ((Get-Date) -gt $qemuDeadline) { Write-Host '  warning: QEMU session exceeded its 45 s budget' }
    $text = ''
    if (Test-Path $log) { $text = (Get-Content $log -Raw).Replace([string][char]13, '') }
    Check 'uefi: writes to console' ($text -match 'Name\? ') ($text -replace $lf, ' | ')
    Check 'uefi: read_line reads the keyboard' ($text -match 'Hi hi len=2') ($text -replace $lf, ' | ')
}

# ---- object mode COFF (Z05) ----
Write-Host '== object mode COFF (win-x64) =='
$coffdir = Join-Path $out 'coff'
New-Item -ItemType Directory -Force -Path $coffdir | Out-Null
$coffobj = Join-Path $coffdir 'win_obj.obj'
$coffc = Compile (Join-Path $tests 'interop/win_obj.lsg') $coffobj 'win-x64' '--emit-object'
Check 'emit-object win-x64 compiles' $coffc.Ok $coffc.Text
if ($coffc.Ok) {
    $ci = (& python (Join-Path $root 'scripts/coff_info.py') $coffobj 2>&1 | Out-String)
    Check 'COFF machine is AMD64' ($ci -match 'machine=8664') $ci
    Check 'COFF sections text rdata data bss' ($ci -match 'sections=\.text,\.rdata,\.data,\.bss') $ci
    Check 'COFF has REL32 relocations' ($ci -match 'relocs=[1-9][0-9]*') $ci
    Check 'COFF exports win_add' ($ci -match 'externals=[^\r\n]*win_add') $ci
    Check 'COFF keeps a local boundary default' ($ci -match 'statics=[^\r\n]*__exp_init') $ci
    Check 'COFF keeps internal task static' ($ci -match 'statics=[^\r\n]*__fn_0') $ci
    Check 'COFF leaves foreign ext_add undefined' ($ci -match 'undefined=[^\r\n]*ext_add') $ci
    $cc = $null
    foreach ($cand in @('gcc', 'clang')) {
        $g = Get-Command $cand -ErrorAction SilentlyContinue
        if ($g) { $cc = $g.Source; break }
    }
    if (-not $cc) {
        foreach ($p in @('C:\msys64\mingw64\bin\gcc.exe', 'C:\msys64\ucrt64\bin\gcc.exe',
                         'C:\mingw64\bin\gcc.exe', 'C:\ProgramData\mingw64\mingw64\bin\gcc.exe',
                         'C:\Program Files\LLVM\bin\clang.exe')) {
            if (Test-Path $p) { $cc = $p; break }
        }
    }
    if ($cc) {
        $exe = Join-Path $coffdir 'win_obj_test.exe'
        Remove-Item $exe -Force -ErrorAction SilentlyContinue
        & $cc (Join-Path $tests 'interop/win_obj_main.c') $coffobj -o $exe 2>&1 | Out-Null
        Check 'COFF links with a C main' ($LASTEXITCODE -eq 0) ("compiler=" + $cc + " exit=" + $LASTEXITCODE)
        if (Test-Path $exe) {
            $cr = RunExe $exe
            Check 'COFF linked program exits 0' ($cr.Code -eq 0) ("code=" + $cr.Code + " " + $cr.Text)
            CheckLines 'COFF linked program output' $cr.Out @('win_add=103', 'win_helper=42')
        } else {
            Check 'COFF linked program exits 0' $false 'executable not created'
            CheckLines 'COFF linked program output' '' @('win_add=103', 'win_helper=42')
        }
    } else {
        Skip 'COFF link with C main' 'no C compiler (gcc/clang) found on PATH or in the usual install paths'
    }

    # AG01: luasing_init is COMDAT and main is a strong external, so two
    # library objects link while two task main objects are rejected.
    $weakA = Join-Path $coffdir 'obj_weak_a.obj'
    $weakB = Join-Path $coffdir 'obj_weak_b.obj'
    $weakAc = Compile (Join-Path $tests 'interop/obj_weak_a.lsg') $weakA 'win-x64' '--emit-object'
    $weakBc = Compile (Join-Path $tests 'interop/obj_weak_b.lsg') $weakB 'win-x64' '--emit-object'
    Check 'AB01 weak-a COFF object compiles' $weakAc.Ok $weakAc.Text
    Check 'AB01 weak-b COFF object compiles' $weakBc.Ok $weakBc.Text
    if ($weakAc.Ok -and $weakBc.Ok) {
        $ld = Get-Command ld -ErrorAction SilentlyContinue
        if ($ld) {
            $combined = Join-Path $coffdir 'obj_weak_combined.obj'
            $ldOut = & $ld.Source -r $weakA $weakB -o $combined 2>&1
            $ldCode = $LASTEXITCODE
            Check 'AG01 ld -r rejects two COFF task main objects (duplicate main)' ($ldCode -ne 0 -and (($ldOut -join "`n") -match 'main')) ("ld=" + $ld.Source + " exit=" + $ldCode)
        } else {
            Skip 'AB01 two-object COFF link' 'no binutils ld found on PATH'
        }
    }

    # AB03: plain foreign `mut` parameters are C out pointers.
    $mutObj = Join-Path $coffdir 'obj_foreign_mut.obj'
    $mutc = Compile (Join-Path $tests 'interop/obj_foreign_mut.lsg') $mutObj 'win-x64' '--emit-object'
    Check 'AB03 plain foreign mut COFF object compiles' $mutc.Ok $mutc.Text
    if ($mutc.Ok) {
        $mutcc = $cc
        if (-not $mutcc) {
            foreach ($cand in @('gcc', 'clang')) {
                $g = Get-Command $cand -ErrorAction SilentlyContinue
                if ($g) { $mutcc = $g.Source; break }
            }
        }
        if ($mutcc) {
            $mutexe = Join-Path $coffdir 'obj_foreign_mut_test.exe'
            & $mutcc (Join-Path $tests 'interop/obj_foreign_mut_main.c') $mutObj -o $mutexe 2>&1 | Out-Null
            Check 'AB03 C links the foreign mut COFF object' ($LASTEXITCODE -eq 0) ("compiler=" + $mutcc + " exit=" + $LASTEXITCODE)
            if (Test-Path $mutexe) {
                $mr = RunExe $mutexe
                Check 'AB03 foreign mut COFF program exits 0' ($mr.Code -eq 0) ("code=" + $mr.Code + " " + $mr.Text)
                CheckLines 'AB03 foreign mut COFF output' $mr.Out @('mut_integer=42', 'mut_real=4.0')
            } else {
                Check 'AB03 foreign mut COFF program exits 0' $false 'executable not created'
                CheckLines 'AB03 foreign mut COFF output' '' @('mut_integer=42', 'mut_real=4.0')
            }
        } else {
            Skip 'AB03 foreign mut COFF run' 'no C compiler found'
        }
    }

    # AB01: exported tasks using the generated boundary names are rejected.
    foreach ($reserved in @('main', 'luasing_init')) {
        $reservedOut = Join-Path $coffdir ("reserved_$reserved.obj")
        Remove-Item $reservedOut -Force -ErrorAction SilentlyContinue
        $r = RunProcess $lsgc (((QuoteArg (Join-Path $tests "security/sec_export_reserved_$reserved.lsg")) + ' --target win-x64 --emit-object -o ' + (QuoteArg $reservedOut))) 60000
        $reservedText = ($r.Out + $r.Err) -replace '\s+', ' '
        Check "AB01 rejects exported task $reserved in object mode" (($r.Code -eq 1) -and ($reservedText -match [regex]::Escape("export task '$reserved' is reserved: the object file generates '$reserved'")) -and (-not (Test-Path $reservedOut))) ("code=" + $r.Code + " " + $reservedText)
    }
}

# ---- AG01: multi-object initialisation (win-x64 COFF) ----
# Two library objects linked with one C main that calls luasing_init() once
# must both have their globals initialised, in either link order; two
# objects that each define task main must fail to link (duplicate main)
# instead of silently running only one; and luasing_init() stays idempotent.
Write-Host '== AG01 multi-object init (win-x64 COFF) =='
$ag01dir = Join-Path $out 'ag01'
New-Item -ItemType Directory -Force -Path $ag01dir | Out-Null
$ag01objs = @{}
foreach ($name in @('ag01_lib_a', 'ag01_lib_b', 'ag01_main_a', 'ag01_main_b')) {
    $objPath = Join-Path $ag01dir ($name + '.obj')
    $ag01objs[$name] = $objPath
    $c = Compile (Join-Path $tests ('interop/' + $name + '.lsg')) $objPath 'win-x64' '--emit-object'
    Check ('AG01 ' + $name + ' COFF object compiles') $c.Ok $c.Text
}
$ag01cc = $null
foreach ($cand in @('gcc', 'clang')) {
    $g = Get-Command $cand -ErrorAction SilentlyContinue
    if ($g) { $ag01cc = $g.Source; break }
}
if (-not $ag01cc) {
    foreach ($p in @('C:\msys64\mingw64\bin\gcc.exe', 'C:\msys64\ucrt64\bin\gcc.exe',
                     'C:\mingw64\bin\gcc.exe', 'C:\ProgramData\mingw64\mingw64\bin\gcc.exe',
                     'C:\Program Files\LLVM\bin\clang.exe')) {
        if (Test-Path $p) { $ag01cc = $p; break }
    }
}
if ($ag01cc) {
    foreach ($order in @('ab', 'ba')) {
        if ($order -eq 'ab') { $first = 'ag01_lib_a'; $second = 'ag01_lib_b' }
        else { $first = 'ag01_lib_b'; $second = 'ag01_lib_a' }
        $exe = Join-Path $ag01dir ('two_' + $order + '.exe')
        Remove-Item $exe -Force -ErrorAction SilentlyContinue
        & $ag01cc (Join-Path $tests 'interop/ag01_two_objects_main.c') $ag01objs[$first] $ag01objs[$second] -o $exe 2>&1 | Out-Null
        Check ('AG01 C links two COFF library objects (' + $order + ' order)') ($LASTEXITCODE -eq 0) ('compiler=' + $ag01cc + ' exit=' + $LASTEXITCODE)
        if (Test-Path $exe) {
            $r = RunExe $exe
            Check ('AG01 two-object COFF program exits 0 (' + $order + ' order)') ($r.Code -eq 0) ('code=' + $r.Code + ' ' + $r.Text)
            CheckLines ('AG01 one luasing_init initialises both COFF globals (' + $order + ' order)') $r.Out @('a=11 b=22')
        } else {
            Check ('AG01 two-object COFF program exits 0 (' + $order + ' order)') $false 'executable not created'
            CheckLines ('AG01 one luasing_init initialises both COFF globals (' + $order + ' order)') '' @('a=11 b=22')
        }
    }
    $dupExe = Join-Path $ag01dir 'dup_main.exe'
    Remove-Item $dupExe -Force -ErrorAction SilentlyContinue
    $dupText = (& $ag01cc $ag01objs['ag01_main_a'] $ag01objs['ag01_main_b'] -o $dupExe 2>&1 | Out-String)
    $dupCode = $LASTEXITCODE
    Check 'AG01 two task main COFF objects fail to link (duplicate main)' (($dupCode -ne 0) -and ($dupText -match '(?i)(multiple definition|duplicate symbol|already defined).*main')) ('exit=' + $dupCode + ' ' + ($dupText -replace '\s+', ' '))
    $idemExe = Join-Path $ag01dir 'idem.exe'
    Remove-Item $idemExe -Force -ErrorAction SilentlyContinue
    & $ag01cc (Join-Path $tests 'interop/ag01_idem_main.c') $ag01objs['ag01_lib_a'] -o $idemExe 2>&1 | Out-Null
    Check 'AG01 C links the COFF idempotence object' ($LASTEXITCODE -eq 0) ('compiler=' + $ag01cc + ' exit=' + $LASTEXITCODE)
    if (Test-Path $idemExe) {
        $r = RunExe $idemExe
        Check 'AG01 idempotence COFF program exits 0' ($r.Code -eq 0) ('code=' + $r.Code + ' ' + $r.Text)
        CheckLines 'AG01 second luasing_init keeps the mutated COFF global' $r.Out @('a=11', 'a=99')
    } else {
        Check 'AG01 idempotence COFF program exits 0' $false 'executable not created'
        CheckLines 'AG01 second luasing_init keeps the mutated COFF global' '' @('a=11', 'a=99')
    }
} else {
    Skip 'AG01 two-object COFF link and run (ab order)' 'no C compiler (gcc/clang) found on PATH or in the usual install paths'
    Skip 'AG01 two-object COFF link and run (ba order)' 'no C compiler (gcc/clang) found on PATH or in the usual install paths'
    Skip 'AG01 duplicate-main COFF link' 'no C compiler (gcc/clang) found on PATH or in the usual install paths'
    Skip 'AG01 idempotence COFF link and run' 'no C compiler (gcc/clang) found on PATH or in the usual install paths'
}

# ---- baremetal-x64 freestanding profile (AA01) ----
Write-Host '== baremetal-x64 profile (AA01) =='
$bmdir = Join-Path $out 'baremetal'
New-Item -ItemType Directory -Force -Path $bmdir | Out-Null
$bmobj = Join-Path $bmdir 'kernel.obj'
$bmc = Compile (Join-Path $tests 'interop/baremetal_min.lsg') $bmobj 'baremetal-x64' '--emit-object'
Check 'baremetal minimal kernel object compiles' $bmc.Ok $bmc.Text
if ($bmc.Ok) {
    $bmbytes = [System.IO.File]::ReadAllBytes($bmobj)
    $isElf = ($bmbytes.Length -gt 4 -and $bmbytes[0] -eq 0x7F -and $bmbytes[1] -eq 0x45 -and $bmbytes[2] -eq 0x4C -and $bmbytes[3] -eq 0x46)
    Check 'baremetal object is an ELF relocatable' $isElf 'not ELF'
}
$bmd = Compile (Join-Path $tests 'interop/baremetal_min.lsg') (Join-Path $bmdir 'kernel.bin') 'baremetal-x64'
Check 'baremetal direct mode is rejected' ((-not $bmd.Ok) -and ($bmd.Code -eq 1)) ("code=" + $bmd.Code)
Check 'baremetal direct message names emit-object' ($bmd.Text -match 'emit-object') $bmd.Text
$bmmain = Compile (Join-Path $tests 'security/baremetal_main.lsg') (Join-Path $bmdir 'main.obj') 'baremetal-x64' '--emit-object'
Check 'baremetal rejects a process main' ((-not $bmmain.Ok) -and ($bmmain.Text -match 'no special meaning')) $bmmain.Text
$bmrej = [ordered]@{
    'baremetal_say' = 'needs a console';
    'baremetal_read_line' = 'needs console input';
    'baremetal_file' = 'needs a filesystem';
    'baremetal_env' = 'needs an environment';
    'baremetal_time' = 'needs a clock/timer service';
    'baremetal_arg' = 'needs process arguments';
    'baremetal_vault' = 'needs an OS keystore';
    'baremetal_heap' = 'uses the heap, which is off by default';
    'baremetal_arena' = 'allocates text in the hosted arena';
    'baremetal_dll' = 'there is no dynamic loader'
}
foreach ($name in $bmrej.Keys) {
    $c = Compile (Join-Path $tests "security/$name.lsg") (Join-Path $bmdir "$name.obj") 'baremetal-x64' '--emit-object'
    $noOut = -not (Test-Path (Join-Path $bmdir "$name.obj"))
    $msg = ($c.Text -match [regex]::Escape($bmrej[$name])) -and ($c.Text -match 'help:')
    Check "baremetal rejects $name" (($c.Code -eq 1) -and $msg -and $noOut) ("code=" + $c.Code + " " + $c.Text)
}

# ---- baremetal AA06/AA07/AA08 kernel in QEMU ----
Write-Host '== baremetal kernel in QEMU (AA06/AA07/AA08) =='
$barex = Join-Path $out 'baremetal_example'
New-Item -ItemType Directory -Force -Path $barex | Out-Null
$barek = Compile (Join-Path $root 'examples/baremetal/kernel.lsg') (Join-Path $barex 'kernel.obj') 'baremetal-x64' '--emit-object'
Check 'AA08 example kernel compiles to an object' $barek.Ok $barek.Text
$bclang = (Get-Command clang -ErrorAction SilentlyContinue | Select-Object -First 1).Source
$blld = (Get-Command ld.lld -ErrorAction SilentlyContinue | Select-Object -First 1).Source
$bobjcopy = (Get-Command llvm-objcopy -ErrorAction SilentlyContinue | Select-Object -First 1).Source
if ($barek.Ok -and $bclang -and $blld -and $bobjcopy -and (Test-Path $qemu)) {
    & $bclang --target=x86_64-elf -c (Join-Path $root 'examples/baremetal/stub.s') -o (Join-Path $barex 'stub.o') 2>&1 | Out-Null
    Check 'AA06 boot stub assembles' ($LASTEXITCODE -eq 0) ("clang exit=" + $LASTEXITCODE)
    & $blld -T (Join-Path $root 'examples/baremetal/linker.ld') -z noexecstack (Join-Path $barex 'stub.o') (Join-Path $barex 'kernel.obj') -o (Join-Path $barex 'kernel.elf') 2>&1 | Out-Null
    Check 'AA06 kernel links' ($LASTEXITCODE -eq 0) ("lld exit=" + $LASTEXITCODE)
    if (Test-Path (Join-Path $barex 'kernel.elf')) {
        & $bobjcopy -O binary (Join-Path $barex 'kernel.elf') (Join-Path $barex 'kernel.bin') 2>&1 | Out-Null
        Check 'AA06 flat image produced' ($LASTEXITCODE -eq 0) ("objcopy exit=" + $LASTEXITCODE)
    }
    if (Test-Path (Join-Path $barex 'kernel.bin')) {
        $bserial = Join-Path $barex 'serial.txt'
        Remove-Item $bserial -Force -ErrorAction SilentlyContinue
        $bp = Start-Process -FilePath $qemu -PassThru -WindowStyle Hidden -ArgumentList @(
            '-kernel', (Join-Path $barex 'kernel.bin'), '-display', 'none',
            '-serial', "file:$bserial", '-monitor', 'none', '-no-reboot', '-m', '128M')
        $bdeadline = (Get-Date).AddSeconds(10)
        while ((Get-Date) -lt $bdeadline) {
            Start-Sleep -Milliseconds 200
            if ((Test-Path $bserial) -and ((Get-Content $bserial -Raw) -match 'out of pages again')) { break }
        }
        Start-Sleep -Milliseconds 300
        if ((-not $bp.HasExited)) { Stop-Process -Id $bp.Id -Force -ErrorAction SilentlyContinue }
        $btext = if (Test-Path $bserial) { Get-Content $bserial -Raw } else { '' }
        $blines = @(if (Test-Path $bserial) { Get-Content $bserial })
        Check 'AA06 QEMU boot prints the kernel line on COM1' ($blines -contains 'Luasing baremetal OK') $btext
        Check 'AA07 timer interrupt line printed from the handler path' ($blines -contains 'Luasing interrupts OK') $btext
        $bmm = [regex]::Match($btext, '(?m)^memory map entries: (\d+)$')
        Check 'AA08 reports a non-empty Multiboot map' ($bmm.Success -and ([int]$bmm.Groups[1].Value -gt 0)) $btext
        $bfree = [regex]::Match($btext, '(?m)^free pages: (\d+)$')
        Check 'AA08 reports usable free pages' ($bfree.Success -and ([int]$bfree.Groups[1].Value -gt 0)) $btext
        Check 'AA08 refuses to free a reserved kernel page' ($blines -contains 'free kernel page: no') $btext
        Check 'AA08 allocations avoid reserved ranges' (($blines -contains 'alloc a reserved range: no') -and ($blines -contains 'alloc b reserved range: no')) $btext
        Check 'AA08 free and reuse succeeds' (($blines -contains 'free a: yes') -and ($blines -contains 'reused a: yes')) $btext
        $ba = [regex]::Match($btext, '(?m)^alloc a: (\S+)$').Groups[1].Value
        $ba2 = [regex]::Match($btext, '(?m)^realloc a: (\S+)$').Groups[1].Value
        Check 'AA08 reallocation returns the same page' ($ba -and $ba -eq $ba2) ("alloc=$ba realloc=$ba2")
        Check 'AA08 exhaustion matches the map''s usable pages' (($blines -contains 'pages match usable: yes') -and ($blines -contains 'out of pages again: yes')) $btext
        Check 'AA08 serial output has the full 15-line report' ($blines.Count -eq 15) ("lines=" + $blines.Count + " " + $btext)
    }
} else {
    Skip 'AA06/AA07/AA08 QEMU boot check' 'clang, ld.lld, llvm-objcopy or QEMU is missing'
}

# ---- C-style .lsgh headers ----
Write-Host '== C-style headers (.lsgh) =='
$incdir = Join-Path $out 'include'
New-Item -ItemType Directory -Force -Path $incdir | Out-Null
$incmain = Compile (Join-Path $tests 'include/main.lsg') (Join-Path $incdir 'main.exe')
Check 'include compiles a .lsgh header diamond' $incmain.Ok $incmain.Text
if ($incmain.Ok) {
    $incrun = RunExe (Join-Path $incdir 'main.exe')
    Check 'include program exit code' ($incrun.Code -eq 0) ("code=" + $incrun.Code + " " + $incrun.Text)
    CheckLines 'include program output' $incrun.Out @('42', '3')
} else {
    CheckLines 'include program output' '' @('42', '3')
}
$incbad = Compile (Join-Path $tests 'include/bad_main.lsg') (Join-Path $incdir 'bad.exe')
Check 'include error exit code' ($incbad.Code -eq 1) ("code=" + $incbad.Code + " " + $incbad.Text)
Check 'include error points into the header' ($incbad.Text -match 'bad\.lsgh: line 2, column 10') $incbad.Text
Check 'include error creates no output' (-not (Test-Path (Join-Path $incdir 'bad.exe'))) 'output file created'

# ---- AD04 --include-path ----
$search = Join-Path $tests 'include/search'
$searchInc = Join-Path $search 'inc2'
$searchOut = Join-Path $incdir 'search'
New-Item -ItemType Directory -Force -Path $searchOut | Out-Null
$main42 = Join-Path $search 'main42.lsg'
$answer = Join-Path $searchInc 'answer.lsg'
$answerOut = Join-Path $searchOut 'main42.exe'
$r = RunProcess $lsgc (((QuoteArg $main42) + ' ' + (QuoteArg $answer) + ' --include-path ' + (QuoteArg (Join-Path $tests 'include')) + ' --include-path ' + (QuoteArg $searchInc) + ' -o ' + (QuoteArg $answerOut))) 60000
Check 'include path searches the second directory' ($r.Code -eq 0) ("code=" + $r.Code + " " + (($r.Out + $r.Err) -replace '\s+', ' '))
if ($r.Code -eq 0) {
    $rr = RunExe $answerOut
    CheckLines 'include path search output' $rr.Out @('42')
} else {
    CheckLines 'include path search output' '' @('42')
}
# Resolution must not depend on the compiler's current working directory.
$cwdOut = Join-Path $searchOut 'cwd.exe'
$r = RunProcess $lsgc (((QuoteArg $main42) + ' ' + (QuoteArg $answer) + ' --include-path ' + (QuoteArg (Join-Path $tests 'include')) + ' --include-path ' + (QuoteArg $searchInc) + ' -o ' + (QuoteArg $cwdOut))) 60000 (Join-Path $tests 'include')
Check 'include path works from another cwd' ($r.Code -eq 0) ("code=" + $r.Code + " " + (($r.Out + $r.Err) -replace '\s+', ' '))
if ($r.Code -eq 0) {
    $rr = RunExe $cwdOut
    CheckLines 'include path other cwd output' $rr.Out @('42')
} else {
    CheckLines 'include path other cwd output' '' @('42')
}
$dedupeOut = Join-Path $searchOut 'dedupe.exe'
$r = RunProcess $lsgc (((QuoteArg (Join-Path $search 'dedupe.lsg')) + ' ' + (QuoteArg $answer) + ' --include-path=' + (QuoteArg $searchInc) + ' -o ' + (QuoteArg $dedupeOut))) 60000
Check 'include path reaches the same header by two routes' ($r.Code -eq 0) ("code=" + $r.Code + " " + (($r.Out + $r.Err) -replace '\s+', ' '))
if ($r.Code -eq 0) {
    $rr = RunExe $dedupeOut
    CheckLines 'include path canonical header output' $rr.Out @('42')
} else {
    CheckLines 'include path canonical header output' '' @('42')
}
$missingOut = Join-Path $searchOut 'missing.exe'
$r = RunProcess $lsgc (((QuoteArg (Join-Path $search 'missing.lsg')) + ' --include-path ' + (QuoteArg $searchInc) + ' -o ' + (QuoteArg $missingOut))) 60000
Check 'include path missing header exit code' ($r.Code -eq 1) ("code=" + $r.Code + " " + (($r.Out + $r.Err) -replace '\s+', ' '))
Check 'include path missing header lists tried paths' (($r.Err -match 'tried:') -and $r.Err.Contains((Join-Path $search 'nothere.lsgh')) -and $r.Err.Contains((Join-Path $searchInc 'nothere.lsgh'))) $r.Err
Check 'include path missing header omits verbatim prefix' ((-not $r.Err.Contains('\\?\')) -and (-not $r.Err.Contains('//?/'))) $r.Err
Check 'include path missing header creates no output' (-not (Test-Path $missingOut)) 'output file created'
$r = RunProcess $lsgc '--help' 15000
Check 'include path is documented in --help' (($r.Code -eq 0) -and $r.Out.Contains('--include-path')) (($r.Out + $r.Err) -replace '\s+', ' ')

# ---- AC01 namespaced modules and multiple inputs ----
Write-Host '== AC01 namespaced modules =='
$mod = Join-Path $tests 'modules'
$modout = Join-Path $out 'modules'
New-Item -ItemType Directory -Force -Path $modout | Out-Null
$modmain = Join-Path $modout 'main.exe'
$r = RunProcess $lsgc (((QuoteArg (Join-Path $mod 'main.lsg')) + ' ' + (QuoteArg (Join-Path $mod 'math3d.lsg')) + ' -o ' + (QuoteArg $modmain))) 60000
Check 'modules compile a namespaced library and consumer' ($r.Code -eq 0) ("code=" + $r.Code + " " + (($r.Out + $r.Err) -replace '\s+', ' '))
if ($r.Code -eq 0) {
    $rr = RunExe $modmain
    Check 'modules program exit code' ($rr.Code -eq 0) ("code=" + $rr.Code + " " + $rr.Text)
    CheckLines 'modules program output' $rr.Out @('7', '15', '3', '3')
} else {
    CheckLines 'modules program output' '' @('7', '15', '3', '3')
}
$r = RunProcess $lsgc (((QuoteArg (Join-Path $mod 'double.lsg')) + ' ' + (QuoteArg (Join-Path $mod 'math3d.lsg')) + ' -o ' + (QuoteArg (Join-Path $modout 'double.exe')))) 60000
Check 'modules double include compiles' ($r.Code -eq 0) ("code=" + $r.Code + " " + (($r.Out + $r.Err) -replace '\s+', ' '))
if ($r.Code -eq 0) {
    $rr = RunExe (Join-Path $modout 'double.exe')
    CheckLines 'modules double include output' $rr.Out @('14')
} else {
    CheckLines 'modules double include output' '' @('14')
}
$r = RunProcess $lsgc (((QuoteArg (Join-Path $mod 'unique.lsg')) + ' ' + (QuoteArg (Join-Path $mod 'math3d.lsg')) + ' -o ' + (QuoteArg (Join-Path $modout 'unique.exe')))) 60000
Check 'modules unique unqualified call compiles' ($r.Code -eq 0) ("code=" + $r.Code + " " + (($r.Out + $r.Err) -replace '\s+', ' '))
if ($r.Code -eq 0) {
    $rr = RunExe (Join-Path $modout 'unique.exe')
    CheckLines 'modules unique unqualified call output' $rr.Out @('12')
} else {
    CheckLines 'modules unique unqualified call output' '' @('12')
}
$r = RunProcess $lsgc (((QuoteArg (Join-Path $mod 'alias.lsg')) + ' ' + (QuoteArg (Join-Path $mod 'math3d.lsg')) + ' -o ' + (QuoteArg (Join-Path $modout 'alias.exe')))) 60000
Check 'modules include alias compiles' ($r.Code -eq 0) ("code=" + $r.Code + " " + (($r.Out + $r.Err) -replace '\s+', ' '))
if ($r.Code -eq 0) {
    $rr = RunExe (Join-Path $modout 'alias.exe')
    CheckLines 'modules include alias output' $rr.Out @('15', '18')
} else {
    CheckLines 'modules include alias output' '' @('15', '18')
}
$r = RunProcess $lsgc (((QuoteArg (Join-Path $mod 'local_override.lsg')) + ' ' + (QuoteArg (Join-Path $mod 'math3d.lsg')) + ' -o ' + (QuoteArg (Join-Path $modout 'local_override.exe')))) 60000
Check 'modules local definition compiles' ($r.Code -eq 0) ("code=" + $r.Code + " " + (($r.Out + $r.Err) -replace '\s+', ' '))
if ($r.Code -eq 0) {
    $rr = RunExe (Join-Path $modout 'local_override.exe')
    CheckLines 'modules local definition output' $rr.Out @('50', '15')
} else {
    CheckLines 'modules local definition output' '' @('50', '15')
}
$modtypecases = @(
    @{ Name = 'homonymous namespaced types'; Files = @('vec_main.lsg', 'vecalpha.lsg', 'vecbeta.lsg'); Out = @('5', '20', '7', '9', '0', '1') },
    @{ Name = 'homonymous namespaced aliases'; Files = @('vec_typealias.lsg', 'vecalpha.lsg', 'vecbeta.lsg'); Out = @('5', '20') },
    @{ Name = 'unique unqualified type'; Files = @('vec_unique.lsg', 'vecalpha.lsg'); Out = @('7', '0') },
    @{ Name = 'include alias type'; Files = @('vec_alias.lsg', 'vecalpha.lsg'); Out = @('7', '7') },
    @{ Name = 'global and namespaced homonymous types'; Files = @('vec_global_main.lsg', 'vecalpha.lsg'); Out = @('5', '100', '7') },
    @{ Name = 'qualified namespaced enum member'; Files = @('paint_use.lsg'); Out = @('1', '10', '10') },
    @{ Name = 'namespaced task as value'; Files = @('ops_use.lsg', 'ops.lsg'); Out = @('42', '42', '4', 'true') }
)
foreach ($case in $modtypecases) {
    $dst = Join-Path $modout (($case.Name -replace ' ', '_') + '.exe')
    $argLine = (($case.Files | ForEach-Object { QuoteArg (Join-Path $mod $_) }) -join ' ') + ' -o ' + (QuoteArg $dst)
    $r = RunProcess $lsgc $argLine 60000
    Check ("modules " + $case.Name + " compile") ($r.Code -eq 0) ("code=" + $r.Code + " " + (($r.Out + $r.Err) -replace '\s+', ' '))
    if ($r.Code -eq 0) {
        $rr = RunExe $dst
        CheckLines ("modules " + $case.Name + " output") $rr.Out $case.Out
    } else {
        CheckLines ("modules " + $case.Name + " output") '' $case.Out
    }
}
$modinc1 = Join-Path $modout 'includes_forward.exe'
$modinc2 = Join-Path $modout 'includes_reverse.exe'
$r1 = RunProcess $lsgc (((QuoteArg (Join-Path $mod 'includes_forward.lsg')) + ' ' + (QuoteArg (Join-Path $mod 'alpha.lsg')) + ' ' + (QuoteArg (Join-Path $mod 'beta.lsg')) + ' -o ' + (QuoteArg $modinc1))) 60000
$r2 = RunProcess $lsgc (((QuoteArg (Join-Path $mod 'includes_reverse.lsg')) + ' ' + (QuoteArg (Join-Path $mod 'alpha.lsg')) + ' ' + (QuoteArg (Join-Path $mod 'beta.lsg')) + ' -o ' + (QuoteArg $modinc2))) 60000
Check 'modules include order compiles' (($r1.Code -eq 0) -and ($r2.Code -eq 0)) (("forward=" + $r1.Code + " " + (($r1.Out + $r1.Err) -replace '\s+', ' ')) + " reverse=" + $r2.Code + " " + (($r2.Out + $r2.Err) -replace '\s+', ' '))
if (($r1.Code -eq 0) -and ($r2.Code -eq 0)) {
    $o1 = (RunExe $modinc1).Out
    $o2 = (RunExe $modinc2).Out
    CheckLines 'modules include order output' ($o1 + "`n" + $o2) @('2', '3', '2', '3')
} else {
    CheckLines 'modules include order output' '' @('2', '3', '2', '3')
}
$r = RunProcess $lsgc (((QuoteArg (Join-Path $mod 'counter_main.lsg')) + ' ' + (QuoteArg (Join-Path $mod 'counter.lsg')) + ' -o ' + (QuoteArg (Join-Path $modout 'counter.exe')))) 60000
Check 'modules shared named global compiles' ($r.Code -eq 0) ("code=" + $r.Code + " " + (($r.Out + $r.Err) -replace '\s+', ' '))
if ($r.Code -eq 0) {
    $rr = RunExe (Join-Path $modout 'counter.exe')
    CheckLines 'modules shared named global output' $rr.Out @('1', '1', '1')
} else {
    CheckLines 'modules shared named global output' '' @('1', '1', '1')
}
$r = RunProcess $lsgc (((QuoteArg (Join-Path $mod 'plain_main.lsg')) + ' ' + (QuoteArg (Join-Path $mod 'plain.lsg')) + ' -o ' + (QuoteArg (Join-Path $modout 'plain.exe')))) 60000
Check 'modules no-namespace header compiles' ($r.Code -eq 0) ("code=" + $r.Code + " " + (($r.Out + $r.Err) -replace '\s+', ' '))
if ($r.Code -eq 0) {
    $rr = RunExe (Join-Path $modout 'plain.exe')
    CheckLines 'modules no-namespace header output' $rr.Out @('49')
} else {
    CheckLines 'modules no-namespace header output' '' @('49')
}
$modorder1 = Join-Path $modout 'order1.exe'
$modorder2 = Join-Path $modout 'order2.exe'
$r1 = RunProcess $lsgc (((QuoteArg (Join-Path $mod 'two_main.lsg')) + ' ' + (QuoteArg (Join-Path $mod 'alpha.lsg')) + ' ' + (QuoteArg (Join-Path $mod 'beta.lsg')) + ' -o ' + (QuoteArg $modorder1))) 60000
$r2 = RunProcess $lsgc (((QuoteArg (Join-Path $mod 'two_main.lsg')) + ' ' + (QuoteArg (Join-Path $mod 'beta.lsg')) + ' ' + (QuoteArg (Join-Path $mod 'alpha.lsg')) + ' -o ' + (QuoteArg $modorder2))) 60000
Check 'modules order-independent compilation' (($r1.Code -eq 0) -and ($r2.Code -eq 0)) (("order1=" + $r1.Code + " " + (($r1.Out + $r1.Err) -replace '\s+', ' ')) + " order2=" + $r2.Code + " " + (($r2.Out + $r2.Err) -replace '\s+', ' '))
if (($r1.Code -eq 0) -and ($r2.Code -eq 0)) {
    $o1 = (RunExe $modorder1).Out
    $o2 = (RunExe $modorder2).Out
    CheckLines 'modules order-independent output' ($o1 + "`n" + $o2) @('11', '12', '11', '12')
} else {
    CheckLines 'modules order-independent output' '' @('11', '12', '11', '12')
}
$modobj = Join-Path $modout 'math3d.obj'
Remove-Item $modobj -Force -ErrorAction SilentlyContinue
$r = RunProcess $lsgc (((QuoteArg (Join-Path $mod 'math3d.lsg')) + ' --emit-object -o ' + (QuoteArg $modobj))) 60000
Check 'modules emit an object file' (($r.Code -eq 0) -and (Test-Path $modobj)) ("code=" + $r.Code + " " + (($r.Out + $r.Err) -replace '\s+', ' '))
$modnegs = @(
    @{ Name = 'missing definition'; Files = @('neg_missing.lsg'); Message = 'has no implementation' };
    @{ Name = 'signature mismatch'; Files = @('neg_sig.lsg'); Message = 'does not match its header declaration' };
    @{ Name = 'duplicate definition'; Files = @('neg_dup_a.lsg', 'neg_dup_b.lsg'); Message = 'is defined more than once' };
    @{ Name = 'private task access'; Files = @('neg_private_main.lsg', 'neg_private.lsg'); Message = 'is not declared in namespace' };
    @{ Name = 'include cycle'; Files = @('neg_cycle.lsg'); Message = 'include cycle detected' };
    @{ Name = 'body in namespaced header'; Files = @('neg_body.lsg'); Message = 'cannot contain a task body' };
    @{ Name = 'namespace in implementation'; Files = @('neg_ns_impl.lsg'); Message = 'may only be declared in a .lsgh header' };
    @{ Name = 'missing main'; Files = @('neg_zero.lsg', 'math3d.lsg'); Message = "missing 'task main'" };
    @{ Name = 'two main tasks'; Files = @('neg_two_a.lsg', 'neg_two_b.lsg', 'math3d.lsg'); Message = "more than one 'main'" };
    @{ Name = 'ambiguous unqualified call'; Files = @('neg_ambiguous.lsg', 'alpha.lsg', 'beta.lsg'); Message = 'is ambiguous; qualify it with one of' };
    @{ Name = 'ambiguous implementation'; Files = @('neg_impl_ambiguous.lsg', 'alpha.lsg', 'beta.lsg'); Message = 'is ambiguous because included headers declare it in' };
    @{ Name = 'ambiguous type'; Files = @('vec_ambig_type.lsg', 'vecalpha.lsg', 'vecbeta.lsg'); Message = "type 'Vec' is ambiguous because included headers declare it in" };
    @{ Name = 'cross-namespace type'; Files = @('vec_cross.lsg', 'vecalpha.lsg', 'vecbeta.lsg'); Message = 'expected vecalpha.Vec but got vecbeta.Vec' };
    @{ Name = 'unknown qualified enum member'; Files = @('paint_bad.lsg'); Message = 'unknown enum value paint.Color.rojo' };
    @{ Name = 'task value signature mismatch'; Files = @('ops_bad_sig.lsg', 'ops.lsg'); Message = 'expected task(text) -> integer but got task(integer) -> integer' };
    @{ Name = 'private task as value'; Files = @('ops_private.lsg', 'ops.lsg'); Message = "task 'secret' is private to namespace 'ops'" };
    @{ Name = 'duplicate input file'; Files = @('main.lsg', 'main.lsg', 'math3d.lsg'); Message = 'passed more than once' }
)
foreach ($case in $modnegs) {
    $dst = Join-Path $modout ('neg_' + ($case.Name -replace ' ', '_') + '.exe')
    Remove-Item $dst -Force -ErrorAction SilentlyContinue
    $argLine = (($case.Files | ForEach-Object { QuoteArg (Join-Path $mod $_) }) -join ' ') + ' -o ' + (QuoteArg $dst)
    $r = RunProcess $lsgc $argLine 60000
    $text = ($r.Out + $r.Err) -replace '\s+', ' '
    Check ("modules reject " + $case.Name) (($r.Code -ne 0) -and ($text -match [regex]::Escape($case.Message)) -and (-not ($text -match '#line')) -and (-not (Test-Path $dst))) ("code=" + $r.Code + " " + $text)
}

# ---- AD05: real locations and UTF-8 BOM handling ----
Write-Host '== AD05 diagnostics and BOM =='
$ad05 = Join-Path $out 'ad05'
New-Item -ItemType Directory -Force -Path $ad05 | Out-Null
$zeroOut = Join-Path $ad05 'zero.exe'
$r = RunProcess $lsgc (((QuoteArg (Join-Path $mod 'math3d.lsg')) + ' -o ' + (QuoteArg $zeroOut))) 60000
$text = ($r.Out + $r.Err) -replace '\s+', ' '
Check 'AD05 missing main has no fake location or #line' (($r.Code -eq 1) -and ($text -match "missing 'task main'") -and (-not ($text -match '#line')) -and (-not ($text -match '-->'))) ("code=" + $r.Code + " " + $text)
$twoOut = Join-Path $ad05 'two.exe'
Remove-Item $twoOut -Force -ErrorAction SilentlyContinue
$r = RunProcess $lsgc (((QuoteArg (Join-Path $mod 'neg_two_a.lsg')) + ' ' + (QuoteArg (Join-Path $mod 'neg_two_b.lsg')) + ' ' + (QuoteArg (Join-Path $mod 'math3d.lsg')) + ' -o ' + (QuoteArg $twoOut))) 60000
$text = ($r.Out + $r.Err) -replace '\s+', ' '
Check 'AD05 two main tasks report both real locations' (($r.Code -eq 1) -and ($text -match 'neg_two_a\.lsg: line 3') -and ($text -match 'neg_two_b\.lsg: line 3') -and (-not ($text -match '#line'))) ("code=" + $r.Code + " " + $text)
$bomBytes = [byte[]](0xEF, 0xBB, 0xBF)
$utf8NoBom = New-Object System.Text.UTF8Encoding($false)
[IO.File]::WriteAllBytes((Join-Path $ad05 'header.lsgh'), $bomBytes + $utf8NoBom.GetBytes("namespace bomlib`n`nconst BOM_VALUE: integer = 7`n"))
[IO.File]::WriteAllBytes((Join-Path $ad05 'main.lsg'), $bomBytes + $utf8NoBom.GetBytes("include `"header.lsgh`"`n`ntask main()`n    say(bomlib.BOM_VALUE)`nend`n"))
$bomOut = Join-Path $ad05 'main.exe'
$r = RunProcess $lsgc (((QuoteArg (Join-Path $ad05 'main.lsg')) + ' -o ' + (QuoteArg $bomOut))) 60000
Check 'AD05 BOM .lsg and .lsgh compile' ($r.Code -eq 0) ("code=" + $r.Code + " " + (($r.Out + $r.Err) -replace '\s+', ' '))
if ($r.Code -eq 0) {
    $rr = RunExe $bomOut
    CheckLines 'AD05 BOM program output' $rr.Out @('7')
} else {
    CheckLines 'AD05 BOM program output' '' @('7')
}
$bomBad = Join-Path $ad05 'bad.lsg'
[IO.File]::WriteAllBytes($bomBad, $bomBytes + $utf8NoBom.GetBytes("task main()`n    say(nope)`nend`n"))
$r = RunProcess $lsgc (((QuoteArg $bomBad) + ' -o ' + (QuoteArg (Join-Path $ad05 'bad.exe')))) 60000
Check 'AD05 BOM keeps diagnostic columns unshifted' (($r.Code -eq 1) -and ($r.Err -match 'line 2, column 9')) ("code=" + $r.Code + " " + $r.Err)
$bomMid = Join-Path $ad05 'mid.lsg'
[IO.File]::WriteAllBytes($bomMid, $utf8NoBom.GetBytes("task main()`n    say(1)`n" + [char]0xFEFF + "`n    say(2)`nend`n"))
$r = RunProcess $lsgc (((QuoteArg $bomMid) + ' -o ' + (QuoteArg (Join-Path $ad05 'mid.exe')))) 60000
Check 'AD05 rejects a BOM away from the start' (($r.Code -eq 1) -and ($r.Err -match 'unexpected character') -and (-not ($r.Err -match '#line'))) ("code=" + $r.Code + " " + $r.Err)

# ---- callbacks with a trampoline (Z07) ----
Write-Host '== callbacks (win-x64) =='
$cbobj = Join-Path $out 'callback.obj'
$cbc = Compile (Join-Path $tests 'interop/callback.lsg') $cbobj 'win-x64' '--emit-object'
Check 'Z07 callback object compiles (win-x64)' $cbc.Ok $cbc.Text
$cbcc = $null
foreach ($cand in @('gcc', 'clang')) {
    $g = Get-Command $cand -ErrorAction SilentlyContinue
    if ($g) { $cbcc = $g.Source; break }
}
if (-not $cbcc) {
    foreach ($p in @('C:\msys64\mingw64\bin\gcc.exe', 'C:\msys64\ucrt64\bin\gcc.exe',
                     'C:\mingw64\bin\gcc.exe', 'C:\ProgramData\mingw64\mingw64\bin\gcc.exe')) {
        if (Test-Path $p) { $cbcc = $p; break }
    }
}
if ($cbcc -and $cbc.Ok) {
    $cbexe = Join-Path $out 'callback.exe'
    Remove-Item $cbexe -Force -ErrorAction SilentlyContinue
    & $cbcc (Join-Path $tests 'interop/callback_main.c') $cbobj -o $cbexe 2>&1 | Out-Null
    Check 'Z07 callback C links with the trampoline (win-x64)' ($LASTEXITCODE -eq 0) ("gcc exit=" + $LASTEXITCODE)
    if (Test-Path $cbexe) {
        $cbr = RunExe $cbexe
        Check 'Z07 callback program exits 0 (win-x64)' ($cbr.Code -eq 0) ("code=" + $cbr.Code + " " + $cbr.Text)
        CheckLines 'Z07 callback output (win-x64)' $cbr.Out @('cb=11105')
    } else {
        Check 'Z07 callback program exits 0 (win-x64)' $false 'executable not created'
        CheckLines 'Z07 callback output (win-x64)' '' @('cb=11105')
    }
} else {
    Skip 'Z07 callback link and run (win-x64)' 'no C compiler (gcc/clang) found on this machine'
}

# ---- AD03: a namespaced library task crosses the C boundary as a callback ----
Write-Host '== namespaced task callback (win-x64) =='
$opsCbObj = Join-Path $out 'ops_callback.obj'
$opsCbArgs = ((QuoteArg (Join-Path $mod 'ops_callback_use.lsg')) + ' ' + (QuoteArg (Join-Path $mod 'ops_callback.lsg')) + ' --target win-x64 --emit-object -o ' + (QuoteArg $opsCbObj))
$opsCbBuild = RunProcess $lsgc $opsCbArgs 60000
Check 'AD03 namespaced callback object compiles (win-x64)' ($opsCbBuild.Code -eq 0) ("code=" + $opsCbBuild.Code + " " + (($opsCbBuild.Out + $opsCbBuild.Err) -replace '\s+', ' '))
if ($cbcc -and $opsCbBuild.Code -eq 0) {
    $opsCbExe = Join-Path $out 'ops_callback.exe'
    Remove-Item $opsCbExe -Force -ErrorAction SilentlyContinue
    & $cbcc (Join-Path $tests 'interop/callback_main.c') $opsCbObj -o $opsCbExe 2>&1 | Out-Null
    Check 'AD03 namespaced callback links with the trampoline (win-x64)' ($LASTEXITCODE -eq 0) ("gcc exit=" + $LASTEXITCODE)
    if (Test-Path $opsCbExe) {
        $opsCbRun = RunExe $opsCbExe
        Check 'AD03 namespaced callback program exits 0 (win-x64)' ($opsCbRun.Code -eq 0) ("code=" + $opsCbRun.Code + " " + $opsCbRun.Text)
        CheckLines 'AD03 namespaced callback output (win-x64)' $opsCbRun.Out @('cb=11105')
    } else {
        Check 'AD03 namespaced callback program exits 0 (win-x64)' $false 'executable not created'
        CheckLines 'AD03 namespaced callback output (win-x64)' '' @('cb=11105')
    }
} elseif (-not $cbcc) {
    Skip 'AD03 namespaced callback link and run (win-x64)' 'no C compiler (gcc/clang) found on this machine'
} else {
    Check 'AD03 namespaced callback links with the trampoline (win-x64)' $false 'object did not compile'
    Check 'AD03 namespaced callback program exits 0 (win-x64)' $false 'object did not compile'
    CheckLines 'AD03 namespaced callback output (win-x64)' '' @('cb=11105')
}

# ---- Windows interop example: C, NASM assembly and C++ (Z06) ----
Write-Host '== interop example (win-x64) =='
$wixe = Join-Path $out 'interop_win'
New-Item -ItemType Directory -Force -Path $wixe | Out-Null
$wc = Compile (Join-Path $root 'examples/interop/win/luasing_interop.lsg') (Join-Path $wixe 'interop.obj') 'win-x64' ('--emit-object --emit-header ' + (QuoteArg (Join-Path $wixe 'luasing.h')))
Check 'win interop Luasing object + header compile' $wc.Ok $wc.Text
$wcc = $null
foreach ($cand in @('gcc', 'clang')) {
    $g = Get-Command $cand -ErrorAction SilentlyContinue
    if ($g) { $wcc = $g.Source; break }
}
if (-not $wcc) {
    foreach ($p in @('C:\msys64\mingw64\bin\gcc.exe', 'C:\msys64\ucrt64\bin\gcc.exe',
                     'C:\mingw64\bin\gcc.exe', 'C:\ProgramData\mingw64\mingw64\bin\gcc.exe')) {
        if (Test-Path $p) { $wcc = $p; break }
    }
}
$wcxx = $null
if ($wcc) {
    $sibling = Join-Path (Split-Path $wcc) 'g++.exe'
    if (Test-Path $sibling) { $wcxx = $sibling }
}
if (-not $wcxx) {
    $g = Get-Command g++ -ErrorAction SilentlyContinue
    if ($g) { $wcxx = $g.Source }
}
if (-not $wcxx) {
    foreach ($p in @('C:\msys64\mingw64\bin\g++.exe', 'C:\msys64\ucrt64\bin\g++.exe',
                     'C:\mingw64\bin\g++.exe', 'C:\ProgramData\mingw64\mingw64\bin\g++.exe')) {
        if (Test-Path $p) { $wcxx = $p; break }
    }
}
$nasm = $null
$g = Get-Command nasm -ErrorAction SilentlyContinue
if ($g) { $nasm = $g.Source }
if (-not $nasm) {
    foreach ($p in @('C:\Program Files\NASM\nasm.exe', 'C:\ProgramData\chocolatey\bin\nasm.exe',
                     'C:\msys64\mingw64\bin\nasm.exe')) {
        if (Test-Path $p) { $nasm = $p; break }
    }
}
if ($wcc -and $wcxx -and $nasm) {
    & $wcc -c (Join-Path $root 'examples/interop/win/helper.c') -o (Join-Path $wixe 'helper_c.o') 2>&1 | Out-Null
    Check 'win interop helper.c compiles' ($LASTEXITCODE -eq 0) ("gcc exit=" + $LASTEXITCODE)
    & $nasm -f win64 (Join-Path $root 'examples/interop/win/helper.asm') -o (Join-Path $wixe 'helper_asm.obj') 2>&1 | Out-Null
    Check 'win interop helper.asm assembles with nasm' ($LASTEXITCODE -eq 0) ("nasm exit=" + $LASTEXITCODE)
    & $wcxx -c (Join-Path $root 'examples/interop/win/main.cpp') '-I' $wixe -o (Join-Path $wixe 'main_cpp.o') 2>&1 | Out-Null
    Check 'win interop main.cpp compiles against luasing.h' ($LASTEXITCODE -eq 0) ("g++ exit=" + $LASTEXITCODE)
    $wexe = Join-Path $wixe 'interop.exe'
    Remove-Item $wexe -Force -ErrorAction SilentlyContinue
    & $wcxx -o $wexe (Join-Path $wixe 'interop.obj') (Join-Path $wixe 'helper_c.o') (Join-Path $wixe 'helper_asm.obj') (Join-Path $wixe 'main_cpp.o') 2>&1 | Out-Null
    Check 'win interop C++/C/asm links with the Luasing object' ($LASTEXITCODE -eq 0) ("link exit=" + $LASTEXITCODE)
    if (Test-Path $wexe) {
        $wr = RunExe $wexe
        Check 'win interop example exits 0' ($wr.Code -eq 0) ("code=" + $wr.Code + " " + $wr.Text)
        CheckLines 'win interop example output' $wr.Out @('luasing_add=42', 'luasing_scale=4.50', 'luasing_from_asm=8', 'luasing_roundtrip=15', 'luasing_c_scale=7.00', 'luasing_c_mix=35')
    } else {
        Check 'win interop example exits 0' $false 'executable not created'
        CheckLines 'win interop example output' '' @('luasing_add=42', 'luasing_scale=4.50', 'luasing_from_asm=8', 'luasing_roundtrip=15', 'luasing_c_scale=7.00', 'luasing_c_mix=35')
    }
} else {
    Skip 'win interop C/C++/asm compile, link and run' 'requires gcc, g++ and nasm (not all found on this machine)'
}

# ---- orphan test guard ----
# Every .lsg file under tests/ (tests/out excluded) must be run by this
# runner: as a key of one of the tables, through an explicit path listed in
# $directWin, or listed in $excludedWin with the reason it is not run. Files
# are matched by their full path relative to tests/ (never by basename), so
# security/flow.lsg cannot hide behind lang/flow, and text mentions in
# comments never count.
$excludedWin = @{
    'bench/bench_fib' = 'benchmark input, not a correctness test (see eval/)'
    'bench/bench_intarray' = 'benchmark input, not a correctness test (see eval/)'
    'bench/bench_loop' = 'benchmark input, not a correctness test (see eval/)'
    'interop/obj_empty' = 'object mode (--emit-object) is linux-x64 only in this phase; run by the Linux suite'
    'interop/obj_exports' = 'object mode (--emit-object) is linux-x64 only in this phase; run by the Linux suite'
    'interop/obj_foreign' = 'object mode (--emit-object) is linux-x64 only in this phase; run by the Linux suite'
    'interop/ffi_linux_so' = 'Linux shared-library imports (direct ELF) are run by the Linux suite'
    'interop/ffi_linux_so_mut' = 'Linux shared-library imports (direct ELF) are run by the Linux suite'
    'interop/ag06_two_libs' = 'Linux shared-library imports (direct ELF) are run by the Linux suite'
    'interop/ag06_backslash_path' = 'Linux shared-library imports (direct ELF) are run by the Linux suite'
    'interop/c_boundary' = 'C ABI boundary (object mode, gcc link) is linux-x64 only; run by the Linux suite'
    'interop/luasing_main' = 'C ABI boundary (object mode, gcc link) is linux-x64 only; run by the Linux suite'
}
$directWin = @(
    'lang/constfold', 'lang/ffi', 'lang/ffi_createfile', 'lang/fsenv', 'lang/global_read_line',
    'lang/ptr_format', 'lang/read_line', 'lang/read_line_full', 'lang/readpwd',
    'lang/sleep_clamp', 'lang/triton_div', 'lang/triton_opt',
    'memory/move_reinit', 'memory/reuse_after_free', 'memory/unsafe_block',
    'memory/valid_borrow', 'memory/borrow_conflict', 'memory/double_free',
    'memory/move_use', 'memory/use_after_free', 'memory/leak',
    'memory/realloc_old_invalid', 'memory/realloc_ignored_invalid',
    'memory/param_free_twice', 'memory/param_free_callee', 'memory/realloc_reassign',
    'memory/loop_double_free', 'memory/loop_move_reuse', 'memory/loop_reassign_free',
    'memory/loop_local_owned', 'memory/loop_free_break',
    'security/fuzz_big_string', 'security/fuzz_deep_call',
    'security/fuzz_many_funcs', 'security/sec_ffi_linux',
    'syntax/a4_text_index_trap',
    'attack/attack', 'uefi/uefi_input', 'uefi/uefi_pointers', 'interop/win_obj', 'interop/callback',
    'interop/baremetal_min', 'interop/baremetal_mmio', 'interop/baremetal_heap',
    'interop/baremetal_trap', 'security/baremetal_main', 'security/baremetal_say',
    'security/baremetal_read_line', 'security/baremetal_file', 'security/baremetal_env',
    'security/baremetal_time', 'security/baremetal_arg', 'security/baremetal_vault',
    'security/baremetal_heap', 'security/baremetal_arena', 'security/baremetal_dll',
    'include/main', 'include/bad_main',
    'include/search/main42', 'include/search/dedupe', 'include/search/missing',
    'include/search/inc2/answer',
    'modules/alias', 'modules/alpha', 'modules/beta', 'modules/counter', 'modules/counter_main',
    'modules/double', 'modules/includes_forward', 'modules/includes_reverse',
    'modules/local_override', 'modules/main', 'modules/math3d', 'modules/plain',
    'modules/plain_main', 'modules/unique', 'modules/two_main',
    'modules/neg_ambiguous', 'modules/neg_body', 'modules/neg_ns_impl', 'modules/neg_impl_ambiguous',
    'modules/neg_cycle', 'modules/neg_dup_a', 'modules/neg_dup_b', 'modules/neg_missing',
    'modules/neg_private', 'modules/neg_private_main', 'modules/neg_sig',
    'modules/neg_two_a', 'modules/neg_two_b', 'modules/neg_zero',
    'modules/vecalpha', 'modules/vecbeta', 'modules/vec_ambig_type', 'modules/vec_cross',
    'modules/vec_global_main', 'modules/vec_main', 'modules/vec_unique', 'modules/vec_alias',
    'modules/vec_typealias',
    'modules/paint_use', 'modules/paint_bad',
    'modules/ops', 'modules/ops_use', 'modules/ops_bad_sig', 'modules/ops_private',
    'modules/ops_callback', 'modules/ops_callback_use',
    'vault/vault_capacity', 'vault/vault_ok', 'vault/vault_tamper'
)
$referenced = @{}
foreach ($k in $lang.Keys) { $referenced["lang/$k"] = $true }
foreach ($k in $rejects.Keys) { $referenced["security/$k"] = $true }
foreach ($k in $traps.Keys) { $referenced["security/$k"] = $true }
foreach ($k in $syn.Keys) { $referenced["syntax/$k"] = $true }
foreach ($d in $directWin) { $referenced[$d] = $true }
foreach ($d in @('interop/obj_weak_a', 'interop/obj_weak_b', 'interop/obj_foreign_mut',
                 'interop/ag01_lib_a', 'interop/ag01_lib_b',
                 'interop/ag01_main_a', 'interop/ag01_main_b',
                 'security/sec_export_reserved_main', 'security/sec_export_reserved_luasing_init')) {
    $referenced[$d] = $true
}
$orphans = @()
$testsPrefix = $tests.TrimEnd('\', '/') + [System.IO.Path]::DirectorySeparatorChar
# The exclusion is a full directory prefix (with the trailing separator), so
# tests/outside/, tests/output/ or tests/out2/ are NOT excluded and their
# .lsg files have to be registered like any other. -Force also walks hidden
# and system entries (Linux sees .hidden/ too). Do not use -Filter *.lsg:
# Windows matches it case-insensitively and also matches .lsgh headers; check
# the extension explicitly. An upper-case .LSG is still caught.
$outPrefix = (Join-Path $tests 'out') + [System.IO.Path]::DirectorySeparatorChar
foreach ($f in (Get-ChildItem $tests -Recurse -Force -File)) {
    if ($f.Extension -ne '.lsg' -and $f.Extension -ne '.LSG') { continue }
    if ($f.FullName.StartsWith($outPrefix, [System.StringComparison]::OrdinalIgnoreCase)) { continue }
    $rel = $f.FullName.Substring($testsPrefix.Length)
    $rel = $rel.Substring(0, $rel.Length - 4).Replace('\', '/')
    if (-not $referenced.ContainsKey($rel) -and -not $excludedWin.ContainsKey($rel)) {
        $orphans += $rel
    }
}
Check 'no orphan tests' ($orphans.Count -eq 0) ($orphans -join ', ')

Write-Host ''
Write-Host ("result: " + $pass + " passed, " + $fail + " failed, " + $skip + " skipped")
if ($fail -gt 0) { foreach ($n in $failed) { Write-Host ("  failure: " + $n) -ForegroundColor Red }; exit 1 }
exit 0