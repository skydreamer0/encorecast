# EncoreCast

[English](../../README.md) · [繁體中文](README.zh-TW.md) · [简体中文](README.zh-CN.md) · [日本語](README.ja.md) · [한국어](README.ko.md) · [Deutsch](README.de.md) · [Français](README.fr.md) · [Español](README.es.md) · [Português (Brasil)](README.pt-BR.md) · **Italiano**

**Un bis per il tuo vecchio altoparlante di rete.** EncoreCast invia via Wi-Fi l'audio del tuo PC Windows a un altoparlante DLNA.

> In sviluppo (0.3.0) e provato finora su un solo modello di altoparlante. Il pannello e i messaggi della riga di comando sono in inglese e in cinese tradizionale; le guide collegate, per ora, solo in cinese tradizionale.

## Perché usarlo

- **L'altoparlante non compare?** Aggiungilo tramite il suo indirizzo IP.
- **È connesso ma non si sente nulla?** Prova diversi formati e segnala la riuscita solo quando il tempo di riproduzione dell'altoparlante avanza davvero.
- **Non sai quale sia il problema?** `encorecast doctor` controlla ogni passaggio e suggerisce una soluzione, senza modificare le impostazioni.
- **La connessione è caduta?** Si ripristina da sola. Se riproduci altro sull'altoparlante, EncoreCast si fa da parte.

## Che cosa serve

- Windows 10 o 11, sulla stessa rete dell'altoparlante
- Un altoparlante compatibile con DLNA (UPnP MediaRenderer)
- [swyh-rs](https://github.com/dheijl/swyh-rs), che cattura e trasmette l'audio
- Un'uscita audio di Windows a 44,1 kHz; le altre frequenze non funzionano ancora

## Installazione

Non c'è ancora un programma di installazione. Per compilare il progetto servono Git, [Rust](https://rustup.rs) 1.90 o successivo e Microsoft C++ Build Tools.

```powershell
winget install dheijl.swyh-rs
git clone https://github.com/skydreamer0/encorecast.git
cd encorecast
cargo build --release
cargo build --release --manifest-path app/src-tauri/Cargo.toml
Copy-Item app\src-tauri\target\release\EncoreCast-Tray.exe target\release\
```

Tieni `EncoreCast-Tray.exe` e `encorecast.exe` nella stessa cartella. Apri `EncoreCast-Tray.exe` per usare il pannello nella barra delle applicazioni, oppure usa i comandi qui sotto.

## Uso

Sostituisci l'indirizzo e il nome dell'uscita con i tuoi:

```powershell
cd target\release
.\encorecast devices
.\encorecast add 192.0.2.10
.\encorecast sources
.\encorecast start --source "Realtek Digital Output" --volume 15
.\encorecast doctor
.\encorecast stop
```

- Se `devices` trova l'altoparlante, puoi saltare `add`.
- `sources` elenca le uscite di Windows che si possono catturare. Scegline una a cui non è collegato nulla e selezionala nel tuo lettore: così l'audio uscirà solo dall'altoparlante.
- L'audio arriva con qualche secondo di ritardo. Va bene per la musica, non per video o giochi.

## Altre funzioni

- **Pannello nella barra delle applicazioni:** copertina, controlli di Spotify, volume, timer di spegnimento e scorciatoie. [Guida al pannello](../../docs/panel.md)
- **iPhone e Siri:** controllo da una pagina web o da un comando rapido. Disattivato per impostazione predefinita. [Guida a Siri](../../docs/siri.md) Per ora il comando rapido di Siri già pronto è solo in cinese tradizionale. La pagina per il telefono è stata ridisegnata di recente e non è ancora stata verificata su un iPhone reale.
- **Scene:** rientro a casa, mattina, ora di dormire e uscita. Si possono programmare per giorno della settimana, con il volume che sale gradualmente per svegliarti. [Guida alle scene](../../docs/scenes.md)
- **Connessione automatica:** si connette quando Spotify inizia a suonare e si disconnette dopo 10 minuti di silenzio. Disattivata per impostazione predefinita. È una novità e la disconnessione automatica non è ancora stata confermata su un altoparlante reale.
- **Due uscite insieme:** usa un monitor o le cuffie insieme all'altoparlante. L'allineamento automatico è sperimentale.

## Per gli agenti IA

Aggiungi `--json` a qualsiasi comando per ottenere un solo oggetto JSON ed esegui `encorecast schema` per vedere tutti i comandi e i codici di errore. EncoreCast è anche un server MCP via stdio:

```json
{
  "mcpServers": {
    "encorecast": {
      "command": "C:\\path\\to\\encorecast.exe",
      "args": ["mcp"]
    }
  }
}
```

Tutti i dettagli sono in [AGENTS.md](../../AGENTS.md).

## Compatibilità

| Altoparlante | Stato |
|---|---|
| Harman Kardon Onyx (2013) | Funziona (LPCM a 16 bit / 44,1 kHz). Una prova di 60 minuti non ha avuto interruzioni; in un altro giorno, con Wi-Fi scarso, l'audio si è interrotto più volte. Il ripristino dopo un'interruzione di corrente non è stato provato. |
| Tutti gli altri | Non provato |

Hai un altro altoparlante? Apri una issue con il modello e il risultato. Prima rimuovi indirizzi IP e numeri di serie.

## Buono a sapersi

- Il PC deve essere acceso e non in sospensione. Mentre l'altoparlante riproduce audio, EncoreCast impedisce al PC di sospendersi per inattività; si disattiva con `encorecast awake off`.
- Un buffer più grande di solito riduce le interruzioni: `encorecast buffer 5`. In cambio, avvio e pausa sono più lenti.
- Il controllo dal telefono usa HTTP non cifrato e il suo indirizzo equivale a una password. Usalo solo su una rete domestica affidabile e non aprire mai la sua porta su Internet.

## Licenza

[MIT](../../LICENSE). Vedi anche le [note sul software di terze parti](../../THIRD_PARTY_NOTICES.md). EncoreCast è un progetto indipendente, non affiliato a Harman Kardon, Spotify, Apple o Microsoft.
