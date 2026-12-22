# Plays beeps with silence between them while Recoon records, and notes when each one began.
$ErrorActionPreference = "Stop"
New-Item -ItemType Directory -Force videos | Out-Null
$exe = (Resolve-Path Recoon-windows-x64.exe).Path
Get-CimInstance Win32_SoundDevice | Format-Table Name, Status | Out-String | Write-Host

# Windows Server keeps desktop apps from the microphone until someone allows it.
$microphone = "HKCU:\Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone"
foreach ($key in $microphone, "$microphone\NonPackaged", $microphone.Replace("HKCU", "HKLM")) {
    New-Item -Force $key | Out-Null
    Set-ItemProperty $key Value Allow
}
Get-PnpDevice -Class AudioEndpoint | Format-Table Status, FriendlyName | Out-String | Write-Host

# A tone of 300 ms: 48 kHz, 16 bit, one channel.
$rate = 48000; $count = [int]($rate * 0.3)
$w = New-Object IO.BinaryWriter ([IO.File]::Create("$pwd/beep.wav"))
$w.Write([Text.Encoding]::ASCII.GetBytes("RIFF")); $w.Write([int](36 + $count * 2))
$w.Write([Text.Encoding]::ASCII.GetBytes("WAVEfmt ")); $w.Write([int]16); $w.Write([int16]1); $w.Write([int16]1)
$w.Write([int]$rate); $w.Write([int]($rate * 2)); $w.Write([int16]2); $w.Write([int16]16)
$w.Write([Text.Encoding]::ASCII.GetBytes("data")); $w.Write([int]($count * 2))
for ($i = 0; $i -lt $count; $i++) { $w.Write([int16](12000 * [Math]::Sin(2 * [Math]::PI * 1000 * $i / $rate))) }
$w.Close()
$player = New-Object System.Media.SoundPlayer "$pwd/beep.wav"
$player.Load()

function Record($name, $more) {
    Write-Host "== $name $more"
    $p = Start-Process $exe "--selftest 9 videos/$name.mp4 $more" -PassThru -RedirectStandardOutput "videos/$name.txt"
    # The first beep comes about two seconds after the recording begins.
    Start-Sleep 7
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $began = foreach ($pause in 700, 1700, 1000, 0) {
        $clock.Elapsed.TotalSeconds.ToString("F3", [cultureinfo]::InvariantCulture)
        $player.PlaySync()
        Start-Sleep -Milliseconds $pause
    }
    if (!$p.WaitForExit(30000)) { $p.Kill(); throw "$name did not end" }
    "beeps $($began -join ' ')" | Add-Content "videos/$name.txt"
    Get-Content "videos/$name.txt" | Write-Host
    if ($p.ExitCode) { throw "$name ended with $($p.ExitCode)" }
}

# Another program listens to the same speaker, to tell a fault of Recoon from one of this machine.
function Reference($name) {
    pip install --quiet --disable-pip-version-check soundcard==0.4.5 "numpy<2.3" | Out-Null
    $p = Start-Process python "tools/hear-windows.py videos/$name.reference" -PassThru -NoNewWindow
    $timer = [Diagnostics.Stopwatch]::StartNew()
    while (!$p.HasExited -and $timer.Elapsed.TotalSeconds -lt 40) { $player.PlaySync(); Start-Sleep -Milliseconds 400 }
    if (!$p.HasExited) { $p.Kill() }
    if (!(Test-Path "videos/$name.reference")) { throw "the other program did not run" }
    Get-Content "videos/$name.reference" | Write-Host
}

Record computer "--no-microphone"
Reference computer
Record microphone "--no-computer-sound"
Record both ""
