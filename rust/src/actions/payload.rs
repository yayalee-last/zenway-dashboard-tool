use chrono::{Local, NaiveDateTime};
use serde_json::{Value, json};

use super::{Kind, MAX_ID};

fn timestamp(value: &Value) -> Result<NaiveDateTime, &'static str> {
    let text = value.as_str().ok_or("任务时间格式无效")?;
    let format = match text.len() {
        16 => "%Y-%m-%d %H:%M",
        19 => "%Y-%m-%d %H:%M:%S",
        _ => return Err("任务时间格式无效"),
    };
    let text = text.replace('T', " ");
    NaiveDateTime::parse_from_str(&text, format)
        .ok()
        .filter(|date| date.format(format).to_string() == text)
        .ok_or("任务时间格式无效")
}

// Keep the renderer and MCP on the same REST v1 allowlist. Validate all supplied
// values before filling defaults so explicit nulls cannot bypass a field check.
pub(super) fn normalize(kind: Kind, action: &str, mut input: Value) -> Result<Value, &'static str> {
    let fields: &[&str] = match (kind, action) {
        (Kind::Task, "start") => &["consumed", "left", "realStarted"],
        (Kind::Task, "finish") => &[
            "currentConsumed",
            "left",
            "realStarted",
            "finishedDate",
            "comment",
        ],
        (Kind::Task, "close") => &["closedReason"],
        (Kind::Task, "assign") => &["assignedTo"],
        (Kind::Bug, "resolve") => &[
            "resolution",
            "resolvedBuild",
            "comment",
            "assignedTo",
            "duplicateBug",
        ],
        (Kind::Bug, "close") => &["comment"],
        _ => return Err("不支持该操作"),
    };
    let body = input.as_object_mut().ok_or("操作参数无效")?;
    for (key, value) in body.iter_mut() {
        if !fields.contains(&key.as_str()) {
            return Err("操作参数不在允许范围");
        }
        match key.as_str() {
            "consumed" | "currentConsumed" | "left" => {
                if !value
                    .as_f64()
                    .is_some_and(|hours| (0.0..=1_000_000.0).contains(&hours))
                {
                    return Err("工时必须是有效的非负数字且不超过 1000000");
                }
            }
            "duplicateBug" => {
                let id = match value.as_str() {
                    Some(s) if s.bytes().all(|b| b.is_ascii_digit()) => s.parse().ok(),
                    _ => value.as_u64(),
                }
                .filter(|id| (1..=MAX_ID).contains(id))
                .ok_or("重复缺陷编号无效")?;
                *value = json!(id);
            }
            "assignedTo" => {
                let name = value.as_str().ok_or("指派账号无效")?;
                if name.is_empty()
                    || name.encode_utf16().count() > 100
                    || name.chars().any(|c| c.is_whitespace() || c.is_control())
                {
                    return Err("请选择有效的指派人员");
                }
            }
            _ => {
                let limit = if key == "comment" { 20_000 } else { 200 };
                let text = value.as_str().ok_or("操作文本参数无效")?;
                if text.encode_utf16().count() > limit || text.contains(['\0', '\x7f']) {
                    return Err("操作文本参数无效");
                }
            }
        }
    }
    match (kind, action) {
        (Kind::Task, "start" | "finish") => {
            let now = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
            let start = timestamp(body.entry("realStarted").or_insert_with(|| json!(now)))?;
            let left = body.entry("left").or_insert(json!(0)).as_f64().unwrap();
            if action == "start" {
                let consumed = body.entry("consumed").or_insert(json!(0)).as_f64().unwrap();
                if consumed == 0.0 && left == 0.0 {
                    return Err("消耗工时和剩余工时不能同时填 0");
                }
            } else {
                let finish = timestamp(body.entry("finishedDate").or_insert_with(|| json!(now)))?;
                if finish < start {
                    return Err("完成时间不能早于开始时间");
                }
                // Different ZenTao versions use different names for the same hours.
                let consumed = body.entry("currentConsumed").or_insert(json!(0)).clone();
                body.insert("consumed".into(), consumed);
            }
        }
        (Kind::Task, "assign") if !body.contains_key("assignedTo") => {
            return Err("请选择有效的指派人员");
        }
        (Kind::Task, "close") => {
            if body.entry("closedReason").or_insert(json!("done")) != "done" {
                return Err("关闭原因无效");
            }
            // ZenTao 22.6 only forwards comment. Without it the POST is ignored.
            body.insert("comment".into(), json!(""));
        }
        (Kind::Bug, "resolve") => {
            match body.entry("resolution").or_insert(json!("fixed")).as_str() {
                Some("duplicate") => {
                    if !body.contains_key("duplicateBug") {
                        return Err("重复缺陷需要指定有效编号");
                    }
                }
                Some(
                    "fixed" | "bydesign" | "external" | "notrepro" | "postponed" | "willnotfix"
                    | "tostory",
                ) => {}
                _ => return Err("解决方案无效"),
            }
            let build = body.entry("resolvedBuild").or_insert(json!("trunk"));
            if build.as_str().unwrap().trim().is_empty() {
                return Err("解决版本不能为空");
            }
        }
        (Kind::Bug, "close") => {
            body.entry("comment").or_insert(json!(""));
        }
        _ => {}
    }
    if action != "close" && body.get("comment").is_some_and(|v| v == "") {
        body.remove("comment");
    }
    Ok(input)
}
