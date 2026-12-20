//! Clearing browsing data and managing the sites that hold it, for the
//! focused persistent profile only.
//!
//! One clear fans out to the store (history, the download list) and to each
//! engine store of the same profile (cookies and site data, the cache): the
//! profile's own and every sign-in set's, so what is deleted is gone from
//! all of them. It answers once every part has. A command on one page
//! reaches only that page's store. Nothing here names another profile, a
//! private window, Work's own website data or an extension's storage.

use std::sync::{Arc, Mutex};

use super::*;

use crate::api::BrowsingDataCompletion;
use zephium_core::browsing_data::{
    site_origin, EngineDataCall, EngineDataCompletion, EngineDataFailure, EngineDataKinds,
    EngineDataReply, EngineSite, MAX_SITE_ORIGINS,
};
use zephium_core::downloads::{DownloadCall, DownloadCompletion, DownloadResponse};
use zephium_core::logins::Jar;
use zephium_ipc::{
    BrowsingDataCall, BrowsingDataError, BrowsingDataRange, BrowsingDataResponse, HistoryCall,
    HistoryRange, HistoryResponse, SiteDataView,
};

/// The parts of one clear still running. The last to settle answers.
struct Join {
    remaining: usize,
    failure: Option<BrowsingDataError>,
    partial: bool,
    done: Option<BrowsingDataCompletion>,
}

/// How one part of a clear settled.
enum Part {
    Cleared,
    PartlyCleared,
    Failed(BrowsingDataError),
}

impl Join {
    fn new(parts: usize, done: BrowsingDataCompletion) -> Arc<Mutex<Self>> {
        Arc::new(Mutex::new(Self {
            remaining: parts,
            failure: None,
            partial: false,
            done: Some(done),
        }))
    }

    fn settle(join: &Arc<Mutex<Self>>, cleared: bool) {
        Self::settle_result(join, cleared.then_some(()).ok_or(BrowsingDataError::Failed));
    }

    fn settle_result(join: &Arc<Mutex<Self>>, result: Result<(), BrowsingDataError>) {
        Self::settle_part(join, result.map_or_else(Part::Failed, |()| Part::Cleared));
    }

    fn settle_part(join: &Arc<Mutex<Self>>, part: Part) {
        let mut state = join.lock().unwrap_or_else(|error| error.into_inner());
        match part {
            Part::Cleared => {}
            Part::PartlyCleared => state.partial = true,
            Part::Failed(error) => {
                state.failure.get_or_insert(error);
            }
        }
        state.remaining = state.remaining.saturating_sub(1);
        if state.remaining > 0 {
            return;
        }
        if let Some(done) = state.done.take() {
            let settled = if state.partial {
                BrowsingDataResponse::PartlyCleared
            } else {
                BrowsingDataResponse::Cleared
            };
            done.finish(state.failure.take().map_or(settled, error));
        }
    }
}

fn error(error: BrowsingDataError) -> BrowsingDataResponse {
    BrowsingDataResponse::Error { error }
}

fn failure(failure: EngineDataFailure) -> BrowsingDataError {
    match failure {
        EngineDataFailure::Failed => BrowsingDataError::Failed,
        EngineDataFailure::Unavailable | EngineDataFailure::Unsupported => {
            BrowsingDataError::Unavailable
        }
    }
}

/// The site a host belongs to: its registrable domain, or the host itself
/// for an address or a name with no known suffix.
fn site_of_host(host: &str) -> String {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host.parse::<std::net::IpAddr>().is_ok() || host.starts_with('[') {
        return host;
    }
    psl::domain(host.as_bytes())
        .filter(|domain| domain.suffix().is_known())
        .and_then(|domain| std::str::from_utf8(domain.as_bytes()).ok())
        .map_or(host.clone(), str::to_owned)
}

/// The hosts the engine named, as the sites a person recognises: one row per
/// registrable domain, with what any of its hosts holds.
fn sites_view(hosts: Vec<EngineSite>) -> Vec<SiteDataView> {
    let mut sites: std::collections::BTreeMap<String, SiteDataView> =
        std::collections::BTreeMap::new();
    for host in hosts {
        let site = site_of_host(&host.name);
        let view = sites.entry(site.clone()).or_insert(SiteDataView {
            site,
            cookies: false,
            storage: false,
        });
        view.cookies |= host.cookies;
        view.storage |= host.storage;
    }
    sites.into_values().collect()
}

/// One reply for several stores' site lists: each site once, with what any
/// store holds for it. A store that could not answer makes the list partial;
/// only when none could does the list fail.
fn merged_sites(replies: Vec<EngineDataReply>) -> BrowsingDataResponse {
    let mut hosts = Vec::new();
    let mut partial = false;
    let mut first_failure = None;
    let mut answered = false;
    for reply in replies {
        match reply {
            EngineDataReply::Sites {
                sites,
                partial: some,
            } => {
                answered = true;
                partial |= some;
                hosts.extend(sites);
            }
            EngineDataReply::Failed(why) => {
                partial = true;
                first_failure.get_or_insert(failure(why));
            }
            EngineDataReply::Cleared | EngineDataReply::PartlyCleared => {
                partial = true;
                first_failure.get_or_insert(BrowsingDataError::Failed);
            }
        }
    }
    if !answered {
        return error(first_failure.unwrap_or(BrowsingDataError::Failed));
    }
    BrowsingDataResponse::Sites {
        sites: sites_view(hosts),
        partial,
    }
}

