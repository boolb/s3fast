use std::path::Path;

use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _,
    button::{Button, ButtonVariants as _},
    dock::{BasePanel, Panel, PanelControl, PanelEvent},
    h_flex,
    label::Label,
    progress::Progress,
    scroll::ScrollableElement as _,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use s3fast_core::format::{format_bytes, format_eta, format_speed};
use s3fast_core::{TransferDirection, TransferSnapshot, TransferStatus};

use crate::app_state::{AppServices, parse_hex_color};
use crate::i18n;

#[derive(Clone, Copy, PartialEq, Eq)]
enum TransferFilter {
    All,
    Active,
    Paused,
    Completed,
    Failed,
}

impl TransferFilter {
    fn matches(self, status: &TransferStatus) -> bool {
        match self {
            Self::All => true,
            Self::Active => matches!(status, TransferStatus::Running | TransferStatus::Queued),
            Self::Paused => matches!(status, TransferStatus::Paused),
            Self::Completed => matches!(status, TransferStatus::Completed),
            Self::Failed => matches!(
                status,
                TransferStatus::Failed(_) | TransferStatus::Cancelled
            ),
        }
    }
}

#[cfg(target_os = "windows")]
fn reveal_in_explorer(path: &Path) {
    use std::os::windows::process::CommandExt;

    const CREATE_NO_WINDOW: u32 = 0x08000000;
    let mut cmd = std::process::Command::new("explorer.exe");
    cmd.creation_flags(CREATE_NO_WINDOW);
    if path.exists() {
        cmd.raw_arg(format!("/select,\"{}\"", path.display()));
    } else if let Some(parent) = path.parent()
        && parent.exists()
    {
        cmd.arg(parent);
    } else {
        return;
    }
    let _ = cmd.spawn();
}

#[cfg(not(target_os = "windows"))]
fn reveal_in_explorer(path: &Path) {
    let target = if path.is_dir() {
        path
    } else {
        path.parent().unwrap_or(path)
    };
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(target).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = std::process::Command::new("xdg-open").arg(target).spawn();
}

pub struct TransferQueuePanel {
    services: AppServices,
    focus_handle: FocusHandle,
    snapshots: Vec<TransferSnapshot>,
    filter: TransferFilter,
}

