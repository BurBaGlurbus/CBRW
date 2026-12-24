# Packs CBRW for other PCs: target\CBRW-<version>-windows.zip with the program, Steam's library,
# the importers and uv.exe. Nothing of Crab Game is in it.
#   .\package.ps1 -Version v1.0.0
param([Parameter(Mandatory)][string]$Version)
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot

$uv = (Get-Command uv).Source
$cargo = if (Get-Command cargo -ErrorAction SilentlyContinue) { 'cargo' } else { "$env:USERPROFILE\.cargo\bin\cargo.exe" }
$build = 'target\package'
$name = "CBRW-$Version-windows"
$folder = "$build\$name"

# The C runtime goes into the program, because not every PC has it. The paths of this
# computer's packages do not.
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { "$env:USERPROFILE\.cargo" }
$flags = @('-Ctarget-feature=+crt-static', "--remap-path-prefix=$cargoHome=cargo")
$env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]0x1f
& $cargo build --release --locked --bin CBRW --target-dir $build
if ($LASTEXITCODE -ne 0) { throw 'The build failed.' }

if (Test-Path $folder) { Remove-Item -Recurse -Force $folder }
New-Item -ItemType Directory -Force "$folder\importers" | Out-Null
Copy-Item "$build\release\CBRW.exe", "$build\release\steam_api64.dll", $uv, 'packaging\*' $folder
Copy-Item 'importers\*.py' "$folder\importers"

# Zip files hold local times. A file "from the future" would be converted again at every start.
Get-ChildItem $folder -Recurse -File | ForEach-Object { $_.LastWriteTime = (Get-Date).AddDays(-2) }

$zip = "target\$name.zip"
if (Test-Path $zip) { Remove-Item $zip }
Compress-Archive $folder $zip
Get-FileHash $zip | Format-List Path, Hash
