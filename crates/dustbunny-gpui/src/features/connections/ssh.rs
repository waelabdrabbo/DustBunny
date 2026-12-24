//! The form that reaches a server over SSH, shared by a new scan and a
//! reconnect. Its secrets live in the input fields and nowhere else.

use crate::components::{
    Button, ButtonVariant, FormField, IconButton, Select, SelectOption, TextField, field_hint,
    form_error, icon,
};
use crate::i18n::t;
use crate::services::ApiResult;
use crate::services::remote::{
    SshAuthRequest, SshConnectRequest, SshProbeResponse, remote_ssh_test, remote_ssh_trust,
};
use crate::store::{call, pick, store};
use crate::theme::{FONT_MONO, FS_META, RADIUS_MD, tokens};
use dustbunny_core::source::{ScanOrigin, SshAuthKind};
use gpui::{
    App, AppContext as _, Context, Div, Entity, EventEmitter, IntoElement, ParentElement as _,
    Render, SharedString, Subscription, Window, div, prelude::*, px,
};
use gpui_base::LogicalStyledExt as _;
use gpui_component::input::{InputEvent, InputState};

/// What a successful connection is for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum After {
    Stay,
    Scan,
    Browse,
}

/// The server answered, and its folder is known.
pub struct Connected {
    pub request: SshConnectRequest,
    pub after: After,
}

pub struct SshForm {
    host: Entity<InputState>,
    port: Entity<InputState>,
    user: Entity<InputState>,
    root: Entity<InputState>,
    key_path: Entity<InputState>,
    password: Entity<InputState>,
    passphrase: Entity<InputState>,
    method: SshAuthKind,
    reconnects: bool,
    probe: Option<SshProbeResponse>,
    testing: bool,
    /// Grows with every edit, so an answer about older values is dropped.
    edits: u32,
    message: Option<SharedString>,
    error: Option<SharedString>,
    _typed: Vec<Subscription>,
}

impl EventEmitter<Connected> for SshForm {}

fn ssh_port(text: &str) -> u16 {
    match text.trim().parse() {
        Ok(port) if port > 0 => port,
        _ => 22,
    }
}

