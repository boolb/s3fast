use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use gpui_kit::component::StyledExt as _;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    dialog::DialogFooter,
    h_flex,
    label::Label,
    progress::Progress,
    scroll::ScrollableElement as _,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use s3fast_core::{UpdateInfo, format::format_bytes, updater};

use crate::app_state::AppServices;
use crate::i18n;
use crate::runtime::spawn_tokio;
use crate::tray;

enum InstallState {
    Ready,
    Downloading { downloaded: u64, total: Option<u64> },
    Installing,
    Failed(String),
}

struct UpdateDialogView {
    services: AppServices,
    info: UpdateInfo,
    state: InstallState,
}

impl UpdateDialogView {
    fn new(services: AppServices, info: UpdateInfo) -> Self {
        Self {
            services,
            info,
            state: InstallState::Ready,
        }
    }

    fn start_download_and_install(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(
            self.state,
            InstallState::Downloading { .. } | InstallState::Installing
        ) {
            return;
        }

        let total_hint = self.info.asset_size;
        self.state = InstallState::Downloading {
            downloaded: 0,
            total: total_hint,
        };
        cx.notify();

        let dl_bytes = Arc::new(AtomicU64::new(0));
        let total_bytes = Arc::new(AtomicU64::new(total_hint.unwrap_or(0)));
        let dl_cb = Arc::clone(&dl_bytes);
        let tot_cb = Arc::clone(&total_bytes);

        let info = self.info.clone();
        let rx = spawn_tokio(async move {
            updater::download_and_verify_update(&info, move |downloaded, total| {
                dl_cb.store(downloaded, Ordering::Relaxed);
                if let Some(t) = total {
                    tot_cb.store(t, Ordering::Relaxed);
                }
            })
            .await
        });

        let dl_poll = Arc::clone(&dl_bytes);
        let tot_poll = Arc::clone(&total_bytes);
        let mut rx = rx;

        cx.spawn_in(window, async move |this, cx| {
            let result = loop {
                match rx.try_recv() {
                    Ok(res) => break res,
                    Err(tokio::sync::oneshot::error::TryRecvError::Closed) => return,
                    Err(tokio::sync::oneshot::error::TryRecvError::Empty) => {
                        let d = dl_poll.load(Ordering::Relaxed);
                        let t = tot_poll.load(Ordering::Relaxed);
                        let still_alive = this
                            .update_in(cx, |this, _, cx| {
                                this.state = InstallState::Downloading {
                                    downloaded: d,
                                    total: (t > 0).then_some(t),
                                };
                                cx.notify();
                            })
                            .is_ok();
                        if !still_alive {
                            return;
                        }
                        cx.background_executor()
                            .timer(Duration::from_millis(80))
                            .await;
                    }
                }
            };

            let _ = this.update_in(cx, |this, _, cx| match result {
                Ok(staged_binary) => {
                    this.state = InstallState::Installing;
                    cx.notify();

                    this.services.transfers.flush_persistence();
                    this.services.flush_session();

                    match updater::apply_staged_update_and_restart(&staged_binary) {
                        Ok(()) => {
                            tray::shutdown_tray();
                            cx.quit();
                        }
                        Err(err) => {
                            this.state = InstallState::Failed(err.to_string());
                            cx.notify();
                        }
                    }
                }
                Err(err) => {
                    this.state = InstallState::Failed(err.to_string());
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

impl Render for UpdateDialogView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = i18n::strings();
        let notes_h = (window.viewport_size().height * 0.44).clamp(px(260.), px(480.));
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let secondary = cx.theme().secondary;
        let success = cx.theme().success;
        let info_color = cx.theme().info;
        let danger = cx.theme().danger;

        let has_asset = self.info.asset_download_url.is_some();
        let is_busy = matches!(
            self.state,
            InstallState::Downloading { .. } | InstallState::Installing
        );
        let release_url = self.info.release_url.clone();
        let notes = if self.info.release_notes.is_empty() {
            s.update_no_notes.to_string()
        } else {
            self.info.release_notes.clone()
        };

        v_flex()
            .w_full()
            .gap_3()
            .child(
                h_flex()
                    .p_3()
                    .justify_between()
                    .items_center()
                    .rounded_md()
                    .border_1()
                    .border_color(success.opacity(0.45))
                    .bg(success.opacity(0.08))
                    .child(
                        v_flex()
                            .gap_0p5()
                            .child(
                                Label::new(s.update_available_summary(
                                    &self.info.current_version,
                                    &self.info.latest_version,
                                ))
                                .id("upd-summary")
                                .text_sm()
                                .font_semibold(),
                            )
                            .when_some(self.info.asset_name.clone(), |col, asset| {
                                let size_str = self
                                    .info
                                    .asset_size
                                    .map(|b| format!(" ({})", format_bytes(b)))
                                    .unwrap_or_default();
                                col.child(
                                    Label::new(format!("{asset}{size_str}"))
                                        .id("upd-asset")
                                        .text_xs()
                                        .text_color(muted),
                                )
                            }),
                    )
                    .child(
                        Button::new("upd-open-github")
                            .small()
                            .secondary()
                            .icon(IconName::ExternalLink)
                            .label(s.update_open_github)
                            .on_click(move |_, _, cx| {
                                cx.open_url(&release_url);
                            }),
                    ),
            )
            .child(
                v_flex()
                    .gap_1p5()
                    .child(
                        Label::new(s.update_release_notes)
                            .id("upd-notes-hdr")
                            .text_xs()
                            .font_semibold()
                            .text_color(muted),
                    )
                    .child(
                        div()
                            .max_h(notes_h)
                            .overflow_y_scrollbar()
                            .p_3()
                            .rounded_md()
                            .border_1()
                            .border_color(border)
                            .bg(secondary.opacity(0.35))
                            .text_xs()
                            .child(notes),
                    ),
            )
            .when(has_asset && self.info.checksums_url.is_some(), |col| {
                col.child(
                    h_flex()
                        .gap_1p5()
                        .items_center()
                        .child(Icon::new(IconName::Check).size_3p5().text_color(success))
                        .child(
                            Label::new(s.update_sha256_verified)
                                .id("upd-sha-note")
                                .text_xs()
                                .text_color(muted),
                        ),
                )
            })
            .when(!has_asset, |col| {
                col.child(
                    Label::new(s.update_no_asset_manual)
                        .id("upd-no-asset")
                        .text_xs()
                        .text_color(muted),
                )
            })
            .child(match &self.state {
                InstallState::Ready => div().into_any_element(),
                InstallState::Downloading { downloaded, total } => {
                    let pct = total
                        .filter(|&t| t > 0)
                        .map(|t| ((*downloaded as f64 / t as f64) * 100.0).clamp(0.0, 100.0) as f32)
                        .unwrap_or(0.0);
                    let detail = match total {
                        Some(t) if *t > 0 => format!(
                            "{} / {} • {:.0}%",
                            format_bytes(*downloaded),
                            format_bytes(*t),
                            pct
                        ),
                        _ => format_bytes(*downloaded),
                    };
                    v_flex()
                        .gap_1p5()
                        .child(
                            h_flex()
                                .justify_between()
                                .items_center()
                                .child(
                                    Label::new(s.update_downloading)
                                        .id("upd-dl-lbl")
                                        .text_xs()
                                        .text_color(info_color),
                                )
                                .child(
                                    Label::new(detail)
                                        .id("upd-dl-bytes")
                                        .text_xs()
                                        .text_color(muted),
                                ),
                        )
                        .child(Progress::new("upd-progress").value(pct).color(info_color))
                        .into_any_element()
                }
                InstallState::Installing => h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        Icon::new(IconName::LoaderCircle)
                            .size_4()
                            .text_color(info_color),
                    )
                    .child(
                        Label::new(s.update_installing)
                            .id("upd-inst-lbl")
                            .text_xs()
                            .text_color(info_color),
                    )
                    .into_any_element(),
                InstallState::Failed(err) => div()
                    .p_2p5()
                    .rounded_md()
                    .border_1()
                    .border_color(danger.opacity(0.4))
                    .bg(danger.opacity(0.08))
                    .text_xs()
                    .text_color(danger)
                    .child(err.clone())
                    .into_any_element(),
            })
            .child(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .pt_2()
                    .border_t_1()
                    .border_color(border)
                    .child(
                        Button::new("upd-later")
                            .small()
                            .secondary()
                            .disabled(is_busy)
                            .label(s.update_later)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .when(has_asset, |row| {
                        row.child(
                            Button::new("upd-install")
                                .small()
                                .primary()
                                .disabled(is_busy)
                                .icon(if is_busy {
                                    IconName::LoaderCircle
                                } else {
                                    IconName::ArrowDown
                                })
                                .label(s.update_download_install)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.start_download_and_install(window, cx);
                                })),
                        )
                    }),
            )
    }
}

pub fn open_update_dialog(
    services: AppServices,
    info: UpdateInfo,
    window: &mut Window,
    cx: &mut App,
) {
    let view = cx.new(|_| UpdateDialogView::new(services, info));

    window.open_dialog(cx, move |dialog, window, _| {
        let s = i18n::strings();
        let dialog_w = (window.viewport_size().width * 0.54).clamp(px(620.), px(900.));
        dialog
            .title(s.update_dialog_title)
            .w(dialog_w)
            .overlay(true)
            .overlay_closable(false)
            .keyboard(true)
            .close_button(true)
            .child(view.clone())
            .footer(DialogFooter::new())
    });
}
