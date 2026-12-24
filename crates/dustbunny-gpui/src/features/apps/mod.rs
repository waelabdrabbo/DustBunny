//! The Applications page: what is installed and what each app left behind.

mod icon;
mod leftovers;
mod list;
mod tools;

pub use icon::{AppIcon, AppIconSize, kept_picture};
#[cfg(test)]
pub use list::tests::app as sample_app;

use crate::components::{Segment, SegmentedControl};
use crate::i18n::t;
use crate::page::Page;
use crate::store::store;
use gpui::{
    AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, ScrollHandle, Window,
};
use leftovers::Leftovers;
use list::AppsList;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum View {
    Apps,
    Leftovers,
}

pub struct AppsPage {
    view: View,
    list: Entity<AppsList>,
    leftovers: Option<Entity<Leftovers>>,
    scroll: ScrollHandle,
}

impl AppsPage {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        store(cx).update(cx, |store, cx| store.load_apps(cx));
        Self {
            view: View::Apps,
            list: cx.new(|cx| AppsList::new(window, cx)),
            leftovers: cfg!(target_os = "macos").then(|| cx.new(|cx| Leftovers::new(window, cx))),
            scroll: ScrollHandle::new(),
        }
    }
}

impl Render for AppsPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = Page::new(t(cx, "apps.title"), &self.scroll).fill();
        let Some(leftovers) = &self.leftovers else {
            return page.child(self.list.clone());
        };
        let this = cx.weak_entity();
        let views = SegmentedControl::new(
            "apps-view",
            t(cx, "apps.title"),
            self.view,
            [
                Segment::new(View::Apps, t(cx, "apps.viewApps")),
                Segment::new(View::Leftovers, t(cx, "apps.viewLeftovers")),
            ],
            move |view, _, cx| {
                let _ = this.update(cx, |this, cx| {
                    this.view = view;
                    cx.notify();
                });
            },
        );
        let page = page.action(views);
        match self.view {
            View::Apps => page.child(self.list.clone()),
            View::Leftovers => page.child(leftovers.clone()),
        }
    }
}
