//! Optional lists on the Mac, such as the cookie-banner list: one more
//! content rule list, attached to each page whose room turns it on.
//!
//! The list's network rules are their own WebKit artifact. It is compiled
//! through the one shared native compiler, only after a page asks for it,
//! so the first launch never waits for it, and no page load waits either: a
//! page that asks before the list is ready gets it when it is. Each page
//! keeps a registration of its own, next to its base lists' one; switching
//! the room's choice attaches or removes it live, and nothing reloads. A
//! site the person paused blocking on drops it with the base lists.
//!
//! Hiding rules cannot be a second artifact: a page takes one cosmetic
//! policy. A page with the list gets [`LayeredStyles`], the base lists'
//! policy with the list's hiding rules added; every other page keeps the
//! base policy.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use sha2::{Digest, Sha256};
use zephium_core::blocker::{
    ContentRuleDigest, ContentRules, ContentRulesPayload, DeclarativeRuleFormat,
    DocumentStyleFailure, DocumentStylePlan, DocumentStyleProvider,
};
use zephium_core::ids::{ItemId, ProfileId};
use zephium_core::protection::EffectiveProtection;

use super::EngineHost;
use crate::platform::imp::{ContentPolicyRegistration, NativeContentPolicy};

/// Told whether any open page asks for an optional list now. It runs on the
/// main thread and must only hand work elsewhere.
pub type OptionalListDemand = Arc<dyn Fn(bool) + Send + Sync>;

/// Where the cookie-banner list stands.
enum ListState {
    /// In the shared native compiler's queue or being compiled.
    Compiling,
    Ready(Rc<NativeContentPolicy>),
    /// WebKit refused it or the compiler could not take it; pages go on
    /// with the base lists.
    Failed,
}

struct CookieList {
    digest: [u8; 32],
    cosmetics: Option<Arc<dyn DocumentStyleProvider>>,
    state: ListState,
}

#[derive(Default)]
pub(super) struct OptionalLists {
    cookie: Option<CookieList>,
    demand: Option<OptionalListDemand>,
    /// What `demand` was last told.
    demanded: bool,
    /// Each page that has the list now, and its registration; dropping it
    /// removes the list from the page.
    attached: HashMap<ItemId, ContentPolicyRegistration>,
}

/// Whether a page has the cookie list: its room turns it on, its profile
/// blocks with lists at all (blocking switched off removes it too), and the
/// list is ready.
pub(super) fn page_has_list(
    protection: Option<EffectiveProtection>,
    profile_filters: bool,
    list_ready: bool,
) -> bool {
    list_ready && profile_filters && protection.is_some_and(|p| p.cookie_banners)
}

/// What to do with one page's registration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Step {
    Attach,
    Remove,
    Keep,
}

pub(super) fn step(has: bool, wants: bool) -> Step {
    match (has, wants) {
        (false, true) => Step::Attach,
        (true, false) => Step::Remove,
        _ => Step::Keep,
    }
}

/// Whether any open page's room asks for the list: what the list's source
/// is told, so it is read and compiled only while some page wants it.
pub(super) fn demanded<'a>(open: impl IntoIterator<Item = &'a EffectiveProtection>) -> bool {
    open.into_iter().any(|protection| protection.cookie_banners)
}

impl OptionalLists {
    /// Whether `digest` is the list, kept through cache collection while
    /// it is in use or being compiled.
    pub(super) fn protects(&self, digest: &[u8; 32]) -> bool {
        self.cookie.as_ref().is_some_and(|cookie| {
            &cookie.digest == digest && !matches!(cookie.state, ListState::Failed)
        })
    }

    /// Whether the shared compiler holds a job for the list.
    pub(super) fn awaits(&self, digest: &[u8; 32]) -> bool {
        self.cookie.as_ref().is_some_and(|cookie| {
            &cookie.digest == digest && matches!(cookie.state, ListState::Compiling)
        })
    }

    fn ready(&self) -> Option<&Rc<NativeContentPolicy>> {
        match self.cookie.as_ref().map(|cookie| &cookie.state) {
            Some(ListState::Ready(native)) => Some(native),
            _ => None,
        }
    }
}

