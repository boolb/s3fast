use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::StyledExt as _;
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariant, ButtonVariants as _},
    dialog::DialogFooter,
    h_flex,
    input::{Input, InputState},
    label::Label,
    scroll::ScrollableElement as _,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use s3fast_core::{AccountConfig, ObjectProperties, format::format_bytes, ops};

use crate::app_state::AppServices;
use crate::i18n;
use crate::runtime::spawn_tokio;
use crate::toast;

const MAX_PREVIEW_BYTES: u64 = 64 * 1024;

pub fn open_create_bucket_dialog(
    default_region: String,
    on_create: Rc<dyn Fn(String, String, &mut Window, &mut App)>,
    window: &mut Window,
    cx: &mut App,
) {
    let s_init = i18n::strings();
    let bucket_input =
        cx.new(|cx| InputState::new(window, cx).placeholder(s_init.bucket_name_placeholder));
    let region_input = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder("us-east-1")
            .default_value(default_region)
    });
    let initial_focus = Cell::new(true);

    window.open_dialog(cx, move |dialog, window, cx| {
        let s = i18n::strings();
        if initial_focus.replace(false) {
            bucket_input.focus_handle(cx).focus(window, cx);
        }

        let bucket_ok = bucket_input.clone();
        let region_ok = region_input.clone();
        let on_create_ok = on_create.clone();

        let submit: Rc<dyn Fn(&mut Window, &mut App) -> bool> = Rc::new(move |window, cx| {
            let s = i18n::strings();
            let bucket = bucket_ok.read(cx).value().trim().to_string();
            let region = region_ok.read(cx).value().trim().to_string();
            if bucket.is_empty() {
                toast::warning(s.err_enter_bucket_name, window, cx);
                return false;
            }
            on_create_ok(bucket, region, window, cx);
            true
        });
        let submit_btn = submit.clone();
        let submit_enter = submit.clone();
        let muted = cx.theme().muted_foreground;

        let dialog_w = (window.viewport_size().width * 0.36).clamp(px(460.), px(600.));

        dialog
            .title(s.new_bucket_title)
            .w(dialog_w)
            .overlay(true)
            .overlay_closable(false)
            .keyboard(true)
            .close_button(true)
            .child(
                v_flex()
                    .gap_3()
                    .child(
                        v_flex()
                            .gap_1()
                            .child(
                                Label::new(s.bucket_name_label)
                                    .id("create-bkt-lbl")
                                    .text_xs()
                                    .text_color(muted),
                            )
                            .child(Input::new(&bucket_input).small()),
                    )
                    .child(
                        v_flex()
                            .gap_1()
                            .child(
                                Label::new(s.region_label)
                                    .id("create-bkt-reg-lbl")
                                    .text_xs()
                                    .text_color(muted),
                            )
                            .child(Input::new(&region_input).small()),
                    ),
            )
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("create-bkt-cancel")
                            .small()
                            .secondary()
                            .label(s.cancel)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("create-bkt-ok")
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

pub fn open_move_copy_dialog(
    is_move: bool,
    src_bucket: String,
    src_key: String,
    on_confirm: Rc<dyn Fn(String, String, &mut Window, &mut App)>,
    window: &mut Window,
    cx: &mut App,
) {
    let bucket_input = cx.new(|cx| InputState::new(window, cx).default_value(src_bucket));
    let key_input = cx.new(|cx| InputState::new(window, cx).default_value(src_key));
    let initial_focus = Cell::new(true);

    window.open_dialog(cx, move |dialog, window, cx| {
        let s = i18n::strings();
        if initial_focus.replace(false) {
            key_input.focus_handle(cx).focus(window, cx);
        }

        let bkt_ok = bucket_input.clone();
        let key_ok = key_input.clone();
        let on_confirm_ok = on_confirm.clone();

        let submit: Rc<dyn Fn(&mut Window, &mut App) -> bool> = Rc::new(move |window, cx| {
            let s = i18n::strings();
            let dst_bucket = bkt_ok.read(cx).value().trim().to_string();
            let dst_key = key_ok
                .read(cx)
                .value()
                .trim()
                .trim_start_matches('/')
                .to_string();
            if dst_bucket.is_empty() || dst_key.is_empty() {
                toast::warning(s.err_enter_destination, window, cx);
                return false;
            }
            on_confirm_ok(dst_bucket, dst_key, window, cx);
            true
        });
        let submit_btn = submit.clone();
        let submit_enter = submit.clone();
        let muted = cx.theme().muted_foreground;

        let dialog_w = (window.viewport_size().width * 0.44).clamp(px(540.), px(740.));

        dialog
            .title(if is_move {
                s.rename_move_title
            } else {
                s.copy_object_title
            })
            .w(dialog_w)
            .overlay(true)
            .overlay_closable(false)
            .keyboard(true)
            .close_button(true)
            .child(
                v_flex()
                    .gap_3()
                    .child(
                        v_flex()
                            .gap_1()
                            .child(
                                Label::new(s.destination_bucket_label)
                                    .id("mv-bkt-lbl")
                                    .text_xs()
                                    .text_color(muted),
                            )
                            .child(Input::new(&bucket_input).small()),
                    )
                    .child(
                        v_flex()
                            .gap_1()
                            .child(
                                Label::new(s.destination_key_label)
                                    .id("mv-key-lbl")
                                    .text_xs()
                                    .text_color(muted),
                            )
                            .child(Input::new(&key_input).small()),
                    ),
            )
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("mv-cancel")
                            .small()
                            .secondary()
                            .label(s.cancel)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("mv-confirm")
                            .small()
                            .primary()
                            .label(if is_move {
                                s.move_action
                            } else {
                                s.copy_action
                            })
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum PresignExpiry {
    Min15,
    Hour1,
    Hour6,
    Hour24,
    Day7,
}

impl PresignExpiry {
    const ALL: [Self; 5] = [
        Self::Min15,
        Self::Hour1,
        Self::Hour6,
        Self::Hour24,
        Self::Day7,
    ];

    fn duration(self) -> Duration {
        match self {
            Self::Min15 => Duration::from_secs(15 * 60),
            Self::Hour1 => Duration::from_secs(3600),
            Self::Hour6 => Duration::from_secs(6 * 3600),
            Self::Hour24 => Duration::from_secs(24 * 3600),
            Self::Day7 => Duration::from_secs(7 * 24 * 3600),
        }
    }

    fn label(self) -> &'static str {
        let s = i18n::strings();
        match self {
            Self::Min15 => s.expiry_15m,
            Self::Hour1 => s.expiry_1h,
            Self::Hour6 => s.expiry_6h,
            Self::Hour24 => s.expiry_24h,
            Self::Day7 => s.expiry_7d,
        }
    }
}

struct PresignDialogView {
    bucket: String,
    key: String,
    expiry: PresignExpiry,
}

impl Render for PresignDialogView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = i18n::strings();
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let secondary = cx.theme().secondary;

        v_flex()
            .gap_3()
            .child(
                div()
                    .px_2p5()
                    .py_2()
                    .rounded_md()
                    .border_1()
                    .border_color(border)
                    .bg(secondary.opacity(0.5))
                    .text_xs()
                    .truncate()
                    .child(format!("s3://{}/{}", self.bucket, self.key)),
            )
            .child(
                v_flex()
                    .gap_1p5()
                    .child(
                        Label::new(s.presign_expiry_label)
                            .id("presign-exp-lbl")
                            .text_xs()
                            .text_color(muted),
                    )
                    .child(h_flex().gap_1p5().flex_wrap().children(
                        PresignExpiry::ALL.into_iter().enumerate().map(|(ix, opt)| {
                            let selected = self.expiry == opt;
                            Button::new(("presign-opt", ix))
                                .xsmall()
                                .with_variant(if selected {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Secondary
                                })
                                .label(opt.label())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.expiry = opt;
                                    cx.notify();
                                }))
                        }),
                    )),
            )
    }
}

