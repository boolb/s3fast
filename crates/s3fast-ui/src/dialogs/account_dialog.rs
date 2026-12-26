use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariant, ButtonVariants as _},
    checkbox::Checkbox,
    dialog::DialogFooter,
    h_flex,
    input::{Input, InputEvent, InputState},
    label::Label,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use s3fast_core::{
    ACCOUNT_COLOR_PRESETS, AccountConfig, ProviderPreset, aws_import, client, next_auto_color, ops,
};

use crate::app_state::{AppServices, parse_hex_color};
use crate::i18n;
use crate::runtime::spawn_tokio;
use crate::toast;

#[derive(Clone)]
enum ConnectionTestState {
    Idle,
    Testing,
    Success(usize),
    Failed(String),
}

pub(crate) struct AccountFormView {
    existing_id: Option<String>,
    provider: ProviderPreset,
    force_path_style: bool,
    show_advanced: bool,
    color: Option<String>,
    error_message: Option<SharedString>,
    test_state: ConnectionTestState,
    name_input: Entity<InputState>,
    access_key_input: Entity<InputState>,
    secret_key_input: Entity<InputState>,
    session_token_input: Entity<InputState>,
    region_input: Entity<InputState>,
    endpoint_input: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

impl AccountFormView {
    pub(crate) fn new(
        existing: Option<&AccountConfig>,
        default_color: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::from_template(
            existing,
            existing.map(|a| a.id.clone()),
            default_color,
            window,
            cx,
        )
    }

