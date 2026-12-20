//! Icon discovery for a tab's committed document. Nothing is polled: one
//! host-initiated evaluation waits inside the page for its icon links, as
//! the head fills and as they change until shortly after load, and answers
//! with the addresses they name. Fetching and decoding happen elsewhere; only
//! a vector or cookie-gated icon is ever decoded by the page, from one
//! address the host names, and only a fixed 32x32 raster comes back.

/// A token the page produced, echoed back so a watch resumes from it. Only
/// short hex is ever placed in a script.
pub(super) fn valid_token(token: &str) -> bool {
    zephium_core::icon::valid_watch_token(token)
}

/// What the page's decoded answer means for a watch of `page_url`.
pub(super) fn same_address(reported: &str, page_url: &str) -> bool {
    let (Ok(mut reported), Ok(mut page)) = (url::Url::parse(reported), url::Url::parse(page_url))
    else {
        return false;
    };
    reported.set_fragment(None);
    page.set_fragment(None);
    reported == page
}

/// Reports one watch may make for a document: the head's first icons, a few
/// changes, and the last. A page rewriting its icon links forever cannot keep
/// the watch, or the host, busy.
pub(super) const MAX_WATCH_RUNS: u8 = 6;

#[cfg(any(target_os = "macos", target_os = "windows"))]
mod supported {
    use super::*;
    use crate::host::EngineHost;
    use zephium_core::icon::{parse_report, raster_expression, watch_expression, CandidateReport};
    use zephium_core::ids::ItemId;
    use zephium_core::navigation as navigation_policy;
    use zephium_core::ports::engine::EngineEvent;

    /// One watch of `view`'s document. `done` runs on the native callback
    /// thread with the page's report, or `None` when it was cancelled, the
    /// document left, or the answer was not a valid report.
    pub(crate) fn watch(
        view: &wry::WebView,
        last: Option<&str>,
        done: impl FnOnce(Option<CandidateReport>) + Send + 'static,
    ) -> bool {
        crate::platform::cosmetic_pull::evaluate(view, &watch_expression(last), move |result| {
            done(result.as_deref().and_then(parse_report))
        })
    }

    /// One icon address decoded by the page into the fixed raster, if it
    /// would.
    pub(crate) fn rasterize(
        view: &wry::WebView,
        url: &str,
        done: impl FnOnce(Option<Vec<u8>>) + Send + 'static,
    ) -> bool {
        let Some(expression) = raster_expression(url) else {
            return false;
        };
        crate::platform::cosmetic_pull::evaluate(view, &expression, move |result| {
            done(
                result
                    .as_deref()
                    .and_then(zephium_core::icon::decode_rgba32),
            )
        })
    }

    impl EngineHost {
        /// Starts watching the committed document of `id`. The newest call is
        /// the only watch whose reports are used.
        pub(crate) fn discover_favicon(&mut self, id: ItemId) {
            let Some(view) = self.views.get(&id) else {
                return;
            };
            let Some((epoch, page_url)) = view.navigation.committed_snapshot() else {
                return;
            };
            if !navigation_policy::is_allowed_str(&page_url) {
                return;
            }
            let generation = view.favicon_watch.get().wrapping_add(1).max(1);
            view.favicon_watch.set(generation);
            self.favicon_watch_run(id, generation, epoch, page_url, None, 1);
        }

        fn favicon_watch_run(
            &self,
            id: ItemId,
            generation: u64,
            epoch: crate::navigation_epoch::NavigationEpoch,
            page_url: String,
            last: Option<String>,
            run: u8,
        ) {
            let Some(view) = self.views.get(&id) else {
                return;
            };
            let resumed = last.clone();
            let started = watch(&view.view, last.as_deref(), move |report| {
                let _ = crate::host::try_with(move |host| {
                    host.favicon_watch_report(
                        id, generation, epoch, page_url, resumed, run, report,
                    );
                });
            });
            if !started {
                eprintln!("engine: favicon watch was not admitted");
            }
        }

        #[allow(clippy::too_many_arguments)]
        fn favicon_watch_report(
            &mut self,
            id: ItemId,
            generation: u64,
            epoch: crate::navigation_epoch::NavigationEpoch,
            page_url: String,
            last: Option<String>,
            run: u8,
            report: Option<CandidateReport>,
        ) {
            let Some(view) = self.views.get(&id) else {
                return;
            };
            if view.favicon_watch.get() != generation
                || !view.navigation.matches_committed_snapshot(epoch, &page_url)
            {
                return;
            }
            let Some(report) = report else {
                return;
            };
            if !same_address(&report.page_url, &page_url) {
                // The script ran in the document being left; the committed one
                // has no watch yet.
                if run < MAX_WATCH_RUNS {
                    self.favicon_watch_run(id, generation, epoch, page_url, last, run + 1);
                }
                return;
            }
            let complete = report.complete || run >= MAX_WATCH_RUNS;
            view.event_permit.emit(
                &self.sink,
                EngineEvent::FaviconCandidates {
                    id,
                    page_url: page_url.clone(),
                    complete,
                    candidates: report.candidates,
                },
            );
            if !complete {
                self.favicon_watch_run(
                    id,
                    generation,
                    epoch,
                    page_url,
                    Some(report.token),
                    run + 1,
                );
            }
        }

        /// Decodes one declared icon address in the page of `id`.
        pub(crate) fn rasterize_favicon(&mut self, id: ItemId, url: String) {
            let Some(view) = self.views.get(&id) else {
                return;
            };
            let Some((epoch, page_url)) = view.navigation.committed_snapshot() else {
                return;
            };
            if !navigation_policy::is_allowed_str(&page_url) {
                view.event_permit.emit(
                    &self.sink,
                    EngineEvent::FaviconRasterFailed { id, page_url, url },
                );
                return;
            }
            let queued_url = url.clone();
            let queued_page = page_url.clone();
            let started = rasterize(&view.view, &url, move |rgba| {
                let _ = crate::host::try_with(move |host| {
                    host.favicon_raster_done(id, epoch, queued_page, queued_url, rgba);
                });
            });
            if !started {
                view.event_permit.emit(
                    &self.sink,
                    EngineEvent::FaviconRasterFailed { id, page_url, url },
                );
            }
        }

        fn favicon_raster_done(
            &mut self,
            id: ItemId,
            epoch: crate::navigation_epoch::NavigationEpoch,
            page_url: String,
            url: String,
            rgba: Option<Vec<u8>>,
        ) {
            let Some(view) = self.views.get(&id) else {
                return;
            };
            if !view.navigation.matches_committed_snapshot(epoch, &page_url) {
                return;
            }
            let event = match rgba {
                Some(rgba) => EngineEvent::FaviconPixels { id, page_url, rgba },
                None => EngineEvent::FaviconRasterFailed { id, page_url, url },
            };
            view.event_permit.emit(&self.sink, event);
        }
    }
}

#[cfg(all(feature = "agentic-browser", target_os = "macos"))]
pub(super) use supported::{rasterize, watch};

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
impl super::EngineHost {
    pub(crate) fn discover_favicon(&mut self, _id: zephium_core::ids::ItemId) {}
    pub(crate) fn rasterize_favicon(&mut self, _id: zephium_core::ids::ItemId, _url: String) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_names_the_document_it_was_made_for_up_to_its_fragment() {
        assert!(same_address(
            "https://a.example/x?y=1#one",
            "https://a.example/x?y=1#two"
        ));
        assert!(!same_address("https://a.example/x", "https://a.example/y"));
        assert!(!same_address("https://a.example/", "https://b.example/"));
        assert!(!same_address("garbage", "https://a.example/"));
    }
}