pub fn open_presign_dialog(
    bucket: String,
    key: String,
    on_generate: Rc<dyn Fn(Duration, &'static str, &mut Window, &mut App)>,
    window: &mut Window,
    cx: &mut App,
) {
    let view = cx.new(|_| PresignDialogView {
        bucket,
        key,
        expiry: PresignExpiry::Hour1,
    });

    window.open_dialog(cx, move |dialog, window, _| {
        let s = i18n::strings();
        let view_ok = view.clone();
        let on_gen_btn = on_generate.clone();
        let on_gen_enter = on_generate.clone();
        let view_enter = view.clone();
        let dialog_w = (window.viewport_size().width * 0.42).clamp(px(500.), px(680.));

        dialog
            .title(s.presign_dialog_title)
            .w(dialog_w)
            .overlay(true)
            .overlay_closable(false)
            .keyboard(true)
            .close_button(true)
            .child(view.clone())
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("presign-cancel")
                            .small()
                            .secondary()
                            .label(s.cancel)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("presign-copy")
                            .small()
                            .primary()
                            .icon(IconName::ExternalLink)
                            .label(s.presign_generate_copy)
                            .on_click(move |_, window, cx| {
                                let exp = view_ok.read(cx).expiry;
                                on_gen_btn(exp.duration(), exp.label(), window, cx);
                                window.close_dialog(cx);
                            }),
                    ),
            )
            .on_ok(move |_, window, cx| {
                let exp = view_enter.read(cx).expiry;
                on_gen_enter(exp.duration(), exp.label(), window, cx);
                true
            })
    });
}

