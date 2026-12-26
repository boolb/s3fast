use std::sync::Arc;

use gpui_kit::Window;
use s3fast_core::TransferManager;

#[cfg(target_os = "windows")]
mod win {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
    use std::sync::{Arc, OnceLock};
    use std::time::{Duration, Instant};

    use gpui_kit::Window;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use s3fast_core::format::format_speed;
    use s3fast_core::{TransferDirection, TransferManager, TransferSnapshot, TransferStatus};
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Shell::{
        NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFY_ICON_MESSAGE,
        NOTIFYICONDATAW, Shell_NotifyIconW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
        DispatchMessageW, FindWindowW, GetCursorPos, GetMessageW, HICON, HMENU, IDI_APPLICATION,
        IMAGE_ICON, IsIconic, LR_DEFAULTSIZE, LR_SHARED, LoadIconW, LoadImageW, MENU_ITEM_FLAGS,
        MF_GRAYED, MF_SEPARATOR, MF_STRING, MSG, PostMessageW, PostQuitMessage, RegisterClassW,
        RegisterWindowMessageW, SW_HIDE, SW_RESTORE, SW_SHOW, SetForegroundWindow,
        SetMenuDefaultItem, ShowWindowAsync, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON,
        TrackPopupMenu, TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_CLOSE,
        WM_CONTEXTMENU, WM_DESTROY, WM_ENDSESSION, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_NULL,
        WM_QUERYENDSESSION, WM_RBUTTONUP, WNDCLASSW,
    };
    use windows::core::{PCWSTR, w};

    use crate::i18n;
    use crate::runtime::tokio_rt;

    const TRAY_WINDOW_CLASS: PCWSTR = w!("S3FastTrayWindowClass");
    const TRAY_WINDOW_TITLE: PCWSTR = w!("s3fast-tray-ipc");
    const TRAY_ICON_ID: u32 = 1;

    const ICON_RES_IDLE: u16 = 1;
    const ICON_RES_ACTIVE: u16 = 2;
    const ICON_RES_PAUSED: u16 = 3;

    const WM_TRAYICON: u32 = WM_APP + 1;
    const WM_SHOW_MAIN_WINDOW: u32 = WM_APP + 2;
    const WM_REFRESH_TRAY: u32 = WM_APP + 3;

    const CMD_SHOW: u32 = 1001;
    const CMD_RESUME_ALL: u32 = 1002;
    const CMD_PAUSE_ALL: u32 = 1003;
    const CMD_QUIT: u32 = 1004;

    static MAIN_HWND: AtomicIsize = AtomicIsize::new(0);
    static TRAY_HWND: AtomicIsize = AtomicIsize::new(0);
    static ALLOW_QUIT: AtomicBool = AtomicBool::new(false);
    static WM_TASKBARCREATED: AtomicU32 = AtomicU32::new(0);
    static TRANSFERS: OnceLock<Arc<TransferManager>> = OnceLock::new();

    fn hwnd_from_isize(raw: isize) -> Option<HWND> {
        if raw == 0 {
            None
        } else {
            Some(HWND(raw as *mut c_void))
        }
    }

    fn extract_hwnd(window: &Window) -> Option<HWND> {
        let wh = HasWindowHandle::window_handle(window).ok()?;
        match wh.as_raw() {
            RawWindowHandle::Win32(handle) => Some(HWND(handle.hwnd.get() as *mut c_void)),
            _ => None,
        }
    }

    pub fn is_tray_supported() -> bool {
        true
    }

    pub fn focus_existing_instance() -> bool {
        let Ok(existing) = (unsafe { FindWindowW(TRAY_WINDOW_CLASS, PCWSTR::null()) }) else {
            return false;
        };
        if existing.is_invalid() {
            return false;
        }
        unsafe {
            let _ = PostMessageW(Some(existing), WM_SHOW_MAIN_WINDOW, WPARAM(0), LPARAM(0));
        }
        true
    }

    pub fn register_main_window(window: &Window) {
        if let Some(hwnd) = extract_hwnd(window) {
            MAIN_HWND.store(hwnd.0 as isize, Ordering::Release);
        }
    }

    pub fn hide_main_window(window: &Window) {
        let hwnd =
            extract_hwnd(window).or_else(|| hwnd_from_isize(MAIN_HWND.load(Ordering::Acquire)));
        if let Some(hwnd) = hwnd {
            unsafe {
                let _ = ShowWindowAsync(hwnd, SW_HIDE);
            }
        }
    }

