use crate::components::icon;
use crate::features::parts::picture;
use crate::services::{Services, apps::apps_icon};
use crate::store::services;
use crate::theme::{RADIUS_SM, RADIUS_XS, tokens};
use gpui::{
    App, Global, Image, IntoElement, ParentElement as _, RenderOnce, SharedString, Window, div,
    img, prelude::*, px,
};
use std::collections::HashMap;
use std::sync::Arc;

const ICON_PX: u32 = 64;

/// Every icon read so far; `None` while one is read, or when an app has none.
#[derive(Default)]
struct Icons(HashMap<SharedString, Option<Arc<Image>>>);

impl Global for Icons {}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AppIconSize {
    Tiny,
    Small,
    Medium,
    Large,
}

/// An app's own icon, or a package until it is read.
#[derive(IntoElement)]
pub struct AppIcon {
    id: SharedString,
    size: AppIconSize,
    fallback: &'static str,
}

impl AppIcon {
    pub fn new(id: impl Into<SharedString>, size: AppIconSize) -> Self {
        Self {
            id: id.into(),
            size,
            fallback: "package-bold",
        }
    }

    pub fn fallback(mut self, name: &'static str) -> Self {
        self.fallback = name;
        self
    }
}

/// A picture read once in the background and kept under its id.
pub fn kept_picture(
    id: &SharedString,
    load: impl FnOnce(&Services, String) -> Option<String> + Send + 'static,
    cx: &mut App,
) -> Option<Arc<Image>> {
    let icons = &mut cx.default_global::<Icons>().0;
    if let Some(known) = icons.get(id) {
        return known.clone();
    }
    icons.insert(id.clone(), None);
    let (services, id) = (services(cx), id.clone());
    let asked = id.to_string();
    let found = cx.background_spawn(async move { picture(&load(&services, asked)?) });
    cx.spawn(async move |cx| {
        if let Some(found) = found.await {
            cx.update(|cx| {
                cx.default_global::<Icons>().0.insert(id, Some(found));
                cx.refresh_windows();
            });
        }
    })
    .detach();
    None
}

impl RenderOnce for AppIcon {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let load = |app: &Services, id| apps_icon(app, id, Some(ICON_PX)).ok()?;
        let found = kept_picture(&self.id, load, cx);
        let colors = tokens(cx);
        let (side, glyph, radius) = match self.size {
            AppIconSize::Tiny => (20., 12., RADIUS_XS),
            AppIconSize::Small => (24., 14., RADIUS_XS),
            AppIconSize::Medium => (36., 16., RADIUS_SM),
            AppIconSize::Large => (40., 20., RADIUS_SM),
        };
        let slot = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .rounded(radius)
            .overflow_hidden();
        match found {
            Some(found) => slot
                .size(px(side))
                .child(img(found).size_full().object_fit(gpui::ObjectFit::Contain)),
            None => slot
                .map(|this| {
                    if self.size == AppIconSize::Medium {
                        this.size(px(30.)).m(px(3.))
                    } else {
                        this.size(px(side))
                    }
                })
                .bg(colors.surface_sunken)
                .shadow(colors.shadow_control.clone())
                .child(icon(self.fallback, px(glyph), colors.muted)),
        }
    }
}
