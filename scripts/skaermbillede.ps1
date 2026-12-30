# Starter samlet.exe med nogle argumenter, tager et skærmbillede af vinduet og lukker det igen.
# Brug: powershell -File scripts/skaermbillede.ps1 -Out C:\temp\yt.png -AppArgs "--demo --fane youtube" -Wait 6
param(
    [string]$Out = "$env:TEMP\samlet.png",
    [string]$Exe = "target\debug\samlet.exe",
    [string]$AppArgs = "",
    [int]$Wait = 6
)
Add-Type -AssemblyName System.Drawing
Add-Type @"
using System;
using System.Runtime.InteropServices;
public class Vindue {
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr hdc, uint flags);
    public struct RECT { public int L, T, R, B; }
}
"@
$p = Start-Process -FilePath $Exe -ArgumentList $AppArgs -PassThru
Start-Sleep -Seconds $Wait
$p.Refresh()
$h = $p.MainWindowHandle
if ($h -eq [IntPtr]::Zero) { Write-Output "Intet vindue"; Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue; exit 1 }
$r = New-Object Vindue+RECT
[Vindue]::GetWindowRect($h, [ref]$r) | Out-Null
$w = $r.R - $r.L
$ht = $r.B - $r.T
if ($w -le 0 -or $ht -le 0) { Write-Output "Tomt vindue"; Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue; exit 1 }
$bmp = New-Object System.Drawing.Bitmap $w, $ht
$g = [System.Drawing.Graphics]::FromImage($bmp)
$hdc = $g.GetHdc()
[Vindue]::PrintWindow($h, $hdc, 2) | Out-Null
$g.ReleaseHdc($hdc)
$g.Dispose()
$bmp.Save($Out, [System.Drawing.Imaging.ImageFormat]::Png)
$bmp.Dispose()
Write-Output "Gemt $Out ($w x $ht)"
Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
exit 0