    pub fn show_main_window() {
        let Some(hwnd) = hwnd_from_isize(MAIN_HWND.load(Ordering::Acquire)) else {
            return;
        };
        unsafe {
            let cmd = if IsIconic(hwnd).as_bool() {
                SW_RESTORE
            } else {
                SW_SHOW
            };
            let _ = ShowWindowAsync(hwnd, cmd);
            let _ = SetForegroundWindow(hwnd);
        }
    }

    pub fn is_quit_requested() -> bool {
        ALLOW_QUIT.load(Ordering::Acquire)
    }

    pub fn shutdown_tray() {
        if let Some(hwnd) = hwnd_from_isize(TRAY_HWND.load(Ordering::Acquire)) {
            unsafe {
                let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
    }

    pub fn refresh_tray() {
        if let Some(hwnd) = hwnd_from_isize(TRAY_HWND.load(Ordering::Acquire)) {
            unsafe {
                let _ = PostMessageW(Some(hwnd), WM_REFRESH_TRAY, WPARAM(0), LPARAM(0));
            }
        }
    }

    struct TraySummary {
        running: usize,
        queued: usize,
        paused: usize,
        total_speed: f64,
        overall_pct: Option<u32>,
    }

    impl TraySummary {
        fn from_snapshots(snaps: &[TransferSnapshot]) -> Self {
            let mut running = 0usize;
            let mut queued = 0usize;
            let mut paused = 0usize;
            let mut total_speed = 0.0f64;
            let mut active_total_bytes = 0u64;
            let mut active_done_bytes = 0u64;

            for snap in snaps {
                match snap.status {
                    TransferStatus::Running => {
                        running += 1;
                        total_speed += snap.speed_bytes_per_sec;
                        active_total_bytes = active_total_bytes.saturating_add(snap.total_bytes);
                        active_done_bytes = active_done_bytes
                            .saturating_add(snap.transferred_bytes.min(snap.total_bytes));
                    }
                    TransferStatus::Queued => {
                        queued += 1;
                        active_total_bytes = active_total_bytes.saturating_add(snap.total_bytes);
                        active_done_bytes = active_done_bytes
                            .saturating_add(snap.transferred_bytes.min(snap.total_bytes));
                    }
                    TransferStatus::Paused => {
                        paused += 1;
                    }
                    _ => {}
                }
            }

            let overall_pct = if active_total_bytes > 0 {
                Some(
                    ((active_done_bytes as f64 / active_total_bytes as f64) * 100.0).round() as u32,
                )
            } else {
                None
            };

            Self {
                running,
                queued,
                paused,
                total_speed,
                overall_pct,
            }
        }

        fn icon_res_id(&self) -> u16 {
            if self.running > 0 || self.queued > 0 {
                ICON_RES_ACTIVE
            } else if self.paused > 0 {
                ICON_RES_PAUSED
            } else {
                ICON_RES_IDLE
            }
        }

        fn tooltip(&self) -> String {
            let s = i18n::strings();
            if self.running > 0 {
                s.tray_tooltip_active(
                    self.running,
                    self.queued,
                    &format_speed(self.total_speed),
                    self.overall_pct,
                )
            } else if self.queued > 0 {
                s.tray_tooltip_queued(self.queued)
            } else if self.paused > 0 {
                s.tray_tooltip_paused(self.paused)
            } else {
                s.tray_idle_tooltip.to_string()
            }
        }

        fn menu_header(&self) -> String {
            let s = i18n::strings();
            if self.running > 0 {
                s.tray_header_running(
                    self.running,
                    self.queued,
                    &format_speed(self.total_speed),
                    self.overall_pct,
                )
            } else if self.queued > 0 {
                s.tray_header_queued(self.queued)
            } else if self.paused > 0 {
                s.tray_header_paused(self.paused)
            } else {
                s.tray_idle_header.to_string()
            }
        }

        fn active_lines(&self, snaps: &[TransferSnapshot]) -> Vec<String> {
            let s = i18n::strings();
            let mut active: Vec<&TransferSnapshot> = snaps
                .iter()
                .filter(|s| matches!(s.status, TransferStatus::Running | TransferStatus::Queued))
                .collect();
            active.sort_by_key(|s| usize::from(s.status != TransferStatus::Running));

            let total_active = active.len();
            let mut lines = Vec::new();
            for snap in active.into_iter().take(3) {
                let arrow = match snap.direction {
                    TransferDirection::Download => "↓",
                    TransferDirection::Upload => "↑",
                };
                let name = snap.key.rsplit('/').next().unwrap_or(&snap.key);
                let name = if name.is_empty() { &snap.bucket } else { name };
                let short_name = truncate_name(name, 34);
                let line = match snap.status {
                    TransferStatus::Running => {
                        let pct = if snap.total_bytes > 0 {
                            ((snap.transferred_bytes as f64 / snap.total_bytes as f64) * 100.0)
                                .clamp(0.0, 100.0) as u32
                        } else {
                            0
                        };
                        format!(
                            "  {arrow} {short_name} — {pct}% ({})",
                            format_speed(snap.speed_bytes_per_sec)
                        )
                    }
                    TransferStatus::Queued => {
                        format!("  {arrow} {short_name} — {}", s.status_queued)
                    }
                    _ => continue,
                };
                lines.push(line);
            }
            if total_active > 3 {
                lines.push(s.tray_and_more(total_active - 3));
            }
            lines
        }
    }

    fn truncate_name(s: &str, max_chars: usize) -> String {
        let count = s.chars().count();
        if count <= max_chars {
            return s.to_string();
        }
        let keep = max_chars.saturating_sub(3);
        let prefix: String = s.chars().take(keep).collect();
        format!("{prefix}...")
    }

    pub fn start_tray(transfers: Arc<TransferManager>) {
        let _ = TRANSFERS.set(transfers.clone());
        if let Err(err) = std::thread::Builder::new()
            .name("s3fast-tray".into())
            .spawn(run_tray_thread)
        {
            tracing::warn!("Failed to spawn system tray thread: {err}");
        }
        spawn_tray_watcher(transfers);
    }

    fn spawn_tray_watcher(transfers: Arc<TransferManager>) {
        let mut rx = transfers.subscribe();
        tokio_rt().spawn(async move {
            let mut last_state: Option<(u16, String)> = None;
            let mut last_push = Instant::now() - Duration::from_secs(10);

            loop {
                let snaps = match rx.recv().await {
                    Ok(snaps) => snaps,
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        transfers.snapshots()
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                };

                if ALLOW_QUIT.load(Ordering::Acquire) {
                    break;
                }

                let summary = TraySummary::from_snapshots(&snaps);
                let next_state = (summary.icon_res_id(), summary.tooltip());
                let icon_changed = last_state
                    .as_ref()
                    .is_none_or(|(prev_icon, _)| *prev_icon != next_state.0);

                if last_state.as_ref() == Some(&next_state) {
                    continue;
                }
                if !icon_changed && last_push.elapsed() < Duration::from_millis(500) {
                    continue;
                }

                if let Some(tray_hwnd) = hwnd_from_isize(TRAY_HWND.load(Ordering::Acquire)) {
                    unsafe {
                        let _ =
                            PostMessageW(Some(tray_hwnd), WM_REFRESH_TRAY, WPARAM(0), LPARAM(0));
                    }
                    last_state = Some(next_state);
                    last_push = Instant::now();
                }
            }
        });
    }

    fn run_tray_thread() {
        unsafe {
            let Ok(hinstance) = GetModuleHandleW(None) else {
                tracing::warn!("Failed to get module handle for tray");
                return;
            };

            let taskbar_msg = RegisterWindowMessageW(w!("TaskbarCreated"));
            WM_TASKBARCREATED.store(taskbar_msg, Ordering::Release);

            let wc = WNDCLASSW {
                lpfnWndProc: Some(tray_wnd_proc),
                hInstance: hinstance.into(),
                lpszClassName: TRAY_WINDOW_CLASS,
                ..Default::default()
            };
            RegisterClassW(&wc);

            let Ok(tray_hwnd) = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                TRAY_WINDOW_CLASS,
                TRAY_WINDOW_TITLE,
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                None,
                None,
                Some(hinstance.into()),
                None,
            ) else {
                tracing::warn!("Failed to create tray message window");
                return;
            };

            TRAY_HWND.store(tray_hwnd.0 as isize, Ordering::Release);
            add_tray_icon(tray_hwnd);

            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            TRAY_HWND.store(0, Ordering::Release);
        }
    }

    unsafe fn load_tray_icon(resource_id: u16) -> HICON {
        unsafe {
            if let Ok(module) = GetModuleHandleW(None) {
                if let Ok(handle) = LoadImageW(
                    Some(module.into()),
                    PCWSTR(resource_id as usize as *const u16),
                    IMAGE_ICON,
                    0,
                    0,
                    LR_DEFAULTSIZE | LR_SHARED,
                ) {
                    return HICON(handle.0);
                }
                if resource_id != ICON_RES_IDLE
                    && let Ok(handle) = LoadImageW(
                        Some(module.into()),
                        PCWSTR(ICON_RES_IDLE as usize as *const u16),
                        IMAGE_ICON,
                        0,
                        0,
                        LR_DEFAULTSIZE | LR_SHARED,
                    )
                {
                    return HICON(handle.0);
                }
            }
            LoadIconW(None, IDI_APPLICATION).unwrap_or_default()
        }
    }

    unsafe fn apply_tray_icon(hwnd: HWND, message: NOTIFY_ICON_MESSAGE) {
        let snaps = TRANSFERS.get().map(|t| t.snapshots()).unwrap_or_default();
        let summary = TraySummary::from_snapshots(&snaps);
        let tip_text = summary.tooltip();
        let res_id = summary.icon_res_id();

        unsafe {
            let hicon = load_tray_icon(res_id);
            let mut nid = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: hwnd,
                uID: TRAY_ICON_ID,
                uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
                uCallbackMessage: WM_TRAYICON,
                hIcon: hicon,
                ..Default::default()
            };

            let tip: Vec<u16> = tip_text
                .encode_utf16()
                .take(nid.szTip.len().saturating_sub(1))
                .collect();
            nid.szTip[..tip.len()].copy_from_slice(&tip);

            let _ = Shell_NotifyIconW(message, &nid);
        }
    }

