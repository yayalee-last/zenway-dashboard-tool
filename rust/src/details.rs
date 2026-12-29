//! Desktop details include visible reference tasks. MCP reads require current assignment.

mod files;
mod rich_text;
#[cfg(test)]
mod tests;

use std::collections::HashSet;

use serde_json::{Value, json};

use crate::report::{deleted, number, record_id, team_allows, work_status};
use crate::{Kind, Zentao};

fn valid_id(id: u64) -> bool {
    (1..=9_007_199_254_740_991).contains(&id)
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default().trim()
}

fn date(value: &Value) -> Option<&str> {
    let value = text(value);
    (!value.is_empty() && !value.starts_with("0000-")).then_some(value)
}

fn decimal(value: &Value) -> f64 {
    value
        .as_f64()
        .or_else(|| text(value).parse().ok())
        .filter(|n| n.is_finite() && *n >= 0.0)
        .unwrap_or_default()
}

fn account(user: &Value) -> &str {
    text(user.get("account").unwrap_or(user))
}

fn user_name(user: &Value) -> &str {
    let name = text(&user["realname"]);
    if name.is_empty() { account(user) } else { name }
}

fn assignee_name(row: &Value) -> &str {
    ["assignedToRealName", "assignedToRealname"]
        .into_iter()
        .map(|key| text(&row[key]))
        .find(|name| !name.is_empty())
        .unwrap_or_else(|| user_name(&row["assignedTo"]))
}

// Some ZenTao endpoints return objects keyed by numeric ID in place of arrays.
fn entries(value: &Value) -> Vec<(Option<u64>, &Value)> {
    match value {
        Value::Array(rows) => rows.iter().map(|row| (None, row)).collect(),
        Value::Object(rows) => {
            let mut pairs: Vec<_> = rows.iter().map(|(k, v)| (k.parse().ok(), v)).collect();
            pairs.sort_by_key(|(key, _)| *key);
            pairs
        }
        _ => Vec::new(),
    }
}

fn history_actions(row: &Value, kind: Kind) -> Vec<&Value> {
    let limit = match kind {
        Kind::Task => 10,
        Kind::Bug => 12,
    };
    entries(&row["actions"])
        .into_iter()
        .rev()
        .map(|(_, action)| action)
        .filter(|a| a.is_object() && a["action"] != "mentioned" && !deleted(a))
        .take(limit)
        .collect()
}

impl Zentao {
    pub(crate) fn mcp_detail_fields(&self, kind: Kind, row: &Value) -> Result<Value, String> {
        let body = if kind == Kind::Task { "desc" } else { "steps" };
        let mut fields =
            rich_text::mcp_text(self.base_url(), &row[body], history_actions(row, kind))?;
        fields["files"] = files::list(row);
        Ok(fields)
    }

    pub async fn detail_image(
        &self,
        kind: Kind,
        id: u64,
        image_id: u64,
    ) -> Result<(&'static str, String), String> {
        let detail = self.detail(kind, id).await?;
        let images = detail["imageIds"].as_array().unwrap();
        if !images.contains(&json!(image_id)) {
            return Err("图片不在当前详情中，请刷新记录，勿操作前台窗口".into());
        }
        rich_text::image(self, image_id).await.ok_or_else(|| {
            "图片无法读取、格式不支持或超过 4 MiB，请说明缺失内容，勿打开前台窗口".into()
        })
    }

    async fn desktop_record(&self, kind: Kind, id: u64) -> Result<Value, String> {
        if !valid_id(id) {
            return Err("请提供有效的正整数编号".into());
        }
        let row = self
            .get(&format!("{}/{id}", kind.collection()), &[])
            .await?;
        if record_id(&row) != Some(id) || deleted(&row) {
            return Err("任务或缺陷详情不可用，请在禅道网页核对".into());
        }
        Ok(row)
    }

    /// Returns the renderer's task or bug object, without the IPC envelope.
    pub async fn desktop_detail(&self, kind: Kind, id: u64) -> Result<Value, String> {
        let confirm = self.begin_read(kind, id);
        let row = self.desktop_record(kind, id).await?;
        let (name, body) = match kind {
            Kind::Task => ("task", "desc"),
            Kind::Bug => ("bug", "steps"),
        };
        let known = crate::actions::known_state(kind, &row);
        let mut detail = match kind {
            Kind::Task => self.task_fields(&row, known),
            Kind::Bug => bug_fields(&row),
        };
        detail["id"] = id.into();
        detail["url"] = self.link(name, id).into();
        if kind == Kind::Bug {
            detail["status"] = text(&row["status"]).into();
        }
        detail["writeStateKnown"] = known.into();
        detail["pri"] = number(&row["pri"]).unwrap_or_default().into();
        detail["deadline"] = date(&row["deadline"]).into();
        detail["openedDate"] = date(&row["openedDate"]).into();
        detail["openedBy"] = user_name(&row["openedBy"]).into();
        for field in ["executionName", "moduleTitle", "storyTitle"] {
            detail[field] = text(&row[field]).into();
        }
        detail["files"] = files::list(&row);
        let (html, history) =
            rich_text::render(self, text(&row[body]), history_actions(&row, kind)).await;
        detail[body] = html.into();
        detail["history"] = history;
        if known {
            confirm();
        }
        Ok(detail)
    }

