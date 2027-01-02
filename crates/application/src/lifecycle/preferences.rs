use super::*;
use openless_assist_contract::SearchSettings;
use openless_credentials_contract::{ProtectedInput, SecretPurpose};

impl Core {
    pub async fn diagnose(&self, job: &Job, q: Diagnostic) -> crate::Outcome {
        if q == Diagnostic::Cursor && !self.document_allowed().await {
            return Err(Host(PlatformError::PermissionDenied));
        }
        let result = match q {
            Diagnostic::Hotwords => {
                let library = self.library_state().await?;
                let settings = self.preferences.borrow();
                DiagnosticResult::Hotwords(openless_domain_knowledge::active_terms(
                    &library,
                    settings.as_ref().and_then(|p| p.capture.language.as_ref()),
                ))
            }
            Diagnostic::RetryHotkeys => {
                self.speech
                    .send(job, crate::dictation::Input::RetryHotkeys)
                    .await?;
                job.wait(self.ports.lifecycle.diagnostics.diagnose(q))
                    .await?
                    .map_err(Host)?
            }
            _ => job
                .wait(self.ports.lifecycle.diagnostics.diagnose(q))
                .await?
                .map_err(Host)?,
        };
        Ok(OperationOutput::Diagnostic(result))
    }
    pub async fn configure_search(
        &self,
        job: &Job,
        revision: Revision,
        mut search: SearchSettings,
        secret: Option<ProtectedInput>,
    ) -> ResultOf {
        use OperationError::{Assist, Credentials};
        let mut lock = self.lifecycle.lock().await;
        let life = lock.as_mut().ok_or(OperationError::Unavailable)?;
        let current = &life.startup.preferences;
        if current.revision != revision {
            return Err(OperationError::Conflict {
                current: current.revision,
            });
        }
        let mut next = current.settings.clone();
        let old = &next.desktop.search;
        if secret.is_none()
            && search.credential.is_some()
            && (search.credential != old.credential
                || search.endpoint != old.endpoint
                || search.service != old.service)
        {
            return Err(InvalidInput);
        }
        self.ports
            .assistance
            .search
            .validate(&search)
            .map_err(Assist)?;
        use openless_assist_contract::SearchService::*;
        let paid = matches!(search.service, Tavily | Brave | Hybrid);
        if paid && secret.is_none() && search.credential.is_none() {
            return Err(InvalidInput);
        }
        if !paid && (secret.is_some() || search.credential.is_some()) {
            return Err(InvalidInput);
        }
        let vault = &self.ports.storage.credentials;
        let staged = if let Some(input) = secret {
            let key = vault
                .stage(SecretPurpose::SearchProvider, input)
                .await
                .map_err(Credentials)?;
            search.credential = Some(key.clone());
            Some(key)
        } else {
            None
        };
        next.desktop.search = search;
        let result = async {
            job.check()?;
            life.propose(self, job, revision, next)?;
            life.confirm(self, job, job.id).await
        }
        .await;
        if result.is_err()
            && let Some(key) = staged
        {
            vault.remove(key).await.map_err(Credentials)?;
        }
        life.publish(self);
        result
    }
}
