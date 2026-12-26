use std::rc::Rc;

use gpui_kit::component::StyledExt as _;
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    dialog::AlertDialog,
    dock::{BasePanel, Panel, PanelControl, PanelEvent},
    h_flex,
    label::Label,
    scroll::ScrollableElement as _,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use s3fast_core::AccountConfig;

use crate::app_state::{AppServices, parse_hex_color};
use crate::dialogs::account_dialog::open_account_dialog;
use crate::dialogs::settings_dialog::{SettingsTab, open_settings_dialog};
use crate::i18n;
use crate::toast;
use crate::workspace::OpenMode;

pub type OpenLocationCallback =
    Rc<dyn Fn(String, Option<String>, String, OpenMode, &mut Window, &mut App)>;

pub struct SidebarPanel {
    services: AppServices,
    focus_handle: FocusHandle,
    accounts: Vec<AccountConfig>,
    active_account_id: Option<String>,
    on_open_location: OpenLocationCallback,
    on_accounts_changed: Rc<dyn Fn(&mut Window, &mut App)>,
    on_language_changed: Rc<dyn Fn(&mut Window, &mut App)>,
}

impl SidebarPanel {
    pub fn new(
        services: AppServices,
        on_open_location: OpenLocationCallback,
        on_accounts_changed: Rc<dyn Fn(&mut Window, &mut App)>,
        on_language_changed: Rc<dyn Fn(&mut Window, &mut App)>,
        cx: &mut Context<Self>,
    ) -> Self {
        let accounts = services.accounts();
        Self {
            services,
            focus_handle: cx.focus_handle(),
            accounts,
            active_account_id: None,
            on_open_location,
            on_accounts_changed,
            on_language_changed,
        }
    }

    pub fn set_active_account(&mut self, account_id: Option<String>, cx: &mut Context<Self>) {
        if self.active_account_id != account_id {
            self.active_account_id = account_id;
            cx.notify();
        }
    }

    pub fn reload_accounts(&mut self, cx: &mut Context<Self>) {
        self.accounts = self.services.accounts();
        cx.notify();
    }

    fn confirm_delete_account(
        &self,
        account: AccountConfig,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let services = self.services.clone();
        let entity = cx.entity().clone();
        let on_changed = self.on_accounts_changed.clone();
        let name = account.name.clone();
        let account_id = account.id.clone();

        window.open_alert_dialog(cx, move |alert: AlertDialog, _, _| {
            let s = i18n::strings();
            let services = services.clone();
            let entity = entity.clone();
            let on_changed = on_changed.clone();
            let account_id = account_id.clone();

            alert
                .confirm()
                .keyboard(true)
                .close_button(true)
                .title(s.remove_account_title)
                .description(s.remove_account_desc(&name))
                .ok_text(s.remove)
                .cancel_text(s.cancel)
                .on_ok(move |_, window, cx| {
                    let s = i18n::strings();
                    match services.remove_account(&account_id) {
                        Ok(_) => {
                            entity.update(cx, |this, cx| this.reload_accounts(cx));
                            on_changed(window, cx);
                            toast::info(s.account_removed, window, cx);
                        }
                        Err(err) => {
                            toast::error(
                                format!("{}: {err}", s.failed_to_remove_account),
                                window,
                                cx,
                            );
                        }
                    }
                    true
                })
        });
    }
}

impl EventEmitter<PanelEvent> for SidebarPanel {}

impl Focusable for SidebarPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl BasePanel for SidebarPanel {
    fn panel_name(&self) -> &'static str {
        "SidebarPanel"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for SidebarPanel {
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        i18n::strings().sidebar_title
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        None
    }

    fn toolbar_buttons(&mut self, _: &mut Window, cx: &mut Context<Self>) -> Option<Vec<Button>> {
        let s = i18n::strings();
        let services_add = self.services.clone();
        let self_add = cx.entity().clone();
        let on_changed_add = self.on_accounts_changed.clone();

        Some(vec![
            Button::new("sidebar-add-account")
                .xsmall()
                .ghost()
                .icon(IconName::Plus)
                .tooltip(s.new_s3_account)
                .on_click(move |_, window, cx| {
                    let entity = self_add.clone();
                    let on_changed = on_changed_add.clone();
                    open_account_dialog(
                        services_add.clone(),
                        None,
                        Rc::new(move |window, cx| {
                            entity.update(cx, |s, cx| s.reload_accounts(cx));
                            on_changed(window, cx);
                        }),
                        window,
                        cx,
                    );
                }),
        ])
    }
}

