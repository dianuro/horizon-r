//! Settings' Account card in the glass look, as the mockup's: who plays now (a big head, the
//! name, how), and the Microsoft card beside it with its white Sign in with Microsoft button.
//!
//! Not in the mockup, kept in its patterns: the Microsoft accounts already signed in (in the
//! Microsoft card, with Play as, Refresh and Sign out), the sign-in's code, progress and problems.

use super::*;
use crate::glass_ui::{self as ui, white, Tone};
use horizon_theme::glass::{ink, radius};

/// Which account form the Settings page shows.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum AccountFormMode {
    Yggdrasil,
    Offline,
}

/// A text field of the account form.
#[derive(Clone, Copy, PartialEq, Eq)]
enum AccountField {
    Server,
    Username,
    Password,
    OfflineName,
}

/// The LittleSkin and offline account form's state. Passwords live only in the field until the
/// sign-in thread takes a copy; the field is cleared when the form closes.
pub(crate) struct AccountForm {
    pub open: bool,
    pub mode: AccountFormMode,
    server: line_edit::LineEdit,
    username: line_edit::LineEdit,
    password: line_edit::LineEdit,
    offline_name: line_edit::LineEdit,
    pub(crate) server_focus: FocusHandle,
    pub(crate) username_focus: FocusHandle,
    pub(crate) password_focus: FocusHandle,
    pub(crate) offline_focus: FocusHandle,
    pub server_focused: bool,
    pub username_focused: bool,
    pub password_focused: bool,
    pub offline_focused: bool,
    pub busy: bool,
    pub error: Option<String>,
    pub profiles: Vec<(String, String)>,
    pending: Option<account::YggdrasilSignIn>,
    target: Option<account::Account>,
}

impl AccountForm {
    pub(crate) fn new(cx: &mut Context<Launcher>) -> Self {
        Self {
            open: false,
            mode: AccountFormMode::Yggdrasil,
            server: line_edit::LineEdit::new(account::LITTLESKIN_ROOT.to_owned(), 256, 44),
            username: line_edit::LineEdit::new(String::new(), 128, 44),
            password: line_edit::LineEdit::new(String::new(), 128, 44),
            offline_name: line_edit::LineEdit::new(String::new(), 32, 44),
            server_focus: cx.focus_handle(),
            username_focus: cx.focus_handle(),
            password_focus: cx.focus_handle(),
            offline_focus: cx.focus_handle(),
            server_focused: false,
            username_focused: false,
            password_focused: false,
            offline_focused: false,
            busy: false,
            error: None,
            profiles: Vec::new(),
            pending: None,
            target: None,
        }
    }

    fn input(&self, field: AccountField) -> &line_edit::LineEdit {
        match field {
            AccountField::Server => &self.server,
            AccountField::Username => &self.username,
            AccountField::Password => &self.password,
            AccountField::OfflineName => &self.offline_name,
        }
    }

    fn input_mut(&mut self, field: AccountField) -> &mut line_edit::LineEdit {
        match field {
            AccountField::Server => &mut self.server,
            AccountField::Username => &mut self.username,
            AccountField::Password => &mut self.password,
            AccountField::OfflineName => &mut self.offline_name,
        }
    }

    fn focus(&self, field: AccountField) -> &FocusHandle {
        match field {
            AccountField::Server => &self.server_focus,
            AccountField::Username => &self.username_focus,
            AccountField::Password => &self.password_focus,
            AccountField::OfflineName => &self.offline_focus,
        }
    }

    fn focused(&self, field: AccountField) -> bool {
        match field {
            AccountField::Server => self.server_focused,
            AccountField::Username => self.username_focused,
            AccountField::Password => self.password_focused,
            AccountField::OfflineName => self.offline_focused,
        }
    }
}

impl Launcher {
    /// Open the LittleSkin or offline account form, optionally to sign an existing account in
    /// again.
    pub(crate) fn open_account_form(
        &mut self,
        mode: AccountFormMode,
        target: Option<account::Account>,
        cx: &mut Context<Self>,
    ) {
        let form = &mut self.account_form;
        form.open = true;
        form.mode = mode;
        form.target = target.clone();
        form.error = None;
        form.profiles.clear();
        form.pending = None;
        form.busy = false;
        match mode {
            AccountFormMode::Offline => {
                form.offline_name = line_edit::LineEdit::new(String::new(), 32, 44);
            }
            AccountFormMode::Yggdrasil => {
                let server = target
                    .as_ref()
                    .and_then(|a| a.auth_server.clone())
                    .unwrap_or_else(|| account::LITTLESKIN_ROOT.to_owned());
                form.server = line_edit::LineEdit::new(server, 256, 44);
                form.username = line_edit::LineEdit::new(
                    target.as_ref().map(|a| a.name.clone()).unwrap_or_default(),
                    128,
                    44,
                );
                form.password = line_edit::LineEdit::new(String::new(), 128, 44);
            }
        }
        cx.notify();
    }

