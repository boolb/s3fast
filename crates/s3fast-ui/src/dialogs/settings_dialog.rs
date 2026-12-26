use std::collections::HashSet;
use std::rc::Rc;

use gpui_kit::component::StyledExt as _;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, ThemeMode, WindowExt as _,
    button::{Button, ButtonVariant, ButtonVariants as _},
    checkbox::Checkbox,
    dialog::DialogFooter,
    h_flex,
    label::Label,
    scroll::ScrollableElement as _,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use s3fast_core::{
    AccountConfig, AppConfig, Language, TransferSettings, UpdateCheckResult, UpdateInfo,
    aws_import, next_auto_color, updater,
};

use crate::app_state::{AppServices, apply_language_change, apply_theme_mode, parse_hex_color};
use crate::dialogs::account_dialog::AccountFormView;
use crate::dialogs::update_dialog::open_update_dialog;
use crate::i18n;
use crate::runtime::spawn_tokio;
use crate::toast;
use crate::tray;

enum UpdateCheckUi {
    Idle,
    Checking,
    UpToDate(String),
    Available(Box<UpdateInfo>),
    Failed(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    General,
    Accounts,
    Updates,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ImportSource {
    AwsCli,
    Rclone,
    WinScp,
    AwsCsv,
}

enum AccountsSubView {
    List {
        pending_delete_id: Option<String>,
    },
    Form {
        is_editing: bool,
        form: Entity<AccountFormView>,
    },
    Import {
        source: ImportSource,
        scanned: bool,
        profiles: Vec<AccountConfig>,
        selected_indices: HashSet<usize>,
        existing_names: HashSet<String>,
    },
}

fn open_config_directory() {
    let Ok(dir) = AppConfig::app_data_dir() else {
        return;
    };
    let _ = std::fs::create_dir_all(&dir);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        let mut cmd = std::process::Command::new("explorer.exe");
        cmd.creation_flags(CREATE_NO_WINDOW);
        cmd.arg(&dir);
        let _ = cmd.spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(&dir).spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = std::process::Command::new("xdg-open").arg(&dir).spawn();
    }
}

struct SettingsDialogView {
    services: AppServices,
    active_tab: SettingsTab,
    accounts: Vec<AccountConfig>,
    transfer_settings: TransferSettings,
    update_check: UpdateCheckUi,
    accounts_view: AccountsSubView,
    on_accounts_changed: Rc<dyn Fn(&mut Window, &mut App)>,
    on_language_changed: Rc<dyn Fn(&mut Window, &mut App)>,
}

impl SettingsDialogView {
    fn new(
        services: AppServices,
        initial_tab: SettingsTab,
        on_accounts_changed: Rc<dyn Fn(&mut Window, &mut App)>,
        on_language_changed: Rc<dyn Fn(&mut Window, &mut App)>,
    ) -> Self {
        let accounts = services.accounts();
        let transfer_settings = services.transfer_settings();
        let update_check = match services.available_update() {
            Some(info) => UpdateCheckUi::Available(Box::new(info)),
            None => UpdateCheckUi::Idle,
        };
        Self {
            services,
            active_tab: initial_tab,
            accounts,
            transfer_settings,
            update_check,
            accounts_view: AccountsSubView::List {
                pending_delete_id: None,
            },
            on_accounts_changed,
            on_language_changed,
        }
    }

    fn reload_accounts(&mut self, cx: &mut Context<Self>) {
        self.accounts = self.services.accounts();
        cx.notify();
    }

    fn run_update_check(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.update_check, UpdateCheckUi::Checking) {
            return;
        }
        self.update_check = UpdateCheckUi::Checking;
        cx.notify();

        let rx =
            spawn_tokio(async move { updater::check_for_updates(env!("CARGO_PKG_VERSION")).await });

        cx.spawn_in(window, async move |this, cx| {
            let Ok(res) = rx.await else {
                return;
            };
            let _ = this.update_in(cx, |this, _, cx| {
                this.update_check = match res {
                    Ok(UpdateCheckResult::UpToDate { latest_version, .. }) => {
                        this.services.set_available_update(None);
                        UpdateCheckUi::UpToDate(latest_version)
                    }
                    Ok(UpdateCheckResult::Available(info)) => {
                        this.services.set_available_update(Some(info.clone()));
                        UpdateCheckUi::Available(Box::new(info))
                    }
                    Err(err) => UpdateCheckUi::Failed(err.to_string()),
                };
                cx.notify();
            });
        })
        .detach();
    }

    fn open_account_form(
        &mut self,
        existing: Option<AccountConfig>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_editing = existing.is_some();
        let default_color = existing.is_none().then(|| next_auto_color(&self.accounts));
        let form = cx.new(|cx| AccountFormView::new(existing.as_ref(), default_color, window, cx));
        let name_focus = form.read(cx).name_focus_handle(cx);
        name_focus.focus(window, cx);
        self.accounts_view = AccountsSubView::Form { is_editing, form };
        cx.notify();
    }

    fn open_duplicate_account_form(
        &mut self,
        source: &AccountConfig,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let s = i18n::strings();
        let mut copy = source.clone();
        copy.name = format!("{} ({})", source.name, s.account_copy_suffix);
        copy.color = Some(next_auto_color(&self.accounts));
        let form = cx.new(|cx| AccountFormView::from_template(Some(&copy), None, None, window, cx));
        let name_focus = form.read(cx).name_focus_handle(cx);
        name_focus.focus(window, cx);
        self.accounts_view = AccountsSubView::Form {
            is_editing: false,
            form,
        };
        cx.notify();
    }

