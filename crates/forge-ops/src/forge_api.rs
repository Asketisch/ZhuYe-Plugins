//! GitHub REST v3 与 GitLab REST v4 客户端封装。

use std::net::SocketAddr;
use std::time::Duration;

use reqwest::redirect::Policy;
use reqwest::{Client, header};
use serde_json::{Value, json};
use url::{Url, form_urlencoded};

use crate::config::ForgeConfig;

fn build_client(
    timeout_ms: u64,
    base_url: &str,
    pinned_addrs: &[SocketAddr],
) -> Result<Client, String> {
    let mut builder = Client::builder()
        .timeout(Duration::from_millis(timeout_ms))
        .redirect(Policy::none())
        .user_agent("zhuye-forge-ops/0.1.0");
    if !pinned_addrs.is_empty()
        && let Ok(parsed) = Url::parse(base_url)
        && let Some(domain) = parsed.host_str()
    {
        builder = builder.resolve_to_addrs(domain, pinned_addrs);
    }
    builder
        .build()
        .map_err(|e| format!("初始化 HTTP 客户端失败: {e}"))
}

async fn read_body_bounded(
    mut resp: reqwest::Response,
    max_bytes: usize,
    reject_overflow: bool,
) -> Result<String, String> {
    let mut buf = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("读取响应体失败: {e}"))?
    {
        if zhuye_plugin_mcp::append_body_chunk_bounded(
            &mut buf,
            &chunk,
            max_bytes,
            reject_overflow,
        )? {
            break;
        }
    }
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

async fn get_json(
    client: &Client,
    url: &str,
    bearer_token: Option<&str>,
    gitlab_token: Option<&str>,
    provider: &str,
) -> Result<Value, String> {
    let mut req = client.get(url).header(header::ACCEPT, "application/json");
    if let Some(tok) = bearer_token {
        req = req.bearer_auth(tok);
    }
    if let Some(gt) = gitlab_token {
        req = req.header("PRIVATE-TOKEN", gt);
    }
    let resp = req
        .send()
        .await
        .map_err(|e| format!("请求 `{url}` 失败: {e}"))?;
    let status = resp.status();
    if status.is_redirection() {
        return Err(format!(
            "安全限制：Forge API 返回重定向 HTTP {status}，已拒绝跟随以防访问令牌泄露"
        ));
    }
    let text = read_body_bounded(
        resp,
        zhuye_plugin_mcp::DEFAULT_MAX_HTTP_BODY_BYTES,
        status.is_success(),
    )
    .await?;
    if !status.is_success() {
        let preview: String = text.chars().take(400).collect();
        let auth_hint = if matches!(status.as_u16(), 401 | 403)
            && bearer_token.is_none()
            && gitlab_token.is_none()
        {
            let key = if provider == "gitlab" {
                "gitlab_token"
            } else {
                "github_token"
            };
            format!(
                "（提示：未检测到令牌；ZhuYe 宿主托管 MCP 默认清理环境变量，请在 [plugins.config.forge-ops] 配置 `{key}`）"
            )
        } else {
            String::new()
        };
        return Err(format!(
            "Forge API 返回 HTTP {status}: {preview}{auth_hint}"
        ));
    }
    serde_json::from_str(&text).map_err(|e| format!("解析 Forge JSON 失败: {e}"))
}

