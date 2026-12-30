//! Sidecar 全量 `SidecarRequest` RPC 分发器（Tailscale P2P / HTTP 服务 / SSH / 终端代理）。

use zhuye_remote_ipc::{
    DEFAULT_DAEMON_PORT, RemoteConnectedSessionDto, RemoteHost, SidecarRequest, SidecarResponse,
    parse_tailscale_peer_key,
};

use crate::p2p::{self, P2pManager};
use crate::runtime_state::SidecarState;
use crate::server::{self, WsRelayHub};
use crate::ssh::{self, SshManager};

/// 运行期核心句柄打包（供 IPC 循环与分发共享）。
#[derive(Clone)]
pub struct RuntimeContext {
    pub state: SidecarState,
    pub p2p: P2pManager,
    pub ssh: SshManager,
    pub hub: WsRelayHub,
}

impl RuntimeContext {
    pub fn new(state: SidecarState) -> Self {
        Self {
            state,
            p2p: P2pManager::new(),
            ssh: SshManager::new(),
            hub: WsRelayHub::new(),
        }
    }
}

/// 分发来自桌面宿主的单条 RPC 请求并返回强类型响应。
pub async fn handle_request(
    ctx: RuntimeContext,
    req: SidecarRequest,
) -> Result<SidecarResponse, String> {
    match req {
        SidecarRequest::TailscaleDetect => Ok(SidecarResponse::TailscaleStatus(Box::new(
            crate::tailscale::detect().await,
        ))),
        SidecarRequest::TailscaleDaemonCommand => Ok(SidecarResponse::String(
            crate::tailscale::daemon_command_preview().await,
        )),
        SidecarRequest::DiscoverMesh {
            extra_manual_targets,
        } => {
            let snap = p2p::mesh::discover_mesh(
                &ctx.state,
                &ctx.p2p,
                server::running_port(&ctx.state),
                &extra_manual_targets,
            )
            .await;
            Ok(SidecarResponse::MeshDiscovery(Box::new(snap)))
        }
        SidecarRequest::ProbeManualPeer {
            target,
            port_override,
        } => {
            let peer =
                p2p::mesh::probe_manual_peer(&ctx.state, &ctx.p2p, &target, port_override).await?;
            Ok(SidecarResponse::DiscoveredPeer(Box::new(peer)))
        }
        SidecarRequest::BrowsePeerDirs { endpoint, path } => {
            let listing = p2p::client::browse_dirs(&endpoint, path.as_deref()).await?;
            Ok(SidecarResponse::DirListing(listing))
        }
        SidecarRequest::ListPeerSessions {
            endpoint,
            workspace,
            limit,
            offset,
        } => {
            let list =
                p2p::client::list_sessions(&endpoint, workspace.as_deref(), limit, offset).await?;
            Ok(SidecarResponse::PeerSessions(list))
        }
        SidecarRequest::ListPeerLiveSessions { endpoint } => {
            let list = p2p::client::list_live_sessions(&endpoint).await?;
            Ok(SidecarResponse::LiveSessions(list))
        }
        SidecarRequest::FetchPeerSessionSnapshot {
            endpoint,
            sid,
            workspace,
        } => {
            let snap =
                p2p::client::fetch_session_snapshot(&endpoint, &sid, workspace.as_deref()).await?;
            Ok(SidecarResponse::Json(snap))
        }
        SidecarRequest::PeerResumeSession {
            op_id,
            endpoint,
            cwd,
            sid,
            unhide: _,
        } => {
            let connected_sid = p2p::ws_client::connect_or_resume_ws(
                &ctx.state,
                &ctx.p2p,
                &endpoint,
                &cwd,
                sid.as_deref(),
                op_id.as_deref(),
            )
            .await?;
            let (host_name, actual_cwd, event_model, meta, running) = {
                let mut g = ctx.p2p.inner_lock().await;
                let h = g.sessions.get(&connected_sid);
                let host_name = h.map_or_else(
                    || zhuye_remote_ipc::tailscale_peer_key(&endpoint.node_id),
                    |item| item.peer_key.clone(),
                );
                let actual_cwd = h.map_or_else(|| cwd.clone(), |item| item.current_cwd());
                let ev_model = h.map(|item| item.model.clone()).unwrap_or_default();
                let meta = g
                    .rollout_cache
                    .get(&connected_sid)
                    .map(|recs| ssh::sessions::summarize_rollout(recs));
                let running = g
                    .session_running_cache
                    .remove(&connected_sid)
                    .unwrap_or(false);
                (host_name, actual_cwd, ev_model, meta, running)
            };
            Ok(SidecarResponse::ConnectedSession(
                RemoteConnectedSessionDto {
                    sid: connected_sid,
                    host_name,
                    cwd: actual_cwd,
                    model: if !event_model.is_empty() {
                        event_model
                    } else {
                        meta.as_ref()
                            .and_then(|m| m.model.clone())
                            .unwrap_or_default()
                    },
                    started_at_rfc3339: meta
                        .as_ref()
                        .and_then(|m| m.started_at.map(|t| t.to_rfc3339())),
                    message_count: meta.as_ref().map_or(0, |m| m.message_count),
                    title: meta.and_then(|m| m.title),
                    running,
                },
            ))
        }
        SidecarRequest::ResolvePeerEndpoint { host_key } => Ok(SidecarResponse::OptionalEndpoint(
            ctx.p2p.resolve_endpoint(&ctx.state, &host_key).await,
        )),
        SidecarRequest::RegisterPeerEndpoint { endpoint } => {
            let key = ctx.p2p.register_endpoint(&ctx.state, endpoint).await;
            Ok(SidecarResponse::String(key))
        }
        SidecarRequest::StatusServerStart { port } => {
            let cfg = ctx.state.config();
            let p = port.unwrap_or(if cfg.port == 0 {
                DEFAULT_DAEMON_PORT
            } else {
                cfg.port
            });
            let bound = server::start_global(ctx.state.clone(), ctx.hub.clone(), p).await?;
            Ok(SidecarResponse::OptionalU16(Some(bound)))
        }
        SidecarRequest::StatusServerStop => {
            server::stop_global(&ctx.state).await;
            Ok(SidecarResponse::Unit)
        }
        SidecarRequest::StatusServerState => Ok(SidecarResponse::OptionalU16(
            server::running_port(&ctx.state),
        )),

        // ── SSH 管理 ──
        SidecarRequest::SshListHosts => {
            Ok(SidecarResponse::Hosts(ssh::hosts::load_hosts(&ctx.state)))
        }
        SidecarRequest::SshSaveHost {
            entry,
            password,
            preserve_existing_secret,
        } => {
            let list =
                ssh::hosts::save_host_full(&ctx.state, entry, password, preserve_existing_secret)
                    .await?;
            Ok(SidecarResponse::Hosts(list))
        }
        SidecarRequest::SshRemoveHost { name } => {
            let list = ssh::hosts::remove_host(&ctx.state, &name).await?;
            Ok(SidecarResponse::Hosts(list))
        }
        SidecarRequest::SshInspectHostKey {
            host_name,
            host,
            port,
            ssh_bin,
        } => {
            let valid_host = ssh::transport::validate_ssh_target(&host)?.to_string();
            let saved = host_name
                .as_deref()
                .and_then(|n| ssh::hosts::find_host(&ctx.state, n).ok());
            let entry = RemoteHost {
                name: host_name.unwrap_or_else(|| "probe".into()),
                host: valid_host,
                port: port.or(saved.as_ref().map(|h| h.port)).unwrap_or(22),
                ssh_bin: ssh_bin
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .or_else(|| saved.and_then(|h| h.ssh_bin)),
                ..Default::default()
            };
            let out = ssh::known_hosts::inspect_host_key(&entry).await?;
            Ok(SidecarResponse::HostKeyCheck(out))
        }
        SidecarRequest::SshTrustHostKey {
            host,
            port,
            raw_lines,
        } => {
            let valid_host = ssh::transport::validate_ssh_target(&host)?.to_string();
            let entry = RemoteHost {
                host: valid_host,
                port: port.unwrap_or(22),
                ..Default::default()
            };
            let kh = ssh::known_hosts::trust_host_key_lines(&entry, &raw_lines)?;
            Ok(SidecarResponse::String(kh))
        }
        SidecarRequest::SshTestHost {
            host_name,
            host,
            port,
            user,
            password,
        } => {
            let valid_host = ssh::transport::validate_ssh_target(&host)?.to_string();
            let valid_user = match user.filter(|u| !u.trim().is_empty()) {
                Some(u) => Some(ssh::transport::validate_ssh_user(&u)?.to_string()),
                None => None,
            };
            let saved = host_name
                .as_deref()
                .and_then(|n| ssh::hosts::find_host(&ctx.state, n).ok());
            let effective_pw =
                match password.filter(|s| !s.trim_end_matches(['\r', '\n']).is_empty()) {
                    Some(p) => Some(p),
                    None => match saved.as_ref() {
                        Some(s) => ssh::hosts::resolve_password(&ctx.state, s, None).await,
                        None => None,
                    },
                };
            let entry = RemoteHost {
                name: host_name.unwrap_or_else(|| "probe".into()),
                host: valid_host,
                port: port.unwrap_or(22),
                user: valid_user,
                has_password: effective_pw.is_some(),
                sync_local_models: saved.as_ref().is_none_or(|h| h.sync_local_models),
                default_cwd: saved.as_ref().and_then(|h| h.default_cwd.clone()),
                ssh_bin: saved.as_ref().and_then(|h| h.ssh_bin.clone()),
                auto_upgrade_cli: saved.as_ref().is_none_or(|h| h.auto_upgrade_cli),
                bootstrap_strategy: saved
                    .as_ref()
                    .map(|h| h.bootstrap_strategy)
                    .unwrap_or_default(),
            };
            let ver = ssh::connect_flow::probe_host_with_password(&entry, effective_pw.as_deref())
                .await?;
            Ok(SidecarResponse::String(ver))
        }
        SidecarRequest::SshBrowseDirs {
            host_name,
            path,
            password,
        } => {
            let list =
                ssh::browse::browse_remote_dirs(&ctx.state, &host_name, path, password).await?;
            Ok(SidecarResponse::DirListing(list))
        }
        SidecarRequest::SshUpdateDefaultCwd { host_name, cwd } => {
            ssh::hosts::update_default_cwd(&ctx.state, &host_name, &cwd)?;
            Ok(SidecarResponse::Unit)
        }
        SidecarRequest::SshBootstrap {
            op_id,
            host_name,
            password,
        } => {
            let entry = ssh::hosts::find_host(&ctx.state, &host_name)?;
            let pw = ssh::hosts::resolve_password(&ctx.state, &entry, password).await;
            let ver = ssh::bootstrap::run_with_progress(
                &ctx.state,
                &entry,
                pw.as_deref(),
                op_id.as_deref(),
            )
            .await?;
            Ok(SidecarResponse::String(ver))
        }
        SidecarRequest::SshConnect {
            op_id,
            host_name,
            cwd,
            password,
            resume_sid,
        } => {
            let entry = ssh::hosts::find_host(&ctx.state, &host_name)?;
            let pw = ssh::hosts::resolve_password(&ctx.state, &entry, password).await;
            let dto = ssh::connect_flow::connect_or_resume(
                &ctx.state,
                &ctx.ssh,
                &entry,
                &cwd,
                pw.as_deref(),
                resume_sid.as_deref(),
                op_id.as_deref(),
            )
            .await?;
            Ok(SidecarResponse::ConnectedSession(dto))
        }
        SidecarRequest::SshListHistory {
            host_name,
            password,
        } => {
            let entry = ssh::hosts::find_host(&ctx.state, &host_name)?;
            let pw = ssh::hosts::resolve_password(&ctx.state, &entry, password).await;
            let kh = ssh::known_hosts::ensure_host_trusted_for_cli(&entry).await?;
            let list =
                ssh::sessions::fetch_remote_history_sessions(&entry, pw.as_deref(), kh, 25).await?;
            Ok(SidecarResponse::HistorySessions(list))
        }

        // ── 统一远端会话控制 ──
        SidecarRequest::RemoteListSessions => {
            let mut list = ctx.p2p.active_sessions().await;
            list.extend(ctx.ssh.active_sessions().await);
            Ok(SidecarResponse::RemoteSessions(list))
        }
        SidecarRequest::RemoteIsSession { sid } => {
            let found = ctx.p2p.inner_lock().await.sessions.contains_key(&sid)
                || ctx.ssh.inner_lock().await.sessions.contains_key(&sid);
            Ok(SidecarResponse::Bool(found))
        }
        SidecarRequest::RemoteSubmit { sid, submission } => {
            let ts_opt = ctx.p2p.inner_lock().await.sessions.get(&sid).cloned();
            if let Some(h) = ts_opt {
                h.send_submission(*submission)?;
                return Ok(SidecarResponse::Unit);
            }
            ssh::connect_flow::submit_to_session(&ctx.ssh, &sid, *submission).await?;
            Ok(SidecarResponse::Unit)
        }
        SidecarRequest::RemoteSwitchCwd { sid, new_cwd } => {
            let clean = new_cwd.trim_matches(['\r', '\n', '\0']).to_string();
            if clean.trim().is_empty() {
                return Err("远端目标路径不能为空".to_string());
            }
            if let Some(h) = ctx.p2p.inner_lock().await.sessions.get(&sid).cloned() {
                *h.cwd.lock() = clean.clone();
                return Ok(SidecarResponse::TargetMeta {
                    transport: "tailscale".into(),
                    host_display: h.peer_key.clone(),
                    cwd: clean,
                });
            }
            if let Some(h) = ctx.ssh.inner_lock().await.sessions.get(&sid).cloned() {
                *h.cwd.lock() = clean.clone();
                return Ok(SidecarResponse::TargetMeta {
                    transport: "ssh".into(),
                    host_display: h.host.clone(),
                    cwd: clean,
                });
            }
            Err(format!("远程会话不存在: {sid}"))
        }
        SidecarRequest::RemoteDisconnect { sid } => {
            let ts_opt = {
                let mut g = ctx.p2p.inner_lock().await;
                g.rollout_cache.remove(&sid);
                g.session_running_cache.remove(&sid);
                g.sessions.remove(&sid)
            };
            if let Some(h) = ts_opt {
                let _ = h.send_submission(zhuye_protocol::Submission::with_id(
                    "ts-disconnect",
                    zhuye_protocol::Op::Shutdown,
                ));
                h.cancel.cancel();
                return Ok(SidecarResponse::Unit);
            }
            ssh::connect_flow::disconnect(&ctx.ssh, &sid).await?;
            Ok(SidecarResponse::Unit)
        }
        SidecarRequest::RemoteTakeReplay { sid } => {
            let ts_cached = {
                let mut g = ctx.p2p.inner_lock().await;
                let cached = g.rollout_cache.remove(&sid);
                let ep = g.sessions.get(&sid).map(|h| h.endpoint.clone());
                (cached, ep)
            };
            match ts_cached {
                (Some(recs), _) => return Ok(SidecarResponse::RolloutRecords(recs)),
                (None, Some(ep)) => {
                    let recs = p2p::client::replay_records(&ep, &sid)
                        .await
                        .unwrap_or_default();
                    return Ok(SidecarResponse::RolloutRecords(recs));
                }
                (None, None) => {}
            }
            let recs = ssh::connect_flow::take_or_fetch_records(&ctx.state, &ctx.ssh, &sid)
                .await
                .unwrap_or_default();
            Ok(SidecarResponse::RolloutRecords(recs))
        }
        SidecarRequest::RemoteGetTargetMeta { host_key, cwd } => {
            if parse_tailscale_peer_key(&host_key).is_some() {
                let host_display = ctx
                    .p2p
                    .resolve_endpoint(&ctx.state, &host_key)
                    .await
                    .map(|ep| ep.display_name)
                    .unwrap_or(host_key);
                Ok(SidecarResponse::TargetMeta {
                    transport: "tailscale".into(),
                    host_display,
                    cwd,
                })
            } else {
                Ok(SidecarResponse::TargetMeta {
                    transport: "ssh".into(),
                    host_display: host_key,
                    cwd,
                })
            }
        }

        // ── 透明工作区数据代理 ──
        other => crate::dispatch_io::handle_io_request(ctx, other).await,
    }
}
