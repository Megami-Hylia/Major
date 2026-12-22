# Puts together the downloads for Windows, in dist. First: cargo build --release --locked -p major-desktop
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$root = Split-Path $PSScriptRoot -Parent
$cache = "$root\target\package"
$dist = "$root\dist"
New-Item -ItemType Directory -Force $cache, $dist | Out-Null

# scrcpy, ADB, UxPlay and their sources do not change between versions: they come from the 0.5.1 package, checked.
$archive = "$cache\Major-0.5.1-win-x64.zip"
$expected = '2196d658b8db598d051324d17443ea36dfada133e3eec3aa8bea200c5f03cb41'
if (-not (Test-Path $archive)) {
    Invoke-WebRequest -UseBasicParsing 'https://github.com/Megami-Hylia/Major/releases/download/v0.5.1/Major-0.5.1-win-x64.zip' -OutFile $archive
}
if ((Get-FileHash $archive).Hash -ne $expected) { throw 'The 0.5.1 package does not match its SHA-256.' }
$old = "$cache\runtime"
if (Test-Path $old) { Remove-Item $old -Recurse -Force }
Expand-Archive $archive $old

function Pack([string]$folder, [string]$name) {
    if (Test-Path "$dist\$name") { Remove-Item "$dist\$name" }
    Compress-Archive $folder "$dist\$name"
    "$name · $([math]::Round((Get-Item "$dist\$name").Length / 1MB, 1)) MB"
}

$app = "$cache\app\Major"
if (Test-Path "$cache\app") { Remove-Item "$cache\app" -Recurse -Force }
New-Item -ItemType Directory $app, "$app\scripts" | Out-Null
Copy-Item "$root\target\release\Major.exe", "$root\LICENSE", "$root\THIRD_PARTY_NOTICES.md", "$root\packaging\LEGGIMI.txt" $app
Copy-Item "$root\scripts\Configure-AirPlayFirewall.ps1" "$app\scripts"
Copy-Item "$old\Major\tools" $app -Recurse
Copy-Item "$root\third-party" $app -Recurse
Remove-Item "$app\third-party\airplay\sources" -Recurse
Pack $app 'Major-Windows-x64.zip'

$sources = "$cache\sources\Major-sorgenti-terze-parti"
if (Test-Path "$cache\sources") { Remove-Item "$cache\sources" -Recurse -Force }
New-Item -ItemType Directory $sources | Out-Null
Copy-Item "$old\Major\third-party", "$root\THIRD_PARTY_NOTICES.md" $sources -Recurse
Remove-Item "$sources\third-party\dotnet*"
# Logs of the original build: only paths of the computer it ran on. The recipes are in scripts.
Remove-Item "$sources\third-party\airplay\*-build*.txt", "$sources\third-party\airplay\*-observed.txt"
New-Item -ItemType Directory "$sources\scripts" | Out-Null
Copy-Item "$root\scripts\airplay", "$root\scripts\bootstrap-airplay.ps1" "$sources\scripts" -Recurse
Pack $sources 'Major-sorgenti-terze-parti.zip'
