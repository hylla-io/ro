//! Pages the browser opens over plain http are tried over https first where
//! the engine does not do it itself, as Chrome's HTTPS upgrades do. One that
//! fails over https loads over http, and its host is not tried again until
//! ro quits.
//!
//! Where a tab's room warns before a page without https
//! ([`ro_core::https_warning`]), its view stops every such top-level page
//! instead, and the shell tries https once itself; when that cannot be tried
//! or fails, the tab shows the notice. A host the person opens anyway stays
//! allowed in that room until ro quits, in memory only.

use super::*;

#[derive(Default)]
pub(super) struct HttpsFirst {
    /// Each tab's https try and the address it was asked for.
    pending: std::collections::HashMap<ItemId, url::Url>,
    /// Hosts that failed over https, per profile, for this run.
    fallback: std::collections::HashSet<(ProfileId, String)>,
    /// Each tab's http load after a failed try, until it commits or fails.
    fallen_back: std::collections::HashMap<ItemId, url::Url>,
    /// Each tab's https try in place of a page its room warns about, and the
    /// address it was asked for.
    warned_tries: std::collections::HashMap<ItemId, url::Url>,
    /// Hosts the person opened anyway, per profile and room (None: a page in
    /// no room), until ro quits. Never stored or synced.
    opened_anyway: std::collections::HashSet<(ProfileId, Option<SpaceId>, String)>,
    /// What each live view last got of them, so only a change is sent.
    insecure_sent: std::cell::RefCell<std::collections::HashMap<ItemId, Vec<String>>>,
    /// Each tab's page at a host opened anyway that its view stopped before
    /// it learned the host, opened again once.
    reopened: std::collections::HashMap<ItemId, url::Url>,
}

/// What a failed load meant for the tab's https try.
pub(super) enum HttpsFallback {
    /// It was no try.
    NotATry,
    /// The page now loads over http.
    LoadingOverHttp,
    /// The http load could not be sent.
    Refused(url::Url),
}

impl Shell {
    /// The address to load in place of `url`, when it is tried over https.
    pub(super) fn https_first(&mut self, id: ItemId, url: &str) -> Option<String> {
        self.https_first.pending.remove(&id);
        self.https_first.fallen_back.remove(&id);
        self.https_first.warned_tries.remove(&id);
        // Its view stops the page, and the shell tries https from there.
        if self.engine.upgrades_https_natively() || self.warns_without_https(id) {
            return None;
        }
        let asked = url::Url::parse(url).ok()?;
        let upgraded = ro_core::navigation::https_upgrade(&asked)?;
        let profile = self.profile_of_item(id)?;
        let host = asked.host_str()?.to_owned();
        if self.https_first.fallback.contains(&(profile, host)) {
            return None;
        }
        self.https_first.pending.insert(id, asked);
        Some(upgraded.to_string())
    }

    /// Policy refusal revokes fallback authority without teaching the host
    /// that HTTPS failed. Native identity-bearing cancellation still settles
    /// the exact browser request; a policy callback has no such identity.
    pub(super) fn cancel_https_first_attempt(&mut self, id: ItemId) {
        self.https_first.pending.remove(&id);
        self.https_first.fallen_back.remove(&id);
    }

    /// The tab's load failed. When it was an https try, the page loads over
    /// http as asked, its host is not tried again, and the failure is not
    /// shown. When that http load can't be sent, the address it was for is
    /// what failed.
    pub(super) fn https_first_failed(&mut self, id: ItemId) -> HttpsFallback {
        self.https_first.fallen_back.remove(&id);
        let Some(asked) = self.https_first.pending.remove(&id) else {
            return HttpsFallback::NotATry;
        };
        if let (Some(profile), Some(host)) = (self.profile_of_item(id), asked.host_str()) {
            self.https_first.fallback.insert((profile, host.to_owned()));
        }
        let effects = self.items.navigate(id, asked.as_str());
        if effects.is_empty() {
            return HttpsFallback::Refused(asked);
        }
        let _ = self.commit(effects);
        if self.items.pending_navigation_request(id).is_none() {
            return HttpsFallback::Refused(asked);
        }
        self.https_first.fallen_back.insert(id, asked);
        HttpsFallback::LoadingOverHttp
    }

