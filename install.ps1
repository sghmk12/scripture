# Installs `scripture` (and `scripture-desktop`) on Windows from a GitHub release.
#   irm https://raw.githubusercontent.com/sghmk12/scripture/main/install.ps1 | iex
#   $env:SCRIPTURE_VERSION = "0.1.0"; irm …/install.ps1 | iex
$ErrorActionPreference = "Stop"
$repo = "sghmk12/scripture"
$version = $env:SCRIPTURE_VERSION
if (-not $version) {
  $version = (Invoke-RestMethod "https://api.github.com/repos/$repo/releases/latest").tag_name
}
$version = $version.TrimStart("v")
$target = "x86_64-pc-windows-msvc"
$name = "scripture-v$version-$target"
$url = "https://github.com/$repo/releases/download/v$version"
$dir = if ($env:SCRIPTURE_INSTALL_DIR) { $env:SCRIPTURE_INSTALL_DIR } else { Join-Path $env:LOCALAPPDATA "scripture\bin" }
$tmp = New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ([Guid]::NewGuid()))
Invoke-WebRequest "$url/$name.zip" -OutFile "$tmp\$name.zip"
Invoke-WebRequest "$url/SHA256SUMS" -OutFile "$tmp\SHA256SUMS"
$expected = (Get-Content "$tmp\SHA256SUMS" | Where-Object { $_ -match " $name.zip$" }) -split " " | Select-Object -First 1
$actual = (Get-FileHash "$tmp\$name.zip" -Algorithm SHA256).Hash.ToLower()
if ($expected -ne $actual) { throw "checksum mismatch for $name.zip" }
Expand-Archive "$tmp\$name.zip" -DestinationPath $tmp
New-Item -ItemType Directory -Force -Path $dir | Out-Null
Copy-Item "$tmp\$name\*.exe" $dir -Force
Write-Host "installed to $dir (add it to PATH if needed)"
& "$dir\scripture.exe" --version
