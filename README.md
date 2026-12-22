<p align="center">
  <img src="assets/logo.png" width="128" alt="Logo di Major">
</p>

<h1 align="center">Major</h1>

<p align="center">
  Lo schermo di Android, iPhone e iPad sul tuo PC Windows.<br>
  Via cavo o Wi-Fi, gratis, senza account e senza server esterni.
</p>

<p align="center">
  <a href="https://github.com/Megami-Hylia/Major/releases/latest"><img src="https://img.shields.io/github/v/release/Megami-Hylia/Major?label=versione" alt="Ultima versione"></a>
  <a href="https://github.com/Megami-Hylia/Major/actions/workflows/build.yml"><img src="https://github.com/Megami-Hylia/Major/actions/workflows/build.yml/badge.svg?branch=main" alt="Stato della build"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/licenza-MIT-7544B4" alt="Licenza MIT"></a>
</p>

<p align="center">
  <img src="assets/major-windows.png" width="820" alt="La finestra di Major su Windows, con la pagina per collegare un telefono Android">
</p>

## Download

Clicca sul file che ti serve: il download parte subito, sempre con l'ultima versione.

| Dispositivo | Scarica | Note |
|---|---|---|
| **Computer** · Windows 10/11, 64 bit | [**Major-Windows-x64.zip**](https://github.com/Megami-Hylia/Major/releases/latest/download/Major-Windows-x64.zip) | Niente da installare: estrai e apri |
| **Telefono** · Android 8 o successivo | [**Major-Android.apk**](https://github.com/Megami-Hylia/Major/releases/latest/download/Major-Android.apk) | Serve solo per trasmettere via Wi-Fi |

Su **iPhone e iPad** non si installa niente: basta la versione per computer.

Altri file: [impronte SHA-256](https://github.com/Megami-Hylia/Major/releases/latest/download/SHA256SUMS.txt) · [sorgenti dei componenti di terze parti](https://github.com/Megami-Hylia/Major/releases/latest/download/Major-sorgenti-terze-parti.zip)

### Tutte le versioni

| Versione | Computer | Telefono |
|---|---|---|
| [**0.7.1**](https://github.com/Megami-Hylia/Major/releases/tag/v0.7.1) | [Windows](https://github.com/Megami-Hylia/Major/releases/download/v0.7.1/Major-Windows-x64.zip) | [Android 0.7.1](https://github.com/Megami-Hylia/Major/releases/download/v0.7.1/Major-Android.apk) |
| [0.7.0](https://github.com/Megami-Hylia/Major/releases/tag/v0.7.0) | [Windows](https://github.com/Megami-Hylia/Major/releases/download/v0.7.0/Major-Windows-x64.zip) | [Android 0.7.0](https://github.com/Megami-Hylia/Major/releases/download/v0.7.0/Major-Android.apk) |
| [0.5.1](https://github.com/Megami-Hylia/Major/releases/tag/v0.5.1) | [Windows](https://github.com/Megami-Hylia/Major/releases/download/v0.5.1/Major-0.5.1-win-x64.zip) | [Android 0.3.0](https://github.com/Megami-Hylia/Major/releases/download/v0.5.1/Major-Android-0.3.0-debug.apk) |

> **Hai già l'app Android 0.3.0?** Disinstallala prima di installare la nuova: la firma è cambiata e Android rifiuterebbe l'aggiornamento. Poi associa di nuovo il telefono al PC.

## Come si avvia

### Sul computer

1. Estrai **tutto** lo ZIP in una cartella.
2. Apri `Major.exe`, lasciando le altre cartelle accanto.
3. Scegli come collegare il dispositivo, qui sotto.

L'eseguibile non è firmato, quindi SmartScreen può mostrare un avviso. Prima di proseguire puoi confrontare l'impronta dello ZIP con `SHA256SUMS.txt`: `Get-FileHash .\Major-Windows-x64.zip`.

### Quale collegamento scegliere

| Vuoi | Pagina di Major | Audio | Comandi dal PC |
|---|---|:---:|:---:|
| Vedere **e comandare** un telefono Android | Android USB / ADB | no | sì |
| Vedere un telefono Android via Wi-Fi, con l'app | Ricevi da Android | no | no |
| Vedere un iPhone o un iPad | Ricevi da iPhone/iPad | sì | no |

Per i collegamenti Wi-Fi, computer e dispositivo devono essere sulla stessa rete.

### Android via cavo

1. Sul telefono attiva **Debug USB** nelle opzioni sviluppatore.
2. Collega un cavo dati e accetta la richiesta che appare sul telefono.
3. In Major seleziona il telefono e premi **Avvia mirroring**.

### Android via Wi-Fi, con l'app

1. Installa [Major-Android.apk](https://github.com/Megami-Hylia/Major/releases/latest/download/Major-Android.apk) sul telefono.
2. Sul PC apri **Ricevi da Android**. Se Windows chiede il permesso per la rete, consentilo.
3. Sul telefono scrivi l'indirizzo e il codice mostrati dal PC, poi premi **Associa**. Serve solo la prima volta.
4. Premi **Condividi schermo** e accetta la richiesta di Android. Per mostrare tutto il telefono, cambia **Una sola app** in schermo intero.

### iPhone e iPad

1. Sul PC apri **Ricevi da iPhone/iPad**.
2. Sul dispositivo apri **Centro di Controllo → Duplica schermo** e scegli il nome del PC.
3. Al primo collegamento scrivi il codice mostrato dal PC.

Se il dispositivo non trova il PC, vedi [la guida](docs/GUIDA.md#se-qualcosa-non-funziona).

## Funzioni

- **Mouse e tastiera** sul telefono Android collegato con ADB, e più telefoni insieme.
- **Screenshot e registrazioni** in PNG e MP4, nel percorso USB/ADB.
- **Schermo e audio di iPhone e iPad**, anche a schermo intero.
- **Rotazione automatica** e riconnessione se la rete cade.
- **Qualità a scelta:** dimensione, bitrate e fotogrammi al secondo.
- **Collegamento cifrato** con l'app Android: TLS, codice temporaneo e verifica del PC.
- **Tema chiaro e scuro**, che può seguire quello del sistema.

## Limiti

- Funziona solo in rete locale o via cavo: non passa da Internet.
- Le app protette, come film in streaming e alcune banche, possono apparire nere.
- L'app Android trasmette solo il video. Per comandare il telefono serve il collegamento USB/ADB.
- La 0.7.1 è stata provata con un solo telefono vero, Android 15, collegato via cavo. Le prove in Wi-Fi e con iPhone e iPad sono ancora in corso. Se qualcosa non va, [segnalalo qui](https://github.com/Megami-Hylia/Major/issues).

## Documentazione

- [Guida](docs/GUIDA.md): impostazioni, scorciatoie, firewall e soluzione dei problemi.
- [Sviluppo](docs/SVILUPPO.md): struttura del progetto, compilazione e pubblicazione.
- [Protocollo](docs/PROTOCOLLO.md): come si parlano telefono e PC.

## Licenza

Il codice di Major è distribuito con licenza [MIT](LICENSE). Major include [scrcpy](https://github.com/Genymobile/scrcpy), ADB, [UxPlay](https://github.com/FDH2/UxPlay) (GPL-3.0), GStreamer e FFmpeg, ognuno con la propria licenza: i dettagli sono negli [avvisi sui componenti](THIRD_PARTY_NOTICES.md). L'interfaccia per Windows è realizzata con [Slint](https://slint.dev).

Nomi e personaggi di terzi appartengono ai rispettivi titolari.
