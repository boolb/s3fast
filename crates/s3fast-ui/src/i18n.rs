use std::sync::atomic::{AtomicU8, Ordering};

use s3fast_core::Language;

static CURRENT_LANG: AtomicU8 = AtomicU8::new(0);

pub fn set_language(lang: Language) {
    CURRENT_LANG.store(lang.to_u8(), Ordering::Release);
}

pub fn current_language() -> Language {
    Language::from_u8(CURRENT_LANG.load(Ordering::Acquire))
}

pub fn strings() -> &'static Strings {
    strings_for(current_language())
}

pub fn strings_for(lang: Language) -> &'static Strings {
    match lang {
        Language::En => &EN,
        Language::PtBr => &PT_BR,
        Language::Es => &ES,
    }
}

pub struct Strings {
    // Window & Common
    pub app_window_title: &'static str,
    pub cancel: &'static str,
    pub save: &'static str,
    pub create: &'static str,
    pub delete: &'static str,
    pub remove: &'static str,
    pub retry: &'static str,
    pub dismiss: &'static str,
    pub clear: &'static str,
    pub close: &'static str,
    pub none: &'static str,
    pub language: &'static str,

    // Settings Dialog
    pub settings_title: &'static str,
    pub settings_tab_general: &'static str,
    pub settings_tab_accounts: &'static str,
    pub settings_appearance: &'static str,
    pub settings_appearance_desc: &'static str,
    pub theme_dark: &'static str,
    pub theme_light: &'static str,
    pub settings_language_desc: &'static str,
    pub settings_transfers: &'static str,
    pub settings_max_concurrent_transfers: &'static str,
    pub settings_max_concurrent_parts: &'static str,
    pub settings_chunk_size: &'static str,
    pub settings_max_retries: &'static str,
    pub settings_transfers_hint: &'static str,
    pub settings_open_config_dir: &'static str,
    pub settings_accounts_desc: &'static str,
    pub settings_back_to_accounts: &'static str,
    pub settings_already_exists: &'static str,
    pub settings_select_at_least_one: &'static str,
    pub settings_behavior: &'static str,
    pub settings_minimize_to_tray: &'static str,
    pub settings_minimize_to_tray_desc: &'static str,
    pub settings_keyring_active: &'static str,
    pub settings_keyring_unavailable: &'static str,

    // Account Connection Test
    pub test_connection: &'static str,
    pub testing_connection: &'static str,
    pub connection_failed: &'static str,

    // Bucket & Object Operations
    pub new_bucket: &'static str,
    pub new_bucket_title: &'static str,
    pub bucket_name_placeholder: &'static str,
    pub err_enter_bucket_name: &'static str,
    pub bucket_created: &'static str,
    pub failed_to_create_bucket: &'static str,
    pub delete_bucket: &'static str,
    pub bucket_deleted: &'static str,
    pub failed_to_delete_bucket: &'static str,
    pub rename_move_menu: &'static str,
    pub copy_to_menu: &'static str,
    pub rename_move_title: &'static str,
    pub copy_object_title: &'static str,
    pub destination_bucket_label: &'static str,
    pub destination_key_label: &'static str,
    pub move_action: &'static str,
    pub copy_action: &'static str,
    pub object_moved: &'static str,
    pub object_copied: &'static str,
    pub failed_to_move: &'static str,
    pub failed_to_copy: &'static str,
    pub err_enter_destination: &'static str,
    pub properties_preview_menu: &'static str,
    pub properties_title: &'static str,
    pub prop_content_type: &'static str,
    pub prop_etag: &'static str,
    pub prop_cache_control: &'static str,
    pub prop_version_id: &'static str,
    pub prop_custom_metadata: &'static str,
    pub preview_section: &'static str,
    pub preview_load_btn: &'static str,
    pub preview_binary_notice: &'static str,
    pub presign_dialog_title: &'static str,
    pub presign_expiry_label: &'static str,
    pub presign_generate_copy: &'static str,
    pub expiry_15m: &'static str,
    pub expiry_1h: &'static str,
    pub expiry_6h: &'static str,
    pub expiry_24h: &'static str,
    pub expiry_7d: &'static str,
    pub remote_prefix_tooltip: &'static str,
    pub remote_prefix_btn: &'static str,

    // Auto-Updater
    pub updates_section: &'static str,
    pub settings_updates_desc: &'static str,
    pub auto_check_updates: &'static str,
    pub check_for_updates: &'static str,
    pub checking_for_updates: &'static str,
    pub update_dialog_title: &'static str,
    pub update_release_notes: &'static str,
    pub update_no_notes: &'static str,
    pub update_sha256_verified: &'static str,
    pub update_download_install: &'static str,
    pub update_downloading: &'static str,
    pub update_installing: &'static str,
    pub update_open_github: &'static str,
    pub update_later: &'static str,
    pub update_view_btn: &'static str,
    pub update_no_asset_manual: &'static str,
    pub update_available_tooltip: &'static str,

    // Welcome Panel
    pub home_title: &'static str,
    pub welcome_subtitle: &'static str,
    pub quick_open_account: &'static str,
    pub add_account: &'static str,
    pub welcome_tips: &'static str,

    // Sidebar Panel
    pub sidebar_title: &'static str,
    pub new_s3_account: &'static str,
    pub edit_s3_account: &'static str,
    pub no_accounts_configured: &'static str,
    pub open_side_by_side_tooltip: &'static str,
    pub edit_account_tooltip: &'static str,
    pub duplicate_account_tooltip: &'static str,
    pub account_copy_suffix: &'static str,
    pub remove_account_tooltip: &'static str,
    pub remove_account_title: &'static str,
    pub account_removed: &'static str,
    pub failed_to_remove_account: &'static str,
    pub account_singular: &'static str,
    pub account_plural: &'static str,

    // Account, Import & New Folder Dialogs
    pub provider_label: &'static str,
    pub paste_credentials: &'static str,
    pub paste_credentials_tooltip: &'static str,
    pub paste_credentials_empty: &'static str,
    pub advanced_options: &'static str,
    pub endpoint_label: &'static str,
    pub r2_endpoint_label: &'static str,
    pub r2_endpoint_placeholder: &'static str,
    pub import_accounts_btn: &'static str,
    pub import_accounts_title: &'static str,
    pub import_source_aws: &'static str,
    pub import_source_rclone: &'static str,
    pub import_source_winscp: &'static str,
    pub import_source_csv: &'static str,
    pub import_choose_file: &'static str,
    pub import_pick_source_hint: &'static str,
    pub import_none_found_source: &'static str,
    pub account_name_label: &'static str,
    pub account_name_placeholder: &'static str,
    pub access_key_label: &'static str,
    pub access_key_placeholder: &'static str,
    pub secret_key_label: &'static str,
    pub secret_key_placeholder: &'static str,
    pub region_label: &'static str,
    pub custom_endpoint_label: &'static str,
    pub session_token_label: &'static str,
    pub session_token_placeholder: &'static str,
    pub color_tag_label: &'static str,
    pub force_path_style_label: &'static str,
    pub err_enter_account_name: &'static str,
    pub err_enter_access_key: &'static str,
    pub err_enter_secret_key: &'static str,
    pub account_saved_notice: &'static str,
    pub failed_to_save: &'static str,
    pub failed_to_read_aws: &'static str,
    pub failed_to_import_profile: &'static str,
    pub aws_default: &'static str,
    pub new_folder_title: &'static str,
    pub folder_name_label: &'static str,
    pub folder_name_placeholder: &'static str,
    pub err_enter_folder_name: &'static str,