    pub(crate) fn from_template(
        template: Option<&AccountConfig>,
        existing_id: Option<String>,
        default_color: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let provider = template.map(|a| a.provider).unwrap_or(ProviderPreset::Aws);
        let force_path_style = template
            .map(|a| a.force_path_style)
            .unwrap_or_else(|| provider.default_force_path_style());

        let name = template.map(|a| a.name.clone()).unwrap_or_default();
        let ak = template
            .map(|a| a.access_key_id.clone())
            .unwrap_or_default();
        let sk = template
            .map(|a| a.secret_access_key.clone())
            .unwrap_or_default();
        let token = template
            .and_then(|a| a.session_token.clone())
            .unwrap_or_default();
        let region = template
            .map(|a| a.region.clone())
            .unwrap_or_else(|| provider.default_region().to_string());
        let endpoint = template
            .and_then(|a| a.endpoint_url.clone())
            .unwrap_or_default();
        let show_advanced = !token.is_empty()
            || (provider == ProviderPreset::Aws && !endpoint.is_empty())
            || force_path_style != provider.default_force_path_style();
        let color = template.and_then(|a| a.color.clone()).or(default_color);

        let s = i18n::strings();
        let endpoint_placeholder = if provider == ProviderPreset::CloudflareR2 {
            s.r2_endpoint_placeholder
        } else {
            provider.endpoint_hint()
        };

        let name_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(s.account_name_placeholder)
                .default_value(name)
        });
        let access_key_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(s.access_key_placeholder)
                .default_value(ak)
        });
        let secret_key_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(s.secret_key_placeholder)
                .masked(true)
                .default_value(sk)
        });
        let session_token_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(s.session_token_placeholder)
                .default_value(token)
        });
        let region_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("us-east-1")
                .default_value(region)
        });
        let endpoint_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(endpoint_placeholder)
                .default_value(endpoint)
        });

        let ep_sub = cx.subscribe_in(
            &endpoint_input,
            window,
            |this, state, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    let raw = state.read(cx).value().to_string();
                    this.on_endpoint_changed(&raw, window, cx);
                }
            },
        );

        Self {
            existing_id,
            provider,
            force_path_style,
            show_advanced,
            color,
            error_message: None,
            test_state: ConnectionTestState::Idle,
            name_input,
            access_key_input,
            secret_key_input,
            session_token_input,
            region_input,
            endpoint_input,
            _subscriptions: vec![ep_sub],
        }
    }

    fn on_endpoint_changed(&mut self, raw: &str, window: &mut Window, cx: &mut Context<Self>) {
        let trimmed = raw.trim();
        if trimmed.len() < 8 || !trimmed.contains('.') {
            return;
        }
        let (inferred_provider, inferred_region, inferred_path) =
            aws_import::infer_from_endpoint(trimmed);
        if inferred_provider != ProviderPreset::Custom && inferred_provider != self.provider {
            self.provider = inferred_provider;
            self.force_path_style = inferred_path;
        }
        if let Some(reg) = inferred_region {
            let current_reg = self.region_input.read(cx).value().trim().to_string();
            if current_reg != reg {
                self.region_input.update(cx, |input, cx| {
                    input.set_value(reg, window, cx);
                });
            }
        }
        cx.notify();
    }

    fn apply_preset(
        &mut self,
        preset: ProviderPreset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let s = i18n::strings();
        self.provider = preset;
        self.force_path_style = preset.default_force_path_style();
        self.region_input.update(cx, |input, cx| {
            input.set_value(preset.default_region(), window, cx);
        });
        let ep_hint = if preset == ProviderPreset::CloudflareR2 {
            s.r2_endpoint_placeholder
        } else {
            preset.endpoint_hint()
        };
        self.endpoint_input.update(cx, |input, cx| {
            input.set_placeholder(ep_hint, window, cx);
            if preset == ProviderPreset::Aws {
                input.set_value("", window, cx);
            }
        });
        cx.notify();
    }

    fn paste_credentials(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let s = i18n::strings();
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            toast::warning(s.paste_credentials_empty, window, cx);
            return;
        };
        let Some(parsed) = aws_import::parse_pasted_credentials(&text) else {
            toast::warning(s.paste_credentials_empty, window, cx);
            return;
        };

        let filled = parsed.filled_field_count();
        if let Some(prov) = parsed.provider {
            self.apply_preset(prov, window, cx);
        }
        if let Some(name) = parsed.name
            && self.name_input.read(cx).value().trim().is_empty()
        {
            self.name_input.update(cx, |i, cx| {
                i.set_value(name, window, cx);
            });
        }
        if let Some(ak) = parsed.access_key_id {
            self.access_key_input.update(cx, |i, cx| {
                i.set_value(ak, window, cx);
            });
        }
        if let Some(sk) = parsed.secret_access_key {
            self.secret_key_input.update(cx, |i, cx| {
                i.set_value(sk, window, cx);
            });
        }
        if let Some(tok) = parsed.session_token {
            self.session_token_input.update(cx, |i, cx| {
                i.set_value(tok, window, cx);
            });
            self.show_advanced = true;
        }
        if let Some(reg) = parsed.region {
            self.region_input.update(cx, |i, cx| {
                i.set_value(reg, window, cx);
            });
        }
        if let Some(ep) = parsed.endpoint_url {
            self.endpoint_input.update(cx, |i, cx| {
                i.set_value(ep, window, cx);
            });
            if self.provider == ProviderPreset::Aws {
                self.show_advanced = true;
            }
        }
        if let Some(path_style) = parsed.force_path_style {
            self.force_path_style = path_style;
            if path_style != self.provider.default_force_path_style() {
                self.show_advanced = true;
            }
        }

        self.error_message = None;
        self.test_state = ConnectionTestState::Idle;
        toast::success(s.paste_credentials_applied(filled), window, cx);
        cx.notify();
    }

    pub(crate) fn name_focus_handle(&self, cx: &App) -> FocusHandle {
        self.name_input.focus_handle(cx)
    }

    pub(crate) fn set_error(&mut self, msg: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.error_message = Some(msg.into());
        cx.notify();
    }

    fn run_connection_test(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let account = match self.build_account(cx) {
            Ok(acc) => acc,
            Err(msg) => {
                self.error_message = Some(msg.into());
                cx.notify();
                return;
            }
        };

        self.error_message = None;
        self.test_state = ConnectionTestState::Testing;
        cx.notify();

        let rx = spawn_tokio(async move {
            let s3_client = client::build_client(&account);
            ops::test_connection(&s3_client).await
        });

        cx.spawn_in(window, async move |this, cx| {
            let Ok(res) = rx.await else {
                return;
            };
            let _ = this.update_in(cx, |this, _, cx| {
                this.test_state = match res {
                    Ok(buckets) => ConnectionTestState::Success(buckets),
                    Err(err) => ConnectionTestState::Failed(err.to_string()),
                };
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn build_account(&self, cx: &App) -> std::result::Result<AccountConfig, String> {
        let name = self.name_input.read(cx).value().trim().to_string();
        let access_key_id = self.access_key_input.read(cx).value().trim().to_string();
        let secret_access_key = self.secret_key_input.read(cx).value().trim().to_string();
        let session_token = self.session_token_input.read(cx).value().trim().to_string();
        let region = self.region_input.read(cx).value().trim().to_string();
        let endpoint_url = self.endpoint_input.read(cx).value().trim().to_string();

        let s = i18n::strings();
        if name.is_empty() {
            return Err(s.err_enter_account_name.into());
        }
        if access_key_id.is_empty() {
            return Err(s.err_enter_access_key.into());
        }
        if secret_access_key.is_empty() {
            return Err(s.err_enter_secret_key.into());
        }

        let region = if region.is_empty() {
            self.provider.default_region().to_string()
        } else {
            region
        };

        let normalized_endpoint = aws_import::normalize_endpoint(self.provider, &endpoint_url);

        let mut account = AccountConfig::new(
            name,
            self.provider,
            access_key_id,
            secret_access_key,
            region,
            normalized_endpoint,
            self.force_path_style,
        );
        if let Some(id) = &self.existing_id {
            account.id = id.clone();
        }
        if !session_token.is_empty() {
            account.session_token = Some(session_token);
        }
        account.color = self.color.clone();
        Ok(account)
    }
}

impl Render for AccountFormView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = i18n::strings();
        let danger = cx.theme().danger;
        let success = cx.theme().success;
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let secondary = cx.theme().secondary;
        let is_testing = matches!(self.test_state, ConnectionTestState::Testing);
        let current_region = self.region_input.read(cx).value().trim().to_string();
        let show_main_endpoint = self.provider != ProviderPreset::Aws;
        let endpoint_label = if self.provider == ProviderPreset::CloudflareR2 {
            s.r2_endpoint_label
        } else {
            s.endpoint_label
        };

        v_flex()
            .gap_3()
            .w_full()
            .child(
                v_flex()
                    .gap_1p5()
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .gap_2()
                            .child(Label::new(s.provider_label).text_xs().text_color(muted))
                            .child(
                                Button::new("account-paste-creds")
                                    .small()
                                    .secondary()
                                    .icon(IconName::FileText)
                                    .label(s.paste_credentials)
                                    .tooltip(s.paste_credentials_tooltip)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.paste_credentials(window, cx);
                                    })),
                            ),
                    )
                    .child(h_flex().flex_wrap().gap_1().children(
                        ProviderPreset::ALL.into_iter().map(|preset| {
                            let selected = self.provider == preset;
                            Button::new(("preset", preset as usize))
                                .xsmall()
                                .with_variant(if selected {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Secondary
                                })
                                .label(preset.label())
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.apply_preset(preset, window, cx);
                                }))
                        }),
                    )),
            )
            .child(labeled_input(
                "name",
                s.account_name_label,
                &self.name_input,
                false,
                muted,
            ))
            .child(labeled_input(
                "access-key",
                s.access_key_label,
                &self.access_key_input,
                false,
                muted,
            ))
            .child(labeled_input(
                "secret-key",
                s.secret_key_label,
                &self.secret_key_input,
                true,
                muted,
            ))
            .when(show_main_endpoint, |form| {
                form.child(labeled_input(
                    "endpoint",
                    endpoint_label,
                    &self.endpoint_input,
                    false,
                    muted,
                ))
            })
            .child(
                v_flex()
                    .gap_1p5()
                    .child(labeled_input(
                        "region",
                        s.region_label,
                        &self.region_input,
                        false,
                        muted,
                    ))
                    .child(
                        h_flex().flex_wrap().gap_1().children(
                            self.provider
                                .common_regions()
                                .iter()
                                .enumerate()
                                .map(|(ix, &reg)| {
                                    let active = current_region.eq_ignore_ascii_case(reg);
                                    Button::new(("region-chip", ix))
                                        .xsmall()
                                        .with_variant(if active {
                                            ButtonVariant::Primary
                                        } else {
                                            ButtonVariant::Ghost
                                        })
                                        .label(reg)
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.region_input.update(cx, |input, cx| {
                                                input.set_value(reg, window, cx);
                                            });
                                            cx.notify();
                                        }))
                                }),
                        ),
                    ),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        Label::new(s.color_tag_label)
                            .id("field-label-color")
                            .text_xs()
                            .text_color(muted),
                    )
                    .child(
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .flex_wrap()
                            .child(
                                Button::new("color-swatch-none")
                                    .xsmall()
                                    .with_variant(if self.color.is_none() {
                                        ButtonVariant::Primary
                                    } else {
                                        ButtonVariant::Secondary
                                    })
                                    .label(s.none)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.color = None;
                                        cx.notify();
                                    })),
                            )
                            .children(ACCOUNT_COLOR_PRESETS.iter().enumerate().map(
                                |(ix, (_label, hex))| {
                                    let swatch =
                                        parse_hex_color(Some(hex)).unwrap_or(cx.theme().primary);
                                    let selected = self.color.as_deref() == Some(*hex);
                                    let fg = cx.theme().foreground;
                                    let hex_owned = (*hex).to_string();

                                    div()
                                        .id(("color-swatch", ix))
                                        .w(px(22.))
                                        .h(px(22.))
                                        .rounded_full()
                                        .bg(swatch)
                                        .cursor_pointer()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .when(selected, |d| {
                                            d.border_2().border_color(fg).child(
                                                Icon::new(IconName::Check)
                                                    .size_3()
                                                    .text_color(Hsla::from(rgb(0xFFFFFF))),
                                            )
                                        })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.color = Some(hex_owned.clone());
                                            cx.notify();
                                        }))
                                },
                            )),
                    ),
            )
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .gap_2()
                    .child(
                        Button::new("account-toggle-advanced")
                            .xsmall()
                            .ghost()
                            .icon(if self.show_advanced {
                                IconName::ChevronDown
                            } else {
                                IconName::ChevronRight
                            })
                            .label(s.advanced_options)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.show_advanced = !this.show_advanced;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("account-test-conn")
                            .small()
                            .secondary()
                            .disabled(is_testing)
                            .icon(if is_testing {
                                IconName::LoaderCircle
                            } else {
                                IconName::Globe
                            })
                            .label(if is_testing {
                                s.testing_connection
                            } else {
                                s.test_connection
                            })
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.run_connection_test(window, cx);
                            })),
                    ),
            )
            .when(self.show_advanced, |form| {
                form.child(
                    v_flex()
                        .p_3()
                        .gap_2p5()
                        .rounded_md()
                        .border_1()
                        .border_color(border)
                        .bg(secondary.opacity(0.35))
                        .when(!show_main_endpoint, |box_v| {
                            box_v.child(labeled_input(
                                "endpoint-adv",
                                s.custom_endpoint_label,
                                &self.endpoint_input,
                                false,
                                muted,
                            ))
                        })
                        .child(labeled_input(
                            "session-token",
                            s.session_token_label,
                            &self.session_token_input,
                            false,
                            muted,
                        ))
                        .child(
                            Checkbox::new("force-path-style")
                                .label(s.force_path_style_label)
                                .checked(self.force_path_style)
                                .on_change(cx.listener(|this, checked: &bool, _, cx| {
                                    this.force_path_style = *checked;
                                    cx.notify();
                                })),
                        ),
                )
            })
            .when_some(
                match &self.test_state {
                    ConnectionTestState::Success(n) => Some((true, s.connection_ok(*n))),
                    ConnectionTestState::Failed(err) => {
                        Some((false, format!("{}: {err}", s.connection_failed)))
                    }
                    _ => None,
                },
                |this, (ok, msg)| {
                    this.child(
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .child(
                                Icon::new(if ok {
                                    IconName::Check
                                } else {
                                    IconName::TriangleAlert
                                })
                                .size_3p5()
                                .text_color(if ok {
                                    success
                                } else {
                                    danger
                                }),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_xs()
                                    .text_color(if ok { success } else { danger })
                                    .child(msg),
                            ),
                    )
                },
            )
            .when_some(self.error_message.clone(), |this, err| {
                this.child(div().text_xs().text_color(danger).child(err))
            })
    }
}