    unsafe fn add_tray_icon(hwnd: HWND) {
        unsafe { apply_tray_icon(hwnd, NIM_ADD) }
    }

    unsafe fn update_tray_icon(hwnd: HWND) {
        unsafe { apply_tray_icon(hwnd, NIM_MODIFY) }
    }

    unsafe fn remove_tray_icon(hwnd: HWND) {
        unsafe {
            let nid = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: hwnd,
                uID: TRAY_ICON_ID,
                ..Default::default()
            };
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
        }
    }

    unsafe fn request_full_quit(tray_hwnd: HWND) {
        ALLOW_QUIT.store(true, Ordering::Release);
        if let Some(transfers) = TRANSFERS.get() {
            transfers.flush_persistence();
        }
        unsafe {
            remove_tray_icon(tray_hwnd);
            let _ = DestroyWindow(tray_hwnd);
            if let Some(main_hwnd) = hwnd_from_isize(MAIN_HWND.load(Ordering::Acquire)) {
                let _ = PostMessageW(Some(main_hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
    }

    unsafe fn append_menu_text(hmenu: HMENU, flags: MENU_ITEM_FLAGS, id: usize, text: &str) {
        let mut wide: Vec<u16> = text.encode_utf16().collect();
        wide.push(0);
        unsafe {
            let _ = AppendMenuW(hmenu, flags, id, PCWSTR(wide.as_ptr()));
        }
    }

    unsafe fn show_context_menu(hwnd: HWND) {
        let snaps = TRANSFERS.get().map(|t| t.snapshots()).unwrap_or_default();
        let summary = TraySummary::from_snapshots(&snaps);
        let header = summary.menu_header();
        let active_lines = summary.active_lines(&snaps);
        let resume_flags = if summary.paused > 0 {
            MF_STRING
        } else {
            MF_STRING | MF_GRAYED
        };
        let pause_flags = if summary.running > 0 || summary.queued > 0 {
            MF_STRING
        } else {
            MF_STRING | MF_GRAYED
        };

        unsafe {
            let s = i18n::strings();
            let Ok(hmenu) = CreatePopupMenu() else {
                return;
            };
            append_menu_text(hmenu, MF_STRING, CMD_SHOW as usize, s.tray_show_app);
            let _ = SetMenuDefaultItem(hmenu, CMD_SHOW, 0);
            let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());
            append_menu_text(hmenu, MF_STRING | MF_GRAYED, 0, &header);
            for line in &active_lines {
                append_menu_text(hmenu, MF_STRING | MF_GRAYED, 0, line);
            }
            let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());
            append_menu_text(
                hmenu,
                resume_flags,
                CMD_RESUME_ALL as usize,
                s.tray_resume_all,
            );
            append_menu_text(hmenu, pause_flags, CMD_PAUSE_ALL as usize, s.tray_pause_all);
            let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());
            append_menu_text(hmenu, MF_STRING, CMD_QUIT as usize, s.tray_quit_app);

            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(hwnd);

            let cmd = TrackPopupMenu(
                hmenu,
                TPM_RIGHTBUTTON | TPM_NONOTIFY | TPM_RETURNCMD,
                pt.x,
                pt.y,
                Some(0),
                hwnd,
                None,
            )
            .0 as u32;
            let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
            let _ = DestroyMenu(hmenu);

            match cmd {
                CMD_SHOW => show_main_window(),
                CMD_RESUME_ALL => {
                    if let Some(transfers) = TRANSFERS.get() {
                        transfers.resume_all();
                    }
                }
                CMD_PAUSE_ALL => {
                    if let Some(transfers) = TRANSFERS.get() {
                        transfers.pause_all();
                    }
                }
                CMD_QUIT => request_full_quit(hwnd),
                _ => {}
            }
        }
    }

    unsafe extern "system" fn tray_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        unsafe {
            let taskbar_created = WM_TASKBARCREATED.load(Ordering::Acquire);
            if taskbar_created != 0 && msg == taskbar_created {
                add_tray_icon(hwnd);
                return LRESULT(0);
            }

            match msg {
                WM_SHOW_MAIN_WINDOW => {
                    show_main_window();
                    LRESULT(0)
                }
                WM_REFRESH_TRAY => {
                    update_tray_icon(hwnd);
                    LRESULT(0)
                }
                WM_TRAYICON => {
                    let event = lparam.0 as u32;
                    match event {
                        WM_LBUTTONUP | WM_LBUTTONDBLCLK => show_main_window(),
                        WM_RBUTTONUP | WM_CONTEXTMENU => show_context_menu(hwnd),
                        _ => {}
                    }
                    LRESULT(0)
                }
                WM_QUERYENDSESSION => LRESULT(1),
                WM_ENDSESSION => {
                    if wparam.0 != 0 {
                        ALLOW_QUIT.store(true, Ordering::Release);
                        if let Some(transfers) = TRANSFERS.get() {
                            transfers.flush_persistence();
                        }
                        remove_tray_icon(hwnd);
                    }
                    LRESULT(0)
                }
                WM_CLOSE => {
                    remove_tray_icon(hwnd);
                    let _ = DestroyWindow(hwnd);
                    LRESULT(0)
                }
                WM_DESTROY => {
                    remove_tray_icon(hwnd);
                    PostQuitMessage(0);
                    LRESULT(0)
                }
                _ => DefWindowProcW(hwnd, msg, wparam, lparam),
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod win {
    use std::sync::Arc;

    use gpui_kit::Window;
    use s3fast_core::TransferManager;

    pub fn is_tray_supported() -> bool {
        false
    }

    pub fn focus_existing_instance() -> bool {
        false
    }

    pub fn register_main_window(_window: &Window) {}

    pub fn hide_main_window(_window: &Window) {}

    pub fn is_quit_requested() -> bool {
        true
    }

    pub fn shutdown_tray() {}

    pub fn refresh_tray() {}

    pub fn start_tray(_transfers: Arc<TransferManager>) {}
}

pub fn is_tray_supported() -> bool {
    win::is_tray_supported()
}

pub fn focus_existing_instance() -> bool {
    win::focus_existing_instance()
}

pub fn register_main_window(window: &Window) {
    win::register_main_window(window);
}

pub fn hide_main_window(window: &Window) {
    win::hide_main_window(window);
}

pub fn is_quit_requested() -> bool {
    win::is_quit_requested()
}

pub fn shutdown_tray() {
    win::shutdown_tray();
}

pub fn refresh_tray() {
    win::refresh_tray();
}

pub fn start_tray(transfers: Arc<TransferManager>) {
    win::start_tray(transfers);
}
