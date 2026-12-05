use super::types::*;
use crate::config::{resolve_grok_binary, AgentMode, AppConfig};
use anyhow::{anyhow, Context, Result};
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::{mpsc, oneshot};

/// JSON-RPC ACP client that wraps `grok agent stdio`.
pub struct AcpClient {
    inner: Arc<ClientInner>,
}

pub(crate) struct PromptResult {
    pub stop: String,
    pub usage: Option<crate::usage::Tokens>,
    pub models: Vec<(String, crate::usage::Tokens)>,
    pub model: Option<String>,
}

struct ClientInner {
    next_id: AtomicU64,
    /// Async mutex so concurrent writers (UI cancel + fs response) never race
    /// on `take()` of ChildStdin (that used to return "stdin closed" mid-tool).
    stdin: tokio::sync::Mutex<Option<ChildStdin>>,
    pending: Mutex<HashMap<u64, oneshot::Sender<Result<Value>>>>,
    event_tx: mpsc::UnboundedSender<AgentEvent>,
    alive: AtomicBool,
    /// Guard against double AgentExited (stdout EOF + wait).
    exited_notified: AtomicBool,
    session_id: Mutex<Option<String>>,
    /// Serializes session/new, session/load, mode changes, and prompt startup.
    /// Without this, a fast sidebar switch can load one session while a prompt
    /// is being sent to another.
    session_gate: tokio::sync::Mutex<()>,
    child_id: Mutex<Option<u32>>,
    /// Handshake metadata is published only after the owning app connection
    /// generation installs this client. Emitting Connected inside start()
    /// allowed stale concurrent reconnects to mark the wrong process ready.
    agent_info: Mutex<Option<(String, String)>>,
    /// Confirmed permissions of the bound session, separate from the next preference.
    bound_mode: Mutex<Option<AgentMode>>,
    preferred_mode: Mutex<AgentMode>,
    cancel_requested: AtomicBool,
    /// True while a session/prompt RPC is outstanding. Concurrent prompts corrupt turns.
    prompt_inflight: AtomicBool,
    loading_history: AtomicBool,
}

fn new_session_params(cwd: &str, mode: AgentMode, rules: Option<&str>) -> Value {
    let mut meta = mode.session_permission_meta();
    if let Some(rules) = rules {
        // Grok appends these rules to the native system prompt for this session.
        meta["rules"] = json!(rules);
    }
    json!({ "cwd": cwd, "mcpServers": [], "_meta": meta })
}

impl AcpClient {
    /// Spawn `grok agent … stdio` and run the I/O loop.
    pub async fn start(
        config: &AppConfig,
        event_tx: mpsc::UnboundedSender<AgentEvent>,
    ) -> Result<Self> {
        Self::start_with_provider(config, event_tx, None).await
    }

