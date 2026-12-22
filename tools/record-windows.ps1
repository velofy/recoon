# Records without a click in several ways and keeps the videos for tools/check-windows.py.
$ErrorActionPreference = "Stop"
New-Item -ItemType Directory -Force videos | Out-Null
$exe = (Resolve-Path Recoon-windows-x64.exe).Path

# Windows 11 lets desktop apps leave out the yellow border. Windows Server has that turned off.
$border = "HKCU:\Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\graphicsCaptureWithoutBorder"
foreach ($key in $border, "$border\NonPackaged") {
    New-Item -Force $key | Out-Null
    Set-ItemProperty $key Value Allow
}

# Ends a program that hangs, after a picture of the screen, which often shows why.
function Fail($p, $name) {
    Add-Type -AssemblyName System.Windows.Forms, System.Drawing
    $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $i = New-Object System.Drawing.Bitmap $b.Width, $b.Height
    [System.Drawing.Graphics]::FromImage($i).CopyFromScreen(0, 0, 0, 0, $i.Size)
    $i.Save("$pwd/videos/$name-stuck.png")
    $p.Kill()
    Get-Content "videos/$name.txt", "videos/$name.err" | Write-Host
    throw "$name did not end"
}

function Record($name, $seconds, $more) {
    $arguments = "--selftest $seconds videos/$name.mp4 $more"
    Write-Host "== $name $more"
    $p = Start-Process $exe $arguments -PassThru -RedirectStandardOutput "videos/$name.txt" -RedirectStandardError "videos/$name.err"
    if (!$p.WaitForExit(45000)) { Fail $p $name }
    Get-Content "videos/$name.txt", "videos/$name.err" | Write-Host
    if ($p.ExitCode) { throw "$name ended with $($p.ExitCode)" }
}

# With nothing on the screen that moves.
(New-Object -ComObject Shell.Application).MinimizeAll(); Start-Sleep 1
Record plain 5 ""
(New-Object -ComObject Shell.Application).UndoMinimizeAll()
Record pause 6 "--test-camera --beep --pause"
Record all 3 "--test-camera --show-all"

# A video file takes the place of the camera, so that reading and decoding run as well.
Record file 3 "--camera-file videos/pause.mp4"

# A larger screen, when this machine can show one.
try { Set-DisplayResolution -Width 1920 -Height 1080 -Force } catch { Write-Host "no larger screen: $_" }
Start-Sleep 2
Record camera 8 "--test-camera --beep"

# Asked to close while it records, Recoon saves first.
Write-Host "== close"
$p = Start-Process $exe "--selftest 60 videos/close.mp4 --test-camera" -PassThru -RedirectStandardOutput videos/close.txt -RedirectStandardError videos/close.err
Start-Sleep 9
taskkill /pid $p.Id
if (!$p.WaitForExit(20000)) { Fail $p "close" }
Get-Content videos/close.txt | Write-Host
if ($p.ExitCode) { throw "close ended with $($p.ExitCode)" }
