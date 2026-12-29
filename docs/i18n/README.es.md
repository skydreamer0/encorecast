# EncoreCast

[English](../../README.md) · [繁體中文](README.zh-TW.md) · [简体中文](README.zh-CN.md) · [日本語](README.ja.md) · [한국어](README.ko.md) · [Deutsch](README.de.md) · [Français](README.fr.md) · **Español** · [Português (Brasil)](README.pt-BR.md) · [Italiano](README.it.md)

**Dale un bis a tu viejo altavoz de red.** EncoreCast envía por Wi-Fi el sonido de tu PC con Windows a un altavoz DLNA.

> En desarrollo (0.3.0) y probado por ahora en un solo modelo de altavoz. El panel y los mensajes de la línea de comandos están en inglés y chino tradicional; las guías enlazadas, por ahora, solo en chino tradicional.

## Por qué usarlo

- **¿No aparece el altavoz?** Añádelo por su dirección IP.
- **¿Conectado, pero sin sonido?** Prueba varios formatos y solo da la conexión por buena cuando el tiempo de reproducción del altavoz avanza de verdad.
- **¿No sabes qué falla?** `encorecast doctor` revisa cada paso y propone una solución, sin cambiar tu configuración.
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
Copy-Item app\src-tauri\target\release\EncoreCast-Tray.exe target\release\
```

Deja `EncoreCast-Tray.exe` y `encorecast.exe` en la misma carpeta. Abre `EncoreCast-Tray.exe` para usar el panel de la barra de tareas, o utiliza los comandos siguientes.

## Uso

Sustituye la dirección y el nombre de la salida por los tuyos:

```powershell
cd target\release
.\encorecast devices
.\encorecast add 192.0.2.10
.\encorecast sources
.\encorecast start --source "Realtek Digital Output" --volume 15
.\encorecast doctor
.\encorecast stop
```

- Si `devices` encuentra tu altavoz, puedes omitir `add`.
- `sources` muestra las salidas de Windows que se pueden capturar. Elige una que no tenga nada conectado y selecciónala en tu reproductor: así el sonido saldrá solo por el altavoz.
- El sonido llega con unos segundos de retraso. Sirve para música, no para vídeos ni juegos.

## Más funciones

- **Panel de la barra de tareas:** carátula, controles de Spotify, volumen, temporizador de apagado y atajos. [Guía del panel](../../docs/panel.md)
- **iPhone y Siri:** contrólalo desde una página web o un atajo. Desactivado de forma predeterminada. [Guía de Siri](../../docs/siri.md) Por ahora, el atajo de Siri ya preparado solo está en chino tradicional. La página para el móvil se ha rediseñado hace poco y aún no se ha comprobado en un iPhone real.
- **Escenas:** llegar a casa, mañana, hora de dormir y salir. Se pueden programar por días de la semana y subir el volumen poco a poco para despertarte. [Guía de escenas](../../docs/scenes.md)
- **Conexión automática:** se conecta cuando Spotify empieza a sonar y se desconecta tras 10 minutos de silencio. Desactivada de forma predeterminada. Es nueva y la desconexión automática aún no se ha confirmado con un altavoz real.
- **Dos salidas a la vez:** usa un monitor o unos auriculares junto con el altavoz. La alineación automática es experimental.

## Para agentes de IA

Añade `--json` a cualquier comando para obtener un único objeto JSON y ejecuta `encorecast schema` para ver todos los comandos y códigos de error. EncoreCast también es un servidor MCP por stdio:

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

Todos los detalles están en [AGENTS.md](../../AGENTS.md).

## Compatibilidad

| Altavoz | Estado |
|---|---|
| Harman Kardon Onyx (2013) | Funciona (LPCM de 16 bits / 44,1 kHz). Una prueba de 60 minutos no tuvo interrupciones; otro día, con mala señal Wi-Fi, hubo cortes repetidos. No se ha probado la recuperación tras un corte de luz. |
| Todos los demás | Sin probar |

¿Tienes otro altavoz? Abre un issue con el modelo y el resultado. Antes, elimina las direcciones IP y los números de serie.

## Conviene saber

- El PC debe estar encendido y sin suspender. Mientras suena algo en el altavoz, EncoreCast evita que el PC se suspenda por inactividad; se desactiva con `encorecast awake off`.
- Un búfer mayor suele reducir los cortes: `encorecast buffer 5`. A cambio, iniciar y pausar tarda más.
- El control desde el teléfono usa HTTP sin cifrar y su dirección equivale a una contraseña. Úsalo solo en una red doméstica de confianza y nunca abras su puerto a internet.

## Licencia

[MIT](../../LICENSE). Consulta también los [avisos de terceros](../../THIRD_PARTY_NOTICES.md). EncoreCast es un proyecto independiente, sin relación con Harman Kardon, Spotify, Apple ni Microsoft.