/// The base lists' cosmetic policy with an optional list's hiding rules
/// added. The base lists' scriptlets stay the profile's own.
#[derive(Debug)]
pub(super) struct LayeredStyles {
    base: Arc<dyn DocumentStyleProvider>,
    extra: Arc<dyn DocumentStyleProvider>,
    fingerprint: ContentRuleDigest,
}

impl LayeredStyles {
    pub(super) fn new(
        base: Arc<dyn DocumentStyleProvider>,
        extra: Arc<dyn DocumentStyleProvider>,
    ) -> Self {
        let mut hash = Sha256::new();
        hash.update(b"zephium-layered-style-v1\0");
        hash.update(base.fingerprint().as_bytes());
        hash.update(extra.fingerprint().as_bytes());
        Self {
            base,
            extra,
            fingerprint: ContentRuleDigest::from_bytes(hash.finalize().into()),
        }
    }
}

/// Two JSON arrays as one; an array that is empty or not an array adds
/// nothing.
fn join_arrays(left: &str, right: &str) -> String {
    let array = |text: &str| {
        let text = text.trim();
        (text.len() > 2 && text.starts_with('[') && text.ends_with(']'))
            .then(|| text[1..text.len() - 1].to_owned())
    };
    match (array(left), array(right)) {
        (Some(left), Some(right)) => format!("[{left},{right}]"),
        (Some(only), None) | (None, Some(only)) => format!("[{only}]"),
        (None, None) => "[]".to_owned(),
    }
}

impl DocumentStyleProvider for LayeredStyles {
    fn fingerprint(&self) -> ContentRuleDigest {
        self.fingerprint
    }

    fn document_plan(&self, document_url: &str) -> Result<DocumentStylePlan, DocumentStyleFailure> {
        let base = self.base.document_plan(document_url)?;
        // The list is extra: a failure in it leaves the base lists' rules
        // whole, as a page without the list has them.
        let Ok(extra) = self.extra.document_plan(document_url) else {
            return Ok(base);
        };
        let css: Arc<str> = match (base.css.is_empty(), extra.css.is_empty()) {
            (_, true) => base.css,
            (true, false) => extra.css,
            (false, false) => format!("{}\n{}", base.css, extra.css).into(),
        };
        let generic_index = join_arrays(&base.generic_index, &extra.generic_index);
        let generic_index_digest =
            ContentRuleDigest::from_bytes(Sha256::digest(generic_index.as_bytes()).into());
        Ok(DocumentStylePlan {
            css,
            generic_index: generic_index.into(),
            generic_index_digest,
            exceptions: join_arrays(&base.exceptions, &extra.exceptions).into(),
        })
    }

    fn generic_selectors(
        &self,
        document_url: &str,
        tokens: &[String],
    ) -> Result<Vec<String>, DocumentStyleFailure> {
        let mut selectors = self.base.generic_selectors(document_url, tokens)?;
        // As in `document_plan`: the list's failure leaves the base whole.
        let extra = self
            .extra
            .generic_selectors(document_url, tokens)
            .unwrap_or_default();
        for selector in extra {
            if !selectors.contains(&selector) {
                selectors.push(selector);
            }
        }
        Ok(selectors)
    }

    fn scriptlet_program(&self) -> Option<Arc<str>> {
        self.base.scriptlet_program()
    }
}

impl EngineHost {
    /// Who hears whether any open page asks for an optional list.
    pub(crate) fn set_optional_list_demand(&mut self, demand: OptionalListDemand) {
        self.optional_lists.demanded = false;
        self.optional_lists.demand = Some(demand);
        self.update_optional_list_demand();
    }

