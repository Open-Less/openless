use super::*;
impl Lifecycle {
    pub(super) async fn updates(
        &mut self,
        core: &Core,
        job: &Job,
        command: LifecycleCommand,
    ) -> ResultOf {
        let p = &core.ports.lifecycle;
        let result = match command {
            LifecycleCommand::CheckUpdates | LifecycleCommand::CheckChannel(_) => {
                let channel = match command {
                    LifecycleCommand::CheckChannel(channel) => channel,
                    _ => self
                        .startup
                        .preferences
                        .settings
                        .desktop
                        .effective_update_channel(&core.options.version),
                };
                let policy = core.options.releases.for_channel(channel);
                self.release = None;
                self.update = UpdateState::Checking;
                self.publish(core);
                let latest = job.wait(policy.latest(&*p.updates)).await;
                match latest {
                    Ok(Ok(Some(release))) => {
                        self.update = UpdateState::Available {
                            version: release.version.clone(),
                        };
                        self.release = Some((release, channel));
                        core.notify(Notification::UpdateAvailable).await;
                        return Ok(());
                    }
                    Ok(value) => value.map(|_| ()),
                    Err(error) => {
                        self.update = UpdateState::Idle;
                        return Err(error);
                    }
                }
            }
            LifecycleCommand::InstallUpdate { version } => {
                let (update, channel) = self
                    .release
                    .as_ref()
                    .filter(|(v, _)| v.version == version)
                    .ok_or(InvalidInput)?;
                job.commit()?;
                self.update = UpdateState::Installing;
                self.publish(core);
                let result = p
                    .installer
                    .verify_and_install(update.clone(), *channel)
                    .await;
                if result == Err(UpdateError::Offline) {
                    self.update = UpdateState::Available { version };
                    return Err(OperationError::Update(UpdateError::Offline));
                }
                self.release = None;
                result
            }
            _ => unreachable!(),
        };
        self.update = match result {
            Ok(()) => UpdateState::Idle,
            Err(e) => UpdateState::Failed(e),
        };
        result.map_err(OperationError::Update)
    }
}
