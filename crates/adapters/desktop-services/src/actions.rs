mod mcp;

use AssistError::*;
use mcp::Mcp;
use openless_assist_contract::*;
use openless_values::{BoxFuture, LocationId, OperationId};
use same_file::Handle;
use serde_json::{Map, Value, json};
use std::{
    env, io,
    path::{Path, PathBuf},
    process::Stdio,
    sync::Mutex,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
};
use zeroize::Zeroizing;

const LIMIT: usize = 1024 * 1024;

struct Workspace {
    id: LocationId,
    path: PathBuf,
    handle: Handle,
}

pub struct Actions {
    workspace: Mutex<Option<Workspace>>,
    executable: PathBuf,
    search_paths: Vec<PathBuf>,
    failure: Mutex<Option<(OperationId, Zeroizing<String>)>>,
}

impl Default for Actions {
    fn default() -> Self {
        Self::with_executable(
            env::var_os("OPENLESS_AGENT_EXECUTABLE").unwrap_or_else(|| "codex".into()),
        )
    }
}

impl Actions {
    /// Select a Codex-compatible CLI, with no shell expansion or arguments.
    pub fn with_executable(executable: impl Into<PathBuf>) -> Self {
        Self {
            workspace: Mutex::new(None),
            executable: executable.into(),
            search_paths: env::split_paths(&env::var_os("PATH").unwrap_or_default())
                .filter(|path| path.is_absolute())
                .collect(),
            failure: Mutex::new(None),
        }
    }

    pub fn with_search_paths(mut self, paths: Vec<PathBuf>) -> Self {
        self.search_paths
            .extend(paths.into_iter().filter(|path| path.is_absolute()));
        self
    }

    pub fn grant(&self, path: &Path) -> io::Result<LocationId> {
        let path = path.canonicalize()?;
        let handle = Handle::from_path(&path)?;
        if !handle.as_file().metadata()?.is_dir() {
            return Err(io::ErrorKind::NotADirectory.into());
        }
        let id = LocationId(rand::random());
        // The picker has one active workspace. Replacing it closes the old handle.
        *self.workspace.lock().map_err(|_| io::ErrorKind::Other)? =
            Some(Workspace { id, path, handle });
        Ok(id)
    }

    fn directory(&self, id: LocationId) -> Result<PathBuf, AssistError> {
        let selected = self.workspace.lock().map_err(|_| Unauthorized)?;
        let grant = selected
            .as_ref()
            .filter(|grant| grant.id == id)
            .ok_or(Unauthorized)?;
        if Handle::from_path(&grant.path).map_err(|_| Unauthorized)? != grant.handle {
            return Err(Unauthorized);
        }
        Ok(grant.path.clone())
    }

    /// Keep CLI diagnostics local and single-use, outside replayable core errors.
    pub fn take_agent_error(&self, operation: OperationId) -> Option<String> {
        let mut failure = self.failure.lock().ok()?;
        let (_, mut message) = failure.take_if(|(id, _)| *id == operation)?;
        Some(std::mem::take(&mut *message))
    }

    async fn agent(
        &self,
        operation: OperationId,
        workspace: LocationId,
        instruction: String,
        risk: Risk,
    ) -> Result<String, AssistError> {
        let dir = self.directory(workspace)?;
        // An empty PATH or relative command would search the untrusted workspace.
        if self.search_paths.is_empty()
            || (!self.executable.is_absolute()
                && self.executable.file_name() != Some(self.executable.as_os_str()))
        {
            return Err(ExecutionFailed);
        }
        let mode = if risk == Risk::ReadOnly {
            "read-only"
        } else {
            "workspace-write"
        };
        let mut child = Command::new(&self.executable)
            .env(
                "PATH",
                env::join_paths(&self.search_paths).map_err(|_| ExecutionFailed)?,
            )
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
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|_| ExecutionFailed)?;
        let mut stdin = child.stdin.take().ok_or(ExecutionFailed)?;
        let stdout = child.stdout.take().ok_or(ExecutionFailed)?;
        let mut stderr = child.stderr.take().ok_or(ExecutionFailed)?;
        // Drain both pipes while writing. A failed CLI may exit before accepting stdin.
        let write = async move {
            Ok::<_, io::Error>(stdin.write_all(instruction.as_bytes()).await.is_ok())
        };
        let read = async move {
            let mut output = Vec::new();
            stdout
                .take(LIMIT as u64 + 1)
                .read_to_end(&mut output)
                .await?;
            if output.len() > LIMIT {
                return Err(io::ErrorKind::InvalidData.into());
            }
            Ok::<_, io::Error>(output)
        };
        let diagnostics = async {
            let mut tail = Vec::new();
            let mut block = [0; 4096];
            loop {
                let count = stderr.read(&mut block).await?;
                if count == 0 {
                    return Ok::<_, io::Error>(tail);
                }
                tail.extend_from_slice(&block[..count]);
                tail.drain(..tail.len().saturating_sub(16 * 1024));
            }
        };
        let (written, output, tail, status) =
            tokio::try_join!(write, read, diagnostics, child.wait())
                .map_err(|_| ExecutionFailed)?;
        if !written || !status.success() {
            let message = String::from_utf8_lossy(&tail).trim().to_owned();
            if !message.is_empty()
                && let Ok(mut failure) = self.failure.lock()
            {
                *failure = Some((operation, Zeroizing::new(message)));
            }
            return Err(ExecutionFailed);
        }
        String::from_utf8(output).map_err(|_| ExecutionFailed)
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
                } => {
                    self.agent(request.proposal.operation, workspace, instruction, risk)
                        .await
                }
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
