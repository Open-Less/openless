//! Assist sessions produce provider work for the application to route. Hosts own
//! capture, model transport and mutation. Session state never exposes live approvals.
mod actions;
mod agent;
mod conversation;
mod selection;
mod voice;

pub use actions::{Actions, command_risk};
pub use agent::{Agent, PermissionMode};
pub use conversation::{Answer, Conversation};
pub use selection::Selection;
pub use voice::{VoiceControl, VoiceEffect};

use openless_providers_contract::{MessageRole, ProviderContent, ProviderMessage};

fn message(role: MessageRole, text: impl Into<String>) -> ProviderMessage {
    ProviderMessage {
        role,
        content: vec![ProviderContent::Text(text.into())],
    }
}
