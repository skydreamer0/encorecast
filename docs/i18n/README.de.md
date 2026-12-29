# EncoreCast

[English](../../README.md) · [繁體中文](README.zh-TW.md) · [简体中文](README.zh-CN.md) · [日本語](README.ja.md) · [한국어](README.ko.md) · **Deutsch** · [Français](README.fr.md) · [Español](README.es.md) · [Português (Brasil)](README.pt-BR.md) · [Italiano](README.it.md)

**Eine Zugabe für deinen alten Netzwerklautsprecher.** EncoreCast überträgt den Ton deines Windows-PCs per WLAN an einen DLNA-Lautsprecher.

> In Entwicklung (0.3.0) und bisher nur mit einem Lautsprechermodell getestet. Bedienfeld und Meldungen der Befehlszeile gibt es auf Englisch und traditionellem Chinesisch, die verlinkten Anleitungen derzeit nur auf traditionellem Chinesisch.

## Was es kann

- **Lautsprecher wird nicht gefunden?** Füge ihn über seine IP-Adresse hinzu.
- **Verbunden, aber stumm?** EncoreCast probiert mehrere Formate durch und meldet erst dann Erfolg, wenn die Wiedergabezeit des Lautsprechers wirklich läuft.
- **Keine Ahnung, woran es liegt?** `encorecast doctor` prüft jeden Schritt und schlägt eine Lösung vor. Deine Einstellungen bleiben unverändert.
- **Verbindung abgebrochen?** Sie wird automatisch wiederhergestellt. Spielst du am Lautsprecher etwas anderes ab, macht EncoreCast Platz.

## Voraussetzungen

- Windows 10 oder 11 im selben Netzwerk wie der Lautsprecher
- Ein Lautsprecher mit DLNA (UPnP MediaRenderer)
- [swyh-rs](https://github.com/dheijl/swyh-rs) zum Aufnehmen und Übertragen des Tons
- Eine Windows-Audioausgabe mit 44,1 kHz; andere Abtastraten funktionieren noch nicht

## Installation

Ein Installationsprogramm gibt es noch nicht. Zum Kompilieren brauchst du Git, [Rust](https://rustup.rs) ab 1.90 und die Microsoft C++ Build Tools.

```powershell
winget install dheijl.swyh-rs
git clone https://github.com/skydreamer0/encorecast.git
cd encorecast
cargo build --release
cargo build --release --manifest-path app/src-tauri/Cargo.toml
Copy-Item app\src-tauri\target\release\EncoreCast-Tray.exe target\release\
```

`EncoreCast-Tray.exe` und `encorecast.exe` müssen im selben Ordner liegen. Öffne `EncoreCast-Tray.exe` für das Bedienfeld in der Taskleiste oder nutze die Befehlszeile:

## Verwendung

Ersetze Adresse und Ausgabename durch deine eigenen:

```powershell
cd target\release
.\encorecast devices
.\encorecast add 192.0.2.10
.\encorecast sources
.\encorecast start --source "Realtek Digital Output" --volume 15
.\encorecast doctor
.\encorecast stop
```

- Findet `devices` deinen Lautsprecher, kannst du `add` überspringen.
- `sources` listet die Windows-Ausgaben auf, die sich aufnehmen lassen. Wähle eine, an der nichts angeschlossen ist, und stelle deinen Player darauf ein. Dann kommt der Ton nur aus dem Lautsprecher.
- Der Ton kommt einige Sekunden verzögert. Das passt für Musik, nicht für Videos oder Spiele.

## Weitere Funktionen

- **Bedienfeld in der Taskleiste:** Cover, Spotify-Steuerung, Lautstärke, Einschlaftimer und Tastenkürzel. [Anleitung zum Bedienfeld](../../docs/panel.md)
- **iPhone und Siri:** Steuerung per Webseite oder Kurzbefehl. Standardmäßig aus. [Anleitung für Siri](../../docs/siri.md) Den fertigen Siri-Kurzbefehl gibt es derzeit nur auf traditionellem Chinesisch. Die Handyseite wurde kürzlich neu gestaltet und noch nicht auf einem echten iPhone geprüft.
- **Szenen:** Heimkommen, Morgen, Schlafenszeit und Weggehen. Sie lassen sich nach Wochentagen planen, und zum Wecken kann die Lautstärke langsam ansteigen. [Anleitung zu Szenen](../../docs/scenes.md)
- **Automatisch verbinden:** Verbindet, sobald Spotify spielt, und trennt nach 10 Minuten Stille. Standardmäßig aus. Die Funktion ist neu; das automatische Trennen wurde noch nicht an einem echten Lautsprecher bestätigt.
- **Zwei Ausgaben gleichzeitig:** Monitor oder Kopfhörer zusammen mit dem Lautsprecher nutzen. Der automatische Abgleich ist experimentell.

## Für KI-Agenten

Mit `--json` gibt jeder Befehl genau ein JSON-Objekt aus. `encorecast schema` zeigt alle Befehle und Fehlercodes. EncoreCast ist außerdem ein MCP-Server über stdio:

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

Alle Einzelheiten stehen in [AGENTS.md](../../AGENTS.md).

## Kompatibilität

| Lautsprecher | Status |
|---|---|
| Harman Kardon Onyx (2013) | Spielt ab (16 Bit / 44,1 kHz LPCM). Ein 60-minütiger Test lief ohne Unterbrechung; an einem anderen Tag mit schlechtem WLAN gab es wiederholt Aussetzer. Das Verhalten nach einem Stromausfall ist nicht getestet. |
| Alle anderen | Nicht getestet |

Du hast einen anderen Lautsprecher? Melde Modell und Ergebnis bitte in einem Issue. Entferne vorher IP-Adressen und Seriennummern.

## Gut zu wissen

- Der PC muss eingeschaltet und wach sein. Solange Ton auf dem Lautsprecher läuft, verhindert EncoreCast den Ruhezustand bei Inaktivität; abschalten mit `encorecast awake off`.
- Ein größerer Puffer verringert Aussetzer meistens: `encorecast buffer 5`. Start und Pause dauern dann länger.
- Die Handysteuerung nutzt unverschlüsseltes HTTP, und ihre Adresse ist so vertraulich wie ein Passwort. Verwende sie nur in einem Heimnetz, dem du vertraust, und gib den Port nie im Internet frei.

## Lizenz

[MIT](../../LICENSE). Siehe auch die [Hinweise zu Drittsoftware](../../THIRD_PARTY_NOTICES.md). EncoreCast ist ein unabhängiges Projekt ohne Verbindung zu Harman Kardon, Spotify, Apple oder Microsoft.
