use openless_providers_contract::{
    ProviderConnection, ProviderError, ProviderModel, ProviderRole, ProviderTransport,
};
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PermissionMode {
    Plan,
    Default,
    AcceptEdits,
    BypassPermissions,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Agent {
    Claude,
    OpenCode,
    Codex,
    Dsh,
}

impl Agent {
    /// Inspect the configured tool's host-supplied version response. No process
    /// or filesystem access is required to classify the response.
    pub fn detect(service: &str, version: &str) -> Option<Self> {
        let agent = match service.trim() {
            "claude-code-cli" => Self::Claude,
            "opencode-cli" => Self::OpenCode,
            "codex-cli" => Self::Codex,
            "dsh-cli" => Self::Dsh,
            _ => return None,
        };
        let valid = version.lines().next()?.split_whitespace().any(|word| {
            let core = word
                .trim_start_matches('v')
                .split(['-', '+'])
                .next()
                .unwrap_or_default();
            let mut parts = core.split('.');
            (0..3).all(|_| parts.next().is_some_and(|p| p.parse::<u32>().is_ok()))
                && parts.next().is_none()
        });
        valid.then_some(agent)
    }

    pub fn voice_mode(self, mode: PermissionMode) -> PermissionMode {
        use PermissionMode::*;
        match (self, mode) {
            (Self::Codex | Self::Dsh, BypassPermissions | Default) => Plan,
            (_, BypassPermissions) => AcceptEdits,
            _ => mode,
        }
    }

    pub async fn inspect(
        self,
        provider: &dyn ProviderTransport,
        connection: ProviderConnection,
    ) -> Result<Vec<ProviderModel>, ProviderError> {
        if connection.role != ProviderRole::LanguageModel {
            return Err(ProviderError::InvalidConfiguration);
        }
        provider.probe(connection.clone()).await?;
        let models = provider.list_models(connection).await?;
        let mut seen = HashSet::new();
        Ok(models
            .into_iter()
            .filter(|model| {
                let id = model.id.0.as_str();
                !id.is_empty()
                    && !id.contains(char::is_whitespace)
                    && (self != Self::OpenCode
                        || id.split_once('/').is_some_and(|(provider, model)| {
                            !provider.is_empty() && !model.is_empty()
                        }))
                    && model.roles.contains(&ProviderRole::LanguageModel)
                    && seen.insert(id.to_owned())
            })
            .collect())
    }
}
