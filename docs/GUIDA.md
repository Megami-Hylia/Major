# Guida

## Dal computer al telefono Android (USB / ADB)

Il telefono si apre in una finestra separata, che puoi ridimensionare. Le scelte di qualità valgono dalla sessione successiva; per una connessione più fluida prova 1280 px e 4 Mbps.

| Premi | Effetto |
|---|---|
| Clic / trascinamento | Tocca / trascina sul telefono |
| Rotella | Scorre |
| Alt sinistro + F, oppure F11 | Schermo intero |
| Alt sinistro + ← / → | Ruota la vista sul computer |
| Alt sinistro + R | Chiede la rotazione ad Android |
| Alt sinistro + H / B | Home / Indietro |
| Ctrl + V | Incolla gli appunti sul telefono |
| Alt sinistro + C | Copia la selezione del telefono sul PC |

**Registrazione:** selezionala prima dell'avvio e chiudi la sessione normalmente, così il file MP4 viene completato.

**Senza cavo (Android 11 o successivo):** sul telefono attiva **Debug wireless**, poi in Major scegli **Collega via Wi-Fi (ADB)**. Il codice di Debug wireless è diverso da quello dell'app Major. Anche le due porte, per associare e per connettersi, sono diverse tra loro.

## App Android

- Il codice temporaneo ha 32 caratteri, dura 2 minuti e vale per un solo telefono. **Nuovo codice** ne crea un altro.
- Android chiede il consenso a ogni condivisione. Puoi interrompere dall'app o dalla notifica.
- Se la rete cade, l'app riprova da sola per circa un minuto e mezzo.
- **Revoca telefoni associati** sul PC li scollega tutti.

## iPhone e iPad

Usa **Duplica schermo** nel Centro di Controllo, con i due rettangoli sovrapposti: il pulsante AirPlay dentro un lettore musicale o video è un'altra cosa. **F11** apre lo schermo intero, **Esc** lo chiude.

Per dimenticare i dispositivi Apple associati, chiudi Major e cancella `uxplay.register` e `uxplay.pem` da `%LOCALAPPDATA%\Major\airplay-session`.

## Se qualcosa non funziona

**Il PC non compare o il telefono non lo raggiunge**

- Controlla che i dispositivi siano sulla stessa rete, non su una rete ospiti. Una VPN o l'isolamento dei client del router bloccano il collegamento.
- Il firewall di Windows deve consentire Major e `tools\airplay\uxplay.exe`. Se sposti la cartella, il permesso va dato di nuovo.
- Porte usate, da non aprire sul router: TCP 49977 per l'app Android; UDP 5353, TCP 7000–7002 e UDP 6000–6002 per iPhone e iPad.

Per creare le regole AirPlay, da PowerShell aperto come amministratore nella cartella di Major:

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\Configure-AirPlayFirewall.ps1
```

Le regole valgono per le reti private. Se Windows considera pubblica la rete di casa, aggiungi `-Profile Public`.

**Il telefono via cavo non compare**

- Usa un cavo che trasmetta dati, sblocca il telefono e accetta la richiesta.
- Alcuni telefoni richiedono il driver USB del produttore.

**Schermo nero:** succede con le app che proteggono i contenuti.

**Diagnostica:** da **Impostazioni → Apri cartella diagnostica**. Gli errori imprevisti sono in `crash.log`. I file restano sul PC e possono contenere nomi e indirizzi della tua rete: guardali prima di condividerli.

## Avvio diretto su una pagina

```powershell
.\Major.exe --airplay
```

```powershell
.\Major.exe --receive
```

`--settings` apre le impostazioni. La pagina iniziale si può scegliere anche da lì.