fn labeled_input(
    id_key: &'static str,
    label: &'static str,
    state: &Entity<InputState>,
    masked: bool,
    muted: Hsla,
) -> impl IntoElement {
    let input = if masked {
        Input::new(state).small().mask_toggle()
    } else {
        Input::new(state).small()
    };
    v_flex()
        .id(SharedString::from(format!("field-{id_key}")))
        .gap_1()
        .w_full()
        .child(
            Label::new(label)
                .id(SharedString::from(format!("field-label-{id_key}")))
                .text_xs()
                .text_color(muted),
        )
        .child(input)
}

pub fn open_account_dialog(
    services: AppServices,
    existing: Option<AccountConfig>,
    on_saved: Rc<dyn Fn(&mut Window, &mut App)>,
    window: &mut Window,
    cx: &mut App,
) {
    let is_editing = existing.is_some();
    let default_color = existing
        .is_none()
        .then(|| next_auto_color(&services.accounts()));
    let form = cx.new(|cx| AccountFormView::new(existing.as_ref(), default_color, window, cx));
    let initial_focus = Cell::new(true);

    window.open_dialog(cx, move |dialog, window, cx| {
        let s = i18n::strings();
        let title = if is_editing {
            s.edit_s3_account
        } else {
            s.new_s3_account
        };
        if initial_focus.replace(false) {
            form.read(cx).name_input.focus_handle(cx).focus(window, cx);
        }

        let form_ok = form.clone();
        let services_ok = services.clone();
        let on_saved_ok = on_saved.clone();
        let submit_account: Rc<dyn Fn(&mut Window, &mut App) -> bool> =
            Rc::new(move |window, cx| {
                let s = i18n::strings();
                let built = form_ok.read(cx).build_account(cx);
                match built {
                    Ok(account) => match services_ok.upsert_account(account) {
                        Ok(()) => {
                            toast::success(s.account_saved_notice, window, cx);
                            on_saved_ok(window, cx);
                            true
                        }
                        Err(err) => {
                            form_ok.update(cx, |f, cx| {
                                f.error_message =
                                    Some(format!("{}: {err}", s.failed_to_save).into());
                                cx.notify();
                            });
                            false
                        }
                    },
                    Err(msg) => {
                        form_ok.update(cx, |f, cx| {
                            f.error_message = Some(msg.into());
                            cx.notify();
                        });
                        false
                    }
                }
            });
        let submit_btn = submit_account.clone();
        let submit_enter = submit_account.clone();

        let dialog_w = (window.viewport_size().width * 0.48).clamp(px(600.), px(800.));
        dialog
            .title(title)
            .w(dialog_w)
            .overlay(true)
            .overlay_closable(false)
            .keyboard(true)
            .close_button(true)
            .child(form.clone())
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("account-cancel")
                            .small()
                            .secondary()
                            .label(s.cancel)
                            .on_click(|_, window, cx| {
                                window.close_dialog(cx);
                            }),
                    )
                    .child(
                        Button::new("account-save")
                            .small()
                            .primary()
                            .label(s.save)
                            .on_click(move |_, window, cx| {
                                if submit_btn(window, cx) {
                                    window.close_dialog(cx);
                                }
                            }),
                    ),
            )
            .on_ok(move |_, window, cx| submit_enter(window, cx))
    });
}