impl Render for SidebarPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = i18n::strings();
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let hover_bg = cx.theme().list_hover;
        let active_bg = cx.theme().list_active;
        let primary = cx.theme().primary;

        let account_count = self.accounts.len();
        let services_footer = self.services.clone();
        let self_footer = cx.entity().clone();
        let on_changed_footer = self.on_accounts_changed.clone();
        let on_lang_footer = self.on_language_changed.clone();

        let footer = h_flex()
            .px_2p5()
            .py_1p5()
            .justify_between()
            .items_center()
            .border_t_1()
            .border_color(border)
            .child(
                Label::new(s.accounts_count(account_count))
                    .id("sidebar-count")
                    .text_xs()
                    .text_color(muted),
            )
            .child(
                Button::new("sidebar-footer-settings")
                    .xsmall()
                    .ghost()
                    .icon(IconName::Settings)
                    .label(s.settings_title)
                    .on_click(move |_, window, cx| {
                        let entity = self_footer.clone();
                        let on_changed = on_changed_footer.clone();
                        open_settings_dialog(
                            services_footer.clone(),
                            SettingsTab::General,
                            Rc::new(move |window, cx| {
                                entity.update(cx, |s, cx| s.reload_accounts(cx));
                                on_changed(window, cx);
                            }),
                            on_lang_footer.clone(),
                            window,
                            cx,
                        );
                    }),
            );

        if self.accounts.is_empty() {
            let services_add = self.services.clone();
            let entity = cx.entity().clone();
            let on_changed_empty = self.on_accounts_changed.clone();
            return v_flex()
                .size_full()
                .overflow_hidden()
                .child(
                    v_flex()
                        .flex_1()
                        .items_center()
                        .justify_center()
                        .p_4()
                        .gap_3()
                        .child(Icon::new(IconName::HardDrive).size_8().text_color(muted))
                        .child(
                            Label::new(s.no_accounts_configured)
                                .id("sidebar-empty-label")
                                .text_sm()
                                .text_color(muted),
                        )
                        .child(
                            Button::new("empty-add-acc")
                                .primary()
                                .small()
                                .icon(IconName::Plus)
                                .label(s.add_account)
                                .on_click(move |_, window, cx| {
                                    let entity = entity.clone();
                                    let on_changed = on_changed_empty.clone();
                                    open_account_dialog(
                                        services_add.clone(),
                                        None,
                                        Rc::new(move |window, cx| {
                                            entity.update(cx, |s, cx| s.reload_accounts(cx));
                                            on_changed(window, cx);
                                        }),
                                        window,
                                        cx,
                                    );
                                }),
                        ),
                )
                .child(footer)
                .into_any_element();
        }

        v_flex()
            .size_full()
            .overflow_hidden()
            .child(
                v_flex()
                    .flex_1()
                    .overflow_y_scrollbar()
                    .p_2()
                    .gap_1p5()
                    .children(
                        self.accounts
                            .clone()
                            .into_iter()
                            .enumerate()
                            .map(|(ix, acc)| {
                                let is_active =
                                    self.active_account_id.as_deref() == Some(acc.id.as_str());
                                let acc_id_open = acc.id.clone();
                                let acc_id_mid = acc.id.clone();
                                let acc_id_split = acc.id.clone();
                                let acc_for_edit = acc.clone();
                                let acc_for_del = acc.clone();
                                let services_edit = self.services.clone();
                                let entity_edit = cx.entity().clone();
                                let on_changed_edit = self.on_accounts_changed.clone();
                                let open_acc_mid = self.on_open_location.clone();
                                let open_acc_split = self.on_open_location.clone();
                                let accent = parse_hex_color(acc.color.as_deref());
                                let active_ring = accent.unwrap_or(primary);

                                h_flex()
                                    .id(("account-card", ix))
                                    .w_full()
                                    .justify_between()
                                    .items_center()
                                    .pl_1p5()
                                    .pr_2p5()
                                    .py_2()
                                    .gap_2()
                                    .rounded_md()
                                    .border_1()
                                    .border_color(if is_active {
                                        active_ring
                                    } else {
                                        accent.map(|c| c.opacity(0.45)).unwrap_or(border)
                                    })
                                    .when_some(accent, |card, c| {
                                        card.bg(c.opacity(if is_active { 0.18 } else { 0.07 }))
                                    })
                                    .when(accent.is_none() && is_active, |card| card.bg(active_bg))
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(hover_bg))
                                    .on_mouse_down(MouseButton::Middle, move |_, window, cx| {
                                        cx.stop_propagation();
                                        open_acc_mid(
                                            acc_id_mid.clone(),
                                            None,
                                            String::new(),
                                            OpenMode::NewTab,
                                            window,
                                            cx,
                                        );
                                    })
                                    .on_click(cx.listener(
                                        move |this, event: &ClickEvent, window, cx| {
                                            let mods = event.modifiers();
                                            let mode = if mods.control || mods.platform {
                                                OpenMode::NewTab
                                            } else {
                                                OpenMode::CurrentTab
                                            };
                                            (this.on_open_location)(
                                                acc_id_open.clone(),
                                                None,
                                                String::new(),
                                                mode,
                                                window,
                                                cx,
                                            );
                                        },
                                    ))
                                    .child(
                                        h_flex()
                                            .gap_2()
                                            .items_center()
                                            .flex_1()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .child(
                                                div()
                                                    .w(px(3.))
                                                    .h(px(28.))
                                                    .rounded_full()
                                                    .flex_shrink_0()
                                                    .bg(if is_active {
                                                        active_ring
                                                    } else {
                                                        Hsla::transparent_black()
                                                    }),
                                            )
                                            .child(
                                                Icon::new(IconName::HardDrive)
                                                    .size_4()
                                                    .flex_shrink_0()
                                                    .text_color(accent.unwrap_or(primary)),
                                            )
                                            .child(
                                                v_flex()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .overflow_hidden()
                                                    .child(
                                                        div()
                                                            .w_full()
                                                            .min_w_0()
                                                            .text_sm()
                                                            .truncate()
                                                            .when(is_active, |l| l.font_semibold())
                                                            .child(acc.name.clone()),
                                                    )
                                                    .child(
                                                        div()
                                                            .w_full()
                                                            .min_w_0()
                                                            .text_xs()
                                                            .text_color(muted)
                                                            .truncate()
                                                            .child(format!(
                                                                "{} • {}",
                                                                acc.provider.label(),
                                                                acc.region
                                                            )),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        h_flex()
                                            .gap_0p5()
                                            .flex_shrink_0()
                                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                cx.stop_propagation();
                                            })
                                            .child(
                                                Button::new(("acc-split", ix))
                                                    .xsmall()
                                                    .ghost()
                                                    .icon(IconName::LayoutDashboard)
                                                    .tooltip(s.open_side_by_side_tooltip)
                                                    .on_click(move |_, window, cx| {
                                                        open_acc_split(
                                                            acc_id_split.clone(),
                                                            None,
                                                            String::new(),
                                                            OpenMode::SplitRight,
                                                            window,
                                                            cx,
                                                        );
                                                    }),
                                            )
                                            .child(
                                                Button::new(("acc-edit", ix))
                                                    .xsmall()
                                                    .ghost()
                                                    .icon(IconName::Settings)
                                                    .tooltip(s.edit_account_tooltip)
                                                    .on_click(move |_, window, cx| {
                                                        let entity = entity_edit.clone();
                                                        let on_changed = on_changed_edit.clone();
                                                        open_account_dialog(
                                                            services_edit.clone(),
                                                            Some(acc_for_edit.clone()),
                                                            Rc::new(move |window, cx| {
                                                                entity.update(cx, |s, cx| {
                                                                    s.reload_accounts(cx)
                                                                });
                                                                on_changed(window, cx);
                                                            }),
                                                            window,
                                                            cx,
                                                        );
                                                    }),
                                            )
                                            .child(
                                                Button::new(("acc-delete", ix))
                                                    .xsmall()
                                                    .ghost()
                                                    .icon(IconName::Delete)
                                                    .tooltip(s.remove_account_tooltip)
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.confirm_delete_account(
                                                                acc_for_del.clone(),
                                                                window,
                                                                cx,
                                                            );
                                                        },
                                                    )),
                                            ),
                                    )
                            }),
                    ),
            )
            .child(footer)
            .into_any_element()
    }
}
