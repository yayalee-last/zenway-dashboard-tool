use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;

use super::*;

const ATTACHMENT: &str = "Content-Disposition: attachment; filename=ignored.exe\r\n";

fn response(status: u16, headers: &str, body: impl AsRef<[u8]>) -> Vec<u8> {
    let mut bytes =
        format!("HTTP/1.1 {status} Test\r\nConnection: close\r\n{headers}\r\n").into_bytes();
    bytes.extend_from_slice(body.as_ref());
    bytes
}

fn data(row: Value) -> Vec<u8> {
    response(200, "", row.to_string())
}

struct Server {
    base: String,
    requests: Arc<Mutex<Vec<String>>>,
}

impl Server {
    async fn local(reply: impl Fn(&str, usize) -> Vec<u8> + Send + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/zentao", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::<String>::new()));
        let log = requests.clone();
        tokio::spawn(async move {
            let mut login_count = 0;
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut reader = BufReader::new(&mut socket);
                let mut header = String::new();
                while !header.ends_with("\r\n\r\n") {
                    if reader.read_line(&mut header).await.unwrap() == 0 {
                        break;
                    }
                }
                let Some(target) = header.split_whitespace().nth(1) else {
                    continue;
                };
                let path = target.strip_prefix("/zentao/api.php/v1/").unwrap_or(target);
                let count = {
                    let mut log = log.lock().unwrap();
                    log.push(path.to_owned());
                    log.iter().filter(|seen| *seen == path).count()
                };
                let headers = header.to_ascii_lowercase();
                let body = if path == "tokens" {
                    let length = headers
                        .lines()
                        .find_map(|line| line.strip_prefix("content-length: "))
                        .unwrap()
                        .parse()
                        .unwrap();
                    reader.read_exact(&mut vec![0; length]).await.unwrap();
                    login_count += 1;
                    data(json!({"token":format!("fixture-{login_count}")}))
                } else if (1..=login_count)
                    .any(|i| headers.contains(&format!("\r\ntoken: fixture-{i}\r\n")))
                {
                    reply(path, count)
                } else {
                    response(401, "", "")
                };
                // A rejected oversized or redirected response can close early.
                let _ = socket.write_all(&body).await;
            }
        });
        Self { base, requests }
    }

    fn client(&self, account: &str) -> Zentao {
        Zentao::new(serde_json::from_value(json!({
            "baseUrl": self.base, "account": account, "password": "test-only", "timeoutMs": 3000,
        })).unwrap()).unwrap()
    }

    fn count(&self, path: &str) -> usize {
        self.requests
            .lock()
            .unwrap()
            .iter()
            .filter(|seen| *seen == path)
            .count()
    }
}

#[tokio::test]
async fn reference_tasks_preserve_visible_children_and_read_only_context() {
    let server = Server::local(|_, _| data(json!({
        "id":"7", "name":"参考任务", "status":"done", "parent":"5", "parentName":"父任务",
        "assignedTo":{"account":"other", "realname":"同事"},
        "estimate":"13", "left":"2.5", "consumed":10.5, "openedBy":"author",
        "children":{"12":{"name":"参考", "status":"closed", "assignedTo":{"realname":"未知账号"}},
                    "9":{"id":9, "name":"我的", "assignedTo":" Me ", "assignedToRealName":"本人", "left":"2"}},
        "files":{"82":{"id":"82", "title":"需求.pdf", "pathname":"private-path"}},
    }))).await;
    let client = server.client("me");
    let task = client.desktop_detail(Kind::Task, 7).await.unwrap();
    assert_eq!(task["assignedTo"], "other");
    assert_eq!(task["assignedRealname"], "同事");
    assert_eq!(task["readOnly"], true);
    assert_eq!(task["canAssign"], true);
    assert_eq!(task["left"], 2.5);
    assert_eq!(task["parentUrl"], client.link("task", 5));
    assert_eq!(task["isParent"], 1);
    assert_eq!(task["childrenState"], "supplied");
    assert_eq!(task["childrenTotal"], 2);
    assert_eq!(task["othersCount"], 1);
    assert_eq!(task["children"][0]["isMine"], true);
    assert_eq!(task["children"][0]["realname"], "本人");
    assert_eq!(task["children"][1]["id"], 12);
    assert_eq!(task["children"][1]["readOnly"], true);
    assert_eq!(task["files"], json!([{"id":82,"name":"需求.pdf"}]));
    assert!(client.detail(Kind::Task, 7).await.is_err());
    assert!(client.desktop_detail(Kind::Task, 6).await.is_err());
    assert!(client.desktop_detail(Kind::Task, 0).await.is_err());
    assert_eq!(server.count("tasks/0"), 0);
    assert_eq!(server.count("tasks/9"), 0);
    for (children, state, total) in [
        (json!(null), "unavailable", Value::Null),
        (json!([]), "supplied", json!(0)),
        (json!([{"id":"9"},{"id":9},null]), "partial", Value::Null),
    ] {
        let task = client.task_fields(&json!({"children": children}), false);
        assert_eq!(task["childrenState"], state);
        assert_eq!(task["childrenTotal"], total);
    }
}

