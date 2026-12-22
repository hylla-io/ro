//! A cosmetic policy of the base lists with optional lists added, such as the
//! cookie-banner list: the "base + cookies" variant a view with that list
//! switched on uses instead of the base lists' policy.
//!
//! The optional lists' network rules compile on their own, through the same
//! compiler and admission rules as the base lists, into an artifact of their
//! own. Hiding rules cannot work that way: a page takes one cosmetic policy,
//! so the variant is the base lists' hiding and scriptlet rules plus the
//! optional lists'. It is built the first time a view asks for it, never
//! before, and only its hiding rules are read: no network rule is compiled.

use std::sync::{Arc, Mutex};

use ro_core::ports::blocker::BlockerCompileFailure;

use crate::{CompileLimits, CosmeticPolicy, PolicyCatalog};

/// The base lists' cosmetic policy with optional lists added, built once on
/// first use. A build that fails is not kept: the next ask tries again.
pub struct CosmeticVariant {
    catalogs: Vec<PolicyCatalog>,
    built: Mutex<Option<Arc<CosmeticPolicy>>>,
}

impl std::fmt::Debug for CosmeticVariant {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CosmeticVariant")
            .field("catalogs", &self.catalogs.len())
            .field("built", &self.is_built())
            .finish()
    }
}

impl CosmeticVariant {
    /// The variant of `base` with `optional` added. Nothing is read yet.
    pub fn new(base: PolicyCatalog, optional: PolicyCatalog) -> Self {
        Self {
            catalogs: vec![base, optional],
            built: Mutex::new(None),
        }
    }

    /// Whether a view has asked for the variant and it was built.
    pub fn is_built(&self) -> bool {
        self.built
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .is_some()
    }

    /// The variant, built now if no view asked before. It reads every list's
    /// source, so call it off the main thread.
    pub fn get(&self) -> Result<Arc<CosmeticPolicy>, BlockerCompileFailure> {
        let mut built = self
            .built
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(policy) = built.as_ref() {
            return Ok(policy.clone());
        }
        let policy = build(&self.catalogs)?;
        *built = Some(policy.clone());
        Ok(policy)
    }
}

/// One cosmetic policy of every source of `catalogs` and Zephium's own rules
/// where the native target compiles them, as a compile of them all would make.
fn build(catalogs: &[PolicyCatalog]) -> Result<Arc<CosmeticPolicy>, BlockerCompileFailure> {
    let limits = CompileLimits::default();
    let mut sources = Vec::new();
    for catalog in catalogs {
        sources.extend(catalog.load()?.instantiate());
    }
    if crate::builtin::applies_to(crate::worker::native_target()) {
        sources.push(crate::builtin::source());
    }
    if sources.len() > limits.max_sources() {
        return Err(BlockerCompileFailure::ResourceLimit);
    }
    sources.sort_unstable_by(|left, right| left.id().cmp(right.id()));
    if sources.windows(2).any(|pair| pair[0].id() == pair[1].id()) {
        return Err(BlockerCompileFailure::InvalidSource);
    }
    let texts = sources
        .iter()
        .map(|source| {
            crate::compiler::cosmetic_text(source, limits)
                .map(|text| (text, crate::compiler::scriptlet_trust(source)))
                .map_err(|_| BlockerCompileFailure::ResourceLimit)
        })
        .collect::<Result<Vec<_>, _>>()?;
    CosmeticPolicy::compile_with_trust(texts.iter().map(|(text, trust)| (text.as_str(), *trust)))
        .map_err(|_| BlockerCompileFailure::ResourceLimit)
}

#[cfg(test)]
#[cfg_attr(not(feature = "webkit"), allow(dead_code))]
mod tests {
    use super::*;
    #[cfg(feature = "webkit")]
    use crate::CompileTarget;
    use crate::{
        Compiler, FilterSource, PolicySource, SourceFormat, SourceId, StaticPolicyCatalog,
    };
    use ro_core::blocker::DocumentStyleProvider;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const BASE: &str = "[Adblock Plus 2.0]\n\
        ! Title: base\n\
        ||ads.example^\n\
        ##.ad-banner\n\
        news.example##.sponsored\n\
        news.example#@#.ad-banner\n\
        @@||quiet.example^$generichide\n\
        example.com##+js(set, a.b, true)\n\
        !#if env_safari\n\
        ##.only-on-safari\n\
        !#endif\n\
        !#if env_chromium\n\
        ##.kept-on-chromium\n\
        !#endif\n";
    const COOKIES: &str = "[Adblock Plus 2.0]\n\
        ! Title: Easylist Cookie List\n\
        -cookie-banner-$script\n\
        ||consent.example^$third-party\n\
        ##.cookie-banner\n\
        shop.example###consent-popup\n";