    fn submit_account_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let AccountsSubView::Form { form, .. } = &self.accounts_view else {
            return;
        };
        let form = form.clone();
        let s = i18n::strings();
        let built = form.read(cx).build_account(cx);
        match built {
            Ok(account) => match self.services.upsert_account(account) {
                Ok(()) => {
                    toast::success(s.account_saved_notice, window, cx);
                    self.accounts_view = AccountsSubView::List {
                        pending_delete_id: None,
                    };
                    self.reload_accounts(cx);
                    (self.on_accounts_changed)(window, cx);
                }
                Err(err) => {
                    form.update(cx, |f, cx| {
                        f.set_error(format!("{}: {err}", s.failed_to_save), cx);
                    });
                }
            },
            Err(msg) => {
                form.update(cx, |f, cx| f.set_error(msg, cx));
            }
        }
    }

    fn open_import_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.scan_import_source(ImportSource::AwsCli, window, cx);
    }

    fn populate_import_results(
        &mut self,
        source: ImportSource,
        discovered: Vec<AccountConfig>,
        cx: &mut Context<Self>,
    ) {
        let existing_names: HashSet<String> = self
            .services
            .accounts()
            .into_iter()
            .map(|a| a.name)
            .collect();
        let selected_indices: HashSet<usize> = discovered
            .iter()
            .enumerate()
            .filter_map(|(ix, acc)| (!existing_names.contains(&acc.name)).then_some(ix))
            .collect();

        self.accounts_view = AccountsSubView::Import {
            source,
            scanned: true,
            profiles: discovered,
            selected_indices,
            existing_names,
        };
        cx.notify();
    }

    fn scan_import_source(
        &mut self,
        source: ImportSource,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let s = i18n::strings();
        let result = match source {
            ImportSource::AwsCli => aws_import::discover_aws_profiles(),
            ImportSource::Rclone => aws_import::discover_rclone_profiles(),
            ImportSource::WinScp => aws_import::discover_winscp_profiles(),
            ImportSource::AwsCsv => {
                self.accounts_view = AccountsSubView::Import {
                    source,
                    scanned: false,
                    profiles: Vec::new(),
                    selected_indices: HashSet::new(),
                    existing_names: HashSet::new(),
                };
                cx.notify();
                self.pick_import_file(ImportSource::AwsCsv, window, cx);
                return;
            }
        };

        match result {
            Ok(list) => self.populate_import_results(source, list, cx),
            Err(err) => {
                toast::error(format!("{}: {err}", s.failed_to_read_aws), window, cx);
                self.populate_import_results(source, Vec::new(), cx);
            }
        }
    }

    fn pick_import_file(
        &mut self,
        source: ImportSource,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rx = spawn_tokio(async move {
            let mut dialog = rfd::AsyncFileDialog::new();
            dialog = match source {
                ImportSource::AwsCsv => dialog.add_filter("AWS IAM CSV", &["csv"]),
                ImportSource::Rclone => dialog.add_filter("rclone config", &["conf", "ini", "txt"]),
                ImportSource::WinScp => dialog.add_filter("WinSCP INI", &["ini"]),
                ImportSource::AwsCli => dialog,
            };
            let handle = dialog.pick_file().await?;
            let path = handle.path().to_path_buf();
            let parsed = match source {
                ImportSource::AwsCsv => aws_import::import_aws_iam_csv(&path),
                ImportSource::Rclone => aws_import::import_rclone_config(&path),
                ImportSource::WinScp => aws_import::import_winscp_ini(&path),
                ImportSource::AwsCli => aws_import::discover_aws_profiles(),
            };
            Some(parsed)
        });

        cx.spawn_in(window, async move |this, cx| {
            let Ok(Some(res)) = rx.await else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| match res {
                Ok(list) => this.populate_import_results(source, list, cx),
                Err(err) => {
                    toast::error(
                        format!("{}: {err}", i18n::strings().failed_to_read_aws),
                        window,
                        cx,
                    );
                }
            });
        })
        .detach();
    }

    fn submit_aws_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let s = i18n::strings();
        let to_import: Vec<AccountConfig> = match &self.accounts_view {
            AccountsSubView::Import {
                profiles,
                selected_indices,
                ..
            } => profiles
                .iter()
                .enumerate()
                .filter(|(ix, _)| selected_indices.contains(ix))
                .map(|(_, acc)| acc.clone())
                .collect(),
            _ => return,
        };

        if to_import.is_empty() {
            toast::warning(s.settings_select_at_least_one, window, cx);
            return;
        }

        let mut current_accounts = self.services.accounts();
        let mut imported = 0usize;
        for mut acc in to_import {
            if acc.color.is_none() {
                acc.color = Some(next_auto_color(&current_accounts));
            }
            if let Err(err) = self.services.upsert_account(acc.clone()) {
                toast::error(
                    format!("{} {}: {err}", s.failed_to_import_profile, acc.name),
                    window,
                    cx,
                );
                return;
            }
            current_accounts.push(acc);
            imported += 1;
        }

        toast::success(s.profiles_imported(imported), window, cx);
        self.accounts_view = AccountsSubView::List {
            pending_delete_id: None,
        };
        self.reload_accounts(cx);
        (self.on_accounts_changed)(window, cx);
    }

    fn remove_account_confirmed(
        &mut self,
        account_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let s = i18n::strings();
        match self.services.remove_account(&account_id) {
            Ok(_) => {
                self.accounts_view = AccountsSubView::List {
                    pending_delete_id: None,
                };
                self.reload_accounts(cx);
                (self.on_accounts_changed)(window, cx);
                toast::info(s.account_removed, window, cx);
            }
            Err(err) => {
                toast::error(format!("{}: {err}", s.failed_to_remove_account), window, cx);
            }
        }
    }

    fn save_transfer_settings(
        &mut self,
        mutate: impl FnOnce(&mut TransferSettings),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut next = self.transfer_settings.clone();
        mutate(&mut next);
        match self.services.update_transfer_settings(next.clone()) {
            Ok(()) => {
                self.transfer_settings = next;
                cx.notify();
            }
            Err(err) => {
                let s = i18n::strings();
                toast::error(format!("{}: {err}", s.failed_to_save), window, cx);
            }
        }
    }

    fn render_general_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let s = i18n::strings();
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let secondary = cx.theme().secondary;
        let is_dark = cx.theme().mode.is_dark();
        let current_lang = i18n::current_language();
        let sess_snap = self.services.session_snapshot();
        let minimize_to_tray = sess_snap.minimize_to_tray;
        let tray_supported = tray::is_tray_supported();
        let keyring_ok = s3fast_core::secrets::is_keyring_available();
        let success = cx.theme().success;
        let danger = cx.theme().danger;
        let ts = self.transfer_settings.clone();
        let chunk_mb = (ts.chunk_size_bytes / (1024 * 1024)).max(1);

        let services_dark = self.services.clone();
        let services_light = self.services.clone();
        let services_tray = self.services.clone();

        v_flex()
            .flex_1()
            .overflow_y_scrollbar()
            .pr_1()
            .gap_3()
            .child(
                h_flex()
                    .w_full()
                    .items_stretch()
                    .gap_3()
                    .child(
                        // Appearance card
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .p_3()
                            .gap_2p5()
                            .rounded_md()
                            .border_1()
                            .border_color(border)
                            .bg(secondary.opacity(0.45))
                            .child(
                                v_flex()
                                    .gap_0p5()
                                    .child(
                                        Label::new(s.settings_appearance)
                                            .id("set-app-title")
                                            .text_sm()
                                            .font_semibold(),
                                    )
                                    .child(
                                        Label::new(s.settings_appearance_desc)
                                            .id("set-app-desc")
                                            .text_xs()
                                            .text_color(muted),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .gap_2()
                                    .child(
                                        Button::new("set-theme-dark")
                                            .small()
                                            .with_variant(if is_dark {
                                                ButtonVariant::Primary
                                            } else {
                                                ButtonVariant::Secondary
                                            })
                                            .icon(IconName::Moon)
                                            .label(s.theme_dark)
                                            .on_click(move |_, window, cx| {
                                                apply_theme_mode(ThemeMode::Dark, Some(window), cx);
                                                services_dark
                                                    .update_session(|sess| sess.dark_mode = true);
                                            }),
                                    )
                                    .child(
                                        Button::new("set-theme-light")
                                            .small()
                                            .with_variant(if !is_dark {
                                                ButtonVariant::Primary
                                            } else {
                                                ButtonVariant::Secondary
                                            })
                                            .icon(IconName::Sun)
                                            .label(s.theme_light)
                                            .on_click(move |_, window, cx| {
                                                apply_theme_mode(
                                                    ThemeMode::Light,
                                                    Some(window),
                                                    cx,
                                                );
                                                services_light
                                                    .update_session(|sess| sess.dark_mode = false);
                                            }),
                                    ),
                            ),
                    )
                    .child(
                        // Language card
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .p_3()
                            .gap_2p5()
                            .rounded_md()
                            .border_1()
                            .border_color(border)
                            .bg(secondary.opacity(0.45))
                            .child(
                                v_flex()
                                    .gap_0p5()
                                    .child(
                                        Label::new(s.language)
                                            .id("set-lang-title")
                                            .text_sm()
                                            .font_semibold(),
                                    )
                                    .child(
                                        Label::new(s.settings_language_desc)
                                            .id("set-lang-desc")
                                            .text_xs()
                                            .text_color(muted),
                                    ),
                            )
                            .child(h_flex().gap_2().flex_wrap().children(
                                Language::ALL.into_iter().enumerate().map(|(ix, lang)| {
                                    let selected = lang == current_lang;
                                    let services_cb = self.services.clone();
                                    let on_lang_cb = self.on_language_changed.clone();
                                    Button::new(("set-lang-btn", ix))
                                        .small()
                                        .with_variant(if selected {
                                            ButtonVariant::Primary
                                        } else {
                                            ButtonVariant::Secondary
                                        })
                                        .label(lang.label())
                                        .on_click(move |_, window, cx| {
                                            apply_language_change(
                                                lang,
                                                &services_cb,
                                                &on_lang_cb,
                                                window,
                                                cx,
                                            );
                                        })
                                }),
                            )),
                    ),
            )
            .child(
                // Transfers & Performance card
                v_flex()
                    .p_3()
                    .gap_3()
                    .rounded_md()
                    .border_1()
                    .border_color(border)
                    .bg(secondary.opacity(0.45))
                    .child(
                        Label::new(s.settings_transfers)
                            .id("set-tx-title")
                            .text_sm()
                            .font_semibold(),
                    )
                    .child(
                        // Max concurrent transfers
                        h_flex()
                            .justify_between()
                            .items_center()
                            .gap_2()
                            .child(
                                Label::new(s.settings_max_concurrent_transfers)
                                    .id("set-tx-jobs-lbl")
                                    .text_xs(),
                            )
                            .child(h_flex().gap_1().children(
                                [1usize, 2, 4, 6, 8].into_iter().map(|val| {
                                    let selected = ts.max_concurrent_transfers == val;
                                    Button::new(("set-tx-jobs", val))
                                        .xsmall()
                                        .with_variant(if selected {
                                            ButtonVariant::Primary
                                        } else {
                                            ButtonVariant::Secondary
                                        })
                                        .label(val.to_string())
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.save_transfer_settings(
                                                |cfg| cfg.max_concurrent_transfers = val,
                                                window,
                                                cx,
                                            );
                                        }))
                                }),
                            )),
                    )
                    .child(
                        // Max concurrent parts
                        h_flex()
                            .justify_between()
                            .items_center()
                            .gap_2()
                            .child(
                                Label::new(s.settings_max_concurrent_parts)
                                    .id("set-tx-parts-lbl")
                                    .text_xs(),
                            )
                            .child(
                                h_flex()
                                    .gap_1()
                                    .children([4usize, 8, 12, 16].into_iter().map(|val| {
                                        let selected = ts.max_concurrent_parts == val;
                                        Button::new(("set-tx-parts", val))
                                            .xsmall()
                                            .with_variant(if selected {
                                                ButtonVariant::Primary
                                            } else {
                                                ButtonVariant::Secondary
                                            })
                                            .label(val.to_string())
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.save_transfer_settings(
                                                    |cfg| cfg.max_concurrent_parts = val,
                                                    window,
                                                    cx,
                                                );
                                            }))
                                    })),
                            ),
                    )
                    .child(
                        // Multipart chunk size
                        h_flex()
                            .justify_between()
                            .items_center()
                            .gap_2()
                            .child(
                                Label::new(s.settings_chunk_size)
                                    .id("set-tx-chunk-lbl")
                                    .text_xs(),
                            )
                            .child(
                                h_flex()
                                    .gap_1()
                                    .children([8u64, 16, 32, 64].into_iter().map(|mb| {
                                        let selected = chunk_mb == mb;
                                        Button::new(("set-tx-chunk", mb as usize))
                                            .xsmall()
                                            .with_variant(if selected {
                                                ButtonVariant::Primary
                                            } else {
                                                ButtonVariant::Secondary
                                            })
                                            .label(format!("{mb} MB"))
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.save_transfer_settings(
                                                    |cfg| cfg.chunk_size_bytes = mb * 1024 * 1024,
                                                    window,
                                                    cx,
                                                );
                                            }))
                                    })),
                            ),
                    )
                    .child(
                        // Max retries
                        h_flex()
                            .justify_between()
                            .items_center()
                            .gap_2()
                            .child(
                                Label::new(s.settings_max_retries)
                                    .id("set-tx-retries-lbl")
                                    .text_xs(),
                            )
                            .child(
                                h_flex()
                                    .gap_1()
                                    .children([1usize, 3, 5, 10].into_iter().map(|val| {
                                        let selected = ts.max_retries == val;
                                        Button::new(("set-tx-retries", val))
                                            .xsmall()
                                            .with_variant(if selected {
                                                ButtonVariant::Primary
                                            } else {
                                                ButtonVariant::Secondary
                                            })
                                            .label(val.to_string())
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.save_transfer_settings(
                                                    |cfg| cfg.max_retries = val,
                                                    window,
                                                    cx,
                                                );
                                            }))
                                    })),
                            ),
                    )
                    .child(
                        Label::new(s.settings_transfers_hint)
                            .id("set-tx-hint")
                            .text_xs()
                            .text_color(muted),
                    ),
            )
            .child(
                // Behavior & Security card
                v_flex()
                    .w_full()
                    .p_3()
                    .gap_2p5()
                    .rounded_md()
                    .border_1()
                    .border_color(border)
                    .bg(secondary.opacity(0.45))
                    .child(
                        Label::new(s.settings_behavior)
                            .id("set-beh-title")
                            .text_sm()
                            .font_semibold(),
                    )
                    .when(tray_supported, |card| {
                        let services_tray = services_tray.clone();
                        card.child(
                            v_flex()
                                .gap_0p5()
                                .child(
                                    Checkbox::new("set-minimize-tray")
                                        .label(s.settings_minimize_to_tray)
                                        .checked(minimize_to_tray)
                                        .on_change(move |checked: &bool, _, cx| {
                                            let val = *checked;
                                            services_tray
                                                .update_session(|sess| sess.minimize_to_tray = val);
                                            cx.refresh_windows();
                                        }),
                                )
                                .child(
                                    Label::new(s.settings_minimize_to_tray_desc)
                                        .id("set-tray-desc")
                                        .text_xs()
                                        .text_color(muted),
                                ),
                        )
                    })
                    .child(
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .child(
                                Icon::new(if keyring_ok {
                                    IconName::Check
                                } else {
                                    IconName::TriangleAlert
                                })
                                .size_3p5()
                                .text_color(if keyring_ok { success } else { danger }),
                            )
                            .child(
                                Label::new(if keyring_ok {
                                    s.settings_keyring_active
                                } else {
                                    s.settings_keyring_unavailable
                                })
                                .id("set-keyring-status")
                                .text_xs()
                                .text_color(if keyring_ok { muted } else { danger }),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_updates_tab(&self, cx: &mut Context<Self>) -> AnyElement {
        let s = i18n::strings();
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let secondary = cx.theme().secondary;
        let success = cx.theme().success;
        let danger = cx.theme().danger;
        let auto_check_updates = self.services.session_snapshot().auto_check_updates;
        let is_checking_updates = matches!(self.update_check, UpdateCheckUi::Checking);
        let services_auto_upd = self.services.clone();
        let services_open_upd = self.services.clone();

        v_flex()
            .flex_1()
            .overflow_y_scrollbar()
            .pr_1()
            .gap_3()
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .gap_2()
                    .child(
                        v_flex()
                            .gap_0p5()
                            .child(
                                Label::new(s.updates_section)
                                    .id("set-upd-header")
                                    .text_sm()
                                    .font_semibold(),
                            )
                            .child(
                                Label::new(s.settings_updates_desc)
                                    .id("set-upd-desc")
                                    .text_xs()
                                    .text_color(muted),
                            ),
                    )
                    .child(
                        Button::new("set-upd-check")
                            .small()
                            .primary()
                            .disabled(is_checking_updates)
                            .icon(if is_checking_updates {
                                IconName::LoaderCircle
                            } else {
                                IconName::RefreshCw
                            })
                            .label(if is_checking_updates {
                                s.checking_for_updates
                            } else {
                                s.check_for_updates
                            })
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.run_update_check(window, cx);
                            })),
                    ),
            )
            .child(
                v_flex()
                    .w_full()
                    .p_3()
                    .gap_3()
                    .rounded_md()
                    .border_1()
                    .border_color(border)
                    .bg(secondary.opacity(0.45))
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .child(
                                Label::new(s.update_current_version(env!("CARGO_PKG_VERSION")))
                                    .id("set-upd-ver")
                                    .text_sm()
                                    .font_semibold(),
                            )
                            .child(
                                Label::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                                    .id("set-upd-ver-badge")
                                    .text_xs()
                                    .text_color(muted),
                            ),
                    )
                    .child(
                        Checkbox::new("set-auto-updates")
                            .label(s.auto_check_updates)
                            .checked(auto_check_updates)
                            .on_change(move |checked: &bool, _, cx| {
                                let val = *checked;
                                services_auto_upd
                                    .update_session(|sess| sess.auto_check_updates = val);
                                cx.refresh_windows();
                            }),
                    )
                    .child(match &self.update_check {
                        UpdateCheckUi::Idle | UpdateCheckUi::Checking => div().into_any_element(),
                        UpdateCheckUi::UpToDate(ver) => h_flex()
                            .px_3()
                            .py_2()
                            .gap_2()
                            .items_center()
                            .rounded_md()
                            .border_1()
                            .border_color(success.opacity(0.35))
                            .bg(success.opacity(0.08))
                            .child(Icon::new(IconName::Check).size_4().text_color(success))
                            .child(
                                Label::new(s.update_up_to_date(ver))
                                    .id("set-upd-uptodate")
                                    .text_xs()
                                    .text_color(success),
                            )
                            .into_any_element(),
                        UpdateCheckUi::Available(info) => {
                            let info_open = (**info).clone();
                            let services_open = services_open_upd.clone();
                            let notes = info.release_notes.trim().to_string();
                            v_flex()
                                .p_3()
                                .gap_2p5()
                                .rounded_md()
                                .border_1()
                                .border_color(success.opacity(0.45))
                                .bg(success.opacity(0.08))
                                .child(
                                    h_flex()
                                        .justify_between()
                                        .items_center()
                                        .gap_2()
                                        .child(
                                            Label::new(s.update_available_summary(
                                                &info.current_version,
                                                &info.latest_version,
                                            ))
                                            .id("set-upd-avail")
                                            .text_sm()
                                            .font_semibold()
                                            .text_color(success),
                                        )
                                        .child(
                                            Button::new("set-upd-view")
                                                .small()
                                                .primary()
                                                .icon(IconName::ArrowDown)
                                                .label(s.update_view_btn)
                                                .on_click(move |_, window, cx| {
                                                    let info_cb = info_open.clone();
                                                    let services_cb = services_open.clone();
                                                    window.close_dialog(cx);
                                                    window.defer(cx, move |window, cx| {
                                                        open_update_dialog(
                                                            services_cb,
                                                            info_cb,
                                                            window,
                                                            cx,
                                                        );
                                                    });
                                                }),
                                        ),
                                )
                                .when(!notes.is_empty(), |card| {
                                    card.child(
                                        v_flex()
                                            .gap_1()
                                            .child(
                                                Label::new(s.update_release_notes)
                                                    .id("set-upd-notes-lbl")
                                                    .text_xs()
                                                    .text_color(muted),
                                            )
                                            .child(
                                                div()
                                                    .p_2p5()
                                                    .max_h(px(220.))
                                                    .overflow_y_scrollbar()
                                                    .rounded_sm()
                                                    .border_1()
                                                    .border_color(border)
                                                    .text_xs()
                                                    .child(notes),
                                            ),
                                    )
                                })
                                .into_any_element()
                        }
                        UpdateCheckUi::Failed(err) => h_flex()
                            .px_3()
                            .py_2()
                            .gap_2()
                            .items_center()
                            .rounded_md()
                            .border_1()
                            .border_color(danger.opacity(0.4))
                            .bg(danger.opacity(0.08))
                            .child(
                                Icon::new(IconName::TriangleAlert)
                                    .size_4()
                                    .flex_shrink_0()
                                    .text_color(danger),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_xs()
                                    .text_color(danger)
                                    .child(err.clone()),
                            )
                            .into_any_element(),
                    }),
            )
            .into_any_element()
    }

    fn render_accounts_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let s = i18n::strings();
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let secondary = cx.theme().secondary;
        let primary = cx.theme().primary;
        let danger = cx.theme().danger;

        match &self.accounts_view {
            AccountsSubView::List { pending_delete_id } => {
                let pending_delete_id = pending_delete_id.clone();
                let accounts = self.accounts.clone();

                v_flex()
                    .flex_1()
                    .overflow_hidden()
                    .gap_3()
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .gap_2()
                            .child(
                                v_flex()
                                    .gap_0p5()
                                    .child(
                                        Label::new(s.sidebar_title)
                                            .id("set-acc-heading")
                                            .text_sm()
                                            .font_semibold(),
                                    )
                                    .child(
                                        Label::new(s.settings_accounts_desc)
                                            .id("set-acc-desc")
                                            .text_xs()
                                            .text_color(muted),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .gap_1p5()
                                    .flex_shrink_0()
                                    .child(
                                        Button::new("set-acc-import")
                                            .small()
                                            .secondary()
                                            .icon(IconName::Globe)
                                            .label(s.import_accounts_btn)
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.open_import_view(window, cx);
                                            })),
                                    )
                                    .child(
                                        Button::new("set-acc-add")
                                            .small()
                                            .primary()
                                            .icon(IconName::Plus)
                                            .label(s.add_account)
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.open_account_form(None, window, cx);
                                            })),
                                    ),
                            ),
                    )
                    .child(if accounts.is_empty() {
                        v_flex()
                            .flex_1()
                            .items_center()
                            .justify_center()
                            .gap_3()
                            .rounded_md()
                            .border_1()
                            .border_color(border)
                            .child(Icon::new(IconName::HardDrive).size_8().text_color(muted))
                            .child(
                                Label::new(s.no_accounts_configured)
                                    .id("set-acc-empty")
                                    .text_sm()
                                    .text_color(muted),
                            )
                            .into_any_element()
                    } else {
                        v_flex()
                            .flex_1()
                            .overflow_y_scrollbar()
                            .pr_1()
                            .gap_1p5()
                            .children(accounts.into_iter().enumerate().map(|(ix, acc)| {
                                let is_confirming =
                                    pending_delete_id.as_deref() == Some(acc.id.as_str());
                                let accent = parse_hex_color(acc.color.as_deref());
                                let acc_for_edit = acc.clone();
                                let acc_for_dup = acc.clone();
                                let acc_id_ask = acc.id.clone();
                                let acc_id_del = acc.id.clone();
                                let acc_name_del = acc.name.clone();
                                let endpoint_label =
                                    acc.endpoint_url.as_deref().unwrap_or(s.aws_default);

                                h_flex()
                                    .id(("set-acc-row", ix))
                                    .w_full()
                                    .justify_between()
                                    .items_center()
                                    .gap_2()
                                    .pl_2()
                                    .pr_3()
                                    .py_2()
                                    .rounded_md()
                                    .border_1()
                                    .border_color(if is_confirming {
                                        danger
                                    } else {
                                        accent.map(|c| c.opacity(0.45)).unwrap_or(border)
                                    })
                                    .when_some(accent, |row, c| row.bg(c.opacity(0.08)))
                                    .when(accent.is_none(), |row| row.bg(secondary.opacity(0.45)))
                                    .child(
                                        h_flex()
                                            .flex_1()
                                            .min_w_0()
                                            .gap_2()
                                            .items_center()
                                            .overflow_hidden()
                                            .child(
                                                div()
                                                    .w(px(3.))
                                                    .h(px(28.))
                                                    .rounded_full()
                                                    .flex_shrink_0()
                                                    .bg(if is_confirming {
                                                        danger
                                                    } else {
                                                        accent.unwrap_or(Hsla::transparent_black())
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
                                                    .min_w_0()
                                                    .overflow_hidden()
                                                    .child(
                                                        Label::new(acc.name)
                                                            .id(("set-acc-name", ix))
                                                            .text_sm()
                                                            .font_semibold(),
                                                    )
                                                    .child(
                                                        Label::new(format!(
                                                            "{} • {} • {}",
                                                            acc.provider.label(),
                                                            acc.region,
                                                            endpoint_label
                                                        ))
                                                        .id(("set-acc-meta", ix))
                                                        .text_xs()
                                                        .text_color(muted),
                                                    ),
                                            ),
                                    )
                                    .child(if is_confirming {
                                        h_flex()
                                            .gap_1p5()
                                            .items_center()
                                            .flex_shrink_0()
                                            .child(
                                                Label::new(
                                                    s.settings_confirm_remove_inline(&acc_name_del),
                                                )
                                                .id(("set-acc-confirm-lbl", ix))
                                                .text_xs()
                                                .text_color(danger),
                                            )
                                            .child(
                                                Button::new(("set-acc-del-cancel", ix))
                                                    .xsmall()
                                                    .secondary()
                                                    .label(s.cancel)
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.accounts_view =
                                                            AccountsSubView::List {
                                                                pending_delete_id: None,
                                                            };
                                                        cx.notify();
                                                    })),
                                            )
                                            .child(
                                                Button::new(("set-acc-del-ok", ix))
                                                    .xsmall()
                                                    .danger()
                                                    .label(s.remove)
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.remove_account_confirmed(
                                                                acc_id_del.clone(),
                                                                window,
                                                                cx,
                                                            );
                                                        },
                                                    )),
                                            )
                                            .into_any_element()
                                    } else {
                                        h_flex()
                                            .gap_1()
                                            .flex_shrink_0()
                                            .child(
                                                Button::new(("set-acc-dup", ix))
                                                    .xsmall()
                                                    .ghost()
                                                    .icon(IconName::Copy)
                                                    .tooltip(s.duplicate_account_tooltip)
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.open_duplicate_account_form(
                                                                &acc_for_dup,
                                                                window,
                                                                cx,
                                                            );
                                                        },
                                                    )),
                                            )
                                            .child(
                                                Button::new(("set-acc-edit", ix))
                                                    .xsmall()
                                                    .secondary()
                                                    .icon(IconName::Settings)
                                                    .tooltip(s.edit_account_tooltip)
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.open_account_form(
                                                                Some(acc_for_edit.clone()),
                                                                window,
                                                                cx,
                                                            );
                                                        },
                                                    )),
                                            )
                                            .child(
                                                Button::new(("set-acc-del", ix))
                                                    .xsmall()
                                                    .ghost()
                                                    .icon(IconName::Delete)
                                                    .tooltip(s.remove_account_tooltip)
                                                    .on_click(cx.listener(
                                                        move |this, _, _, cx| {
                                                            this.accounts_view =
                                                                AccountsSubView::List {
                                                                    pending_delete_id: Some(
                                                                        acc_id_ask.clone(),
                                                                    ),
                                                                };
                                                            cx.notify();
                                                        },
                                                    )),
                                            )
                                            .into_any_element()
                                    })
                            }))
                            .into_any_element()
                    })
                    .into_any_element()
            }
            AccountsSubView::Form { is_editing, form } => {
                let heading = if *is_editing {
                    s.edit_s3_account
                } else {
                    s.new_s3_account
                };
                let form = form.clone();

                v_flex()
                    .flex_1()
                    .overflow_hidden()
                    .gap_3()
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .pb_2()
                            .border_b_1()
                            .border_color(border)
                            .child(
                                Label::new(heading)
                                    .id("set-form-heading")
                                    .text_sm()
                                    .font_semibold(),
                            )
                            .child(
                                Button::new("set-form-back")
                                    .small()
                                    .ghost()
                                    .label(format!("← {}", s.settings_back_to_accounts))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.accounts_view = AccountsSubView::List {
                                            pending_delete_id: None,
                                        };
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(v_flex().flex_1().overflow_y_scrollbar().pr_1().child(form))
                    .child(
                        h_flex()
                            .justify_end()
                            .gap_2()
                            .pt_2()
                            .border_t_1()
                            .border_color(border)
                            .child(
                                Button::new("set-form-cancel")
                                    .small()
                                    .secondary()
                                    .label(s.cancel)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.accounts_view = AccountsSubView::List {
                                            pending_delete_id: None,
                                        };
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("set-form-save")
                                    .small()
                                    .primary()
                                    .label(s.save)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.submit_account_form(window, cx);
                                    })),
                            ),
                    )
                    .into_any_element()
            }
            AccountsSubView::Import {
                source,
                scanned,
                profiles,
                selected_indices,
                existing_names,
            } => {
                let active_source = *source;
                let was_scanned = *scanned;
                let profiles = profiles.clone();
                let selected_indices = selected_indices.clone();
                let existing_names = existing_names.clone();
                let selected_count = selected_indices.len();
                let can_pick_file = active_source != ImportSource::AwsCli;

                let sources = [
                    (ImportSource::AwsCli, s.import_source_aws),
                    (ImportSource::Rclone, s.import_source_rclone),
                    (ImportSource::WinScp, s.import_source_winscp),
                    (ImportSource::AwsCsv, s.import_source_csv),
                ];

                v_flex()
                    .flex_1()
                    .overflow_hidden()
                    .gap_3()
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .pb_2()
                            .border_b_1()
                            .border_color(border)
                            .child(
                                v_flex()
                                    .gap_0p5()
                                    .child(
                                        Label::new(s.import_accounts_title)
                                            .id("set-imp-heading")
                                            .text_sm()
                                            .font_semibold(),
                                    )
                                    .child(
                                        Label::new(if !profiles.is_empty() {
                                            s.profiles_found(profiles.len())
                                        } else if was_scanned {
                                            s.import_none_found_source.to_string()
                                        } else {
                                            s.import_pick_source_hint.to_string()
                                        })
                                        .id("set-imp-sub")
                                        .text_xs()
                                        .text_color(muted),
                                    ),
                            )
                            .child(
                                Button::new("set-imp-back")
                                    .small()
                                    .ghost()
                                    .label(format!("← {}", s.settings_back_to_accounts))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.accounts_view = AccountsSubView::List {
                                            pending_delete_id: None,
                                        };
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .flex_wrap()
                            .gap_2()
                            .child(h_flex().gap_1p5().flex_wrap().children(
                                sources.into_iter().enumerate().map(|(ix, (src, label))| {
                                    let active = active_source == src;
                                    Button::new(("set-imp-src", ix))
                                        .small()
                                        .with_variant(if active {
                                            ButtonVariant::Primary
                                        } else {
                                            ButtonVariant::Secondary
                                        })
                                        .label(label)
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.scan_import_source(src, window, cx);
                                        }))
                                }),
                            ))
                            .when(can_pick_file, |bar| {
                                bar.child(
                                    Button::new("set-imp-pick-file")
                                        .small()
                                        .secondary()
                                        .icon(IconName::FolderOpen)
                                        .label(s.import_choose_file)
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.pick_import_file(active_source, window, cx);
                                        })),
                                )
                            }),
                    )
                    .child(if profiles.is_empty() {
                        v_flex()
                            .flex_1()
                            .items_center()
                            .justify_center()
                            .gap_2p5()
                            .rounded_md()
                            .border_1()
                            .border_color(border)
                            .child(Icon::new(IconName::Globe).size_8().text_color(muted))
                            .child(
                                Label::new(if was_scanned {
                                    s.import_none_found_source
                                } else {
                                    s.import_pick_source_hint
                                })
                                .id("set-imp-empty")
                                .text_xs()
                                .text_color(muted),
                            )
                            .when(can_pick_file, |box_v| {
                                box_v.child(
                                    Button::new("set-imp-empty-pick")
                                        .small()
                                        .secondary()
                                        .icon(IconName::FolderOpen)
                                        .label(s.import_choose_file)
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.pick_import_file(active_source, window, cx);
                                        })),
                                )
                            })
                            .into_any_element()
                    } else {
                        v_flex()
                            .flex_1()
                            .overflow_y_scrollbar()
                            .pr_1()
                            .gap_1p5()
                            .children(profiles.into_iter().enumerate().map(|(ix, acc)| {
                                let checked = selected_indices.contains(&ix);
                                let exists = existing_names.contains(&acc.name);
                                let endpoint = acc.endpoint_url.as_deref().unwrap_or(s.aws_default);

                                h_flex()
                                    .id(("set-imp-row", ix))
                                    .w_full()
                                    .justify_between()
                                    .items_center()
                                    .gap_2()
                                    .px_3()
                                    .py_2()
                                    .rounded_md()
                                    .border_1()
                                    .border_color(border)
                                    .bg(secondary.opacity(0.45))
                                    .child(
                                        h_flex()
                                            .flex_1()
                                            .min_w_0()
                                            .gap_2p5()
                                            .items_center()
                                            .child(
                                                Checkbox::new(("set-imp-chk", ix))
                                                    .checked(checked)
                                                    .on_change(cx.listener(
                                                        move |this, is_checked: &bool, _, cx| {
                                                            if let AccountsSubView::Import {
                                                                selected_indices,
                                                                ..
                                                            } = &mut this.accounts_view
                                                            {
                                                                if *is_checked {
                                                                    selected_indices.insert(ix);
                                                                } else {
                                                                    selected_indices.remove(&ix);
                                                                }
                                                                cx.notify();
                                                            }
                                                        },
                                                    )),
                                            )
                                            .child(
                                                v_flex()
                                                    .min_w_0()
                                                    .overflow_hidden()
                                                    .child(
                                                        Label::new(acc.name)
                                                            .id(("set-imp-name", ix))
                                                            .text_sm(),
                                                    )
                                                    .child(
                                                        Label::new(format!(
                                                            "{} • {} • {}",
                                                            acc.provider.label(),
                                                            acc.region,
                                                            endpoint
                                                        ))
                                                        .id(("set-imp-meta", ix))
                                                        .text_xs()
                                                        .text_color(muted),
                                                    ),
                                            ),
                                    )
                                    .when(exists, |row| {
                                        row.child(
                                            Label::new(s.settings_already_exists)
                                                .id(("set-imp-exists", ix))
                                                .text_xs()
                                                .text_color(muted),
                                        )
                                    })
                            }))
                            .into_any_element()
                    })
                    .child(
                        h_flex()
                            .justify_end()
                            .gap_2()
                            .pt_2()
                            .border_t_1()
                            .border_color(border)
                            .child(
                                Button::new("set-imp-cancel")
                                    .small()
                                    .secondary()
                                    .label(s.cancel)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.accounts_view = AccountsSubView::List {
                                            pending_delete_id: None,
                                        };
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("set-imp-confirm")
                                    .small()
                                    .primary()
                                    .disabled(selected_count == 0)
                                    .label(s.settings_import_selected(selected_count))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.submit_aws_import(window, cx);
                                    })),
                            ),
                    )
                    .into_any_element()
            }
        }
    }
}

