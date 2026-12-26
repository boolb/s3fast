use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::StyledExt as _;
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _,
    button::{Button, ButtonVariants as _},
    dock::{BasePanel, Panel, PanelControl, PanelEvent},
    h_flex,
    label::Label,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::app_state::{AppServices, parse_hex_color};
use crate::dialogs::account_dialog::open_account_dialog;
use crate::i18n;
use crate::panels::sidebar::OpenLocationCallback;
use crate::workspace::OpenMode;

pub struct WelcomePanel {
    services: AppServices,
    focus_handle: FocusHandle,
    app_icon: Arc<Image>,
    on_accounts_changed: Rc<dyn Fn(&mut Window, &mut App)>,
    on_open_location: OpenLocationCallback,
}

impl WelcomePanel {
    pub fn new(
        services: AppServices,
        on_accounts_changed: Rc<dyn Fn(&mut Window, &mut App)>,
        on_open_location: OpenLocationCallback,
        cx: &mut Context<Self>,
    ) -> Self {
        let app_icon = Arc::new(Image::from_bytes(
            ImageFormat::Png,
            include_bytes!("../../assets/icon.png").to_vec(),
        ));
        Self {
            services,
            focus_handle: cx.focus_handle(),
            app_icon,
            on_accounts_changed,
            on_open_location,
        }
    }
}

impl EventEmitter<PanelEvent> for WelcomePanel {}

impl Focusable for WelcomePanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl BasePanel for WelcomePanel {
    fn panel_name(&self) -> &'static str {
        "WelcomePanel"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for WelcomePanel {
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        i18n::strings().home_title
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        None
    }
}

impl Render for WelcomePanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = i18n::strings();
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let secondary = cx.theme().secondary;
        let hover_bg = cx.theme().list_hover;
        let primary = cx.theme().primary;

        let services_new = self.services.clone();
        let self_entity = cx.entity().clone();
        let base_acc_cb = self.on_accounts_changed.clone();
        let cb_new: Rc<dyn Fn(&mut Window, &mut App)> = Rc::new(move |window, cx| {
            base_acc_cb(window, cx);
            self_entity.update(cx, |_, cx| cx.notify());
        });
        let accounts = self.services.accounts();

        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_5()
            .p_6()
            .child(
                v_flex()
                    .items_center()
                    .gap_2()
                    .child(img(self.app_icon.clone()).size(px(72.)))
                    .child(
                        Label::new("s3fast")
                            .id("welcome-title")
                            .text_xl()
                            .font_semibold(),
                    )
                    .child(
                        Label::new(s.welcome_subtitle)
                            .id("welcome-subtitle")
                            .text_sm()
                            .text_color(muted),
                    ),
            )
            .when(!accounts.is_empty(), |col| {
                col.child(
                    v_flex()
                        .items_center()
                        .gap_2()
                        .child(
                            Label::new(s.quick_open_account)
                                .id("welcome-quick-open")
                                .text_xs()
                                .text_color(muted),
                        )
                        .child(h_flex().gap_2().flex_wrap().justify_center().children(
                            accounts.into_iter().enumerate().map(|(ix, acc)| {
                                let acc_id = acc.id.clone();
                                let open_cb = self.on_open_location.clone();
                                let accent = parse_hex_color(acc.color.as_deref());

                                h_flex()
                                    .id(("welcome-acc-chip", ix))
                                    .px_3()
                                    .py_1p5()
                                    .gap_2()
                                    .items_center()
                                    .rounded_md()
                                    .border_1()
                                    .border_color(accent.unwrap_or(border))
                                    .bg(accent.map(|c| c.opacity(0.12)).unwrap_or(secondary))
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(hover_bg))
                                    .on_click(move |event: &ClickEvent, window, cx| {
                                        let mods = event.modifiers();
                                        let mode = if mods.control || mods.platform {
                                            OpenMode::NewTab
                                        } else {
                                            OpenMode::CurrentTab
                                        };
                                        open_cb(
                                            acc_id.clone(),
                                            None,
                                            String::new(),
                                            mode,
                                            window,
                                            cx,
                                        );
                                    })
                                    .child(
                                        Icon::new(IconName::HardDrive)
                                            .size_3p5()
                                            .text_color(accent.unwrap_or(primary)),
                                    )
                                    .child(
                                        Label::new(acc.name).id(("welcome-acc-name", ix)).text_sm(),
                                    )
                            }),
                        )),
                )
            })
            .child(
                h_flex().gap_2().child(
                    Button::new("welcome-add-account")
                        .primary()
                        .small()
                        .icon(IconName::Plus)
                        .label(s.add_account)
                        .on_click(move |_, window, cx| {
                            open_account_dialog(
                                services_new.clone(),
                                None,
                                cb_new.clone(),
                                window,
                                cx,
                            );
                        }),
                ),
            )
            .child(
                div()
                    .mt_2()
                    .px_3()
                    .py_1p5()
                    .rounded_md()
                    .border_1()
                    .border_color(border)
                    .child(
                        Label::new(s.welcome_tips)
                            .id("welcome-shortcuts")
                            .text_xs()
                            .text_color(muted),
                    ),
            )
    }
}