    fn task_fields(&self, row: &Value, known: bool) -> Value {
        let (state, children) = self.visible_children(&row["children"]);
        let others = children.iter().filter(|c| c["isMine"] == false).count();
        let multi = row["mode"] == "multi";
        let own = self.my_work(Kind::Task, row);
        let mine = own.is_some() && known;
        let work = own.unwrap_or(row);
        let parent = match &row["parent"] {
            v if v == -1 || v == "-1" => -1,
            v => number(v).filter(|&id| valid_id(id)).unwrap_or_default() as i64,
        };
        let is_parent = parent == -1
            || row["isParent"] == true
            || decimal(&row["isParent"]) > 0.0
            || !children.is_empty();
        json!({
            "name": text(&row["name"]),
            "status": text(work_status(row, work)), "teamStatus": multi.then(|| text(&row["status"])),
            "teamMemberId": own.filter(|_| multi).and_then(record_id),
            "left": decimal(&work["left"]), "consumed": decimal(&work["consumed"]),
            "estimate": decimal(&work["estimate"]), "progress": decimal(&work["progress"]),
            "realStarted": date(&row["realStarted"]), "estStarted": date(&row["estStarted"]),
            "finishedDate": date(&row["finishedDate"]),
            "assignedTo": account(&row["assignedTo"]), "assignedRealname": assignee_name(row),
            "isMine": mine, "readOnly": !mine, "canAssign": known && !multi,
            "canStart": mine && (!multi || team_allows(row, "start")),
            "canFinish": mine && if multi { team_allows(row, "finish") } else { row["status"] == "doing" },
            "storyID": number(&row["storyID"]).or_else(|| number(&row["story"])).unwrap_or_default(),
            "parent": parent, "isParent": u8::from(is_parent), "parentName": text(&row["parentName"]),
            "parentUrl": (parent > 0).then(|| self.link("task", parent as u64)),
            "childrenState": state, "childrenTotal": (state == "supplied").then_some(children.len()),
            "othersCount": others, "children": children,
        })
    }

    fn visible_children(&self, value: &Value) -> (&'static str, Vec<Value>) {
        if !value.is_object() && !value.is_array() {
            return ("unavailable", Vec::new());
        }
        let mut children = Vec::new();
        let mut state = "supplied";
        let mut seen = HashSet::new();
        for (key, child) in entries(value) {
            let id = if child.is_object() && child["id"].is_null() {
                key.filter(|&id| valid_id(id))
            } else {
                record_id(child)
            };
            let Some(id) = id.filter(|id| seen.insert(*id)) else {
                state = "partial";
                continue;
            };
            let own = self.my_work(Kind::Task, child);
            let mine = own.is_some();
            let work = own.unwrap_or(child);
            children.push(json!({
                "id": id, "name": text(&child["name"]), "status": text(work_status(child, work)),
                "pri": number(&child["pri"]).unwrap_or_default(), "left": decimal(&work["left"]),
                "account": account(&child["assignedTo"]), "realname": assignee_name(child),
                "isMine": mine, "readOnly": !mine, "url": self.link("task", id),
            }));
        }
        (state, children)
    }
}

fn bug_fields(row: &Value) -> Value {
    let build = &row["resolvedBuild"];
    let build = build.get("title").unwrap_or(build);
    let mut bug = json!({
        "assignedTo": assignee_name(row), "assignedDate": date(&row["assignedDate"]),
        "resolvedBy": user_name(&row["resolvedBy"]), "resolvedDate": date(&row["resolvedDate"]),
        "closedDate": date(&row["closedDate"]),
        "resolvedBuild": if build.is_number() { build.to_string() } else { text(build).to_owned() },
    });
    for field in [
        "title",
        "statusName",
        "type",
        "productName",
        "projectName",
        "resolution",
        "taskName",
    ] {
        bug[field] = text(&row[field]).into();
    }
    for field in ["severity", "activatedCount", "confirmed"] {
        bug[field] = number(&row[field]).unwrap_or_default().into();
    }
    bug
}