impl SshForm {
    pub fn new(origin: Option<&ScanOrigin>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut method = SshAuthKind::Agent;
        let mut values = [const { String::new() }; 5];
        values[1] = "22".to_owned();
        if let Some(ScanOrigin::Ssh {
            host,
            port,
            user,
            root,
            auth,
            key_path,
        }) = origin
        {
            method = *auth;
            values = [
                host.clone(),
                port.to_string(),
                user.clone(),
                root.clone(),
                key_path.clone().unwrap_or_default(),
            ];
        }
        let folder = t(cx, "connections.folderPlaceholder");
        let folder = if origin.is_some() { "".into() } else { folder };
        let hints = [
            "server.example.com".into(),
            "".into(),
            "".into(),
            folder,
            "~/.ssh/id_ed25519".into(),
        ];
        let mut input = |value: String, hint: SharedString| {
            cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(hint)
                    .default_value(value)
            })
        };
        let mut plain = values
            .into_iter()
            .zip(hints)
            .map(|(value, hint)| input(value, hint));
        let mut next = || plain.next().expect("five plain fields");
        let (host, port, user, root, key_path) = (next(), next(), next(), next(), next());
        let mut secret = || cx.new(|cx| InputState::new(window, cx).masked(true));
        let (password, passphrase) = (secret(), secret());
        let fields = [
            &host,
            &port,
            &user,
            &root,
            &key_path,
            &password,
            &passphrase,
        ];
        let _typed = fields
            .map(|field| {
                cx.subscribe(field, |this: &mut Self, _, event, cx| match event {
                    InputEvent::Change => this.edited(cx),
                    InputEvent::PressEnter { .. } => this.connect(After::Scan, cx),
                    _ => {}
                })
            })
            .into_iter()
            .collect();
        Self {
            host,
            port,
            user,
            root,
            key_path,
            password,
            passphrase,
            method,
            reconnects: origin.is_some(),
            probe: None,
            testing: false,
            edits: 0,
            message: None,
            error: None,
            _typed,
        }
    }

    fn edited(&mut self, cx: &mut Context<Self>) {
        self.edits += 1;
        self.probe = None;
        self.message = None;
        self.error = None;
        cx.notify();
    }

    fn request(&self, cx: &App) -> SshConnectRequest {
        let text = |field: &Entity<InputState>| field.read(cx).value().trim().to_owned();
        let secret = |field: &Entity<InputState>| field.read(cx).value().to_string();
        SshConnectRequest {
            host: text(&self.host),
            port: ssh_port(&self.port.read(cx).value()),
            user: text(&self.user),
            root: text(&self.root),
            auth: match self.method {
                SshAuthKind::Agent => SshAuthRequest::Agent,
                SshAuthKind::Key => SshAuthRequest::Key {
                    path: Some(text(&self.key_path)).filter(|path| !path.is_empty()),
                    passphrase: Some(secret(&self.passphrase)).filter(|it| !it.is_empty()),
                },
                SshAuthKind::Password => SshAuthRequest::Password {
                    password: secret(&self.password),
                },
            },
        }
    }

    pub fn set_root(&mut self, root: String, window: &mut Window, cx: &mut Context<Self>) {
        self.root
            .update(cx, |input, cx| input.set_value(root, window, cx));
        self.edited(cx);
    }

    pub fn is_testing(&self) -> bool {
        self.testing
    }

    fn is_filled(&self, cx: &App) -> bool {
        [&self.host, &self.user]
            .iter()
            .all(|field| !field.read(cx).value().trim().is_empty())
    }

    fn can_connect(&self, cx: &App) -> bool {
        !self.testing && !store(cx).read(cx).is_starting() && self.is_filled(cx)
    }

    /// Tests the connection, unless it was just tested for something else.
    fn connect(&mut self, after: After, cx: &mut Context<Self>) {
        if !self.can_connect(cx) {
            return;
        }
        let request = self.request(cx);
        if after != After::Stay
            && let Some(SshProbeResponse::Ok { resolved_root, .. }) = &self.probe
        {
            let root = resolved_root.clone();
            return self.connected(request, root, after, cx);
        }
        self.testing = true;
        self.error = None;
        self.message = None;
        cx.notify();
        let (edits, asked) = (self.edits, request.clone());
        call(
            cx,
            move |app| remote_ssh_test(app, asked),
            move |this, result, cx| {
                this.testing = false;
                cx.notify();
                if this.edits == edits {
                    this.tested(request, result, after, cx);
                }
            },
        );
    }

    fn tested(
        &mut self,
        request: SshConnectRequest,
        result: ApiResult<SshProbeResponse>,
        after: After,
        cx: &mut Context<Self>,
    ) {
        let probe = match result {
            Ok(probe) => probe,
            Err(error) => {
                self.error = Some(error.message.into());
                return;
            }
        };
        let mut root = None;
        match &probe {
            SshProbeResponse::Ok { resolved_root, .. } => {
                self.message = Some(t(cx, "connections.connected"));
                root = Some(resolved_root.clone());
            }
            SshProbeResponse::AuthFailed { message }
            | SshProbeResponse::Unreachable { message }
            | SshProbeResponse::NoSftp { message } => self.error = Some(message.clone().into()),
            SshProbeResponse::PassphraseRequired => {
                self.error = Some(t(cx, "connections.passphraseRequired"));
            }
            SshProbeResponse::HostKeyUnknown { .. } | SshProbeResponse::HostKeyMismatch { .. } => {}
        }
        self.probe = Some(probe);
        if let Some(root) = root {
            self.connected(request, root, after, cx);
        }
    }

    fn connected(
        &mut self,
        mut request: SshConnectRequest,
        root: String,
        after: After,
        cx: &mut Context<Self>,
    ) {
        if after != After::Stay {
            request.root = root;
            cx.emit(Connected { request, after });
        }
    }

    fn trust(&mut self, token: String, cx: &mut Context<Self>) {
        call(
            cx,
            move |app| remote_ssh_trust(app, token),
            |this, result, cx| {
                match result {
                    Ok(()) => this.connect(After::Stay, cx),
                    Err(error) => this.error = Some(error.message.into()),
                }
                cx.notify();
            },
        );
    }

    fn choose_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = pick(t(cx, "connections.chooseKey"), false, cx);
        cx.spawn_in(window, async move |this, cx| {
            let picked = picked.await;
            let _ = this.update_in(cx, |this, window, cx| match picked {
                Ok(Some(path)) => {
                    let path = path.display().to_string();
                    this.key_path
                        .update(cx, |input, cx| input.set_value(path, window, cx));
                    this.edited(cx);
                }
                Ok(None) => {}
                Err(error) => {
                    this.error = Some(error.into());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The host key that needs a yes, or the one that changed.
    fn challenge(&self, cx: &mut Context<Self>) -> Option<Div> {
        let (title, fingerprint, token) = match self.probe.as_ref()? {
            SshProbeResponse::HostKeyUnknown {
                fingerprint, token, ..
            } => ("hostKeyUnknown", fingerprint.clone(), Some(token.clone())),
            SshProbeResponse::HostKeyMismatch {
                presented_fingerprint,
                ..
            } => ("hostKeyMismatch", presented_fingerprint.clone(), None),
            _ => return None,
        };
        let colors = tokens(cx).clone();
        let sunken = colors.surface_sunken;
        let (ground, ink) = match token {
            Some(_) => (sunken, colors.muted),
            None => (sunken.blend(colors.negative.alpha(0.1)), colors.negative),
        };
        let glyph = if self.reconnects {
            "shield-warning-bold"
        } else {
            "terminal-window-bold"
        };
        Some(
            div()
                .flex_none()
                .flex_row_dir(cx)
                .items_start()
                .gap(px(12.))
                .p(px(14.))
                .rounded(RADIUS_MD)
                .bg(ground)
                .child(div().flex_none().child(icon(glyph, px(18.), ink)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(t(cx, &format!("connections.{title}")))
                        .child(
                            div()
                                .my(px(6.))
                                .font_family(FONT_MONO)
                                .text_size(FS_META)
                                .child(fingerprint),
                        )
                        .children(token.map(|token| {
                            div().flex_row_dir(cx).child(
                                Button::new("trust-host", t(cx, "connections.trustHost"))
                                    .small()
                                    .variant(ButtonVariant::Ghost)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.trust(token.clone(), cx);
                                    })),
                            )
                        })),
                ),
        )
    }
}

/// "Test connection" and "Scan", for whichever row the dialog keeps them in.
pub fn connect_buttons(form: &Entity<SshForm>, cx: &App) -> [Button; 2] {
    let state = form.read(cx);
    let (testing, starting) = (state.testing, store(cx).read(cx).is_starting());
    let blocked = !state.can_connect(cx);
    let button = |id: &'static str, label, after| {
        let form = form.clone();
        Button::new(id, t(cx, label))
            .on_click(move |_, _, cx| form.update(cx, |form, cx| form.connect(after, cx)))
    };
    [
        button("test-connection", "connections.test", After::Stay)
            .loading(testing)
            .disabled(blocked && !testing),
        button("scan-server", "connections.scan", After::Scan)
            .variant(ButtonVariant::Primary)
            .loading(starting)
            .disabled(blocked && !starting),
    ]
}

impl Render for SshForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let field = |key: &str, state: &Entity<InputState>| {
            let label = t(cx, &format!("connections.{key}"));
            FormField::new(label.clone()).child(TextField::new(state, label))
        };
        let server = div()
            .flex_row_dir(cx)
            .gap(px(12.))
            .child(div().flex_1().min_w_0().child(field("host", &self.host)))
            .child(div().w(px(110.)).child(field("port", &self.port)));
        let user = field("user", &self.user);
        let label = t(cx, "connections.auth");
        let options = [
            (SshAuthKind::Agent, "connections.authAgent"),
            (SshAuthKind::Key, "connections.authKey"),
            (SshAuthKind::Password, "connections.authPassword"),
        ];
        let this = cx.weak_entity();
        let method = FormField::new(label.clone()).child(Select::new(
            "ssh-auth",
            label,
            self.method,
            options.map(|(kind, label)| SelectOption::new(kind, t(cx, label))),
            move |method, _, cx| {
                let _ = this.update(cx, |this, cx| {
                    this.method = method;
                    this.edited(cx);
                });
            },
        ));
        let folder = field("folder", &self.root).when(!self.reconnects, |this| {
            this.child(
                IconButton::new(
                    "browse-server",
                    "folder-open-bold",
                    t(cx, "connections.browse"),
                )
                .small()
                .on_click(cx.listener(|this, _, _, cx| this.connect(After::Browse, cx))),
            )
        });
        let secrets = match self.method {
            SshAuthKind::Agent => Vec::new(),
            SshAuthKind::Password => {
                let password = field("password", &self.password);
                vec![if self.reconnects {
                    password
                } else {
                    password.hint(t(cx, "connections.passwordHint"))
                }]
            }
            SshAuthKind::Key => vec![
                field("keyPath", &self.key_path).child(
                    IconButton::new(
                        "choose-key",
                        "folder-open-bold",
                        t(cx, "connections.chooseKey"),
                    )
                    .small()
                    .on_click(cx.listener(|this, _, window, cx| this.choose_key(window, cx))),
                ),
                field("passphrase", &self.passphrase),
            ],
        };
        let column = div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(server)
            .child(user)
            .child(method);
        let column = if self.reconnects {
            column.child(folder).children(secrets)
        } else {
            column.children(secrets).child(folder)
        };
        column
            .children(self.challenge(cx))
            .children(self.error.clone().map(|error| form_error(error, cx)))
            .children(self.message.clone().map(|text| field_hint(text, cx)))
    }
}

#[cfg(test)]
mod tests {
    use super::ssh_port;

    #[test]
    fn a_port_that_makes_no_sense_is_the_usual_one() {
        assert_eq!(ssh_port(" 2222 "), 2222);
        assert_eq!(
            ["", "0", "-1", "70000", "ssh"].map(ssh_port),
            [22, 22, 22, 22, 22]
        );
    }
}