    fn close_account_form(&mut self, cx: &mut Context<Self>) {
        if let Some(pending) = self.account_form.pending.take() {
            pending.finish(None, None, &|| true, &|_| {}).ok();
        }
        self.account_form.open = false;
        self.account_form.pending = None;
        self.account_form.profiles.clear();
        self.account_form.busy = false;
        self.account_form.error = None;
        self.account_form.password = line_edit::LineEdit::new(String::new(), 128, 44);
        cx.notify();
    }

    fn submit_account_form(&mut self, cx: &mut Context<Self>) {
        if self.account_form.busy || !self.account_form.open {
            return;
        }
        match self.account_form.mode {
            AccountFormMode::Offline => {
                let name = self.account_form.offline_name.text().trim().to_owned();
                let mut accounts = Accounts::load();
                match accounts.add_offline(&name).and_then(|_| accounts.save()) {
                    Ok(()) => {
                        self.accounts = accounts;
                        self.account_form.open = false;
                        self.account_form.error = None;
                        self.load_profile_heads();
                        self.load_auth_statuses(false);
                        self.keychain = account::no_keychain(&self.accounts.accounts);
                        self.read_owner();
                    }
                    Err(e) => self.account_form.error = Some(tr(&e).to_string()),
                }
            }
            AccountFormMode::Yggdrasil => {
                if self.account_form.pending.is_some() {
                    return;
                }
                let server = self.account_form.server.text().trim().to_owned();
                let username = self.account_form.username.text().trim().to_owned();
                let password = self.account_form.password.text().to_owned();
                if username.is_empty() {
                    self.account_form.error =
                        Some(tr("Enter your LittleSkin account.").to_string());
                    return;
                }
                if password.is_empty() {
                    self.account_form.error =
                        Some(tr("Enter your LittleSkin password.").to_string());
                    return;
                }
                self.account_form.busy = true;
                self.account_form.error = None;
                self.account_form.password = line_edit::LineEdit::new(String::new(), 128, 44);
                let target = self.account_form.target.clone();
                let tx = self.tx.clone();
                std::thread::spawn(move || {
                    let result =
                        account::start_yggdrasil_sign_in(&server, &username, &password, &|_| {});
                    let _ = tx.send(Msg::YggdrasilLogin(result, target));
                });
            }
        }
        cx.notify();
    }

    /// A LittleSkin login answered: pick the only/selected character at once, else show the
    /// account's characters.
    pub(crate) fn on_yggdrasil_login(
        &mut self,
        result: Result<account::YggdrasilSignIn, String>,
        target: Option<account::Account>,
        cx: &mut Context<Self>,
    ) {
        self.account_form.busy = false;
        match result {
            Err(e) => self.account_form.error = Some(tr(&e).to_string()),
            Ok(sign_in) => {
                let profiles = sign_in.profiles();
                let selected = sign_in.selected();
                let choice = selected
                    .map(|(id, _)| id)
                    .or_else(|| (profiles.len() == 1).then(|| profiles[0].0.clone()));
                if choice.is_some() || profiles.is_empty() {
                    let choice = choice.or_else(|| profiles.first().map(|p| p.0.clone()));
                    self.finish_yggdrasil(sign_in, choice, target);
                } else {
                    self.account_form.profiles = profiles;
                    self.account_form.pending = Some(sign_in);
                    self.account_form.target = target;
                }
            }
        }
        cx.notify();
    }

    fn choose_yggdrasil_profile(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(sign_in) = self.account_form.pending.take() else {
            return;
        };
        let target = self.account_form.target.clone();
        self.account_form.profiles.clear();
        self.finish_yggdrasil(sign_in, Some(id), target);
        cx.notify();
    }