fn range_start(range: BrowsingDataRange) -> Option<i64> {
    range
        .window_seconds()
        .map(|window| jiff::Timestamp::now().as_second() - window)
}

impl Shell {
    pub(super) fn browsing_data_call(
        &mut self,
        expected_profile: ProfileId,
        call: BrowsingDataCall,
        done: BrowsingDataCompletion,
    ) {
        let focused = self
            .windows
            .focused()
            .is_some_and(|window| window.profile == expected_profile);
        if !focused || !call.validate() || self.profile_deletion_quarantines(expected_profile) {
            done.finish(error(BrowsingDataError::Invalid));
            return;
        }
        let partition = match self
            .profiles
            .get(expected_profile)
            .map(|profile| profile.kind)
        {
            Some(ProfileKind::Named) => Partition::Persistent(expected_profile),
            Some(ProfileKind::Default) => Partition::Default(expected_profile),
            // A private window keeps nothing to clear, and its engine store is
            // never reachable from here.
            Some(ProfileKind::Incognito) => {
                done.finish(error(BrowsingDataError::Private));
                return;
            }
            None => {
                done.finish(error(BrowsingDataError::Invalid));
                return;
            }
        };
        match call {
            BrowsingDataCall::Clear {
                range,
                history,
                cookies,
                cache,
                downloads,
            } => self.clear_browsing_data(
                expected_profile,
                partition,
                range,
                [history, cookies, cache, downloads],
                done,
            ),
            BrowsingDataCall::Sites => {
                let stores = self.data_stores(partition);
                let gathered = Arc::new(Mutex::new((stores.len(), Vec::new(), Some(done))));
                for store in stores {
                    let gathered = gathered.clone();
                    self.engine.browsing_data_call(
                        store,
                        EngineDataCall::Sites,
                        EngineDataCompletion::new(move |reply| {
                            let mut state = gathered.lock().unwrap_or_else(|e| e.into_inner());
                            state.1.push(reply);
                            state.0 = state.0.saturating_sub(1);
                            if state.0 == 0 {
                                if let Some(done) = state.2.take() {
                                    done.finish(merged_sites(std::mem::take(&mut state.1)));
                                }
                            }
                        }),
                    );
                }
            }
            BrowsingDataCall::ForgetSite { site } => {
                let stores = self.data_stores(partition);
                self.forget_site(expected_profile, stores, site, None, done);
            }
            BrowsingDataCall::ClearSignIns { set } => {
                // Only a set of this profile, and only its own store: Main
                // and every other set keep their sign-ins.
                let set = zephium_core::ids::LoginSetId::parse(&set)
                    .filter(|id| self.logins.admits(expected_profile, Jar::Set(*id)));
                let Some(set) = set else {
                    done.finish(error(BrowsingDataError::Invalid));
                    return;
                };
                let join = Join::new(1, done);
                self.engine.browsing_data_call(
                    Partition::Jar(expected_profile, set),
                    EngineDataCall::Clear {
                        kinds: EngineDataKinds {
                            history: false,
                            site_data: true,
                            cache: true,
                        },
                        since: None,
                    },
                    EngineDataCompletion::new(move |reply| {
                        Join::settle(&join, reply == EngineDataReply::Cleared)
                    }),
                );
            }
            BrowsingDataCall::ForgetPage { origin, tab } => {
                let Some(host) = zephium_core::browsing_data::page_origin_host(&origin) else {
                    done.finish(error(BrowsingDataError::Invalid));
                    return;
                };
                // Only the store the page itself uses: a page of a sign-in
                // set leaves the profile's own sign-ins alone, and the
                // reverse.
                let page = ItemId::parse(&tab)
                    .filter(|id| id.to_string() == tab)
                    .filter(|id| self.page_of_focused_profile(*id, expected_profile));
                let Some(page) = page else {
                    done.finish(error(BrowsingDataError::Invalid));
                    return;
                };
                let store = self.partition_of(page);
                self.forget_site(
                    expected_profile,
                    vec![store],
                    site_of_host(&host),
                    Some(origin),
                    done,
                );
            }
        }
    }

    /// Every engine store of `main`'s profile: its own, then each sign-in
    /// set's, where this platform gives sets stores.
    fn data_stores(&self, main: Partition) -> Vec<Partition> {
        let profile = main.profile();
        let mut stores = vec![main];
        if self.login_sets_available() {
            stores.extend(
                self.logins
                    .of(profile)
                    .into_iter()
                    .map(|set| Partition::Jar(profile, set)),
            );
        }
        stores
    }

    /// Whether `id` is a tab of `profile` that the person can see: in a
    /// space of the window it shows, or a mini window's page.
    fn page_of_focused_profile(&self, id: ItemId, profile: ProfileId) -> bool {
        self.items.tab(id).is_some()
            && self.profile_of_item(id) == Some(profile)
            && (self.item_in_focused_scope(id)
                || matches!(
                    self.items.get(id).map(|item| item.placement),
                    Some(Placement::Mini { .. })
                ))
    }

