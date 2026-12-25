//! 并发 HTTP 基准测试器（含 SSRF 私网拦截与 p50/p90/p95/p99 延迟分布统计）。

use std::collections::BTreeMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use reqwest::redirect::Policy;
use reqwest::{Client, Method};
use serde_json::{Value, json};
use tokio::sync::Semaphore;
use url::{Host, Url};
use zhuye_plugin_mcp::{is_blocked_hostname, is_restricted_ip};

use crate::config::QaConfig;

/// 压测单响应体最大排空字节数（16 MiB），防止恶意服务端以无限流耗尽内存。
const MAX_BENCH_BODY_BYTES: usize = 16 * 1024 * 1024;

pub async fn validate_target_url(
    raw: &str,
    allow_private: bool,
) -> Result<(Url, Vec<SocketAddr>), String> {
    let url = Url::parse(raw).map_err(|e| format!("无效 URL `{raw}`: {e}"))?;
    match url.scheme() {
        "http" | "https" => {}
        other => return Err(format!("仅支持 http/https 协议，不支持 `{other}`")),
    }
    if allow_private {
        return Ok((url, Vec::new()));
    }
    let host = url.host().ok_or_else(|| "URL 缺少主机名".to_string())?;
    match host {
        Host::Ipv4(ip) if is_restricted_ip(IpAddr::V4(ip)) => {
            return Err("安全策略默认禁止压测回环/私网 IP，请在插件设置开启 `allow_private_networks = true`".to_string());
        }
        Host::Ipv6(ip) if is_restricted_ip(IpAddr::V6(ip)) => {
            return Err("安全策略默认禁止压测回环/私网 IPv6，请在插件设置开启 `allow_private_networks = true`".to_string());
        }
        Host::Domain(domain) => {
            // 剥离 FQDN 尾点并走异步 DNS，避免阻塞 Tokio 工作线程及 `localhost.` 绕过。
            let clean_domain = domain.trim_end_matches('.');
            if is_blocked_hostname(clean_domain) {
                return Err("安全策略默认禁止压测 localhost/内网域名，请在插件设置开启 `allow_private_networks = true`".to_string());
            }
            let port = url.port_or_known_default().unwrap_or(80);
            let addrs: Vec<SocketAddr> = tokio::net::lookup_host((clean_domain, port))
                .await
                .map_err(|e| format!("DNS 解析 `{domain}` 失败（默认拒绝放行）: {e}"))?
                .collect();
            if addrs.is_empty() {
                return Err(format!("主机 `{domain}` 未解析到任何可用 IP"));
            }
            for sa in &addrs {
                if is_restricted_ip(sa.ip()) {
                    return Err(format!(
                        "域名 `{domain}` 解析到内网地址 {}，默认已拦截（可开启 allow_private_networks）",
                        sa.ip()
                    ));
                }
            }
            return Ok((url, addrs));
        }
        _ => {}
    }
    Ok((url, Vec::new()))
}

pub struct HttpBenchRequest {
    pub url: String,
    pub method: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
    pub total_requests: usize,
    pub concurrency: usize,
}