#[tokio::test]
async fn bug_history_and_steps_use_only_sanitized_html_and_verified_images() {
    let server = Server::local(|path, _| match path {
        "bugs/8" => data(json!({
            "id":8,"title":"复现", "status":"resolved", "severity":"2", "assignedTo":"dev",
            "resolvedBuild":{"title":"v3"}, "files":[{"id":9,"title":"a.txt"}],
            "steps":concat!(
                r#"<p style="background:url(bad)" onclick=bad>正常<script>bad()</script>"#,
                r#"<img src="index.php?m=file&amp;f=read&amp;fileID=9" onerror=bad srcset="bad">"#,
                r#"<img src="//example.invalid/file-read-10.png"><img src="data:image/svg+xml,bad">"#,
                r#"<img src="file-read-11.png"><img src="file-read-12.png"><img src="file-read-13.png">"#,
                r#"<a href="task-view-4.html">内部</a><a href="https://example.org/">外部</a>"#,
                r#"<a href="java&#x73;cript:bad">危险</a><a href="file:///bad">本地</a></p>"#
            ),
            "actions":[{"action":"opened"},{"action":"mentioned"},{"action":"resolved",
              "actor":{"realname":"张三"},"desc":"2026-03-20 01:02:03, <b>变更</b> &amp; 核对",
              "comment":"<iframe src='bad'></iframe><img src='/file-read-9.png'><b>说明</b>"}],
        })),
        "files/9" => response(200, "", b"\x89PNG\r\n\x1a\nverified"),
        "files/11" => response(200, "Content-Type: image/png\r\n", "<svg onload=bad>"),
        "files/12" => response(200, "Content-Length: 4194305\r\n", b"GIF89a"),
        "files/13" => response(302, "Location: /forbidden\r\n", ""),
        _ => response(404, "", ""),
    }).await;
    let client = server.client("dev");
    let bug = client.desktop_detail(Kind::Bug, 8).await.unwrap();
    assert_eq!(bug["resolvedBuild"], "v3");
    assert_eq!(bug["writeStateKnown"], true);
    assert_eq!(bug["severity"], 2);
    let steps = bug["steps"].as_str().unwrap();
    assert!(
        steps.contains(&format!("{}/task-view-4.html", server.base)),
        "{steps}"
    );
    assert!(steps.contains("https://example.org/"));
    assert_eq!(steps.matches("src=\"data:image/png;base64,").count(), 1);
    assert_eq!(steps.matches("在浏览器查看图片").count(), 3);
    for dangerous in [
        "bad",
        "script:",
        "file:",
        "svg",
        "example.invalid",
        "onerror",
        "srcset",
        "style=",
    ] {
        assert!(!steps.contains(dangerous), "{steps}");
    }
    assert_eq!(bug["history"].as_array().unwrap().len(), 2);
    let newest = &bug["history"][0];
    assert_eq!(newest["actor"], "张三");
    assert_eq!(newest["text"], "变更 & 核对");
    let comment = newest["comment"].as_str().unwrap();
    assert!(comment.contains("data:image/png;base64,") && !comment.contains("iframe"));
    assert_eq!(server.count("files/9"), 1);
    assert_eq!(server.count("files/10"), 0);
    assert_eq!(server.count("/forbidden"), 0);
}

