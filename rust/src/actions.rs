use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
    time::Duration,
};

use serde_json::{Value, json};
use tokio::time::sleep;

use crate::{Kind, Zentao, report::record_id};

mod payload;

const MAX_ID: u64 = 9_007_199_254_740_991;
type Key = (Kind, u64);

#[derive(Default)]
pub(crate) struct Actions {
    states: Mutex<HashMap<Key, State>>,
}

enum State {
    Pending,
    Unknown(Arc<()>),
}

// Hold a per-record reservation across all awaits, including preflight. Cancelling a
// future after dispatch must leave an unknown result, even if its caller has gone away.
struct Reservation<'a> {
    actions: &'a Actions,
    key: Key,
    dispatched: bool,
}

impl Actions {
    fn reserve(&self, key: Key) -> Result<Reservation<'_>, Value> {
        let mut states = self.states.lock().unwrap();
        match states.get(&key) {
            Some(State::Pending) => {
                return Err(json!({
                    "ok": false, "outcome": "pending", "retrySafe": false,
                    "error": "这条记录的操作仍在处理中，请勿重复提交"
                }));
            }
            Some(State::Unknown(_)) => return Err(unknown(None)),
            None => {}
        }
        states.insert(key, State::Pending);
        Ok(Reservation {
            actions: self,
            key,
            dispatched: false,
        })
    }
}

impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        let mut states = self.actions.states.lock().unwrap();
        if self.dispatched {
            states.insert(self.key, State::Unknown(Arc::new(())));
        } else {
            states.remove(&self.key);
        }
    }
}

fn rejected(message: &str, status: Option<&str>) -> Value {
    json!({"ok": false, "outcome": "rejected", "retrySafe": true, "error": message, "status": status})
}

fn unknown(status: Option<&str>) -> Value {
    json!({
        "ok": false, "outcome": "unknown", "retrySafe": false, "status": status,
        "error": "操作结果未确认，请先在禅道网页或最新详情核对，勿直接重试"
    })
}

pub(crate) fn known_state(kind: Kind, row: &Value) -> bool {
    if let Some(deleted) = row.get("deleted")
        && deleted != false
        && deleted != 0
        && deleted != "0"
    {
        return false;
    }
    matches!(
        (kind, row["status"].as_str()),
        (
            Kind::Task,
            Some("wait" | "doing" | "pause" | "done" | "closed" | "cancel")
        ) | (Kind::Bug, Some("active" | "resolved" | "closed"))
    )
}

fn assignee(row: &Value) -> Option<&str> {
    let owner = &row["assignedTo"];
    owner
        .as_str()
        .or_else(|| owner["account"].as_str())
        .map(str::trim)
}

