use std::{collections::HashMap, time::Duration};

use chrono::{Local, NaiveDate};
use serde::Serialize;
use serde_json::{Value, json};
use tokio::time::Instant;

use crate::{Zentao, scan::Scan};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Task,
    Bug,
}

impl Kind {
    pub(crate) fn collection(self) -> &'static str {
        match self {
            Kind::Task => "tasks",
            Kind::Bug => "bugs",
        }
    }
}

pub(crate) fn number(value: &Value) -> Option<u64> {
    value.as_u64().or_else(|| value.as_str()?.parse().ok())
}

pub(crate) fn record_id(row: &Value) -> Option<u64> {
    number(&row["id"]).filter(|n| (1..=9_007_199_254_740_991).contains(n))
}

pub(crate) fn deleted(row: &Value) -> bool {
    row["deleted"] == true || number(&row["deleted"]) == Some(1)
}

fn field(value: &Value) -> Option<String> {
    let s = value.as_str()?.trim();
    (!s.is_empty()).then(|| s.chars().take(256).collect())
}

fn hours(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_str()?.parse().ok())
        .filter(|h| h.is_finite() && *h >= 0.0)
}

// A parallel task has one shared lifecycle, but each member has independent hours.
pub(crate) fn work_status<'a>(row: &'a Value, work: &'a Value) -> &'a Value {
    match row["status"].as_str() {
        Some("wait" | "doing") => &work["status"],
        _ => &row["status"],
    }
}