pub async fn list_prs(
    cfg: &ForgeConfig,
    provider: &str,
    repo: &str,
    state: &str,
    limit: usize,
) -> Result<Value, String> {
    let (base, addrs) = cfg.validate_api_base(provider).await?;
    let client = build_client(cfg.timeout_ms, &base, &addrs)?;
    let lim = limit.clamp(1, 100);
    if provider == "gitlab" {
        let encoded: String = form_urlencoded::byte_serialize(repo.as_bytes()).collect();
        let gl_state = match state {
            "open" | "opened" => "opened",
            "closed" => "closed",
            "merged" => "merged",
            _ => "all",
        };
        let url =
            format!("{base}/projects/{encoded}/merge_requests?state={gl_state}&per_page={lim}");
        let raw = get_json(
            &client,
            &url,
            None,
            cfg.effective_gitlab_token().as_deref(),
            provider,
        )
        .await?;
        let items: Vec<Value> = raw
            .as_array()
            .into_iter()
            .flatten()
            .map(|mr| {
                json!({
                    "number": mr["iid"],
                    "title": mr["title"],
                    "state": mr["state"],
                    "author": mr["author"]["username"],
                    "sourceBranch": mr["source_branch"],
                    "targetBranch": mr["target_branch"],
                    "draft": mr["draft"].as_bool().unwrap_or(false),
                    "url": mr["web_url"],
                })
            })
            .collect();
        return Ok(
            json!({ "provider": "gitlab", "repo": repo, "count": items.len(), "items": items }),
        );
    }

    let gh_state = match state {
        "closed" => "closed",
        "all" => "all",
        _ => "open",
    };
    let url = format!("{base}/repos/{repo}/pulls?state={gh_state}&per_page={lim}");
    let raw = get_json(
        &client,
        &url,
        cfg.effective_github_token().as_deref(),
        None,
        provider,
    )
    .await?;
    let items: Vec<Value> = raw
        .as_array()
        .into_iter()
        .flatten()
        .map(|pr| {
            json!({
                "number": pr["number"],
                "title": pr["title"],
                "state": pr["state"],
                "author": pr["user"]["login"],
                "headBranch": pr["head"]["ref"],
                "baseBranch": pr["base"]["ref"],
                "draft": pr["draft"].as_bool().unwrap_or(false),
                "url": pr["html_url"],
            })
        })
        .collect();
    Ok(json!({ "provider": "github", "repo": repo, "count": items.len(), "items": items }))
}

pub async fn inspect_pr(
    cfg: &ForgeConfig,
    provider: &str,
    repo: &str,
    number: u64,
) -> Result<Value, String> {
    let (base, addrs) = cfg.validate_api_base(provider).await?;
    let client = build_client(cfg.timeout_ms, &base, &addrs)?;
    if provider == "gitlab" {
        let encoded: String = form_urlencoded::byte_serialize(repo.as_bytes()).collect();
        let tok = cfg.effective_gitlab_token();
        let mr = get_json(
            &client,
            &format!("{base}/projects/{encoded}/merge_requests/{number}"),
            None,
            tok.as_deref(),
            provider,
        )
        .await?;
        let changes = get_json(
            &client,
            &format!("{base}/projects/{encoded}/merge_requests/{number}/changes"),
            None,
            tok.as_deref(),
            provider,
        )
        .await
        .unwrap_or_else(|_| json!({}));
        let files: Vec<Value> = changes["changes"]
            .as_array()
            .into_iter()
            .flatten()
            .take(100)
            .map(|c| {
                json!({
                    "path": c["new_path"],
                    "newFile": c["new_file"],
                    "deletedFile": c["deleted_file"],
                })
            })
            .collect();
        return Ok(json!({
            "provider": "gitlab",
            "repo": repo,
            "number": number,
            "title": mr["title"],
            "state": mr["state"],
            "author": mr["author"]["username"],
            "description": mr["description"],
            "url": mr["web_url"],
            "changedFiles": files,
        }));
    }

    let tok = cfg.effective_github_token();
    let pr = get_json(
        &client,
        &format!("{base}/repos/{repo}/pulls/{number}"),
        tok.as_deref(),
        None,
        provider,
    )
    .await?;
    let files_raw = get_json(
        &client,
        &format!("{base}/repos/{repo}/pulls/{number}/files?per_page=100"),
        tok.as_deref(),
        None,
        provider,
    )
    .await
    .unwrap_or_else(|_| json!([]));
    let files: Vec<Value> = files_raw
        .as_array()
        .into_iter()
        .flatten()
        .map(|f| {
            json!({
                "filename": f["filename"],
                "status": f["status"],
                "additions": f["additions"],
                "deletions": f["deletions"],
            })
        })
        .collect();
    Ok(json!({
        "provider": "github",
        "repo": repo,
        "number": number,
        "title": pr["title"],
        "state": pr["state"],
        "author": pr["user"]["login"],
        "mergeable": pr["mergeable"],
        "additions": pr["additions"],
        "deletions": pr["deletions"],
        "changedFilesCount": pr["changed_files"],
        "body": pr["body"],
        "url": pr["html_url"],
        "files": files,
    }))
}

