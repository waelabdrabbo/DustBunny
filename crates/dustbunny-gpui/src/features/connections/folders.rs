//! Walks the folders of a server or a cloud drive to choose one.

use crate::components::{
    Button, ButtonVariant, DIALOG_MD, DialogFrame, IconButton, LoadingShape, LoadingState, Modal,
    TextField, control, dialog_actions, dialog_body, dialog_content, form_error, icon, open_modal,
};
use crate::i18n::t;
use crate::services::remote::{
    SshConnectRequest, SshDirsRequest, remote_cloud_browse, remote_ssh_dirs,
};
use crate::store::{Loaded, load_then};
use crate::theme::{RADIUS_SM, tokens};
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render,
    Role, SharedString, Subscription, Window, div, prelude::*, px,
};
use gpui_base::LogicalStyledExt as _;
use gpui_component::WindowExt as _;
use gpui_component::input::{InputEvent, InputState};
use std::rc::Rc;

#[derive(Clone)]
pub enum Place {
    Server(SshConnectRequest),
    Drive(String),
}

struct Listing {
    path: String,
    /// Name and path of each folder.
    folders: Vec<(SharedString, String)>,
}

type OnPick = Rc<dyn Fn(String, &mut Window, &mut App)>;

pub struct FolderDialog {
    place: Place,
    typed: Entity<InputState>,
    listing: Loaded<Listing>,
    on_pick: OnPick,
    _typed: Subscription,
}

/// The folder above, or none at the top.
fn parent(path: &str) -> Option<&str> {
    let path = path.trim_end_matches('/');
    if path.is_empty() || path == "~" {
        return None;
    }
    Some(path.rsplit_once('/').map_or("", |(parent, _)| parent))
}

impl FolderDialog {
    pub fn open(
        place: Place,
        path: String,
        on_pick: impl Fn(String, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let dialog = cx.new(|cx| {
            let typed = cx.new(|cx| InputState::new(window, cx).placeholder("/"));
            let mut this = Self {
                place,
                listing: Loaded::default(),
                on_pick: Rc::new(on_pick),
                _typed: cx.subscribe_in(&typed, window, |this: &mut Self, _, event, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        this.go_typed(window, cx);
                    }
                }),
                typed,
            };
            this.go(path, window, cx);
            this
        });
        open_modal(dialog, window, cx);
    }

    fn go(&mut self, path: String, window: &Window, cx: &mut Context<Self>) {
        let place = self.place.clone();
        let window = window.window_handle();
        load_then(
            self,
            |this| &mut this.listing,
            cx,
            move |_| match place {
                Place::Server(connection) => {
                    let found = remote_ssh_dirs(SshDirsRequest {
                        connection,
                        directory: path,
                    })?;
                    let folders = found.dirs.into_iter();
                    Ok(Listing {
                        path: found.path,
                        folders: folders.map(|it| (it.name.into(), it.path)).collect(),
                    })
                }
                Place::Drive(remote) => {
                    let found = remote_cloud_browse(remote, path.clone())?;
                    Ok(Listing {
                        path,
                        folders: found
                            .into_iter()
                            .map(|it| (it.name.into(), it.path))
                            .collect(),
                    })
                }
            },
            move |this, cx| {
                let (Some(listing), None) = (&this.listing.data, &this.listing.error) else {
                    return;
                };
                let (typed, path) = (this.typed.clone(), listing.path.clone());
                cx.defer(move |cx| {
                    let _ = window.update(cx, |_, window, cx| {
                        typed.update(cx, |input, cx| input.set_value(path, window, cx));
                    });
                });
            },
        );
        cx.notify();
    }

    fn typed(&self, cx: &App) -> String {
        self.typed.read(cx).value().trim().to_owned()
    }

    fn go_typed(&mut self, window: &Window, cx: &mut Context<Self>) {
        let path = self.typed(cx);
        if !path.is_empty() {
            self.go(path, window, cx);
        }
    }

    fn path(&self) -> &str {
        self.listing.data.as_ref().map_or("", |it| it.path.as_str())
    }

    fn pick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.typed(cx);
        let path = if typed.is_empty() {
            self.path().to_owned()
        } else {
            typed
        };
        window.close_dialog(cx);
        (self.on_pick.clone())(path, window, cx);
    }

    fn list(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = tokens(cx).clone();
        if self.listing.is_loading() {
            let label = t(cx, "common.loading");
            return LoadingState::new(label, LoadingShape::CompactRows, 5).into_any_element();
        }
        if let Some(error) = &self.listing.error {
            return form_error(error.message.clone(), cx).into_any_element();
        }
        let folders = self.listing.data.as_ref().map(|it| it.folders.as_slice());
        let folders = folders.unwrap_or_default();
        if folders.is_empty() {
            return div()
                .text_color(colors.muted)
                .child(t(cx, "connections.noFolders"))
                .into_any_element();
        }
        let rows = folders.iter().enumerate().map(|(index, (name, path))| {
            let path = path.clone();
            div().id(index).role(Role::ListItem).child(
                control("folder", None, cx)
                    .accessibility_label(name.clone())
                    .group("folder")
                    .w_full()
                    .flex_row_dir(cx)
                    .items_center()
                    .gap(px(10.))
                    .px(px(10.))
                    .py(px(8.))
                    .rounded(RADIUS_SM)
                    .hover(|style| style.bg(colors.row_hover))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.go(path.clone(), window, cx);
                    }))
                    .child(icon("folder-bold", px(16.), colors.muted))
                    .child(div().flex_1().min_w_0().truncate().child(name.clone())),
            )
        });
        div()
            .id("folders")
            .role(Role::List)
            .flex()
            .flex_col()
            .gap(px(2.))
            .children(rows)
            .into_any_element()
    }
}