    pub(crate) async fn start_with_provider(
        config: &AppConfig,
        event_tx: mpsc::UnboundedSender<AgentEvent>,
        provider: Option<crate::providers::Runtime>,
    ) -> Result<Self> {
        let binary = resolve_grok_binary(&config.grok_path)?;
        let _ = event_tx.send(AgentEvent::Log {
            message: format!("启动 agent: {}", binary.display()),
        });

        let mut args: Vec<String> = vec!["agent".into()];
        if provider.is_some() {
            args.push("--no-leader".into());
        }
        if !config.model.trim().is_empty() {
            args.push("--model".into());
            args.push(config.model.trim().into());
        }
        let backend = provider.as_ref().map(|runtime| runtime.backend);
        let reasoning = crate::models_cache::Reasoning::for_model(&config.model, backend);
        let effort = reasoning.effective(config);
        if let Some(effort) = effort {
            args.push("--reasoning-effort".into());
            args.push(effort.into());
        }
        let initial_mode = config.agent_mode();
        if initial_mode.always_approves() {
            args.push("--always-approve".into());
        }
        for a in &config.extra_agent_args {
            args.push(a.clone());
        }
        args.push("stdio".into());
        let _ = event_tx.send(AgentEvent::Log {
            message: format!(
                "agent args: model={} effort={} mode={}",
                config.model,
                effort.unwrap_or("auto"),
                initial_mode.id()
            ),
        });

        let mut cmd = Command::from(crate::spawn_util::command(&binary));
        let authenticate_cli_account = provider.is_none();
        if let Some(provider) = provider {
            provider.apply(&mut cmd);
        }
        cmd.args(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        let mut child = cmd
            .spawn()
            .with_context(|| format!("spawn {}", binary.display()))?;

        let stdin = child.stdin.take().context("agent stdin")?;
        let stdout = child.stdout.take().context("agent stdout")?;
        let stderr = child.stderr.take().context("agent stderr")?;
        let pid = child.id();

        let inner = Arc::new(ClientInner {
            next_id: AtomicU64::new(1),
            stdin: tokio::sync::Mutex::new(Some(stdin)),
            pending: Mutex::new(HashMap::new()),
            event_tx: event_tx.clone(),
            alive: AtomicBool::new(true),
            exited_notified: AtomicBool::new(false),
            session_id: Mutex::new(None),
            session_gate: tokio::sync::Mutex::new(()),
            child_id: Mutex::new(pid),
            agent_info: Mutex::new(None),
            bound_mode: Mutex::new(None),
            preferred_mode: Mutex::new(initial_mode),
            cancel_requested: AtomicBool::new(false),
            prompt_inflight: AtomicBool::new(false),
            loading_history: AtomicBool::new(false),
        });

        // stdout reader — do NOT emit AgentExited here (wait_child owns that),
        // otherwise reconnect races fire two exits and the UI may drop the new client.
        {
            let inner = inner.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(stdout).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    if line.trim().is_empty() {
                        continue;
                    }
                    if let Err(e) = inner.handle_line(&line).await {
                        tracing::debug!("handle line error: {e} | {line}");
                    }
                }
                inner.alive.store(false, Ordering::SeqCst);
            });
        }

        // stderr → log
        {
            let tx = event_tx.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    if line.trim().is_empty() {
                        continue;
                    }
                    tracing::info!("grok stderr: {line}");
                    let _ = tx.send(AgentEvent::Log {
                        message: format!("[cli] {line}"),
                    });
                }
            });
        }

        // wait child — single AgentExited notification with pid
        {
            let inner = inner.clone();
            let child_pid = pid;
            tokio::spawn(async move {
                let code = wait_child(child).await;
                inner.alive.store(false, Ordering::SeqCst);
                if !inner.exited_notified.swap(true, Ordering::SeqCst) {
                    let _ = inner.event_tx.send(AgentEvent::AgentExited {
                        code,
                        pid: child_pid,
                    });
                }
            });
        }

        let client = Self { inner };
        // Only initialize — do NOT session/new here. Creating a session on every
        // connect spams empty ~/.grok/sessions entries. Session is created lazily
        // only when the user sends the first prompt.
        if let Err(error) = client.initialize(authenticate_cli_account).await {
            client.shutdown().await;
            return Err(error);
        }
        Ok(client)
    }

    pub fn is_alive(&self) -> bool {
        self.inner.alive.load(Ordering::SeqCst)
    }

    pub fn child_pid(&self) -> Option<u32> {
        *self.inner.child_id.lock()
    }

    pub fn agent_info(&self) -> (String, String) {
        self.inner
            .agent_info
            .lock()
            .clone()
            .unwrap_or_else(|| ("grok".into(), String::new()))
    }

    pub fn session_id(&self) -> Option<String> {
        self.inner.session_id.lock().clone()
    }

    /// Drop the in-memory session id so the next prompt/new creates a fresh one.
    pub fn clear_session(&self) {
        *self.inner.session_id.lock() = None;
        *self.inner.bound_mode.lock() = None;
    }

    async fn initialize(&self, authenticate_cli_account: bool) -> Result<()> {
        let params = json!({
            "protocolVersion": 1,
            // Advertise only what we implement — claiming terminal without handlers
            // freezes the agent waiting for createTerminal responses.
            "clientCapabilities": {
                "fs": { "readTextFile": true, "writeTextFile": true },
                "terminal": false
            },
            "clientInfo": {
                "name": "grok-app",
                "title": "Grok GUI",
                "version": env!("CARGO_PKG_VERSION")
            }
        });
        let result = self.request("initialize", params).await?;
        let (agent_name, agent_version) = parse_agent_identity(&result);
        *self.inner.agent_info.lock() = Some((agent_name, agent_version.clone()));

        let image = result
            .pointer("/agentCapabilities/promptCapabilities/image")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let _ = self.inner.event_tx.send(AgentEvent::AgentCapabilities {
            image,
            agent_version: agent_version.clone(),
        });
        if !image {
            let _ = self.inner.event_tx.send(AgentEvent::Log {
                message: "CLI reports promptCapabilities.image=false; image blocks may still work via path attach".into(),
            });
        }

        // API providers authenticate with their own key. For the Grok account,
        // explicitly authenticate so the CLI can load subscription metadata.
        if let Some(method_id) =
            authenticate_cli_account.then(|| preferred_auth_method_id(&result)).flatten()
        {
            match self
                .request("authenticate", json!({ "methodId": method_id }))
                .await
            {
                Ok(auth) => {
                    if let Some(email) = auth.pointer("/_meta/email").and_then(|v| v.as_str()) {
                        let _ = self.inner.event_tx.send(AgentEvent::Log {
                            message: format!("authenticated as {email}"),
                        });
                    } else {
                        let _ = self.inner.event_tx.send(AgentEvent::Log {
                            message: format!("authenticate ok ({method_id})"),
                        });
                    }
                }
                Err(e) => {
                    let _ = self.inner.event_tx.send(AgentEvent::Log {
                        message: format!("authenticate skipped: {e:#}"),
                    });
                }
            }
        }

        // Note: do not send `notifications/initialized` — CLI 1.0 logs
        // "Method not found" for empty-params variants. Auth is via authenticate
        // or ~/.grok/auth.json.
        Ok(())
    }

    pub async fn new_session(&self, cwd: &str) -> Result<String> {
        let _session_guard = self.inner.session_gate.lock().await;
        self.new_session_unlocked(cwd, None).await
    }

    async fn new_session_unlocked(&self, cwd: &str, rules: Option<&str>) -> Result<String> {
        let mode = *self.inner.preferred_mode.lock();
        let params = new_session_params(cwd, mode, rules);
        let result = self.request("session/new", params).await?;
        let session_id = result
            .get("sessionId")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("session/new missing sessionId: {result}"))?
            .to_string();
        *self.inner.bound_mode.lock() = None;
        *self.inner.session_id.lock() = Some(session_id.clone());
        if let Some(ev) = models_update_from_session_models(result.get("models")) {
            let _ = self.inner.event_tx.send(ev);
        }
        let _ = self.inner.event_tx.send(AgentEvent::SessionCreated {
            session_id: session_id.clone(),
            rules: rules.map(str::to_owned),
        });
        self.apply_bound_mode(&session_id, mode).await?;
        Ok(session_id)
    }

    /// Resume a session stored under ~/.grok/sessions (ACP `session/load`).
    pub async fn load_session(&self, session_id: &str, cwd: &str) -> Result<String> {
        let _session_guard = self.inner.session_gate.lock().await;
        self.load_session_unlocked(session_id, cwd).await
    }

    async fn load_session_unlocked(&self, session_id: &str, cwd: &str) -> Result<String> {
        let mode = *self.inner.preferred_mode.lock();
        self.request_session_load(session_id, cwd, mode).await?;
        *self.inner.bound_mode.lock() = None;
        *self.inner.session_id.lock() = Some(session_id.to_owned());
        let _ = self.inner.event_tx.send(AgentEvent::SessionLoaded {
            session_id: session_id.to_owned(),
        });
        self.apply_bound_mode(session_id, mode).await?;
        Ok(session_id.to_owned())
    }

    async fn request_session_load(&self, session_id: &str, cwd: &str, mode: AgentMode) -> Result<()> {
        let params = json!({
            "sessionId": session_id,
            "cwd": cwd,
            "mcpServers": [],
            "_meta": mode.session_permission_meta(),
        });
        self.inner.loading_history.store(true, Ordering::SeqCst);
        let result = self.request("session/load", params).await;
        self.inner.loading_history.store(false, Ordering::SeqCst);
        let result = result?;
        let loaded = result
            .get("sessionId")
            .and_then(|v| v.as_str())
            .unwrap_or(session_id);
        if loaded != session_id {
            self.clear_session();
            return Err(anyhow!(
                "session binding mismatch: expected {session_id}, loaded {loaded}"
            ));
        }
        Ok(())
    }

    pub fn set_preferred_mode(&self, mode: AgentMode) {
        *self.inner.preferred_mode.lock() = mode;
    }

    /// Apply the selected Grok session mode without restarting the agent.
    pub async fn set_mode(&self, mode: AgentMode, session_id: &str, cwd: &str) -> Result<()> {
        let _session_guard = self.inner.session_gate.lock().await;
        if self.session_id().as_deref() != Some(session_id) || *self.inner.preferred_mode.lock() != mode {
            return Ok(());
        }
        self.update_bound_mode(session_id, cwd, mode).await
    }

    async fn update_bound_mode(&self, session_id: &str, cwd: &str, mode: AgentMode) -> Result<()> {
        let previous = *self.inner.bound_mode.lock();
        if previous == Some(mode) {
            return Ok(());
        }
        *self.inner.bound_mode.lock() = None;
        if matches!(mode, AgentMode::Auto | AgentMode::AlwaysApprove)
            && matches!(previous, None | Some(AgentMode::Plan))
        {
            // Leave plan mode before applying the session's permission flags.
            self.request_execution_mode(session_id, AgentMode::Normal.id()).await?;
        }
        self.request_session_load(session_id, cwd, mode).await?;
        self.apply_bound_mode(session_id, mode).await
    }

    async fn request_execution_mode(&self, session_id: &str, mode_id: &str) -> Result<()> {
        self.request(
            "session/set_mode",
            json!({
                "sessionId": session_id,
                "modeId": mode_id
            }),
        )
        .await?;
        Ok(())
    }

    async fn apply_bound_mode(&self, session_id: &str, mode: AgentMode) -> Result<()> {
        // Grok accepts only default and plan as mode IDs. Auto and always-approve
        // are already carried by session/new or session/load above.
        if matches!(mode, AgentMode::Normal | AgentMode::Plan) {
            self.request_execution_mode(session_id, mode.id()).await?;
        }
        *self.inner.bound_mode.lock() = Some(mode);
        let _ = self.inner.event_tx.send(AgentEvent::ModeChanged {
            session_id: Some(session_id.to_string()),
            mode_id: mode.id().to_string(),
        });
        Ok(())
    }

    /// Send a user prompt; streams arrive as AgentEvents; resolves when turn ends.
    pub async fn prompt(&self, text: &str, cwd: &str) -> Result<String> {
        self.prompt_text(text, cwd).await
    }

    /// Send multimodal prompt blocks (text / image per ACP ContentBlock).
    /// `target_session_id` is a hard routing contract:
    /// - `Some(id)` loads that exact existing session before sending.
    /// - `None` always creates a fresh session.
    ///
    /// This intentionally never falls back from an existing target to
    /// `session/new`; doing so caused messages to silently jump into a new chat
    /// after reconnects or fast sidebar switches.
    /// `history_bootstrap` is optional host-only context (not shown in UI).
    pub fn is_prompt_inflight(&self) -> bool {
        self.inner.prompt_inflight.load(Ordering::SeqCst)
    }

    pub async fn prompt_blocks(
        &self,
        blocks: Vec<Value>,
        cwd: &str,
        history_bootstrap: Option<String>,
        target_session_id: Option<String>,
    ) -> Result<String> {
        Ok(self.prompt_with_usage(blocks, cwd, history_bootstrap, target_session_id, None).await?.stop)
    }

    pub(crate) async fn prompt_with_usage(
        &self,
        mut blocks: Vec<serde_json::Value>,
        cwd: &str,
        history_bootstrap: Option<String>,
        target_session_id: Option<String>,
        session_rules: Option<&str>,
    ) -> Result<PromptResult> {
        if blocks.is_empty() {
            return Err(anyhow!("empty prompt"));
        }
        if let Some(boot) = history_bootstrap {
            if !boot.is_empty() {
                blocks.insert(0, json!({ "type": "text", "text": boot }));
            }
        }

        // ACP allows only one prompt turn at a time. Never auto-cancel and
        // double-book here; the UI exposes a real Stop action for the old turn.
        if self
            .inner
            .prompt_inflight
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return Err(anyhow!("a session/prompt request is still running"));
        }
        self.inner.cancel_requested.store(false, Ordering::SeqCst);

        let result = async {
            let _session_guard = self.inner.session_gate.lock().await;
            let session_id = match target_session_id {
                Some(expected) => {
                    if self.session_id().as_deref() != Some(expected.as_str()) {
                        self.load_session_unlocked(&expected, cwd).await?;
                    }
                    let actual = self.session_id().ok_or_else(|| {
                        anyhow!("session binding lost before prompt: expected {expected}")
                    })?;
                    if actual != expected {
                        return Err(anyhow!(
                            "session binding mismatch: expected {expected}, actual {actual}"
                        ));
                    }
                    let mode = *self.inner.preferred_mode.lock();
                    self.update_bound_mode(&expected, cwd, mode).await?;
                    expected
                }
                None => self.new_session_unlocked(cwd, session_rules).await?,
            };
            if self.inner.cancel_requested.load(Ordering::SeqCst) {
                return Err(anyhow!("prompt cancelled before send"));
            }
            let params = crate::acp::parse::build_prompt_params(&session_id, &blocks);
            self.request("session/prompt", params).await
        }
        .await;
        self.inner.prompt_inflight.store(false, Ordering::SeqCst);
        let result = result?;
        let stop = result
            .get("stopReason")
            .or_else(|| result.get("stop_reason"))
            .and_then(|v| v.as_str())
            .unwrap_or("end_turn")
            .to_string();
        let stats = result.pointer("/_meta/usage").or_else(|| result.get("usage"));
        let usage = stats.and_then(crate::usage::Tokens::reported)
            .or_else(|| result.get("_meta").and_then(crate::usage::Tokens::reported));
        let models = stats.and_then(|stats| stats.get("modelUsage")).and_then(Value::as_object)
            .into_iter().flatten()
            .filter_map(|(model, payload)| Some((model.clone(), crate::usage::Tokens::reported(payload)?)))
            .collect();
        let model = result.pointer("/_meta/modelId").and_then(Value::as_str).map(str::to_owned);
        Ok(PromptResult { stop, usage, models, model })
    }

    pub(crate) fn was_cancelled(&self) -> bool {
        self.inner.cancel_requested.load(Ordering::SeqCst)
    }

    /// Prompt with plain text only.
    pub async fn prompt_text(&self, text: &str, cwd: &str) -> Result<String> {
        let target = self.session_id();
        self.prompt_blocks(
            vec![json!({ "type": "text", "text": text })],
            cwd,
            None,
            target,
        )
        .await
    }

    pub async fn cancel(&self) -> Result<()> {
        self.inner.cancel_requested.store(true, Ordering::SeqCst);
        let session_id = match self.inner.session_id.lock().clone() {
            Some(s) => s,
            None => return Ok(()),
        };
        let res = self
            .notify("session/cancel", json!({ "sessionId": session_id }))
            .await;
        // Do not clear prompt_inflight here — wait until session/prompt RPC returns
        // (cancelled). Clearing early allows a second prompt while agent still winds down.
        res
    }

    pub async fn respond_permission(&self, request_id: Value, option_id: &str) -> Result<()> {
        let result = json!({
            "outcome": {
                "outcome": "selected",
                "optionId": option_id
            }
        });
        self.write_response(request_id, result).await
    }

    pub async fn cancel_permission(&self, request_id: Value) -> Result<()> {
        let result = json!({
            "outcome": { "outcome": "cancelled" }
        });
        self.write_response(request_id, result).await
    }

    /// Answer `x.ai/ask_user_question` with an accepted payload.
    pub async fn respond_user_question(&self, request_id: Value, result: Value) -> Result<()> {
        self.write_response(request_id, result).await
    }

    /// Dismiss `x.ai/ask_user_question` without answers.
    pub async fn cancel_user_question(&self, request_id: Value) -> Result<()> {
        self.write_response(request_id, json!({ "outcome": "cancelled" }))
            .await
    }

    pub async fn shutdown(&self) {
        self.inner.alive.store(false, Ordering::SeqCst);
        let pid = *self.inner.child_id.lock();
        let close = async {
            let _ = self.cancel().await;
            *self.inner.stdin.lock().await = None;
        };
        let _ = tokio::time::timeout(std::time::Duration::from_millis(350), close).await;
        if let Some(pid) = pid {
            kill_pid(pid);
        }
    }

    async fn request(&self, method: &str, params: Value) -> Result<Value> {
        let id = self.inner.next_id.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        self.inner.pending.lock().insert(id, tx);

        let msg = JsonRpcRequest {
            jsonrpc: "2.0".into(),
            id,
            method: method.into(),
            params: Some(params),
        };
        self.write_json(&msg).await?;

        // ACP turns can be long (many tools). Only a hard safety ceiling —
        // never cancel early; that is session/cancel's job (user-initiated).
        let timeout_s = if method == "session/prompt" {
            30 * 60 // 30 minutes
        } else if method == "session/load" || method == "session/new" {
            120
        } else if method.contains("rewind") {
            // Large sessions: file restore + history rewrite can exceed 60s
            300
        } else {
            60
        };
        match tokio::time::timeout(std::time::Duration::from_secs(timeout_s), rx).await {
            Ok(Ok(res)) => res.with_context(|| method.to_owned()),
            Ok(Err(_)) => Err(anyhow!("request channel closed for {method}")),
            Err(_) => {
                self.inner.pending.lock().remove(&id);
                Err(anyhow!("timeout waiting for {method} ({timeout_s}s)"))
            }
        }
    }

    async fn notify(&self, method: &str, params: Value) -> Result<()> {
        let msg = json!({
            "jsonrpc": "2.0",
            "method": method,
            "params": params
        });
        self.write_value(&msg).await
    }

    async fn write_response(&self, id: Value, result: Value) -> Result<()> {
        let msg = json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": result
        });
        self.write_value(&msg).await
    }

    async fn write_json<T: serde::Serialize>(&self, value: &T) -> Result<()> {
        let mut line = serde_json::to_string(value)?;
        line.push('\n');
        self.inner.write_bytes(line.as_bytes()).await
    }

    async fn write_value(&self, value: &Value) -> Result<()> {
        let mut line = serde_json::to_string(value)?;
        line.push('\n');
        self.inner.write_bytes(line.as_bytes()).await
    }
}

