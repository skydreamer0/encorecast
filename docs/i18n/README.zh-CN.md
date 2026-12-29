# EncoreCast

[English](../../README.md) · [繁體中文](README.zh-TW.md) · **简体中文** · [日本語](README.ja.md) · [한국어](README.ko.md) · [Deutsch](README.de.md) · [Français](README.fr.md) · [Español](README.es.md) · [Português (Brasil)](README.pt-BR.md) · [Italiano](README.it.md)

**让旧音响再来一次。** EncoreCast 通过 Wi‑Fi，把 Windows 电脑正在播放的声音发送到 DLNA 音响。

> 开发中（0.3.0），目前只在一款音响上实测过。面板和命令行消息有英文和繁体中文，链接的说明文档目前只有繁体中文。

## 为什么用它

- **找不到音响？** 直接输入 IP 添加。
- **连上了却没声音？** 自动逐一尝试不同格式，确认音响的播放时间确实在前进，才算成功。
- **不知道哪里有问题？** `encorecast doctor` 会逐项检查并给出建议，不会更改你的设置。
- **断线了？** 会自动重连；你在音响上改播其他来源时，它会让开。

## 准备工作

- Windows 10 或 11，与音响在同一网络
- 支持 DLNA（UPnP MediaRenderer）的音响
- [swyh-rs](https://github.com/dheijl/swyh-rs)，负责捕获和串流声音
- 设为 44.1 kHz 的 Windows 音频输出；目前不支持其他采样率

## 安装

目前还没有安装包。从源码构建需要 Git、[Rust](https://rustup.rs) 1.90 或更高版本，以及 Microsoft C++ Build Tools。

```powershell
winget install dheijl.swyh-rs
git clone https://github.com/skydreamer0/encorecast.git
cd encorecast
cargo build --release
cargo build --release --manifest-path app/src-tauri/Cargo.toml
Copy-Item app\src-tauri\target\release\EncoreCast-Tray.exe target\release\
```

`EncoreCast-Tray.exe` 和 `encorecast.exe` 要放在同一个文件夹。打开 `EncoreCast-Tray.exe` 使用任务栏面板，或使用下面的命令。

## 使用

把示例中的地址和输出名称换成你自己的：

```powershell
cd target\release
.\encorecast devices
.\encorecast add 192.0.2.10
.\encorecast sources
.\encorecast start --source "Realtek Digital Output" --volume 15
.\encorecast doctor
.\encorecast stop
```

- 如果 `devices` 已经找到音响，可以跳过 `add`。
- `sources` 会列出可以捕获的 Windows 输出。选一个没有接音箱的，再把播放软件的输出设为它，声音就只会从音响出来。
- 声音会延迟几秒，适合听音乐，不适合看视频或玩游戏。

## 更多功能

- **任务栏面板：** 封面、Spotify 播放控制、音量、睡眠定时和快捷键。[面板说明](../../docs/panel.md)
- **iPhone 与 Siri：** 用网页或快捷指令控制，默认关闭。[Siri 说明](../../docs/siri.md)现成的 Siri 快捷指令目前只有繁体中文版。手机页面最近刚改版，还没有在真实 iPhone 上检查过。
- **场景：** 回家、早晨、睡前、出门。可按星期几定时执行，也可以让音量慢慢变大，叫你起床。[场景说明](../../docs/scenes.md)
- **自动连接：** Spotify 开始播放就连接音响，安静 10 分钟后断开。默认关闭。这是新功能，自动断开还没有在真实音响上确认过。
- **两个输出同时播放：** 显示器或耳机可以和音响一起出声。自动对齐仍处于实验阶段。

## 给 AI 代理

任何命令加上 `--json`，就只输出一个 JSON 对象；运行 `encorecast schema` 可获取全部命令和错误代码。EncoreCast 也是 stdio 的 MCP 服务器：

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

完整约定见 [AGENTS.md](../../AGENTS.md)。

## 兼容性

| 音响 | 状态 |
|---|---|
| Harman Kardon Onyx (2013) | 可以播放（16-bit／44.1 kHz LPCM）。有一次连续播放 60 分钟没有中断；另一天 Wi‑Fi 不佳时多次断音。断电后能否恢复尚未测试。 |
| 其他 | 未测试 |

有其他音响吗？欢迎提交 issue 告诉我们型号和结果。请先删除 IP 地址和序列号。

## 使用前须知

- 电脑必须开着，而且不能睡眠。音响正在出声时，EncoreCast 会阻止电脑因闲置而睡眠；用 `encorecast awake off` 可以关闭。
- 加大缓冲通常可以减少断音：`encorecast buffer 5`。开始和暂停会因此变慢。
- 手机控制使用未加密的 HTTP，网址等同于密码。只在你信任的家庭网络使用，不要把它的端口开放到互联网。

## 许可证

[MIT](../../LICENSE)。另见[第三方软件声明](../../THIRD_PARTY_NOTICES.md)。EncoreCast 是独立项目，与 Harman Kardon、Spotify、Apple、Microsoft 没有关联。