pub fn open_new_folder_dialog(
    on_create: Rc<dyn Fn(String, &mut Window, &mut App)>,
    window: &mut Window,
    cx: &mut App,
) {
    let s_init = i18n::strings();
    let folder_input =
        cx.new(|cx| InputState::new(window, cx).placeholder(s_init.folder_name_placeholder));
    let initial_focus = Cell::new(true);

    window.open_dialog(cx, move |dialog, window, cx| {
        let s = i18n::strings();
        if initial_focus.replace(false) {
            folder_input.focus_handle(cx).focus(window, cx);
        }

        let input_ok = folder_input.clone();
        let on_create_ok = on_create.clone();
        let submit_folder: Rc<dyn Fn(&mut Window, &mut App) -> bool> =
            Rc::new(move |window, cx| {
                let s = i18n::strings();
                let name = input_ok
                    .read(cx)
                    .value()
                    .trim()
                    .trim_matches('/')
                    .to_string();
                if name.is_empty() {
                    toast::warning(s.err_enter_folder_name, window, cx);
                    return false;
                }
                on_create_ok(name, window, cx);
                true
            });
        let submit_btn = submit_folder.clone();
        let submit_enter = submit_folder.clone();
        let dialog_w = (window.viewport_size().width * 0.34).clamp(px(440.), px(560.));

        dialog
            .title(s.new_folder_title)
            .w(dialog_w)
            .overlay(true)
            .overlay_closable(false)
            .keyboard(true)
            .close_button(true)
            .child(
                v_flex()
                    .gap_2()
                    .child(Label::new(s.folder_name_label).text_xs())
                    .child(Input::new(&folder_input).small()),
            )
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("folder-cancel")
                            .small()
                            .secondary()
                            .label(s.cancel)
                            .on_click(|_, window, cx| {
                                window.close_dialog(cx);
                            }),
                    )
                    .child(
                        Button::new("folder-create")
                            .small()
                            .primary()
                            .label(s.create)
                            .on_click(move |_, window, cx| {
                                if submit_btn(window, cx) {
                                    window.close_dialog(cx);
                                }
                            }),
                    ),
            )
            .on_ok(move |_, window, cx| submit_enter(window, cx))
    });
}
