use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::StyledExt as _;
use gpui_kit::component::dock::{
    DockArea, DockLayout, DockPlacement, DockSkin, InsertTarget, NodeId, PaneRef, PanelId,
    PanelStyle, panel_handle,
};
use gpui_kit::component::{
    ActiveTheme as _, Placement, Sizable as _, TitleBar, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    label::Label,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use s3fast_core::{
    SavedTab, TransferStatus, UpdateCheckResult, UpdateInfo, format::format_speed, updater,
};

use crate::app_state::AppServices;
use crate::dialogs::settings_dialog::{SettingsTab, open_settings_dialog};
use crate::dialogs::update_dialog::open_update_dialog;
use crate::i18n;
use crate::panels::bucket_browser::BucketBrowserPanel;
use crate::panels::sidebar::SidebarPanel;
use crate::panels::transfer_queue::TransferQueuePanel;
use crate::panels::welcome::WelcomePanel;
use crate::runtime::spawn_tokio;
use crate::toast::ToastHost;

actions!(s3fast, [CloseActiveTab]);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenMode {
    CurrentTab,
    NewTab,
    SplitRight,
}

pub struct S3Workspace {
    services: AppServices,
    app_icon: Arc<Image>,
    active_transfers: usize,
    paused_transfers: usize,
    transfer_speed: f64,
    available_update: Option<UpdateInfo>,
    toast_host: Entity<ToastHost>,
    dock_area: Entity<DockArea>,
    _dock_skin: Rc<DockSkin>,
    sidebar: Entity<SidebarPanel>,
    _transfer_queue: Entity<TransferQueuePanel>,
    welcome: Option<Entity<WelcomePanel>>,
    open_browsers: Vec<Entity<BucketBrowserPanel>>,
    active_browser: Option<Entity<BucketBrowserPanel>>,
    restoring: bool,
    session_save_scheduled: bool,
    _subscriptions: Vec<Subscription>,
}

impl S3Workspace {
    pub fn new(services: AppServices, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (dock_area, dock_skin) = DockSkin::dock_area("s3fast-dock", Some(1), window, cx);
        dock_skin.set_panel_style(PanelStyle::TabBar, cx);
        dock_skin.set_close_button_visible(true, cx);

        let workspace_weak = cx.weak_entity();
        let ws_weak_open = workspace_weak.clone();
        let on_open_location: Rc<
            dyn Fn(String, Option<String>, String, OpenMode, &mut Window, &mut App),
        > = Rc::new(move |account_id, bucket, prefix, mode, window, cx| {
            let _ = ws_weak_open.update(cx, |ws, cx| {
                ws.open_location(account_id, bucket, prefix, mode, window, cx);
            });
        });

        let ws_weak_sync = workspace_weak.clone();
        let on_accounts_synced: Rc<dyn Fn(&mut Window, &mut App)> = Rc::new(move |window, cx| {
            let _ = ws_weak_sync.update(cx, |ws, cx| {
                ws.sync_accounts_to_open_tabs(window, cx);
            });
        });

        let ws_weak_lang = workspace_weak.clone();
        let on_language_changed: Rc<dyn Fn(&mut Window, &mut App)> = Rc::new(move |window, cx| {
            let _ = ws_weak_lang.update(cx, |ws, cx| {
                ws.sync_language_to_open_tabs(window, cx);
            });
        });

        let sidebar = cx.new(|cx| {
            SidebarPanel::new(
                services.clone(),
                on_open_location.clone(),
                on_accounts_synced,
                on_language_changed.clone(),
                cx,
            )
        });
        let transfer_queue = cx.new(|cx| TransferQueuePanel::new(services.clone(), window, cx));

        let sidebar_for_welcome = sidebar.clone();
        let on_accounts_changed: Rc<dyn Fn(&mut Window, &mut App)> = Rc::new(move |_, cx| {
            sidebar_for_welcome.update(cx, |s, cx| s.reload_accounts(cx));
        });
        let welcome = cx.new(|cx| {
            WelcomePanel::new(
                services.clone(),
                on_accounts_changed,
                on_open_location.clone(),
                cx,
            )
        });

        dock_area.update(cx, |area, cx| {
            area.set_center(
                DockLayout::tabs().panel_view(panel_handle(welcome.clone()), cx),
                window,
                cx,
            );
            area.set_dock(
                DockPlacement::Left,
                DockLayout::tabs().panel_view(panel_handle(sidebar.clone()), cx),
                window,
                cx,
            );
            area.set_dock_size(DockPlacement::Left, px(270.), window, cx);
            area.set_dock(
                DockPlacement::Bottom,
                DockLayout::tabs().panel_view(panel_handle(transfer_queue.clone()), cx),
                window,
                cx,
            );
            area.set_dock_size(DockPlacement::Bottom, px(220.), window, cx);
        });

        let dock_sub = cx.observe(&dock_area, |this, _, cx| {
            this.schedule_session_persist(cx);
        });

        let app_icon = Arc::new(Image::from_bytes(
            ImageFormat::Png,
            include_bytes!("../assets/icon.png").to_vec(),
        ));
        let mut transfer_rx = services.transfers.subscribe();
        let initial_snaps = services.transfers.snapshots();
        let (init_active, init_paused, init_speed) = summarize_transfers(&initial_snaps);

        cx.spawn_in(window, async move |this, cx| {
            loop {
                let snaps = match transfer_rx.recv().await {
                    Ok(snaps) => snaps,
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        let ok = this
                            .update_in(cx, |this, _, cx| {
                                let cur = this.services.transfers.snapshots();
                                let (a, p, sp) = summarize_transfers(&cur);
                                if this.active_transfers != a
                                    || this.paused_transfers != p
                                    || (this.transfer_speed - sp).abs() > 1024.0
                                {
                                    this.active_transfers = a;
                                    this.paused_transfers = p;
                                    this.transfer_speed = sp;
                                    cx.notify();
                                }
                            })
                            .is_ok();
                        if !ok {
                            break;
                        }
                        continue;
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                };
                let (a, p, sp) = summarize_transfers(&snaps);
                if this
                    .update_in(cx, |this, _, cx| {
                        if this.active_transfers != a
                            || this.paused_transfers != p
                            || (this.transfer_speed - sp).abs() > 1024.0
                        {
                            this.active_transfers = a;
                            this.paused_transfers = p;
                            this.transfer_speed = sp;
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();

        let saved = services.session_snapshot();
        if saved.auto_check_updates {
            let rx = spawn_tokio(async move {
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                updater::check_for_updates(env!("CARGO_PKG_VERSION")).await
            });
            cx.spawn_in(window, async move |this, cx| {
                if let Ok(Ok(UpdateCheckResult::Available(info))) = rx.await {
                    let _ = this.update_in(cx, |this, _, cx| {
                        this.services.set_available_update(Some(info.clone()));
                        this.available_update = Some(info);
                        cx.notify();
                    });
                }
            })
            .detach();
        }

        let toast_host = cx.new(ToastHost::new);

        let mut ws = Self {
            services,
            app_icon,
            active_transfers: init_active,
            paused_transfers: init_paused,
            transfer_speed: init_speed,
            available_update: None,
            toast_host,
            dock_area,
            _dock_skin: dock_skin,
            sidebar,
            _transfer_queue: transfer_queue,
            welcome: Some(welcome),
            open_browsers: Vec::new(),
            active_browser: None,
            restoring: true,
            session_save_scheduled: false,
            _subscriptions: vec![dock_sub],
        };

        for tab in saved.tabs {
            if ws.services.find_account(&tab.account_id).is_some() {
                ws.open_location_inner(
                    tab.account_id,
                    tab.bucket,
                    tab.prefix,
                    OpenMode::NewTab,
                    false,
                    window,
                    cx,
                );
            }
        }

        if !ws.open_browsers.is_empty() {
            let target_ix = saved
                .active_tab_index
                .filter(|&ix| ix < ws.open_browsers.len())
                .unwrap_or(ws.open_browsers.len() - 1);
            let target = ws.open_browsers[target_ix].clone();
            let panel_id = PanelId::from(target.entity_id());
            ws.active_browser = Some(target);
            ws.dock_area.update(cx, |area, cx| {
                area.select_panel(panel_id, window, cx);
                cx.notify();
            });
        }

        ws.restoring = false;
        ws.schedule_session_persist(cx);
        ws
    }

    fn prune_closed(&mut self, cx: &App) {
        let area = self.dock_area.read(cx);
        self.open_browsers
            .retain(|b| area.panel(PanelId::from(b.entity_id())).is_some());
        if let Some(active) = &self.active_browser
            && area.panel(PanelId::from(active.entity_id())).is_none()
        {
            self.active_browser = None;
        }
    }

    fn current_target_browser(&self, cx: &App) -> Option<Entity<BucketBrowserPanel>> {
        if let Some(active) = &self.active_browser {
            return Some(active.clone());
        }
        if let Some(tree) = self.dock_area.read(cx).layout(DockPlacement::Center) {
            let mut active_id: Option<PanelId> = None;
            tree.root().walk(&mut |node| {
                if active_id.is_none()
                    && let PaneRef::Tabs {
                        panels, active_ix, ..
                    } = node.kind()
                {
                    active_id = panels
                        .get(active_ix)
                        .copied()
                        .or_else(|| panels.first().copied());
                }
            });
            if let Some(id) = active_id
                && let Some(found) = self
                    .open_browsers
                    .iter()
                    .find(|b| PanelId::from(b.entity_id()) == id)
            {
                return Some(found.clone());
            }
        }
        self.open_browsers.last().cloned()
    }

    pub fn sync_accounts_to_open_tabs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.prune_closed(cx);
        let mut stale_tabs = Vec::new();
        for browser in &self.open_browsers {
            let acc_id = browser.read(cx).account_id_cloned();
            if let Some(updated) = self.services.find_account(&acc_id) {
                browser.update(cx, |b, cx| b.refresh_account(updated, cx));
            } else {
                stale_tabs.push(PanelId::from(browser.entity_id()));
            }
        }
        for panel_id in stale_tabs {
            self.close_tab(panel_id, window, cx);
        }
        if let Some(welcome) = &self.welcome {
            welcome.update(cx, |_, cx| cx.notify());
        }
        self.dock_area.update(cx, |_, cx| cx.notify());
        self.schedule_session_persist(cx);
    }

    pub fn sync_language_to_open_tabs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.prune_closed(cx);
        for browser in &self.open_browsers {
            browser.update(cx, |b, cx| b.refresh_language(window, cx));
        }
        self.sidebar.update(cx, |_, cx| cx.notify());
        self._transfer_queue.update(cx, |_, cx| cx.notify());
        if let Some(welcome) = &self.welcome {
            welcome.update(cx, |_, cx| cx.notify());
        }
        self.dock_area.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    pub fn schedule_session_persist(&mut self, cx: &mut Context<Self>) {
        if self.restoring || self.session_save_scheduled {
            return;
        }
        self.session_save_scheduled = true;
        let weak = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = weak.update(cx, |this, cx| {
                this.session_save_scheduled = false;
                this.persist_session_if_changed(cx);
            });
        });
    }

    fn persist_session_if_changed(&mut self, cx: &mut Context<Self>) {
        if self.restoring {
            return;
        }
        self.prune_closed(cx);

        let mut ordered_ids: Vec<PanelId> = Vec::new();
        if let Some(tree) = self.dock_area.read(cx).layout(DockPlacement::Center) {
            tree.root().walk(&mut |node| {
                if let PaneRef::Tabs { panels, .. } = node.kind() {
                    for pid in panels {
                        if !ordered_ids.contains(pid) {
                            ordered_ids.push(*pid);
                        }
                    }
                }
            });
        }

        let mut ordered_browsers: Vec<Entity<BucketBrowserPanel>> = Vec::new();
        for pid in ordered_ids {
            if let Some(b) = self
                .open_browsers
                .iter()
                .find(|b| PanelId::from(b.entity_id()) == pid)
            {
                ordered_browsers.push(b.clone());
            }
        }
        for b in &self.open_browsers {
            let pid = PanelId::from(b.entity_id());
            if !ordered_browsers
                .iter()
                .any(|existing| PanelId::from(existing.entity_id()) == pid)
            {
                ordered_browsers.push(b.clone());
            }
        }

        let active_browser = self.current_target_browser(cx);
        let active_id = active_browser
            .as_ref()
            .map(|b| PanelId::from(b.entity_id()));
        let active_account_id = active_browser
            .as_ref()
            .map(|b| b.read(cx).account_id_cloned());
        let active_tab_index = active_id.and_then(|aid| {
            ordered_browsers
                .iter()
                .position(|b| PanelId::from(b.entity_id()) == aid)
        });

        let tabs: Vec<SavedTab> = ordered_browsers
            .iter()
            .map(|b| b.read(cx).location())
            .collect();

        self.sidebar.update(cx, |sidebar, cx| {
            sidebar.set_active_account(active_account_id, cx);
        });

        self.services.update_session(|s| {
            s.tabs = tabs;
            s.active_tab_index = active_tab_index;
        });
    }

    pub fn mark_active(&mut self, panel_id: PanelId, cx: &mut Context<Self>) {
        self.prune_closed(cx);
        if let Some(found) = self
            .open_browsers
            .iter()
            .find(|b| PanelId::from(b.entity_id()) == panel_id)
            .cloned()
        {
            self.active_browser = Some(found);
            self.schedule_session_persist(cx);
        }
    }

    pub fn open_location(
        &mut self,
        account_id: String,
        bucket: Option<String>,
        prefix: String,
        mode: OpenMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_location_inner(account_id, bucket, prefix, mode, true, window, cx);
    }

    #[allow(clippy::too_many_arguments)]
    fn open_location_inner(
        &mut self,
        account_id: String,
        bucket: Option<String>,
        prefix: String,
        mode: OpenMode,
        persist: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(account) = self.services.find_account(&account_id) else {
            return;
        };

        self.prune_closed(cx);

        if mode == OpenMode::CurrentTab
            && let Some(existing) = self.current_target_browser(cx)
        {
            existing.update(cx, |browser, cx| {
                browser.navigate_to_location(account, bucket, prefix, window, cx);
            });
            let panel_id = PanelId::from(existing.entity_id());
            self.active_browser = Some(existing);
            self.dock_area.update(cx, |area, cx| {
                area.select_panel(panel_id, window, cx);
                cx.notify();
            });
            if persist {
                self.schedule_session_persist(cx);
            }
            return;
        }

        let workspace_weak = cx.weak_entity();
        let on_open_location: Rc<
            dyn Fn(String, Option<String>, String, OpenMode, &mut Window, &mut App),
        > = Rc::new({
            let ws_weak = workspace_weak.clone();
            move |acc_id, bkt, pfx, open_mode, window, cx| {
                let _ = ws_weak.update(cx, |ws, cx| {
                    ws.open_location(acc_id, bkt, pfx, open_mode, window, cx);
                });
            }
        });
        let on_activated: Rc<dyn Fn(PanelId, &mut App)> = Rc::new({
            let ws_weak = workspace_weak.clone();
            move |panel_id, cx| {
                let _ = ws_weak.update(cx, |ws, cx| {
                    ws.mark_active(panel_id, cx);
                });
            }
        });
        let on_close_tab: Rc<dyn Fn(PanelId, &mut Window, &mut App)> = Rc::new({
            let ws_weak = workspace_weak.clone();
            move |panel_id, window, cx| {
                let _ = ws_weak.update(cx, |ws, cx| {
                    ws.close_tab(panel_id, window, cx);
                });
            }
        });
        let on_location_changed: Rc<dyn Fn(&mut App)> = Rc::new({
            let ws_weak = workspace_weak;
            move |cx| {
                let _ = ws_weak.update(cx, |ws, cx| {
                    ws.schedule_session_persist(cx);
                });
            }
        });

        let browser = cx.new(|cx| {
            BucketBrowserPanel::new(
                self.services.clone(),
                account,
                bucket,
                prefix,
                on_open_location,
                on_activated,
                on_close_tab,
                on_location_changed,
                window,
                cx,
            )
        });
        let panel_id = PanelId::from(browser.entity_id());
        let handle = panel_handle(browser.clone());
        let welcome_to_remove = self.welcome.take();

        self.dock_area.update(cx, |area, cx| {
            let split_target: Option<NodeId> = if mode == OpenMode::SplitRight {
                area.layout(DockPlacement::Center).and_then(|tree| {
                    let mut target = None;
                    tree.root().walk(&mut |node| {
                        if target.is_none() && matches!(node.kind(), PaneRef::Tabs { .. }) {
                            target = Some(node.id());
                        }
                    });
                    target
                })
            } else {
                None
            };

            area.add_panel_view(handle, DockPlacement::Center, None, window, cx);

            if let Some(target_node) = split_target {
                area.move_panel(
                    panel_id,
                    InsertTarget::Split {
                        node: target_node,
                        placement: Placement::Right,
                        size: None,
                    },
                    window,
                    cx,
                );
            }

            if let Some(welcome) = welcome_to_remove {
                let welcome_id = PanelId::from(welcome.entity_id());
                if area.panel(welcome_id).is_some() {
                    area.remove_panel(welcome, window, cx);
                }
            }
        });

        self.active_browser = Some(browser.clone());
        self.open_browsers.push(browser);
        if persist {
            self.schedule_session_persist(cx);
        }
    }

    pub fn close_tab(&mut self, panel_id: PanelId, window: &mut Window, cx: &mut Context<Self>) {
        self.prune_closed(cx);
        let Some(pos) = self
            .open_browsers
            .iter()
            .position(|b| PanelId::from(b.entity_id()) == panel_id)
        else {
            return;
        };

        let browser = self.open_browsers.remove(pos);
        if self
            .active_browser
            .as_ref()
            .is_some_and(|a| PanelId::from(a.entity_id()) == panel_id)
        {
            self.active_browser = None;
        }

        if self.open_browsers.is_empty() {
            let sidebar = self.sidebar.clone();
            let on_accounts_changed: Rc<dyn Fn(&mut Window, &mut App)> = Rc::new(move |_, cx| {
                sidebar.update(cx, |s, cx| s.reload_accounts(cx));
            });
            let ws_weak = cx.weak_entity();
            let on_open_location: Rc<
                dyn Fn(String, Option<String>, String, OpenMode, &mut Window, &mut App),
            > = Rc::new(move |acc_id, bkt, pfx, mode, window, cx| {
                let _ = ws_weak.update(cx, |ws, cx| {
                    ws.open_location(acc_id, bkt, pfx, mode, window, cx);
                });
            });
            let welcome = cx.new(|cx| {
                WelcomePanel::new(
                    self.services.clone(),
                    on_accounts_changed,
                    on_open_location,
                    cx,
                )
            });
            self.dock_area.update(cx, |area, cx| {
                area.set_center(
                    DockLayout::tabs().panel_view(panel_handle(welcome.clone()), cx),
                    window,
                    cx,
                );
            });
            self.welcome = Some(welcome);
        } else {
            self.dock_area.update(cx, |area, cx| {
                area.remove_panel(browser, window, cx);
            });
            self.active_browser = self.current_target_browser(cx);
        }
        self.schedule_session_persist(cx);
    }

    pub fn close_active_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.prune_closed(cx);
        if let Some(target) = self.current_target_browser(cx) {
            self.close_tab(PanelId::from(target.entity_id()), window, cx);
        }
    }

    pub fn open_settings(
        &self,
        initial_tab: SettingsTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let sidebar = self.sidebar.clone();
        let ws_weak_acc = cx.weak_entity();
        let on_accounts_changed: Rc<dyn Fn(&mut Window, &mut App)> = Rc::new(move |window, cx| {
            sidebar.update(cx, |s, cx| s.reload_accounts(cx));
            let _ = ws_weak_acc.update(cx, |ws, cx| {
                ws.sync_accounts_to_open_tabs(window, cx);
            });
        });

        let ws_weak_lang = cx.weak_entity();
        let on_language_changed: Rc<dyn Fn(&mut Window, &mut App)> = Rc::new(move |window, cx| {
            let _ = ws_weak_lang.update(cx, |ws, cx| {
                ws.sync_language_to_open_tabs(window, cx);
            });
        });

        open_settings_dialog(
            self.services.clone(),
            initial_tab,
            on_accounts_changed,
            on_language_changed,
            window,
            cx,
        );
    }
}

fn summarize_transfers(snaps: &[s3fast_core::TransferSnapshot]) -> (usize, usize, f64) {
    let mut active = 0usize;
    let mut paused = 0usize;
    let mut speed = 0.0f64;
    for s in snaps {
        match s.status {
            TransferStatus::Running => {
                active += 1;
                speed += s.speed_bytes_per_sec;
            }
            TransferStatus::Queued => active += 1,
            TransferStatus::Paused => paused += 1,
            _ => {}
        }
    }
    (active, paused, speed)
}

impl Render for S3Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = i18n::strings();
        let has_dialog = window.has_active_dialog(cx);
        let muted = cx.theme().muted_foreground;
        let info = cx.theme().info;
        let success = cx.theme().success;
        let warning = cx.theme().warning;

        let services_update = self.services.clone();
        let services_close = self.services.clone();
        let available_update = self.available_update.clone();

        let title_bar = TitleBar::new()
            .on_close_window(move |_, _, cx| {
                services_close.transfers.flush_persistence();
                services_close.flush_session();
                cx.quit();
            })
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .items_center()
                    .pr_2()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(img(self.app_icon.clone()).size(px(16.)))
                            .child(
                                Label::new("s3fast")
                                    .id("titlebar-brand")
                                    .text_sm()
                                    .font_semibold(),
                            )
                            .when(self.active_transfers > 0, |row| {
                                row.child(
                                    h_flex()
                                        .px_2()
                                        .py_0p5()
                                        .gap_1p5()
                                        .items_center()
                                        .rounded_full()
                                        .border_1()
                                        .border_color(info.opacity(0.4))
                                        .bg(info.opacity(0.12))
                                        .child(div().w(px(6.)).h(px(6.)).rounded_full().bg(info))
                                        .child(
                                            Label::new(format!(
                                                "{} • {}",
                                                self.active_transfers,
                                                format_speed(self.transfer_speed)
                                            ))
                                            .id("titlebar-tx-active")
                                            .text_xs()
                                            .text_color(info),
                                        ),
                                )
                            })
                            .when(
                                self.active_transfers == 0 && self.paused_transfers > 0,
                                |row| {
                                    row.child(
                                        h_flex()
                                            .px_2()
                                            .py_0p5()
                                            .gap_1p5()
                                            .items_center()
                                            .rounded_full()
                                            .border_1()
                                            .border_color(warning.opacity(0.4))
                                            .bg(warning.opacity(0.12))
                                            .child(
                                                div()
                                                    .w(px(6.))
                                                    .h(px(6.))
                                                    .rounded_full()
                                                    .bg(warning),
                                            )
                                            .child(
                                                Label::new(format!(
                                                    "{} {}",
                                                    self.paused_transfers,
                                                    s.filter_paused.to_lowercase()
                                                ))
                                                .id("titlebar-tx-paused")
                                                .text_xs()
                                                .text_color(warning),
                                            ),
                                    )
                                },
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .items_center()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .when_some(available_update, |row, upd_info| {
                                let label = format!("↑ v{}", upd_info.latest_version);
                                row.child(
                                    Button::new("titlebar-update-pill")
                                        .xsmall()
                                        .ghost()
                                        .label(label)
                                        .text_color(success)
                                        .tooltip(s.update_available_tooltip)
                                        .on_click(move |_, window, cx| {
                                            open_update_dialog(
                                                services_update.clone(),
                                                upd_info.clone(),
                                                window,
                                                cx,
                                            );
                                        }),
                                )
                            })
                            .child(
                                Button::new("titlebar-ver")
                                    .xsmall()
                                    .ghost()
                                    .label(format!("v{}", env!("CARGO_PKG_VERSION")))
                                    .text_color(muted)
                                    .tooltip(s.check_for_updates)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_settings(SettingsTab::Updates, window, cx);
                                    })),
                            ),
                    ),
            );

        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .on_action(cx.listener(|this, _: &CloseActiveTab, window, cx| {
                this.close_active_tab(window, cx);
            }))
            .child(title_bar)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .when(has_dialog, |d| d.opacity(0.45))
                    .child(self.dock_area.clone()),
            )
            .child(deferred(self.toast_host.clone()).with_priority(1_000_000))
    }
}
