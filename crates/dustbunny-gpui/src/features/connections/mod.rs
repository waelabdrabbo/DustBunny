//! Read-only scans of other machines and cloud drives.

mod cloud;
mod folders;
mod ssh;

use crate::components::{
    Button, ButtonVariant, DIALOG_LG, DIALOG_SM, DialogFrame, Feedback, IconButton, Illustration,
    LoadingShape, LoadingState, Modal, PILL, RowMarkSize, TabItem, Tabs, dialog_actions,
    dialog_body, dialog_close, dialog_content, dialog_title, field_hint, form_error, icon,
    illustration_at, open_modal, row_mark,
};
use crate::i18n::{t, t_with};
use crate::services::open::open_url;
use crate::services::remote::{CloudConnectRequest, remote_cloud_status};
use crate::services::scan::{StartScanRequest, StartSource};
use crate::store::{Loaded, call, load, store};
use crate::theme::{FONT_MONO, FS_BODY, FS_META, FS_READ, RADIUS_MD, tokens};
use cloud::ConnectDialog;
use dustbunny_core::remote::rclone::{CloudStatus, LocalSync, provider_name};
use dustbunny_core::source::ScanOrigin;
use folders::{FolderDialog, Place};
use gpui::{
    AnyElement, App, AppContext as _, ClipboardItem, Context, Div, Entity, FontWeight, IntoElement,
    ParentElement as _, Render, SharedString, Subscription, Window, div, prelude::*, px, size,
};
use gpui_base::LogicalStyledExt as _;
use gpui_component::WindowExt as _;
use ssh::{After, Connected, SshForm, connect_buttons};
use std::time::Duration;

const INSTALL: &str = if cfg!(windows) {
    "winget install Rclone.Rclone"
} else if cfg!(target_os = "macos") {
    "brew install rclone"
} else {
    "sudo apt install rclone"
};
const PROVIDERS: [&str; 3] = ["google_drive", "onedrive", "dropbox"];

fn provider_label(provider: &str) -> &str {
    let known = match provider {
        "google_drive" => "drive",
        other => other,
    };
    match provider_name(known) {
        "rclone remote" if !provider.is_empty() => provider,
        name => name,
    }
}

/// Opens a web page, and says so where it was asked for when that fails.
fn open_link<V: 'static>(
    url: String,
    cx: &mut Context<V>,
    fails: impl FnOnce(&mut V, String, &mut Context<V>) + 'static,
) {
    call(
        cx,
        move |_| open_url(&url).map_err(|error| error.to_string()),
        |this, result, cx| {
            if let Err(error) = result {
                fails(this, error, cx);
                cx.notify();
            }
        },
    );
}

/// Starts a scan from a dialog: it closes on success and shows a failure itself.
fn start(request: StartScanRequest, feedback: &Entity<Feedback>, window: &Window, cx: &mut App) {
    let (feedback, window) = (feedback.clone(), window.window_handle());
    store(cx).update(cx, |store, cx| {
        store.start_then(request, cx, move |failure, cx| {
            cx.defer(move |cx| match failure {
                Some(message) => {
                    feedback.update(cx, |feedback, cx| feedback.notify(None, message, cx));
                }
                None => {
                    let _ = window.update(cx, |_, window, cx| window.close_dialog(cx));
                }
            });
        });
    });
}

fn from(source: StartSource) -> StartScanRequest {
    StartScanRequest {
        source: Some(source),
        ..StartScanRequest::default()
    }
}

/// Measures a recorded source again. A server asks for its secrets first.
pub fn open_origin(origin: &ScanOrigin, window: &mut Window, cx: &mut App) {
    match origin {
        ScanOrigin::Local => {}
        ScanOrigin::Ssh { .. } => ReconnectDialog::open(origin, window, cx),
        ScanOrigin::Cloud {
            remote,
            path,
            provider,
        } => {
            let source = StartSource::Cloud(CloudConnectRequest {
                remote: remote.clone(),
                path: path.clone(),
                provider: provider.clone(),
            });
            store(cx).update(cx, |store, cx| store.start(from(source), cx));
        }
    }
}

struct ReconnectDialog {
    form: Entity<SshForm>,
    feedback: Entity<Feedback>,
    _subscriptions: [Subscription; 4],
}

impl ReconnectDialog {
    fn open(origin: &ScanOrigin, window: &mut Window, cx: &mut App) {
        let shared = store(cx);
        let dialog = cx.new(|cx| {
            let form = cx.new(|cx| SshForm::new(Some(origin), window, cx));
            let feedback = cx.new(|_| Feedback::default());
            Self {
                _subscriptions: [
                    cx.observe(&form, |_, _, cx| cx.notify()),
                    cx.observe(&feedback, |_, _, cx| cx.notify()),
                    cx.observe(&shared, |_, _, cx| cx.notify()),
                    cx.subscribe_in(&form, window, |this: &mut Self, _, event, window, cx| {
                        let Connected { request, .. } = event;
                        let source = StartSource::Ssh(request.clone());
                        start(from(source), &this.feedback, window, cx);
                    }),
                ],
                form,
                feedback,
            }
        });
        open_modal(dialog, window, cx);
    }
}

