use AssistError::*;
use openless_assist_contract::*;
use openless_values::{BoxFuture, LocationId};
use reqwest::{
    Client, Url,
    header::{ACCEPT, HeaderValue},
};
use serde_json::{Map, Value, json};
use std::{
    collections::HashMap,
    fs::File,
    io,
    path::{Path, PathBuf},
    process::Stdio,
    sync::Mutex,
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
};

const LIMIT: usize = 1024 * 1024;
const PROTOCOL: &str = "2025-06-18";

#[derive(Default)]
pub struct Actions {
    directories: Mutex<HashMap<LocationId, (PathBuf, File)>>,
}

impl Actions {
    pub fn grant(&self, path: &Path) -> io::Result<LocationId> {
        let path = path.canonicalize()?;
        let file = File::open(&path)?;
        if !file.metadata()?.is_dir() {
            return Err(io::ErrorKind::NotADirectory.into());
        }
        let id = LocationId(rand::random());
        self.directories
            .lock()
            .map_err(|_| io::ErrorKind::Other)?
            .insert(id, (path, file));
        Ok(id)
    }

    fn directory(&self, id: LocationId) -> Result<PathBuf, AssistError> {
        let dirs = self.directories.lock().map_err(|_| Unauthorized)?;
        let (path, handle) = dirs.get(&id).ok_or(Unauthorized)?;
        let current = same_file::Handle::from_path(path).map_err(|_| Unauthorized)?;
        let grant = same_file::Handle::from_file(handle.try_clone().map_err(|_| Unauthorized)?)
            .map_err(|_| Unauthorized)?;
        if current != grant {
            return Err(Unauthorized);
        }
        Ok(path.clone())
    }

    async fn agent(
        &self,
        workspace: LocationId,
        instruction: String,
        risk: Risk,
    ) -> Result<String, AssistError> {
        let dir = self.directory(workspace)?;
        if risk == Risk::ReadOnly && instruction.trim().eq_ignore_ascii_case("pwd") {
            return Ok(dir.display().to_string());
        }
        // Only the approved project is writable. Never interpret user text as a shell command.
        let mode = if risk == Risk::ReadOnly {
            "read-only"
        } else {
            "workspace-write"
        };
        let mut child = Command::new("codex")
            .args([
                "exec",
                "--ephemeral",
                "--sandbox",
                mode,
                "--color",
                "never",
                "-",
            ])
            .current_dir(dir)
            .kill_on_drop(true)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| ExecutionFailed)?;
        let mut stdin = child.stdin.take().ok_or(ExecutionFailed)?;
        stdin
            .write_all(instruction.as_bytes())
            .await
            .map_err(|_| ExecutionFailed)?;
        drop(stdin);
        let mut output = Vec::new();
        child
            .stdout
            .take()
            .ok_or(ExecutionFailed)?
            .take(LIMIT as u64 + 1)
            .read_to_end(&mut output)
            .await
            .map_err(|_| ExecutionFailed)?;
        if output.len() > LIMIT || !child.wait().await.is_ok_and(|status| status.success()) {
            return Err(ExecutionFailed);
        }
        String::from_utf8(output).map_err(|_| ExecutionFailed)
    }
}

struct Mcp {
    url: Url,
    client: Client,
    session: Option<HeaderValue>,
}