impl ClientInner {
    async fn handle_line(&self, line: &str) -> Result<()> {
        let msg: InboundMessage = serde_json::from_str(line)
            .with_context(|| format!("parse json-rpc: {}", trunc(line, 200)))?;

        match msg {
            InboundMessage::Response(resp) => {
                let id = match &resp.id {
                    Value::Number(n) => n.as_u64(),
                    Value::String(s) => s.parse().ok(),
                    _ => None,
                };
                if let Some(id) = id {
                    if let Some(tx) = self.pending.lock().remove(&id) {
                        if let Some(err) = resp.error {
                            let _ = tx.send(Err(err.into()));
                        } else {
                            let _ = tx.send(Ok(resp.result.unwrap_or(Value::Null)));
                        }
                    }
                }
            }
            InboundMessage::Request {
                id, method, params, ..
            } => {
                self.handle_agent_request(id, &method, params.unwrap_or(Value::Null))
                    .await?;
            }
            InboundMessage::Notification(n) => {
                self.handle_notification(&n.method, n.params.unwrap_or(Value::Null))?;
            }
        }
        Ok(())
    }

    async fn handle_agent_request(&self, id: Value, method: &str, params: Value) -> Result<()> {
        match method {
            "session/request_permission" => {
                let tool = params.get("toolCall").cloned().unwrap_or(Value::Null);
                let tool_call_id = tool
                    .get("toolCallId")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let title = tool
                    .get("title")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Tool permission")
                    .to_string();
                let options: Vec<PermissionOption> = params
                    .get("options")
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|o| {
                                Some(PermissionOption {
                                    option_id: o.get("optionId")?.as_str()?.to_string(),
                                    name: o
                                        .get("name")
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("Option")
                                        .to_string(),
                                    kind: o
                                        .get("kind")
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("")
                                        .to_string(),
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default();

                // Auto-approve at the RPC layer (official ACP: client MAY auto-allow).
                // Never park the agent waiting for a UI frame — that freezes tools mid-turn.
                let always_approve = *self.bound_mode.lock() == Some(AgentMode::AlwaysApprove);
                if always_approve {
                    let opt = pick_allow_option_id(&options).unwrap_or_else(|| {
                        options
                            .first()
                            .map(|o| o.option_id.clone())
                            .unwrap_or_else(|| "allow-once".into())
                    });
                    let _ = self
                        .write_raw(&json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "result": {
                                "outcome": {
                                    "outcome": "selected",
                                    "optionId": opt
                                }
                            }
                        }))
                        .await;
                    let _ = self.event_tx.send(AgentEvent::Log {
                        message: format!("自动批准权限: {title} ({tool_call_id}) → {opt}"),
                    });
                } else {
                    let _ = self.event_tx.send(AgentEvent::PermissionRequest {
                        request_id: id,
                        tool_call_id,
                        title,
                        options,
                    });
                }
            }
            // ACP file ops — must answer or the agent turn freezes mid-tool.
            // Also accept camelCase aliases some agents emit.
            "fs/read_text_file" | "fs/readTextFile" => {
                let path = params
                    .get("path")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let line = params
                    .get("line")
                    .and_then(|v| v.as_u64())
                    .map(|n| n as usize);
                let limit = params
                    .get("limit")
                    .and_then(|v| v.as_u64())
                    .map(|n| n as usize);
                // Offload blocking IO so the stdout reader keeps draining.
                let path_for_io = path.clone();
                let read_res = tokio::task::spawn_blocking(move || {
                    read_text_file_host(&path_for_io, line, limit)
                })
                .await
                .unwrap_or_else(|e| Err(format!("read join: {e}")));
                match read_res {
                    Ok(content) => {
                        if let Err(e) = self
                            .write_raw(&json!({
                                "jsonrpc": "2.0",
                                "id": id,
                                "result": { "content": content }
                            }))
                            .await
                        {
                            tracing::error!("fs/read_text_file reply failed: {e:#}");
                            let _ = self.event_tx.send(AgentEvent::Log {
                                message: format!("fs/read_text_file REPLY FAIL {path}: {e:#}"),
                            });
                        } else {
                            let _ = self.event_tx.send(AgentEvent::Log {
                                message: format!("fs/read_text_file ok {}", trunc(&path, 80)),
                            });
                        }
                    }
                    Err(e) => {
                        if let Err(we) = self
                            .write_raw(&json!({
                                "jsonrpc": "2.0",
                                "id": id,
                                "error": {
                                    "code": -32000,
                                    "message": format!("read failed: {e}")
                                }
                            }))
                            .await
                        {
                            tracing::error!("fs/read_text_file error reply failed: {we:#}");
                        }
                        let _ = self.event_tx.send(AgentEvent::Log {
                            message: format!("fs/read_text_file ERR {}: {e}", trunc(&path, 80)),
                        });
                    }
                }
            }
            // Structured Q&A (CLI ask_user_question tool) — blocks until client answers.
            "x.ai/ask_user_question" | "_x.ai/ask_user_question" => {
                let session_id = params
                    .get("sessionId")
                    .or_else(|| params.get("session_id"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let tool_call_id = params
                    .get("toolCallId")
                    .or_else(|| params.get("tool_call_id"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let mode = params
                    .get("mode")
                    .and_then(|v| v.as_str())
                    .unwrap_or("default")
                    .to_string();
                let questions = parse_user_questions(params.get("questions"));
                let _ = self.event_tx.send(AgentEvent::AskUserQuestion {
                    request_id: id,
                    session_id,
                    tool_call_id,
                    questions,
                    mode,
                });
            }
            "fs/write_text_file" | "fs/writeTextFile" => {
                let path = params
                    .get("path")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let content = params
                    .get("content")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let path_w = path.clone();
                let result = tokio::task::spawn_blocking(move || {
                    if let Some(parent) = std::path::Path::new(&path_w).parent() {
                        if !parent.as_os_str().is_empty() {
                            std::fs::create_dir_all(parent)?;
                        }
                    }
                    std::fs::write(&path_w, content)
                })
                .await
                .unwrap_or_else(|e| Err(std::io::Error::other(e.to_string())));
                match result {
                    Ok(()) => {
                        if let Err(e) = self
                            .write_raw(&json!({
                                "jsonrpc": "2.0",
                                "id": id,
                                "result": {}
                            }))
                            .await
                        {
                            tracing::error!("fs/write_text_file reply failed: {e:#}");
                        }
                        let _ = self.event_tx.send(AgentEvent::Log {
                            message: format!("fs/write_text_file {}", trunc(&path, 80)),
                        });
                    }
                    Err(e) => {
                        let _ = self
                            .write_raw(&json!({
                                "jsonrpc": "2.0",
                                "id": id,
                                "error": {
                                    "code": -32000,
                                    "message": format!("write failed: {e}")
                                }
                            }))
                            .await;
                    }
                }
            }
            other => {
                tracing::warn!("unhandled agent request: {other}");
                // Always reply — never leave the agent blocked on a missing method.
                let msg = json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": {
                        "code": -32601,
                        "message": format!("Method not implemented by desktop client: {other}")
                    }
                });
                if let Err(e) = self.write_raw(&msg).await {
                    tracing::error!("unhandled method reply failed: {e:#}");
                }
            }
        }
        Ok(())
    }

    async fn write_raw(&self, value: &Value) -> Result<()> {
        let mut line = serde_json::to_string(value)?;
        line.push('\n');
        self.write_bytes(line.as_bytes()).await
    }
}

impl ClientInner {
    /// Serialize all stdin writes through an async mutex (no take/race).
    async fn write_bytes(&self, bytes: &[u8]) -> Result<()> {
        let mut guard = self.stdin.lock().await;
        let stdin = guard
            .as_mut()
            .ok_or_else(|| anyhow!("agent stdin closed"))?;
        stdin.write_all(bytes).await.context("write stdin")?;
        stdin.flush().await.context("flush stdin")?;
        Ok(())
    }

    fn handle_notification(&self, method: &str, params: Value) -> Result<()> {
        // Official ACP + Grok variants: session/update, _x.ai/session/update, x.ai/...
        let is_session_update = method == "session/update"
            || method.ends_with("/session/update")
            || method.contains("session/update");
        if is_session_update {
            let update_session_id = params
                .get("sessionId")
                .or_else(|| params.get("session_id"))
                .and_then(|value| value.as_str());
            let current_session_id = self.session_id.lock().clone();
            if self.loading_history.load(Ordering::SeqCst)
                && matches!(
                    params
                        .pointer("/update/sessionUpdate")
                        .and_then(Value::as_str),
                    Some(
                        "user_message_chunk"
                            | "agent_message_chunk"
                            | "agent_message"
                            | "agent_thought_chunk"
                            | "agent_thought"
                            | "thought_chunk"
                            | "tool_call"
                            | "tool_call_update"
                            | "plan"
                    )
                )
            {
                return Ok(());
            }
            if !should_forward_session_update(&params, current_session_id.as_deref()) {
                tracing::debug!(
                    "drop stale/replayed session update; event={update_session_id:?} current={current_session_id:?}"
                );
                return Ok(());
            }
            let update = params.get("update").cloned().unwrap_or(Value::Null);
            let mut events = crate::acp::parse::session_update_to_events(&update);
            for event in &mut events {
                if let AgentEvent::ModeChanged { session_id, .. } = event {
                    *session_id = update_session_id.map(str::to_owned);
                }
            }
            // x.ai background task lifecycle → force tool terminal state
            if events.is_empty() {
                let kind = update
                    .get("sessionUpdate")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                if kind == "task_completed" || kind == "task_backgrounded" {
                    let tool_id = update
                        .get("tool_call_id")
                        .or_else(|| update.get("toolCallId"))
                        .or_else(|| {
                            update
                                .pointer("/task_snapshot/task_id")
                                .or_else(|| update.pointer("/taskSnapshot/taskId"))
                        })
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    if !tool_id.is_empty() {
                        let status = if kind == "task_completed" {
                            "completed".to_string()
                        } else {
                            // backgrounded: still treat as no longer blocking the UI row
                            "completed".to_string()
                        };
                        events.push(AgentEvent::ToolCallUpdate {
                            id: tool_id,
                            status: Some(status),
                            title: None,
                            content_text: None,
                        });
                    }
                } else if !kind.is_empty() {
                    tracing::debug!("unhandled sessionUpdate: {kind}");
                }
            }
            for ev in events {
                let _ = self.event_tx.send(ev);
            }
            return Ok(());
        }
        match method {
            m if m == "_x.ai/models/update" || m.ends_with("/models/update") => {
                if let Some(ev) = models_update_from_params(&params) {
                    let _ = self.event_tx.send(ev);
                } else {
                    tracing::debug!("x.ai models update unparsed");
                }
            }
            m if m == "_x.ai/announcements/update" || m.ends_with("/announcements/update") => {
                if let Some(ev) = announcements_from_params(&params) {
                    let _ = self.event_tx.send(ev);
                }
            }
            m if m.starts_with("x.ai/") || m.starts_with("_x.ai/") => {
                tracing::debug!("x.ai notification: {m}");
            }
            other => {
                tracing::debug!("notification: {other}");
            }
        }
        Ok(())
    }
}

fn parse_user_questions(raw: Option<&Value>) -> Vec<super::types::UserQuestion> {
    use super::types::{UserQuestion, UserQuestionOption};
    let Some(arr) = raw.and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for q in arr {
        let question = q
            .get("question")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if question.is_empty() {
            continue;
        }
        let multi_select = q
            .get("multiSelect")
            .or_else(|| q.get("multi_select"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let options = q
            .get("options")
            .and_then(|v| v.as_array())
            .map(|opts| {
                opts.iter()
                    .filter_map(|o| {
                        let label = o
                            .get("label")
                            .and_then(|v| v.as_str())
                            .filter(|s| !s.is_empty())?
                            .to_string();
                        let description = o
                            .get("description")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        let preview = o
                            .get("preview")
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string());
                        Some(UserQuestionOption {
                            label,
                            description,
                            preview,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        out.push(UserQuestion {
            question,
            options,
            multi_select,
        });
    }
    out
}

fn announcements_from_params(params: &Value) -> Option<AgentEvent> {
    use super::types::AnnouncementItem;
    let arr = params
        .get("announcements")
        .or_else(|| params.get("items"))
        .and_then(|v| v.as_array())?;
    let mut items = Vec::new();
    for a in arr {
        let id = a
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if id.is_empty() {
            continue;
        }
        let title = a
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let message = a
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let severity = a
            .get("severity")
            .and_then(|v| v.as_str())
            .unwrap_or("info")
            .to_string();
        items.push(AnnouncementItem {
            id,
            title,
            message,
            severity,
        });
    }
    Some(AgentEvent::Announcements { items })
}

/// Parse agent name/version from initialize (CLI 1.0 often omits top-level `agentInfo`).
fn parse_agent_identity(result: &Value) -> (String, String) {
    let agent_name = result
        .pointer("/agentInfo/name")
        .and_then(|v| v.as_str())
        .or_else(|| result.pointer("/_meta/agentName").and_then(|v| v.as_str()))
        .unwrap_or("grok")
        .to_string();
    let agent_version = result
        .pointer("/agentInfo/version")
        .and_then(|v| v.as_str())
        .or_else(|| {
            result
                .pointer("/_meta/agentVersion")
                .and_then(|v| v.as_str())
        })
        .unwrap_or("")
        .to_string();
    (agent_name, agent_version)
}

/// Prefer cached token when present; otherwise first advertised method.
fn preferred_auth_method_id(init: &Value) -> Option<String> {
    let methods = init.get("authMethods")?.as_array()?;
    let mut first = None;
    for m in methods {
        let id = m.get("id").and_then(|v| v.as_str()).unwrap_or("");
        if id.is_empty() {
            continue;
        }
        if first.is_none() {
            first = Some(id.to_string());
        }
        if id == "cached_token" {
            return Some(id.to_string());
        }
    }
    init.pointer("/_meta/defaultAuthMethodId")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .or(first)
}

fn models_update_from_params(params: &Value) -> Option<AgentEvent> {
    let current = params
        .get("currentModelId")
        .or_else(|| params.get("current_model_id"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let list = params
        .get("availableModels")
        .or_else(|| params.get("available_models"))
        .and_then(|v| v.as_array())?;
    let models = parse_model_catalog_entries(list);
    if models.is_empty() && current.is_none() {
        return None;
    }
    Some(AgentEvent::ModelsUpdate {
        current_model_id: current,
        models,
    })
}

fn models_update_from_session_models(models_field: Option<&Value>) -> Option<AgentEvent> {
    let m = models_field?;
    let current = m
        .get("currentModelId")
        .or_else(|| m.get("current_model_id"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let list = m
        .get("availableModels")
        .or_else(|| m.get("available_models"))
        .and_then(|v| v.as_array());
    let models = list
        .map(|arr| parse_model_catalog_entries(arr.as_slice()))
        .unwrap_or_default();
    if models.is_empty() && current.is_none() {
        return None;
    }
    Some(AgentEvent::ModelsUpdate {
        current_model_id: current,
        models,
    })
}

fn parse_model_catalog_entries(list: &[Value]) -> Vec<super::types::ModelCatalogEntry> {
    use super::types::ModelCatalogEntry;
    let mut out = Vec::new();
    for item in list {
        let id = item
            .get("modelId")
            .or_else(|| item.get("model_id"))
            .or_else(|| item.get("id"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if id.is_empty() {
            continue;
        }
        let name = item
            .get("name")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(&id)
            .to_string();
        let meta = item.get("_meta").unwrap_or(item);
        let context_window = meta
            .get("totalContextTokens")
            .or_else(|| meta.get("context_window"))
            .or_else(|| meta.get("contextWindow"))
            .and_then(|v| {
                v.as_u64()
                    .or_else(|| v.as_f64().map(|f| f as u64))
                    .or_else(|| v.as_i64().map(|i| i.max(0) as u64))
            });
        let supports_reasoning_effort = meta
            .get("supportsReasoningEffort")
            .or_else(|| meta.get("supports_reasoning_effort"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let mut reasoning_efforts = Vec::new();
        let mut default_effort = None;
        if let Some(arr) = meta
            .get("reasoningEfforts")
            .or_else(|| meta.get("reasoning_efforts"))
            .and_then(|a| a.as_array())
        {
            for e in arr {
                let eid = e
                    .get("id")
                    .or_else(|| e.get("value"))
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string();
                if eid.is_empty() {
                    continue;
                }
                if e.get("default").and_then(|x| x.as_bool()).unwrap_or(false) {
                    default_effort = Some(eid.clone());
                }
                reasoning_efforts.push(eid);
            }
        }
        if default_effort.is_none() {
            if let Some(re) = meta
                .get("reasoningEffort")
                .or_else(|| meta.get("reasoning_effort"))
                .and_then(|v| v.as_str())
            {
                default_effort = Some(re.to_string());
            }
        }
        out.push(ModelCatalogEntry {
            id,
            name,
            context_window,
            supports_reasoning_effort,
            reasoning_efforts,
            default_effort,
        });
    }
    out
}

#[cfg(test)]
mod identity_tests {
    use super::{parse_agent_identity, preferred_auth_method_id};
    use serde_json::json;

    #[test]
    fn agent_identity_falls_back_to_meta() {
        let (name, ver) = parse_agent_identity(&json!({
            "_meta": { "agentVersion": "1.0.0" }
        }));
        assert_eq!(name, "grok");
        assert_eq!(ver, "1.0.0");
    }

    #[test]
    fn prefers_cached_token_auth_method() {
        let id = preferred_auth_method_id(&json!({
            "authMethods": [
                { "id": "grok.com" },
                { "id": "cached_token" }
            ]
        }));
        assert_eq!(id.as_deref(), Some("cached_token"));
    }
}

impl Drop for AcpClient {
    fn drop(&mut self) {
        // Final safety net for superseded reconnects and abnormal window exits.
        // Normal shutdown flips `alive` first, so this is a no-op there.
        if self.inner.alive.swap(false, Ordering::SeqCst) {
            if let Some(pid) = *self.inner.child_id.lock() {
                kill_pid(pid);
            }
        }
    }
}

/// A loaded session can replay its complete historical update stream before
/// `session/load` resolves. Those records are display history, not live turn
/// state, and must never clear or mutate the currently executing conversation.
fn should_forward_session_update(params: &Value, current_session_id: Option<&str>) -> bool {
    let update_session_id = params
        .get("sessionId")
        .or_else(|| params.get("session_id"))
        .and_then(Value::as_str);
    if let (Some(update_sid), Some(current_sid)) = (update_session_id, current_session_id) {
        if update_sid != current_sid {
            return false;
        }
    }

    !params
        .pointer("/_meta/isReplay")
        .or_else(|| params.pointer("/update/_meta/isReplay"))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::{new_session_params, should_forward_session_update, AgentMode};
    use serde_json::json;

    #[test]
    fn new_session_passes_rules_alongside_the_permission_metadata() {
        let mode = AgentMode::Normal;
        let without_rules = new_session_params(".", mode, None);
        assert_eq!(without_rules["_meta"], mode.session_permission_meta());
        let with_rules = new_session_params(".", mode, Some("Act as a copy editor."));
        let mut meta = mode.session_permission_meta();
        meta["rules"] = json!("Act as a copy editor.");
        assert_eq!(with_rules["_meta"], meta);
    }

    #[test]
    fn drops_updates_from_a_different_bound_session() {
        let params = json!({
            "sessionId": "SESSION_B",
            "update": { "sessionUpdate": "agent_message_chunk" }
        });
        assert!(!should_forward_session_update(&params, Some("SESSION_A")));
    }

    #[test]
    fn drops_history_replay_even_for_the_bound_session() {
        let params = json!({
            "sessionId": "SESSION_A",
            "_meta": { "isReplay": true },
            "update": {
                "sessionUpdate": "turn_completed",
                "stopReason": "end_turn"
            }
        });
        assert!(!should_forward_session_update(&params, Some("SESSION_A")));
    }

    #[test]
    fn forwards_live_update_for_the_bound_session() {
        let params = json!({
            "sessionId": "SESSION_A",
            "update": { "sessionUpdate": "agent_message_chunk" }
        });
        assert!(should_forward_session_update(&params, Some("SESSION_A")));
    }
}

fn trunc(s: &str, n: usize) -> String {
    let t: String = s.chars().take(n).collect();
    if s.chars().count() > n {
        format!("{t}…")
    } else {
        t
    }
}

fn pick_allow_option_id(options: &[PermissionOption]) -> Option<String> {
    const PREFER: &[&str] = &[
        "allow-always",
        "allow_always",
        "allow-once",
        "allow_once",
        "allow",
        "approve",
        "yes",
    ];
    for key in PREFER {
        if let Some(o) = options
            .iter()
            .find(|o| o.option_id.eq_ignore_ascii_case(key))
        {
            return Some(o.option_id.clone());
        }
    }
    options
        .iter()
        .find(|o| {
            let blob = format!("{} {} {}", o.option_id, o.name, o.kind).to_ascii_lowercase();
            blob.contains("allow") || blob.contains("approve")
        })
        .map(|o| o.option_id.clone())
}

/// Optional 1-based line/limit slice for ACP fs/read_text_file.
fn slice_text_lines(content: &str, line: Option<usize>, limit: Option<usize>) -> String {
    let Some(start) = line.filter(|&n| n >= 1) else {
        return content.to_string();
    };
    let lines: Vec<&str> = content.lines().collect();
    let from = start.saturating_sub(1).min(lines.len());
    let take = limit.unwrap_or(lines.len().saturating_sub(from));
    lines[from..]
        .iter()
        .take(take)
        .copied()
        .collect::<Vec<_>>()
        .join("\n")
}

/// Host-side fs/read_text_file: binary-safe, size-capped, never hang the agent.
fn read_text_file_host(
    path: &str,
    line: Option<usize>,
    limit: Option<usize>,
) -> std::result::Result<String, String> {
    if path.is_empty() {
        return Err("empty path".into());
    }
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err("not a regular file".into());
    }
    const MAX_BYTES: u64 = 2 * 1024 * 1024;
    let len = meta.len();
    // Detect obvious binary by extension first
    let lower = path.to_ascii_lowercase();
    let binary_ext = [
        ".png", ".jpg", ".jpeg", ".gif", ".webp", ".bmp", ".ico", ".pdf", ".zip", ".exe", ".dll",
        ".so", ".dylib", ".wasm", ".mp4", ".mp3", ".wav", ".7z", ".rar", ".gz", ".tar", ".woff",
        ".woff2", ".ttf", ".otf",
    ];
    if binary_ext.iter().any(|e| lower.ends_with(e)) {
        return Ok(format!(
            "[binary file: {path} ({len} bytes) — not text; use vision/image blocks or a binary-aware tool]"
        ));
    }
    // Cap read size
    let to_read = len.min(MAX_BYTES) as usize;
    let mut f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    use std::io::Read;
    let mut buf = vec![0u8; to_read];
    let n = f.read(&mut buf).map_err(|e| e.to_string())?;
    buf.truncate(n);
    // If high ratio of NUL / non-text, treat as binary
    let nul = buf.iter().filter(|&&b| b == 0).count();
    if n > 0 && nul * 20 > n {
        return Ok(format!(
            "[binary file: {path} ({len} bytes) — content is not valid text]"
        ));
    }
    let mut content = String::from_utf8_lossy(&buf).into_owned();
    if len > MAX_BYTES {
        content.push_str(&format!(
            "\n…[truncated: file is {len} bytes, showing first {MAX_BYTES}]"
        ));
    }
    Ok(slice_text_lines(&content, line, limit))
}

async fn wait_child(mut child: Child) -> Option<i32> {
    match child.wait().await {
        Ok(status) => status.code(),
        Err(_) => None,
    }
}

fn kill_pid(pid: u32) {
    #[cfg(windows)]
    {
        // Hidden — avoid console flash on disconnect / reconnect.
        let _ = crate::spawn_util::command("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .stdin(Stdio::null())
            .status();
    }
    #[cfg(unix)]
    {
        let _ = std::process::Command::new("kill")
            .args(["-TERM", &pid.to_string()])
            .status();
    }
}
