//! GitHub REST v3 与 GitLab REST v4 客户端封装。

use std::time::Duration;

use reqwest::{Client, header};
use serde_json::{Value, json};
use url::form_urlencoded;

use crate::config::ForgeConfig;

fn build_client(timeout_ms: u64) -> Result<Client, String> {
    Client::builder()
        .timeout(Duration::from_millis(timeout_ms))
        .user_agent("zhuye-forge-ops/0.1.0")
        .build()
        .map_err(|e| format!("初始化 HTTP 客户端失败: {e}"))
}

async fn get_json(
    client: &Client,
    url: &str,
    bearer_token: Option<&str>,
    gitlab_token: Option<&str>,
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
    let text = resp
        .text()
        .await
        .map_err(|e| format!("读取响应体失败: {e}"))?;
    if !status.is_success() {
        let preview: String = text.chars().take(400).collect();
        return Err(format!("Forge API 返回 HTTP {status}: {preview}"));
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
    let client = build_client(cfg.timeout_ms)?;
    let lim = limit.clamp(1, 100);
    if provider == "gitlab" {
        let encoded: String = form_urlencoded::byte_serialize(repo.as_bytes()).collect();
        let base = cfg.gitlab_api_base.trim_end_matches('/');
        let gl_state = match state {
            "open" | "opened" => "opened",
            "closed" => "closed",
            "merged" => "merged",
            _ => "all",
        };
        let url =
            format!("{base}/projects/{encoded}/merge_requests?state={gl_state}&per_page={lim}");
        let raw = get_json(&client, &url, None, cfg.effective_gitlab_token().as_deref()).await?;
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

    let base = cfg.github_api_base.trim_end_matches('/');
    let gh_state = match state {
        "closed" => "closed",
        "all" => "all",
        _ => "open",
    };
    let url = format!("{base}/repos/{repo}/pulls?state={gh_state}&per_page={lim}");
    let raw = get_json(&client, &url, cfg.effective_github_token().as_deref(), None).await?;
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
    let client = build_client(cfg.timeout_ms)?;
    if provider == "gitlab" {
        let encoded: String = form_urlencoded::byte_serialize(repo.as_bytes()).collect();
        let base = cfg.gitlab_api_base.trim_end_matches('/');
        let tok = cfg.effective_gitlab_token();
        let mr = get_json(
            &client,
            &format!("{base}/projects/{encoded}/merge_requests/{number}"),
            None,
            tok.as_deref(),
        )
        .await?;
        let changes = get_json(
            &client,
            &format!("{base}/projects/{encoded}/merge_requests/{number}/changes"),
            None,
            tok.as_deref(),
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

    let base = cfg.github_api_base.trim_end_matches('/');
    let tok = cfg.effective_github_token();
    let pr = get_json(
        &client,
        &format!("{base}/repos/{repo}/pulls/{number}"),
        tok.as_deref(),
        None,
    )
    .await?;
    let files_raw = get_json(
        &client,
        &format!("{base}/repos/{repo}/pulls/{number}/files?per_page=100"),
        tok.as_deref(),
        None,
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
    let client = build_client(cfg.timeout_ms)?;
    let lim = limit.clamp(1, 100);
    if provider == "gitlab" {
        let encoded: String = form_urlencoded::byte_serialize(repo.as_bytes()).collect();
        let base = cfg.gitlab_api_base.trim_end_matches('/');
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
        let raw = get_json(&client, &url, None, cfg.effective_gitlab_token().as_deref()).await?;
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

    let base = cfg.github_api_base.trim_end_matches('/');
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
    let raw = get_json(&client, &url, cfg.effective_github_token().as_deref(), None).await?;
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
    let client = build_client(cfg.timeout_ms)?;
    let lim = limit.clamp(1, 50);
    if provider == "gitlab" {
        let encoded: String = form_urlencoded::byte_serialize(repo.as_bytes()).collect();
        let base = cfg.gitlab_api_base.trim_end_matches('/');
        let mut url = format!("{base}/projects/{encoded}/pipelines?per_page={lim}");
        if let Some(b) = branch.filter(|s| !s.trim().is_empty()) {
            let enc_b: String = form_urlencoded::byte_serialize(b.as_bytes()).collect();
            url.push_str(&format!("&ref={enc_b}"));
        }
        let raw = get_json(&client, &url, None, cfg.effective_gitlab_token().as_deref()).await?;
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

    let base = cfg.github_api_base.trim_end_matches('/');
    let mut url = format!("{base}/repos/{repo}/actions/runs?per_page={lim}");
    if let Some(b) = branch.filter(|s| !s.trim().is_empty()) {
        let enc_b: String = form_urlencoded::byte_serialize(b.as_bytes()).collect();
        url.push_str(&format!("&branch={enc_b}"));
    }
    let raw = get_json(&client, &url, cfg.effective_github_token().as_deref(), None).await?;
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