    /// The cookie-banner list, compiled by the blocker for this platform. Its
    /// WebKit artifact goes through the shared native compiler; pages that
    /// ask for it get it when it is ready.
    pub(crate) fn set_optional_cookie_rules(&mut self, rules: Arc<ContentRules>) {
        if self.shutdown_completion.is_some() {
            return;
        }
        let ContentRulesPayload::Declarative {
            format,
            artifact_digest,
            encoded,
        } = rules.payload()
        else {
            return;
        };
        if *format != DeclarativeRuleFormat::WebKitContentBlockerV1 {
            return;
        }
        let digest = *artifact_digest.as_bytes();
        if self.optional_lists.cookie.as_ref().is_some_and(|cookie| {
            cookie.digest == digest && !matches!(cookie.state, ListState::Failed)
        }) {
            return;
        }
        let cached = self
            .declarative_content_policy_cache
            .get(&digest)
            .and_then(std::rc::Weak::upgrade);
        self.optional_lists.cookie = Some(CookieList {
            digest,
            cosmetics: rules.cosmetics().cloned(),
            state: match &cached {
                Some(native) => ListState::Ready(native.clone()),
                None => ListState::Compiling,
            },
        });
        // A list that replaces another leaves no page with the old one.
        let attached: Vec<ItemId> = self.optional_lists.attached.keys().copied().collect();
        for id in attached {
            self.optional_lists.attached.remove(&id);
        }
        if cached.is_none() {
            if !self.queue_native_artifact(encoded.clone(), digest) {
                self.settle_optional_list(digest, None);
                return;
            }
            self.start_next_declarative_content_policy_compilation();
        }
        self.sync_optional_lists();
    }

    /// The shared native compiler finished `digest`: the list when it is the
    /// one, ready or failed.
    pub(super) fn settle_optional_list(
        &mut self,
        digest: [u8; 32],
        native: Option<Rc<NativeContentPolicy>>,
    ) {
        let Some(cookie) = self.optional_lists.cookie.as_mut().filter(|cookie| {
            cookie.digest == digest && matches!(cookie.state, ListState::Compiling)
        }) else {
            return;
        };
        cookie.state = match native {
            Some(native) => ListState::Ready(native),
            None => {
                eprintln!("content blocker: the cookie-banner list could not be compiled");
                ListState::Failed
            }
        };
        self.sync_optional_lists();
    }

    /// Whether the profile blocks with lists now: its applied policy is a
    /// rule list, not "allow all".
    fn profile_filters(&self, profile: ProfileId) -> bool {
        self.applied_content_policy(profile)
            .is_some_and(|native| matches!(*native, NativeContentPolicy::Declarative { .. }))
    }

    /// Attaches the list to every page that now asks for it and removes it
    /// from every page that no longer does.
    pub(super) fn sync_optional_lists(&mut self) {
        let mut ids: Vec<ItemId> = self.views.keys().copied().collect();
        ids.sort();
        for id in ids {
            self.sync_optional_list(id);
        }
    }

    /// The same for the pages of one profile, after its own lists changed.
    pub(super) fn sync_profile_optional_lists(&mut self, profile: ProfileId) {
        let mut ids: Vec<ItemId> = self
            .partitions
            .iter()
            .filter_map(|(id, partition)| (partition.profile() == profile).then_some(*id))
            .collect();
        ids.sort();
        for id in ids {
            self.sync_optional_list(id);
        }
    }

    /// Attaches the list to page `id` or removes it, as its room asks now.
    pub(super) fn sync_optional_list(&mut self, id: ItemId) {
        let has = self.optional_lists.attached.contains_key(&id);
        let wants = self.views.contains_key(&id)
            && page_has_list(
                self.view_protections.get(&id).copied(),
                self.partitions
                    .get(&id)
                    .is_some_and(|partition| self.profile_filters(partition.profile())),
                self.optional_lists.ready().is_some(),
            );
        match step(has, wants) {
            Step::Keep => return,
            Step::Remove => {
                self.optional_lists.attached.remove(&id);
            }
            Step::Attach => {
                let (Some(native), Some(view)) =
                    (self.optional_lists.ready().cloned(), self.views.get(&id))
                else {
                    return;
                };
                match crate::platform::imp::install_scoped_content_policy_on_view(
                    view,
                    &native,
                    &view.site_scope.pause,
                    &view.site_scope.protection,
                    &view.site_scope.top_document,
                ) {
                    Ok(registration) => {
                        self.optional_lists.attached.insert(id, registration);
                    }
                    Err(_) => {
                        eprintln!("content blocker: the cookie-banner list was not attached");
                        return;
                    }
                }
            }
        }
        self.refresh_document_styles(id);
    }

    /// A page's room changed what it gives the page, or a page came or went.
    pub(super) fn optional_lists_changed(&mut self, id: ItemId) {
        self.sync_optional_list(id);
        self.update_optional_list_demand();
    }

