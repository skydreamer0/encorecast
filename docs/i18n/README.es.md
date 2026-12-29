# EncoreCast

[English](../../README.md) · [繁體中文](README.zh-TW.md) · [简体中文](README.zh-CN.md) · [日本語](README.ja.md) · [한국어](README.ko.md) · [Deutsch](README.de.md) · [Français](README.fr.md) · **Español** · [Português (Brasil)](README.pt-BR.md) · [Italiano](README.it.md)

**Dale un bis a tu viejo altavoz de red.** EncoreCast envía por Wi-Fi el sonido de tu PC con Windows a un altavoz DLNA.

> En desarrollo (0.3.0) y probado por ahora en un solo modelo de altavoz. El panel, los mensajes de la línea de comandos y las guías enlazadas solo están en chino tradicional. Los comandos conservan el nombre anterior del proyecto, `tingbo`.

## Por qué usarlo

- **¿No aparece el altavoz?** Añádelo por su dirección IP.
- **¿Conectado, pero sin sonido?** Prueba varios formatos y solo da la conexión por buena cuando el tiempo de reproducción del altavoz avanza de verdad.
- **¿No sabes qué falla?** `tingbo doctor` revisa cada paso y propone una solución, sin cambiar tu configuración.
- **¿Se cortó la conexión?** Se recupera sola. Si reproduces otra cosa en el altavoz, EncoreCast le cede el paso.

## Qué necesitas

- Windows 10 u 11, en la misma red que el altavoz
- Un altavoz compatible con DLNA (UPnP MediaRenderer)
- [swyh-rs](https://github.com/dheijl/swyh-rs), que captura y transmite el sonido
- Una salida de audio de Windows a 44,1 kHz; otras frecuencias aún no funcionan

## Instalación

Todavía no hay instalador. Para compilarlo necesitas Git, [Rust](https://rustup.rs) 1.90 o posterior y Microsoft C++ Build Tools.

```powershell
winget install dheijl.swyh-rs
git clone https://github.com/skydreamer0/encorecast.git
cd encorecast
cargo build --release
cargo build --release --manifest-path app/src-tauri/Cargo.toml
Copy-Item app\src-tauri\target\release\Tingbo-Tray.exe target\release\
```

Deja `Tingbo-Tray.exe` y `tingbo.exe` en la misma carpeta. Abre `Tingbo-Tray.exe` para usar el panel de la barra de tareas, o utiliza los comandos siguientes.

## Uso

Sustituye la dirección y el nombre de la salida por los tuyos:

```powershell
cd target\release
.\tingbo devices
.\tingbo add 192.0.2.10
.\tingbo sources
.\tingbo start --source "Realtek Digital Output" --volume 15
.\tingbo doctor
.\tingbo stop
```

- Si `devices` encuentra tu altavoz, puedes omitir `add`.
- `sources` muestra las salidas de Windows que se pueden capturar. Elige una que no tenga nada conectado y selecciónala en tu reproductor: así el sonido saldrá solo por el altavoz.
- El sonido llega con unos segundos de retraso. Sirve para música, no para vídeos ni juegos.

## Más funciones

- **Panel de la barra de tareas:** carátula, controles de Spotify, volumen, temporizador de apagado y atajos. [Guía del panel](../../docs/panel.md)
- **iPhone y Siri:** contrólalo desde una página web o un atajo. Desactivado de forma predeterminada. [Guía de Siri](../../docs/siri.md)
- **Escenas:** llegar a casa, mañana, hora de dormir y salir, con horarios diarios. [Guía de escenas](../../docs/scenes.md)
- **Dos salidas a la vez:** usa un monitor o unos auriculares junto con el altavoz. La alineación automática es experimental.

## Para agentes de IA

Añade `--json` a cualquier comando para obtener un único objeto JSON y ejecuta `tingbo schema` para ver todos los comandos y códigos de error. EncoreCast también es un servidor MCP por stdio:

```json
{
  "mcpServers": {
    "encorecast": {
      "command": "C:\\path\\to\\tingbo.exe",
      "args": ["mcp"]
    }
  }
}
```

Todos los detalles están en [AGENTS.md](../../AGENTS.md).

## Compatibilidad

| Altavoz | Estado |
|---|---|
| Harman Kardon Onyx (2013) | Funciona (LPCM de 16 bits / 44,1 kHz). Una prueba de 60 minutos no tuvo interrupciones; otro día, con mala señal Wi-Fi, hubo cortes repetidos. No se ha probado la recuperación tras un corte de luz. |
| Todos los demás | Sin probar |

¿Tienes otro altavoz? Abre un issue con el modelo y el resultado. Antes, elimina las direcciones IP y los números de serie.

## Conviene saber

- El PC debe estar encendido y sin suspender.
- Un búfer mayor suele reducir los cortes: `tingbo buffer 5`. A cambio, iniciar y pausar tarda más.
- El control desde el teléfono usa HTTP sin cifrar y su dirección equivale a una contraseña. Úsalo solo en una red doméstica de confianza y nunca abras su puerto a internet.

## Licencia

[MIT](../../LICENSE). Consulta también los [avisos de terceros](../../THIRD_PARTY_NOTICES.md). EncoreCast es un proyecto independiente, sin relación con Harman Kardon, Spotify, Apple ni Microsoft.
