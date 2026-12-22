# Sviluppo

## Struttura

| Cartella | Contenuto |
|---|---|
| `desktop/` | App per Windows: Rust, interfaccia [Slint](https://slint.dev) |
| `android/` | App per Android: schermate in Java, motore video e rete in Rust |
| `stream/` | Protocollo comune a telefono e PC, con i test |
| `apk/` | L'APK firmato dell'ultima versione |
| `scripts/` | Pacchetti, APK, licenze, ricompilazione di UxPlay |
| `packaging/` | File aggiunti allo ZIP per Windows |
| `third-party/` | Licenze e ricette dei componenti inclusi, sorgenti modificati di UxPlay |

Il codice della versione 0.5.1, in .NET, è nel [tag v0.5.1](https://github.com/Megami-Hylia/Major/tree/v0.5.1).

## Windows

Servono [Rust](https://rustup.rs) e i Build Tools di Visual Studio con l'SDK di Windows.

```powershell
cargo test -p major-stream -p major-desktop
```

```powershell
cargo build --release --locked -p major-desktop
```

```powershell
.\scripts\package-windows.ps1
```

L'ultimo comando scarica dalla versione 0.5.1 i programmi inclusi (scrcpy, ADB, UxPlay), ne controlla l'impronta e crea gli ZIP in `dist`. L'app li cerca nella cartella `tools` accanto a `Major.exe`.

La variabile `MAJOR_DATA` indica una cartella diversa per impostazioni e associazioni, utile nelle prove. Per provare **Ricevi da Android** senza telefono c'è un telefono simulato, che trasmette un file H.264:

```powershell
cargo run -p major-stream --example phone -- 127.0.0.1 CODICE 10 1080x2400=video.h264
```

## Android

In `.tools`, che non fa parte del repository, servono:

- `jdk\<cartella del JDK 21>`
- `sdk\platforms\android-36`, `sdk\build-tools\36.0.0`, `sdk\ndk\28.2.13676358`

```powershell
rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android
```

```powershell
.\scripts\build-apk.ps1
```

Il risultato è `apk\Major-Android.apk`. Al primo avvio lo script crea la chiave di firma in `signing`, che è esclusa da Git: va conservata e mai pubblicata, perché Android accetta gli aggiornamenti solo dalla stessa chiave.

## Pubblicare una versione

1. Aggiorna `version` in `Cargo.toml`, `docs/NOTE_VERSIONE.md`, `packaging/LEGGIMI.txt` e la tabella delle versioni nel README.
2. Esegui `scripts\build-apk.ps1` e, se sono cambiate le librerie, `python scripts\licenses.py > third-party\rust-LICENSES.txt`.
3. Invia il commit, poi un tag `vX.Y.Z` uguale alla versione: GitHub Actions compila la versione Windows e pubblica tutti i file.
