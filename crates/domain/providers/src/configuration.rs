//! Apply ordering within one role. Other roles keep both their priorities and IDs.
use openless_providers_contract::*;
use openless_values::ChannelId;

fn ordered(config: &mut ProviderConfiguration, role: ProviderRole) -> Vec<&mut Channel> {
    let mut rows: Vec<_> = config
        .channels
        .iter_mut()
        .filter(|c| c.role == role)
        .collect();
    rows.sort_by_key(|c| c.priority);
    rows
}

fn prioritize(rows: Vec<&mut Channel>) -> Result<(), ChannelStoreError> {
    if rows.len() > usize::from(u16::MAX) {
        return Err(ChannelStoreError::InvalidConfiguration);
    }
    for (index, channel) in rows.into_iter().enumerate() {
        channel.priority = index as u16;
    }
    Ok(())
}

pub fn move_channel(
    config: &mut ProviderConfiguration,
    source: ChannelId,
    target: ChannelId,
) -> Result<(), ChannelStoreError> {
    let missing = ChannelStoreError::InvalidConfiguration;
    let role = config
        .channels
        .iter()
        .find(|c| c.id == source)
        .ok_or(missing)?
        .role;
    let mut rows = ordered(config, role);
    let from = rows.iter().position(|c| c.id == source).ok_or(missing)?;
    let to = rows.iter().position(|c| c.id == target).ok_or(missing)?;
    let moved = rows.remove(from);
    rows.insert(to, moved);
    prioritize(rows)
}

/// A channel added at the end has no assigned priority until the core accepts it.
pub fn assign_pending(config: &mut ProviderConfiguration) -> Result<(), ChannelStoreError> {
    while let Some(role) = config
        .channels
        .iter()
        .find(|row| row.priority == u16::MAX)
        .map(|c| c.role)
    {
        prioritize(ordered(config, role))?;
    }
    Ok(())
}

pub fn activate_local(
    config: &mut ProviderConfiguration,
    model: LocalModelId,
    name: String,
    new_id: ChannelId,
) -> Result<(), ChannelStoreError> {
    let selected = ChannelTarget::LocalAsr { model };
    let id = if let Some(row) = config
        .channels
        .iter_mut()
        .find(|c| c.role == ProviderRole::Asr && c.target == selected)
    {
        row.enabled = true;
        row.id
    } else {
        if config.channels.iter().any(|c| c.id == new_id) {
            return Err(ChannelStoreError::InvalidConfiguration);
        }
        config.channels.push(Channel {
            id: new_id,
            name,
            role: ProviderRole::Asr,
            target: selected,
            enabled: true,
            priority: u16::MAX,
        });
        new_id
    };
    let first = ordered(config, ProviderRole::Asr)
        .first()
        .ok_or(ChannelStoreError::InvalidConfiguration)?
        .id;
    move_channel(config, id, first)
}

/// An already-published credential is valid only for its original request
/// destination and authorization mode. Persistence also rejects retired handles.
pub fn validate_binding(
    previous: &ProviderConfiguration,
    next: &Channel,
) -> Result<(), ChannelStoreError> {
    let ChannelTarget::Cloud(target) = &next.target else {
        return Ok(());
    };
    let invalid = ChannelStoreError::InvalidConfiguration;
    let compatible = |old: &Channel| {
        let ChannelTarget::Cloud(active) = &old.target else {
            return false;
        };
        old.id == next.id
            && old.role == next.role
            && active.service == target.service
            && active.endpoint == target.endpoint
            && active.advanced.headers == target.advanced.headers
            && active.advanced.realtime.auth_mode == target.advanced.realtime.auth_mode
            && active.advanced.volc_agent_plan == target.advanced.volc_agent_plan
            && active.advanced.volc_dual_auth == target.advanced.volc_dual_auth
    };
    if let Some(key) = &target.credential {
        if target.service.is_oauth() != (key.account_channel() == Some(next.id))
            || (!target.service.is_oauth() && key.account_channel().is_some())
            || previous.channels.iter().any(|old| {
                matches!(&old.target,ChannelTarget::Cloud(c) if c.credential.as_ref()==Some(key))
                    && !compatible(old)
            })
        {
            return Err(invalid);
        }
    } else if next.enabled && !target.service.is_oauth() {
        // A preserved, previously unconfigured service may remain in a legacy
        // profile while an unrelated channel changes. It cannot be redirected.
        let unchanged = previous.channels.iter().any(|old| {
            compatible(old)
                && old.enabled
                && matches!(&old.target,ChannelTarget::Cloud(c) if c.credential.is_none())
        });
        let service = if target.service.0 == "xfyun" {
            "iflytek"
        } else {
            &target.service.0
        };
        if !unchanged
            && crate::CATALOG.iter().any(|d| {
                d.service == service
                    && d.role == next.role
                    && !matches!(d.auth, Auth::Optional | Auth::Local)
            })
        {
            return Err(invalid);
        }
    }
    Ok(())
}