    // Bucket Browser Columns & Tree
    pub col_name: &'static str,
    pub col_size: &'static str,
    pub col_modified: &'static str,
    pub col_region_class: &'static str,
    pub col_actions: &'static str,
    pub expand: &'static str,
    pub collapse: &'static str,
    pub focus_bucket_in_tab: &'static str,
    pub focus_folder_in_tab: &'static str,
    pub open_in_new_tab: &'static str,
    pub open_in_split_view: &'static str,
    pub download_bucket_menu: &'static str,
    pub download_folder_menu: &'static str,
    pub download_menu: &'static str,
    pub download_as_menu: &'static str,
    pub upload_files_here: &'static str,
    pub upload_folder_here: &'static str,
    pub new_folder_here: &'static str,
    pub refresh_bucket: &'static str,
    pub refresh_folder: &'static str,
    pub copy_bucket_name: &'static str,
    pub copy_s3_prefix: &'static str,
    pub copy_s3_key: &'static str,
    pub copy_s3_uri: &'static str,
    pub bucket_name_label: &'static str,
    pub s3_prefix_label: &'static str,
    pub s3_key_label: &'static str,
    pub s3_uri_label: &'static str,
    pub delete_folder: &'static str,
    pub empty_buckets: &'static str,
    pub empty_objects: &'static str,
    pub loading: &'static str,
    pub empty_folder: &'static str,
    pub load_more_objects: &'static str,
    pub download_bucket_tooltip: &'static str,
    pub download_folder_tooltip: &'static str,
    pub download: &'static str,
    pub delete_folder_tooltip: &'static str,
    pub filter_placeholder: &'static str,
    pub refresh_tree_tooltip: &'static str,
    pub open_split_tab_tooltip: &'static str,
    pub parent_folder_tooltip: &'static str,
    pub copy_current_s3_uri_tooltip: &'static str,
    pub upload_files: &'static str,
    pub upload_folder: &'static str,
    pub new_folder: &'static str,
    pub presigned_url: &'static str,
    pub collapse_all: &'static str,
    pub collapse_all_tooltip: &'static str,
    pub clear_selection_tooltip: &'static str,
    pub warn_select_bucket_or_folder: &'static str,
    pub warn_select_download: &'static str,
    pub warn_select_file_presign: &'static str,
    pub warn_select_delete: &'static str,
    pub download_queued: &'static str,
    pub folder_created: &'static str,
    pub failed_to_create_folder: &'static str,
    pub failed_to_presign: &'static str,
    pub delete_objects_title: &'static str,
    pub failed_to_delete: &'static str,

    // Transfer Queue Panel
    pub transfers_title: &'static str,
    pub resume_all: &'static str,
    pub pause_all: &'static str,
    pub retry_failed: &'static str,
    pub clear_completed: &'static str,
    pub filter_all: &'static str,
    pub filter_active: &'static str,
    pub filter_paused: &'static str,
    pub filter_completed: &'static str,
    pub filter_failed: &'static str,
    pub total_speed_label: &'static str,
    pub no_transfers_yet: &'static str,
    pub no_transfers_filter: &'static str,
    pub status_queued: &'static str,
    pub status_paused: &'static str,
    pub status_completed: &'static str,
    pub status_cancelled: &'static str,
    pub status_error_prefix: &'static str,
    pub eta_label: &'static str,
    pub parts_word: &'static str,
    pub show_in_explorer: &'static str,
    pub pause: &'static str,
    pub resume: &'static str,

    // System Tray (Windows-only)
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub tray_idle_tooltip: &'static str,
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub tray_idle_header: &'static str,
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub tray_show_app: &'static str,
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub tray_resume_all: &'static str,
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub tray_pause_all: &'static str,
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub tray_quit_app: &'static str,
}

impl Strings {
    pub fn accounts_count(&self, n: usize) -> String {
        if n == 1 {
            format!("{n} {}", self.account_singular)
        } else {
            format!("{n} {}", self.account_plural)
        }
    }

    pub fn remove_account_desc(&self, name: &str) -> String {
        match current_language() {
            Language::En => format!("Remove account \"{name}\"?"),
            Language::PtBr => format!("Remover a conta \"{name}\"?"),
            Language::Es => format!("¿Eliminar la cuenta \"{name}\"?"),
        }
    }

    pub fn profiles_found(&self, n: usize) -> String {
        match current_language() {
            Language::En => format!("Found {n} profile(s) ready to import:"),
            Language::PtBr => format!("{n} perfil(is) encontrado(s) pronto(s) para importar:"),
            Language::Es => format!("Se encontraron {n} perfil(es) listos para importar:"),
        }
    }

    pub fn profiles_imported(&self, n: usize) -> String {
        match current_language() {
            Language::En => format!("{n} profile(s) imported."),
            Language::PtBr => format!("{n} perfil(is) importado(s)."),
            Language::Es => format!("{n} perfil(es) importado(s)."),
        }
    }

    pub fn paste_credentials_applied(&self, n: usize) -> String {
        match current_language() {
            Language::En => format!("Filled {n} field(s) from clipboard."),
            Language::PtBr => format!("{n} campo(s) preenchido(s) da área de transferência."),
            Language::Es => format!("Se completaron {n} campo(s) desde el portapapeles."),
        }
    }

    pub fn copied_to_clipboard(&self, label: &str) -> String {
        match current_language() {
            Language::En => format!("{label} copied to clipboard."),
            Language::PtBr => format!("{label} copiado para a área de transferência."),
            Language::Es => format!("{label} copiado al portapapeles."),
        }
    }

    pub fn download_selected_menu(&self, n: usize) -> String {
        match current_language() {
            Language::En => format!("Download Selected ({n})..."),
            Language::PtBr => format!("Baixar selecionados ({n})..."),
            Language::Es => format!("Descargar seleccionados ({n})..."),
        }
    }

    pub fn delete_selected_menu(&self, n: usize) -> String {
        match current_language() {
            Language::En => format!("Delete Selected ({n})"),
            Language::PtBr => format!("Excluir selecionados ({n})"),
            Language::Es => format!("Eliminar seleccionados ({n})"),
        }
    }

    pub fn uploads_queued(&self, n: usize) -> String {
        match current_language() {
            Language::En => format!("{n} upload(s) queued."),
            Language::PtBr => format!("{n} envio(s) na fila."),
            Language::Es => format!("{n} subida(s) en cola."),
        }
    }

    pub fn folder_uploads_queued(&self, n: usize) -> String {
        match current_language() {
            Language::En => format!("{n} file(s) from folder queued for upload."),
            Language::PtBr => format!("{n} arquivo(s) da pasta na fila para envio."),
            Language::Es => format!("{n} archivo(s) de la carpeta en cola para subir."),
        }
    }

    pub fn downloads_queued(&self, n: usize) -> String {
        match current_language() {
            Language::En => format!("{n} download(s) queued."),
            Language::PtBr => format!("{n} download(s) na fila."),
            Language::Es => format!("{n} descarga(s) en cola."),
        }
    }

    pub fn bucket_downloads_queued(&self, n: usize) -> String {
        match current_language() {
            Language::En => format!("{n} download(s) from bucket queued."),
            Language::PtBr => format!("{n} download(s) do bucket na fila."),
            Language::Es => format!("{n} descarga(s) del bucket en cola."),
        }
    }

    pub fn delete_objects_desc(&self, n: usize) -> String {
        match current_language() {
            Language::En => format!(
                "Are you sure you want to delete {n} item(s)? Folders will be deleted recursively."
            ),
            Language::PtBr => format!(
                "Tem certeza que deseja excluir {n} item(ns)? Pastas serão excluídas recursivamente."
            ),
            Language::Es => format!(
                "¿Seguro que deseas eliminar {n} elemento(s)? Las carpetas se eliminarán recursivamente."
            ),
        }
    }

    pub fn objects_deleted(&self, n: usize) -> String {
        match current_language() {
            Language::En => format!("{n} object(s) deleted."),
            Language::PtBr => format!("{n} objeto(s) excluído(s)."),
            Language::Es => format!("{n} objeto(s) eliminado(s)."),
        }
    }