    fn forget_site(
        &mut self,
        profile: ProfileId,
        stores: Vec<Partition>,
        site: String,
        origin: Option<String>,
        done: BrowsingDataCompletion,
    ) {
        let join = Join::new(1 + stores.len(), done);
        self.discard_browsing_backup(profile, &join);
        // The page asking, then the profile's open pages on the site; the
        // store adds the ones its history names.
        let mut origins: Vec<String> = origin.into_iter().collect();
        for id in self.items.view_ids() {
            let open = (self.profile_of_item(id) == Some(profile))
                .then(|| self.items.tab(id).and_then(|tab| tab.url.as_ref()))
                .flatten()
                .and_then(|url| site_origin(url.as_str(), &site));
            if let Some(open) = open.filter(|open| !origins.contains(open)) {
                origins.push(open);
            }
        }
        let engine = self.engine.clone();
        let settled = join.clone();
        let wanted = site.clone();
        // Origins the scan may have left out may still hold data, so the
        // removal can only be partial then. Each store forgets the site.
        let forget = move |origins: Vec<String>, complete: bool| {
            for store in stores {
                let settled = settled.clone();
                engine.browsing_data_call(
                    store,
                    EngineDataCall::ForgetSite {
                        site: wanted.clone(),
                        origins: origins.clone(),
                    },
                    EngineDataCompletion::new(move |reply| {
                        Join::settle_part(
                            &settled,
                            match reply {
                                EngineDataReply::Cleared if complete => Part::Cleared,
                                EngineDataReply::Cleared | EngineDataReply::PartlyCleared => {
                                    Part::PartlyCleared
                                }
                                EngineDataReply::Failed(why) => Part::Failed(failure(why)),
                                EngineDataReply::Sites { .. } => {
                                    Part::Failed(BrowsingDataError::Failed)
                                }
                            },
                        );
                    }),
                );
            }
        };
        // The history scan runs on the store's thread; a refused one still
        // removes what the open pages name, and says it may not be all.
        let pending = Arc::new(Mutex::new(Some((forget, origins))));
        let answer = pending.clone();
        let asked = self.store.site_origins(
            profile,
            site,
            Box::new(move |history, scanned| {
                let taken = answer
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .take();
                if let Some((forget, mut origins)) = taken {
                    let mut complete = scanned;
                    for found in history {
                        if origins.contains(&found) {
                            continue;
                        }
                        if origins.len() >= MAX_SITE_ORIGINS {
                            complete = false;
                            break;
                        }
                        origins.push(found);
                    }
                    forget(origins, complete);
                }
            }),
        );
        if !asked {
            let taken = pending
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .take();
            if let Some((forget, origins)) = taken {
                forget(origins, false);
            }
        }
    }

    fn discard_browsing_backup(&self, profile: ProfileId, join: &Arc<Mutex<Join>>) {
        let settled = join.clone();
        if !self.store.discard_session_backup(
            profile,
            Box::new(move |cleared| Join::settle(&settled, cleared)),
        ) {
            Join::settle(join, false);
        }
    }

    fn clear_browsing_data(
        &mut self,
        profile: ProfileId,
        partition: Partition,
        range: BrowsingDataRange,
        [history, cookies, cache, downloads]: [bool; 4],
        done: BrowsingDataCompletion,
    ) {
        let since = range_start(range);
        let kinds = EngineDataKinds {
            history,
            site_data: cookies,
            cache,
        };
        // Every store of the profile: a sign-in set keeps cookies and a
        // cache of its own, and deleting means gone from each.
        let stores = if kinds.is_empty() {
            Vec::new()
        } else {
            self.data_stores(partition)
        };
        let parts =
            stores.len() + usize::from(downloads) + usize::from(history) + usize::from(cookies);
        let join = Join::new(parts, done);
        if cookies {
            self.discard_browsing_backup(profile, &join);
        }

        for store in stores {
            let settled = join.clone();
            self.engine.browsing_data_call(
                store,
                EngineDataCall::Clear { kinds, since },
                EngineDataCompletion::new(move |reply| {
                    Join::settle(&settled, reply == EngineDataReply::Cleared)
                }),
            );
        }
        if downloads {
            let settled = join.clone();
            let call = since.map_or(DownloadCall::Clear, |since| DownloadCall::ClearSince {
                since,
            });
            self.engine.download_call(
                partition,
                call,
                DownloadCompletion::new(move |response| {
                    Join::settle(&settled, matches!(response, DownloadResponse::Applied))
                }),
            );
        }
        if history {
            let settled = join.clone();
            self.history_call(
                profile,
                since.map_or(
                    HistoryCall::Clear {
                        range: HistoryRange::Everything,
                    },
                    |since| HistoryCall::ClearSince { since },
                ),
                crate::api::HistoryCompletion::new(move |response| {
                    Join::settle(
                        &settled,
                        matches!(response, HistoryResponse::Removed { .. }),
                    )
                }),
            );
        }
    }
}
