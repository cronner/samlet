# Kører cargo med MSVC'ets miljø sat op (så link.exe og Windows-bibliotekerne findes).
param([Parameter(ValueFromRemainingArguments = $true)][string[]]$CargoArgs)
$cargo = Join-Path $env:USERPROFILE ".cargo\bin\cargo.exe"
if (-not (Test-Path $cargo)) { $cargo = "cargo" }
$env:PATH = (Join-Path $env:USERPROFILE ".cargo\bin") + ";" + $env:PATH

# Find vcvars64.bat: kendte stier og vswhere (bemærk: ProgramFiles(x86) kan mangle mellemrum i Git Bash).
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
$argline = ($CargoArgs | ForEach-Object { if ($_ -match '\s') { '"' + $_ + '"' } else { $_ } }) -join ' '
if ($vcvars) {
    cmd /c "`"$vcvars`" >nul && `"$cargo`" $argline"
} else {
    & $cargo @CargoArgs
}
exit $LASTEXITCODE
