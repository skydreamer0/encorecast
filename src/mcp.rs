//! MCP 伺服器（stdio）。每個工具都轉成同名指令，結果與 `--json` 相同。
use crate::{error::err, invoke};
use serde_json::{Value, json};
use std::{
    io::{BufRead, Write},
    sync::{Arc, Mutex},
    thread,
};

const VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
/// 工具說明是給 AI 看的，只用英文；工具的結果與錯誤照使用者的語言。
const GUIDE: &str = "Sends this Windows PC's sound to a network speaker. Use start to play; if no speaker is known, use devices, then add with an IP. \
If there is no sound, use doctor and deal with first_problem first. Ask the user before raising the volume by more than 15 at once.";

fn tools() -> Value {
    let dev = json!({"type": "string", "description": "Speaker name, id or IP; defaults to the last one used"});
    let vol =
        json!({"type": "integer", "minimum": 0, "maximum": 100, "description": "Speaker volume"});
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
            "Whether it is playing, on which speaker, and whether there is really sound; network says whether the speaker or the computer has an unstable connection",
            json!({}),
            &[],
            true
        ),
        tool(
            "start",
            "Start sending the computer's sound to the speaker. Replies once playback is confirmed, up to about 75 seconds. Replaces whatever the speaker is playing",
            json!({"device": dev, "source": {"type": "string", "description": "A name listed by sources; defaults to the last one used"}, "volume": vol}),
            &[],
            false
        ),
        tool("stop", "Stop playing", json!({}), &[], false),
        tool(
            "get_volume",
            "Read the speaker volume",
            json!({"device": dev}),
            &[],
            true
        ),
        tool(
            "set_volume",
            "Set the speaker volume. Ask the user before raising it by more than 15 at once",
            json!({"level": vol, "device": dev}),
            &["level"],
            false
        ),
        tool(
            "scenes",
            "List the scenes (home, morning, bedtime, leaving): volume, minutes until it stops (0 = never), fade_in minutes (0 = off), and the time (at) and days it runs by itself",
            json!({}),
            &[],
            true
        ),
        tool(
            "run_scene",
            "Run a scene: connect the speaker, set the volume and resume Spotify. The leaving scene stops and pauses the music",
            json!({"scene": {"type": "string", "description": "A name or id listed by scenes"}}),
            &["scene"],
            false
        ),
        tool(
            "set_scene",
            "Change a scene; omitted settings stay as they are, and nothing plays now. Ask the user before raising the volume by more than 15 over the scene's current value, since a scheduled scene plays with nobody at the computer",
            json!({"scene": {"type": "string", "description": "A name or id listed by scenes"}, "volume": vol,
                "minutes": {"type": "integer", "minimum": 0, "maximum": 600, "description": "Stop after this many minutes; 0 means never"},
                "at": {"type": "string", "description": "24-hour local time to run by itself, such as 07:30, or off"},
                "days": {"type": "string", "description": "Days to run at that time: daily, weekdays, weekends, or a list such as mon,wed,fri"},
                "fade_in": {"type": "integer", "minimum": 0, "maximum": 60, "description": "Rise from quiet to the scene volume over this many minutes; 0 turns it off"}}),
            &["scene"],
            false
        ),
        tool(
            "outputs",
            "List computer outputs (monitor, headphones) that can play together with the speaker, with volume and delay",
            json!({}),
            &[],
            true
        ),
        tool(
            "set_output",
            "Switch or adjust a computer output that plays together with the speaker; takes effect at once. Raise delay if it is ahead of the speaker",
            json!({"output": {"type": "string", "description": "A name or id listed by outputs"},
                "state": {"type": "string", "enum": ["on", "off"]}, "volume": vol,
                "delay": {"type": "integer", "minimum": 100, "maximum": 10000, "description": "Delay in milliseconds"}}),
            &["output"],
            false
        ),
        tool(
            "align_output",
            "Align a computer output with the speaker by microphone, about 35 seconds. It records (nothing is saved) and that output plays for about 10 seconds. Ask the user first",
            json!({"output": {"type": "string", "description": "A name or id listed by outputs"},
                "mic": {"type": "string", "description": "One of the mics listed by outputs; defaults to the last one used"}}),
            &["output"],
            false
        ),
        tool(
            "now_playing",
            "The current Spotify song and artist, and whether it is playing",
            json!({}),
            &[],
            true
        ),
        tool(
            "control_music",
            "Control Spotify; the speaker follows a few seconds later",
            json!({"action": {"type": "string", "enum": ["play", "pause", "next", "previous"]}}),
            &["action"],
            false
        ),
        tool(
            "sleep_timer",
            "Sleep timer: minutes (1–600), track (stop after this song) or off; only reads it if omitted",
            json!({"after": {"type": "string", "description": "For example 30, track or off"}}),
            &[],
            false
        ),
        tool(
            "set_buffer",
            "Raise the buffer if the speaker often drops out; play and pause then lag by as many seconds. Reconnects once if playing, so ask the user first. Only reads it if omitted",
            json!({"seconds": {"type": "string", "enum": crate::engine::BUFFERS}}),
            &[],
            false
        ),
        tool(
            "auto_connect",
            "Auto-connect: stream when Spotify starts and disconnect after some silence. Never connects between 23:00 and 07:00. Only reads it if no argument is given",
            json!({"state": {"type": "string", "enum": ["on", "off"]},
                "idle": {"type": "integer", "minimum": 1, "maximum": 240, "description": "Disconnect after this many quiet minutes"},
                "limit": {"type": "integer", "minimum": 1, "maximum": 100, "description": "Highest volume when auto-connecting"},
                "trigger": {"type": "string", "enum": ["spotify", "any"], "description": "any counts every sound"}}),
            &[],
            false
        ),
        tool(
            "devices",
            "Search for speakers and list them",
            json!({}),
            &[],
            true
        ),
        tool(
            "add",
            "Add a speaker the search cannot find, by IP",
            json!({"address": {"type": "string", "description": "The speaker's IP"}}),
            &["address"],
            false
        ),
        tool(
            "sources",
            "List the computer audio outputs that can be captured",
            json!({}),
            &[],
            true
        ),
        tool(
            "doctor",
            "Check each step to find out why there is no sound; never changes any setting",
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
        "auto_connect" => vec!["auto".into()],
        "sleep_timer" => vec!["sleep".into()],
        "align_output" => vec!["output".into(), "align".into()],
        "set_output" => vec!["output".into(), "set".into()],
        "set_scene" => vec!["scene".into(), "set".into()],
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
            _ => out.push(format!("--{}={v}", k.replace('_', "-"))),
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
            format!("Wrong tool or argument: {name}"),
            "See tools/list for the arguments",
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
                "serverInfo": {"name": "encorecast", "version": env!("CARGO_PKG_VERSION")}, "instructions": GUIDE,
            }))
        }
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({"tools": tools()})),
        "tools/call" => Ok(call(p)),
        x => Err((-32601, format!("Not supported: {x}"))),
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
                json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": "Not JSON"}}),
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
        assert_eq!(
            args("set_scene", &json!({"scene": "--json", "fade_in": 5})).unwrap(),
            ["scene", "set", "--fade-in=5", "--", "--json"]
        );
        for (n, a) in [
            ("__worker", json!({})),
            ("remote", json!({})),
            ("start", json!({"port": 1})),
            ("set_volume", json!({})),
            ("set_scene", json!({"volume": 5})),
            ("set_scene", json!({"scene": "home", "last_day": ""})),
            ("set_volume", json!({"level": -1})),
        ] {
            assert!(args(n, &a).is_none(), "{n} {a}");
        }
    }
}