impl Modal for ReconnectDialog {
    fn frame(&self, _: &Window, cx: &App) -> DialogFrame {
        let mut frame = DialogFrame::new(t(cx, "connections.reconnectTitle"));
        frame.width = DIALOG_SM;
        frame.feedback = Some(self.feedback.clone());
        frame
    }
}

impl Render for ReconnectDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let busy = self.form.read(cx).is_testing() || store(cx).read(cx).is_starting();
        dialog_content()
            .child(
                dialog_body()
                    .gap(px(14.))
                    .child(self.form.clone())
                    .child(field_hint(t(cx, "connections.readOnlyHint"), cx)),
            )
            .child(
                dialog_actions(cx)
                    .child(
                        Button::new("cancel", t(cx, "common.cancel"))
                            .variant(ButtonVariant::Ghost)
                            .disabled(busy)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .children(connect_buttons(&self.form, cx)),
            )
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Ssh,
    Cloud,
}

pub struct RemoteScanDialog {
    mode: Mode,
    form: Entity<SshForm>,
    cloud: Loaded<CloudStatus>,
    copied: bool,
    error: Option<SharedString>,
    feedback: Entity<Feedback>,
    _subscriptions: [Subscription; 4],
}

impl RemoteScanDialog {
    pub fn open(window: &mut Window, cx: &mut App) {
        let shared = store(cx);
        let dialog = cx.new(|cx| {
            let form = cx.new(|cx| SshForm::new(None, window, cx));
            let feedback = cx.new(|_| Feedback::default());
            Self {
                mode: Mode::Ssh,
                cloud: Loaded::default(),
                copied: false,
                error: None,
                _subscriptions: [
                    cx.observe(&form, |_, _, cx| cx.notify()),
                    cx.observe(&feedback, |_, _, cx| cx.notify()),
                    cx.observe(&shared, |_, _, cx| cx.notify()),
                    cx.subscribe_in(&form, window, Self::connected),
                ],
                form,
                feedback,
            }
        });
        open_modal(dialog, window, cx);
    }

    fn connected(
        &mut self,
        form: &Entity<SshForm>,
        Connected { request, after }: &Connected,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if *after == After::Scan {
            let source = StartSource::Ssh(request.clone());
            return start(from(source), &self.feedback, window, cx);
        }
        let root = match request.root.as_str() {
            "" => "~".to_owned(),
            root => root.to_owned(),
        };
        let (form, place) = (form.clone(), Place::Server(request.clone()));
        window.defer(cx, move |window, cx| {
            let pick = move |path: String, window: &mut Window, cx: &mut App| {
                form.update(cx, |form, cx| form.set_root(path, window, cx));
            };
            FolderDialog::open(place, root, pick, window, cx);
        });
    }

    fn check_cloud(&mut self, cx: &mut Context<Self>) {
        load(
            self,
            |this| &mut this.cloud,
            cx,
            |_| Ok(remote_cloud_status()),
        );
        cx.notify();
    }

    fn scan_drive(
        &self,
        remote: String,
        path: String,
        provider: Option<String>,
        window: &Window,
        cx: &mut App,
    ) {
        let source = StartSource::Cloud(CloudConnectRequest {
            remote,
            path,
            provider,
        });
        start(from(source), &self.feedback, window, cx);
    }

    fn browse_drive(
        &self,
        remote: String,
        provider: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (this, place) = (cx.weak_entity(), Place::Drive(remote.clone()));
        window.defer(cx, move |window, cx| {
            let pick = move |path: String, window: &mut Window, cx: &mut App| {
                let _ = this.update(cx, |this, cx| {
                    this.scan_drive(remote.clone(), path, provider.clone(), window, cx);
                });
            };
            FolderDialog::open(place, String::new(), pick, window, cx);
        });
    }

    fn connect(&self, provider: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        window.defer(cx, move |window, cx| {
            let done = move |remote: String, window: &mut Window, cx: &mut App| {
                let _ = this.update(cx, |this, cx| {
                    this.check_cloud(cx);
                    this.browse_drive(remote, None, window, cx);
                });
            };
            ConnectDialog::open(provider, done, window, cx);
        });
    }

