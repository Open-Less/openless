use crate::PermissionMode;
use openless_assist_contract::*;
use openless_values::OperationId;
use std::collections::HashSet;

fn inline_program(name: &str, arguments: std::str::SplitWhitespace<'_>) -> bool {
    let name = name.strip_suffix(".exe").unwrap_or(name);
    let python = name
        .strip_prefix("python")
        .is_some_and(|version| version.bytes().all(|b| b.is_ascii_digit() || b == b'.'));
    let node = matches!(name, "node" | "nodejs");
    (python || node)
        && arguments
            .take_while(|arg| arg.starts_with('-') && *arg != "--")
            .any(|arg| {
                python && arg.starts_with("-c")
                    || node
                        && (arg.starts_with("-e") || arg == "--eval" || arg.starts_with("--eval="))
            })
}

/// Conservative pre-dispatch policy. The executor must also enforce its sandbox
/// on child processes and tools. A natural-language prompt cannot authorize them.
pub fn command_risk(command: &str) -> Risk {
    let normalized = command.trim().to_lowercase();
    if normalized.is_empty()
        || normalized.contains('\0')
        || normalized.contains(":(){")
        || normalized.contains("/dev/")
    {
        return Risk::Blocked;
    }
    if matches!(
        normalized.as_str(),
        "git status" | "git diff" | "git log" | "pwd" | "ls" | "whoami"
    ) {
        return Risk::ReadOnly;
    }
    let mut destructive = false;
    for part in normalized.split([';', '|', '&', '\n', '\r', '(', ')', '`', '>', '<']) {
        let clean = part.replace(['\'', '"', '\\'], "");
        let mut words = clean.split_whitespace();
        let mut command_position = true;
        let mut file_action = false;
        while let Some(token) = words.next() {
            let executable = token.rsplit('/').next().unwrap_or(token);
            if inline_program(executable, words.clone()) {
                return Risk::Blocked;
            }
            file_action |= matches!(
                executable,
                "write"
                    | "append"
                    | "overwrite"
                    | "edit"
                    | "update"
                    | "modify"
                    | "read"
                    | "open"
                    | "show"
                    | "cat"
                    | "touch"
                    | "tee"
                    | "sed"
                    | "cp"
                    | "mv"
                    | "rm"
                    | "rmdir"
                    | "delete"
                    | "remove"
                    | "truncate"
                    | "vim"
                    | "nano"
                    | "source"
                    | "less"
                    | "more"
                    | "head"
                    | "tail"
                    | "grep"
                    | "find"
                    | "tar"
                    | "zip"
                    | "curl"
                    | "scp"
            );
            if token.split('/').any(|component| match component {
                ".env" | ".git" => file_action || command_position,
                ".zshrc" | ".zprofile" | ".bash_profile" | ".bashrc" | "launchagents" => true,
                _ => false,
            }) {
                return Risk::Blocked;
            }
            match executable {
                "sudo" | "doas" | "su" | "dd" | "shutdown" | "reboot" | "poweroff" | "halt"
                | "chown" | "chmod" | "crontab" | "osascript" | "launchctl" | "kextload"
                | "nvram" | "eval" | "sh" | "zsh" | "fish" | "powershell" | "cmd.exe" => {
                    return Risk::Blocked;
                }
                "bash"
                    if command_position
                        || token.contains('/')
                        || words.clone().next().is_some_and(|w| w.starts_with('-')) =>
                {
                    return Risk::Blocked;
                }
                name if name.starts_with("mkfs") => return Risk::Blocked,
                "rm" | "rmdir" | "delete" | "del" | "erase" | "remove-item" | "truncate" => {
                    destructive = true
                }
                "git" => {
                    let mut tail = words.clone();
                    if tail.any(|word| {
                        matches!(word, "push" | "reset" | "clean" | "rebase" | "restore")
                    }) {
                        destructive = true
                    }
                }
                _ => {}
            }
            command_position = matches!(executable, "env" | "exec" | "command" | "run" | "xargs")
                || command_position && (token.contains('=') || token.starts_with('-'));
        }
    }
    if destructive || normalized.contains([';', '|', '&', '\n', '\r', '`', '>', '<', '$']) {
        Risk::Destructive
    } else {
        Risk::ModifiesState
    }
}

