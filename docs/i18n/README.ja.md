# EncoreCast

[English](../../README.md) · [繁體中文](README.zh-TW.md) · [简体中文](README.zh-CN.md) · **日本語** · [한국어](README.ko.md) · [Deutsch](README.de.md) · [Français](README.fr.md) · [Español](README.es.md) · [Português (Brasil)](README.pt-BR.md) · [Italiano](README.it.md)

**古いネットワークスピーカーに、もう一度出番を。** EncoreCast は、Windows PC で再生中の音を Wi-Fi 経由で DLNA スピーカーに送ります。

> 開発中（0.3.0）です。実機で確認したスピーカーはまだ 1 機種だけです。パネルとコマンドのメッセージは英語と繁体字中国語に対応しています。リンク先のガイドは、現在は繁体字中国語のみです。

## 特長

- **スピーカーが見つからない場合：** IP アドレスを指定して追加できます。
- **接続できても音が出ない場合：** 複数の形式を順に試し、スピーカーの再生時間が実際に進んだときだけ成功と判断します。
- **原因がわからない場合：** `encorecast doctor` が順に確認し、対処法を示します。設定は変更しません。
- **接続が切れた場合：** 自動で再接続します。スピーカーで別の音源を再生したときは、割り込まずに停止します。

## 必要なもの

- スピーカーと同じネットワークにある Windows 10 または 11 の PC
- DLNA（UPnP MediaRenderer）対応スピーカー
- 音の取り込みと配信を行う [swyh-rs](https://github.com/dheijl/swyh-rs)
- 44.1 kHz に設定した Windows の音声出力（ほかのサンプルレートには未対応）

## インストール

インストーラーはまだありません。ソースからビルドするには、Git、[Rust](https://rustup.rs) 1.90 以降、Microsoft C++ Build Tools が必要です。

```powershell
winget install dheijl.swyh-rs
git clone https://github.com/skydreamer0/encorecast.git
cd encorecast
cargo build --release
cargo build --release --manifest-path app/src-tauri/Cargo.toml
Copy-Item app\src-tauri\target\release\EncoreCast-Tray.exe target\release\
```

`EncoreCast-Tray.exe` と `encorecast.exe` は同じフォルダーに置いてください。`EncoreCast-Tray.exe` を開くとタスクバーのパネルを使えます。次のコマンドでも操作できます。

## 使い方

アドレスと出力名の例は、お使いの環境に合わせて置き換えてください。

```powershell
cd target\release
.\encorecast devices
.\encorecast add 192.0.2.10
.\encorecast sources
.\encorecast start --source "Realtek Digital Output" --volume 15
.\encorecast doctor
.\encorecast stop
```

- `devices` でスピーカーが見つかった場合、`add` は不要です。
- `sources` は取り込み可能な Windows の出力を一覧表示します。何も接続していない出力を選び、再生アプリの出力先もそれに設定すると、音はスピーカーからだけ出ます。
- 音は数秒遅れます。音楽向けで、動画やゲームには向きません。

## そのほかの機能

- **タスクバーのパネル：** ジャケット画像、Spotify の再生操作、音量、スリープタイマー、ショートカットキー。[パネルのガイド](../../docs/panel.md)
- **iPhone と Siri：** Web ページやショートカットから操作できます。初期設定ではオフです。[Siri のガイド](../../docs/siri.md)用意済みの Siri ショートカットは、現在は繁体字中国語版のみです。スマートフォン用ページは最近デザインを変更したばかりで、実際の iPhone ではまだ確認していません。
- **シーン：** 帰宅、朝、就寝前、外出。曜日ごとに時刻を設定でき、音量を少しずつ上げて目覚ましにもできます。[シーンのガイド](../../docs/scenes.md)
- **自動接続：** Spotify の再生が始まると接続し、10 分間無音が続くと切断します。初期設定ではオフです。新しい機能で、自動切断は実際のスピーカーではまだ確認していません。
- **2 つの出力で同時再生：** モニターやヘッドホンとスピーカーを同時に鳴らせます。自動調整は実験的な機能です。

## AI エージェント向け

どのコマンドも `--json` を付けると JSON オブジェクトを 1 つだけ出力します。全コマンドとエラーコードは `encorecast schema` で取得できます。EncoreCast は stdio の MCP サーバーとしても動作します。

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

詳しい仕様は [AGENTS.md](../../AGENTS.md) をご覧ください。

## 対応状況

| スピーカー | 状況 |
|---|---|
| Harman Kardon Onyx (2013) | 再生できます（16-bit / 44.1 kHz LPCM）。60 分間途切れずに再生できた日がある一方、Wi-Fi の状態が悪かった別の日には何度も音が途切れました。停電後の復帰は未確認です。 |
| その他 | 未確認 |

ほかのスピーカーをお持ちの方は、機種名と結果を issue でお知らせください。IP アドレスとシリアル番号は事前に削除してください。

## ご利用の前に

- PC の電源が入っていて、スリープしていない必要があります。スピーカーで音が鳴っている間は、操作がなくても PC がスリープしないようにします。無効にするには `encorecast awake off` を実行します。
- バッファを大きくすると、音切れは減ることが多いです：`encorecast buffer 5`。その分、再生開始と一時停止は遅くなります。
- スマートフォンからの操作には暗号化されていない HTTP を使い、その URL はパスワードと同じ扱いです。信頼できる家庭内ネットワークだけで使い、ポートをインターネットに公開しないでください。

## ライセンス

[MIT](../../LICENSE)。[サードパーティーに関する表示](../../THIRD_PARTY_NOTICES.md)もご覧ください。EncoreCast は独立したプロジェクトで、Harman Kardon、Spotify、Apple、Microsoft とは関係ありません。