    fn copy_command(&mut self, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(INSTALL.to_owned()));
        self.copied = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1800))
                .await;
            let _ = this.update(cx, |this, cx| {
                this.copied = false;
                cx.notify();
            });
        })
        .detach();
    }

    fn missing(&self, cx: &mut Context<Self>) -> Div {
        let colors = tokens(cx).clone();
        let action = |id: &'static str, label: &str| {
            Button::new(id, t(cx, label))
                .small()
                .variant(ButtonVariant::Ghost)
        };
        let command = div()
            .flex_row_dir(cx)
            .items_center()
            .gap(px(8.))
            .mt(px(8.))
            .py(px(2.))
            .ps(px(12.), cx)
            .pe(px(2.), cx)
            .rounded(PILL)
            .bg(colors.surface)
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_family(FONT_MONO)
                    .text_size(FS_META)
                    .child(INSTALL),
            )
            .child(
                IconButton::new(
                    "copy-command",
                    if self.copied {
                        "check-bold"
                    } else {
                        "copy-bold"
                    },
                    t(cx, "connections.copyInstallCommand"),
                )
                .small()
                .on_click(cx.listener(|this, _, _, cx| this.copy_command(cx))),
            );
        div()
            .flex_row_dir(cx)
            .items_start()
            .gap(px(14.))
            .p(px(16.))
            .rounded(RADIUS_MD)
            .bg(colors.surface_sunken)
            .child(illustration_at(
                Illustration::CloudMissing,
                size(px(92.), px(76.)),
                cx,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .child(t(cx, "connections.rcloneMissing")),
                    )
                    .child(field_hint(t(cx, "connections.rcloneInstallHint"), cx))
                    .child(div().flex_row_dir(cx).child(command)),
            )
            .child(
                div()
                    .flex_none()
                    .flex_row_dir(cx)
                    .gap(px(4.))
                    .child(
                        action("check-again", "connections.checkAgain")
                            .on_click(cx.listener(|this, _, _, cx| this.check_cloud(cx))),
                    )
                    .child(action("rclone-guide", "connections.rcloneGuide").on_click(
                        cx.listener(|_, _, _, cx| {
                            let url = "https://rclone.org/install/".to_owned();
                            open_link(url, cx, |this, error, _| {
                                this.error = Some(error.into());
                            });
                        }),
                    )),
            )
    }

    fn drives(&self, status: &CloudStatus, starting: bool, cx: &mut Context<Self>) -> Div {
        let connect = PROVIDERS.map(|provider| {
            let named = [("provider", provider_label(provider))];
            Button::new(provider, t_with(cx, "connections.connectProvider", &named))
                .small()
                .variant(ButtonVariant::Ghost)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.connect(provider, window, cx);
                }))
        });
        let error = status.error.clone();
        let list = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .children(status.remotes.iter().map(|drive| {
                let kind = provider_label(&drive.provider);
                let detail = match drive.description.as_deref().filter(|it| !it.is_empty()) {
                    Some(description) => format!("{kind} · {description}"),
                    None => kind.to_owned(),
                };
                let (name, provider) = (drive.name.clone(), Some(drive.provider.clone()));
                let (browsed, of) = (name.clone(), provider.clone());
                source_row("cloud-bold", &drive.name, detail, cx)
                    .child(
                        Button::new(format!("browse-{name}"), t(cx, "connections.browse"))
                            .small()
                            .variant(ButtonVariant::Ghost)
                            .disabled(starting)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.browse_drive(browsed.clone(), of.clone(), window, cx);
                            })),
                    )
                    .child(
                        Button::new(format!("scan-{name}"), t(cx, "connections.scan"))
                            .small()
                            .disabled(starting)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let (name, provider) = (name.clone(), provider.clone());
                                this.scan_drive(name, String::new(), provider, window, cx);
                            })),
                    )
            }))
            .when(status.remotes.is_empty(), |this| {
                this.child(
                    div()
                        .text_color(tokens(cx).muted)
                        .child(t(cx, "connections.noRemotes")),
                )
            });
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(
                div()
                    .flex_row_dir(cx)
                    .flex_wrap()
                    .gap(px(8.))
                    .children(connect),
            )
            .children(error.map(|error| form_error(error, cx)))
            .child(list)
    }

    fn synced(&self, folders: &[LocalSync], cx: &mut Context<Self>) -> Div {
        let rows = folders.iter().enumerate().map(|(index, folder)| {
            let kind = provider_label(&folder.provider);
            let detail = if kind == folder.name {
                folder.path.clone()
            } else {
                kind.to_owned()
            };
            let path = folder.path.clone();
            source_row("hard-drive-bold", &folder.name, detail, cx).child(
                Button::new(("scan-synced", index), t(cx, "connections.scan"))
                    .small()
                    .variant(ButtonVariant::Ghost)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let request = StartScanRequest {
                            roots: vec![path.clone()],
                            ..StartScanRequest::default()
                        };
                        start(request, &this.feedback, window, cx);
                    })),
            )
        });
        div()
            .child(
                div()
                    .mb(px(4.))
                    .text_size(FS_BODY)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(t(cx, "connections.localSync")),
            )
            .child(field_hint(t(cx, "connections.localSyncHint"), cx))
            .child(
                div()
                    .mt(px(8.))
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .children(rows),
            )
    }

    fn cloud(&self, cx: &mut Context<Self>) -> AnyElement {
        let panel = div().flex().flex_col().gap(px(16.));
        if self.cloud.is_waiting() {
            let label = t(cx, "common.loading");
            return LoadingState::new(label, LoadingShape::Rows, 3).into_any_element();
        }
        if let Some(error) = &self.cloud.error {
            return form_error(error.message.clone(), cx).into_any_element();
        }
        let Some(status) = self.cloud.data.clone() else {
            return panel.into_any_element();
        };
        let starting = store(cx).read(cx).is_starting();
        let main = if status.installed {
            self.drives(&status, starting, cx)
        } else {
            self.missing(cx)
        };
        let synced = !status.local_sync.is_empty();
        panel
            .child(main)
            .children(self.error.clone().map(|error| form_error(error, cx)))
            .children(synced.then(|| self.synced(&status.local_sync, cx)))
            .child(field_hint(t(cx, "connections.readOnlyHint"), cx))
            .into_any_element()
    }
}