enum PreviewState {
    Idle,
    Loading,
    Text(String),
    Binary,
    Error(String),
}

struct ObjectPropertiesView {
    services: AppServices,
    account: AccountConfig,
    bucket: String,
    key: String,
    loading: bool,
    props: Option<ObjectProperties>,
    error: Option<String>,
    preview: PreviewState,
}

impl ObjectPropertiesView {
    fn new(
        services: AppServices,
        account: AccountConfig,
        bucket: String,
        key: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut view = Self {
            services,
            account,
            bucket,
            key,
            loading: true,
            props: None,
            error: None,
            preview: PreviewState::Idle,
        };
        view.fetch_properties(window, cx);
        view
    }

    fn is_likely_text(key: &str, content_type: Option<&str>) -> bool {
        if let Some(ct) = content_type {
            let lower = ct.to_ascii_lowercase();
            if lower.starts_with("text/")
                || lower.contains("json")
                || lower.contains("xml")
                || lower.contains("yaml")
                || lower.contains("javascript")
                || lower.contains("toml")
                || lower.contains("csv")
            {
                return true;
            }
        }
        let lower = key.to_ascii_lowercase();
        [
            ".txt",
            ".md",
            ".json",
            ".yaml",
            ".yml",
            ".toml",
            ".xml",
            ".csv",
            ".log",
            ".ini",
            ".conf",
            ".cfg",
            ".sh",
            ".ps1",
            ".bat",
            ".sql",
            ".rs",
            ".py",
            ".js",
            ".ts",
            ".html",
            ".css",
            ".env",
            ".tf",
            ".tfvars",
            ".hcl",
            ".dockerfile",
        ]
        .iter()
        .any(|ext| lower.ends_with(ext))
    }

