use std::rc::Rc;
use std::sync::{Arc, RwLock};

use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{App, Hsla, Window, hsla, rgb};
use s3fast_core::{
    AccountConfig, AccountPool, AppConfig, Language, Result, SessionState, TransferManager,
    TransferSettings, UpdateInfo,
};

use crate::i18n;
use crate::runtime::tokio_rt;
use crate::tray;

pub fn apply_language_change(
    lang: Language,
    services: &AppServices,
    on_language_changed: &Rc<dyn Fn(&mut Window, &mut App)>,
    window: &mut Window,
    cx: &mut App,
) {
    if i18n::current_language() == lang {
        return;
    }
    i18n::set_language(lang);
    services.update_session(|s| s.language = lang);
    tray::refresh_tray();
    window.set_window_title(i18n::strings().app_window_title);
    on_language_changed(window, cx);
    cx.refresh_windows();
}

pub fn apply_theme_mode(mode: ThemeMode, window: Option<&mut Window>, cx: &mut App) {
    Theme::change(mode, window, cx);
    let overlay = if mode.is_dark() {
        hsla(222. / 360., 0.28, 0.03, 0.78)
    } else {
        hsla(222. / 360., 0.22, 0.10, 0.56)
    };
    Theme::update(cx, |theme| {
        theme.colors.overlay = overlay;
    });
}

pub fn parse_hex_color(hex: Option<&str>) -> Option<Hsla> {
    let raw = hex?.trim().trim_start_matches('#');
    if raw.len() != 6 {
        return None;
    }
    u32::from_str_radix(raw, 16).ok().map(|val| rgb(val).into())
}

#[derive(Clone)]
pub struct AppServices {
    pub config: Arc<RwLock<AppConfig>>,
    pub pool: Arc<AccountPool>,
    pub transfers: Arc<TransferManager>,
    pub session: Arc<RwLock<SessionState>>,
    pub available_update: Arc<RwLock<Option<UpdateInfo>>>,
}

impl AppServices {
    pub fn initialize() -> Self {
        let config = AppConfig::load().unwrap_or_default();
        let transfer_settings = config.transfer.clone();
        let pool = Arc::new(AccountPool::new());
        let _guard = tokio_rt().enter();
        let transfers = TransferManager::new_with_accounts(
            Arc::clone(&pool),
            transfer_settings,
            &config.accounts,
        );
        let session = SessionState::load();

        Self {
            config: Arc::new(RwLock::new(config)),
            pool,
            transfers,
            session: Arc::new(RwLock::new(session)),
            available_update: Arc::new(RwLock::new(None)),
        }
    }

    pub fn available_update(&self) -> Option<UpdateInfo> {
        self.available_update
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn set_available_update(&self, info: Option<UpdateInfo>) {
        let mut guard = self
            .available_update
            .write()
            .unwrap_or_else(|e| e.into_inner());
        *guard = info;
    }

    pub fn session_snapshot(&self) -> SessionState {
        self.session
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn update_session(&self, f: impl FnOnce(&mut SessionState)) {
        let updated = {
            let mut guard = self.session.write().unwrap_or_else(|e| e.into_inner());
            let before = guard.clone();
            f(&mut guard);
            if *guard == before {
                None
            } else {
                Some(guard.clone())
            }
        };
        if let Some(snapshot) = updated
            && let Err(err) = snapshot.save()
        {
            tracing::warn!("Failed to save session state: {err}");
        }
    }

    pub fn flush_session(&self) {
        let snapshot = self.session_snapshot();
        if let Err(err) = snapshot.save() {
            tracing::warn!("Failed to flush session state: {err}");
        }
    }

    pub fn accounts(&self) -> Vec<AccountConfig> {
        self.config
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .accounts
            .clone()
    }

    pub fn find_account(&self, account_id: &str) -> Option<AccountConfig> {
        self.config
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .find_account(account_id)
            .cloned()
    }

    pub fn upsert_account(&self, account: AccountConfig) -> Result<()> {
        let account_id = account.id.clone();
        let mut cfg = self.config.write().unwrap_or_else(|e| e.into_inner());
        cfg.upsert_account(account.clone());
        cfg.save()?;
        drop(cfg);
        self.pool.invalidate(&account_id);
        self.transfers.update_account(&account);
        Ok(())
    }

    pub fn remove_account(&self, account_id: &str) -> Result<bool> {
        let mut cfg = self.config.write().unwrap_or_else(|e| e.into_inner());
        let removed = cfg.remove_account(account_id);
        if removed {
            cfg.save()?;
        }
        drop(cfg);
        self.pool.invalidate(account_id);
        Ok(removed)
    }

    pub fn transfer_settings(&self) -> TransferSettings {
        self.config
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .transfer
            .clone()
    }

    pub fn update_transfer_settings(&self, settings: TransferSettings) -> Result<()> {
        let mut cfg = self.config.write().unwrap_or_else(|e| e.into_inner());
        cfg.transfer = settings.clone();
        cfg.save()?;
        drop(cfg);
        self.transfers.update_settings(settings);
        Ok(())
    }
}
