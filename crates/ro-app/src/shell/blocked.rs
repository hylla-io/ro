//! A page the filter lists refused. Chrome covers the tab and says why; the
//! person leaves it, or opens it anyway and its host stays allowed until the
//! app quits.

use super::*;
use ro_core::ports::engine::{NavigationBlockReason, NavigationFailureReason, NavigationRequestId};

impl Shell {
    pub(super) fn on_navigation_blocked(
        &mut self,
        id: ItemId,
        url: String,
        reason: NavigationBlockReason,
        request: Option<NavigationRequestId>,
        can_continue: bool,
    ) {
        let Some(url) = url::Url::parse(&url)
            .ok()
            .filter(navigation::is_browser_target)
        else {
            return;
        };
        if reason == NavigationBlockReason::NotPrivate {
            return self.on_not_private(id, url, request);
        }
        if self
            .items
            .record_refusal(id, reason, url, request, can_continue)
        {
            // The refused page never started; nothing is loading behind it.
            self.items.set_loading(id, false);
            let _ = self.relayout();
            self.project_tab(id);
        }
    }

    /// The engine stopped a navigation to another site that carried
    /// tracking codes; the same tab opens the address without them. When the
    /// shell will not open the clean address (the tab's room, or the app
    /// setting it follows, no longer removes them, or it is not a web address
    /// the tab can open), it opens
    /// `original` as it was, let through once, so the click is never lost.
    /// The engine stops navigations only in Web tabs' page views; a tab of
    /// another kind opens nothing.
    pub(super) fn on_tracking_codes_removed(&mut self, id: ItemId, url: String, original: String) {
        let web = |address: &str| {
            url::Url::parse(address)
                .ok()
                .filter(|url| matches!(url.scheme(), "http" | "https"))
        };
        let clean = self
            .protection_of(id)
            .tracking_codes
            .then(|| web(&url))
            .flatten();
        let mut effects = clean
            .map(|clean| self.items.navigate(id, clean.as_str()))
            .unwrap_or_default();
        if effects.is_empty() {
            let Some(original) = web(&original) else {
                return;
            };
            if !self
                .items
                .tab(id)
                .is_some_and(|tab| tab.content == ro_core::item::TabContent::Web)
            {
                return;
            }
            if self
                .engine
                .allow_tracking_codes_once(id, original.to_string())
                == NativeDispatch::Rejected
            {
                return;
            }
            effects = self.items.navigate(id, original.as_str());
        }
        if effects.is_empty() {
            return;
        }
        self.apply(effects);
        let _ = self.relayout();
        self.project_tab(id);
    }

    fn blocked_url(&self, id: ItemId) -> Option<url::Url> {
        self.items
            .tab(id)
            .and_then(|tab| tab.failure.as_deref())
            .filter(|failure| matches!(failure.reason, NavigationFailureReason::Blocked(_)))
            .map(|failure| failure.url.clone())
    }

    /// `shown` is the refused address the person was looking at; only that
    /// refusal, and only one ro's own check made, may be lifted.
    pub(super) fn operation_continue_past_block(
        &mut self,
        id: ItemId,
        shown: &str,
    ) -> OperationDisposition {
        if !self.item_in_focused_scope(id) {
            return operation_result(OperationOutcome::Rejected, OperationReason::InvalidScope);
        }
        let Some(url) = self.blocked_url(id) else {
            return operation_result(OperationOutcome::NoOp, OperationReason::StateUnchanged);
        };
        let continuable = self
            .items
            .tab(id)
            .and_then(|tab| tab.failure.as_deref())
            .is_some_and(|failure| failure.can_continue);
        if url::Url::parse(shown).ok().as_ref() != Some(&url) || !continuable {
            return operation_result(OperationOutcome::Rejected, OperationReason::InvalidInput);
        }
        // A page without https opens in this room until ro quits; the lists'
        // own refusals are another matter.
        let not_private = self
            .items
            .tab(id)
            .and_then(|tab| tab.failure.as_deref())
            .is_some_and(|failure| {
                failure.reason
                    == NavigationFailureReason::Blocked(NavigationBlockReason::NotPrivate)
            });
        if not_private {
            if !self.open_without_https(id, &url) {
                return operation_result(
                    OperationOutcome::Rejected,
                    OperationReason::NativeDispatchRejected,
                );
            }
        } else if self.engine.allow_blocked_navigation(id, url.to_string())
            == NativeDispatch::Rejected
        {
            return operation_result(
                OperationOutcome::Rejected,
                OperationReason::NativeDispatchRejected,
            );
        }
        self.operation_navigate(id, url.to_string())
    }

    /// Back to the page that was showing, or back in history when the
    /// refused page was the tab's first.
    pub(super) fn operation_leave_blocked_page(&mut self, id: ItemId) -> OperationDisposition {
        if !self.item_in_focused_scope(id) {
            return operation_result(OperationOutcome::Rejected, OperationReason::InvalidScope);
        }
        let Some(refused) = self.blocked_url(id) else {
            return operation_result(OperationOutcome::NoOp, OperationReason::StateUnchanged);
        };
        // A restored tab's own address can be the refused page, which never
        // loaded: there is no page behind it to return to.
        let Some((shown, can_go_back)) = self.items.tab(id).map(|tab| {
            (
                tab.url.as_ref().is_some_and(|url| url != &refused),
                tab.can_go_back,
            )
        }) else {
            return operation_result(OperationOutcome::NoOp, OperationReason::StateUnchanged);
        };
        self.items.clear_navigation_failure(id);
        if !shown && !can_go_back {
            self.items.forget_unloaded_page(id);
        }
        let _ = self.relayout();
        self.project_tab(id);
        if !shown && can_go_back {
            return self.operation_history(id, false);
        }
        operation_result(OperationOutcome::Applied, OperationReason::MutationApplied)
    }
}