impl Render for SettingsDialogView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = i18n::strings();
        let vp = window.viewport_size();
        let body_h = (vp.height * 0.74).clamp(px(520.), px(820.));
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let active_bg = cx.theme().list_active;
        let hover_bg = cx.theme().list_hover;
        let primary = cx.theme().primary;
        let success = cx.theme().success;
        let account_count = self.accounts.len();
        let has_update = matches!(self.update_check, UpdateCheckUi::Available(_));

        let is_general = self.active_tab == SettingsTab::General;
        let is_accounts = self.active_tab == SettingsTab::Accounts;
        let is_updates = self.active_tab == SettingsTab::Updates;

        let content = match self.active_tab {
            SettingsTab::General => self.render_general_tab(cx),
            SettingsTab::Accounts => self.render_accounts_tab(cx),
            SettingsTab::Updates => self.render_updates_tab(cx),
        };

        h_flex()
            .w_full()
            .h(body_h)
            .overflow_hidden()
            .gap_4()
            .child(
                // Left navigation rail
                v_flex()
                    .w(px(208.))
                    .h_full()
                    .flex_shrink_0()
                    .pr_3()
                    .border_r_1()
                    .border_color(border)
                    .child(
                        v_flex()
                            .gap_1()
                            .child(
                                h_flex()
                                    .id("set-nav-general")
                                    .px_2p5()
                                    .py_2()
                                    .gap_2()
                                    .items_center()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .when(is_general, |d| d.bg(active_bg))
                                    .hover(move |st| st.bg(hover_bg))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.active_tab = SettingsTab::General;
                                        cx.notify();
                                    }))
                                    .child(
                                        Icon::new(IconName::Settings)
                                            .size_4()
                                            .text_color(if is_general { primary } else { muted }),
                                    )
                                    .child(
                                        Label::new(s.settings_tab_general)
                                            .id("set-nav-general-lbl")
                                            .text_sm()
                                            .when(is_general, |l| l.font_semibold()),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .id("set-nav-accounts")
                                    .px_2p5()
                                    .py_2()
                                    .justify_between()
                                    .items_center()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .when(is_accounts, |d| d.bg(active_bg))
                                    .hover(move |st| st.bg(hover_bg))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.active_tab = SettingsTab::Accounts;
                                        this.reload_accounts(cx);
                                    }))
                                    .child(
                                        h_flex()
                                            .gap_2()
                                            .items_center()
                                            .child(
                                                Icon::new(IconName::HardDrive).size_4().text_color(
                                                    if is_accounts { primary } else { muted },
                                                ),
                                            )
                                            .child(
                                                Label::new(s.settings_tab_accounts)
                                                    .id("set-nav-accounts-lbl")
                                                    .text_sm()
                                                    .when(is_accounts, |l| l.font_semibold()),
                                            ),
                                    )
                                    .child(
                                        Label::new(account_count.to_string())
                                            .id("set-nav-accounts-cnt")
                                            .text_xs()
                                            .text_color(muted),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .id("set-nav-updates")
                                    .px_2p5()
                                    .py_2()
                                    .justify_between()
                                    .items_center()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .when(is_updates, |d| d.bg(active_bg))
                                    .hover(move |st| st.bg(hover_bg))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.active_tab = SettingsTab::Updates;
                                        cx.notify();
                                    }))
                                    .child(
                                        h_flex()
                                            .gap_2()
                                            .items_center()
                                            .child(
                                                Icon::new(IconName::RefreshCw).size_4().text_color(
                                                    if is_updates { primary } else { muted },
                                                ),
                                            )
                                            .child(
                                                Label::new(s.updates_section)
                                                    .id("set-nav-updates-lbl")
                                                    .text_sm()
                                                    .when(is_updates, |l| l.font_semibold()),
                                            ),
                                    )
                                    .when(has_update, |row| {
                                        row.child(
                                            div().w(px(7.)).h(px(7.)).rounded_full().bg(success),
                                        )
                                    }),
                            ),
                    ),
            )
            .child(
                // Right content area
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_hidden()
                    .child(content),
            )
    }
}