    pub fn item_count_summary(
        &self,
        selected_count: usize,
        selected_bytes_fmt: Option<&str>,
        visible_count: usize,
        root_count: usize,
        in_bucket: bool,
    ) -> String {
        match current_language() {
            Language::En => {
                if selected_count > 0 {
                    if let Some(bytes) = selected_bytes_fmt {
                        format!("{selected_count} selected ({bytes}) • {visible_count} visible")
                    } else {
                        format!("{selected_count} selected • {visible_count} visible")
                    }
                } else if !in_bucket && visible_count == root_count {
                    format!("{root_count} bucket(s)")
                } else {
                    format!("{visible_count} visible")
                }
            }
            Language::PtBr => {
                if selected_count > 0 {
                    if let Some(bytes) = selected_bytes_fmt {
                        format!(
                            "{selected_count} selecionado(s) ({bytes}) • {visible_count} visível(is)"
                        )
                    } else {
                        format!("{selected_count} selecionado(s) • {visible_count} visível(is)")
                    }
                } else if !in_bucket && visible_count == root_count {
                    format!("{root_count} bucket(s)")
                } else {
                    format!("{visible_count} visível(is)")
                }
            }
            Language::Es => {
                if selected_count > 0 {
                    if let Some(bytes) = selected_bytes_fmt {
                        format!(
                            "{selected_count} seleccionado(s) ({bytes}) • {visible_count} visible(s)"
                        )
                    } else {
                        format!("{selected_count} seleccionado(s) • {visible_count} visible(s)")
                    }
                } else if !in_bucket && visible_count == root_count {
                    format!("{root_count} bucket(s)")
                } else {
                    format!("{visible_count} visible(s)")
                }
            }
        }
    }

    pub fn transfers_tab_title(&self, active: usize, paused: usize) -> String {
        match current_language() {
            Language::En => {
                if active > 0 {
                    format!("Transfers ({active} active)")
                } else if paused > 0 {
                    format!("Transfers ({paused} paused)")
                } else {
                    self.transfers_title.to_string()
                }
            }
            Language::PtBr => {
                if active > 0 {
                    format!("Transferências ({active} ativa(s))")
                } else if paused > 0 {
                    format!("Transferências ({paused} pausada(s))")
                } else {
                    self.transfers_title.to_string()
                }
            }
            Language::Es => {
                if active > 0 {
                    format!("Transferencias ({active} activa(s))")
                } else if paused > 0 {
                    format!("Transferencias ({paused} pausada(s))")
                } else {
                    self.transfers_title.to_string()
                }
            }
        }
    }

    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub fn tray_tooltip_active(
        &self,
        running: usize,
        queued: usize,
        speed: &str,
        pct: Option<u32>,
    ) -> String {
        let pct_part = pct.map(|p| format!(" • {p}%")).unwrap_or_default();
        match current_language() {
            Language::En => {
                let q = if queued > 0 {
                    format!(", {queued} queued")
                } else {
                    String::new()
                };
                format!("s3fast — {running} active{q} ({speed}{pct_part})")
            }
            Language::PtBr => {
                let q = if queued > 0 {
                    format!(", {queued} na fila")
                } else {
                    String::new()
                };
                format!("s3fast — {running} ativa(s){q} ({speed}{pct_part})")
            }
            Language::Es => {
                let q = if queued > 0 {
                    format!(", {queued} en cola")
                } else {
                    String::new()
                };
                format!("s3fast — {running} activa(s){q} ({speed}{pct_part})")
            }
        }
    }

    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub fn tray_tooltip_queued(&self, queued: usize) -> String {
        match current_language() {
            Language::En => format!("s3fast — {queued} transfer(s) queued"),
            Language::PtBr => format!("s3fast — {queued} transferência(s) na fila"),
            Language::Es => format!("s3fast — {queued} transferencia(s) en cola"),
        }
    }

    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub fn tray_tooltip_paused(&self, paused: usize) -> String {
        match current_language() {
            Language::En => format!("s3fast — {paused} transfer(s) paused"),
            Language::PtBr => format!("s3fast — {paused} transferência(s) pausada(s)"),
            Language::Es => format!("s3fast — {paused} transferencia(s) pausada(s)"),
        }
    }

    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub fn tray_header_running(
        &self,
        running: usize,
        queued: usize,
        speed: &str,
        pct: Option<u32>,
    ) -> String {
        let pct_part = pct.map(|p| format!(" ({p}%)")).unwrap_or_default();
        match current_language() {
            Language::En => {
                if queued > 0 {
                    format!("Active: {running} running, {queued} queued — {speed}{pct_part}")
                } else {
                    format!("Active: {running} running — {speed}{pct_part}")
                }
            }
            Language::PtBr => {
                if queued > 0 {
                    format!("Ativas: {running} em andamento, {queued} na fila — {speed}{pct_part}")
                } else {
                    format!("Ativas: {running} em andamento — {speed}{pct_part}")
                }
            }
            Language::Es => {
                if queued > 0 {
                    format!("Activas: {running} en curso, {queued} en cola — {speed}{pct_part}")
                } else {
                    format!("Activas: {running} en curso — {speed}{pct_part}")
                }
            }
        }
    }

    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub fn tray_header_queued(&self, queued: usize) -> String {
        match current_language() {
            Language::En => format!("Queued: {queued} transfer(s)"),
            Language::PtBr => format!("Na fila: {queued} transferência(s)"),
            Language::Es => format!("En cola: {queued} transferencia(s)"),
        }
    }

    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub fn tray_header_paused(&self, paused: usize) -> String {
        match current_language() {
            Language::En => format!("Paused: {paused} transfer(s)"),
            Language::PtBr => format!("Pausadas: {paused} transferência(s)"),
            Language::Es => format!("Pausadas: {paused} transferencia(s)"),
        }
    }

    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub fn tray_and_more(&self, n: usize) -> String {
        match current_language() {
            Language::En => format!("  ... and {n} more"),
            Language::PtBr => format!("  ... e mais {n}"),
            Language::Es => format!("  ... y {n} más"),
        }
    }

    pub fn settings_import_selected(&self, n: usize) -> String {
        match current_language() {
            Language::En => format!("Import Selected ({n})"),
            Language::PtBr => format!("Importar Selecionados ({n})"),
            Language::Es => format!("Importar Seleccionados ({n})"),
        }
    }

    pub fn settings_confirm_remove_inline(&self, name: &str) -> String {
        match current_language() {
            Language::En => format!("Remove \"{name}\"?"),
            Language::PtBr => format!("Remover \"{name}\"?"),
            Language::Es => format!("¿Quitar \"{name}\"?"),
        }
    }

    pub fn connection_ok(&self, buckets: usize) -> String {
        match current_language() {
            Language::En => format!("Connected — {buckets} bucket(s) accessible."),
            Language::PtBr => format!("Conectado — {buckets} bucket(s) acessível(is)."),
            Language::Es => format!("Conectado — {buckets} bucket(s) accesible(s)."),
        }
    }

    pub fn delete_bucket_desc(&self, name: &str) -> String {
        match current_language() {
            Language::En => {
                format!("Delete bucket \"{name}\"? The bucket must be completely empty first.")
            }
            Language::PtBr => {
                format!("Excluir o bucket \"{name}\"? O bucket precisa estar completamente vazio.")
            }
            Language::Es => {
                format!("¿Eliminar el bucket \"{name}\"? El bucket debe estar completamente vacío.")
            }
        }
    }

    pub fn presigned_url_copied_custom(&self, expiry: &str) -> String {
        match current_language() {
            Language::En => format!("Presigned URL ({expiry}) copied to clipboard."),
            Language::PtBr => {
                format!("URL assinada ({expiry}) copiada para a área de transferência.")
            }
            Language::Es => format!("URL prefirmada ({expiry}) copiada al portapapeles."),
        }
    }

    pub fn drop_files_queued(&self, n: usize) -> String {
        match current_language() {
            Language::En => format!("{n} dropped file(s) queued for upload."),
            Language::PtBr => format!("{n} arquivo(s) solto(s) adicionado(s) à fila de envio."),
            Language::Es => format!("{n} archivo(s) soltado(s) en cola para subir."),
        }
    }

