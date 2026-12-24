$ErrorActionPreference='Continue'
$root = Split-Path -Parent $PSScriptRoot
$LSGC = Join-Path $root 'target\release\lsgc.exe'
if (-not (Test-Path $LSGC)) { $LSGC = Join-Path $root 'target\x86_64-pc-windows-gnu\release\lsgc.exe' }
$base = $PSScriptRoot
function TimeCmd([scriptblock]$cmd) {
    $sw=[Diagnostics.Stopwatch]::StartNew()
    & $cmd | Out-Null
    $sw.Stop()
    return [math]::Round($sw.Elapsed.TotalMilliseconds,1)
}
foreach ($proj in @('hello','sieve','wc')) {
  Write-Host "=== $proj ==="
  $lsg="$base\$proj\lsg"
  $c="$base\$proj\c"
  $go="$base\$proj\go"
  $py="$base\$proj\py"
  Push-Location $lsg
  $src=if($proj -eq 'hello'){'hello.lsg'} elseif($proj -eq 'sieve'){'sieve.lsg'} else {'wc.lsg'}
  $t=TimeCmd { & $LSGC $src -o out_lsg.exe }
  $sz=(Get-Item out_lsg.exe).Length
  $rt=TimeCmd { .\out_lsg.exe }
  Pop-Location
  Write-Host "Luasing compile=${t}ms size=$sz run=${rt}ms"
  Push-Location $c
  $src=if($proj -eq 'hello'){'hello.c'} elseif($proj -eq 'sieve'){'sieve.c'} else {'wc.c'}
  $t=TimeCmd { gcc -O3 -s $src -o out_c.exe }
  $sz=(Get-Item out_c.exe).Length
  $rt=TimeCmd { .\out_c.exe }
  Pop-Location
  Write-Host "C      compile=${t}ms size=$sz run=${rt}ms"
  Push-Location $go
  $src=if($proj -eq 'hello'){'hello.go'} elseif($proj -eq 'sieve'){'sieve.go'} else {'wc.go'}
  $t=TimeCmd { go build -o out_go.exe $src }
  $sz=(Get-Item out_go.exe).Length
  $rt=TimeCmd { .\out_go.exe }
  Pop-Location
  Write-Host "Go     compile=${t}ms size=$sz run=${rt}ms"
  Push-Location $py
  $src=if($proj -eq 'hello'){'hello.py'} elseif($proj -eq 'sieve'){'sieve.py'} else {'wc.py'}
  $t=TimeCmd { python -m py_compile $src }
  $sz=(Get-Item $src).Length
  $rt=TimeCmd { python $src }
  Pop-Location
  Write-Host "Python compile=N/A size=${sz}bytes(script) run=${rt}ms"
}
