# EncoreCast

[English](../../README.md) · [繁體中文](README.zh-TW.md) · [简体中文](README.zh-CN.md) · [日本語](README.ja.md) · **한국어** · [Deutsch](README.de.md) · [Français](README.fr.md) · [Español](README.es.md) · [Português (Brasil)](README.pt-BR.md) · [Italiano](README.it.md)

**오래된 네트워크 스피커에 앙코르를.** EncoreCast는 Windows PC에서 재생 중인 소리를 Wi-Fi로 DLNA 스피커에 보냅니다.

> 개발 중(0.3.0)이며, 지금까지 스피커 한 기종에서만 테스트했습니다. 패널과 명령줄 메시지는 영어와 번체 중국어로 제공됩니다. 링크된 안내서는 현재 번체 중국어로만 제공됩니다.

## 이런 점이 좋습니다

- **스피커가 보이지 않나요?** IP 주소로 직접 추가하세요.
- **연결됐는데 소리가 안 나나요?** 여러 형식을 차례로 시도하고, 스피커의 재생 시간이 실제로 흐를 때만 성공으로 판단합니다.
- **원인을 모르겠나요?** `encorecast doctor`가 단계별로 점검하고 해결 방법을 알려 줍니다. 설정은 바꾸지 않습니다.
- **연결이 끊겼나요?** 자동으로 다시 연결합니다. 스피커에서 다른 소스를 재생하면 방해하지 않고 물러납니다.

## 필요한 것

- 스피커와 같은 네트워크에 있는 Windows 10 또는 11 PC
- DLNA(UPnP MediaRenderer)를 지원하는 스피커
- 소리를 캡처하고 스트리밍하는 [swyh-rs](https://github.com/dheijl/swyh-rs)
- 44.1 kHz로 설정한 Windows 오디오 출력(다른 샘플레이트는 아직 지원하지 않음)

## 설치

아직 설치 프로그램이 없습니다. 소스에서 빌드하려면 Git, [Rust](https://rustup.rs) 1.90 이상, Microsoft C++ Build Tools가 필요합니다.

```powershell
winget install dheijl.swyh-rs
git clone https://github.com/skydreamer0/encorecast.git
cd encorecast
cargo build --release
cargo build --release --manifest-path app/src-tauri/Cargo.toml
Copy-Item app\src-tauri\target\release\EncoreCast-Tray.exe target\release\
```

`EncoreCast-Tray.exe`와 `encorecast.exe`는 같은 폴더에 두세요. `EncoreCast-Tray.exe`를 열면 작업 표시줄 패널을 쓸 수 있고, 아래 명령줄로도 사용할 수 있습니다.

## 사용법

예시의 주소와 출력 이름을 사용 환경에 맞게 바꾸세요.

```powershell
cd target\release
.\encorecast devices
.\encorecast add 192.0.2.10
.\encorecast sources
.\encorecast start --source "Realtek Digital Output" --volume 15
.\encorecast doctor
.\encorecast stop
```

- `devices`에서 스피커를 찾았다면 `add`는 건너뛰어도 됩니다.
- `sources`는 캡처할 수 있는 Windows 출력을 보여 줍니다. 아무것도 연결되지 않은 출력을 고르고 재생 앱의 출력도 그것으로 설정하면, 소리가 스피커에서만 납니다.
- 소리가 몇 초 늦게 나옵니다. 음악에는 적합하지만 동영상이나 게임에는 맞지 않습니다.

## 더 많은 기능

- **작업 표시줄 패널:** 앨범 표지, Spotify 재생 제어, 음량, 취침 타이머, 단축키. [패널 안내](../../docs/panel.md)
- **iPhone과 Siri:** 웹 페이지나 단축어로 제어합니다. 기본값은 꺼짐입니다. [Siri 안내](../../docs/siri.md) 미리 만들어 둔 Siri 단축어는 현재 중국어 번체로만 제공됩니다. 휴대폰용 페이지는 최근 새로 디자인했으며 아직 실제 iPhone에서 확인하지 않았습니다.
- **장면:** 귀가, 아침, 취침 전, 외출. 요일별로 실행 시간을 정할 수 있고, 음량을 서서히 높여 깨워 줄 수도 있습니다. [장면 안내](../../docs/scenes.md)
- **자동 연결:** Spotify 재생이 시작되면 연결하고, 10분 동안 소리가 없으면 연결을 끊습니다. 기본값은 꺼짐입니다. 새 기능이며, 자동 연결 해제는 아직 실제 스피커에서 확인하지 않았습니다.
- **두 출력에서 함께 재생:** 모니터나 헤드폰을 스피커와 동시에 사용할 수 있습니다. 자동 맞춤은 실험 기능입니다.

## AI 에이전트용

어떤 명령이든 `--json`을 붙이면 JSON 객체 하나만 출력합니다. 전체 명령과 오류 코드는 `encorecast schema`로 확인하세요. EncoreCast는 stdio 방식의 MCP 서버이기도 합니다.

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

전체 규칙은 [AGENTS.md](../../AGENTS.md)에 있습니다.

## 호환성

| 스피커 | 상태 |
|---|---|
| Harman Kardon Onyx (2013) | 재생됩니다(16-bit / 44.1 kHz LPCM). 60분 동안 끊김 없이 재생한 적이 있지만, Wi-Fi 상태가 나빴던 다른 날에는 여러 번 끊겼습니다. 정전 후 복구는 아직 테스트하지 않았습니다. |
| 그 외 | 테스트하지 않음 |

다른 스피커가 있다면 모델명과 결과를 issue로 알려 주세요. IP 주소와 일련번호는 먼저 지워 주세요.

## 알아 두세요

- PC가 켜져 있고 절전 상태가 아니어야 합니다. 스피커에서 소리가 나는 동안에는 PC가 유휴 상태로 절전 모드에 들어가지 않게 합니다. 끄려면 `encorecast awake off`를 실행하세요.
- 버퍼를 늘리면 대체로 끊김이 줄어듭니다: `encorecast buffer 5`. 대신 재생 시작과 일시정지가 느려집니다.
- 휴대폰 제어는 암호화되지 않은 HTTP를 사용하며, 그 주소는 비밀번호와 같습니다. 신뢰하는 가정용 네트워크에서만 쓰고, 포트를 인터넷에 열지 마세요.

## 라이선스

[MIT](../../LICENSE). [서드파티 고지](../../THIRD_PARTY_NOTICES.md)도 참고하세요. EncoreCast는 독립 프로젝트이며 Harman Kardon, Spotify, Apple, Microsoft와 관련이 없습니다.
