//! MCP 伺服器（stdio）。每個工具都轉成同名指令，結果與 `--json` 相同。
use crate::{error::err, invoke};
use serde_json::{Value, json};
use std::{
    io::{BufRead, Write},
    sync::{Arc, Mutex},
    thread,
};

const VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
const GUIDE: &str = "把這台 Windows 電腦的聲音送到網路音響。直接用 start 播放；找不到音響用 devices，再用 add 加入 IP。\
沒聲音時用 doctor，先處理 first_problem。音量一次調高超過 15 之前，先問使用者。";

fn tools() -> Value {
    let dev = json!({"type": "string", "description": "音響名稱、id 或 IP；省略時用上次那台"});
    let vol = json!({"type": "integer", "minimum": 0, "maximum": 100, "description": "音響音量"});
    let tool = |name: &str, about: &str, props: Value, need: &[&str], read: bool| {
        json!({
            "name": name, "description": about,
            "inputSchema": {"type": "object", "properties": props, "required": need, "additionalProperties": false},
            "annotations": {"readOnlyHint": read, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false},
        })
    };
    json!([
        tool(
            "status",
            "目前是否在播放、哪台音響、是否真的有聲音",
            json!({}),
            &[],
            true
        ),
        tool(
            "start",
            "開始把電腦的聲音送到音響；確認播放後才回覆，最長約 75 秒。會取代音響目前播放的內容",
            json!({"device": dev, "source": {"type": "string", "description": "sources 列出的名稱；省略時用上次的"}, "volume": vol}),
            &[],
            false
        ),
        tool("stop", "停止播放", json!({}), &[], false),
        tool(
            "get_volume",
            "讀取音響音量",
            json!({"device": dev}),
            &[],
            true
        ),
        tool(
            "set_volume",
            "設定音響音量；一次調高超過 15 之前先問使用者",
            json!({"level": vol, "device": dev}),
            &["level"],
            false
        ),
        tool(
            "scenes",
            "列出場景：回家、早晨、睡前、出門，含音量、播多久、每天幾點自動執行",
            json!({}),
            &[],
            true
        ),
        tool(
            "run_scene",
            "執行場景：連接音響、設定音量，並讓 Spotify 接著播；停止類場景會停止並暫停音樂",
            json!({"scene": {"type": "string", "description": "scenes 列出的名稱或 id"}}),
            &["scene"],
            false
        ),
        tool(
            "outputs",
            "列出可以和音響同時出聲的電腦輸出（螢幕、耳機），含音量與延遲",
            json!({}),
            &[],
            true
        ),
        tool(
            "set_output",
            "開關或調整同時出聲的電腦輸出，播放中立即生效；比音響早出聲就把 delay 調大",
            json!({"output": {"type": "string", "description": "outputs 列出的名稱或 id"},
                "state": {"type": "string", "enum": ["on", "off"]}, "volume": vol,
                "delay": {"type": "integer", "minimum": 100, "maximum": 10000, "description": "延遲毫秒數"}}),
            &["output"],
            false
        ),
        tool(
            "align_output",
            "用麥克風自動對齊電腦輸出與音響，約 35 秒；會錄音（不存檔），該輸出會出聲約 10 秒。執行前先問使用者",
            json!({"output": {"type": "string", "description": "outputs 列出的名稱或 id"},
                "mic": {"type": "string", "description": "outputs 的 mics 其中一個；省略時用上次的"}}),
            &["output"],
            false
        ),
        tool(
            "now_playing",
            "Spotify 正在播的歌名、歌手，以及是否播放中",
            json!({}),
            &[],
            true
        ),
        tool(
            "control_music",
            "控制 Spotify；音響會慢幾秒才跟上",
            json!({"action": {"type": "string", "enum": ["play", "pause", "next", "previous"]}}),
            &["action"],
            false
        ),
        tool(
            "sleep_timer",
            "睡眠定時：分鐘數（1–600）、track（播完這首就停）或 off；省略時只查看",
            json!({"after": {"type": "string", "description": "例如 30、track、off"}}),
            &[],
            false
        ),
        tool(
            "set_buffer",
            "音響常斷音時把緩衝調長；代價是播放與暫停慢這麼多秒。播放中會重新連接一次，先問使用者。省略時只查看",
            json!({"seconds": {"type": "string", "enum": crate::engine::BUFFERS}}),
            &[],
            false
        ),
        tool("devices", "搜尋並列出音響", json!({}), &[], true),
        tool(
            "add",
            "用 IP 加入搜尋不到的音響",
            json!({"address": {"type": "string", "description": "音響的 IP"}}),
            &["address"],
            false
        ),
        tool(
            "sources",
            "列出可以擷取的電腦音訊輸出",
            json!({}),
            &[],
            true
        ),
        tool(
            "doctor",
            "逐項檢查為什麼沒聲音；只檢查，不修改設定",
            json!({"device": dev}),
            &[],
            true
        ),
    ])
}