#[tokio::test]
async fn comment_files_are_scoped_to_visible_history_and_rechecked_before_cache_use() {
    let server = Server::local(|path, count| match path {
        "tasks/7" if count > 2 => data(json!({"id":7, "actions":[]})),
        "tasks/7" => data(json!({"id":7, "actions":{
            "1":{"action":"commented", "files":[{"id":4,"title":"clip.mp4","size":5},
                {"id":5,"title":"deleted.txt","deleted":"1"}, {"title":"missing.txt"}]},
            "2":{"action":"mentioned", "files":[{"id":6,"title":"hidden.txt"}]}
        }})),
        "files/4" => response(200, ATTACHMENT, "hello"),
        _ => response(404, "", ""),
    })
    .await;
    let client = server.client("dev");
    let task = client.desktop_detail(Kind::Task, 7).await.unwrap();
    assert_eq!(task["files"], json!([]));
    assert_eq!(
        task["history"][0]["files"],
        json!([{"id":4,"name":"clip.mp4"}])
    );
    assert_eq!(server.count("files/4"), 0);
    let cache = tempfile::tempdir().unwrap();
    let open = || client.attachment(Kind::Task, 7, 4, cache.path());
    assert_eq!(open().await.unwrap().file_name().unwrap(), "clip.mp4");
    assert!(open().await.is_err());
    assert_eq!(server.count("files/4"), 1);
}

#[tokio::test]
async fn cache_is_scoped_and_validated_before_every_open() {
    let server = Server::local(|path, count| match path {
        "tasks/7" if count == 6 => response(403, "", "sensitive"),
        "tasks/7" if count == 7 => data(json!({"id":7,"files":[]})),
        "tasks/7" => data(
            json!({"id":7,"files":{"4":{"id":4,"title":"..\\..\\报告.txt",
            "extension":"txt", "size":"5", "addedDate": if count >= 5 { "v2" } else { "v1" },
            "pathname":"../../ignore", "url":"https://example.invalid/ignore"}}}),
        ),
        "files/4" if count == 1 => response(401, "", ""),
        "files/4" => response(200, ATTACHMENT, "hello"),
        _ => response(404, "", ""),
    })
    .await;
    let client = server.client("dev");
    let cache = tempfile::tempdir().unwrap();
    let open = || client.attachment(Kind::Task, 7, 4, cache.path());
    let (a, b) = tokio::time::timeout(Duration::from_secs(8), async {
        tokio::join!(open(), open())
    })
    .await
    .unwrap();
    let path = a.unwrap();
    assert_eq!(path, b.unwrap());
    let relative = path.strip_prefix(cache.path()).unwrap();
    assert_eq!(relative.components().count(), 2);
    assert_eq!(path.extension().unwrap(), "txt");
    assert_eq!(std::fs::read(&path).unwrap(), b"hello");
    assert_eq!(server.count("files/4"), 2);
    assert_eq!(server.count("tokens"), 2);
    let restarted = server.client("dev");
    let cached = restarted.attachment(Kind::Task, 7, 4, cache.path()).await;
    assert_eq!(cached.unwrap(), path);
    assert_eq!(server.count("files/4"), 2);
    std::fs::write(&path, "x").unwrap();
    assert_eq!(open().await.unwrap(), path);
    assert_eq!(std::fs::read(&path).unwrap(), b"hello");
    let next = open().await.unwrap();
    assert_ne!(path, next);
    assert!(!open().await.unwrap_err().contains("sensitive"));
    assert!(open().await.is_err());
    assert_eq!(server.count("files/4"), 4);
    let other = server.client("other");
    let isolated = other.attachment(Kind::Task, 7, 4, cache.path()).await;
    assert_ne!(isolated.unwrap(), next);
}