pub fn open_settings_dialog(
    services: AppServices,
    initial_tab: SettingsTab,
    on_accounts_changed: Rc<dyn Fn(&mut Window, &mut App)>,
    on_language_changed: Rc<dyn Fn(&mut Window, &mut App)>,
    window: &mut Window,
    cx: &mut App,
) {
    let view = cx.new(|_| {
        SettingsDialogView::new(
            services,
            initial_tab,
            on_accounts_changed,
            on_language_changed,
        )
    });

    window.open_dialog(cx, move |dialog, window, _| {
        let s = i18n::strings();
        let dialog_w = (window.viewport_size().width * 0.72).clamp(px(820.), px(1200.));
        dialog
            .title(s.settings_title)
            .w(dialog_w)
            .overlay(true)
            .overlay_closable(false)
            .keyboard(true)
            .close_button(true)
            .child(view.clone())
            .footer(
                DialogFooter::new()
                    .w_full()
                    .justify_between()
                    .items_center()
                    .child(
                        Button::new("set-open-config-dir")
                            .small()
                            .ghost()
                            .icon(IconName::FolderOpen)
                            .label(s.settings_open_config_dir)
                            .on_click(|_, _, _| {
                                open_config_directory();
                            }),
                    )
                    .child(
                        Button::new("settings-close")
                            .small()
                            .secondary()
                            .label(s.close)
                            .on_click(|_, window, cx| {
                                window.close_dialog(cx);
                            }),
                    ),
            )
    });
}