impl Mcp {
    async fn connect(server: &str) -> Result<Self, ServerHealth> {
        use ServerHealth::Unreachable;
        let url = Url::parse(server).map_err(|_| Unreachable)?;
        if !url.username().is_empty()
            || url.password().is_some()
            || url.fragment().is_some()
            || !(url.scheme() == "https"
                || (url.scheme() == "http"
                    && matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))))
        {
            return Err(Unreachable);
        }
        let client = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(12))
            .build()
            .map_err(|_| Unreachable)?;
        let mut mcp = Self {
            url,
            client,
            session: None,
        };
        let initialized = mcp
            .call(
                Some(1),
                "initialize",
                json!({
                    "protocolVersion":PROTOCOL,"capabilities":{},
                    "clientInfo":{"name":"OpenLess","version":env!("CARGO_PKG_VERSION")}
                }),
            )
            .await?;
        if initialized["protocolVersion"] != PROTOCOL {
            return Err(Unreachable);
        }
        mcp.call(None, "notifications/initialized", json!({}))
            .await?;
        Ok(mcp)
    }

    async fn call(
        &mut self,
        id: Option<u64>,
        method: &str,
        params: Value,
    ) -> Result<Value, ServerHealth> {
        use ServerHealth::*;
        let mut body = json!({"jsonrpc":"2.0","method":method,"params":params});
        if let Some(id) = id {
            body["id"] = id.into();
        }
        let mut req = self
            .client
            .post(self.url.clone())
            .header(ACCEPT, "application/json, text/event-stream")
            .json(&body);
        if method != "initialize" {
            req = req.header("MCP-Protocol-Version", PROTOCOL);
        }
        if let Some(session) = &self.session {
            req = req.header("Mcp-Session-Id", session);
        }
        let mut response = req.send().await.map_err(|_| Unreachable)?;
        match response.status().as_u16() {
            401 | 403 => return Err(AuthenticationRequired),
            202 if id.is_none() => return Ok(Value::Null),
            200 => {}
            _ => return Err(Unreachable),
        }
        if method == "initialize" {
            self.session = response.headers().get("Mcp-Session-Id").cloned();
        }
        let sse = response
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.starts_with("text/event-stream"));
        let mut data = Vec::new();
        let decode = |data: &[u8]| {
            let item: Value = serde_json::from_slice(data).ok()?;
            (item["jsonrpc"] == "2.0" && item["id"].as_u64() == id)
                .then(|| item.get("result").cloned().ok_or(ToolUnavailable))
        };
        while let Some(chunk) = response.chunk().await.map_err(|_| Unreachable)? {
            if chunk.len() > LIMIT - data.len() {
                return Err(Unreachable);
            }
            data.extend_from_slice(&chunk);
            if sse {
                for line in data.split(|&b| b == b'\n') {
                    if let Some(v) = line.strip_prefix(b"data:").and_then(decode) {
                        return v;
                    }
                }
            }
        }
        decode(&data).unwrap_or(Err(Unreachable))
    }

    async fn tool(&mut self, tool: &str) -> Result<(), ServerHealth> {
        let list = self.call(Some(2), "tools/list", json!({})).await?;
        list["tools"]
            .as_array()
            .is_some_and(|items| items.iter().any(|item| item["name"] == tool))
            .then_some(())
            .ok_or(ServerHealth::ToolUnavailable)
    }
}

impl McpHealth for Actions {
    fn check(
        &self,
        server: String,
        tool: String,
    ) -> BoxFuture<'_, Result<ServerHealth, AssistError>> {
        Box::pin(async move {
            let mut mcp = match Mcp::connect(&server).await {
                Ok(mcp) => mcp,
                Err(health) => return Ok(health),
            };
            Ok(mcp.tool(&tool).await.err().unwrap_or(ServerHealth::Ready))
        })
    }
}

impl ActionExecutor for Actions {
    fn execute(&self, request: AuthorizedAction) -> BoxFuture<'_, Result<String, AssistError>> {
        Box::pin(async move {
            let risk = request.proposal.risk;
            if risk == Risk::Blocked
                || (risk == Risk::Destructive
                    && !matches!(request.authorization, Authorization::UserConfirmed))
            {
                return Err(Unauthorized);
            }
            match request.proposal.action {
                Action::CodingAgent {
                    instruction,
                    workspace,
                } => self.agent(workspace, instruction, risk).await,
                Action::Computer {
                    server,
                    tool,
                    arguments,
                } => {
                    let mut mcp = Mcp::connect(&server).await.map_err(|_| UnhealthyServer)?;
                    mcp.tool(&tool).await.map_err(|_| UnhealthyServer)?;
                    let args: Map<_, _> = arguments
                        .into_iter()
                        .map(|(k, v)| (k, Value::String(v)))
                        .collect();
                    let result = mcp
                        .call(Some(3), "tools/call", json!({"name":tool,"arguments":args}))
                        .await
                        .map_err(|_| ExecutionFailed)?;
                    if result["isError"] == true {
                        return Err(ExecutionFailed);
                    }
                    let content = result["content"].as_array().ok_or(ExecutionFailed)?;
                    Ok(content
                        .iter()
                        .filter_map(|v| v["text"].as_str())
                        .collect::<Vec<_>>()
                        .join("\n"))
                }
            }
        })
    }
}