    pub fn update_up_to_date(&self, ver: &str) -> String {
        match current_language() {
            Language::En => format!("You are up to date (v{ver})."),
            Language::PtBr => format!("Você já está na versão mais recente (v{ver})."),
            Language::Es => format!("Ya tienes la última versión (v{ver})."),
        }
    }

    pub fn update_available_summary(&self, cur: &str, latest: &str) -> String {
        match current_language() {
            Language::En => format!("Update available: v{cur} → v{latest}"),
            Language::PtBr => format!("Atualização disponível: v{cur} → v{latest}"),
            Language::Es => format!("Actualización disponible: v{cur} → v{latest}"),
        }
    }

    pub fn update_current_version(&self, ver: &str) -> String {
        match current_language() {
            Language::En => format!("Current version: v{ver}"),
            Language::PtBr => format!("Versão atual: v{ver}"),
            Language::Es => format!("Versión actual: v{ver}"),
        }
    }
}

static EN: Strings = Strings {
    app_window_title: "s3fast — High-Speed Multi-Account Storage Browser",
    cancel: "Cancel",
    save: "Save",
    create: "Create",
    delete: "Delete",
    remove: "Remove",
    retry: "Retry",
    dismiss: "Dismiss",
    clear: "Clear",
    close: "Close",
    none: "None",
    language: "Language",

    settings_title: "Settings",
    settings_tab_general: "General",
    settings_tab_accounts: "Accounts",
    settings_appearance: "Appearance",
    settings_appearance_desc: "Choose between dark and light interface themes.",
    theme_dark: "Dark",
    theme_light: "Light",
    settings_language_desc: "Choose the language for the interface and system tray.",
    settings_transfers: "Transfers & Performance",
    settings_max_concurrent_transfers: "Max concurrent transfers",
    settings_max_concurrent_parts: "Max concurrent parts per file",
    settings_chunk_size: "Transfer part size",
    settings_max_retries: "Max retries per part",
    settings_transfers_hint: "Chunk size, parts, and retries apply immediately to new transfers; concurrent transfers applies after restart.",
    settings_open_config_dir: "Open Config Folder",
    settings_accounts_desc: "Create, edit, remove, or import your storage accounts.",
    settings_back_to_accounts: "Back to Accounts",
    settings_already_exists: "Already exists",
    settings_select_at_least_one: "Select at least one profile to import.",
    settings_behavior: "Behavior & Security",
    settings_minimize_to_tray: "Keep running in system tray when closing window",
    settings_minimize_to_tray_desc: "Active transfers continue in the background; quit from the tray icon.",
    settings_keyring_active: "Credentials are stored exclusively in your operating system keyring.",
    settings_keyring_unavailable: "System credential store is unavailable — accounts cannot be saved.",

    test_connection: "Test Connection",
    testing_connection: "Testing...",
    connection_failed: "Connection failed",

    new_bucket: "New Bucket",
    new_bucket_title: "Create Bucket",
    bucket_name_placeholder: "my-unique-bucket-name",
    err_enter_bucket_name: "Please enter a bucket name.",
    bucket_created: "Bucket created.",
    failed_to_create_bucket: "Failed to create bucket",
    delete_bucket: "Delete Bucket",
    bucket_deleted: "Bucket deleted.",
    failed_to_delete_bucket: "Failed to delete bucket",
    rename_move_menu: "Rename / Move...",
    copy_to_menu: "Copy To...",
    rename_move_title: "Rename / Move Object",
    copy_object_title: "Copy Object",
    destination_bucket_label: "Destination Bucket",
    destination_key_label: "Destination Key",
    move_action: "Move",
    copy_action: "Copy",
    object_moved: "Object moved.",
    object_copied: "Object copied.",
    failed_to_move: "Failed to move object",
    failed_to_copy: "Failed to copy object",
    err_enter_destination: "Please enter destination bucket and key.",
    properties_preview_menu: "Properties & Preview",
    properties_title: "Object Properties",
    prop_content_type: "Content-Type",
    prop_etag: "ETag",
    prop_cache_control: "Cache-Control",
    prop_version_id: "Version ID",
    prop_custom_metadata: "Custom Metadata",
    preview_section: "Preview (first 64 KB)",
    preview_load_btn: "Load Preview",
    preview_binary_notice: "Binary file — inline preview is only available for text files.",
    presign_dialog_title: "Generate Presigned URL",
    presign_expiry_label: "Expiration",
    presign_generate_copy: "Generate & Copy",
    expiry_15m: "15 min",
    expiry_1h: "1 hour",
    expiry_6h: "6 hours",
    expiry_24h: "24 hours",
    expiry_7d: "7 days",
    remote_prefix_tooltip: "Query remote prefix directly on the server",
    remote_prefix_btn: "Remote Prefix",

    updates_section: "Updates",
    settings_updates_desc: "Check for new releases and configure automatic update checks.",
    auto_check_updates: "Automatically check for updates on startup",
    check_for_updates: "Check for Updates",
    checking_for_updates: "Checking...",
    update_dialog_title: "Software Update",
    update_release_notes: "Release Notes",
    update_no_notes: "No release notes provided.",
    update_sha256_verified: "Download integrity is verified automatically before installing.",
    update_download_install: "Download & Install",
    update_downloading: "Downloading update...",
    update_installing: "Verifying & restarting...",
    update_open_github: "Open on GitHub",
    update_later: "Later",
    update_view_btn: "View & Update",
    update_no_asset_manual: "No automatic package was found for this platform. Please download manually from GitHub.",
    update_available_tooltip: "New version available — click to update",

    home_title: "Home",
    welcome_subtitle: "Select an account to browse buckets and folders, or add a new account.",
    quick_open_account: "Quick Open Account",
    add_account: "Add Account",
    welcome_tips: "Tips: Double-click buckets/folders to expand • Right-click for actions • Ctrl+F Filter • F5 Refresh • Ctrl+W Close Tab",

    sidebar_title: "Accounts",
    new_s3_account: "New Account",
    edit_s3_account: "Edit Account",
    no_accounts_configured: "No accounts configured",
    open_side_by_side_tooltip: "Open side by side (Split View)",
    edit_account_tooltip: "Edit account",
    duplicate_account_tooltip: "Duplicate account",
    account_copy_suffix: "Copy",
    remove_account_tooltip: "Remove account",
    remove_account_title: "Remove Account",
    account_removed: "Account removed.",
    failed_to_remove_account: "Failed to remove account",
    account_singular: "account",
    account_plural: "accounts",

    provider_label: "Provider",
    paste_credentials: "Paste Credentials",
    paste_credentials_tooltip: "Auto-fill from clipboard (AWS SSO, env vars, INI, IAM CSV, or JSON)",
    paste_credentials_empty: "No recognizable credentials found in clipboard.",
    advanced_options: "Advanced Options",
    endpoint_label: "Endpoint",
    r2_endpoint_label: "Account ID or Endpoint",
    r2_endpoint_placeholder: "<account-id> or https://<account-id>.r2.cloudflarestorage.com",
    import_accounts_btn: "Import",
    import_accounts_title: "Import Accounts",
    import_source_aws: "AWS CLI",
    import_source_rclone: "rclone",
    import_source_winscp: "WinSCP",
    import_source_csv: "AWS IAM CSV",
    import_choose_file: "Choose File...",
    import_pick_source_hint: "Select a source above to scan or choose a file to import.",
    import_none_found_source: "No accounts with credentials found in this source.",
    account_name_label: "Account Name",
    account_name_placeholder: "e.g. Production AWS / R2 Assets",
    access_key_label: "Access Key ID",
    access_key_placeholder: "AKIA...",
    secret_key_label: "Secret Access Key",
    secret_key_placeholder: "Secret Access Key",
    region_label: "Region",
    custom_endpoint_label: "Custom Endpoint (optional for AWS)",
    session_token_label: "Session Token (optional)",
    session_token_placeholder: "Optional (STS / SSO)",
    color_tag_label: "Color Tag",
    force_path_style_label: "Force Path Style (recommended for MinIO / local endpoints)",
    err_enter_account_name: "Please enter an account name.",
    err_enter_access_key: "Please enter an Access Key ID.",
    err_enter_secret_key: "Please enter a Secret Access Key.",
    account_saved_notice: "Account saved.",
    failed_to_save: "Failed to save",
    failed_to_read_aws: "Failed to read AWS profiles",
    failed_to_import_profile: "Failed to import",
    aws_default: "AWS default",
    new_folder_title: "New Folder",
    folder_name_label: "Folder name",
    folder_name_placeholder: "folder-name",
    err_enter_folder_name: "Please enter a folder name.",

    col_name: "Name",
    col_size: "Size",
    col_modified: "Modified",
    col_region_class: "Region / Class",
    col_actions: "Actions",
    expand: "Expand",
    collapse: "Collapse",
    focus_bucket_in_tab: "Focus Bucket in Tab",
    focus_folder_in_tab: "Focus Folder in Tab",
    open_in_new_tab: "Open in New Tab",
    open_in_split_view: "Open in Split View",
    download_bucket_menu: "Download Bucket...",
    download_folder_menu: "Download Folder...",
    download_menu: "Download...",
    download_as_menu: "Download As...",
    upload_files_here: "Upload Files Here...",
    upload_folder_here: "Upload Folder Here...",
    new_folder_here: "New Folder Here...",
    refresh_bucket: "Refresh Bucket",
    refresh_folder: "Refresh Folder",
    copy_bucket_name: "Copy Bucket Name",
    copy_s3_prefix: "Copy Path Prefix",
    copy_s3_key: "Copy Object Path",
    copy_s3_uri: "Copy URI",
    bucket_name_label: "Bucket name",
    s3_prefix_label: "Path prefix",
    s3_key_label: "Object path",
    s3_uri_label: "URI",
    delete_folder: "Delete Folder",
    empty_buckets: "No buckets found in this account.",
    empty_objects: "Empty folder or no objects match the filter.",
    loading: "Loading...",
    empty_folder: "Empty folder",
    load_more_objects: "Load more objects...",
    download_bucket_tooltip: "Download bucket",
    download_folder_tooltip: "Download folder",
    download: "Download",
    delete_folder_tooltip: "Delete folder",
    filter_placeholder: "Filter by name... (Ctrl+F)",
    refresh_tree_tooltip: "Refresh",
    open_split_tab_tooltip: "Open new tab in Split View",
    parent_folder_tooltip: "Parent folder",
    copy_current_s3_uri_tooltip: "Copy current URI",
    upload_files: "Upload Files",
    upload_folder: "Upload Folder",
    new_folder: "New Folder",
    presigned_url: "Presigned URL",
    collapse_all: "Collapse All",
    collapse_all_tooltip: "Collapse all expanded folders",
    clear_selection_tooltip: "Clear selection (Esc)",
    warn_select_bucket_or_folder: "Select or expand a bucket or folder first.",
    warn_select_download: "Select at least one bucket, folder, or file to download.",
    warn_select_file_presign: "Select a file to generate a Presigned URL.",
    warn_select_delete: "Select at least one file or folder to delete.",
    download_queued: "Download queued.",
    folder_created: "Folder created.",
    failed_to_create_folder: "Failed to create folder",
    failed_to_presign: "Failed to generate Presigned URL",
    delete_objects_title: "Delete Objects",
    failed_to_delete: "Failed to delete",

    transfers_title: "Transfers",
    resume_all: "Resume All",
    pause_all: "Pause All",
    retry_failed: "Retry Failed",
    clear_completed: "Clear Completed",
    filter_all: "All",
    filter_active: "Active",
    filter_paused: "Paused",
    filter_completed: "Completed",
    filter_failed: "Failed",
    total_speed_label: "Total speed",
    no_transfers_yet: "No transfers yet. Right-click any file, folder, or bucket to download.",
    no_transfers_filter: "No transfers match this filter.",
    status_queued: "Queued",
    status_paused: "Paused",
    status_completed: "Completed",
    status_cancelled: "Cancelled",
    status_error_prefix: "Error",
    eta_label: "ETA",
    parts_word: "parts",
    show_in_explorer: "Show in Explorer",
    pause: "Pause",
    resume: "Resume",

    tray_idle_tooltip: "s3fast — Storage Browser (Idle)",
    tray_idle_header: "Idle — No active transfers",
    tray_show_app: "Show s3fast",
    tray_resume_all: "Resume All Transfers",
    tray_pause_all: "Pause All Transfers",
    tray_quit_app: "Quit s3fast",
};

