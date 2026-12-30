# Formindsker et skærmbillede, så det kan læses her (maks. bredde og JPEG-kvalitet).
param([string]$In, [string]$Out, [int]$Width = 1100, [int]$Quality = 72)
Add-Type -AssemblyName System.Drawing
$src = [System.Drawing.Image]::FromFile($In)
$h = [int]($src.Height * $Width / $src.Width)
$dst = New-Object System.Drawing.Bitmap $Width, $h
$g = [System.Drawing.Graphics]::FromImage($dst)
$g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
$g.DrawImage($src, 0, 0, $Width, $h)
$g.Dispose()
$src.Dispose()
$codec = [System.Drawing.Imaging.ImageCodecInfo]::GetImageEncoders() | Where-Object { $_.MimeType -eq "image/jpeg" }
$pars = New-Object System.Drawing.Imaging.EncoderParameters 1
$pars.Param[0] = New-Object System.Drawing.Imaging.EncoderParameter([System.Drawing.Imaging.Encoder]::Quality, [long]$Quality)
$dst.Save($Out, $codec, $pars)
$dst.Dispose()
Write-Output "Gemt $Out ($Width x $h)"