impl TransferQueuePanel {
    pub fn new(services: AppServices, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let initial = services.transfers.snapshots();
        let mut rx = services.transfers.subscribe();

        cx.spawn_in(window, async move |this, cx| {
            loop {
                let next = match rx.recv().await {
                    Ok(snaps) => snaps,
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        if this
                            .update_in(cx, |this, _, cx| {
                                this.snapshots = this.services.transfers.snapshots();
                                cx.notify();
                            })
                            .is_err()
                        {
                            break;
                        }
                        continue;
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                };
                if this
                    .update_in(cx, |this, _, cx| {
                        this.snapshots = next;
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();

        Self {
            services,
            focus_handle: cx.focus_handle(),
            snapshots: initial,
            filter: TransferFilter::All,
        }
    }

    fn filter_button(
        &self,
        id: &'static str,
        label: String,
        target: TransferFilter,
        cx: &mut Context<Self>,
    ) -> Button {
        let is_selected = self.filter == target;
        let btn =
            Button::new(id)
                .xsmall()
                .label(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.filter = target;
                    cx.notify();
                }));
        if is_selected {
            btn.secondary()
        } else {
            btn.ghost()
        }
    }
}

impl EventEmitter<PanelEvent> for TransferQueuePanel {}

impl Focusable for TransferQueuePanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl BasePanel for TransferQueuePanel {
    fn panel_name(&self) -> &'static str {
        "TransferQueuePanel"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for TransferQueuePanel {
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let active = self
            .snapshots
            .iter()
            .filter(|s| matches!(s.status, TransferStatus::Running | TransferStatus::Queued))
            .count();
        let paused = self
            .snapshots
            .iter()
            .filter(|s| s.status == TransferStatus::Paused)
            .count();
        i18n::strings().transfers_tab_title(active, paused)
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        None
    }

    fn toolbar_buttons(&mut self, _: &mut Window, cx: &mut Context<Self>) -> Option<Vec<Button>> {
        let s = i18n::strings();
        let services_resume = self.services.clone();
        let services_pause = self.services.clone();
        let services_retry = self.services.clone();
        let services_clear = self.services.clone();
        let has_paused = self
            .snapshots
            .iter()
            .any(|s| s.status == TransferStatus::Paused);
        let has_active = self
            .snapshots
            .iter()
            .any(|s| matches!(s.status, TransferStatus::Running | TransferStatus::Queued));
        let has_failed = self
            .snapshots
            .iter()
            .any(|s| matches!(s.status, TransferStatus::Failed(_)));
        let has_finished = self.snapshots.iter().any(|s| s.status.is_finished());
        let entity_resume = cx.entity().clone();
        let entity_pause = cx.entity().clone();
        let entity_retry = cx.entity().clone();
        let entity_clear = cx.entity().clone();

        Some(vec![
            Button::new("queue-resume-all")
                .xsmall()
                .ghost()
                .disabled(!has_paused)
                .icon(IconName::Play)
                .label(s.resume_all)
                .on_click(move |_, _, cx| {
                    services_resume.transfers.resume_all();
                    entity_resume.update(cx, |this, cx| {
                        this.snapshots = this.services.transfers.snapshots();
                        cx.notify();
                    });
                }),
            Button::new("queue-pause-all")
                .xsmall()
                .ghost()
                .disabled(!has_active)
                .icon(IconName::Pause)
                .label(s.pause_all)
                .on_click(move |_, _, cx| {
                    services_pause.transfers.pause_all();
                    entity_pause.update(cx, |this, cx| {
                        this.snapshots = this.services.transfers.snapshots();
                        cx.notify();
                    });
                }),
            Button::new("queue-retry-failed")
                .xsmall()
                .ghost()
                .disabled(!has_failed)
                .icon(IconName::RefreshCw)
                .label(s.retry_failed)
                .on_click(move |_, _, cx| {
                    services_retry.transfers.retry_all_failed();
                    entity_retry.update(cx, |this, cx| {
                        this.snapshots = this.services.transfers.snapshots();
                        cx.notify();
                    });
                }),
            Button::new("queue-clear-finished")
                .xsmall()
                .ghost()
                .disabled(!has_finished)
                .icon(IconName::Delete)
                .label(s.clear_completed)
                .on_click(move |_, _, cx| {
                    services_clear.transfers.clear_finished();
                    entity_clear.update(cx, |this, cx| {
                        this.snapshots = this.services.transfers.snapshots();
                        cx.notify();
                    });
                }),
        ])
    }
}

impl Render for TransferQueuePanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = i18n::strings();
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let success = cx.theme().success;
        let danger = cx.theme().danger;
        let warning = cx.theme().warning;
        let info = cx.theme().info;
        let secondary = cx.theme().secondary;

        let total_speed: f64 = self
            .snapshots
            .iter()
            .filter(|s| s.status == TransferStatus::Running)
            .map(|s| s.speed_bytes_per_sec)
            .sum();

        let total_count = self.snapshots.len();
        let active_count = self
            .snapshots
            .iter()
            .filter(|s| matches!(s.status, TransferStatus::Running | TransferStatus::Queued))
            .count();
        let paused_count = self
            .snapshots
            .iter()
            .filter(|s| s.status == TransferStatus::Paused)
            .count();
        let done_count = self
            .snapshots
            .iter()
            .filter(|s| s.status == TransferStatus::Completed)
            .count();
        let failed_count = self
            .snapshots
            .iter()
            .filter(|s| {
                matches!(
                    s.status,
                    TransferStatus::Failed(_) | TransferStatus::Cancelled
                )
            })
            .count();

        let filtered: Vec<TransferSnapshot> = self
            .snapshots
            .iter()
            .rev()
            .filter(|s| self.filter.matches(&s.status))
            .cloned()
            .collect();

        v_flex()
            .size_full()
            .overflow_hidden()
            .child(
                h_flex()
                    .px_3()
                    .py_1()
                    .justify_between()
                    .items_center()
                    .gap_2()
                    .border_b_1()
                    .border_color(border)
                    .child(
                        h_flex()
                            .gap_1()
                            .items_center()
                            .flex_wrap()
                            .child(self.filter_button(
                                "tf-all",
                                format!("{} ({total_count})", s.filter_all),
                                TransferFilter::All,
                                cx,
                            ))
                            .child(self.filter_button(
                                "tf-active",
                                format!("{} ({active_count})", s.filter_active),
                                TransferFilter::Active,
                                cx,
                            ))
                            .child(self.filter_button(
                                "tf-paused",
                                format!("{} ({paused_count})", s.filter_paused),
                                TransferFilter::Paused,
                                cx,
                            ))
                            .child(self.filter_button(
                                "tf-done",
                                format!("{} ({done_count})", s.filter_completed),
                                TransferFilter::Completed,
                                cx,
                            ))
                            .when(
                                failed_count > 0 || self.filter == TransferFilter::Failed,
                                |row| {
                                    row.child(self.filter_button(
                                        "tf-failed",
                                        format!("{} ({failed_count})", s.filter_failed),
                                        TransferFilter::Failed,
                                        cx,
                                    ))
                                },
                            ),
                    )
                    .child(
                        Label::new(format!(
                            "{}: {}",
                            s.total_speed_label,
                            format_speed(total_speed)
                        ))
                        .id("queue-total-speed")
                        .text_xs()
                        .text_color(if total_speed > 0.0 {
                            info
                        } else {
                            muted
                        }),
                    ),
            )
            .child(if filtered.is_empty() {
                let empty_msg = if self.snapshots.is_empty() {
                    s.no_transfers_yet
                } else {
                    s.no_transfers_filter
                };
                v_flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .gap_1p5()
                    .child(Icon::new(IconName::Inbox).size_6().text_color(muted))
                    .child(
                        Label::new(empty_msg)
                            .id("queue-empty-label")
                            .text_xs()
                            .text_color(muted),
                    )
                    .into_any_element()
            } else {
                v_flex()
                    .flex_1()
                    .overflow_y_scrollbar()
                    .p_2()
                    .gap_1p5()
                    .children(filtered.into_iter().enumerate().map(|(ix, snap)| {
                        let pct = if snap.total_bytes > 0 {
                            ((snap.transferred_bytes as f64 / snap.total_bytes as f64) * 100.0)
                                .clamp(0.0, 100.0) as f32
                        } else if snap.status == TransferStatus::Completed {
                            100.0
                        } else {
                            0.0
                        };

                        let (status_text, status_color, stripe_color) = match &snap.status {
                            TransferStatus::Queued => (s.status_queued.to_string(), muted, border),
                            TransferStatus::Running => (
                                format!(
                                    "{} • {} {}",
                                    format_speed(snap.speed_bytes_per_sec),
                                    s.eta_label,
                                    format_eta(snap.eta_secs)
                                ),
                                info,
                                info,
                            ),
                            TransferStatus::Paused => {
                                (s.status_paused.to_string(), warning, warning)
                            }
                            TransferStatus::Completed => {
                                (s.status_completed.to_string(), success, success)
                            }
                            TransferStatus::Failed(err) => {
                                (format!("{}: {err}", s.status_error_prefix), danger, danger)
                            }
                            TransferStatus::Cancelled => {
                                (s.status_cancelled.to_string(), muted, border)
                            }
                        };

                        let (dir_icon, dir_color) = match snap.direction {
                            TransferDirection::Download => (IconName::ArrowDown, info),
                            TransferDirection::Upload => (IconName::ArrowUp, success),
                        };

                        let job_id_pause = snap.id.clone();
                        let job_id_resume = snap.id.clone();
                        let job_id_retry = snap.id.clone();
                        let job_id_cancel = snap.id.clone();
                        let job_id_remove = snap.id.clone();
                        let reveal_path = snap.local_path.clone();
                        let transfers_pause = self.services.transfers.clone();
                        let transfers_resume = self.services.transfers.clone();
                        let transfers_retry = self.services.transfers.clone();
                        let transfers_cancel = self.services.transfers.clone();
                        let transfers_remove = self.services.transfers.clone();

                        let can_pause = matches!(
                            snap.status,
                            TransferStatus::Running | TransferStatus::Queued
                        );
                        let can_resume = snap.status == TransferStatus::Paused;
                        let can_retry = matches!(
                            snap.status,
                            TransferStatus::Failed(_) | TransferStatus::Cancelled
                        );
                        let can_cancel = !snap.status.is_finished();
                        let can_remove = snap.status.is_finished();
                        let can_reveal = snap.direction == TransferDirection::Download;

                        let account_color = self
                            .services
                            .find_account(&snap.account_id)
                            .and_then(|a| parse_hex_color(a.color.as_deref()));

                        h_flex()
                            .id(("transfer-row", ix))
                            .w_full()
                            .px_3()
                            .py_2()
                            .gap_3()
                            .items_center()
                            .rounded_md()
                            .border_1()
                            .border_color(border)
                            .border_l_4()
                            .border_color(stripe_color)
                            .bg(secondary)
                            .child(Icon::new(dir_icon).size_4().text_color(dir_color))
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_1()
                                    .overflow_hidden()
                                    .child(
                                        h_flex()
                                            .justify_between()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                h_flex()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .gap_1p5()
                                                    .items_center()
                                                    .overflow_hidden()
                                                    .when_some(account_color, |row, c| {
                                                        row.child(
                                                            div()
                                                                .w(px(7.))
                                                                .h(px(7.))
                                                                .rounded_full()
                                                                .bg(c)
                                                                .flex_shrink_0(),
                                                        )
                                                    })
                                                    .child(div().text_xs().truncate().child(
                                                        format!(
                                                            "[{}] {}/{}",
                                                            snap.account_name,
                                                            snap.bucket,
                                                            snap.key
                                                        ),
                                                    )),
                                            )
                                            .child(
                                                Label::new(format!(
                                                    "{} / {} • {:.0}%{}",
                                                    format_bytes(snap.transferred_bytes),
                                                    format_bytes(snap.total_bytes),
                                                    pct,
                                                    if snap.total_parts > 1 {
                                                        format!(
                                                            " ({}/{} {})",
                                                            snap.completed_parts,
                                                            snap.total_parts,
                                                            s.parts_word
                                                        )
                                                    } else {
                                                        String::new()
                                                    }
                                                ))
                                                .id(("transfer-bytes", ix))
                                                .text_xs()
                                                .text_color(muted),
                                            ),
                                    )
                                    .child(
                                        Progress::new(("transfer-prog", ix))
                                            .value(pct)
                                            .color(status_color),
                                    )
                                    .child(
                                        h_flex()
                                            .justify_between()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .text_xs()
                                                    .text_color(muted)
                                                    .truncate()
                                                    .child(snap.local_path.display().to_string()),
                                            )
                                            .child(
                                                Label::new(status_text)
                                                    .id(("transfer-status", ix))
                                                    .text_xs()
                                                    .text_color(status_color),
                                            ),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .gap_0p5()
                                    .flex_shrink_0()
                                    .when(can_reveal, |row| {
                                        row.child(
                                            Button::new(("t-reveal", ix))
                                                .xsmall()
                                                .ghost()
                                                .icon(IconName::FolderOpen)
                                                .tooltip(s.show_in_explorer)
                                                .on_click(move |_, _, _| {
                                                    reveal_in_explorer(&reveal_path);
                                                }),
                                        )
                                    })
                                    .when(can_pause, |row| {
                                        row.child(
                                            Button::new(("t-pause", ix))
                                                .xsmall()
                                                .ghost()
                                                .icon(IconName::Pause)
                                                .tooltip(s.pause)
                                                .on_click(move |_, _, _| {
                                                    transfers_pause.pause(&job_id_pause);
                                                }),
                                        )
                                    })
                                    .when(can_resume, |row| {
                                        row.child(
                                            Button::new(("t-resume", ix))
                                                .xsmall()
                                                .ghost()
                                                .icon(IconName::Play)
                                                .tooltip(s.resume)
                                                .on_click(move |_, _, _| {
                                                    transfers_resume.resume(&job_id_resume);
                                                }),
                                        )
                                    })
                                    .when(can_retry, |row| {
                                        row.child(
                                            Button::new(("t-retry", ix))
                                                .xsmall()
                                                .ghost()
                                                .icon(IconName::RefreshCw)
                                                .tooltip(s.retry)
                                                .on_click(move |_, _, _| {
                                                    transfers_retry.retry(&job_id_retry);
                                                }),
                                        )
                                    })
                                    .when(can_cancel, |row| {
                                        row.child(
                                            Button::new(("t-cancel", ix))
                                                .xsmall()
                                                .ghost()
                                                .icon(IconName::Close)
                                                .tooltip(s.cancel)
                                                .on_click(move |_, _, _| {
                                                    transfers_cancel.cancel(&job_id_cancel);
                                                }),
                                        )
                                    })
                                    .when(can_remove, |row| {
                                        row.child(
                                            Button::new(("t-remove", ix))
                                                .xsmall()
                                                .ghost()
                                                .icon(IconName::Delete)
                                                .tooltip(s.remove)
                                                .on_click(move |_, _, _| {
                                                    transfers_remove.remove(&job_id_remove);
                                                }),
                                        )
                                    }),
                            )
                    }))
                    .into_any_element()
            })
    }
}
