//! The work a remote run lives in: made for that run alone, and gone when it
//! is over. A run needs a stored work for its steps, so the request text is in
//! the profile's database while the run goes on, and no longer.
use std::time::Duration;

use ro_core::ids::ProfileId;
use ro_core::work::{port::*, runtime::*, *};

/// How often a delete is tried while the run's own last write is on its way.
const TRIES: u32 = 20;
const ANSWER: Duration = Duration::from_secs(10);

async fn ask(
    handle: &crate::Handle,
    profile: ProfileId,
    request: WorkRequest,
) -> Result<WorkReply, WorkError> {
    let sent = crate::work_runtime::admitted(|| {
        handle.submit_owned_work_runtime(request.clone(), profile)
    })
    .await?;
    let answer = tokio::time::timeout(ANSWER, sent)
        .await
        .map_err(|_| WorkError::OutcomeUnknown)??;
    if answer.profile != profile {
        return Err(WorkError::ProfileUnavailable);
    }
    Ok(answer.reply)
}

/// Makes the work `id` with the request `text`. The caller notes `id` first, so
/// that a crash leaves nothing nobody knows of.
pub async fn create(
    handle: &crate::Handle,
    profile: ProfileId,
    id: WorkId,
    text: &str,
) -> Result<WorkRevision, WorkError> {
    ask(
        handle,
        profile,
        WorkRequest::Create {
            author: WorkAuthor::User,
            id,
            objective: text.to_owned(),
        },
    )
    .await?;
    Ok(WorkRevision::INITIAL)
}

/// Deletes the work `id` with everything it kept. A run of it that a crash or
/// an abort left open is closed first. A work that is not there is deleted.
pub async fn discard(
    handle: &crate::Handle,
    profile: ProfileId,
    id: WorkId,
) -> Result<(), WorkError> {
    let mut last = WorkError::Conflict;
    for attempt in 0..TRIES {
        if attempt > 0 {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        match discard_once(handle, profile, id).await {
            Ok(true) | Err(WorkError::NotFound) => return Ok(()),
            Ok(false) => {}
            // The revision moved, or a driver is only now letting go.
            Err(error @ (WorkError::Conflict | WorkError::Invalid | WorkError::Capacity)) => {
                last = error;
            }
            Err(error) => return Err(error),
        }
    }
    Err(last)
}

/// One step towards the delete. True once it is done.
async fn discard_once(
    handle: &crate::Handle,
    profile: ProfileId,
    id: WorkId,
) -> Result<bool, WorkError> {
    let WorkReply::Runtime(state) = ask(handle, profile, WorkRequest::RuntimeRead { id }).await?
    else {
        return Err(WorkError::Unavailable);
    };
    let expected = state.work.revision;
    let open = state
        .executions
        .iter()
        .find(|execution| !execution.status.terminal());
    if let Some(open) = open {
        ask(
            handle,
            profile,
            WorkRequest::RuntimeCommand {
                id,
                expected,
                command: WorkCommandId::generate(),
                intent: WorkRuntimeIntent::AcknowledgeInterruption { execution: open.id },
            },
        )
        .await?;
        return Ok(false);
    }
    ask(handle, profile, WorkRequest::Delete { id, expected }).await?;
    Ok(true)
}