pub async fn run_http_benchmark(req: HttpBenchRequest, cfg: &QaConfig) -> Result<Value, String> {
    let (url, pinned_addrs) = validate_target_url(&req.url, cfg.allow_private_networks).await?;
    let method: Method = req
        .method
        .to_ascii_uppercase()
        .parse()
        .map_err(|_| format!("无效 HTTP 方法 `{}`", req.method))?;
    let total = req.total_requests.clamp(1, cfg.max_requests);
    let conc = req.concurrency.clamp(1, cfg.max_concurrency).min(total);

    let mut builder = Client::builder()
        .timeout(Duration::from_millis(cfg.timeout_ms))
        .redirect(Policy::none());
    if !pinned_addrs.is_empty()
        && let Some(domain) = url.host_str()
    {
        builder = builder.resolve_to_addrs(domain, &pinned_addrs);
    }
    let client = builder
        .build()
        .map_err(|e| format!("初始化 HTTP 客户端失败: {e}"))?;

    let sem = Arc::new(Semaphore::new(conc));
    let client = Arc::new(client);
    let headers = Arc::new(req.headers);
    let body = Arc::new(req.body);
    let url_str = Arc::new(url.to_string());

    let bench_start = Instant::now();
    let mut handles = Vec::with_capacity(total);

    for _ in 0..total {
        let permit_sem = Arc::clone(&sem);
        let c = Arc::clone(&client);
        let u = Arc::clone(&url_str);
        let m = method.clone();
        let hdrs = Arc::clone(&headers);
        let b = Arc::clone(&body);

        handles.push(tokio::spawn(async move {
            let Ok(_permit) = permit_sem.acquire_owned().await else {
                return (
                    0_u16,
                    0.0_f64,
                    0_usize,
                    Some("semaphore closed".to_string()),
                );
            };
            let t0 = Instant::now();
            let mut builder = c.request(m, u.as_str());
            for (k, v) in hdrs.iter() {
                builder = builder.header(k.as_str(), v.as_str());
            }
            if let Some(payload) = b.as_ref() {
                builder = builder.body(payload.clone());
            }
            match builder.send().await {
                Ok(mut resp) => {
                    let status = resp.status().as_u16();
                    let mut bytes_len = 0usize;
                    let mut read_err = None;
                    while let Ok(Some(chunk)) = resp.chunk().await {
                        bytes_len = bytes_len.saturating_add(chunk.len());
                        if bytes_len >= MAX_BENCH_BODY_BYTES {
                            bytes_len = MAX_BENCH_BODY_BYTES;
                            read_err = Some(format!(
                                "响应体超过压测单次上限 ({MAX_BENCH_BODY_BYTES} bytes)，已截断"
                            ));
                            break;
                        }
                    }
                    let ms = t0.elapsed().as_secs_f64() * 1000.0;
                    (status, ms, bytes_len, read_err)
                }
                Err(e) => {
                    let ms = t0.elapsed().as_secs_f64() * 1000.0;
                    (0_u16, ms, 0_usize, Some(e.to_string()))
                }
            }
        }));
    }

    let mut latencies_ms = Vec::with_capacity(total);
    let mut status_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut total_bytes: usize = 0;
    let mut error_samples: Vec<String> = Vec::new();
    let mut error_count: usize = 0;

    for h in handles {
        match h.await {
            Ok((status, ms, bytes, err)) => {
                latencies_ms.push(ms);
                total_bytes = total_bytes.saturating_add(bytes);
                if status > 0 {
                    *status_counts.entry(status.to_string()).or_insert(0) += 1;
                } else {
                    *status_counts.entry("error".to_string()).or_insert(0) += 1;
                    error_count += 1;
                }
                if let Some(msg) = err
                    && error_samples.len() < 5
                {
                    error_samples.push(msg);
                }
            }
            Err(e) => {
                error_count += 1;
                if error_samples.len() < 5 {
                    error_samples.push(format!("task join error: {e}"));
                }
            }
        }
    }

    let total_elapsed_secs = bench_start.elapsed().as_secs_f64().max(1e-6);
    latencies_ms.sort_by(|a, b| a.total_cmp(b));
    let sum_ms: f64 = latencies_ms.iter().sum();
    let mean_ms = if latencies_ms.is_empty() {
        0.0
    } else {
        sum_ms / latencies_ms.len() as f64
    };

    Ok(json!({
        "url": url_str.as_str(),
        "method": method.as_str(),
        "totalRequests": total,
        "concurrency": conc,
        "errorCount": error_count,
        "totalElapsedSecs": round2(total_elapsed_secs),
        "requestsPerSec": round2(total as f64 / total_elapsed_secs),
        "totalBytesReceived": total_bytes,
        "latencyMs": {
            "min": round2(latencies_ms.first().copied().unwrap_or(0.0)),
            "mean": round2(mean_ms),
            "p50": round2(percentile(&latencies_ms, 50.0)),
            "p90": round2(percentile(&latencies_ms, 90.0)),
            "p95": round2(percentile(&latencies_ms, 95.0)),
            "p99": round2(percentile(&latencies_ms, 99.0)),
            "max": round2(latencies_ms.last().copied().unwrap_or(0.0)),
        },
        "statusCounts": status_counts,
        "errorSamples": error_samples,
    }))
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = ((p / 100.0) * (sorted.len().saturating_sub(1) as f64)).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

fn round2(val: f64) -> f64 {
    (val * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use wiremock::matchers::method;
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    #[tokio::test]
    async fn blocks_localhost_by_default_and_benchmarks_when_enabled() {
        let blocked = validate_target_url("http://127.0.0.1:8080/health", false).await;
        assert!(blocked.is_err());

        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_string("ok"))
            .mount(&server)
            .await;

        let cfg = QaConfig {
            allow_private_networks: true,
            ..Default::default()
        };
        let res = run_http_benchmark(
            HttpBenchRequest {
                url: server.uri(),
                method: "GET".to_string(),
                headers: Vec::new(),
                body: None,
                total_requests: 10,
                concurrency: 3,
            },
            &cfg,
        )
        .await
        .expect("bench");

        assert_eq!(res["totalRequests"].as_u64(), Some(10));
        assert_eq!(res["errorCount"].as_u64(), Some(0));
        assert_eq!(res["statusCounts"]["200"].as_u64(), Some(10));
    }

    #[tokio::test]
    async fn fails_closed_on_dns_error_and_does_not_follow_redirects() {
        assert!(
            validate_target_url("http://nonexistent.invalid/test", false)
                .await
                .is_err()
        );
        assert!(
            validate_target_url("http://localhost./test", false)
                .await
                .is_err()
        );
        assert!(
            validate_target_url("http://240.0.0.1/test", false)
                .await
                .is_err()
        );

        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(
                ResponseTemplate::new(302).insert_header("Location", "http://127.0.0.1:9/secret"),
            )
            .mount(&server)
            .await;

        let cfg = QaConfig {
            allow_private_networks: true,
            ..Default::default()
        };
        let res = run_http_benchmark(
            HttpBenchRequest {
                url: server.uri(),
                method: "GET".to_string(),
                headers: Vec::new(),
                body: None,
                total_requests: 1,
                concurrency: 1,
            },
            &cfg,
        )
        .await
        .expect("bench 302");
        assert_eq!(res["statusCounts"]["302"].as_u64(), Some(1));
    }
}