    /// The tab's view closed: a new view's first load that failed is closed
    /// with it. When that load was an https try, the http load goes to a new
    /// view instead of the failure showing: true then.
    pub(super) fn https_first_reopen(&mut self, id: ItemId) -> bool {
        let Some(asked) = self.https_first.fallen_back.remove(&id) else {
            return false;
        };
        let effects = self.items.navigate(id, asked.as_str());
        if effects.is_empty() {
            return false;
        }
        let _ = self.commit(effects);
        true
    }

    /// The tab committed `committed`: its https try is over, on whatever
    /// host it ended. A new view's blank first page is not the try.
    pub(super) fn https_first_settled(&mut self, id: ItemId, committed: &url::Url) {
        if committed.as_str() == "about:blank" {
            return;
        }
        self.https_first.fallen_back.remove(&id);
        self.https_first.pending.remove(&id);
        self.https_first.warned_tries.remove(&id);
        self.https_first.reopened.remove(&id);
    }

    /// The tab is gone.
    pub(super) fn https_first_forget(&mut self, id: ItemId) {
        self.https_first.pending.remove(&id);
        self.https_first.fallen_back.remove(&id);
        self.https_first.warned_tries.remove(&id);
        self.https_first.reopened.remove(&id);
    }

    /// Whether tab `id`'s room warns before a page without https. Only where
    /// the engine keeps room protection: elsewhere nothing would stop one.
    pub(super) fn warns_without_https(&self, id: ItemId) -> bool {
        self.protection_available() && self.protection_of(id).https_warning
    }

    /// The profile and room whose opened-anyway hosts tab `id` follows.
    fn insecure_scope(&self, id: ItemId) -> Option<(ProfileId, Option<SpaceId>)> {
        let room = match self.items.get(id)?.placement {
            Placement::Favorites { space } | Placement::Space { space, .. } => Some(space),
            Placement::Mini { .. } => None,
        };
        Some((self.profile_of_item(id)?, room))
    }

    /// The hosts tab `id`'s view may open without https, sorted.
    fn insecure_hosts_of(&self, id: ItemId) -> Vec<String> {
        let Some((profile, room)) = self.insecure_scope(id) else {
            return Vec::new();
        };
        let mut hosts: Vec<String> = self
            .https_first
            .opened_anyway
            .iter()
            .filter(|(p, r, _)| *p == profile && *r == room)
            .map(|(_, _, host)| host.clone())
            .collect();
        hosts.sort();
        hosts
    }

    /// Sends each live view whose opened-anyway hosts changed what they are
    /// now, as its room changes too; forgets views that are gone.
    pub(super) fn reconcile_insecure_hosts(&self) {
        let live: std::collections::HashSet<ItemId> = self.items.view_ids().into_iter().collect();
        let now: Vec<(ItemId, Vec<String>)> = live
            .iter()
            .map(|id| (*id, self.insecure_hosts_of(*id)))
            .collect();
        let Ok(mut sent) = self.https_first.insecure_sent.try_borrow_mut() else {
            return;
        };
        sent.retain(|id, _| live.contains(id));
        for (id, hosts) in now {
            let before = sent.get(&id).map_or(&[][..], Vec::as_slice);
            if before == hosts.as_slice() {
                continue;
            }
            let _ = self.engine.set_insecure_hosts(id, hosts.clone());
            sent.insert(id, hosts);
        }
    }