impl Zentao {
    /// Capture before starting a detail request. Invoke only after a successful read
    /// of that record with a known status and deletion flag on the same connection.
    pub fn begin_read(&self, kind: Kind, id: u64) -> impl FnOnce() + Send + '_ {
        let key = (kind, id);
        let generation = match self.actions.states.lock().unwrap().get(&key) {
            Some(State::Unknown(marker)) => Some(marker.clone()),
            _ => None,
        };
        move || {
            if let Some(marker) = generation {
                let mut states = self.actions.states.lock().unwrap();
                if let Some(State::Unknown(current)) = states.get(&key)
                    && Arc::ptr_eq(current, &marker)
                {
                    states.remove(&key);
                }
            }
        }
    }

    /// For callers serializing reads and writes. Concurrent reads must use begin_read.
    pub fn confirm_read(&self, kind: Kind, id: u64) {
        self.begin_read(kind, id)();
    }

    pub async fn assignees(&self, id: u64) -> Result<Vec<Value>, String> {
        if !(1..=MAX_ID).contains(&id) {
            return Err("任务编号无效".into());
        }
        let task = self.get(&format!("tasks/{id}"), &[]).await?;
        if record_id(&task) != Some(id) || !known_state(Kind::Task, &task) {
            return Err("任务详情不可用，无法指派".into());
        }
        self.users().await
    }

    async fn users(&self) -> Result<Vec<Value>, String> {
        let mut users = Vec::new();
        let mut seen = HashSet::new();
        let mut expected = None;
        for page in 1..=10_000 {
            let data = self
                .get("users", &[("limit", "200"), ("page", &page.to_string())])
                .await?;
            let rows = data["users"].as_array().ok_or("人员列表格式无效")?;
            let total = data["total"].as_u64().ok_or("人员数量格式无效")?;
            if *expected.get_or_insert(total) != total {
                return Err("人员列表已变化，请重新打开指派窗口".into());
            }
            for row in rows {
                let account = row["account"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .ok_or("人员账号无效")?;
                if !seen.insert(account.to_owned()) {
                    return Err("人员列表存在重复账号，请重新打开指派窗口".into());
                }
                users.push(json!({
                    "account": account, "realname": row["realname"].as_str().unwrap_or(account)
                }));
            }
            if users.len() as u64 == total {
                return Ok(users);
            }
            if rows.is_empty() || users.len() as u64 > total {
                break;
            }
        }
        Err("人员列表不完整，请重新打开指派窗口".into())
    }

    /// The desktop may reassign a visible reference task. ZenTao enforces task
    /// editing and bug permissions, as in the original desktop client.
    pub async fn action(
        &self,
        kind: Kind,
        id: u64,
        action: &str,
        payload: Value,
        team_member_id: Option<u64>,
    ) -> Value {
        self.run_action(kind, id, action, payload, false, team_member_id)
            .await
    }

    /// MCP has a stricter ownership boundary, including assignment and bug actions.
    pub async fn my_action(&self, kind: Kind, id: u64, action: &str, payload: Value) -> Value {
        self.run_action(kind, id, action, payload, true, None).await
    }

    async fn run_action(
        &self,
        kind: Kind,
        id: u64,
        action: &str,
        input: Value,
        mine_only: bool,
        team_member_id: Option<u64>,
    ) -> Value {
        if !(1..=MAX_ID).contains(&id) {
            return rejected("操作编号无效", None);
        }
        let explicit_start = input.get("realStarted").is_some();
        let mut body = match payload::normalize(kind, action, input) {
            Ok(body) => body,
            Err(message) => return rejected(message, None),
        };
        let mut reservation = match self.actions.reserve((kind, id)) {
            Ok(reservation) => reservation,
            Err(result) => return result,
        };
        let path = format!("{}/{id}", kind.collection());
        let current = match self.get(&path, &[]).await {
            Ok(row) if record_id(&row) == Some(id) && known_state(kind, &row) => row,
            Ok(_) => return rejected("当前详情或状态不可确认，请查看最新详情", None),
            Err(error) => return rejected(&String::from(error), None),
        };
        let team = kind == Kind::Task && current["mode"] == "multi";
        let work = self.my_work(kind, &current);
        if team
            && (!matches!(action, "start" | "finish")
                || !crate::report::team_allows(&current, action))
        {
            return rejected(
                "团队任务仅支持禅道允许的本人开始、完成操作，请刷新详情",
                None,
            );
        }
        if (mine_only || (kind == Kind::Task && action != "assign")) && work.is_none() {
            return rejected("仅可操作本人负责的记录，请刷新详情", None);
        }
        let work = work.unwrap_or(&current);
        if !mine_only && team_member_id != record_id(work).filter(|_| team) {
            return rejected("任务分工已变化，请刷新后重新确认工时", None);
        }
        let status = work["status"].as_str().unwrap();
        let expected = match (kind, action, status) {
            (Kind::Task, "start", "wait") => {
                if !team {
                    body["assignedTo"] = json!(assignee(&current).unwrap());
                }
                "doing"
            }
            (Kind::Task, "finish", "wait") if !team => {
                return rejected("请先开始个人任务，再执行完成操作", Some(status));
            }
            (Kind::Task, "finish", "wait" | "doing") => {
                // Keep the team's original start time when a teammate already started it.
                if team
                    && !explicit_start
                    && current["realStarted"]
                        .as_str()
                        .is_some_and(|s| !s.is_empty() && !s.starts_with("0000-"))
                {
                    body.as_object_mut().unwrap().remove("realStarted");
                }
                if team && body["left"].as_f64() != Some(0.0) {
                    return rejected("完成本人分工时剩余工时须为 0", Some(status));
                }
                "done"
            }
            (Kind::Task, "close", "done") | (Kind::Bug, "close", "resolved") => "closed",
            (Kind::Bug, "resolve", "active") => "resolved",
            (Kind::Task, "assign", _) => {
                let target = body["assignedTo"].as_str().unwrap();
                if assignee(&current) == Some(target) {
                    return rejected("已经指派给该人员", None);
                }
                let users = match self.users().await {
                    Ok(users) => users,
                    Err(error) => return rejected(&error, None),
                };
                if !users.iter().any(|user| user["account"] == target) {
                    return rejected("指派人员已不可用，请重新选择", None);
                }
                // Personnel lookup may span many pages. Bind the PUT to a fresh owner and status.
                match self.get(&path, &[]).await {
                    Ok(row)
                        if record_id(&row) == Some(id)
                            && known_state(kind, &row)
                            && row["status"] == status
                            && row["mode"] != "multi"
                            && assignee(&row) == assignee(&current)
                            && (!mine_only || self.mine(&row)) => {}
                    _ => return rejected("人员查询期间任务已变化或无法确认，请重新打开详情", None),
                }
                status
            }
            _ => {
                return rejected(
                    "服务器状态已变化，当前不能执行此操作，请查看最新详情",
                    Some(status),
                );
            }
        };
        let token = match self.token(None).await {
            Ok(token) => token,
            Err(error) => return rejected(&error, None),
        };
        let url = format!("{}/api.php/v1/{path}", self.base_url());
        let request = if action == "assign" {
            self.http.put(url)
        } else {
            self.http.post(format!("{url}/{action}"))
        };
        let request = request
            .header("Token", token)
            .header("Accept", "application/json")
            .timeout(Duration::from_secs(60))
            .json(&body);

        // Only a fresh GET can verify a write. Neither a 2xx nor a lost response,
        // redirect or expired login permits replay. Do not surface server bodies.
        reservation.dispatched = true;
        if let Ok(mut response) = request.send().await {
            let mut size = 0;
            while let Ok(Some(chunk)) = response.chunk().await {
                size += chunk.len();
                if size > 8 * 1024 * 1024 {
                    break;
                }
            }
        }
        sleep(Duration::from_millis(400)).await;
        let verified = match self.get(&path, &[]).await {
            Ok(row) if record_id(&row) == Some(id) && known_state(kind, &row) => row,
            _ => return unknown(None),
        };
        let actual = if team {
            let Some(after) = self.my_work(kind, &verified) else {
                return unknown(None);
            };
            if verified["mode"] != "multi" || record_id(after) != record_id(work) {
                return unknown(None);
            }
            after["status"].as_str().unwrap()
        } else {
            verified["status"].as_str().unwrap()
        };
        // ZenTao 22.6 can finish a task immediately when started with no hours left.
        let completed = action == "start" && body["left"].as_f64() == Some(0.0) && actual == "done";
        if (actual != expected && !completed)
            || (action == "assign" && assignee(&verified) != body["assignedTo"].as_str())
        {
            return unknown(Some(actual));
        }
        reservation.dispatched = false;
        json!({"ok": true, "outcome": "verified", "retrySafe": false, "status": actual})
    }
}
