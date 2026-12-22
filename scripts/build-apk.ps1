# Builds apk\Major-Android.apk, signed. Needs only what is in .tools (JDK, Android SDK and NDK) and Rust.
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
$android = "$root\android"
$out = "$root\target\apk"
$version = [regex]::Match((Get-Content "$root\Cargo.toml" -Raw), 'version = "(\d+)\.(\d+)\.(\d+)"')
$name = $version.Groups[1..3].Value -join '.'
$number = [int]$version.Groups[1].Value * 10000 + [int]$version.Groups[2].Value * 100 + [int]$version.Groups[3].Value
$env:JAVA_HOME = (Get-ChildItem "$root\.tools\jdk" -Directory | Select-Object -First 1).FullName
$java = "$env:JAVA_HOME\bin"
$tools = "$root\.tools\sdk\build-tools\36.0.0"
$platform = "$root\.tools\sdk\platforms\android-36\android.jar"
$clang = "$((Get-ChildItem "$root\.tools\sdk\ndk" -Directory | Select-Object -First 1).FullName)\toolchains\llvm\prebuilt\windows-x86_64\bin"
$env:Path = "$java;$env:Path"

function Run {
    # No named parameters: PowerShell would take the tools' own options for itself.
    $program, $rest = $args
    # Tools write notes on the error channel: only the exit code decides.
    $ErrorActionPreference = 'Continue'
    & $program @rest 2>&1 | ForEach-Object { "$_" }
    if ($LASTEXITCODE -ne 0) { throw "$program failed ($LASTEXITCODE)" }
}

if (Test-Path $out) { Remove-Item $out -Recurse -Force }
New-Item -ItemType Directory -Force "$out\classes", "$out\gen", "$out\dex", "$out\libs\lib", "$root\apk" | Out-Null

# The engine, for every kind of phone.
$targets = @(
    @('aarch64-linux-android', 'arm64-v8a', 'aarch64-linux-android26'),
    @('armv7-linux-androideabi', 'armeabi-v7a', 'armv7a-linux-androideabi26'),
    @('x86_64-linux-android', 'x86_64', 'x86_64-linux-android26'))
foreach ($t in $targets) {
    $key = $t[0].Replace('-', '_')
    Set-Item "env:CC_$key" "$clang\$($t[2])-clang.cmd"
    Set-Item "env:AR_$key" "$clang\llvm-ar.exe"
    Set-Item "env:CARGO_TARGET_$($key.ToUpper())_LINKER" "$clang\$($t[2])-clang.cmd"
    Set-Item "env:CARGO_TARGET_$($key.ToUpper())_RUSTFLAGS" "-C link-arg=-Wl,-z,max-page-size=16384 --remap-path-prefix=$env:USERPROFILE\.cargo=cargo --remap-path-prefix=$root=major"
}
Run cargo build --release --manifest-path "$root\Cargo.toml" -p major-android --target $targets[0][0] --target $targets[1][0] --target $targets[2][0]
foreach ($t in $targets) {
    New-Item -ItemType Directory -Force "$out\libs\lib\$($t[1])" | Out-Null
    Copy-Item "$root\target\$($t[0])\release\libmajor.so" "$out\libs\lib\$($t[1])\"
}

# Resources, Java, one package.
Run "$tools\aapt2.exe" compile --dir "$android\res" -o "$out\res.zip"
Run "$tools\aapt2.exe" link "$out\res.zip" -I $platform --manifest "$android\AndroidManifest.xml" --java "$out\gen" --min-sdk-version 26 --target-sdk-version 36 --version-code $number --version-name $name -o "$out\base.apk"
$sources = Get-ChildItem "$android\java", "$out\gen" -Recurse -Filter *.java | ForEach-Object FullName
Run "$java\javac.exe" -encoding UTF-8 '-Xlint:-options' -source 17 -target 17 -classpath $platform -d "$out\classes" @sources
Run "$java\jar.exe" cf "$out\classes.jar" -C "$out\classes" .
Run "$tools\d8.bat" --release --min-api 26 --lib $platform --output "$out\dex" "$out\classes.jar"
Run "$java\jar.exe" uf "$out\base.apk" -C "$out\dex" classes.dex
Run "$java\jar.exe" uf0 "$out\base.apk" -C "$out\libs" lib
Run "$tools\zipalign.exe" -P 16 -f 4 "$out\base.apk" "$out\aligned.apk"

# The key stays the same for ever: phones accept updates only from the same one. Keep a copy of the signing folder.
$signing = "$root\signing"
if (-not (Test-Path "$signing\major.p12")) {
    New-Item -ItemType Directory -Force $signing | Out-Null
    $bytes = New-Object byte[] 24
    [Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($bytes)
    [IO.File]::WriteAllText("$signing\password.txt", [Convert]::ToBase64String($bytes))
    Run "$java\keytool.exe" -genkeypair -keystore "$signing\major.p12" -storetype PKCS12 -alias major -keyalg RSA -keysize 3072 -validity 20000 -dname 'CN=Major' '-storepass:file' "$signing\password.txt"
}
Run "$tools\apksigner.bat" sign --ks "$signing\major.p12" --ks-pass "file:$signing\password.txt" --out "$root\apk\Major-Android.apk" "$out\aligned.apk"
Remove-Item "$root\apk\Major-Android.apk.idsig" -ErrorAction SilentlyContinue
Run "$tools\apksigner.bat" verify --verbose "$root\apk\Major-Android.apk"
Run "$tools\zipalign.exe" -c -P 16 4 "$root\apk\Major-Android.apk"
"apk\Major-Android.apk · $name · $([math]::Round((Get-Item "$root\apk\Major-Android.apk").Length / 1MB, 1)) MB"