    /// The person opens the page without https at `url` anyway: its host
    /// stays allowed in the tab's room until ro quits, and every view of that
    /// room learns it. False when the view could not be told.
    pub(super) fn open_without_https(&mut self, id: ItemId, url: &url::Url) -> bool {
        let (Some((profile, room)), Some(host)) = (self.insecure_scope(id), url.host_str()) else {
            return false;
        };
        self.https_first
            .opened_anyway
            .insert((profile, room, host.to_ascii_lowercase()));
        let hosts = self.insecure_hosts_of(id);
        if self.engine.set_insecure_hosts(id, hosts.clone()) == NativeDispatch::Rejected {
            return false;
        }
        if let Ok(mut sent) = self.https_first.insecure_sent.try_borrow_mut() {
            sent.insert(id, hosts);
        }
        self.reconcile_insecure_hosts();
        true
    }

    /// Tab `id`'s view stopped `url`, a page without https its room warns
    /// about (`request`: the navigation of the shell's it stops, when the
    /// engine can tell). The tab tries https once in its place, or shows the
    /// notice. A host opened anyway that the view did not know yet opens as
    /// asked.
    pub(super) fn on_not_private(
        &mut self,
        id: ItemId,
        url: url::Url,
        request: Option<ro_core::ports::engine::NavigationRequestId>,
    ) {
        use ro_core::https_warning::{next_step, NextStep};
        // An earlier http load after a failed try was this one.
        self.https_first.pending.remove(&id);
        self.https_first.fallen_back.remove(&id);
        let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
        let hosts = self.insecure_hosts_of(id);
        // The view stopped it before it learned the host (a new view's
        // first page): it learns it now and the page opens again, once.
        if hosts.contains(&host)
            && self.https_first.reopened.get(&id) != Some(&url)
            && self.engine.set_insecure_hosts(id, hosts.clone()) != NativeDispatch::Rejected
        {
            if let Ok(mut sent) = self.https_first.insecure_sent.try_borrow_mut() {
                sent.insert(id, hosts);
            }
            let effects = self.items.navigate(id, url.as_str());
            if !effects.is_empty() {
                self.https_first.reopened.insert(id, url);
                self.apply(effects);
                self.project_tab(id);
                return;
            }
        }
        let tried = self.https_first.warned_tries.remove(&id).is_some();
        let failed_before = self
            .profile_of_item(id)
            .is_some_and(|profile| self.https_first.fallback.contains(&(profile, host)));
        let request = request.or_else(|| {
            tried
                .then(|| self.items.pending_navigation_request(id))
                .flatten()
        });
        if let NextStep::TryHttps(https) = next_step(&url, tried, failed_before) {
            let effects = self.items.navigate(id, https.as_str());
            if !effects.is_empty() {
                self.apply(effects);
                // After the load is sent: a navigation of the tab's own
                // forgets an earlier try.
                self.https_first.warned_tries.insert(id, url);
                self.project_tab(id);
                return;
            }
        }
        self.show_not_private(id, url, request);
    }

    /// The tab's load failed. When it was its https try in place of a page
    /// without https, the host is not tried again until ro quits and the
    /// tab shows the notice for the address asked for: true then.
    pub(super) fn warned_try_failed(&mut self, id: ItemId) -> bool {
        let Some(asked) = self.https_first.warned_tries.remove(&id) else {
            return false;
        };
        if let (Some(profile), Some(host)) = (self.profile_of_item(id), asked.host_str()) {
            self.https_first
                .fallback
                .insert((profile, host.to_ascii_lowercase()));
        }
        let request = self.items.pending_navigation_request(id);
        self.show_not_private(id, asked, request);
        true
    }

    fn show_not_private(
        &mut self,
        id: ItemId,
        url: url::Url,
        request: Option<ro_core::ports::engine::NavigationRequestId>,
    ) {
        use ro_core::ports::engine::NavigationBlockReason;
        if self
            .items
            .record_refusal(id, NavigationBlockReason::NotPrivate, url, request, true)
        {
            // Nothing loads behind the notice.
            self.items.set_loading(id, false);
            let _ = self.relayout();
            self.project_tab(id);
        }
    }
}