static PT_BR: Strings = Strings {
    app_window_title: "s3fast — Navegador de Armazenamento Multi-Conta",
    cancel: "Cancelar",
    save: "Salvar",
    create: "Criar",
    delete: "Excluir",
    remove: "Remover",
    retry: "Tentar novamente",
    dismiss: "Dispensar",
    clear: "Limpar",
    close: "Fechar",
    none: "Nenhuma",
    language: "Idioma",

    settings_title: "Configurações",
    settings_tab_general: "Geral",
    settings_tab_accounts: "Contas",
    settings_appearance: "Aparência",
    settings_appearance_desc: "Escolha entre o tema escuro e o tema claro.",
    theme_dark: "Escuro",
    theme_light: "Claro",
    settings_language_desc: "Escolha o idioma da interface e do ícone na bandeja.",
    settings_transfers: "Transferências e Desempenho",
    settings_max_concurrent_transfers: "Transferências simultâneas",
    settings_max_concurrent_parts: "Partes simultâneas por arquivo",
    settings_chunk_size: "Tamanho de cada parte",
    settings_max_retries: "Máximo de tentativas por parte",
    settings_transfers_hint: "Tamanho da parte, partes simultâneas e tentativas valem imediatamente; transferências simultâneas vale após reiniciar.",
    settings_open_config_dir: "Pasta de Config",
    settings_accounts_desc: "Crie, edite, remova ou importe suas contas de armazenamento.",
    settings_back_to_accounts: "Voltar às Contas",
    settings_already_exists: "Já existe",
    settings_select_at_least_one: "Selecione ao menos um perfil para importar.",
    settings_behavior: "Comportamento e Segurança",
    settings_minimize_to_tray: "Manter na bandeja do sistema ao fechar a janela",
    settings_minimize_to_tray_desc: "Transferências ativas continuam em segundo plano; feche pelo ícone da bandeja.",
    settings_keyring_active: "Credenciais armazenadas exclusivamente no cofre do sistema operacional.",
    settings_keyring_unavailable: "Cofre do sistema indisponível — não é possível salvar contas.",

    test_connection: "Testar Conexão",
    testing_connection: "Testando...",
    connection_failed: "Falha na conexão",

    new_bucket: "Novo Bucket",
    new_bucket_title: "Criar Bucket",
    bucket_name_placeholder: "meu-bucket-unico",
    err_enter_bucket_name: "Informe um nome para o bucket.",
    bucket_created: "Bucket criado.",
    failed_to_create_bucket: "Falha ao criar bucket",
    delete_bucket: "Excluir Bucket",
    bucket_deleted: "Bucket excluído.",
    failed_to_delete_bucket: "Falha ao excluir bucket",
    rename_move_menu: "Renomear / Mover...",
    copy_to_menu: "Copiar Para...",
    rename_move_title: "Renomear / Mover Objeto",
    copy_object_title: "Copiar Objeto",
    destination_bucket_label: "Bucket de Destino",
    destination_key_label: "Chave de Destino",
    move_action: "Mover",
    copy_action: "Copiar",
    object_moved: "Objeto movido.",
    object_copied: "Objeto copiado.",
    failed_to_move: "Falha ao mover objeto",
    failed_to_copy: "Falha ao copiar objeto",
    err_enter_destination: "Informe o bucket e a chave de destino.",
    properties_preview_menu: "Propriedades e Prévia",
    properties_title: "Propriedades do Objeto",
    prop_content_type: "Content-Type",
    prop_etag: "ETag",
    prop_cache_control: "Cache-Control",
    prop_version_id: "ID da Versão",
    prop_custom_metadata: "Metadados Customizados",
    preview_section: "Pré-visualização (primeiros 64 KB)",
    preview_load_btn: "Carregar Prévia",
    preview_binary_notice: "Arquivo binário — a pré-visualização só está disponível para arquivos de texto.",
    presign_dialog_title: "Gerar URL Assinada",
    presign_expiry_label: "Expiração",
    presign_generate_copy: "Gerar e Copiar",
    expiry_15m: "15 min",
    expiry_1h: "1 hora",
    expiry_6h: "6 horas",
    expiry_24h: "24 horas",
    expiry_7d: "7 dias",
    remote_prefix_tooltip: "Buscar prefixo remoto diretamente no servidor",
    remote_prefix_btn: "Prefixo Remoto",

    updates_section: "Atualizações",
    settings_updates_desc: "Verifique novas versões e configure a checagem automática.",
    auto_check_updates: "Verificar atualizações automaticamente ao abrir",
    check_for_updates: "Verificar Atualizações",
    checking_for_updates: "Verificando...",
    update_dialog_title: "Atualização Disponível",
    update_release_notes: "Notas da Versão",
    update_no_notes: "Nenhuma nota de versão informada.",
    update_sha256_verified: "A integridade do download é verificada automaticamente antes de instalar.",
    update_download_install: "Baixar e Instalar",
    update_downloading: "Baixando atualização...",
    update_installing: "Verificando e reiniciando...",
    update_open_github: "Abrir no GitHub",
    update_later: "Depois",
    update_view_btn: "Ver e Atualizar",
    update_no_asset_manual: "Nenhum pacote automático encontrado para esta plataforma. Baixe manualmente pelo GitHub.",
    update_available_tooltip: "Nova versão disponível — clique para atualizar",

    home_title: "Início",
    welcome_subtitle: "Selecione uma conta para explorar buckets e pastas, ou adicione uma nova conta.",
    quick_open_account: "Acesso Rápido",
    add_account: "Adicionar Conta",
    welcome_tips: "Dicas: Duplo clique em buckets/pastas para expandir • Botão direito para ações • Ctrl+F Filtrar • F5 Atualizar • Ctrl+W Fechar aba",

    sidebar_title: "Contas",
    new_s3_account: "Nova Conta",
    edit_s3_account: "Editar Conta",
    no_accounts_configured: "Nenhuma conta configurada",
    open_side_by_side_tooltip: "Abrir lado a lado (Tela dividida)",
    edit_account_tooltip: "Editar conta",
    duplicate_account_tooltip: "Duplicar conta",
    account_copy_suffix: "Cópia",
    remove_account_tooltip: "Remover conta",
    remove_account_title: "Remover Conta",
    account_removed: "Conta removida.",
    failed_to_remove_account: "Falha ao remover conta",
    account_singular: "conta",
    account_plural: "contas",

    provider_label: "Provedor",
    paste_credentials: "Colar Credenciais",
    paste_credentials_tooltip: "Preencher da área de transferência (AWS SSO, env, INI, CSV IAM ou JSON)",
    paste_credentials_empty: "Nenhuma credencial reconhecida na área de transferência.",
    advanced_options: "Opções Avançadas",
    endpoint_label: "Endpoint",
    r2_endpoint_label: "Account ID ou Endpoint",
    r2_endpoint_placeholder: "<account-id> ou https://<account-id>.r2.cloudflarestorage.com",
    import_accounts_btn: "Importar",
    import_accounts_title: "Importar Contas",
    import_source_aws: "AWS CLI",
    import_source_rclone: "rclone",
    import_source_winscp: "WinSCP",
    import_source_csv: "CSV AWS IAM",
    import_choose_file: "Escolher Arquivo...",
    import_pick_source_hint: "Selecione uma fonte acima para escanear ou escolha um arquivo para importar.",
    import_none_found_source: "Nenhuma conta com credenciais encontrada nesta fonte.",
    account_name_label: "Nome da Conta",
    account_name_placeholder: "ex: Produção AWS / R2 Assets",
    access_key_label: "Access Key ID",
    access_key_placeholder: "AKIA...",
    secret_key_label: "Secret Access Key",
    secret_key_placeholder: "Chave secreta de acesso",
    region_label: "Região",
    custom_endpoint_label: "Endpoint Personalizado (opcional para AWS)",
    session_token_label: "Token de Sessão (opcional)",
    session_token_placeholder: "Opcional (STS / SSO)",
    color_tag_label: "Cor de Identificação",
    force_path_style_label: "Forçar Path Style (recomendado para MinIO / endpoints locais)",
    err_enter_account_name: "Informe um nome para a conta.",
    err_enter_access_key: "Informe a Access Key ID.",
    err_enter_secret_key: "Informe a Secret Access Key.",
    account_saved_notice: "Conta salva.",
    failed_to_save: "Falha ao salvar",
    failed_to_read_aws: "Falha ao ler perfis AWS",
    failed_to_import_profile: "Falha ao importar",
    aws_default: "Padrão AWS",
    new_folder_title: "Nova Pasta",
    folder_name_label: "Nome da pasta",
    folder_name_placeholder: "nome-da-pasta",
    err_enter_folder_name: "Informe um nome para a pasta.",

    col_name: "Nome",
    col_size: "Tamanho",
    col_modified: "Modificado",
    col_region_class: "Região / Classe",
    col_actions: "Ações",
    expand: "Expandir",
    collapse: "Recolher",
    focus_bucket_in_tab: "Focar Bucket nesta Aba",
    focus_folder_in_tab: "Focar Pasta nesta Aba",
    open_in_new_tab: "Abrir em Nova Aba",
    open_in_split_view: "Abrir em Tela Dividida",
    download_bucket_menu: "Baixar Bucket...",
    download_folder_menu: "Baixar Pasta...",
    download_menu: "Baixar...",
    download_as_menu: "Baixar Como...",
    upload_files_here: "Enviar Arquivos Aqui...",
    upload_folder_here: "Enviar Pasta Aqui...",
    new_folder_here: "Nova Pasta Aqui...",
    refresh_bucket: "Atualizar Bucket",
    refresh_folder: "Atualizar Pasta",
    copy_bucket_name: "Copiar Nome do Bucket",
    copy_s3_prefix: "Copiar Prefixo",
    copy_s3_key: "Copiar Caminho",
    copy_s3_uri: "Copiar URI",
    bucket_name_label: "Nome do bucket",
    s3_prefix_label: "Prefixo",
    s3_key_label: "Caminho",
    s3_uri_label: "URI",
    delete_folder: "Excluir Pasta",
    empty_buckets: "Nenhum bucket encontrado nesta conta.",
    empty_objects: "Pasta vazia ou nenhum objeto corresponde ao filtro.",
    loading: "Carregando...",
    empty_folder: "Pasta vazia",
    load_more_objects: "Carregar mais objetos...",
    download_bucket_tooltip: "Baixar bucket",
    download_folder_tooltip: "Baixar pasta",
    download: "Baixar",
    delete_folder_tooltip: "Excluir pasta",
    filter_placeholder: "Filtrar por nome... (Ctrl+F)",
    refresh_tree_tooltip: "Atualizar",
    open_split_tab_tooltip: "Abrir nova aba em Tela Dividida",
    parent_folder_tooltip: "Pasta anterior",
    copy_current_s3_uri_tooltip: "Copiar URI atual",
    upload_files: "Enviar Arquivos",
    upload_folder: "Enviar Pasta",
    new_folder: "Nova Pasta",
    presigned_url: "URL Assinada",
    collapse_all: "Recolher Tudo",
    collapse_all_tooltip: "Recolher todas as pastas expandidas",
    clear_selection_tooltip: "Limpar seleção (Esc)",
    warn_select_bucket_or_folder: "Selecione ou expanda um bucket ou pasta primeiro.",
    warn_select_download: "Selecione ao menos um bucket, pasta ou arquivo para baixar.",
    warn_select_file_presign: "Selecione um arquivo para gerar uma URL assinada.",
    warn_select_delete: "Selecione ao menos um arquivo ou pasta para excluir.",
    download_queued: "Download adicionado à fila.",
    folder_created: "Pasta criada.",
    failed_to_create_folder: "Falha ao criar pasta",
    failed_to_presign: "Falha ao gerar URL assinada",
    delete_objects_title: "Excluir Objetos",
    failed_to_delete: "Falha ao excluir",

    transfers_title: "Transferências",
    resume_all: "Retomar Tudo",
    pause_all: "Pausar Tudo",
    retry_failed: "Reenviar Falhas",
    clear_completed: "Limpar Concluídas",
    filter_all: "Todas",
    filter_active: "Ativas",
    filter_paused: "Pausadas",
    filter_completed: "Concluídas",
    filter_failed: "Falhas",
    total_speed_label: "Velocidade total",
    no_transfers_yet: "Nenhuma transferência ainda. Clique com o botão direito em qualquer arquivo, pasta ou bucket para baixar.",
    no_transfers_filter: "Nenhuma transferência corresponde a este filtro.",
    status_queued: "Na fila",
    status_paused: "Pausado",
    status_completed: "Concluído",
    status_cancelled: "Cancelado",
    status_error_prefix: "Erro",
    eta_label: "Restante",
    parts_word: "partes",
    show_in_explorer: "Mostrar no Explorador",
    pause: "Pausar",
    resume: "Retomar",

    tray_idle_tooltip: "s3fast — Navegador de Armazenamento (Ocioso)",
    tray_idle_header: "Ocioso — Sem transferências ativas",
    tray_show_app: "Mostrar s3fast",
    tray_resume_all: "Retomar Todas as Transferências",
    tray_pause_all: "Pausar Todas as Transferências",
    tray_quit_app: "Sair do s3fast",
};