fn source_row(glyph: &'static str, name: &str, detail: String, cx: &App) -> Div {
    let muted = tokens(cx).muted;
    div()
        .flex_row_dir(cx)
        .items_center()
        .gap(px(12.))
        .py(px(8.))
        .child(row_mark(
            icon(glyph, px(16.), muted),
            RowMarkSize::LargeTile,
            cx,
        ))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(name.to_owned()),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(FS_META)
                        .text_color(muted)
                        .child(detail),
                ),
        )
}

impl Modal for RemoteScanDialog {
    fn frame(&self, _: &Window, cx: &App) -> DialogFrame {
        let mut frame = DialogFrame::new(t(cx, "connections.title"));
        frame.bare = true;
        frame.width = DIALOG_LG;
        frame.height = Some(px(640.));
        frame.feedback = Some(self.feedback.clone());
        frame
    }
}

impl Render for RemoteScanDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let installed = self.cloud.data.as_ref().is_none_or(|it| it.installed);
        let title = t(cx, "connections.title");
        let head = div()
            .flex_none()
            .flex_row_dir(cx)
            .items_center()
            .gap(px(8.))
            .mb(px(18.))
            .child(div().flex_1().child(dialog_title(title.clone())))
            .when(self.mode == Mode::Cloud && installed, |this| {
                this.child(
                    IconButton::new(
                        "refresh-cloud",
                        "arrows-clockwise-bold",
                        t(cx, "connections.checkAgain"),
                    )
                    .small()
                    .on_click(cx.listener(|this, _, _, cx| this.check_cloud(cx))),
                )
            })
            .child(dialog_close(false, cx));
        let this = cx.weak_entity();
        let tabs = Tabs::new(
            "remote-mode",
            title,
            self.mode,
            [
                TabItem::new(Mode::Ssh, t(cx, "connections.sshTitle")).icon("hard-drives-bold"),
                TabItem::new(Mode::Cloud, t(cx, "connections.cloudTitle")).icon("cloud-bold"),
            ],
            move |mode, _, cx| {
                let _ = this.update(cx, |this, cx| {
                    this.mode = mode;
                    if mode == Mode::Cloud {
                        this.check_cloud(cx);
                    }
                    cx.notify();
                });
            },
        );
        let hint = |key| {
            div()
                .text_size(FS_READ)
                .text_color(tokens(cx).muted)
                .child(t(cx, key))
        };
        let body = dialog_body().gap(px(16.));
        let body = match self.mode {
            Mode::Ssh => body
                .child(hint("connections.sshHint"))
                .child(self.form.clone())
                .child(
                    div()
                        .flex_row_dir(cx)
                        .flex_wrap()
                        .gap(px(8.))
                        .children(connect_buttons(&self.form, cx)),
                )
                .child(field_hint(t(cx, "connections.readOnlyHint"), cx)),
            Mode::Cloud => body
                .child(hint("connections.cloudHint"))
                .child(self.cloud(cx)),
        };
        dialog_content()
            .child(head)
            .child(div().flex_none().mb(px(18.)).child(tabs))
            .child(body)
    }
}

#[cfg(test)]
mod tests {
    use super::provider_label;

    #[test]
    fn a_provider_reads_as_its_product() {
        assert_eq!(provider_label("google_drive"), "Google Drive");
        assert_eq!(provider_label("drive"), "Google Drive");
        assert_eq!(provider_label("mega"), "mega");
        assert_eq!(provider_label(""), "rclone remote");
    }
}