pub async fn list_issues(
    cfg: &ForgeConfig,
    provider: &str,
    repo: &str,
    state: &str,
    labels: Option<&str>,
    limit: usize,
) -> Result<Value, String> {
    let (base, addrs) = cfg.validate_api_base(provider).await?;
    let client = build_client(cfg.timeout_ms, &base, &addrs)?;
    let lim = limit.clamp(1, 100);
    if provider == "gitlab" {
        let encoded: String = form_urlencoded::byte_serialize(repo.as_bytes()).collect();
        let gl_state = if state == "closed" {
            "closed"
        } else {
            "opened"
        };
        let mut url = format!("{base}/projects/{encoded}/issues?state={gl_state}&per_page={lim}");
        if let Some(l) = labels.filter(|s| !s.trim().is_empty()) {
            let enc_l: String = form_urlencoded::byte_serialize(l.as_bytes()).collect();
            url.push_str(&format!("&labels={enc_l}"));
        }
        let raw = get_json(
            &client,
            &url,
            None,
            cfg.effective_gitlab_token().as_deref(),
            provider,
        )
        .await?;
        let items: Vec<Value> = raw
            .as_array()
            .into_iter()
            .flatten()
            .map(|iss| {
                json!({
                    "number": iss["iid"],
                    "title": iss["title"],
                    "state": iss["state"],
                    "author": iss["author"]["username"],
                    "labels": iss["labels"],
                    "url": iss["web_url"],
                })
            })
            .collect();
        return Ok(
            json!({ "provider": "gitlab", "repo": repo, "count": items.len(), "items": items }),
        );
    }

    let gh_state = match state {
        "closed" => "closed",
        "all" => "all",
        _ => "open",
    };
    let mut url = format!("{base}/repos/{repo}/issues?state={gh_state}&per_page={lim}");
    if let Some(l) = labels.filter(|s| !s.trim().is_empty()) {
        let enc_l: String = form_urlencoded::byte_serialize(l.as_bytes()).collect();
        url.push_str(&format!("&labels={enc_l}"));
    }
    let raw = get_json(
        &client,
        &url,
        cfg.effective_github_token().as_deref(),
        None,
        provider,
    )
    .await?;
    let items: Vec<Value> = raw
        .as_array()
        .into_iter()
        .flatten()
        .filter(|i| i.get("pull_request").is_none())
        .map(|iss| {
            let label_names: Vec<&str> = iss["labels"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|l| l["name"].as_str())
                .collect();
            json!({
                "number": iss["number"],
                "title": iss["title"],
                "state": iss["state"],
                "author": iss["user"]["login"],
                "labels": label_names,
                "url": iss["html_url"],
            })
        })
        .collect();
    Ok(json!({ "provider": "github", "repo": repo, "count": items.len(), "items": items }))
}