    fn finish_yggdrasil(
        &mut self,
        sign_in: account::YggdrasilSignIn,
        profile: Option<String>,
        target: Option<account::Account>,
    ) {
        self.account_form.busy = true;
        self.account_form.error = None;
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let result = sign_in.finish(profile.as_deref(), target, &|| false, &|_| {});
            let _ = tx.send(Msg::AccountAdded(result));
        });
    }

    /// A LittleSkin or offline account was saved (or refused).
    pub(crate) fn on_account_added(
        &mut self,
        result: Result<account::Account, String>,
        cx: &mut Context<Self>,
    ) {
        self.account_form.busy = false;
        match result {
            Ok(_) => {
                self.accounts = Accounts::load();
                self.account_form.open = false;
                self.account_form.pending = None;
                self.account_form.profiles.clear();
                self.account_form.error = None;
                self.load_profile_heads();
                self.load_auth_statuses(false);
                self.keychain = account::no_keychain(&self.accounts.accounts);
                self.read_owner();
                self.owner_screen_open = false;
            }
            Err(e) => self.account_form.error = Some(tr(&e).to_string()),
        }
        cx.notify();
    }

    fn account_form_field(
        &self,
        field: AccountField,
        placeholder: &'static str,
        mask: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let t = self.theme;
        let focused = self.account_form.focused(field);
        let placeholder: gpui::SharedString = tr(placeholder).into();
        let id = match field {
            AccountField::Server => "account-server",
            AccountField::Username => "account-username",
            AccountField::Password => "account-password",
            AccountField::OfflineName => "account-offline-name",
        };
        let input = self.account_form.input(field);
        let field_box = div()
            .id(id)
            .track_focus(self.account_form.focus(field))
            .child(crate::pad_nav::field(self.account_form.focus(field)))
            .flex()
            .items_center()
            .w_full()
            .h(px(34.))
            .px(px(12.))
            .mt(px(6.))
            .cut_straight()
            .bg(if focused {
                t.accent.opacity(0.12)
            } else {
                t.well
            })
            .font_family(theme::MONO)
            .text_size(px(13.))
            .cursor_text()
            .child(line_edit::content_with(
                input,
                &t,
                focused,
                false,
                mask,
                placeholder,
            ))
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                window.focus(this.account_form.focus(field), cx);
                cx.notify();
            }))
            .on_key_down(cx.listener(move |this, ev: &KeyDownEvent, window, cx| {
                match line_edit::handle(this.account_form.input_mut(field), ev, cx) {
                    line_edit::Key::Pass => return,
                    line_edit::Key::Escape => window.blur(cx),
                    line_edit::Key::Enter => this.submit_account_form(cx),
                    _ => {}
                }
                cx.stop_propagation();
                cx.notify();
            }));
        line_edit::mouse(field_box, cx, move |this| {
            this.account_form.input_mut(field)
        })
    }

    /// The LittleSkin/offline form, when open.
    pub(crate) fn glass_account_form(&mut self, cx: &mut Context<Self>) -> Div {
        if !self.account_form.open {
            return div();
        }
        let t = self.theme;
        let ygg = self.account_form.mode == AccountFormMode::Yggdrasil;
        let title = match (&self.account_form.target, ygg) {
            (Some(a), true) => trf(
                "Sign in to LittleSkin again as {name}",
                &[("name", &a.name)],
            ),
            (Some(a), false) => trf("Add an offline account for {name}", &[("name", &a.name)]),
            (None, true) => tr("Sign in with LittleSkin").to_string(),
            (None, false) => tr("Add an offline account").to_string(),
        };
        let mut body = div().flex().flex_col().gap(px(10.)).child(
            div()
                .font_family(horizon_theme::glass::DISPLAY_FONT)
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(20.))
                .text_color(white(ink::FULL))
                .child(title),
        );
        if ygg {
            body = body
                .child(ui::text(13., FontWeight::NORMAL, 0.65).child(tr(
                    "LittleSkin's Yggdrasil service (or another compatible server). Use your LittleSkin email or character name; Horizon never keeps the password.",
                )))
                .child(
                    ui::text(12., FontWeight::NORMAL, 0.5)
                        .child(tr("API server"))
                        .child(self.account_form_field(
                            AccountField::Server,
                            "https://littleskin.cn/api/yggdrasil",
                            false,
                            cx,
                        )),
                )
                .child(
                    ui::text(12., FontWeight::NORMAL, 0.5)
                        .child(tr("LittleSkin account (email or character name)"))
                        .child(self.account_form_field(
                            AccountField::Username,
                            "email or character name",
                            false,
                            cx,
                        )),
                )
                .child(
                    ui::text(12., FontWeight::NORMAL, 0.5)
                        .child(tr("Password"))
                        .child(self.account_form_field(
                            AccountField::Password,
                            "LittleSkin password",
                            true,
                            cx,
                        )),
                );
            if !self.account_form.profiles.is_empty() {
                body = body.child(
                    ui::text(12., FontWeight::NORMAL, 0.55).child(tr("Choose a character:")),
                );
                for (id, name) in self.account_form.profiles.clone() {
                    let id = id.clone();
                    body = body.child(
                        button(
                            format!("account-profile-{name}"),
                            format!("{name} ({id})"),
                            Kind::Secondary,
                            &t,
                        )
                        .on_click(cx.listener(
                            move |this, _: &ClickEvent, _, cx| {
                                this.choose_yggdrasil_profile(id.clone(), cx);
                            },
                        )),
                    );
                }
            }
        } else {
            body = body
                .child(ui::text(13., FontWeight::NORMAL, 0.65).child(tr(
                    "An offline name needs no sign-in. It can play single-player, LAN and offline-mode servers; it cannot join online-mode servers or download Minecraft.",
                )))
                .child(
                    ui::text(12., FontWeight::NORMAL, 0.5)
                        .child(tr("Player name (1–16 letters, numbers, _ or -)"))
                        .child(self.account_form_field(
                            AccountField::OfflineName,
                            "Player name",
                            false,
                            cx,
                        )),
                );
        }
        if let Some(error) = &self.account_form.error {
            body = body.child(div().text_color(t.danger).child(error.clone()));
        }
        if self.account_form.busy {
            body = body.child(ui::text(13., FontWeight::NORMAL, 0.65).child(tr("Signing in…")));
        }
        let submit = if ygg { "Sign in" } else { "Add account" };
        let mut actions = div().flex().gap(px(8.)).mt(px(6.));
        if !self.account_form.busy && self.account_form.pending.is_none() {
            actions = actions.child(
                button("account-submit", submit, Kind::Primary, &t).on_click(cx.listener(
                    move |this, _: &ClickEvent, _, cx| {
                        this.submit_account_form(cx);
                    },
                )),
            );
        }
        actions = actions.child(
            button("account-cancel", "Cancel", Kind::Ghost, &t)
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.close_account_form(cx))),
        );
        body = body.child(actions);
        div()
            .flex()
            .flex_col()
            .rounded(px(16.))
            .bg(white(0.045))
            .p(px(24.))
            .mt(px(16.))
            .child(body)
    }

    /// The buttons that open the offline/LittleSkin forms, below the Microsoft card.
    fn glass_other_accounts(&mut self, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let buttons = div().flex().gap(px(8.));
        let buttons = buttons
            .child(
                button(
                    "account-add-littleskin",
                    "Sign in with LittleSkin",
                    Kind::Secondary,
                    &t,
                )
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.open_account_form(AccountFormMode::Yggdrasil, None, cx);
                })),
            )
            .child(
                button(
                    "account-add-offline",
                    "Add offline account",
                    Kind::Secondary,
                    &t,
                )
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.open_account_form(AccountFormMode::Offline, None, cx);
                })),
            );
        div().flex().flex_col().mt(px(16.)).child(buttons)
    }
}