static ES: Strings = Strings {
    app_window_title: "s3fast — Explorador de Almacenamiento Multi-Cuenta",
    cancel: "Cancelar",
    save: "Guardar",
    create: "Crear",
    delete: "Eliminar",
    remove: "Quitar",
    retry: "Reintentar",
    dismiss: "Cerrar",
    clear: "Limpiar",
    close: "Cerrar",
    none: "Ninguno",
    language: "Idioma",

    settings_title: "Ajustes",
    settings_tab_general: "General",
    settings_tab_accounts: "Cuentas",
    settings_appearance: "Apariencia",
    settings_appearance_desc: "Elige entre el tema oscuro y el tema claro.",
    theme_dark: "Oscuro",
    theme_light: "Claro",
    settings_language_desc: "Elige el idioma de la interfaz y de la bandeja del sistema.",
    settings_transfers: "Transferencias y Rendimiento",
    settings_max_concurrent_transfers: "Transferencias simultáneas",
    settings_max_concurrent_parts: "Partes simultáneas por archivo",
    settings_chunk_size: "Tamaño de cada parte",
    settings_max_retries: "Máximo de reintentos por parte",
    settings_transfers_hint: "Tamaño de parte, partes simultáneas y reintentos aplican de inmediato; transferencias simultáneas aplica tras reiniciar.",
    settings_open_config_dir: "Carpeta de Config",
    settings_accounts_desc: "Crea, edita, quita o importa tus cuentas de almacenamiento.",
    settings_back_to_accounts: "Volver a Cuentas",
    settings_already_exists: "Ya existe",
    settings_select_at_least_one: "Selecciona al menos un perfil para importar.",
    settings_behavior: "Comportamiento y Seguridad",
    settings_minimize_to_tray: "Mantener en la bandeja del sistema al cerrar la ventana",
    settings_minimize_to_tray_desc: "Las transferencias activas continúan en segundo plano; sal desde el icono de la bandeja.",
    settings_keyring_active: "Credenciales almacenadas exclusivamente en el llavero del sistema operativo.",
    settings_keyring_unavailable: "Almacén del sistema no disponible — no se pueden guardar cuentas.",

    test_connection: "Probar Conexión",
    testing_connection: "Probando...",
    connection_failed: "Error de conexión",

    new_bucket: "Nuevo Bucket",
    new_bucket_title: "Crear Bucket",
    bucket_name_placeholder: "mi-bucket-unico",
    err_enter_bucket_name: "Ingresa un nombre para el bucket.",
    bucket_created: "Bucket creado.",
    failed_to_create_bucket: "Error al crear bucket",
    delete_bucket: "Eliminar Bucket",
    bucket_deleted: "Bucket eliminado.",
    failed_to_delete_bucket: "Error al eliminar bucket",
    rename_move_menu: "Renombrar / Mover...",
    copy_to_menu: "Copiar A...",
    rename_move_title: "Renombrar / Mover Objeto",
    copy_object_title: "Copiar Objeto",
    destination_bucket_label: "Bucket de Destino",
    destination_key_label: "Clave de Destino",
    move_action: "Mover",
    copy_action: "Copiar",
    object_moved: "Objeto movido.",
    object_copied: "Objeto copiado.",
    failed_to_move: "Error al mover objeto",
    failed_to_copy: "Error al copiar objeto",
    err_enter_destination: "Ingresa el bucket y la clave de destino.",
    properties_preview_menu: "Propiedades y Vista Previa",
    properties_title: "Propiedades del Objeto",
    prop_content_type: "Content-Type",
    prop_etag: "ETag",
    prop_cache_control: "Cache-Control",
    prop_version_id: "ID de Versión",
    prop_custom_metadata: "Metadatos Personalizados",
    preview_section: "Vista previa (primeros 64 KB)",
    preview_load_btn: "Cargar Vista Previa",
    preview_binary_notice: "Archivo binario — la vista previa solo está disponible para archivos de texto.",
    presign_dialog_title: "Generar URL Prefirmada",
    presign_expiry_label: "Expiración",
    presign_generate_copy: "Generar y Copiar",
    expiry_15m: "15 min",
    expiry_1h: "1 hora",
    expiry_6h: "6 horas",
    expiry_24h: "24 horas",
    expiry_7d: "7 días",
    remote_prefix_tooltip: "Consultar prefijo remoto directamente en el servidor",
    remote_prefix_btn: "Prefijo Remoto",

    updates_section: "Actualizaciones",
    settings_updates_desc: "Comprueba nuevas versiones y configura la búsqueda automática.",
    auto_check_updates: "Buscar actualizaciones automáticamente al iniciar",
    check_for_updates: "Buscar Actualizaciones",
    checking_for_updates: "Buscando...",
    update_dialog_title: "Actualización de Software",
    update_release_notes: "Notas de la Versión",
    update_no_notes: "No se proporcionaron notas de la versión.",
    update_sha256_verified: "La integridad de la descarga se verifica automáticamente antes de instalar.",
    update_download_install: "Descargar e Instalar",
    update_downloading: "Descargando actualización...",
    update_installing: "Verificando y reiniciando...",
    update_open_github: "Abrir en GitHub",
    update_later: "Más tarde",
    update_view_btn: "Ver y Actualizar",
    update_no_asset_manual: "No se encontró paquete automático para esta plataforma. Descárgalo manualmente en GitHub.",
    update_available_tooltip: "Nueva versión disponible — haz clic para actualizar",

    home_title: "Inicio",
    welcome_subtitle: "Selecciona una cuenta para explorar buckets y carpetas, o agrega una nueva cuenta.",
    quick_open_account: "Acceso Rápido",
    add_account: "Agregar Cuenta",
    welcome_tips: "Consejos: Doble clic en buckets/carpetas para expandir • Clic derecho para acciones • Ctrl+F Filtrar • F5 Actualizar • Ctrl+W Cerrar pestaña",

    sidebar_title: "Cuentas",
    new_s3_account: "Nueva Cuenta",
    edit_s3_account: "Editar Cuenta",
    no_accounts_configured: "No hay cuentas configuradas",
    open_side_by_side_tooltip: "Abrir lado a lado (Vista dividida)",
    edit_account_tooltip: "Editar cuenta",
    duplicate_account_tooltip: "Duplicar cuenta",
    account_copy_suffix: "Copia",
    remove_account_tooltip: "Quitar cuenta",
    remove_account_title: "Quitar Cuenta",
    account_removed: "Cuenta eliminada.",
    failed_to_remove_account: "Error al quitar la cuenta",
    account_singular: "cuenta",
    account_plural: "cuentas",

    provider_label: "Proveedor",
    paste_credentials: "Pegar Credenciales",
    paste_credentials_tooltip: "Autocompletar desde el portapapeles (AWS SSO, env, INI, CSV IAM o JSON)",
    paste_credentials_empty: "No se encontraron credenciales reconocibles en el portapapeles.",
    advanced_options: "Opciones Avanzadas",
    endpoint_label: "Endpoint",
    r2_endpoint_label: "Account ID o Endpoint",
    r2_endpoint_placeholder: "<account-id> o https://<account-id>.r2.cloudflarestorage.com",
    import_accounts_btn: "Importar",
    import_accounts_title: "Importar Cuentas",
    import_source_aws: "AWS CLI",
    import_source_rclone: "rclone",
    import_source_winscp: "WinSCP",
    import_source_csv: "CSV AWS IAM",
    import_choose_file: "Elegir Archivo...",
    import_pick_source_hint: "Selecciona una fuente arriba para escanear o elige un archivo para importar.",
    import_none_found_source: "No se encontraron cuentas con credenciales en esta fuente.",
    account_name_label: "Nombre de la Cuenta",
    account_name_placeholder: "ej. Producción AWS / R2 Assets",
    access_key_label: "Access Key ID",
    access_key_placeholder: "AKIA...",
    secret_key_label: "Secret Access Key",
    secret_key_placeholder: "Clave de acceso secreta",
    region_label: "Región",
    custom_endpoint_label: "Endpoint Personalizado (opcional para AWS)",
    session_token_label: "Token de Sesión (opcional)",
    session_token_placeholder: "Opcional (STS / SSO)",
    color_tag_label: "Etiqueta de Color",
    force_path_style_label: "Forzar Path Style (recomendado para MinIO / endpoints locales)",
    err_enter_account_name: "Ingresa un nombre para la cuenta.",
    err_enter_access_key: "Ingresa un Access Key ID.",
    err_enter_secret_key: "Ingresa una Secret Access Key.",
    account_saved_notice: "Cuenta guardada.",
    failed_to_save: "Error al guardar",
    failed_to_read_aws: "Error al leer perfiles de AWS",
    failed_to_import_profile: "Error al importar",
    aws_default: "Predeterminado AWS",
    new_folder_title: "Nueva Carpeta",
    folder_name_label: "Nombre de la carpeta",
    folder_name_placeholder: "nombre-carpeta",
    err_enter_folder_name: "Ingresa un nombre para la carpeta.",

    col_name: "Nombre",
    col_size: "Tamaño",
    col_modified: "Modificado",
    col_region_class: "Región / Clase",
    col_actions: "Acciones",
    expand: "Expandir",
    collapse: "Contraer",
    focus_bucket_in_tab: "Enfocar Bucket en Pestaña",
    focus_folder_in_tab: "Enfocar Carpeta en Pestaña",
    open_in_new_tab: "Abrir en Nueva Pestaña",
    open_in_split_view: "Abrir en Vista Dividida",
    download_bucket_menu: "Descargar Bucket...",
    download_folder_menu: "Descargar Carpeta...",
    download_menu: "Descargar...",
    download_as_menu: "Descargar Como...",
    upload_files_here: "Subir Archivos Aquí...",
    upload_folder_here: "Subir Carpeta Aquí...",
    new_folder_here: "Nueva Carpeta Aquí...",
    refresh_bucket: "Actualizar Bucket",
    refresh_folder: "Actualizar Carpeta",
    copy_bucket_name: "Copiar Nombre del Bucket",
    copy_s3_prefix: "Copiar Prefijo",
    copy_s3_key: "Copiar Ruta",
    copy_s3_uri: "Copiar URI",
    bucket_name_label: "Nombre del bucket",
    s3_prefix_label: "Prefijo",
    s3_key_label: "Ruta",
    s3_uri_label: "URI",
    delete_folder: "Eliminar Carpeta",
    empty_buckets: "No se encontraron buckets en esta cuenta.",
    empty_objects: "Carpeta vacía o ningún objeto coincide con el filtro.",
    loading: "Cargando...",
    empty_folder: "Carpeta vacía",
    load_more_objects: "Cargar más objetos...",
    download_bucket_tooltip: "Descargar bucket",
    download_folder_tooltip: "Descargar carpeta",
    download: "Descargar",
    delete_folder_tooltip: "Eliminar carpeta",
    filter_placeholder: "Filtrar por nombre... (Ctrl+F)",
    refresh_tree_tooltip: "Actualizar",
    open_split_tab_tooltip: "Abrir nueva pestaña en Vista Dividida",
    parent_folder_tooltip: "Carpeta superior",
    copy_current_s3_uri_tooltip: "Copiar URI actual",
    upload_files: "Subir Archivos",
    upload_folder: "Subir Carpeta",
    new_folder: "Nueva Carpeta",
    presigned_url: "URL Prefirmada",
    collapse_all: "Contraer Todo",
    collapse_all_tooltip: "Contraer todas las carpetas expandidas",
    clear_selection_tooltip: "Limpiar selección (Esc)",
    warn_select_bucket_or_folder: "Selecciona o expande un bucket o carpeta primero.",
    warn_select_download: "Selecciona al menos un bucket, carpeta o archivo para descargar.",
    warn_select_file_presign: "Selecciona un archivo para generar una URL prefirmada.",
    warn_select_delete: "Selecciona al menos un archivo o carpeta para eliminar.",
    download_queued: "Descarga agregada a la cola.",
    folder_created: "Carpeta creada.",
    failed_to_create_folder: "Error al crear carpeta",
    failed_to_presign: "Error al generar URL prefirmada",
    delete_objects_title: "Eliminar Objetos",
    failed_to_delete: "Error al eliminar",

    transfers_title: "Transferencias",
    resume_all: "Reanudar Todo",
    pause_all: "Pausar Todo",
    retry_failed: "Reintentar Fallidos",
    clear_completed: "Limpiar Completados",
    filter_all: "Todas",
    filter_active: "Activas",
    filter_paused: "Pausadas",
    filter_completed: "Completadas",
    filter_failed: "Fallidas",
    total_speed_label: "Velocidad total",
    no_transfers_yet: "Sin transferencias aún. Haz clic derecho en cualquier archivo, carpeta o bucket para descargar.",
    no_transfers_filter: "Ninguna transferencia coincide con este filtro.",
    status_queued: "En cola",
    status_paused: "Pausado",
    status_completed: "Completado",
    status_cancelled: "Cancelado",
    status_error_prefix: "Error",
    eta_label: "Restante",
    parts_word: "partes",
    show_in_explorer: "Mostrar en el Explorador",
    pause: "Pausar",
    resume: "Reanudar",

    tray_idle_tooltip: "s3fast — Explorador de Almacenamiento (Inactivo)",
    tray_idle_header: "Inactivo — Sin transferencias activas",
    tray_show_app: "Mostrar s3fast",
    tray_resume_all: "Reanudar Todas las Transferencias",
    tray_pause_all: "Pausar Todas las Transferencias",
    tray_quit_app: "Salir de s3fast",
};
