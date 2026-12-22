//! The cookie-banner list on the Mac: compiled once a page whose room turns
//! it on is open, never before, and handed to the engine, which attaches it
//! to those pages (`zephium_engine` `host::optional_lists`).
//!
//! It uses the list as bundled with this release. Nothing is fetched for it:
//! the list's own updater (`ManagedBlocker::with_optional_updates`) is not
//! started here yet.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use zephium_blocker::CompiledArtifactCacheConfig;
use zephium_blocker_service::ManagedBlocker;
use zephium_core::blocker::{BlockerConfig, ContentPolicyGeneration, ContentRules};
use zephium_core::ids::ProfileId;
use zephium_core::ports::blocker::{BlockerCompileOutcome, BlockerCompiler, BlockerDispatch};

/// The list's compiled-artifact cache, apart from the base lists' own.
const COMPILED_CACHE_DIRECTORY: &str = "blocker-compiled-optional-v1";
/// How long a compile of the list may take before it counts as failed.
const COMPILE_LIMIT: Duration = Duration::from_secs(60);
const SHUTDOWN_LIMIT: Duration = Duration::from_secs(5);

/// Where the list stands in this run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Made {
    /// Not asked for yet, or the last try failed.
    No,
    Making,
    Done,
}

/// Whether a page's demand starts a compile now: only when it is wanted and
/// nothing has made it, or is making it, already.
fn starts(made: Made, wanted: bool) -> bool {
    wanted && made == Made::No
}

/// Registers with the engine: the first time an open page asks for the
/// list, it is compiled on a thread of its own and handed over.
pub(crate) fn start(engine: &Arc<zephium_engine::WebviewEngine>, data_dir: &Path) {
    let made = Arc::new(Mutex::new(Made::No));
    let weak = Arc::downgrade(engine);
    let cache = data_dir.join(COMPILED_CACHE_DIRECTORY);
    engine.set_optional_list_demand(Arc::new(move |wanted| {
        {
            let mut state = made.lock().unwrap_or_else(|p| p.into_inner());
            if !starts(*state, wanted) {
                return;
            }
            *state = Made::Making;
        }
        let (making, weak, cache) = (made.clone(), weak.clone(), cache.clone());
        let spawned = std::thread::Builder::new()
            .name("zephium-cookie-list".into())
            .spawn(move || {
                let outcome = compile(cache);
                let done = match outcome {
                    Ok(rules) => match weak.upgrade() {
                        Some(engine) => {
                            engine.set_optional_cookie_rules(rules);
                            Made::Done
                        }
                        None => Made::Done,
                    },
                    Err(reason) => {
                        eprintln!("content blocker: the cookie-banner list was not made: {reason}");
                        Made::No
                    }
                };
                *making.lock().unwrap_or_else(|p| p.into_inner()) = done;
            });
        if let Err(error) = spawned {
            eprintln!("content blocker: the cookie-banner list thread did not start: {error}");
            *made.lock().unwrap_or_else(|p| p.into_inner()) = Made::No;
        }
    }));
}

/// The bundled list compiled for WebKit, by a blocker of its own that lives
/// only for this compile.
fn compile(cache: PathBuf) -> Result<Arc<ContentRules>, String> {
    let seed =
        crate::blocker_service::bundled_optional_release_seed().map_err(|e| e.to_string())?;
    let cache = CompiledArtifactCacheConfig::new(cache).map_err(|e| e.to_string())?;
    let service = ManagedBlocker::with_release_seed(seed, cache).map_err(|e| e.to_string())?;
    let (sent, outcome) = std::sync::mpsc::sync_channel(1);
    let dispatch = service.compile(
        ProfileId::from(1),
        ContentPolicyGeneration::new(1).expect("generation one is nonzero"),
        BlockerConfig { enabled: true },
        Box::new(move |outcome| {
            let _ = sent.send(outcome);
        }),
    );
    let result = match dispatch {
        BlockerDispatch::Scheduled => match outcome.recv_timeout(COMPILE_LIMIT) {
            Ok(BlockerCompileOutcome::Compiled(rules)) => Ok(rules),
            Ok(BlockerCompileOutcome::Failed(failure)) => Err(format!("{failure:?}")),
            Err(_) => Err("it took too long".to_owned()),
        },
        other => Err(format!("{other:?}")),
    };
    let _ = service.shutdown_until(Instant::now() + SHUTDOWN_LIMIT);
    drop(service);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_is_made_once_and_only_when_a_page_wants_it() {
        for (made, wanted, want) in [
            (Made::No, false, false),
            (Made::No, true, true),
            (Made::Making, true, false),
            (Made::Done, true, false),
            (Made::Done, false, false),
        ] {
            assert_eq!(starts(made, wanted), want, "{made:?} wanted={wanted}");
        }
    }
}
