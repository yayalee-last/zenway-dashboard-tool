//! Compact, local input for an unattended AI brief. Never copy server text, titles,
//! credentials or links into the scheduled agent's context or persisted snapshots.
use std::{
    collections::BTreeMap,
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    time::Duration,
};

use chrono::Local;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::time::timeout;
use zentao_core::{Kind, Zentao};

#[derive(Serialize, Deserialize, PartialEq)]
struct Entry {
    status: String,
    priority: Option<u64>,
    deadline: Option<String>,
    left: Option<f64>,
    severity: Option<u64>,
}

#[derive(Serialize, Deserialize)]
struct Snapshot {
    at: String,
    items: BTreeMap<String, Entry>,
}

fn store(path: &Path, value: &impl Serialize) -> Result<(), String> {
    let mut file =
        tempfile::NamedTempFile::new_in(path.parent().unwrap()).map_err(|_| "无法创建简报文件")?;
    serde_json::to_writer_pretty(&mut file, value).map_err(|_| "写入简报失败")?;
    file.flush()
        .and_then(|_| file.as_file().sync_all())
        .map_err(|_| "简报保存失败")?;
    file.persist(path).map_err(|_| "简报替换失败")?;
    Ok(())
}

fn changes(old: &Snapshot, new: &Snapshot) -> Value {
    let mut added = Vec::new();
    let mut changed = Vec::new();
    for (id, entry) in &new.items {
        match old.items.get(id) {
            Some(prev) if prev != entry => {
                changed.push(json!({"id": id, "before":prev, "now":entry}))
            }
            Some(_) => {}
            None => added.push(id),
        }
    }
    let unseen: Vec<_> = old
        .items
        .keys()
        .filter(|key| !new.items.contains_key(*key))
        .collect();
    json!({"since":old.at,"added":added,"changed":changed,"notSeen":unseen})
}

async fn collect(
    client: &Zentao,
    kind: Kind,
    rows: &mut BTreeMap<String, Entry>,
) -> Result<Value, String> {
    let name = if kind == Kind::Task { "task" } else { "bug" };
    let mut offset = 0;
    let mut first = None;
    let mut partial = false;
    let mut warnings = Vec::new();
    let mut risk = Vec::new();
    let mut known_hours = 0.0;
    let mut missing = 0;
    let mut overdue = 0;
    let mut due_today = 0;
    loop {
        let page = client.list(kind, offset, 100, false).await?;
        let as_of = page["asOf"].as_str().unwrap().to_owned();
        if first.get_or_insert(as_of.clone()) != &as_of {
            return Err("分页快照已变化，本次未更新基线".into());
        }
        partial |= page["partial"] == true;
        if offset == 0 {
            warnings.extend(page["warnings"].as_array().unwrap().iter().cloned());
        }
        for item in page["items"].as_array().unwrap() {
            let id = format!("{name}-{}", item["id"]);
            let left = item["hours"]["left"].as_f64();
            let priority = item["priority"].as_u64();
            let severity = item["severity"].as_u64();
            let days = item["daysUntilDue"].as_i64();
            let status = item["status"]
                .as_str()
                .filter(|s| matches!(*s, "wait" | "doing" | "pause" | "active" | "resolved"))
                .unwrap_or("other");
            if kind == Kind::Task {
                if let Some(n) = left {
                    known_hours += n;
                } else {
                    missing += 1;
                }
            }
            if days.is_some_and(|d| d < 0) {
                overdue += 1;
            }
            if days == Some(0) {
                due_today += 1;
            }
            let entry = Entry {
                status: status.into(),
                priority,
                severity,
                left,
                deadline: item["deadline"].as_str().map(str::to_owned),
            };
            if days.is_some_and(|d| d <= 3)
                || matches!(priority, Some(1 | 2))
                || severity == Some(1)
            {
                risk.push((
                    days.unwrap_or(i64::MAX),
                    priority.unwrap_or(9),
                    json!({"id":id, "days":days, "item":entry}),
                ));
            }
            if rows.insert(id, entry).is_some() {
                return Err("出现重复记录，本次未更新基线".into());
            }
            offset += 1;
        }
        if page["nextOffset"].is_null() {
            if page["total"] != offset {
                return Err("记录总数变化，本次未更新基线".into());
            }
            break;
        }
        if page["nextOffset"] != offset {
            return Err("分页中断，本次未更新基线".into());
        }
    }
    risk.sort_by_key(|(days, priority, _)| (*days, *priority));
    let mut data = json!({"asOf":first,"partial":partial,"warnings":warnings,"count":offset,"overdue":overdue,
        "dueToday":due_today,"riskCount":risk.len(),"risks":risk.into_iter().take(20).map(|(_,_,row)| row).collect::<Vec<_>>()});
    if kind == Kind::Task {
        data["knownHoursLeft"] = json!((known_hours * 100.0).round() / 100.0);
        data["unknownHoursCount"] = missing.into();
    }
    Ok(data)
}

pub async fn run(client: Zentao) -> Result<Value, String> {
    let dir = PathBuf::from(env::var_os("APPDATA").ok_or("找不到用户目录")?)
        .join("zentao-widget-rust/reports");
    if !dir.is_absolute() {
        return Err("简报目录必须为绝对路径".into());
    }
    fs::create_dir_all(&dir).map_err(|_| "无法创建简报目录")?;
    let lock = fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join("brief.lock"))
        .map_err(|_| "无法打开简报锁")?;
    lock.try_lock().map_err(|_| "已有简报正在生成")?;
    let scope = Sha256::digest(format!(
        "{}\0{}",
        client.base_url(),
        client.account().to_lowercase()
    ));
    let baseline = dir.join(format!("{scope:x}.json"));
    let old: Option<Snapshot> = match fs::read(&baseline) {
        Ok(bytes) => Some(serde_json::from_slice(&bytes).map_err(|_| "旧基线损坏，未覆盖")?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => return Err("无法读取旧基线".into()),
    };
    let mut current = Snapshot {
        at: Local::now().to_rfc3339(),
        items: BTreeMap::new(),
    };
    let mut summary = json!({"at": current.at});
    let mut complete = true;
    for (kind, field) in [(Kind::Task, "tasks"), (Kind::Bug, "bugs")] {
        let result = timeout(
            Duration::from_secs(45),
            collect(&client, kind, &mut current.items),
        )
        .await;
        let data = match result {
            Ok(Ok(data)) => data,
            Ok(Err(e)) => json!({"partial":true, "error":e}),
            Err(_) => json!({"partial":true, "error":"查询超时"}),
        };
        complete &= data["partial"] == false;
        summary[field] = data;
    }
    summary["complete"] = complete.into();
    if complete {
        summary["changes"] = json!(old.as_ref().map(|prev| changes(prev, &current)));
    }
    store(&dir.join("latest.json"), &summary)?;
    if complete {
        store(&baseline, &current)?;
    }
    Ok(summary)
}