pub(crate) fn team_allows(row: &Value, action: &str) -> bool {
    matches!(row["status"].as_str(), Some("wait" | "doing"))
        && row["operateMenu"]
            .as_array()
            .is_some_and(|menu| menu.iter().any(|v| v == action))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Item {
    pub id: u64,
    title: String,
    status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    team_status: Option<String>,
    #[serde(skip)]
    team_member_id: Option<u64>,
    priority: Option<u64>,
    #[serde(skip)]
    parent: i64,
    #[serde(skip)]
    is_parent: bool,
    deadline: Option<String>,
    days_until_due: Option<i64>,
    last_edited_date: Option<String>,
    assigned_date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    execution: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    product: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    hours: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    severity: Option<u64>,
    url: String,
}

impl Item {
    fn open(&self, kind: Kind) -> bool {
        !matches!(
            (kind, self.status.as_str()),
            (_, "closed" | "cancel") | (Kind::Task, "done")
        )
    }
}

pub(crate) type Snapshots = HashMap<(Kind, bool), Snapshot>;

pub(crate) struct Snapshot {
    fetched: Instant,
    as_of: String,
    scan: Scan,
    overdue: usize,
    due_today: usize,
}

impl Snapshot {
    fn page(&self, kind: Kind, offset: usize, limit: usize) -> Value {
        let items = &self.scan.items;
        let total = items.len();
        let end = offset.saturating_add(limit).min(total);
        json!({
            "kind": kind, "asOf": self.as_of, "source": self.scan.source,
            "partial": !self.scan.warnings.is_empty(), "warnings": self.scan.warnings,
            "total": total, "overdue": self.overdue, "dueToday": self.due_today,
            "items": &items[offset.min(total)..end], "nextOffset": (end < total).then_some(end),
        })
    }
}

impl Zentao {
    pub(crate) fn mine(&self, row: &Value) -> bool {
        let owner = &row["assignedTo"];
        owner
            .as_str()
            .or_else(|| owner["account"].as_str())
            .is_some_and(|name| name.trim().eq_ignore_ascii_case(self.account()))
    }

    pub(crate) fn my_work<'a>(&self, kind: Kind, row: &'a Value) -> Option<&'a Value> {
        if kind != Kind::Task || row["mode"] != "multi" {
            return self.mine(row).then_some(row);
        }
        // assignedTo can be the viewer in a list and empty in the detail response.
        let mut matches = row["team"].as_array()?.iter().filter(|m| {
            m["account"]
                .as_str()
                .is_some_and(|a| a.eq_ignore_ascii_case(self.account()))
        });
        let member = matches.next()?;
        (matches.next().is_none()
            && number(&member["task"]) == Some(record_id(row)?)
            && record_id(member).is_some()
            && crate::actions::known_state(Kind::Task, member))
        .then_some(member)
    }

    pub(crate) fn item(
        &self,
        kind: Kind,
        row: &Value,
        source: Option<&str>,
        today: NaiveDate,
    ) -> Option<Item> {
        let id = record_id(row)?;
        let work = self.my_work(kind, row)?;
        let multi = kind == Kind::Task && row["mode"] == "multi";
        let deadline = row["deadline"]
            .as_str()
            .and_then(|s| s.get(..10))
            .filter(|s| !s.starts_with("0000"))
            .and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok());
        let mut item = Item {
            id,
            title: field(&row["name"]).or_else(|| field(&row["title"]))?,
            status: field(work_status(row, work))?.to_ascii_lowercase(),
            team_member_id: record_id(work).filter(|_| multi),
            team_status: field(&row["status"]).filter(|_| multi),
            priority: number(&row["pri"]).filter(|p| *p > 0),
            parent: row["parent"]
                .as_i64()
                .or_else(|| row["parent"].as_str()?.parse().ok())
                .unwrap_or(0),
            is_parent: number(&row["isParent"]).is_some_and(|n| n > 0),
            deadline: deadline.map(|date| date.to_string()),
            days_until_due: deadline.map(|date| (date - today).num_days()),
            last_edited_date: field(&row["lastEditedDate"]),
            assigned_date: field(&row["assignedDate"]),
            execution: None,
            product: None,
            severity: None,
            hours: None,
            url: self.link(
                match kind {
                    Kind::Task => "task",
                    Kind::Bug => "bug",
                },
                id,
            ),
        };
        match kind {
            Kind::Task => {
                item.execution = field(&row["executionName"]).or_else(|| source.map(String::from));
                item.hours = Some(json!({
                    "estimate": hours(&work["estimate"]),
                    "consumed": hours(&work["consumed"]),
                    "left": hours(&work["left"]),
                }));
            }
            Kind::Bug => {
                item.product = field(&row["productName"]).or_else(|| source.map(String::from));
                item.severity = number(&row["severity"]);
            }
        }
        Some(item)
    }

    pub async fn desktop_list(&self, kind: Kind) -> Result<(Vec<Value>, Vec<String>), String> {
        let scan = self.scan(kind, Local::now().date_naive()).await?;
        let items = scan.items.into_iter().map(|i| {
            let hours = i.hours.unwrap_or_default();
            let (parent, name) = i.title.rsplit_once(" / ").unwrap_or(("", &i.title));
            json!({
                "kind": kind, "id": i.id, "fullName": i.title,
                "name": if kind == Kind::Task { name } else { &i.title },
                "parentName": parent, "parent": i.parent, "isParent": i.is_parent || i.parent == -1,
                "status": i.status, "pri": i.priority, "severity": i.severity,
                "teamStatus": i.team_status, "teamMemberId": i.team_member_id,
                "deadline": i.deadline, "daysUntilDue": i.days_until_due,
                "execution": i.execution, "product": i.product, "url": i.url,
                "estimate": hours["estimate"], "left": hours["left"], "consumed": hours["consumed"],
            })
        }).collect();
        Ok((items, scan.warnings))
    }

    pub async fn list(
        &self,
        kind: Kind,
        offset: usize,
        limit: usize,
        include_done: bool,
    ) -> Result<Value, String> {
        if !(1..=100).contains(&limit) {
            return Err("limit 必须在 1 到 100 之间".into());
        }
        // A scheduled run always starts fresh. Only continuations may reuse a scan.
        let key = (kind, include_done);
        {
            let mut cache = self.snapshots.lock().await;
            cache.retain(|_, s| s.fetched.elapsed() < Duration::from_secs(120));
            if offset > 0
                && let Some(snapshot) = cache.get(&key)
            {
                return Ok(snapshot.page(kind, offset, limit));
            }
            cache.remove(&key);
        }
        let now = Local::now();
        let mut scan = self.scan(kind, now.date_naive()).await?;
        let items = &mut scan.items;
        items.retain(|i| include_done || i.open(kind));
        items.sort_by_key(|i| {
            (
                !i.open(kind),
                i.priority.unwrap_or(9),
                i.days_until_due.unwrap_or(i64::MAX),
                i.id,
            )
        });
        let overdue = items
            .iter()
            .filter(|i| i.open(kind) && i.days_until_due.is_some_and(|d| d < 0))
            .count();
        let today = items
            .iter()
            .filter(|i| i.open(kind) && i.days_until_due == Some(0))
            .count();
        let snapshot = Snapshot {
            fetched: Instant::now(),
            as_of: now.to_rfc3339(),
            scan,
            overdue,
            due_today: today,
        };
        let page = snapshot.page(kind, offset, limit);
        if snapshot.scan.items.len() > limit {
            self.snapshots.lock().await.insert(key, snapshot);
        }
        Ok(page)
    }

    pub async fn detail(&self, kind: Kind, id: u64) -> Result<Value, String> {
        if !(1..=9_007_199_254_740_991).contains(&id) {
            return Err("请提供有效的正整数编号".into());
        }
        let confirm = self.begin_read(kind, id);
        let data = self
            .get(&format!("{}/{id}", kind.collection()), &[])
            .await?;
        if record_id(&data) != Some(id) || deleted(&data) || self.my_work(kind, &data).is_none() {
            return Err("记录不可用或当前未指派给本账号".into());
        }
        let now = Local::now();
        let item = self
            .item(kind, &data, None, now.date_naive())
            .ok_or("详情格式不完整")?;
        let key = if kind == Kind::Task { "desc" } else { "steps" };
        let description = data[key]
            .as_str()
            .map(|html| {
                html2text::config::plain_no_decorate()
                    .link_footnotes(false)
                    .string_from_read(html.as_bytes(), 120)
                    .map_err(|_| "无法读取禅道富文本")
            })
            .transpose()?;
        let text = description.as_deref().map(str::trim);
        if crate::actions::known_state(kind, &data) {
            confirm();
        }
        Ok(json!({
            "asOf": now.to_rfc3339(), "kind": kind, "item": item,
            "description": text.map(|s| s.chars().take(8000).collect::<String>()),
            "truncated": text.is_some_and(|s| s.chars().nth(8000).is_some()),
        }))
    }
}