    fn policy_source(id: &str, text: &str) -> PolicySource {
        PolicySource::new(
            SourceId::new(id).unwrap(),
            SourceFormat::Standard,
            Arc::from(text),
        )
    }
    fn catalog(id: &str, text: &str) -> PolicyCatalog {
        PolicyCatalog::eager(StaticPolicyCatalog::new(vec![policy_source(id, text)]).unwrap())
    }
    /// What a full compile of `sources` makes of their hiding rules, as the
    /// worker compiles them for this platform.
    fn compiled(sources: &[(&str, &str)]) -> (ro_core::blocker::ContentRuleDigest, usize, usize) {
        let target = crate::worker::native_target();
        let mut sources: Vec<FilterSource> = sources
            .iter()
            .map(|(id, text)| {
                FilterSource::new(
                    SourceId::new(*id).unwrap(),
                    SourceFormat::Standard,
                    (*text).into(),
                )
            })
            .collect();
        if crate::builtin::applies_to(target) {
            sources.push(crate::builtin::source());
        }
        let rules = Compiler::default().compile(target, sources).unwrap();
        let policy = rules.cosmetic_policy().unwrap();
        (
            policy.fingerprint(),
            policy.report().accepted,
            policy.report().generic_controls,
        )
    }

    #[cfg(feature = "webkit")]
    #[test]
    fn the_variant_of_two_lists_is_the_policy_a_compile_of_both_makes() {
        let variant = CosmeticVariant::new(
            catalog("easylist", BASE),
            catalog("easylist-cookie", COOKIES),
        );
        let built = variant.get().unwrap();
        let (whole, _, _) = compiled(&[("easylist", BASE), ("easylist-cookie", COOKIES)]);
        assert_eq!(built.fingerprint(), whole);
        // The cookie list adds its hiding rules to the base lists' own.
        let (base, accepted, generic) = compiled(&[("easylist", BASE)]);
        assert_ne!(built.fingerprint(), base);
        assert_eq!(built.report().accepted, accepted + 2);
        assert_eq!(built.report().generic_controls, generic);
        assert_eq!(generic, 1);
        assert!(built.scriptlet_program().is_some());
        // Rules in a false `!#if` block stay out, as in a compile.
        let unconditional = BASE
            .replace("!#if env_safari\n", "")
            .replacen("!#endif\n", "", 1);
        assert_ne!(
            CosmeticVariant::new(
                catalog("easylist", &unconditional),
                catalog("easylist-cookie", COOKIES)
            )
            .get()
            .unwrap()
            .fingerprint(),
            built.fingerprint()
        );
    }

    #[test]
    fn the_variant_is_built_only_when_a_view_asks_and_then_kept() {
        let loads = Arc::new(AtomicUsize::new(0));
        let failures = Arc::new(AtomicUsize::new(1));
        let counted = |text: &'static str, id: &'static str| {
            let (loads, failures) = (loads.clone(), failures.clone());
            PolicyCatalog::deferred_reloadable([7; 32], move || {
                loads.fetch_add(1, Ordering::SeqCst);
                if id == "easylist-cookie"
                    && failures
                        .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
                        .is_ok()
                {
                    return Err(BlockerCompileFailure::SourceUnavailable);
                }
                StaticPolicyCatalog::new(vec![policy_source(id, text)])
                    .map_err(|_| BlockerCompileFailure::InvalidSource)
            })
        };
        let variant = CosmeticVariant::new(
            counted(BASE, "easylist"),
            counted(COOKIES, "easylist-cookie"),
        );
        assert!(!variant.is_built());
        assert_eq!(loads.load(Ordering::SeqCst), 0);
        // The cookie list cannot be read the first time: nothing is kept.
        assert_eq!(
            variant.get().unwrap_err(),
            BlockerCompileFailure::SourceUnavailable
        );
        assert!(!variant.is_built());
        let first = variant.get().unwrap();
        assert!(variant.is_built());
        let loaded = loads.load(Ordering::SeqCst);
        assert!(Arc::ptr_eq(&first, &variant.get().unwrap()));
        assert_eq!(loads.load(Ordering::SeqCst), loaded);
    }

    #[test]
    fn a_list_named_twice_is_refused() {
        let variant = CosmeticVariant::new(catalog("easylist", BASE), catalog("easylist", COOKIES));
        assert_eq!(
            variant.get().unwrap_err(),
            BlockerCompileFailure::InvalidSource
        );
    }

    #[cfg(feature = "webkit")]
    #[test]
    fn the_cookie_list_compiles_to_a_network_artifact_of_its_own() {
        let rules = Compiler::default()
            .compile(
                CompileTarget::WebKit,
                vec![FilterSource::new(
                    SourceId::new("easylist-cookie").unwrap(),
                    SourceFormat::Standard,
                    COOKIES.into(),
                )],
            )
            .unwrap();
        let json: serde_json::Value = serde_json::from_str(rules.webkit().unwrap().json()).unwrap();
        let actions: Vec<&str> = json
            .as_array()
            .unwrap()
            .iter()
            .map(|rule| rule["action"]["type"].as_str().unwrap())
            .collect();
        // Its two network rules block; its hiding rules are not in it, and
        // nothing a WebKit list of Zephium's may not hold is.
        assert!(!actions.is_empty());
        assert!(
            actions.iter().all(|action| *action == "block"),
            "{actions:?}"
        );
        assert_eq!(rules.report().sources()[0].accepted_rules(), 2);
    }
}
