$base='C:\Users\tonyq\OneDrive\Escritorio\Luasing\eval'
foreach ($lang in @('lsg','c','go')) {
  Push-Location "$base\collatz\$lang"
  $exe = if ($lang -eq 'lsg') { '.\collatz_lsg.exe' } elseif ($lang -eq 'c') { '.\collatz_c.exe' } else { '.\collatz_go.exe' }
  $sw=[Diagnostics.Stopwatch]::StartNew(); & $exe | Out-Null; $sw.Stop()
  Write-Host "$lang run=$([math]::Round($sw.Elapsed.TotalMilliseconds,1))ms"
  Pop-Location
}
Push-Location "$base\collatz\py"
$sw=[Diagnostics.Stopwatch]::StartNew(); python collatz.py | Out-Null; $sw.Stop()
Write-Host "py run=$([math]::Round($sw.Elapsed.TotalMilliseconds,1))ms"
Pop-Location
