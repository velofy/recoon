# Takes pictures of Recoon on this machine, and uses it the way a person does.
$ErrorActionPreference = "Stop"
New-Item -ItemType Directory -Force shots | Out-Null
$exe = (Resolve-Path Recoon-windows-x64.exe).Path

# Windows 11 lets desktop apps leave out the yellow border. Windows Server has that turned off.
$border = "HKCU:\Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\graphicsCaptureWithoutBorder"
foreach ($key in $border, "$border\NonPackaged") {
    New-Item -Force $key | Out-Null
    Set-ItemProperty $key Value Allow
}
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -Namespace Native -Name Keys -MemberDefinition @'
[DllImport("user32.dll")] public static extern void keybd_event(byte key, byte scan, uint flags, System.UIntPtr extra);
[DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
[DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
[DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint x, uint y, uint data, System.UIntPtr extra);
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern System.IntPtr FindWindowW(string name, string title);
[DllImport("user32.dll")] public static extern bool GetWindowRect(System.IntPtr window, int[] r);
'@
[Native.Keys]::SetProcessDPIAware() | Out-Null

function Shoot($name) {
    $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $i = New-Object System.Drawing.Bitmap $b.Width, $b.Height
    [System.Drawing.Graphics]::FromImage($i).CopyFromScreen(0, 0, 0, 0, $i.Size)
    $i.Save("$pwd/shots/$name.png")
}

function Press($letter) {
    $keys = 0x11, 0x12, [byte][char]$letter
    foreach ($k in $keys) { [Native.Keys]::keybd_event($k, 0, 0, [UIntPtr]::Zero) }
    foreach ($k in $keys) { [Native.Keys]::keybd_event($k, 0, 2, [UIntPtr]::Zero) }
}

function Click($x, $y) {
    [Native.Keys]::SetCursorPos($x, $y) | Out-Null
    Start-Sleep -Milliseconds 300
    [Native.Keys]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero)
    [Native.Keys]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 700
}

# Every window, drawn by the app itself at 100% and 200%.
$p = Start-Process $exe "--pictures shots" -PassThru -RedirectStandardOutput shots/log.txt
if (!$p.WaitForExit(20000)) { Shoot "stuck"; $p.Kill(); throw "the pictures did not end" }
Get-Content shots/log.txt | Write-Host
if ($p.ExitCode) { throw "the pictures failed" }
foreach ($f in Get-ChildItem shots/*.bmp) {
    $i = [System.Drawing.Image]::FromFile($f.FullName)
    $i.Save([IO.Path]::ChangeExtension($f.FullName, "png"))
    $i.Dispose()
    Remove-Item $f
}

# The real app in dark mode and then in light mode.
$theme = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"
New-Item -Force $theme | Out-Null
foreach ($light in 0, 1) {
    Set-ItemProperty $theme AppsUseLightTheme $light -Type DWord
    $p = Start-Process $exe -PassThru
    Start-Sleep 3
    Shoot "screen-$(if ($light) { 'light' } else { 'dark' })"
    # The list of frame rates, near the bottom right.
    $r = New-Object int[] 4
    [Native.Keys]::GetWindowRect([Native.Keys]::FindWindowW("Recoon", "Recoon"), $r) | Out-Null
    Click ($r[2] - 78) ($r[3] - 114)
    Shoot "screen-menu-$(if ($light) { 'light' } else { 'dark' })"
    [Native.Keys]::keybd_event(0x1B, 0, 0, [UIntPtr]::Zero); [Native.Keys]::keybd_event(0x1B, 0, 2, [UIntPtr]::Zero)
    Start-Sleep 1
    if (!$light) { taskkill /pid $p.Id | Out-Null; if (!$p.WaitForExit(5000)) { throw "Recoon did not close" } }
}

# The countdown and the bar where they are, which a normal recording leaves out of every picture.
$q = Start-Process $exe "--selftest 3 shots/seen.mp4 --test-camera --show-all" -PassThru -RedirectStandardOutput shots/log.txt
Start-Sleep 3
Shoot "screen-countdown"
Start-Sleep 3
Shoot "screen-bar"
$q.WaitForExit(20000) | Out-Null

# With the shortcuts: record, pause for two seconds, go on, stop.
Press R; Start-Sleep 7
Press P; Start-Sleep 2; Press P; Start-Sleep 2
Shoot "screen-recording"
Press R; Start-Sleep 5
Shoot "screen-finished"
$videos = Join-Path ([Environment]::GetFolderPath("MyVideos")) "Recoon"
Get-ChildItem $videos | Out-String | Write-Host
if (@(Get-ChildItem "$videos/Recoon 20*.mp4").Count -ne 1) { throw "no video in $videos" }
New-Item -ItemType Directory -Force videos | Out-Null
Copy-Item "$videos/Recoon 20*.mp4" videos/shortcuts.mp4
# Closing the video shows the main window again. Closing that ends Recoon.
taskkill /pid $p.Id | Out-Null; Start-Sleep 2
Shoot "screen-after"
taskkill /pid $p.Id | Out-Null
if (!$p.WaitForExit(5000)) { throw "Recoon did not close" }
Get-ItemProperty HKCU:\Software\Velofy\Recoon -ErrorAction SilentlyContinue | Out-String | Write-Host
(Get-Item $exe).VersionInfo | Format-List | Out-String | Write-Host
