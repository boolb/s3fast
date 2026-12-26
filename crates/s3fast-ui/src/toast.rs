use std::time::Duration;

use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Success,
    Warning,
    Error,
}

#[derive(Clone)]
struct ToastItem {
    id: u64,
    kind: ToastKind,
    message: SharedString,
}

struct GlobalToastHost(WeakEntity<ToastHost>);

impl Global for GlobalToastHost {}

pub struct ToastHost {
    items: Vec<ToastItem>,
    next_id: u64,
}

impl ToastHost {
    pub fn new(cx: &mut Context<Self>) -> Self {
        cx.set_global(GlobalToastHost(cx.weak_entity()));
        Self {
            items: Vec::new(),
            next_id: 1,
        }
    }

    pub fn push(
        &mut self,
        kind: ToastKind,
        message: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);

        self.items.push(ToastItem {
            id,
            kind,
            message: message.into(),
        });
        if self.items.len() > 4 {
            let overflow = self.items.len() - 4;
            self.items.drain(0..overflow);
        }
        cx.notify();

        let ttl = match kind {
            ToastKind::Error => Duration::from_secs(6),
            _ => Duration::from_secs(4),
        };

        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(ttl).await;
            let _ = this.update_in(cx, |this, _, cx| {
                this.dismiss(id, cx);
            });
        })
        .detach();
    }

    fn dismiss(&mut self, id: u64, cx: &mut Context<Self>) {
        let before = self.items.len();
        self.items.retain(|item| item.id != id);
        if self.items.len() != before {
            cx.notify();
        }
    }
}

impl Render for ToastHost {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.items.is_empty() {
            return div().into_any_element();
        }

        let vp = window.viewport_size();
        let toast_w = px(360.).min((vp.width - px(32.)).max(px(220.)));
        let x = (vp.width - toast_w - px(16.)).max(px(16.));
        let y = px(46.);

        let bg = cx.theme().popover;
        let fg = cx.theme().popover_foreground;
        let border = cx.theme().border;
        let info_c = cx.theme().info;
        let success_c = cx.theme().success;
        let warning_c = cx.theme().warning;
        let danger_c = cx.theme().danger;

        let items = self.items.clone();

        anchored()
            .position(point(x, y))
            .snap_to_window()
            .child(
                v_flex()
                    .w(toast_w)
                    .gap_2()
                    .children(items.into_iter().map(|item| {
                        let (icon, accent) = match item.kind {
                            ToastKind::Info => (IconName::Info, info_c),
                            ToastKind::Success => (IconName::Check, success_c),
                            ToastKind::Warning => (IconName::TriangleAlert, warning_c),
                            ToastKind::Error => (IconName::TriangleAlert, danger_c),
                        };
                        let id = item.id;

                        h_flex()
                            .id(("app-toast", id))
                            .w_full()
                            .px_3()
                            .py_2p5()
                            .gap_2p5()
                            .items_center()
                            .rounded_md()
                            .bg(bg)
                            .text_color(fg)
                            .border_1()
                            .border_color(border)
                            .shadow_lg()
                            .occlude()
                            .child(
                                div()
                                    .w(px(3.))
                                    .h(px(20.))
                                    .flex_shrink_0()
                                    .rounded_full()
                                    .bg(accent),
                            )
                            .child(Icon::new(icon).size_4().flex_shrink_0().text_color(accent))
                            .child(div().flex_1().min_w_0().text_xs().child(item.message))
                            .child(
                                Button::new(("app-toast-close", id))
                                    .xsmall()
                                    .ghost()
                                    .icon(IconName::Close)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.dismiss(id, cx);
                                    })),
                            )
                    })),
            )
            .into_any_element()
    }
}

fn push(kind: ToastKind, message: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
    let msg: SharedString = message.into();
    let Some(weak) = cx.try_global::<GlobalToastHost>().map(|g| g.0.clone()) else {
        return;
    };
    window.defer(cx, move |window, cx| {
        let _ = weak.update(cx, |host, cx| {
            host.push(kind, msg, window, cx);
        });
    });
}

pub fn info(message: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
    push(ToastKind::Info, message, window, cx);
}

pub fn success(message: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
    push(ToastKind::Success, message, window, cx);
}

pub fn warning(message: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
    push(ToastKind::Warning, message, window, cx);
}

pub fn error(message: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
    push(ToastKind::Error, message, window, cx);
}
