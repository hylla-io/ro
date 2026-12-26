//! An applet's view that is on the person's proxy route. [`Routed::new`] is
//! the only way to get one and it sets the route first, and only a
//! [`Routed`] view can be kept or loaded by `view`. So no applet page loads
//! before its view has the route, whatever the order of the code around it.
//! The route is read from [`Outbound`], which holds the stored setting
//! before any window exists. Everything here is on the main thread.

use std::collections::HashMap;
use std::ops::Deref;

use ro_core::proxy::ProxyServer;
use ro_public_fetch::outbound::Outbound;

use super::rules::ViewBook;

/// What a view's route needs of the view; a test gives a hand-written one.
pub(super) trait RouteView {
    fn route(&self, proxy: Option<&ProxyServer>) -> Result<(), &'static str>;
}

impl RouteView for wry::WebView {
    fn route(&self, proxy: Option<&ProxyServer>) -> Result<(), &'static str> {
        ro_engine::route_own_view(self, proxy)
    }
}

/// A view whose store has the route.
pub(super) struct Routed<V>(V);

impl<V: RouteView> Routed<V> {
    /// Puts `view`, which has loaded nothing yet, on the route. On an error
    /// there is no view.
    pub(super) fn new(view: V, outbound: &Outbound) -> Result<Self, &'static str> {
        view.route(outbound.app_proxy().as_ref())?;
        Ok(Self(view))
    }
}

impl<V> Deref for Routed<V> {
    type Target = V;

    fn deref(&self) -> &V {
        &self.0
    }
}

/// The setting changed: every view takes the new route, and its page loads
/// again so nothing it holds open (a WebSocket) stays on the old one. A page
/// that is gone already loads when the person opens it. Returns the applets
/// whose view could not take the route; their pages must not stay.
pub(super) fn follow<V: RouteView>(
    views: &HashMap<String, Routed<V>>,
    book: &ViewBook,
    outbound: &Outbound,
    mut load: impl FnMut(&Routed<V>, &str),
) -> Vec<String> {
    let proxy = outbound.app_proxy();
    let mut lost = Vec::new();
    for (name, view) in views {
        if let Err(error) = view.route(proxy.as_ref()) {
            eprintln!("applets: the view of {name} is closed: {error}");
            lost.push(name.clone());
        } else if book.has_page(name) {
            load(view, name);
        }
    }
    lost
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use std::cell::RefCell;

    use ro_core::proxy::from_settings;

    /// Records each route it was given, and each load.
    #[derive(Default)]
    pub(in crate::applet) struct FakeView {
        pub(in crate::applet) seen: RefCell<Vec<Seen>>,
        refuses: bool,
    }

    #[derive(Clone, Debug, PartialEq)]
    pub(in crate::applet) enum Seen {
        Route(Option<ProxyServer>),
        Load,
    }

    impl RouteView for FakeView {
        fn route(&self, proxy: Option<&ProxyServer>) -> Result<(), &'static str> {
            if self.refuses {
                return Err("the proxy could not be set up");
            }
            self.seen.borrow_mut().push(Seen::Route(proxy.cloned()));
            Ok(())
        }
    }

    fn refusing() -> FakeView {
        FakeView {
            refuses: true,
            ..FakeView::default()
        }
    }

    #[test]
    fn a_new_view_has_the_route_or_is_not_made() {
        let outbound = Outbound::new();
        for proxy in [
            None,
            from_settings("socks5", "127.0.0.1:9050"),
            from_settings("http", "proxy.example.com:3128"),
        ] {
            outbound.set_app_proxy(proxy.clone());
            let view = Routed::new(FakeView::default(), &outbound).unwrap();
            assert_eq!(*view.seen.borrow(), [Seen::Route(proxy)]);
        }
        assert!(Routed::new(refusing(), &outbound).is_err());
    }

    #[test]
    fn a_change_reroutes_every_view_before_it_loads_its_page_again() {
        let outbound = Outbound::new();
        let mut book = ViewBook::default();
        let mut views = HashMap::new();
        for name in ["shown", "hidden", "gone", "lost"] {
            book.open(name);
            let view = Routed::new(FakeView::default(), &outbound).unwrap();
            views.insert(name.to_owned(), view);
        }
        book.hide("hidden");
        // Its page process went away while it was hidden.
        book.hide("gone");
        book.crashed("gone");
        views.insert("lost".to_owned(), Routed(refusing()));
        let new = from_settings("socks5", "127.0.0.1:9050");
        outbound.set_app_proxy(new.clone());

        let lost = follow(&views, &book, &outbound, |view, _| {
            view.seen.borrow_mut().push(Seen::Load);
        });

        assert_eq!(lost, ["lost"]);
        let before = Seen::Route(None);
        let after = Seen::Route(new);
        for (name, seen) in [
            ("shown", vec![before.clone(), after.clone(), Seen::Load]),
            ("hidden", vec![before.clone(), after.clone(), Seen::Load]),
            ("gone", vec![before, after]),
            ("lost", vec![]),
        ] {
            assert_eq!(*views[name].seen.borrow(), seen, "{name}");
        }
    }
}
