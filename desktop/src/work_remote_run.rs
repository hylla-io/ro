//! The lead's run for work another of the owner's computers asked for: the same
//! lead on the same models, with public pages, one search engine and nothing of
//! the person here ([`ro_app::work_lead::remote`]). It lives in a work made for
//! this run alone. Nothing here writes a log: what a run was asked and what it
//! found stay out of every one.

use super::lead::{self, NoSearch};
use super::WorkProviders;
use crate::sync_runs::host::{Later, RemoteLead, Running};
use ro_app::work_lead::remote::{RemoteEnd, RemoteModels, RemoteRun, ResolvedNames};
use ro_app::work_lead::{scratch, WorkLeadService};
use ro_core::ids::ProfileId;
use ro_core::work::runtime::{WorkAgentGrantV1, WorkExecutionLimits, WorkRuntimeIntent};
use ro_core::work::search::{WorkPublicSearchProvider, WorkSearchProvider};
use ro_core::work::{WorkCommandId, WorkError, WorkId, WorkRevision};
use ro_sync::household::runs::scratch as noted;
use ro_sync::sidecar::Sidecar;
use ro_sync::Zeroizing;
use std::future::Future;
use std::sync::Arc;

/// The application, as the runs of other computers use it.
pub(crate) struct AppLead {
    shell: ro_app::Handle,
    providers: Arc<WorkProviders>,
    names: Arc<ResolvedNames>,
}

/// Does `act` with this computer's sync file, off the async threads.
async fn with_notes<T: Send + 'static>(
    act: impl FnOnce(&Sidecar) -> Option<T> + Send + 'static,
) -> Option<T> {
    tokio::task::spawn_blocking(move || crate::sync_settings::sidecar().and_then(|file| act(&file)))
        .await
        .ok()
        .flatten()
}

/// The profile in front, when it keeps what it does: a private window's never
/// works for others.
async fn binding(shell: &ro_app::Handle) -> Result<ro_app::AgentWorkProfileBinding, WorkError> {
    let binding = lead::binding(shell).await?;
    if binding.storage_class() == ro_agentic::ContextProfileStorageClass::Durable {
        Ok(binding)
    } else {
        Err(WorkError::ProfileUnavailable)
    }
}

/// The engine's results page, and no search that is billed apart.
async fn search(models: &RemoteModels) -> Box<dyn WorkPublicSearchProvider> {
    let (engine, template) = lead::search_engine().await;
    match ro_agentic::BrowserSearch::try_new(engine, &template) {
        Ok(browser) => Box::new(browser),
        Err(_) => Box::new(NoSearch::for_models(models.models())),
    }
}

/// The client pages are read with, over the gated models only.
fn page_client(models: &RemoteModels) -> Option<ro_agentic::AgentProviderModelClient> {
    let models = models.models();
    [&models.page, &models.lead].into_iter().find_map(|model| {
        ro_agentic::AgentProviderModelClient::try_new(&model.entry, model.client.clone()).ok()
    })
}

fn begin(
    work: WorkId,
    expected_revision: WorkRevision,
    micro_usd: u64,
) -> ro_ipc::work::WorkCommandV1 {
    ro_ipc::work::WorkCommandV1 {
        version: 1,
        work,
        expected_revision,
        command: WorkCommandId::generate(),
        intent: WorkRuntimeIntent::BeginAgent {
            grant: WorkAgentGrantV1 {
                no_usage_charge: false,
                draft: None,
                // The run puts the search it has here.
                provider: WorkSearchProvider::OpenAi,
                model: ro_core::work::search::PUBLIC_SEARCH_MODEL.into(),
                max_turns: u8::MAX,
                max_steps: u8::MAX,
                browse_hops: 1,
                folders: Vec::new(),
                accounts: Vec::new(),
                private: true,
                lead: None,
                skill: None,
                search_fallback: None,
            },
            limits: WorkExecutionLimits {
                model_tokens: 1_000_000,
                cost_micro_usd: u32::try_from(micro_usd).unwrap_or(u32::MAX).min(10_000_000),
                operations: 256,
                timeout_seconds: 1_800,
                max_workers: 1,
            },
        },
    }
}

impl AppLead {
    pub(crate) fn new(
        shell: ro_app::Handle,
        providers: Arc<WorkProviders>,
        names: ResolvedNames,
    ) -> Self {
        Self {
            shell,
            providers,
            names: Arc::new(names),
        }
    }

    /// Whether the profile in front has a model for the lead. None while there
    /// is no such profile. The Keychain is asked only when `look` and only when
    /// nobody knows yet which keys there are.
    pub(crate) async fn has_model(&self, look: bool) -> Option<bool> {
        let profile = binding(&self.shell).await.ok()?.profile();
        match ro_app::work_models::lead_ready(profile) {
            Some(ready) => Some(ready),
            None if look => Some(ro_app::work_models::ready(profile).await),
            None => Some(false),
        }
    }

    /// Whether this Mac can tell which pages are public: not behind a proxy.
    pub(crate) async fn can_tell(&self) -> bool {
        self.names.can_tell().await
    }

