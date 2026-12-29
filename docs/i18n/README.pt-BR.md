# EncoreCast

[English](../../README.md) · [繁體中文](README.zh-TW.md) · [简体中文](README.zh-CN.md) · [日本語](README.ja.md) · [한국어](README.ko.md) · [Deutsch](README.de.md) · [Français](README.fr.md) · [Español](README.es.md) · **Português (Brasil)** · [Italiano](README.it.md)

**Dê um bis à sua antiga caixa de som de rede.** O EncoreCast envia por Wi-Fi o som do seu PC com Windows para uma caixa de som DLNA.

> Em desenvolvimento (0.3.0) e testado até agora em um único modelo de caixa de som. O painel, as mensagens da linha de comando e os guias vinculados estão disponíveis apenas em chinês tradicional. Os comandos ainda usam o nome antigo do projeto, `tingbo`.

## Por que usar

- **A caixa de som não aparece?** Adicione pelo endereço IP.
- **Conectou, mas não sai som?** Ele tenta vários formatos e só considera que deu certo quando o tempo de reprodução da caixa realmente avança.
- **Não sabe qual é o problema?** O `tingbo doctor` verifica cada etapa e sugere uma solução, sem alterar suas configurações.
- **A conexão caiu?** Ele reconecta sozinho. Se você tocar outra coisa na caixa de som, o EncoreCast cede a vez.

## Do que você precisa

- Windows 10 ou 11, na mesma rede da caixa de som
- Uma caixa de som compatível com DLNA (UPnP MediaRenderer)
- [swyh-rs](https://github.com/dheijl/swyh-rs), que captura e transmite o som
- Uma saída de áudio do Windows em 44,1 kHz; outras taxas ainda não funcionam

## Instalação

Ainda não há instalador. Para compilar, você precisa do Git, do [Rust](https://rustup.rs) 1.90 ou mais recente e do Microsoft C++ Build Tools.

```powershell
winget install dheijl.swyh-rs
git clone https://github.com/skydreamer0/encorecast.git
cd encorecast
cargo build --release
cargo build --release --manifest-path app/src-tauri/Cargo.toml
Copy-Item app\src-tauri\target\release\Tingbo-Tray.exe target\release\
```

Mantenha `Tingbo-Tray.exe` e `tingbo.exe` na mesma pasta. Abra o `Tingbo-Tray.exe` para usar o painel da barra de tarefas ou use os comandos abaixo.

## Como usar

Troque o endereço e o nome da saída pelos seus:

```powershell
cd target\release
.\tingbo devices
.\tingbo add 192.0.2.10
.\tingbo sources
.\tingbo start --source "Realtek Digital Output" --volume 15
.\tingbo doctor
.\tingbo stop
```

- Se o `devices` encontrar sua caixa de som, pule o `add`.
- O `sources` lista as saídas do Windows que podem ser capturadas. Escolha uma sem nada conectado e selecione-a no seu player: assim, o som sai só na caixa de som.
- O som chega com alguns segundos de atraso. Funciona bem para música, não para vídeos ou jogos.

## Mais recursos

- **Painel da barra de tarefas:** capa, controles do Spotify, volume, timer para dormir e atalhos. [Guia do painel](../../docs/panel.md)
- **iPhone e Siri:** controle por uma página web ou um atalho. Desativado por padrão. [Guia da Siri](../../docs/siri.md)
- **Cenas:** chegar em casa, manhã, hora de dormir e sair, com programação diária. [Guia de cenas](../../docs/scenes.md)
- **Duas saídas ao mesmo tempo:** use um monitor ou fones de ouvido junto com a caixa de som. O alinhamento automático é experimental.

## Para agentes de IA

Adicione `--json` a qualquer comando para receber um único objeto JSON e execute `tingbo schema` para ver todos os comandos e códigos de erro. O EncoreCast também é um servidor MCP via stdio:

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

Todos os detalhes estão em [AGENTS.md](../../AGENTS.md).

## Compatibilidade

| Caixa de som | Situação |
|---|---|
| Harman Kardon Onyx (2013) | Funciona (LPCM de 16 bits / 44,1 kHz). Um teste de 60 minutos não teve interrupções; em outro dia, com Wi-Fi ruim, houve cortes repetidos. A recuperação após queda de energia não foi testada. |
| Todas as outras | Não testado |

Tem outra caixa de som? Abra uma issue com o modelo e o resultado. Antes, remova endereços IP e números de série.

## Bom saber

- O PC precisa estar ligado e fora do modo de suspensão.
- Um buffer maior costuma reduzir os cortes: `tingbo buffer 5`. Em troca, iniciar e pausar demora mais.
- O controle pelo celular usa HTTP sem criptografia, e o endereço equivale a uma senha. Use apenas em uma rede doméstica confiável e nunca abra a porta para a internet.

## Licença

[MIT](../../LICENSE). Veja também os [avisos de terceiros](../../THIRD_PARTY_NOTICES.md). O EncoreCast é um projeto independente, sem vínculo com Harman Kardon, Spotify, Apple ou Microsoft.
