param([string]$Efi, [string]$OutDir, [string]$Log, [int]$WaitSeconds = 10)
$qemu = 'C:\Program Files\qemu\qemu-system-x86_64.exe'
$boot = $OutDir
New-Item -ItemType Directory -Force -Path (Join-Path $boot 'EFI/BOOT') | Out-Null
Copy-Item $Efi (Join-Path $boot 'EFI/BOOT/BOOTX64.EFI') -Force
Copy-Item 'C:\Program Files\qemu\share\edk2-x86_64-code.fd' $OutDir -Force
Copy-Item 'C:\Program Files\qemu\share\edk2-i386-vars.fd' $OutDir -Force
$port = Get-Random -Minimum 5700 -Maximum 5799
$args = @(
    '-drive', ('if=pflash,format=raw,unit=0,readonly=on,file=' + (Join-Path $OutDir 'edk2-x86_64-code.fd')),
    '-drive', ('if=pflash,format=raw,unit=1,file=' + (Join-Path $OutDir 'edk2-i386-vars.fd')),
    '-drive', ('file=fat:rw:' + $boot + ',format=raw'),
    '-net', 'none', '-display', 'none',
    '-serial', ('file:' + $Log),
    '-monitor', ('tcp:127.0.0.1:' + $port + ',server,nowait'),
    '-no-reboot')
$p = Start-Process -FilePath $qemu -PassThru -WindowStyle Hidden -ArgumentList $args
Start-Sleep -Seconds $WaitSeconds
try {
    $cl = New-Object System.Net.Sockets.TcpClient('127.0.0.1', $port)
    $st = $cl.GetStream()
    $wr = New-Object System.IO.StreamWriter($st)
    $wr.AutoFlush = $true
    $wr.WriteLine('quit')
    Start-Sleep -Milliseconds 500
    $cl.Close()
} catch { }
Start-Sleep -Seconds 1
if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue }
if (Test-Path $Log) { (Get-Content $Log -Raw).Replace([string][char]13, '') }