impl Launcher {
    pub(super) fn glass_account(&mut self, cx: &mut Context<Self>) -> Div {
        let wide = self.window_width >= crate::glass_home::WIDE;
        let top = if self.accounts.selected().is_none() {
            div().child(self.glass_microsoft_card(cx).w_full())
        } else {
            let left = self.glass_who_plays();
            let right = self.glass_microsoft_card(cx);
            if wide {
                div()
                    .flex()
                    .flex_row()
                    .gap(px(8.))
                    .child(left.flex_1().min_w(px(280.)).p(px(20.)))
                    .child(right.flex_none().w(px(360.)))
            } else {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(left.w_full().min_w(px(280.)).p(px(20.)))
                    .child(right.w_full())
            }
        };
        top.child(self.glass_other_accounts(cx))
            .child(self.glass_account_form(cx))
    }

    /// The player now.
    fn glass_who_plays(&self) -> Div {
        let t = self.theme;
        let (uuid, name, status) = match self.accounts.selected() {
            Some(a) => (
                Some(a.uuid.clone()),
                a.name.clone(),
                match a.provider {
                    account::Provider::Microsoft => {
                        (Tone::Live, tr("Microsoft account · online servers too"))
                    }
                    account::Provider::Offline => (
                        Tone::Off,
                        tr("Offline account · local and offline-mode worlds"),
                    ),
                    account::Provider::Yggdrasil => {
                        (Tone::Live, tr("LittleSkin account · Yggdrasil servers"))
                    }
                },
            ),
            None => (
                None,
                tr("Sign in with Microsoft").to_string(),
                (Tone::Off, tr(account::NEEDS_OWNER)),
            ),
        };
        let head = div()
            .flex_none()
            .size(px(56.))
            .child(
                self.profile_heads
                    .draw(uuid.as_deref(), 56., 14., self.scale, &t),
            );
        let header = div().flex().items_center().gap(px(16.)).child(head).child(
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .gap(px(10.))
                .child(
                    div()
                        .font_family(horizon_theme::glass::DISPLAY_FONT)
                        .font_weight(FontWeight::SEMIBOLD)
                        // A compact summary: the top bar and the account rows name the
                        // player too, so this is no page headline.
                        .text_size(px(22.))
                        .line_height(px(28.))
                        .text_color(white(ink::FULL))
                        .truncate()
                        .child(name),
                )
                .child(
                    div()
                        .flex()
                        .items_start()
                        .gap(px(8.))
                        .child(ui::dot(status.0).mt(px(7.)))
                        .child(
                            ui::text(14., FontWeight::NORMAL, 0.65)
                                .flex_1()
                                .min_w_0()
                                .line_height(px(21.))
                                .child(status.1),
                        ),
                ),
        );

        div().flex().flex_col().child(header)
    }