impl Modal for FolderDialog {
    fn frame(&self, _: &Window, cx: &App) -> DialogFrame {
        let mut frame = DialogFrame::new(t(
            cx,
            match self.place {
                Place::Server(_) => "connections.browseSshTitle",
                Place::Drive(_) => "connections.browseCloudTitle",
            },
        ));
        frame.width = DIALOG_MD;
        frame.height = Some(px(480.));
        frame
    }
}

impl Render for FolderDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let above = parent(self.path()).map(str::to_owned);
        let bar = div()
            .flex_none()
            .flex_row_dir(cx)
            .items_center()
            .gap(px(8.))
            .mb(px(10.))
            .child(
                IconButton::new("folder-up", "caret-up-bold", t(cx, "connections.up"))
                    .small()
                    .disabled(above.is_none())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(above) = above.clone() {
                            this.go(above, window, cx);
                        }
                    })),
            )
            .child(TextField::new(&self.typed, t(cx, "connections.folderPath")))
            .child(
                Button::new("folder-go", t(cx, "connections.go"))
                    .small()
                    .variant(ButtonVariant::Ghost)
                    .on_click(cx.listener(|this, _, window, cx| this.go_typed(window, cx))),
            );
        dialog_content()
            .child(bar)
            .child(dialog_body().child(self.list(cx)))
            .child(
                dialog_actions(cx)
                    .child(
                        Button::new("cancel", t(cx, "common.cancel"))
                            .variant(ButtonVariant::Ghost)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("use-folder", t(cx, "connections.useFolder"))
                            .variant(ButtonVariant::Primary)
                            .on_click(cx.listener(|this, _, window, cx| this.pick(window, cx))),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::parent;

    #[test]
    fn walking_up_stops_at_the_top() {
        assert_eq!(parent("/home/you/"), Some("/home"));
        assert_eq!(parent("/home"), Some(""));
        assert_eq!(parent("photos"), Some(""));
        assert_eq!([parent("/"), parent(""), parent("~")], [None; 3]);
    }
}