    fn fetch_properties(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pool = self.services.pool.clone();
        let account = self.account.clone();
        let bucket = self.bucket.clone();
        let key = self.key.clone();

        let rx = spawn_tokio(async move {
            let client = pool.get_client_for_bucket(&account, &bucket).await;
            ops::head_object(&client, &bucket, &key).await
        });

        cx.spawn_in(window, async move |this, cx| {
            let Ok(res) = rx.await else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.loading = false;
                match res {
                    Ok(props) => {
                        let auto_preview = props.content_length > 0
                            && Self::is_likely_text(&this.key, props.content_type.as_deref());
                        this.props = Some(props);
                        if auto_preview {
                            this.load_preview(window, cx);
                        }
                    }
                    Err(err) => {
                        this.error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn load_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.preview = PreviewState::Loading;
        cx.notify();

        let pool = self.services.pool.clone();
        let account = self.account.clone();
        let bucket = self.bucket.clone();
        let key = self.key.clone();

        let rx = spawn_tokio(async move {
            let client = pool.get_client_for_bucket(&account, &bucket).await;
            ops::get_object_preview(&client, &bucket, &key, MAX_PREVIEW_BYTES).await
        });

        cx.spawn_in(window, async move |this, cx| {
            let Ok(res) = rx.await else {
                return;
            };
            let _ = this.update_in(cx, |this, _, cx| {
                this.preview = match res {
                    Ok(bytes) => {
                        if bytes.contains(&0) {
                            PreviewState::Binary
                        } else {
                            match String::from_utf8(bytes) {
                                Ok(text) => PreviewState::Text(text),
                                Err(_) => PreviewState::Binary,
                            }
                        }
                    }
                    Err(err) => PreviewState::Error(err.to_string()),
                };
                cx.notify();
            });
        })
        .detach();
    }
}

fn prop_row(id: &'static str, label: &'static str, value: String, muted: Hsla) -> impl IntoElement {
    h_flex()
        .id(id)
        .w_full()
        .justify_between()
        .items_center()
        .gap_3()
        .child(
            Label::new(label)
                .id(SharedString::from(format!("{id}-k")))
                .text_xs()
                .text_color(muted),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_xs()
                .text_right()
                .truncate()
                .child(value),
        )
}

impl Render for ObjectPropertiesView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = i18n::strings();
        let vp = window.viewport_size();
        let body_h = (vp.height * 0.72).clamp(px(500.), px(780.));
        let preview_h = (vp.height * 0.38).clamp(px(240.), px(460.));
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let secondary = cx.theme().secondary;
        let danger = cx.theme().danger;

        v_flex()
            .w_full()
            .max_h(body_h)
            .gap_3()
            .overflow_hidden()
            .child(
                div()
                    .px_2p5()
                    .py_2()
                    .rounded_md()
                    .border_1()
                    .border_color(border)
                    .bg(secondary.opacity(0.5))
                    .text_xs()
                    .truncate()
                    .child(format!("s3://{}/{}", self.bucket, self.key)),
            )
            .child(if self.loading {
                h_flex()
                    .py_6()
                    .justify_center()
                    .items_center()
                    .gap_2()
                    .child(Icon::new(IconName::LoaderCircle).size_4().text_color(muted))
                    .child(
                        Label::new(s.loading)
                            .id("props-loading")
                            .text_xs()
                            .text_color(muted),
                    )
                    .into_any_element()
            } else if let Some(err) = &self.error {
                div()
                    .p_3()
                    .rounded_md()
                    .border_1()
                    .border_color(danger.opacity(0.4))
                    .bg(danger.opacity(0.08))
                    .text_xs()
                    .text_color(danger)
                    .child(err.clone())
                    .into_any_element()
            } else if let Some(props) = &self.props {
                let modified = props
                    .last_modified
                    .map(|dt| {
                        dt.with_timezone(&chrono::Local)
                            .format("%Y-%m-%d %H:%M:%S")
                            .to_string()
                    })
                    .unwrap_or_else(|| "--".to_string());
                let metadata_entries: Vec<(String, String)> = props
                    .metadata
                    .iter()
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();

                v_flex()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .gap_3()
                    .child(
                        v_flex()
                            .p_3()
                            .gap_1p5()
                            .rounded_md()
                            .border_1()
                            .border_color(border)
                            .bg(secondary.opacity(0.35))
                            .child(prop_row(
                                "prop-size",
                                s.col_size,
                                format!(
                                    "{} ({} B)",
                                    format_bytes(props.content_length),
                                    props.content_length
                                ),
                                muted,
                            ))
                            .child(prop_row(
                                "prop-ct",
                                s.prop_content_type,
                                props
                                    .content_type
                                    .clone()
                                    .unwrap_or_else(|| "--".to_string()),
                                muted,
                            ))
                            .child(prop_row("prop-mod", s.col_modified, modified, muted))
                            .child(prop_row(
                                "prop-sc",
                                s.col_region_class,
                                props
                                    .storage_class
                                    .clone()
                                    .unwrap_or_else(|| "STANDARD".to_string()),
                                muted,
                            ))
                            .child(prop_row(
                                "prop-etag",
                                s.prop_etag,
                                props.etag.clone().unwrap_or_else(|| "--".to_string()),
                                muted,
                            ))
                            .when_some(props.cache_control.clone(), |col, cc| {
                                col.child(prop_row("prop-cc", s.prop_cache_control, cc, muted))
                            })
                            .when_some(props.version_id.clone(), |col, vid| {
                                col.child(prop_row("prop-vid", s.prop_version_id, vid, muted))
                            }),
                    )
                    .when(!metadata_entries.is_empty(), |col| {
                        col.child(
                            v_flex()
                                .p_3()
                                .gap_1p5()
                                .rounded_md()
                                .border_1()
                                .border_color(border)
                                .bg(secondary.opacity(0.35))
                                .child(
                                    Label::new(s.prop_custom_metadata)
                                        .id("prop-meta-hdr")
                                        .text_xs()
                                        .font_semibold(),
                                )
                                .children(metadata_entries.into_iter().enumerate().map(
                                    |(ix, (k, v))| {
                                        h_flex()
                                            .id(("prop-meta-row", ix))
                                            .justify_between()
                                            .gap_2()
                                            .child(
                                                Label::new(k)
                                                    .id(("prop-meta-k", ix))
                                                    .text_xs()
                                                    .text_color(muted),
                                            )
                                            .child(div().text_xs().truncate().child(v))
                                    },
                                )),
                        )
                    })
                    .child(
                        v_flex()
                            .p_3()
                            .gap_2()
                            .rounded_md()
                            .border_1()
                            .border_color(border)
                            .bg(secondary.opacity(0.35))
                            .child(
                                h_flex()
                                    .justify_between()
                                    .items_center()
                                    .child(
                                        Label::new(s.preview_section)
                                            .id("prop-prev-hdr")
                                            .text_xs()
                                            .font_semibold(),
                                    )
                                    .when(matches!(self.preview, PreviewState::Idle), |row| {
                                        row.child(
                                            Button::new("prop-prev-load")
                                                .small()
                                                .secondary()
                                                .label(s.preview_load_btn)
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.load_preview(window, cx);
                                                })),
                                        )
                                    }),
                            )
                            .child(match &self.preview {
                                PreviewState::Idle => div().into_any_element(),
                                PreviewState::Loading => h_flex()
                                    .gap_1p5()
                                    .items_center()
                                    .child(
                                        Icon::new(IconName::LoaderCircle)
                                            .size_3p5()
                                            .text_color(muted),
                                    )
                                    .child(
                                        Label::new(s.loading)
                                            .id("prop-prev-loading")
                                            .text_xs()
                                            .text_color(muted),
                                    )
                                    .into_any_element(),
                                PreviewState::Binary => Label::new(s.preview_binary_notice)
                                    .id("prop-prev-bin")
                                    .text_xs()
                                    .text_color(muted)
                                    .into_any_element(),
                                PreviewState::Error(err) => div()
                                    .text_xs()
                                    .text_color(danger)
                                    .child(err.clone())
                                    .into_any_element(),
                                PreviewState::Text(text) => div()
                                    .max_h(preview_h)
                                    .overflow_y_scrollbar()
                                    .p_2()
                                    .rounded_sm()
                                    .border_1()
                                    .border_color(border)
                                    .bg(cx.theme().background)
                                    .text_xs()
                                    .child(text.clone())
                                    .into_any_element(),
                            }),
                    )
                    .into_any_element()
            } else {
                div().into_any_element()
            })
    }
}

pub fn open_object_properties_dialog(
    services: AppServices,
    account: AccountConfig,
    bucket: String,
    key: String,
    window: &mut Window,
    cx: &mut App,
) {
    let view = cx.new(|cx| ObjectPropertiesView::new(services, account, bucket, key, window, cx));

    window.open_dialog(cx, move |dialog, window, _| {
        let s = i18n::strings();
        let dialog_w = (window.viewport_size().width * 0.68).clamp(px(700.), px(1120.));
        dialog
            .title(s.properties_title)
            .w(dialog_w)
            .overlay(true)
            .overlay_closable(false)
            .keyboard(true)
            .close_button(true)
            .child(view.clone())
            .footer(
                DialogFooter::new().child(
                    Button::new("props-close")
                        .small()
                        .secondary()
                        .label(s.close)
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                ),
            )
    });
}
