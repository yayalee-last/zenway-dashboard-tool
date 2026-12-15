use std::collections::HashSet;

use chrono::NaiveDate;
use futures::{StreamExt, stream};
use serde_json::Value;

use crate::client::ReadError;
use crate::report::{Item, deleted, number, record_id};
use crate::{Kind, Zentao};

pub(crate) struct Scan {
    pub source: &'static str,
    pub items: Vec<Item>,
    pub warnings: Vec<String>,
}

struct Group {
    id: u64,
    name: Option<String>,
}

fn known_assignee(row: &Value) -> bool {
    match row.get("assignedTo") {
        Some(Value::Null | Value::String(_)) => true,
        Some(owner) => owner["account"].is_string(),
        None => false,
    }
}

fn rows<'a>(body: &'a Value, key: &str) -> Result<&'a [Value], String> {
    body[key]
        .as_array()
        .or_else(|| body["data"].as_array())
        .map(Vec::as_slice)
        .ok_or_else(|| format!("缺少有效的 {key} 列表"))
}

impl Zentao {
    // Retain confirmed rows even when the global endpoint ignored its filter
    // or only supplied the first page. Executions may omit some of these tasks.
    fn direct_tasks(&self, body: &Value, today: NaiveDate) -> Result<(Vec<Item>, bool), String> {
        let tasks = rows(body, "tasks")?;
        let mut seen = HashSet::new();
        let items: Vec<_> = tasks
            .iter()
            .filter(|row| self.mine(row) && !deleted(row))
            .filter_map(|row| self.item(Kind::Task, row, None, today))
            .filter(|item| seen.insert(item.id))
            .collect();
        let complete = !items.is_empty()
            && items.len() == tasks.len()
            && number(&body["total"]).map_or(tasks.len() < 100, |n| n == tasks.len() as u64);
        Ok((items, complete))
    }

    // Keep successful pages on a late failure. An unreadable first page is an error.
    async fn pages(
        &self,
        path: &str,
        key: &str,
        mut visit: impl FnMut(u64, &Value),
    ) -> Result<Option<String>, ReadError> {
        let (size, max_pages) = if key == "bugs" { (20, 4) } else { (200, 10) };
        let mut read = 0;
        let mut expected = None;
        let mut seen = HashSet::new();
        let mut incomplete = false;
        for page in 1..=max_pages {
            let index = page.to_string();
            let mut query = vec![("page", index.as_str())];
            if key != "bugs" {
                query.push(("recPerPage", "200"));
            }
            if key == "tasks" {
                query.push(("status", "assignedtome"));
            }
            let response = self.get(path, &query).await;
            let result = match &response {
                Ok(body) => rows(body, key)
                    .map(|batch| (batch, number(&body["total"])))
                    .map_err(ReadError::Source),
                Err(error) => Err(error.clone()),
            };
            let (batch, total) = match result {
                Ok(page) => page,
                Err(ReadError::Source(error)) if page > 1 => {
                    return Ok(Some(format!("第 {page} 页失败，{error}")));
                }
                Err(error) => return Err(error),
            };
            if let Some(total) = total {
                incomplete |= expected.is_some_and(|n| n != total);
                expected.get_or_insert(total);
            }
            let before = seen.len();
            for row in batch {
                let Some(id) = record_id(row) else {
                    incomplete = true;
                    continue;
                };
                if !seen.insert(id) {
                    incomplete = true;
                    continue;
                }
                if !deleted(row) {
                    visit(id, row);
                }
            }
            read += batch.len() as u64;
            if expected.map_or(batch.len() < size, |n| read >= n) {
                incomplete |= expected.is_some_and(|n| read != n);
                return Ok(incomplete.then(|| "列表含重复或无效编号，或总数已变化".into()));
            }
            if seen.len() == before {
                return Ok(Some("分页提前结束或重复，数据可能缺失".into()));
            }
        }
        Ok(Some(format!("达到 {max_pages} 页读取上限")))
    }

    pub(crate) async fn scan(&self, kind: Kind, today: NaiveDate) -> Result<Scan, String> {
        let mut warnings = vec![];
        let mut direct = vec![];
        if kind == Kind::Task
            && let Some(body) = self.global_tasks().await?
        {
            let (items, complete) = self.direct_tasks(&body, today)?;
            if complete {
                return Ok(Scan {
                    source: "tasks",
                    items,
                    warnings,
                });
            }
            if !items.is_empty() || number(&body["total"]).is_some_and(|n| n > 0) {
                warnings.push("全局任务列表不完整，已按执行补查，覆盖范围可能不同".into());
            }
            direct = items;
        }
        let source = match kind {
            Kind::Task => "executions",
            Kind::Bug => "products",
        };
        let mut groups = vec![];
        let warning = self
            .pages(source, source, |id, row| {
                if kind == Kind::Task
                    && matches!(row["status"].as_str(), Some("closed" | "suspended"))
                {
                    return;
                }
                groups.push(Group {
                    id,
                    name: row["name"].as_str().map(|s| s.chars().take(256).collect()),
                });
            })
            .await;
        let warning = match warning {
            Ok(warning) => warning,
            Err(ReadError::Source(error)) if !direct.is_empty() => {
                warnings.push(format!("{source} {error}"));
                return Ok(Scan {
                    source: "tasks",
                    items: direct,
                    warnings,
                });
            }
            Err(error) => return Err(error.into()),
        };
        if let Some(warning) = warning {
            warnings.push(format!("{source} {warning}"));
        }
        if kind == Kind::Bug && groups.len() > 20 {
            warnings.push(format!("可见产品有 {} 个，仅查询前 20 个", groups.len()));
            groups.truncate(20);
        }
        let count = groups.len();
        let mut batches = stream::iter(groups)
            .map(|group| async move {
                let key = kind.collection();
                let path = format!("{source}/{}/{key}", group.id);
                let mut items = vec![];
                let mut invalid = false;
                let result = self
                    .pages(&path, key, |_, row| {
                        if self.mine(row) {
                            match self.item(kind, row, group.name.as_deref(), today) {
                                Some(item) => items.push(item),
                                None => invalid = true,
                            }
                        } else if kind == Kind::Task || !known_assignee(row) {
                            invalid = true;
                        }
                    })
                    .await;
                (path, items, invalid, result)
            })
            .buffer_unordered(self.concurrency());
        let mut items = vec![];
        let mut seen = HashSet::new();
        let mut failed = 0;
        while let Some((path, batch, invalid, result)) = batches.next().await {
            match result {
                Err(ReadError::Connection(error)) => return Err(error),
                Err(ReadError::Source(error)) => {
                    failed += 1;
                    warnings.push(format!("{path} {error}"));
                }
                Ok(Some(warning)) => warnings.push(format!("{path} {warning}")),
                Ok(None) => {}
            }
            if invalid {
                warnings.push(format!("{path} 已跳过字段不全或无法确认指派的记录"));
            }
            items.extend(batch.into_iter().filter(|i| seen.insert(i.id)));
        }
        let source = if direct.is_empty() {
            source
        } else {
            items.extend(direct.into_iter().filter(|i| seen.insert(i.id)));
            "tasks+executions"
        };
        if count > 0 && failed == count && items.is_empty() {
            return Err(format!(
                "全部 {count} 个来源读取失败，{}",
                warnings.last().unwrap()
            ));
        }
        Ok(Scan {
            source,
            items,
            warnings,
        })
    }
}
