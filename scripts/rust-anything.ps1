# Kører rust-anything med MSVC'ets miljø sat op (så link.exe og Windows-bibliotekerne findes).
param([Parameter(ValueFromRemainingArguments = $true)][string[]]$RaArgs)
$exe = Join-Path $env:USERPROFILE ".cargo\bin\rust-anything.exe"
if (-not (Test-Path $exe)) { $exe = "rust-anything.exe" }
$env:RUSTUP_TOOLCHAIN = "stable-x86_64-pc-windows-msvc"
$env:PATH = (Join-Path $env:USERPROFILE ".cargo\bin") + ";" + $env:PATH
$roots = @($env:ProgramFiles, $env:ProgramW6432, "C:\Program Files", "C:\Program Files (x86)")
$vcvars = $null
foreach ($root in $roots) {
    if (-not $root) { continue }
    foreach ($ver in @("2022", "2019", "2017")) {
        foreach ($ed in @("BuildTools", "Community", "Professional", "Enterprise")) {
            $p = Join-Path $root "Microsoft Visual Studio\$ver\$ed\VC\Auxiliary\Build\vcvars64.bat"
            if (-not $vcvars -and (Test-Path $p)) { $vcvars = $p }
        }
    }
    $vs = Join-Path $root "Microsoft Visual Studio\Installer\vswhere.exe"
    if (-not $vcvars -and (Test-Path $vs)) {
        foreach ($ip in & $vs -all -products * -property installationPath) {
            $p = Join-Path $ip "VC\Auxiliary\Build\vcvars64.bat"
            if (-not $vcvars -and (Test-Path $p)) { $vcvars = $p }
        }
    }
}
$argline = ($RaArgs | ForEach-Object { if ($_ -match '\s') { '"' + $_ + '"' } else { $_ } }) -join ' '
if ($vcvars) {
    cmd /c "`"$vcvars`" >nul && `"$exe`" $argline"
} else {
    & $exe @RaArgs
}
exit $LASTEXITCODE
