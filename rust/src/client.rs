use std::time::Duration;

use reqwest::{Client, RequestBuilder, StatusCode, Url, header::HeaderValue, redirect};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::Mutex;

use crate::report::Snapshots;

// Authentication errors and redirects affect the connection as a whole.
// A single inaccessible product or execution can be reported as a partial read.
#[derive(Clone)]
pub(crate) enum ReadError {
    Connection(String),
    Source(String),
}

impl From<ReadError> for String {
    fn from(error: ReadError) -> Self {
        match error {
            ReadError::Connection(message) | ReadError::Source(message) => message,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Config {
    base_url: String,
    account: String,
    password: String,
    url_mode: Option<String>,
    timeout_ms: Option<u64>,
    concurrency: Option<usize>,
}

pub struct Zentao {
    config: Config,
    pub(crate) http: Client,
    pub(crate) actions: crate::actions::Actions,
    token: Mutex<Option<HeaderValue>>,
    pub(crate) snapshots: Mutex<Snapshots>,
}

impl Zentao {
    pub fn new(mut config: Config) -> Result<Self, String> {
        config.account = config.account.trim().to_owned();
        if config.account.is_empty() || config.password.is_empty() {
            return Err("请先在挂件设置中保存禅道账号和密码".into());
        }
        let invalid_url = "请配置 HTTP 或 HTTPS 禅道部署根地址，不能包含凭据、查询参数或片段";
        let url = Url::parse(config.base_url.trim()).map_err(|_| invalid_url)?;
        if !matches!(url.scheme(), "https" | "http")
            || url.host_str().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(invalid_url.into());
        }
        config.base_url = url.as_str().trim_end_matches('/').to_owned();
        let http = Client::builder()
            .redirect(redirect::Policy::none())
            .retry(reqwest::retry::never())
            .timeout(Duration::from_millis(
                config.timeout_ms.unwrap_or(15_000).clamp(3_000, 60_000),
            ))
            .build()
            .map_err(|_| "初始化禅道 HTTP 客户端失败")?;
        Ok(Self {
            config,
            http,
            token: Mutex::new(None),
            snapshots: Mutex::default(),
            actions: Default::default(),
        })
    }

    pub fn base_url(&self) -> &str {
        &self.config.base_url
    }

    pub async fn test_connection(&self) -> Result<(), String> {
        let result = self.get("executions", &[("recPerPage", "1")]).await?;
        if result["executions"].is_array() || result["data"].is_array() {
            Ok(())
        } else {
            Err("禅道执行列表格式错误".into())
        }
    }

    pub fn account(&self) -> &str {
        &self.config.account
    }

    pub(crate) fn concurrency(&self) -> usize {
        self.config.concurrency.unwrap_or(8).clamp(1, 16)
    }

    pub(crate) fn link(&self, kind: &str, id: u64) -> String {
        let base = &self.config.base_url;
        if self.config.url_mode.as_deref() == Some("path") {
            format!("{base}/{kind}-view-{id}.html")
        } else {
            format!("{base}/index.php?m={kind}&f=view&id={id}")
        }
    }

    // Never forward server bodies, request URLs or reqwest errors to the model.
    async fn request(request: RequestBuilder) -> Result<(StatusCode, Vec<u8>), ReadError> {
        let mut response = request
            .header("Accept", "application/json")
            .send()
            .await
            .map_err(|_| ReadError::Source("禅道连接失败或超时".into()))?;
        let status = response.status();
        if status.is_redirection() {
            return Err(ReadError::Connection(
                "已阻止重定向，请配置禅道最终部署地址".into(),
            ));
        }
        let mut body = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| ReadError::Source("禅道响应读取失败".into()))?
        {
            if body.len() + chunk.len() > 8 * 1024 * 1024 {
                return Err(ReadError::Source("单次禅道响应超过 8 MiB".into()));
            }
            body.extend_from_slice(&chunk);
        }
        Ok((status, body))
    }

    // Concurrent execution/product queries share one login, including after token expiry.
    pub(crate) async fn token(&self, expired: Option<&HeaderValue>) -> Result<HeaderValue, String> {
        let mut cached = self.token.lock().await;
        if let Some(token) = cached.as_ref()
            && Some(token) != expired
        {
            return Ok(token.clone());
        }
        *cached = None;
        let login = self
            .http
            .post(format!("{}/api.php/v1/tokens", self.config.base_url))
            .json(&json!({"account": self.account(), "password": self.config.password}));
        let (status, body) = Self::request(login).await?;
        if !matches!(status, StatusCode::OK | StatusCode::CREATED) {
            return Err(format!("禅道认证失败 (HTTP {})", status.as_u16()));
        }
        let data: Value = serde_json::from_slice(&body).map_err(|_| "禅道认证响应格式错误")?;
        let mut token = data["token"]
            .as_str()
            .or_else(|| data["data"]["token"].as_str())
            .filter(|s| !s.trim().is_empty())
            .and_then(|s| HeaderValue::from_str(s).ok())
            .ok_or("禅道认证未返回有效 Token")?;
        token.set_sensitive(true);
        *cached = Some(token.clone());
        Ok(token)
    }

    async fn read(
        &self,
        path: &str,
        query: &[(&str, &str)],
    ) -> Result<(StatusCode, Vec<u8>), ReadError> {
        let url = format!("{}/api.php/v1/{path}", self.config.base_url);
        let mut token = self.token(None).await.map_err(ReadError::Connection)?;
        let mut refreshed = false;
        loop {
            let request = self
                .http
                .get(&url)
                .query(query)
                .header("Token", token.clone());
            let (status, body) = Self::request(request).await?;
            // Some deployments return the HTML login page with status 200.
            let html = body.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'<');
            if status != StatusCode::UNAUTHORIZED && !(status.is_success() && html) {
                return Ok((status, body));
            }
            if refreshed {
                return Err(ReadError::Connection("禅道登录已失效，请检查配置".into()));
            }
            token = self
                .token(Some(&token))
                .await
                .map_err(ReadError::Connection)?;
            refreshed = true;
        }
    }

    fn decode((status, body): (StatusCode, Vec<u8>)) -> Result<Value, String> {
        if !matches!(status, StatusCode::OK | StatusCode::CREATED) {
            return Err(format!("禅道读取失败 (HTTP {})", status.as_u16()));
        }
        let data: Value = serde_json::from_slice(&body).map_err(|_| "禅道返回了无效 JSON")?;
        if matches!(data["status"].as_str(), Some("fail" | "error")) {
            return Err("禅道报告查询失败".into());
        }
        Ok(data)
    }

    pub(crate) async fn get(&self, path: &str, query: &[(&str, &str)]) -> Result<Value, ReadError> {
        Self::decode(self.read(path, query).await?).map_err(ReadError::Source)
    }

    pub(crate) async fn global_tasks(&self) -> Result<Option<Value>, String> {
        let query = [("recPerPage", "100"), ("assignedTo", self.account())];
        match self.read("tasks", &query).await? {
            (StatusCode::FORBIDDEN | StatusCode::NOT_FOUND | StatusCode::METHOD_NOT_ALLOWED, _) => {
                Ok(None)
            }
            response => Self::decode(response).map(Some),
        }
    }
}