fn assess(action: &Action) -> Risk {
    match action {
        Action::CodingAgent { instruction, .. } => command_risk(instruction),
        Action::Computer {
            server,
            tool,
            arguments,
        } => {
            if server.trim().is_empty()
                || server.contains(char::is_control)
                || tool.trim().is_empty()
                || tool.contains(char::is_control)
            {
                return Risk::Blocked;
            }
            let mut keys = HashSet::new();
            let mut risk = match command_risk(tool) {
                Risk::Blocked => return Risk::Blocked,
                Risk::Destructive => Risk::Destructive,
                _ if matches!(
                    tool.trim().to_ascii_lowercase().as_str(),
                    "remove" | "run_command" | "shell" | "execute"
                ) =>
                {
                    Risk::Destructive
                }
                _ => Risk::ModifiesState,
            };
            for (key, value) in arguments {
                if key.trim().is_empty() || key.contains(char::is_control) || !keys.insert(key) {
                    return Risk::Blocked;
                }
                match command_risk(value) {
                    Risk::Blocked => return Risk::Blocked,
                    Risk::Destructive => risk = Risk::Destructive,
                    _ => {}
                }
            }
            risk
        }
    }
}

pub struct Actions<'a> {
    mode: PermissionMode,
    mcp: &'a dyn McpHealth,
    executor: &'a dyn ActionExecutor,
    state: AssistState,
    health: Option<ServerHealth>,
    used: HashSet<OperationId>,
}

impl<'a> Actions<'a> {
    pub fn new(
        mode: PermissionMode,
        mcp: &'a dyn McpHealth,
        executor: &'a dyn ActionExecutor,
    ) -> Self {
        Self {
            mode,
            mcp,
            executor,
            state: AssistState::Idle,
            health: None,
            used: HashSet::new(),
        }
    }

    pub fn state(&self) -> AssistState {
        self.state.clone()
    }

    pub fn health(&self) -> Option<ServerHealth> {
        self.health
    }

    async fn check(&mut self, action: &Action) -> Result<(), AssistError> {
        self.health = None;
        if let Action::Computer { server, tool, .. } = action {
            let health = match self.mcp.check(server.clone(), tool.clone()).await {
                Ok(health) => health,
                Err(AssistError::Cancelled) => return Err(AssistError::Cancelled),
                Err(_) => ServerHealth::Unreachable,
            };
            self.health = Some(health);
            if health != ServerHealth::Ready {
                return Err(AssistError::UnhealthyServer);
            }
        }
        Ok(())
    }

    pub async fn propose(
        &mut self,
        operation: OperationId,
        action: Action,
    ) -> Result<(), AssistError> {
        if matches!(self.state, AssistState::AwaitingApproval(_)) || !self.used.insert(operation) {
            return Err(AssistError::Unauthorized);
        }
        self.state = AssistState::Idle;
        self.health = None;
        let risk = assess(&action);
        let automatic = match (self.mode, risk) {
            (_, Risk::Blocked) => return Err(AssistError::Unauthorized),
            (_, Risk::ReadOnly) => true,
            (PermissionMode::Plan, _) => return Err(AssistError::Unauthorized),
            (_, Risk::Destructive) => false,
            (PermissionMode::BypassPermissions, _) => true,
            (PermissionMode::AcceptEdits, _) => matches!(action, Action::CodingAgent { .. }),
            _ => false,
        };
        self.check(&action).await?;
        let proposal = ActionProposal {
            operation,
            action,
            risk,
        };
        if automatic {
            self.execute(proposal, Authorization::Policy).await
        } else {
            self.state = AssistState::AwaitingApproval(proposal);
            Ok(())
        }
    }

    fn take(&mut self, operation: OperationId) -> Result<ActionProposal, AssistError> {
        if !matches!(&self.state, AssistState::AwaitingApproval(p) if p.operation == operation) {
            return Err(AssistError::Unauthorized);
        }
        let AssistState::AwaitingApproval(proposal) =
            std::mem::replace(&mut self.state, AssistState::Idle)
        else {
            unreachable!()
        };
        Ok(proposal)
    }

    pub async fn confirm(&mut self, operation: OperationId) -> Result<(), AssistError> {
        let proposal = self.take(operation)?;
        self.check(&proposal.action).await?;
        self.execute(proposal, Authorization::UserConfirmed).await
    }

    pub fn reject(&mut self, operation: OperationId) -> Result<(), AssistError> {
        self.take(operation).map(drop)
    }

    async fn execute(
        &mut self,
        proposal: ActionProposal,
        authorization: Authorization,
    ) -> Result<(), AssistError> {
        let operation = proposal.operation;
        let output = self
            .executor
            .execute(AuthorizedAction {
                proposal,
                authorization,
            })
            .await?;
        self.state = AssistState::ActionCompleted { operation, output };
        Ok(())
    }
}
