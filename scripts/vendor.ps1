# Henter og patcher de to crates, som Whatsapp-rs ændrer en smule:
#   egui 0.38.0 (tekstmarkering i tekstbokse) og whatsapp-rust 0.8.0 (stemme- og opkald).
# Samme patches og samme sha256 som upstreams build.ps1. Kører kun, når noget mangler.
$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot

function Use-PatchedCrate($name, $version, $sha, $patch, $file, $replace) {
    $full = "$name-$version"
    $patchPath = Join-Path $PSScriptRoot "patches\$patch"
    $dir = Join-Path $Root "vendor\$full"
    $stamp = Join-Path $dir ".samlet-patch"
    $want = (Get-FileHash $patchPath -Algorithm SHA256).Hash + ($replace | ForEach-Object { $_ -join "|" } | Out-String).GetHashCode()
    if ((Test-Path $stamp) -and (Get-Content $stamp -Raw).Trim() -eq $want) {
        Write-Host "vendor: $full er klar"
        return
    }
    $crate = Join-Path $env:TEMP "$full.crate"
    if (-not ((Test-Path $crate) -and (Get-FileHash $crate -Algorithm SHA256).Hash -eq $sha)) {
        Write-Host "vendor: henter $full"
        Invoke-WebRequest "https://static.crates.io/crates/$name/$full.crate" -OutFile $crate -UseBasicParsing
        if ((Get-FileHash $crate -Algorithm SHA256).Hash -ne $sha) { throw "$full.crate matcher ikke sin sha256" }
    }
    if (Test-Path $dir) { Remove-Item $dir -Recurse -Force }
    New-Item -ItemType Directory -Force (Join-Path $Root "vendor") | Out-Null
    $tar = Join-Path $env:SystemRoot "System32\tar.exe"
    if (-not (Test-Path $tar)) { $tar = "tar.exe" }
    & $tar -xzf $crate -C (Join-Path $Root "vendor")
    if ($LASTEXITCODE -ne 0) { throw "kunne ikke udpakke $crate" }
    $utf8 = New-Object Text.UTF8Encoding $false
    $target = Join-Path $dir $file
    [IO.File]::WriteAllText($target, [IO.File]::ReadAllText($target) + [IO.File]::ReadAllText($patchPath), $utf8)
    foreach ($r in $replace) {
        $target = Join-Path $dir $r[0]
        $src = [IO.File]::ReadAllText($target)
        if (-not $src.Contains($r[1])) { throw "$full : kan ikke finde '$($r[1])' i $($r[0])" }
        [IO.File]::WriteAllText($target, $src.Replace($r[1], $r[2]), $utf8)
    }
    Set-Content $stamp $want
    Write-Host "vendor: $full er patchet"
}

Use-PatchedCrate "whatsapp-rust" "0.8.0" "204a05d308aa7fc32e53ae4f0ffddce5e4c0722d6676eeb76375b066842e1dd6" "whatsapp-rust-pdo.rs" "src\pdo.rs" @(
    @("src\voip_control\wacore_backend.rs", "fn with_platform_audio_codec(engine: CallEngine) -> CallEngine {",
      "fn with_platform_audio_codec(engine: CallEngine) -> CallEngine {`n    #[cfg(not(feature = `"voip-libopus`"))]`n    let engine = crate::pdo::with_app_opus(engine);"),
    @("Cargo.toml", "[dependencies.rtc-dtls]", "[dependencies.rcgen]`nversion = `"0.14.8`"`ndefault-features = false`n`n[dependencies.rtc-dtls]"),
    @("src\voip\transport\native.rs", "Certificate::generate_self_signed(vec![`"wa-voip`".to_owned()], provider.crypto())",
      "Certificate::generate_self_signed_with_alg(vec![`"wa-voip`".to_owned()], &rcgen::PKCS_ECDSA_P256_SHA256, provider.crypto())")
)

Use-PatchedCrate "egui" "0.38.0" "e31ec8afef9124ff0d878187fc02023e61af8823e328bbefd4a4c2b112ca438b" "egui-text.rs" "src\text_selection\text_cursor_state.rs" @(
    @("src\text_selection\text_cursor_state.rs", "fn select_word_at(text: &str, ccursor: CCursor) -> CCursorRange {",
      "fn select_word_at(text: &str, ccursor: CCursor) -> CCursorRange {`n    let r = word_range(text, ccursor.index.0, false);`n    CCursorRange::two(CCursor::new(r.start), CCursor::new(r.end))`n}`n`n#[allow(dead_code)]`nfn egui_select_word_at(text: &str, ccursor: CCursor) -> CCursorRange {"),
    @("src\widgets\text_edit\builder.rs", "galley.cursor_from_pos(", "crate::text_selection::text_cursor_state::cursor_from_pos(&galley, "),
    @("src\input_state\mod.rs", "pub(crate) fn press_click_count", "pub fn press_click_count")
)
