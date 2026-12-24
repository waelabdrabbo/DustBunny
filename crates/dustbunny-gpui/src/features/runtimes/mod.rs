//! The Dev & AI page: local models, containers and caches, and the build
//! output left in projects.

mod marks;
mod panel;
mod projects;
mod review;

use crate::components::{Segment, SegmentedControl};
use crate::i18n::t;
use crate::page::Page;
use gpui::{
    AppContext as _, Context, Entity, Global, IntoElement, ParentElement as _, Render,
    ScrollHandle, Window,
};
use panel::RuntimesPanel;
use projects::Projects;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tab {
    Runtimes,
    Projects,
}

/// A project scan outlives the page, so coming back finds its results.
struct KeptProjects(Entity<Projects>);

impl Global for KeptProjects {}

pub struct RuntimesPage {
    tab: Tab,
    panel: Entity<RuntimesPanel>,
    projects: Entity<Projects>,
    scroll: ScrollHandle,
}

impl RuntimesPage {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let kept = cx.try_global::<KeptProjects>().map(|kept| kept.0.clone());
        let projects = kept.unwrap_or_else(|| {
            let projects = cx.new(|cx| Projects::new(window, cx));
            cx.set_global(KeptProjects(projects.clone()));
            projects
        });
        Self {
            tab: Tab::Runtimes,
            panel: cx.new(|cx| RuntimesPanel::new(window, cx)),
            projects,
            scroll: ScrollHandle::new(),
        }
    }
}

impl Render for RuntimesPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.weak_entity();
        let tabs = SegmentedControl::new(
            "runtimes-view",
            t(cx, "runtimes.viewSwitcherLabel"),
            self.tab,
            [
                Segment::new(Tab::Runtimes, t(cx, "runtimes.tabRuntimes")),
                Segment::new(Tab::Projects, t(cx, "runtimes.tabProjects")),
            ],
            move |tab, _, cx| {
                let _ = this.update(cx, |this, cx| {
                    this.tab = tab;
                    cx.notify();
                });
            },
        );
        let page = Page::new(t(cx, "runtimes.title"), &self.scroll)
            .fill()
            .action(tabs);
        match self.tab {
            Tab::Runtimes => page.child(self.panel.clone()),
            Tab::Projects => page.child(self.projects.clone()),
        }
    }
}