    /// The Microsoft card: the accounts signed in here, then adding one (the mockup's card).
    fn glass_microsoft_card(&mut self, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let has_accounts = !self.accounts.accounts.is_empty();
        let (rows, _) = if has_accounts {
            ui::flat_rows(|| self.microsoft_rows(cx))
        } else {
            (div(), 0)
        };
        let (title, detail, action) = self.sign_in_parts(cx);
        let configured = account::client_id().is_some();
        let idle = self.sign_in_state.is_none()
            || matches!(self.sign_in_state, Some(SignInState::Done(_)));
        let first = !has_accounts && self.sign_in_target.is_none();
        let heading = if first {
            tr("Play online with your Microsoft account").to_string()
        } else {
            title
        };
        let note: AnyElement = if first && configured && self.sign_in_state.is_none() {
            div()
                .child(tr(
                    "Sign in with the account that owns Minecraft: Java Edition. Your name and \
                     skin come along to online servers, like in other launchers.",
                ))
                .into_any_element()
        } else {
            detail.into_any_element()
        };
        // Adding an account is the mockup's white button; signing one in again, the code,
        // the waiting and a needed restart keep their own buttons.
        let adds = idle && self.sign_in_target.is_none() && !self.sign_in_needs_restart();
        let button: Option<AnyElement> = if configured && adds {
            Some(
                keyboard(
                    div()
                        .id("glass-sign-in")
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap(px(10.))
                        .h(px(48.))
                        .w_full()
                        .mt(px(24.))
                        .rounded(px(radius::ROW))
                        .bg(gpui::white())
                        .cursor_pointer()
                        .hover(|s| s.opacity(0.9))
                        .font_family(horizon_theme::glass::FONT)
                        .text_size(px(15.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(gpui::rgb(0x100a1f))
                        .child(microsoft::logo(18.))
                        .child(tr("Sign in with Microsoft")),
                    &t,
                )
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.start_sign_in();
                    cx.notify();
                }))
                .into_any_element(),
            )
        } else {
            action.map(|a| div().mt(px(20.)).child(a).into_any_element())
        };
        div()
            .flex()
            .flex_col()
            .rounded(px(16.))
            .bg(white(0.045))
            .p(px(24.))
            .when(has_accounts, |d| {
                d.child(rows.mx(px(-16.)).mt(px(-16.)).mb(px(16.)))
            })
            .child(microsoft::logo(36.))
            .child(
                div()
                    .mt(px(20.))
                    .font_family(horizon_theme::glass::DISPLAY_FONT)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(22.))
                    .line_height(px(27.5))
                    .text_color(white(ink::FULL))
                    .child(heading),
            )
            .child(
                ui::text(14., FontWeight::NORMAL, 0.65)
                    .mt(px(8.))
                    .line_height(px(21.7))
                    .child(note),
            )
            .children(button)
            .when(configured, |d| {
                d.child(
                    ui::text(12., FontWeight::NORMAL, 0.45)
                        .mt(px(12.))
                        .line_height(px(18.))
                        .child(tr(
                            "Microsoft's own page opens in your browser. Horizon never sees your \
                             password.",
                        )),
                )
            })
    }
}