/// 工具參數轉成指令列參數。值一律接在 `=` 後面或 `--` 之後，不會被當成其他選項。
fn args(name: &str, input: &Value) -> Option<Vec<String>> {
    let list = tools();
    let tool = list.as_array()?.iter().find(|t| t["name"] == name)?;
    let props = tool["inputSchema"]["properties"].as_object()?;
    let empty = serde_json::Map::new();
    let input = match input {
        Value::Null => &empty,
        v => v.as_object()?,
    };
    let need = tool["inputSchema"]["required"].as_array()?;
    if input.keys().any(|k| !props.contains_key(k))
        || need
            .iter()
            .any(|k| !input.contains_key(k.as_str().unwrap_or("")))
    {
        return None;
    }
    let mut out: Vec<String> = match name {
        "scenes" => vec!["scene".into(), "list".into()],
        "outputs" => vec!["output".into(), "list".into()],
        "now_playing" => vec!["music".into(), "status".into()],
        "control_music" => vec!["music".into()],
        "set_buffer" => vec!["buffer".into()],
        "sleep_timer" => vec!["sleep".into()],
        "align_output" => vec!["output".into(), "align".into()],
        "set_output" => vec!["output".into(), "set".into()],
        "run_scene" => vec!["scene".into(), "run".into()],
        _ => vec![
            name.trim_start_matches("get_")
                .trim_start_matches("set_")
                .to_string(),
        ],
    };
    let mut last = vec![];
    for (k, v) in input {
        let v = match (props[k]["type"].as_str()?, v) {
            ("string", Value::String(s)) => s.clone(),
            ("integer", Value::Number(n)) => n.as_u64()?.to_string(),
            _ => return None,
        };
        match k.as_str() {
            "level" | "address" | "scene" | "output" | "action" | "after" | "seconds" => {
                last.extend(["--".to_string(), v])
            }
            _ => out.push(format!("--{k}={v}")),
        }
    }
    out.extend(last);
    Some(out)
}

fn call(params: &Value) -> Value {
    let name = params["name"].as_str().unwrap_or("");
    let r = match args(name, &params["arguments"]) {
        Some(a) => invoke(&a),
        None => Err(err(
            "usage",
            format!("工具或參數不正確：{name}"),
            "用 tools/list 查看參數",
        )),
    };
    let failed = r.is_err();
    let body = r.unwrap_or_else(|e| json!(e));
    json!({"content": [{"type": "text", "text": body.to_string()}], "structuredContent": body, "isError": failed})
}

fn answer(m: &Value) -> Result<Value, (i32, String)> {
    let p = &m["params"];
    match m["method"].as_str().unwrap_or("") {
        "initialize" => {
            let v = p["protocolVersion"]
                .as_str()
                .filter(|v| VERSIONS.contains(v));
            Ok(json!({
                "protocolVersion": v.unwrap_or(VERSIONS[0]), "capabilities": {"tools": {}},
                "serverInfo": {"name": "tingbo", "version": env!("CARGO_PKG_VERSION")}, "instructions": GUIDE,
            }))
        }
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({"tools": tools()})),
        "tools/call" => Ok(call(p)),
        x => Err((-32601, format!("不支援 {x}"))),
    }
}

pub fn serve() {
    let out = Arc::new(Mutex::new(std::io::stdout()));
    let send = |out: &Mutex<std::io::Stdout>, v: Value| {
        let mut o = out.lock().unwrap();
        let _ = writeln!(o, "{v}").and_then(|()| o.flush());
    };
    let mut jobs = vec![];
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        if line.trim().is_empty() {
            continue;
        }
        let Ok(m) = serde_json::from_str::<Value>(&line) else {
            send(
                &out,
                json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": "不是 JSON"}}),
            );
            continue;
        };
        let Some(id) = m.get("id").filter(|i| !i.is_null()).cloned() else {
            continue; // 通知不用回覆
        };
        // start 可能要一分鐘；各自執行，期間仍能查狀態或停止。
        let out = out.clone();
        jobs.retain(|j: &thread::JoinHandle<()>| !j.is_finished());
        jobs.push(thread::spawn(move || {
            send(&out, match answer(&m) {
                Ok(r) => json!({"jsonrpc": "2.0", "id": id, "result": r}),
                Err((code, message)) => json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}),
            });
        }));
    }
    jobs.into_iter().for_each(|j| {
        let _ = j.join();
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn arguments_cannot_become_other_options() {
        assert_eq!(
            args("set_volume", &json!({"level": 20, "device": "--json"})).unwrap(),
            ["volume", "--device=--json", "--", "20"]
        );
        assert_eq!(
            args("add", &json!({"address": "--help"})).unwrap(),
            ["add", "--", "--help"]
        );
        for (n, a) in [
            ("__worker", json!({})),
            ("remote", json!({})),
            ("start", json!({"port": 1})),
            ("set_volume", json!({})),
            ("set_volume", json!({"level": -1})),
        ] {
            assert!(args(n, &a).is_none(), "{n} {a}");
        }
    }
}
