/// Volcengine ASR authentication mode (legacy AppId/Token pair or single X-Api-Key).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VolcengineAuthMode {
    AppIdToken,
    ApiKey,
}

impl VolcengineAuthMode {
    pub fn parse(s: &str) -> Self {
        match s {
            "api_key" => Self::ApiKey,
            _ => Self::AppIdToken,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::AppIdToken => "app_id_token",
            Self::ApiKey => "api_key",
        }
    }

    /// Whether the credentials required by the current mode are complete.
    pub fn auth_ok(&self, app_id: &str, secret: &str) -> bool {
        let app_id_ok = match self {
            Self::AppIdToken => !app_id.trim().is_empty(),
            Self::ApiKey => true,
        };
        app_id_ok && !secret.trim().is_empty()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VolcengineService {
    #[default]
    Standard,
    AgentPlan,
}

impl VolcengineService {
    pub fn parse(value: &str) -> Result<Self, &'static str> {
        match value.trim() {
            "" | "standard" => Ok(Self::Standard),
            "agent_plan" => Ok(Self::AgentPlan),
            _ => Err("volcengineServiceInvalid"),
        }
    }

    pub fn auth_mode(self, configured: VolcengineAuthMode) -> VolcengineAuthMode {
        match self {
            Self::Standard => configured,
            Self::AgentPlan => VolcengineAuthMode::ApiKey,
        }
    }
}