    async fn work(
        self: Arc<Self>,
        work: WorkId,
        text: Zeroizing<String>,
        remote: RemoteRun,
    ) -> Result<RemoteEnd, WorkError> {
        if !self.can_tell().await {
            // The proxy came after the last look. It could open no page: nothing is
            // spent on finding that out.
            return Err(WorkError::Unavailable);
        }
        let binding = binding(&self.shell).await?;
        let profile = binding.profile();
        let Some(models) = lead::models(profile).await else {
            return Ok(RemoteEnd::ModelFailed);
        };
        let models = remote.gate(&models);
        let page = page_client(&models).ok_or(WorkError::Unavailable)?;
        let search = search(&models).await;
        // Noted first: a crash after this leaves nothing nobody knows of.
        let note = noted::ScratchWork {
            work: work.to_string(),
            profile: profile.to_string(),
        };
        with_notes(move |file| noted::note(file, &note).ok())
            .await
            .ok_or(WorkError::Unavailable)?;
        let revision = scratch::create(&self.shell, profile, work, &text).await?;
        drop(text);
        let callback = self.shell.callback_handle();
        let providers = &self.providers;
        WorkLeadService::new(self.shell.clone())
            .run_remote(
                profile,
                begin(work, revision, remote.limit()),
                models,
                search.as_ref(),
                move |probe, request| {
                    let (providers, callback) = (providers.clone(), callback.clone());
                    let page = page.clone();
                    async move {
                        // The catalog model is unused, as in the person's own runs.
                        let mut settings =
                            ro_work_composition::durable_runtime::WorkBrowserAdapterSettings::new(
                                binding,
                                ro_agent_controller::AgentBrowserModel::Gpt6Luna,
                                ro_app::AgentWorkApplicationConfig::new(
                                    ro_agent_runtime::AgentRuntimeConfig::STANDARD,
                                    ro_agentic::AgentProviderTransportConfig::STANDARD,
                                ),
                                ro_agent_controller::AgentBrowserModelAccess::Chosen(page),
                            );
                        settings.decisions =
                            ro_work_composition::durable_runtime::WorkDecisionPreference::Disabled;
                        settings.nobody_there = true;
                        providers
                            .browser
                            .run_agent_step(&callback, &probe, request, settings)
                            .await
                    }
                },
                self.names.clone(),
                remote,
            )
            .await
    }

    async fn sweep(self: Arc<Self>, running: Running) {
        let left = with_notes(|file| noted::left(file).ok()).await;
        sweep_by(
            left.unwrap_or_default(),
            running,
            |profile, id| scratch::discard(&self.shell, profile, id),
            |work| async move {
                with_notes(move |file| noted::forget(file, &work).ok()).await;
            },
        )
        .await;
    }
}

/// Deletes each work in `left` that is not `running`, and forgets what is gone.
async fn sweep_by<D, F>(
    left: Vec<noted::ScratchWork>,
    running: Running,
    discard: impl Fn(ProfileId, WorkId) -> D,
    forget: impl Fn(String) -> F,
) where
    D: Future<Output = Result<(), WorkError>>,
    F: Future<Output = ()>,
{
    for noted::ScratchWork { work, profile } in left {
        let ids = WorkId::parse(&work).zip(ProfileId::parse(&profile));
        if let Some((id, profile)) = ids {
            // One that fails stays noted, for the next look.
            if running(id) || discard(profile, id).await.is_err() {
                continue;
            }
        }
        forget(work).await;
    }
}

impl RemoteLead for AppLead {
    fn run(
        self: Arc<Self>,
        work: WorkId,
        text: Zeroizing<String>,
        remote: RemoteRun,
    ) -> Later<RemoteEnd> {
        Box::pin(async move {
            // Which error it was says nothing the group should hear.
            self.work(work, text, remote)
                .await
                .unwrap_or(RemoteEnd::Failed)
        })
    }

    fn clean(self: Arc<Self>, running: Running) -> Later<()> {
        Box::pin(self.sweep(running))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[tokio::test]
    async fn a_sweep_deletes_what_is_left_and_forgets_only_what_is_gone() {
        let dir = tempfile::tempdir().unwrap();
        let file = Sidecar::open(dir.path()).unwrap();
        let profile = ProfileId::generate();
        let [gone, runs, fails] = [(); 3].map(|()| WorkId::generate());
        let names = [gone, runs, fails].map(|id| id.to_string());
        for work in names.iter().map(String::as_str).chain(["no id"]) {
            let work = noted::ScratchWork {
                work: work.into(),
                profile: profile.to_string(),
            };
            noted::note(&file, &work).unwrap();
        }
        let tried = RefCell::new(Vec::new());
        let sweep = |fail: Option<WorkId>| {
            sweep_by(
                noted::left(&file).unwrap(),
                Box::new(move |id| id == runs),
                move |of, id| {
                    assert_eq!(of, profile);
                    std::future::ready(match Some(id) == fail {
                        true => Err(WorkError::Unavailable),
                        false => Ok(()),
                    })
                },
                |work| {
                    tried.borrow_mut().push(work.clone());
                    noted::forget(&file, &work).unwrap();
                    std::future::ready(())
                },
            )
        };
        let left = || -> Vec<String> {
            let left = noted::left(&file).unwrap();
            left.into_iter().map(|noted| noted.work).collect()
        };
        sweep(Some(fails)).await;
        assert_eq!(*tried.borrow(), [names[0].clone(), "no id".into()]);
        assert_eq!(left(), names[1..]);
        // The next look tries again, and still leaves what runs.
        sweep(None).await;
        assert_eq!(left(), names[1..2]);
    }
}