pub async fn list_ci_runs(
    cfg: &ForgeConfig,
    provider: &str,
    repo: &str,
    branch: Option<&str>,
    limit: usize,
) -> Result<Value, String> {
    let (base, addrs) = cfg.validate_api_base(provider).await?;
    let client = build_client(cfg.timeout_ms, &base, &addrs)?;
    let lim = limit.clamp(1, 50);
    if provider == "gitlab" {
        let encoded: String = form_urlencoded::byte_serialize(repo.as_bytes()).collect();
        let mut url = format!("{base}/projects/{encoded}/pipelines?per_page={lim}");
        if let Some(b) = branch.filter(|s| !s.trim().is_empty()) {
            let enc_b: String = form_urlencoded::byte_serialize(b.as_bytes()).collect();
            url.push_str(&format!("&ref={enc_b}"));
        }
        let raw = get_json(
            &client,
            &url,
            None,
            cfg.effective_gitlab_token().as_deref(),
            provider,
        )
        .await?;
        let runs: Vec<Value> = raw
            .as_array()
            .into_iter()
            .flatten()
            .map(|p| {
                json!({
                    "id": p["id"],
                    "status": p["status"],
                    "branch": p["ref"],
                    "createdAt": p["created_at"],
                    "url": p["web_url"],
                })
            })
            .collect();
        return Ok(
            json!({ "provider": "gitlab", "repo": repo, "count": runs.len(), "runs": runs }),
        );
    }

    let mut url = format!("{base}/repos/{repo}/actions/runs?per_page={lim}");
    if let Some(b) = branch.filter(|s| !s.trim().is_empty()) {
        let enc_b: String = form_urlencoded::byte_serialize(b.as_bytes()).collect();
        url.push_str(&format!("&branch={enc_b}"));
    }
    let raw = get_json(
        &client,
        &url,
        cfg.effective_github_token().as_deref(),
        None,
        provider,
    )
    .await?;
    let runs: Vec<Value> = raw["workflow_runs"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|r| {
            json!({
                "id": r["id"],
                "name": r["name"],
                "status": r["status"],
                "conclusion": r["conclusion"],
                "branch": r["head_branch"],
                "event": r["event"],
                "createdAt": r["created_at"],
                "url": r["html_url"],
            })
        })
        .collect();
    Ok(json!({ "provider": "github", "repo": repo, "count": runs.len(), "runs": runs }))
}

#[cfg(test)]
mod tests {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    #[tokio::test]
    async fn rejects_custom_api_base_without_opt_in_and_rejects_redirects() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/repos/demo/app/pulls"))
            .respond_with(
                ResponseTemplate::new(302).insert_header("Location", "http://127.0.0.1:9/leak"),
            )
            .mount(&server)
            .await;

        let default_cfg = ForgeConfig {
            github_api_base: server.uri(),
            ..Default::default()
        };
        let err = list_prs(&default_cfg, "github", "demo/app", "open", 5)
            .await
            .unwrap_err();
        assert!(err.contains("allow_custom_api_base"), "{err}");

        let http_err = ForgeConfig {
            github_api_base: "http://ghe.example.com/api/v3".to_string(),
            allow_custom_api_base: true,
            ..Default::default()
        }
        .validate_api_base("github")
        .await
        .unwrap_err();
        assert!(http_err.contains("https"), "{http_err}");

        let opt_in = ForgeConfig {
            github_api_base: server.uri(),
            allow_custom_api_base: true,
            allow_private_networks: true,
            github_token: "tok_secret".to_string(),
            ..Default::default()
        };
        let redir_err = list_prs(&opt_in, "github", "demo/app", "open", 5)
            .await
            .unwrap_err();
        assert!(redir_err.contains("重定向"), "{redir_err}");
    }

    #[tokio::test]
    async fn lists_github_prs_and_ci_runs_against_mock() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/repos/demo/app/pulls"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([
                {
                    "number": 42,
                    "title": "feat: add bench",
                    "state": "open",
                    "user": { "login": "alice" },
                    "head": { "ref": "feat/bench" },
                    "base": { "ref": "main" },
                    "draft": false,
                    "html_url": "https://github.com/demo/app/pull/42"
                }
            ])))
            .mount(&server)
            .await;

        Mock::given(method("GET"))
            .and(path("/repos/demo/app/actions/runs"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "workflow_runs": [
                    {
                        "id": 99,
                        "name": "CI",
                        "status": "completed",
                        "conclusion": "success",
                        "head_branch": "main",
                        "event": "push",
                        "created_at": "2026-12-01T00:00:00Z",
                        "html_url": "https://github.com/demo/app/actions/runs/99"
                    }
                ]
            })))
            .mount(&server)
            .await;

        let cfg = ForgeConfig {
            github_api_base: server.uri(),
            allow_custom_api_base: true,
            allow_private_networks: true,
            ..Default::default()
        };
        let prs = list_prs(&cfg, "github", "demo/app", "open", 10)
            .await
            .expect("prs");
        assert_eq!(prs["items"][0]["number"].as_u64(), Some(42));

        let runs = list_ci_runs(&cfg, "github", "demo/app", Some("main"), 5)
            .await
            .expect("runs");
        assert_eq!(runs["runs"][0]["conclusion"].as_str(), Some("success"));
    }
}