#[tokio::test]
async fn invalid_or_interrupted_files_never_become_cache_hits() {
    let server = Server::local(|path, count| match path {
        "bugs/7" => data(json!({"id":7,"files":[{"id":4,"title":"CON.txt","size":5}]})),
        "files/4" => match count {
            1 => response(302, "Location: /forbidden\r\n", ""),
            2 => response(200, "Content-Type: text/html\r\n", "login"),
            3 => response(200, ATTACHMENT, "MZbad"),
            4 => response(200, ATTACHMENT, "abcd"),
            5 => response(200, &format!("{ATTACHMENT}Content-Length: 5\r\n"), "ab"),
            _ => response(200, ATTACHMENT, "hello"),
        },
        _ => response(403, "", ""),
    })
    .await;
    let cache = tempfile::tempdir().unwrap();
    let client = server.client("dev");
    let open = || client.attachment(Kind::Bug, 7, 4, cache.path());
    for _ in 0..5 {
        assert!(open().await.is_err());
        for sub in cache.path().read_dir().unwrap() {
            assert_eq!(sub.unwrap().path().read_dir().unwrap().count(), 0);
        }
    }
    assert_eq!(open().await.unwrap().file_name().unwrap(), "_CON.txt");
    assert_eq!(server.count("/forbidden"), 0);
    assert_eq!(server.count("files/4"), 6);
}

#[tokio::test]
async fn dangerous_names_and_unverified_membership_stop_before_download() {
    let server = Server::local(|_, count| {
        if count == 9 {
            return data(json!({"id":7, "files":{"4":{"title":"missing-id.txt"}}}));
        }
        let title = [
            "a.exe. ", "a.LnK", "a.url", "x.cmd", "x.js", "a.msi", "a.hta", "a.ps1",
        ][count - 1];
        data(json!({"id":7, "files":[{"id":4, "title":title, "extension":"txt"}]}))
    })
    .await;
    let cache = tempfile::tempdir().unwrap();
    let client = server.client("dev");
    for _ in 0..8 {
        let result = client.attachment(Kind::Task, 7, 4, cache.path()).await;
        assert!(result.unwrap_err().contains("安全"));
    }
    for file_id in [4, 0] {
        let result = client
            .attachment(Kind::Task, 7, file_id, cache.path())
            .await;
        assert!(result.is_err());
    }
    assert_eq!(server.count("tasks/7"), 9);
    assert_eq!(server.count("files/4"), 0);
    assert_eq!(cache.path().read_dir().unwrap().count(), 0);
}

#[tokio::test]
async fn streaming_image_limits_do_not_truncate_an_explicit_attachment() {
    const SIZE: usize = 4 * 1024 * 1024 + 1;
    let server = Server::local(|path, _| match path {
        "tasks/7" => data(json!({
            "id":7, "status":"unexpected", "assignedTo":"dev",
            "desc":format!("{}<img src='file-read-5.png'>", "<img src='file-read-4.png'>".repeat(12)),
            "files":[{"id":4,"title":"截图.png", "size":SIZE}],
        })),
        "files/4" => {
            let mut bytes = vec![0; SIZE];
            bytes[..8].copy_from_slice(b"\x89PNG\r\n\x1a\n");
            response(200, "Content-Disposition: attachment; filename=截图.png\r\n", bytes)
        }
        _ => response(404, "", ""),
    })
    .await;
    let cache = tempfile::tempdir().unwrap();
    let client = server.client("dev");
    let task = client.desktop_detail(Kind::Task, 7).await.unwrap();
    assert_eq!(task["writeStateKnown"], false);
    assert_eq!(task["readOnly"], true);
    assert_eq!(task["canAssign"], false);
    assert!(!text(&task["desc"]).contains("data:image"));
    assert!(text(&task["desc"]).contains("图片数量超过上限"));
    assert_eq!(server.count("files/4"), 1);
    assert_eq!(server.count("files/5"), 0);
    let path = client
        .attachment(Kind::Task, 7, 4, cache.path())
        .await
        .unwrap();
    assert_eq!(path.metadata().unwrap().len(), SIZE as u64);
    assert_eq!(server.count("files/4"), 2);
}