    /// Page `id` is closing: its list goes with it.
    pub(super) fn forget_optional_lists(&mut self, id: ItemId) {
        self.optional_lists.attached.remove(&id);
    }

    pub(super) fn update_optional_list_demand(&mut self) {
        let now = demanded(
            self.view_protections
                .iter()
                .filter(|(id, _)| self.views.contains_key(id))
                .map(|(_, protection)| protection),
        );
        if now == self.optional_lists.demanded {
            return;
        }
        self.optional_lists.demanded = now;
        if let Some(demand) = self.optional_lists.demand.clone() {
            demand(now);
        }
    }

    /// The cosmetic policy page `id` takes: the base lists', with the
    /// optional list's hiding rules added where the page has that list.
    pub(super) fn optional_document_styles(
        &self,
        id: ItemId,
        base: Arc<dyn DocumentStyleProvider>,
    ) -> Arc<dyn DocumentStyleProvider> {
        match self.optional_lists.cookie.as_ref().and_then(|cookie| {
            self.optional_lists
                .attached
                .contains_key(&id)
                .then(|| cookie.cosmetics.clone())
                .flatten()
        }) {
            Some(extra) => Arc::new(LayeredStyles::new(base, extra)),
            None => base,
        }
    }

    /// Shutdown: no page keeps the list, and it is let go.
    pub(super) fn shut_optional_lists(&mut self) {
        self.optional_lists.attached.clear();
        self.optional_lists.cookie = None;
        self.optional_lists.demand = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cookies(on: bool) -> EffectiveProtection {
        EffectiveProtection {
            cookie_banners: on,
            ..EffectiveProtection::default()
        }
    }

    #[test]
    fn a_page_has_the_list_only_when_its_room_its_profile_and_the_list_allow() {
        // (room asks, profile blocks with lists, list ready) -> has it
        for (protection, filters, ready, want) in [
            (Some(cookies(true)), true, true, true),
            (Some(cookies(true)), true, false, false),
            (Some(cookies(true)), false, true, false),
            (Some(cookies(false)), true, true, false),
            (None, true, true, false),
            (
                Some(EffectiveProtection {
                    strict: true,
                    tracking_codes: true,
                    cookie_banners: true,
                    ..EffectiveProtection::default()
                }),
                true,
                true,
                true,
            ),
        ] {
            assert_eq!(
                page_has_list(protection, filters, ready),
                want,
                "{protection:?} filters={filters} ready={ready}"
            );
        }
    }

    #[test]
    fn a_page_is_attached_or_cleared_only_when_that_changes() {
        for (has, wants, want) in [
            (false, true, Step::Attach),
            (true, false, Step::Remove),
            (true, true, Step::Keep),
            (false, false, Step::Keep),
        ] {
            assert_eq!(step(has, wants), want, "has={has} wants={wants}");
        }
    }

    #[test]
    fn the_list_is_asked_for_only_while_an_open_page_wants_it() {
        assert!(!demanded([]));
        assert!(!demanded([&cookies(false), &cookies(false)]));
        assert!(demanded([&cookies(false), &cookies(true)]));
    }

    #[test]
    fn two_style_arrays_join_into_one() {
        for (left, right, want) in [
            ("[]", "[]", "[]"),
            ("[1,2]", "[]", "[1,2]"),
            ("[]", "[\"a\"]", "[\"a\"]"),
            ("[1]", "[2,3]", "[1,2,3]"),
            ("", "[2]", "[2]"),
            (" [1] ", "nonsense", "[1]"),
        ] {
            assert_eq!(join_arrays(left, right), want, "{left} + {right}");
        }
    }

    #[derive(Debug)]
    struct Fixed(
        &'static str,
        &'static str,
        Vec<&'static str>,
        Option<&'static str>,
    );

    impl DocumentStyleProvider for Fixed {
        fn fingerprint(&self) -> ContentRuleDigest {
            ContentRuleDigest::from_bytes(Sha256::digest(self.0.as_bytes()).into())
        }
        fn document_plan(&self, _: &str) -> Result<DocumentStylePlan, DocumentStyleFailure> {
            Ok(DocumentStylePlan {
                css: Arc::from(self.0),
                generic_index: Arc::from(self.1),
                ..DocumentStylePlan::empty()
            })
        }
        fn generic_selectors(
            &self,
            _: &str,
            _: &[String],
        ) -> Result<Vec<String>, DocumentStyleFailure> {
            Ok(self.2.iter().map(|s| s.to_string()).collect())
        }
        fn scriptlet_program(&self) -> Option<Arc<str>> {
            self.3.map(Arc::from)
        }
    }

    #[test]
    fn layered_styles_hide_what_either_list_hides_and_keep_the_base_scriptlets() {
        let base: Arc<dyn DocumentStyleProvider> = Arc::new(Fixed(
            ".ad{display:none!important}",
            "[\"ad\"]",
            vec![".ad", ".both"],
            Some("base()"),
        ));
        let cookies: Arc<dyn DocumentStyleProvider> = Arc::new(Fixed(
            ".cookie-banner{display:none!important}",
            "[\"cookie\"]",
            vec![".both", ".cookie-banner"],
            None,
        ));
        let layered = LayeredStyles::new(base.clone(), cookies.clone());
        let plan = layered.document_plan("https://shop.example/").unwrap();
        assert_eq!(
            plan.css.as_ref(),
            ".ad{display:none!important}\n.cookie-banner{display:none!important}"
        );
        assert_eq!(plan.generic_index.as_ref(), "[\"ad\",\"cookie\"]");
        assert_eq!(
            layered
                .generic_selectors("https://shop.example/", &[])
                .unwrap(),
            [".ad", ".both", ".cookie-banner"]
        );
        assert_eq!(layered.scriptlet_program().as_deref(), Some("base()"));
        // Its identity is its two lists', so a page that gains or loses the
        // list gets its styles again, and the same two give the same one.
        assert_ne!(layered.fingerprint(), base.fingerprint());
        assert_eq!(
            layered.fingerprint(),
            LayeredStyles::new(base.clone(), cookies.clone()).fingerprint()
        );
        assert_ne!(
            layered.fingerprint(),
            LayeredStyles::new(cookies, base).fingerprint()
        );
    }

    #[derive(Debug)]
    struct Broken;

    impl DocumentStyleProvider for Broken {
        fn fingerprint(&self) -> ContentRuleDigest {
            ContentRuleDigest::from_bytes([7; 32])
        }
        fn document_plan(&self, _: &str) -> Result<DocumentStylePlan, DocumentStyleFailure> {
            Err(DocumentStyleFailure::ResourceLimit)
        }
        fn generic_selectors(
            &self,
            _: &str,
            _: &[String],
        ) -> Result<Vec<String>, DocumentStyleFailure> {
            Err(DocumentStyleFailure::Unavailable)
        }
        fn scriptlet_program(&self) -> Option<Arc<str>> {
            None
        }
    }

    #[test]
    fn a_cookie_list_that_fails_leaves_the_base_hiding_rules_whole() {
        let base: Arc<dyn DocumentStyleProvider> = Arc::new(Fixed(
            ".ad{display:none!important}",
            "[\"ad\"]",
            vec![".ad"],
            Some("base()"),
        ));
        let layered = LayeredStyles::new(base.clone(), Arc::new(Broken));
        let alone = base.document_plan("https://shop.example/").unwrap();
        let plan = layered.document_plan("https://shop.example/").unwrap();
        assert_eq!(plan.css, alone.css);
        assert_eq!(plan.generic_index, alone.generic_index);
        assert_eq!(plan.generic_index_digest, alone.generic_index_digest);
        assert_eq!(plan.exceptions, alone.exceptions);
        assert_eq!(
            layered
                .generic_selectors("https://shop.example/", &[])
                .unwrap(),
            [".ad"]
        );
        assert_eq!(layered.scriptlet_program().as_deref(), Some("base()"));
        // The base lists' own failure is still the page's.
        let failing = LayeredStyles::new(Arc::new(Broken), base);
        assert_eq!(
            failing.document_plan("https://shop.example/").unwrap_err(),
            DocumentStyleFailure::ResourceLimit
        );
        assert_eq!(
            failing
                .generic_selectors("https://shop.example/", &[])
                .unwrap_err(),
            DocumentStyleFailure::Unavailable
        );
    }
}
