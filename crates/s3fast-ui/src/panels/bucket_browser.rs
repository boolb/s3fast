use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::StyledExt as _;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    dialog::AlertDialog,
    dock::{BasePanel, Panel, PanelControl, PanelEvent, PanelId},
    h_flex,
    input::{Input, InputEvent, InputState},
    label::Label,
    menu::{PopupMenu, PopupMenuItem},
    table::{Column, ColumnSort, DataTable, TableDelegate, TableEvent, TableState},
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use s3fast_core::{AccountConfig, S3Entry, SavedTab, format::format_bytes, ops};

use crate::app_state::{AppServices, parse_hex_color};
use crate::dialogs::account_dialog::open_new_folder_dialog;
use crate::dialogs::object_dialogs::{
    open_create_bucket_dialog, open_move_copy_dialog, open_object_properties_dialog,
    open_presign_dialog,
};
use crate::i18n;
use crate::panels::sidebar::OpenLocationCallback;
use crate::runtime::spawn_tokio;
use crate::toast;
use crate::workspace::OpenMode;

actions!(
    s3fast_browser,
    [RefreshTree, FocusFilter, ClearSelectionOrFilter]
);

fn file_icon_for_name(name: &str, muted: Hsla, info: Hsla, warning: Hsla) -> Icon {
    let lower = name.to_ascii_lowercase();
    let is_text = [
        ".txt", ".md", ".json", ".yaml", ".yml", ".toml", ".xml", ".csv", ".log", ".ini", ".conf",
        ".cfg", ".sh", ".ps1", ".bat", ".sql", ".rs", ".py", ".js", ".ts", ".html", ".css", ".env",
    ]
    .iter()
    .any(|ext| lower.ends_with(ext));

    if is_text {
        return Icon::new(IconName::FileText).size_4().text_color(info);
    }

    let is_archive = [
        ".zip", ".tar", ".gz", ".tgz", ".xz", ".bz2", ".7z", ".rar", ".jar", ".war",
    ]
    .iter()
    .any(|ext| lower.ends_with(ext));

    if is_archive {
        return Icon::new(IconName::File).size_4().text_color(warning);
    }

    Icon::new(IconName::File).size_4().text_color(muted)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SortField {
    Name,
    Size,
    Modified,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum TreeNodeId {
    Bucket(String),
    Object { bucket: String, key: String },
}

#[derive(Clone, Default)]
struct NodeChildrenState {
    entries: Vec<S3Entry>,
    next_token: Option<String>,
    is_truncated: bool,
    loading: bool,
    error: Option<String>,
}

#[derive(Clone)]
enum StatusRowKind {
    Loading,
    Empty,
    Error(String),
    LoadMore { bucket: String, prefix: String },
}

#[derive(Clone)]
enum VisibleRow {
    Node {
        id: TreeNodeId,
        bucket: String,
        entry: S3Entry,
        depth: usize,
        is_bucket: bool,
        is_expanded: bool,
        is_loading: bool,
    },
    Status {
        parent_id: TreeNodeId,
        depth: usize,
        kind: StatusRowKind,
    },
}

#[derive(Clone)]
enum RowAction {
    ToggleSelect(TreeNodeId),
    ToggleExpand {
        id: TreeNodeId,
        bucket: String,
        prefix: String,
    },
    RefreshNode {
        id: TreeNodeId,
        bucket: String,
        prefix: String,
    },
    LoadMoreChildren {
        parent_id: TreeNodeId,
        bucket: String,
        prefix: String,
    },
    FocusLocation {
        bucket: String,
        prefix: String,
    },
    OpenNewTab {
        bucket: String,
        prefix: String,
    },
    OpenSplit {
        bucket: String,
        prefix: String,
    },
    UploadFilesTo {
        bucket: String,
        prefix: String,
    },
    UploadFolderTo {
        bucket: String,
        prefix: String,
    },
    NewFolderIn {
        bucket: String,
        prefix: String,
    },
    DownloadNode {
        bucket: String,
        entry: S3Entry,
        is_bucket: bool,
    },
    DownloadAs {
        bucket: String,
        entry: S3Entry,
    },
    DownloadSelected,
    CopyPresignedUrl {
        bucket: String,
        entry: S3Entry,
    },
    ShowProperties {
        bucket: String,
        entry: S3Entry,
    },
    MoveObject {
        bucket: String,
        entry: S3Entry,
    },
    CopyObject {
        bucket: String,
        entry: S3Entry,
    },
    DeleteBucket {
        bucket: String,
    },
    CopyText {
        text: String,
        label: &'static str,
    },
    DeleteNode {
        bucket: String,
        entry: S3Entry,
    },
    DeleteSelected,
}

fn parent_prefix(key: &str) -> String {
    let trimmed = key.trim_end_matches('/');
    match trimmed.rfind('/') {
        Some(pos) => format!("{}/", &trimmed[..pos]),
        None => String::new(),
    }
}

struct ObjectTableDelegate {
    is_bucket_list: bool,
    current_bucket: Option<String>,
    root_entries: Vec<S3Entry>,
    children: HashMap<TreeNodeId, NodeChildrenState>,
    expanded_nodes: HashSet<TreeNodeId>,
    visible_rows: Vec<VisibleRow>,
    selected_nodes: HashSet<TreeNodeId>,
    filter_query: String,
    sort_col: Option<(SortField, ColumnSort)>,
    loading: bool,
    on_action: Rc<dyn Fn(RowAction, &mut Window, &mut App)>,
}

impl ObjectTableDelegate {
    fn new(
        is_bucket_list: bool,
        current_bucket: Option<String>,
        on_action: Rc<dyn Fn(RowAction, &mut Window, &mut App)>,
    ) -> Self {
        Self {
            is_bucket_list,
            current_bucket,
            root_entries: Vec::new(),
            children: HashMap::new(),
            expanded_nodes: HashSet::new(),
            visible_rows: Vec::new(),
            selected_nodes: HashSet::new(),
            filter_query: String::new(),
            sort_col: None,
            loading: false,
            on_action,
        }
    }

    fn set_root_entries(&mut self, entries: Vec<S3Entry>, append: bool) {
        if append {
            self.root_entries.extend(entries);
        } else {
            self.root_entries = entries;
        }
        self.rebuild_view();
    }

    fn sorted_indices(&self, entries: &[S3Entry]) -> Vec<usize> {
        let mut indices: Vec<usize> = (0..entries.len()).collect();
        if let Some((field, order)) = self.sort_col
            && order != ColumnSort::Default
        {
            let asc = order == ColumnSort::Ascending;
            indices.sort_by(|&a_ix, &b_ix| {
                let a = &entries[a_ix];
                let b = &entries[b_ix];
                match (a.is_folder, b.is_folder) {
                    (true, false) => return std::cmp::Ordering::Less,
                    (false, true) => return std::cmp::Ordering::Greater,
                    _ => {}
                }
                let ord = match field {
                    SortField::Name => a
                        .display_name
                        .to_lowercase()
                        .cmp(&b.display_name.to_lowercase()),
                    SortField::Size => a.size.cmp(&b.size),
                    SortField::Modified => a.last_modified.cmp(&b.last_modified),
                };
                if asc { ord } else { ord.reverse() }
            });
        }
        indices
    }

    fn node_identity(
        &self,
        entry: &S3Entry,
        bucket_override: Option<&str>,
    ) -> (TreeNodeId, String, bool) {
        if let Some(bucket) = bucket_override {
            (
                TreeNodeId::Object {
                    bucket: bucket.to_string(),
                    key: entry.key.clone(),
                },
                bucket.to_string(),
                false,
            )
        } else if self.is_bucket_list {
            (
                TreeNodeId::Bucket(entry.key.clone()),
                entry.key.clone(),
                true,
            )
        } else {
            let bucket = self.current_bucket.clone().unwrap_or_default();
            (
                TreeNodeId::Object {
                    bucket: bucket.clone(),
                    key: entry.key.clone(),
                },
                bucket,
                false,
            )
        }
    }

    fn push_subtree(
        &self,
        entries: &[S3Entry],
        bucket_override: Option<&str>,
        depth: usize,
        out: &mut Vec<VisibleRow>,
    ) {
        for ix in self.sorted_indices(entries) {
            let entry = &entries[ix];
            let (id, bucket, is_bucket) = self.node_identity(entry, bucket_override);
            let is_expandable = is_bucket || entry.is_folder;
            let is_expanded = is_expandable && self.expanded_nodes.contains(&id);
            let child_state = self.children.get(&id);
            let is_loading = child_state.is_some_and(|c| c.loading);

            out.push(VisibleRow::Node {
                id: id.clone(),
                bucket: bucket.clone(),
                entry: entry.clone(),
                depth,
                is_bucket,
                is_expanded,
                is_loading,
            });

            if is_expanded {
                let prefix = if is_bucket {
                    String::new()
                } else {
                    entry.key.clone()
                };
                match child_state {
                    Some(state) if state.loading && state.entries.is_empty() => {
                        out.push(VisibleRow::Status {
                            parent_id: id,
                            depth: depth + 1,
                            kind: StatusRowKind::Loading,
                        });
                    }
                    Some(state) if state.error.is_some() && state.entries.is_empty() => {
                        out.push(VisibleRow::Status {
                            parent_id: id,
                            depth: depth + 1,
                            kind: StatusRowKind::Error(state.error.clone().unwrap_or_default()),
                        });
                    }
                    Some(state) if state.entries.is_empty() => {
                        out.push(VisibleRow::Status {
                            parent_id: id,
                            depth: depth + 1,
                            kind: StatusRowKind::Empty,
                        });
                    }
                    Some(state) => {
                        self.push_subtree(&state.entries, Some(&bucket), depth + 1, out);
                        if state.loading {
                            out.push(VisibleRow::Status {
                                parent_id: id,
                                depth: depth + 1,
                                kind: StatusRowKind::Loading,
                            });
                        } else if state.is_truncated {
                            out.push(VisibleRow::Status {
                                parent_id: id,
                                depth: depth + 1,
                                kind: StatusRowKind::LoadMore { bucket, prefix },
                            });
                        }
                    }
                    None => {
                        out.push(VisibleRow::Status {
                            parent_id: id,
                            depth: depth + 1,
                            kind: StatusRowKind::Loading,
                        });
                    }
                }
            }
        }
    }

    fn collect_filtered_subtree(
        &self,
        entries: &[S3Entry],
        bucket_override: Option<&str>,
        depth: usize,
        query: &str,
        out: &mut Vec<VisibleRow>,
    ) {
        for ix in self.sorted_indices(entries) {
            let entry = &entries[ix];
            let (id, bucket, is_bucket) = self.node_identity(entry, bucket_override);
            let is_expandable = is_bucket || entry.is_folder;
            let is_expanded = is_expandable && self.expanded_nodes.contains(&id);
            let child_state = self.children.get(&id);
            let is_loading = child_state.is_some_and(|c| c.loading);

            let mut child_rows = Vec::new();
            if is_expanded && let Some(state) = child_state {
                self.collect_filtered_subtree(
                    &state.entries,
                    Some(&bucket),
                    depth + 1,
                    query,
                    &mut child_rows,
                );
            }

            let self_matches = entry.display_name.to_ascii_lowercase().contains(query);
            if self_matches || !child_rows.is_empty() {
                out.push(VisibleRow::Node {
                    id,
                    bucket,
                    entry: entry.clone(),
                    depth,
                    is_bucket,
                    is_expanded,
                    is_loading,
                });
                out.extend(child_rows);
            }
        }
    }

    fn rebuild_view(&mut self) {
        let mut next_rows = Vec::new();
        let q = self.filter_query.trim().to_ascii_lowercase();
        if q.is_empty() {
            self.push_subtree(&self.root_entries, None, 0, &mut next_rows);
        } else {
            self.collect_filtered_subtree(&self.root_entries, None, 0, &q, &mut next_rows);
        }
        self.visible_rows = next_rows;
    }

    fn visible_row(&self, row_ix: usize) -> Option<&VisibleRow> {
        self.visible_rows.get(row_ix)
    }

    fn all_known_entries(&self) -> Vec<(String, S3Entry, bool)> {
        let mut out = Vec::new();
        for entry in &self.root_entries {
            let bucket = if self.is_bucket_list {
                entry.key.clone()
            } else {
                self.current_bucket.clone().unwrap_or_default()
            };
            out.push((bucket, entry.clone(), self.is_bucket_list));
        }
        for (parent_id, state) in &self.children {
            let bucket = match parent_id {
                TreeNodeId::Bucket(b) => b.clone(),
                TreeNodeId::Object { bucket, .. } => bucket.clone(),
            };
            for entry in &state.entries {
                out.push((bucket.clone(), entry.clone(), false));
            }
        }
        out
    }

    fn add_menu_action(
        menu: PopupMenu,
        label: impl Into<SharedString>,
        icon: IconName,
        danger: bool,
        action: RowAction,
        on_action: &Rc<dyn Fn(RowAction, &mut Window, &mut App)>,
    ) -> PopupMenu {
        let on_action = Rc::clone(on_action);
        let mut item = PopupMenuItem::new(label)
            .icon(icon)
            .on_click(move |_, window, cx| on_action(action.clone(), window, cx));
        if danger {
            item = item.danger();
        }
        menu.item(item)
    }

    fn s3_uri_for(bucket: &str, entry: &S3Entry, is_bucket: bool) -> String {
        if is_bucket {
            format!("s3://{}/", entry.key)
        } else {
            format!("s3://{}/{}", bucket, entry.key)
        }
    }
}

impl TableDelegate for ObjectTableDelegate {
    fn columns_count(&self, _cx: &App) -> usize {
        6
    }

    fn rows_count(&self, _cx: &App) -> usize {
        self.visible_rows.len()
    }

    fn column(&self, col_ix: usize, _cx: &App) -> Column {
        let s = i18n::strings();
        match col_ix {
            0 => Column::new("select", "")
                .width(px(36.))
                .resizable(false)
                .movable(false)
                .selectable(false),
            1 => Column::new("name", s.col_name).width(px(580.)).sortable(),
            2 => Column::new("size", s.col_size).width(px(110.)).sortable(),
            3 => Column::new("modified", s.col_modified)
                .width(px(165.))
                .sortable(),
            4 => Column::new("storage", s.col_region_class).width(px(145.)),
            _ => Column::new("actions", s.col_actions)
                .width(px(172.))
                .resizable(false)
                .movable(false)
                .selectable(false),
        }
    }

    fn perform_sort(
        &mut self,
        col_ix: usize,
        sort: ColumnSort,
        _window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) {
        let field = match col_ix {
            1 => SortField::Name,
            2 => SortField::Size,
            3 => SortField::Modified,
            _ => return,
        };
        self.sort_col = Some((field, sort));
        self.rebuild_view();
        cx.notify();
    }

    fn loading(&self, _cx: &App) -> bool {
        self.loading
    }

    fn context_menu(
        &mut self,
        row_ix: usize,
        mut menu: PopupMenu,
        _window: &mut Window,
        _cx: &mut Context<TableState<Self>>,
    ) -> PopupMenu {
        let Some(VisibleRow::Node {
            id,
            bucket,
            entry,
            is_bucket,
            is_expanded,
            ..
        }) = self.visible_row(row_ix).cloned()
        else {
            return menu;
        };

        let s = i18n::strings();
        let s3_uri = Self::s3_uri_for(&bucket, &entry, is_bucket);
        let selected_count = self.selected_nodes.len();
        let multi_selected = !is_bucket && selected_count > 1 && self.selected_nodes.contains(&id);
        let on_action = &self.on_action;

        if is_bucket {
            let expand_label = if is_expanded { s.collapse } else { s.expand };
            let expand_icon = if is_expanded {
                IconName::ChevronDown
            } else {
                IconName::ChevronRight
            };
            menu = Self::add_menu_action(
                menu,
                expand_label,
                expand_icon,
                false,
                RowAction::ToggleExpand {
                    id: id.clone(),
                    bucket: bucket.clone(),
                    prefix: String::new(),
                },
                on_action,
            );
            menu = Self::add_menu_action(
                menu,
                s.focus_bucket_in_tab,
                IconName::FolderOpen,
                false,
                RowAction::FocusLocation {
                    bucket: bucket.clone(),
                    prefix: String::new(),
                },
                on_action,
            );
            menu = Self::add_menu_action(
                menu,
                s.open_in_new_tab,
                IconName::ExternalLink,
                false,
                RowAction::OpenNewTab {
                    bucket: bucket.clone(),
                    prefix: String::new(),
                },
                on_action,
            );
            menu = Self::add_menu_action(
                menu,
                s.open_in_split_view,
                IconName::LayoutDashboard,
                false,
                RowAction::OpenSplit {
                    bucket: bucket.clone(),
                    prefix: String::new(),
                },
                on_action,
            );
            menu = menu.separator();
            menu = Self::add_menu_action(
                menu,
                s.download_bucket_menu,
                IconName::ArrowDown,
                false,
                RowAction::DownloadNode {
                    bucket: bucket.clone(),
                    entry: entry.clone(),
                    is_bucket: true,
                },
                on_action,
            );
            menu = Self::add_menu_action(
                menu,
                s.upload_files_here,
                IconName::ArrowUp,
                false,
                RowAction::UploadFilesTo {
                    bucket: bucket.clone(),
                    prefix: String::new(),
                },
                on_action,
            );
            menu = Self::add_menu_action(
                menu,
                s.upload_folder_here,
                IconName::FolderOpen,
                false,
                RowAction::UploadFolderTo {
                    bucket: bucket.clone(),
                    prefix: String::new(),
                },
                on_action,
            );
            menu = Self::add_menu_action(
                menu,
                s.new_folder_here,
                IconName::Plus,
                false,
                RowAction::NewFolderIn {
                    bucket: bucket.clone(),
                    prefix: String::new(),
                },
                on_action,
            );
            menu = Self::add_menu_action(
                menu,
                s.refresh_bucket,
                IconName::RefreshCw,
                false,
                RowAction::RefreshNode {
                    id,
                    bucket,
                    prefix: String::new(),
                },
                on_action,
            );
            menu = menu.separator();
            menu = Self::add_menu_action(
                menu,
                s.copy_bucket_name,
                IconName::Copy,
                false,
                RowAction::CopyText {
                    text: entry.key.clone(),
                    label: s.bucket_name_label,
                },
                on_action,
            );
            menu = Self::add_menu_action(
                menu,
                s.copy_s3_uri,
                IconName::Copy,
                false,
                RowAction::CopyText {
                    text: s3_uri,
                    label: s.s3_uri_label,
                },
                on_action,
            );
            menu = menu.separator();
            menu = Self::add_menu_action(
                menu,
                s.delete_bucket,
                IconName::Delete,
                true,
                RowAction::DeleteBucket { bucket: entry.key },
                on_action,
            );
            return menu;
        }

        if entry.is_folder {
            let expand_label = if is_expanded { s.collapse } else { s.expand };
            let expand_icon = if is_expanded {
                IconName::ChevronDown
            } else {
                IconName::ChevronRight
            };
            menu = Self::add_menu_action(
                menu,
                expand_label,
                expand_icon,
                false,
                RowAction::ToggleExpand {
                    id: id.clone(),
                    bucket: bucket.clone(),
                    prefix: entry.key.clone(),
                },
                on_action,
            );
            menu = Self::add_menu_action(
                menu,
                s.focus_folder_in_tab,
                IconName::FolderOpen,
                false,
                RowAction::FocusLocation {
                    bucket: bucket.clone(),
                    prefix: entry.key.clone(),
                },
                on_action,
            );
            menu = Self::add_menu_action(
                menu,
                s.open_in_new_tab,
                IconName::ExternalLink,
                false,
                RowAction::OpenNewTab {
                    bucket: bucket.clone(),
                    prefix: entry.key.clone(),
                },
                on_action,
            );
            menu = Self::add_menu_action(
                menu,
                s.open_in_split_view,
                IconName::LayoutDashboard,
                false,
                RowAction::OpenSplit {
                    bucket: bucket.clone(),
                    prefix: entry.key.clone(),
                },
                on_action,
            );
            menu = menu.separator();
            menu = Self::add_menu_action(
                menu,
                s.download_folder_menu,
                IconName::ArrowDown,
                false,
                RowAction::DownloadNode {
                    bucket: bucket.clone(),
                    entry: entry.clone(),
                    is_bucket: false,
                },
                on_action,
            );
            if multi_selected {
                menu = Self::add_menu_action(
                    menu,
                    s.download_selected_menu(selected_count),
                    IconName::ArrowDown,
                    false,
                    RowAction::DownloadSelected,
                    on_action,
                );
            }
            menu = Self::add_menu_action(
                menu,
                s.upload_files_here,
                IconName::ArrowUp,
                false,
                RowAction::UploadFilesTo {
                    bucket: bucket.clone(),
                    prefix: entry.key.clone(),
                },
                on_action,
            );
            menu = Self::add_menu_action(
                menu,
                s.upload_folder_here,
                IconName::FolderOpen,
                false,
                RowAction::UploadFolderTo {
                    bucket: bucket.clone(),
                    prefix: entry.key.clone(),
                },
                on_action,
            );
            menu = Self::add_menu_action(
                menu,
                s.new_folder_here,
                IconName::Plus,
                false,
                RowAction::NewFolderIn {
                    bucket: bucket.clone(),
                    prefix: entry.key.clone(),
                },
                on_action,
            );
            menu = Self::add_menu_action(
                menu,
                s.refresh_folder,
                IconName::RefreshCw,
                false,
                RowAction::RefreshNode {
                    id,
                    bucket: bucket.clone(),
                    prefix: entry.key.clone(),
                },
                on_action,
            );
            menu = menu.separator();
            menu = Self::add_menu_action(
                menu,
                s.copy_s3_prefix,
                IconName::Copy,
                false,
                RowAction::CopyText {
                    text: entry.key.clone(),
                    label: s.s3_prefix_label,
                },
                on_action,
            );
            menu = Self::add_menu_action(
                menu,
                s.copy_s3_uri,
                IconName::Copy,
                false,
                RowAction::CopyText {
                    text: s3_uri,
                    label: s.s3_uri_label,
                },
                on_action,
            );
            menu = menu.separator();
            menu = Self::add_menu_action(
                menu,
                s.delete_folder,
                IconName::Delete,
                true,
                RowAction::DeleteNode { bucket, entry },
                on_action,
            );
            if multi_selected {
                menu = Self::add_menu_action(
                    menu,
                    s.delete_selected_menu(selected_count),
                    IconName::Delete,
                    true,
                    RowAction::DeleteSelected,
                    on_action,
                );
            }
            return menu;
        }

        menu = Self::add_menu_action(
            menu,
            s.download_menu,
            IconName::ArrowDown,
            false,
            RowAction::DownloadNode {
                bucket: bucket.clone(),
                entry: entry.clone(),
                is_bucket: false,
            },
            on_action,
        );
        menu = Self::add_menu_action(
            menu,
            s.download_as_menu,
            IconName::FolderOpen,
            false,
            RowAction::DownloadAs {
                bucket: bucket.clone(),
                entry: entry.clone(),
            },
            on_action,
        );
        if multi_selected {
            menu = Self::add_menu_action(
                menu,
                s.download_selected_menu(selected_count),
                IconName::ArrowDown,
                false,
                RowAction::DownloadSelected,
                on_action,
            );
        }
        menu = menu.separator();
        menu = Self::add_menu_action(
            menu,
            s.properties_preview_menu,
            IconName::Info,
            false,
            RowAction::ShowProperties {
                bucket: bucket.clone(),
                entry: entry.clone(),
            },
            on_action,
        );
        menu = Self::add_menu_action(
            menu,
            s.presigned_url,
            IconName::ExternalLink,
            false,
            RowAction::CopyPresignedUrl {
                bucket: bucket.clone(),
                entry: entry.clone(),
            },
            on_action,
        );
        menu = Self::add_menu_action(
            menu,
            s.rename_move_menu,
            IconName::FolderOpen,
            false,
            RowAction::MoveObject {
                bucket: bucket.clone(),
                entry: entry.clone(),
            },
            on_action,
        );
        menu = Self::add_menu_action(
            menu,
            s.copy_to_menu,
            IconName::Copy,
            false,
            RowAction::CopyObject {
                bucket: bucket.clone(),
                entry: entry.clone(),
            },
            on_action,
        );
        menu = menu.separator();
        menu = Self::add_menu_action(
            menu,
            s.copy_s3_key,
            IconName::Copy,
            false,
            RowAction::CopyText {
                text: entry.key.clone(),
                label: s.s3_key_label,
            },
            on_action,
        );
        menu = Self::add_menu_action(
            menu,
            s.copy_s3_uri,
            IconName::Copy,
            false,
            RowAction::CopyText {
                text: s3_uri,
                label: s.s3_uri_label,
            },
            on_action,
        );
        menu = menu.separator();
        menu = Self::add_menu_action(
            menu,
            s.delete,
            IconName::Delete,
            true,
            RowAction::DeleteNode { bucket, entry },
            on_action,
        );
        if multi_selected {
            menu = Self::add_menu_action(
                menu,
                s.delete_selected_menu(selected_count),
                IconName::Delete,
                true,
                RowAction::DeleteSelected,
                on_action,
            );
        }
        menu
    }

    fn render_empty(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let s = i18n::strings();
        let muted = cx.theme().muted_foreground;
        let msg = if self.is_bucket_list {
            s.empty_buckets
        } else {
            s.empty_objects
        };
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_2()
            .text_color(muted)
            .child(Icon::new(IconName::Inbox).size_10())
            .child(Label::new(msg).id("tree-empty-label").text_sm())
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        _window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let Some(row) = self.visible_row(row_ix).cloned() else {
            return div().into_any_element();
        };

        let s = i18n::strings();
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let danger = cx.theme().danger;
        let primary = cx.theme().primary;
        let info = cx.theme().info;
        let warning = cx.theme().warning;

        match row {
            VisibleRow::Status {
                parent_id,
                depth,
                kind,
            } => {
                if col_ix != 1 {
                    return div().into_any_element();
                }
                let indent = px((depth as f32) * 20.0 + 24.0);
                let cell = h_flex()
                    .id(("status-cell", row_ix))
                    .size_full()
                    .items_center()
                    .gap_1p5()
                    .pl(indent);

                match kind {
                    StatusRowKind::Loading => cell
                        .child(
                            Icon::new(IconName::LoaderCircle)
                                .size_3p5()
                                .text_color(muted),
                        )
                        .child(
                            Label::new(s.loading)
                                .id(("status-lbl", row_ix))
                                .text_xs()
                                .text_color(muted),
                        )
                        .into_any_element(),
                    StatusRowKind::Empty => cell
                        .child(
                            Label::new(s.empty_folder)
                                .id(("status-lbl", row_ix))
                                .text_xs()
                                .text_color(muted),
                        )
                        .into_any_element(),
                    StatusRowKind::Error(err) => cell
                        .child(
                            Label::new(err)
                                .id(("status-lbl", row_ix))
                                .text_xs()
                                .text_color(danger),
                        )
                        .into_any_element(),
                    StatusRowKind::LoadMore { bucket, prefix } => {
                        let on_action = self.on_action.clone();
                        cell.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .child(
                                Button::new(("row-more", row_ix))
                                    .xsmall()
                                    .ghost()
                                    .icon(IconName::RefreshCw)
                                    .label(s.load_more_objects)
                                    .on_click(move |_, window, cx| {
                                        on_action(
                                            RowAction::LoadMoreChildren {
                                                parent_id: parent_id.clone(),
                                                bucket: bucket.clone(),
                                                prefix: prefix.clone(),
                                            },
                                            window,
                                            cx,
                                        );
                                    }),
                            )
                            .into_any_element()
                    }
                }
            }
            VisibleRow::Node {
                id,
                bucket,
                entry,
                depth,
                is_bucket,
                is_expanded,
                is_loading,
            } => match col_ix {
                0 => {
                    if is_bucket {
                        return div().into_any_element();
                    }
                    let checked = self.selected_nodes.contains(&id);
                    let id_toggle = id.clone();
                    let on_action = self.on_action.clone();
                    h_flex()
                        .size_full()
                        .items_center()
                        .justify_center()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            Checkbox::new(("row-chk", row_ix))
                                .checked(checked)
                                .on_change(move |_, window, cx| {
                                    on_action(
                                        RowAction::ToggleSelect(id_toggle.clone()),
                                        window,
                                        cx,
                                    );
                                }),
                        )
                        .into_any_element()
                }
                1 => {
                    let is_expandable = is_bucket || entry.is_folder;
                    let icon = if is_bucket {
                        Icon::new(IconName::HardDrive).size_4().text_color(primary)
                    } else if entry.is_folder {
                        Icon::new(if is_expanded {
                            IconName::FolderOpen
                        } else {
                            IconName::Folder
                        })
                        .size_4()
                        .text_color(primary)
                    } else {
                        file_icon_for_name(&entry.display_name, muted, info, warning)
                    };

                    let prefix_for_expand = if is_bucket {
                        String::new()
                    } else {
                        entry.key.clone()
                    };
                    let id_exp = id.clone();
                    let bkt_exp = bucket.clone();
                    let pfx_exp = prefix_for_expand.clone();
                    let on_exp = self.on_action.clone();

                    let bkt_mid = bucket.clone();
                    let pfx_mid = prefix_for_expand.clone();
                    let bkt_ctrl = bucket.clone();
                    let pfx_ctrl = prefix_for_expand;
                    let on_mid = self.on_action.clone();
                    let on_ctrl = self.on_action.clone();

                    let guide_color = border.opacity(0.45);

                    h_flex()
                        .id(("name-cell", row_ix))
                        .size_full()
                        .items_center()
                        .overflow_hidden()
                        .when(is_expandable, |row| {
                            row.on_mouse_down(MouseButton::Middle, move |_, window, cx| {
                                cx.stop_propagation();
                                on_mid(
                                    RowAction::OpenNewTab {
                                        bucket: bkt_mid.clone(),
                                        prefix: pfx_mid.clone(),
                                    },
                                    window,
                                    cx,
                                );
                            })
                            .on_click(
                                move |event: &ClickEvent, window, cx| {
                                    let mods = event.modifiers();
                                    if mods.control || mods.platform {
                                        cx.stop_propagation();
                                        on_ctrl(
                                            RowAction::OpenNewTab {
                                                bucket: bkt_ctrl.clone(),
                                                prefix: pfx_ctrl.clone(),
                                            },
                                            window,
                                            cx,
                                        );
                                    }
                                },
                            )
                        })
                        .children((0..depth).map(move |_| {
                            div()
                                .w(px(20.))
                                .h_full()
                                .flex_shrink_0()
                                .pl(px(9.))
                                .child(div().w(px(1.)).h_full().bg(guide_color))
                        }))
                        .child(
                            h_flex()
                                .flex_1()
                                .items_center()
                                .gap_1p5()
                                .overflow_hidden()
                                .child(if is_expandable {
                                    div()
                                        .w(px(20.))
                                        .flex_shrink_0()
                                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation()
                                        })
                                        .child(
                                            Button::new(("row-exp", row_ix))
                                                .xsmall()
                                                .ghost()
                                                .icon(if is_loading {
                                                    IconName::LoaderCircle
                                                } else if is_expanded {
                                                    IconName::ChevronDown
                                                } else {
                                                    IconName::ChevronRight
                                                })
                                                .tooltip(if is_expanded {
                                                    s.collapse
                                                } else {
                                                    s.expand
                                                })
                                                .on_click(move |_, window, cx| {
                                                    on_exp(
                                                        RowAction::ToggleExpand {
                                                            id: id_exp.clone(),
                                                            bucket: bkt_exp.clone(),
                                                            prefix: pfx_exp.clone(),
                                                        },
                                                        window,
                                                        cx,
                                                    );
                                                }),
                                        )
                                        .into_any_element()
                                } else {
                                    div().w(px(20.)).flex_shrink_0().into_any_element()
                                })
                                .child(icon)
                                .child(
                                    div()
                                        .text_sm()
                                        .truncate()
                                        .when(is_bucket, |d| d.font_semibold())
                                        .child(entry.display_name),
                                ),
                        )
                        .into_any_element()
                }
                2 => {
                    let text = if is_bucket || entry.is_folder {
                        "--".to_string()
                    } else {
                        format_bytes(entry.size)
                    };
                    h_flex()
                        .size_full()
                        .items_center()
                        .justify_end()
                        .pr_3()
                        .text_xs()
                        .text_color(muted)
                        .child(text)
                        .into_any_element()
                }
                3 => {
                    let text = entry
                        .last_modified
                        .map(|dt| {
                            dt.with_timezone(&chrono::Local)
                                .format("%Y-%m-%d %H:%M")
                                .to_string()
                        })
                        .unwrap_or_else(|| "--".to_string());
                    h_flex()
                        .size_full()
                        .items_center()
                        .text_xs()
                        .text_color(muted)
                        .child(text)
                        .into_any_element()
                }
                4 => {
                    let text = entry.storage_class.unwrap_or_else(|| "--".to_string());
                    h_flex()
                        .size_full()
                        .items_center()
                        .text_xs()
                        .text_color(muted)
                        .child(text)
                        .into_any_element()
                }
                _ => {
                    let s3_uri = Self::s3_uri_for(&bucket, &entry, is_bucket);
                    let on_action = &self.on_action;

                    let row = h_flex()
                        .size_full()
                        .items_center()
                        .justify_end()
                        .gap_0p5()
                        .pr_1()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation());

                    if is_bucket {
                        let bkt_dl = bucket.clone();
                        let e_dl = entry;
                        let bkt_tab = bucket.clone();
                        let bkt_split = bucket;
                        let cb_dl = on_action.clone();
                        let cb_tab = on_action.clone();
                        let cb_split = on_action.clone();

                        row.child(
                            Button::new(("row-dl", row_ix))
                                .xsmall()
                                .ghost()
                                .icon(IconName::ArrowDown)
                                .tooltip(s.download_bucket_tooltip)
                                .on_click(move |_, window, cx| {
                                    cb_dl(
                                        RowAction::DownloadNode {
                                            bucket: bkt_dl.clone(),
                                            entry: e_dl.clone(),
                                            is_bucket: true,
                                        },
                                        window,
                                        cx,
                                    );
                                }),
                        )
                        .child(
                            Button::new(("row-tab", row_ix))
                                .xsmall()
                                .ghost()
                                .icon(IconName::ExternalLink)
                                .tooltip(s.open_in_new_tab)
                                .on_click(move |_, window, cx| {
                                    cb_tab(
                                        RowAction::OpenNewTab {
                                            bucket: bkt_tab.clone(),
                                            prefix: String::new(),
                                        },
                                        window,
                                        cx,
                                    );
                                }),
                        )
                        .child(
                            Button::new(("row-split", row_ix))
                                .xsmall()
                                .ghost()
                                .icon(IconName::LayoutDashboard)
                                .tooltip(s.open_in_split_view)
                                .on_click(move |_, window, cx| {
                                    cb_split(
                                        RowAction::OpenSplit {
                                            bucket: bkt_split.clone(),
                                            prefix: String::new(),
                                        },
                                        window,
                                        cx,
                                    );
                                }),
                        )
                        .into_any_element()
                    } else if entry.is_folder {
                        let bkt_dl = bucket.clone();
                        let bkt_tab = bucket.clone();
                        let bkt_del = bucket;
                        let e_dl = entry.clone();
                        let pfx_tab = entry.key.clone();
                        let e_del = entry;
                        let cb_dl = on_action.clone();
                        let cb_tab = on_action.clone();
                        let cb_del = on_action.clone();

                        row.child(
                            Button::new(("row-dl", row_ix))
                                .xsmall()
                                .ghost()
                                .icon(IconName::ArrowDown)
                                .tooltip(s.download_folder_tooltip)
                                .on_click(move |_, window, cx| {
                                    cb_dl(
                                        RowAction::DownloadNode {
                                            bucket: bkt_dl.clone(),
                                            entry: e_dl.clone(),
                                            is_bucket: false,
                                        },
                                        window,
                                        cx,
                                    );
                                }),
                        )
                        .child(
                            Button::new(("row-tab", row_ix))
                                .xsmall()
                                .ghost()
                                .icon(IconName::ExternalLink)
                                .tooltip(s.open_in_new_tab)
                                .on_click(move |_, window, cx| {
                                    cb_tab(
                                        RowAction::OpenNewTab {
                                            bucket: bkt_tab.clone(),
                                            prefix: pfx_tab.clone(),
                                        },
                                        window,
                                        cx,
                                    );
                                }),
                        )
                        .child(
                            Button::new(("row-del", row_ix))
                                .xsmall()
                                .ghost()
                                .icon(IconName::Delete)
                                .tooltip(s.delete_folder_tooltip)
                                .on_click(move |_, window, cx| {
                                    cb_del(
                                        RowAction::DeleteNode {
                                            bucket: bkt_del.clone(),
                                            entry: e_del.clone(),
                                        },
                                        window,
                                        cx,
                                    );
                                }),
                        )
                        .into_any_element()
                    } else {
                        let bkt_dl = bucket.clone();
                        let bkt_info = bucket.clone();
                        let bkt_url = bucket.clone();
                        let bkt_del = bucket;
                        let e_dl = entry.clone();
                        let e_info = entry.clone();
                        let e_url = entry.clone();
                        let e_del = entry;
                        let cb_dl = on_action.clone();
                        let cb_info = on_action.clone();
                        let cb_url = on_action.clone();
                        let cb_uri = on_action.clone();
                        let cb_del = on_action.clone();

                        row.child(
                            Button::new(("row-dl", row_ix))
                                .xsmall()
                                .ghost()
                                .icon(IconName::ArrowDown)
                                .tooltip(s.download)
                                .on_click(move |_, window, cx| {
                                    cb_dl(
                                        RowAction::DownloadNode {
                                            bucket: bkt_dl.clone(),
                                            entry: e_dl.clone(),
                                            is_bucket: false,
                                        },
                                        window,
                                        cx,
                                    );
                                }),
                        )
                        .child(
                            Button::new(("row-info", row_ix))
                                .xsmall()
                                .ghost()
                                .icon(IconName::Info)
                                .tooltip(s.properties_preview_menu)
                                .on_click(move |_, window, cx| {
                                    cb_info(
                                        RowAction::ShowProperties {
                                            bucket: bkt_info.clone(),
                                            entry: e_info.clone(),
                                        },
                                        window,
                                        cx,
                                    );
                                }),
                        )
                        .child(
                            Button::new(("row-url", row_ix))
                                .xsmall()
                                .ghost()
                                .icon(IconName::ExternalLink)
                                .tooltip(s.presign_dialog_title)
                                .on_click(move |_, window, cx| {
                                    cb_url(
                                        RowAction::CopyPresignedUrl {
                                            bucket: bkt_url.clone(),
                                            entry: e_url.clone(),
                                        },
                                        window,
                                        cx,
                                    );
                                }),
                        )
                        .child(
                            Button::new(("row-uri", row_ix))
                                .xsmall()
                                .ghost()
                                .icon(IconName::Copy)
                                .tooltip(s.copy_s3_uri)
                                .on_click(move |_, window, cx| {
                                    cb_uri(
                                        RowAction::CopyText {
                                            text: s3_uri.clone(),
                                            label: i18n::strings().s3_uri_label,
                                        },
                                        window,
                                        cx,
                                    );
                                }),
                        )
                        .child(
                            Button::new(("row-del", row_ix))
                                .xsmall()
                                .ghost()
                                .icon(IconName::Delete)
                                .tooltip(s.delete)
                                .on_click(move |_, window, cx| {
                                    cb_del(
                                        RowAction::DeleteNode {
                                            bucket: bkt_del.clone(),
                                            entry: e_del.clone(),
                                        },
                                        window,
                                        cx,
                                    );
                                }),
                        )
                        .into_any_element()
                    }
                }
            },
        }
    }
}

pub struct BucketBrowserPanel {
    services: AppServices,
    account: AccountConfig,
    bucket: Option<String>,
    prefix: String,
    next_token: Option<String>,
    is_truncated: bool,
    error_message: Option<SharedString>,
    focus_handle: FocusHandle,
    filter_input: Entity<InputState>,
    table_state: Entity<TableState<ObjectTableDelegate>>,
    on_open_location: OpenLocationCallback,
    on_activated: Rc<dyn Fn(PanelId, &mut App)>,
    on_close_tab: Rc<dyn Fn(PanelId, &mut Window, &mut App)>,
    on_location_changed: Rc<dyn Fn(&mut App)>,
    _subscriptions: Vec<Subscription>,
}

impl BucketBrowserPanel {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        services: AppServices,
        account: AccountConfig,
        bucket: Option<String>,
        prefix: String,
        on_open_location: OpenLocationCallback,
        on_activated: Rc<dyn Fn(PanelId, &mut App)>,
        on_close_tab: Rc<dyn Fn(PanelId, &mut Window, &mut App)>,
        on_location_changed: Rc<dyn Fn(&mut App)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let filter_input = cx
            .new(|cx| InputState::new(window, cx).placeholder(i18n::strings().filter_placeholder));

        let panel_weak = cx.weak_entity();
        let on_action: Rc<dyn Fn(RowAction, &mut Window, &mut App)> =
            Rc::new(move |action, window, cx| {
                let _ = panel_weak.update(cx, |this, cx| {
                    this.handle_row_action(action, window, cx);
                });
            });

        let is_bucket_list = bucket.is_none();
        let table_state = cx.new(|cx| {
            TableState::new(
                ObjectTableDelegate::new(is_bucket_list, bucket.clone(), on_action),
                window,
                cx,
            )
            .sortable(true)
            .row_selectable(true)
        });

        let filter_sub = cx.subscribe(&filter_input, |this, input, event, cx| {
            if matches!(event, InputEvent::Change) {
                let query = input.read(cx).value().to_string();
                this.table_state.update(cx, |table, cx| {
                    table.delegate_mut().filter_query = query;
                    table.delegate_mut().rebuild_view();
                    cx.notify();
                });
            }
        });

        let table_sub = cx.subscribe_in(&table_state, window, |this, table, event, window, cx| {
            if let TableEvent::DoubleClickedRow(row_ix) = event {
                let row = table.read(cx).delegate().visible_row(*row_ix).cloned();
                match row {
                    Some(VisibleRow::Node {
                        id,
                        bucket,
                        entry,
                        is_bucket,
                        ..
                    }) => {
                        if is_bucket || entry.is_folder {
                            let prefix = if is_bucket { String::new() } else { entry.key };
                            this.toggle_expand_node(id, bucket, prefix, window, cx);
                        } else {
                            this.download_single_object(bucket, entry, window, cx);
                        }
                    }
                    Some(VisibleRow::Status {
                        parent_id,
                        kind: StatusRowKind::LoadMore { bucket, prefix },
                        ..
                    }) => {
                        this.load_node_children(parent_id, bucket, prefix, true, window, cx);
                    }
                    _ => {}
                }
            }
        });

        let mut panel = Self {
            services,
            account,
            bucket,
            prefix,
            next_token: None,
            is_truncated: false,
            error_message: None,
            focus_handle: cx.focus_handle(),
            filter_input,
            table_state,
            on_open_location,
            on_activated,
            on_close_tab,
            on_location_changed,
            _subscriptions: vec![filter_sub, table_sub],
        };
        panel.load_page(false, window, cx);
        panel
    }

    pub fn account_id_cloned(&self) -> String {
        self.account.id.clone()
    }

    pub fn location(&self) -> SavedTab {
        SavedTab {
            account_id: self.account.id.clone(),
            bucket: self.bucket.clone(),
            prefix: self.prefix.clone(),
        }
    }

    pub fn refresh_account(&mut self, account: AccountConfig, cx: &mut Context<Self>) {
        if self.account.id == account.id {
            self.account = account;
            cx.notify();
        }
    }

    pub fn refresh_language(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let placeholder = i18n::strings().filter_placeholder;
        self.filter_input.update(cx, |input, cx| {
            input.set_placeholder(placeholder, window, cx);
        });
        self.table_state.update(cx, |table, cx| {
            table.refresh(cx);
        });
        cx.notify();
    }

    pub fn navigate_to_location(
        &mut self,
        account: AccountConfig,
        bucket: Option<String>,
        prefix: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.account = account;
        self.bucket = bucket;
        self.prefix = prefix;
        self.next_token = None;
        self.is_truncated = false;
        self.error_message = None;

        self.filter_input.update(cx, |input, cx| {
            input.set_value("", window, cx);
        });
        let is_bucket_list = self.bucket.is_none();
        let current_bucket = self.bucket.clone();
        self.table_state.update(cx, |table, cx| {
            let del = table.delegate_mut();
            del.is_bucket_list = is_bucket_list;
            del.current_bucket = current_bucket;
            del.filter_query.clear();
            del.selected_nodes.clear();
            del.expanded_nodes.clear();
            del.children.clear();
            del.root_entries.clear();
            del.rebuild_view();
            cx.notify();
        });

        self.load_page(false, window, cx);
        let on_changed = self.on_location_changed.clone();
        App::defer(cx, move |cx| {
            on_changed(cx);
        });
    }

    fn toggle_expand_node(
        &mut self,
        id: TreeNodeId,
        bucket: String,
        prefix: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let should_fetch = self.table_state.update(cx, |table, cx| {
            let del = table.delegate_mut();
            let fetch = if del.expanded_nodes.contains(&id) {
                del.expanded_nodes.remove(&id);
                false
            } else {
                del.expanded_nodes.insert(id.clone());
                !del.children.contains_key(&id)
            };
            del.rebuild_view();
            cx.notify();
            fetch
        });

        if should_fetch {
            self.load_node_children(id, bucket, prefix, false, window, cx);
        }
    }

    fn refresh_node(
        &mut self,
        id: TreeNodeId,
        bucket: String,
        prefix: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.table_state.update(cx, |table, cx| {
            let del = table.delegate_mut();
            del.expanded_nodes.insert(id.clone());
            if let Some(state) = del.children.get_mut(&id) {
                state.next_token = None;
                state.is_truncated = false;
                state.error = None;
            }
            del.rebuild_view();
            cx.notify();
        });
        self.load_node_children(id, bucket, prefix, false, window, cx);
    }

    fn load_node_children(
        &mut self,
        parent_id: TreeNodeId,
        bucket: String,
        prefix: String,
        append: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let token = self.table_state.update(cx, |table, cx| {
            let del = table.delegate_mut();
            let state = del.children.entry(parent_id.clone()).or_default();
            state.loading = true;
            state.error = None;
            let tok = if append {
                state.next_token.clone()
            } else {
                None
            };
            del.rebuild_view();
            cx.notify();
            tok
        });

        let pool = self.services.pool.clone();
        let account = self.account.clone();
        let bucket_clone = bucket.clone();
        let prefix_clone = prefix.clone();

        let rx = spawn_tokio(async move {
            let client = pool.get_client_for_bucket(&account, &bucket_clone).await;
            ops::list_objects_page(
                &client,
                &bucket_clone,
                &prefix_clone,
                token.as_deref(),
                1000,
            )
            .await
        });

        cx.spawn_in(window, async move |this, cx| {
            let result = match rx.await {
                Ok(r) => r,
                Err(_) => return,
            };
            let _ = this.update_in(cx, |this, _, cx| {
                this.table_state.update(cx, |table, cx| {
                    let del = table.delegate_mut();
                    let state = del.children.entry(parent_id.clone()).or_default();
                    state.loading = false;
                    match result {
                        Ok(page) => {
                            if append {
                                state.entries.extend(page.entries);
                            } else {
                                state.entries = page.entries;
                            }
                            state.next_token = page.next_continuation_token;
                            state.is_truncated = page.is_truncated;
                            state.error = None;
                        }
                        Err(err) => {
                            state.error = Some(err.to_string());
                        }
                    }
                    del.rebuild_view();
                    cx.notify();
                });
                cx.notify();
            });
        })
        .detach();
    }

    fn refresh_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let expanded_to_reload: Vec<(TreeNodeId, String, String)> = {
            let table = self.table_state.read(cx);
            table
                .delegate()
                .expanded_nodes
                .iter()
                .map(|id| match id {
                    TreeNodeId::Bucket(b) => (id.clone(), b.clone(), String::new()),
                    TreeNodeId::Object { bucket, key } => (id.clone(), bucket.clone(), key.clone()),
                })
                .collect()
        };

        self.table_state.update(cx, |table, cx| {
            table.delegate_mut().children.clear();
            table.delegate_mut().rebuild_view();
            cx.notify();
        });

        self.load_page(false, window, cx);
        for (id, bucket, prefix) in expanded_to_reload {
            self.load_node_children(id, bucket, prefix, false, window, cx);
        }
    }

    fn refresh_affected_parents(
        &mut self,
        bucket: &str,
        parent_prefixes: &[String],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let unique: HashSet<&str> = parent_prefixes.iter().map(|s| s.as_str()).collect();
        let mut nodes_to_refresh = Vec::new();
        let mut refresh_root = false;

        {
            let table = self.table_state.read(cx);
            let del = table.delegate();
            for pfx in unique {
                let node_id = if pfx.is_empty() {
                    TreeNodeId::Bucket(bucket.to_string())
                } else {
                    TreeNodeId::Object {
                        bucket: bucket.to_string(),
                        key: pfx.to_string(),
                    }
                };
                if del.children.contains_key(&node_id) {
                    nodes_to_refresh.push((node_id, bucket.to_string(), pfx.to_string()));
                }
                if self.bucket.as_deref() == Some(bucket) && pfx == self.prefix {
                    refresh_root = true;
                }
            }
        }

        if refresh_root {
            self.load_page(false, window, cx);
        }
        for (id, bkt, pfx) in nodes_to_refresh {
            self.load_node_children(id, bkt, pfx, false, window, cx);
        }
    }

    fn handle_row_action(
        &mut self,
        action: RowAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            RowAction::ToggleSelect(id) => {
                self.toggle_node_selection(id, cx);
            }
            RowAction::ToggleExpand { id, bucket, prefix } => {
                self.toggle_expand_node(id, bucket, prefix, window, cx);
            }
            RowAction::RefreshNode { id, bucket, prefix } => {
                self.refresh_node(id, bucket, prefix, window, cx);
            }
            RowAction::LoadMoreChildren {
                parent_id,
                bucket,
                prefix,
            } => {
                self.load_node_children(parent_id, bucket, prefix, true, window, cx);
            }
            RowAction::FocusLocation { bucket, prefix } => {
                let acc = self.account.clone();
                self.navigate_to_location(acc, Some(bucket), prefix, window, cx);
            }
            RowAction::OpenNewTab { bucket, prefix } => {
                let acc_id = self.account.id.clone();
                let on_open = self.on_open_location.clone();
                window.defer(cx, move |window, cx| {
                    on_open(acc_id, Some(bucket), prefix, OpenMode::NewTab, window, cx);
                });
            }
            RowAction::OpenSplit { bucket, prefix } => {
                let acc_id = self.account.id.clone();
                let on_open = self.on_open_location.clone();
                window.defer(cx, move |window, cx| {
                    on_open(
                        acc_id,
                        Some(bucket),
                        prefix,
                        OpenMode::SplitRight,
                        window,
                        cx,
                    );
                });
            }
            RowAction::UploadFilesTo { bucket, prefix } => {
                self.upload_files_to(bucket, prefix, window, cx);
            }
            RowAction::UploadFolderTo { bucket, prefix } => {
                self.upload_folder_to(bucket, prefix, window, cx);
            }
            RowAction::NewFolderIn { bucket, prefix } => {
                self.create_new_folder_in(bucket, prefix, window, cx);
            }
            RowAction::DownloadNode {
                bucket,
                entry,
                is_bucket,
            } => {
                if is_bucket {
                    self.download_bucket(bucket, window, cx);
                } else if entry.is_folder {
                    self.download_folder_entry(bucket, entry, window, cx);
                } else {
                    self.download_single_object(bucket, entry, window, cx);
                }
            }
            RowAction::DownloadAs { bucket, entry } => {
                self.download_object_as(bucket, entry, window, cx);
            }
            RowAction::DownloadSelected => {
                self.download_selected(window, cx);
            }
            RowAction::CopyPresignedUrl { bucket, entry } => {
                self.copy_presigned_url_for_entry(bucket, entry, window, cx);
            }
            RowAction::ShowProperties { bucket, entry } => {
                open_object_properties_dialog(
                    self.services.clone(),
                    self.account.clone(),
                    bucket,
                    entry.key,
                    window,
                    cx,
                );
            }
            RowAction::MoveObject { bucket, entry } => {
                self.prompt_move_or_copy_object(true, bucket, entry, window, cx);
            }
            RowAction::CopyObject { bucket, entry } => {
                self.prompt_move_or_copy_object(false, bucket, entry, window, cx);
            }
            RowAction::DeleteBucket { bucket } => {
                self.confirm_delete_bucket(bucket, window, cx);
            }
            RowAction::CopyText { text, label } => {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                toast::success(i18n::strings().copied_to_clipboard(label), window, cx);
            }
            RowAction::DeleteNode { bucket, entry } => {
                self.confirm_delete_entries(vec![(bucket, entry)], window, cx);
            }
            RowAction::DeleteSelected => {
                self.confirm_delete_selected(window, cx);
            }
        }
    }

    fn toggle_node_selection(&mut self, id: TreeNodeId, cx: &mut Context<Self>) {
        self.table_state.update(cx, |table, cx| {
            let selected = &mut table.delegate_mut().selected_nodes;
            if !selected.remove(&id) {
                selected.insert(id);
            }
            cx.notify();
        });
        cx.notify();
    }

    fn collapse_all(&mut self, cx: &mut Context<Self>) {
        self.table_state.update(cx, |table, cx| {
            let del = table.delegate_mut();
            if !del.expanded_nodes.is_empty() {
                del.expanded_nodes.clear();
                del.rebuild_view();
                cx.notify();
            }
        });
        cx.notify();
    }

    fn clear_selection(&mut self, cx: &mut Context<Self>) {
        self.table_state.update(cx, |table, cx| {
            table.delegate_mut().selected_nodes.clear();
            cx.notify();
        });
        cx.notify();
    }

    fn clear_selection_or_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let has_filter = !self.filter_input.read(cx).value().is_empty();
        if has_filter {
            self.filter_input.update(cx, |input, cx| {
                input.set_value("", window, cx);
            });
            self.table_state.update(cx, |table, cx| {
                table.delegate_mut().filter_query.clear();
                table.delegate_mut().rebuild_view();
                cx.notify();
            });
            cx.notify();
            return;
        }
        self.clear_selection(cx);
    }

    fn selected_total_bytes(&self, cx: &App) -> u64 {
        let table = self.table_state.read(cx);
        let del = table.delegate();
        if del.selected_nodes.is_empty() {
            return 0;
        }
        let mut seen = HashSet::new();
        let mut total = 0u64;
        for (bucket, entry, is_bucket) in del.all_known_entries() {
            if is_bucket || entry.is_folder {
                continue;
            }
            let id = TreeNodeId::Object {
                bucket,
                key: entry.key,
            };
            if del.selected_nodes.contains(&id) && seen.insert(id) {
                total = total.saturating_add(entry.size);
            }
        }
        total
    }

    fn active_target_location(&self, cx: &App) -> Option<(String, String)> {
        let table = self.table_state.read(cx);
        if let Some(row_ix) = table.selected_row()
            && let Some(VisibleRow::Node {
                bucket,
                entry,
                is_bucket,
                ..
            }) = table.delegate().visible_row(row_ix)
        {
            if *is_bucket {
                return Some((bucket.clone(), String::new()));
            }
            if entry.is_folder {
                return Some((bucket.clone(), entry.key.clone()));
            }
            return Some((bucket.clone(), parent_prefix(&entry.key)));
        }
        self.bucket
            .as_ref()
            .map(|b| (b.clone(), self.prefix.clone()))
    }

    fn selected_entries_with_bucket(&self, cx: &App) -> Vec<(String, S3Entry, bool)> {
        let table = self.table_state.read(cx);
        let delegate = table.delegate();
        if !delegate.selected_nodes.is_empty() {
            let mut out = Vec::new();
            let mut seen = HashSet::new();
            for (bucket, entry, is_bucket) in delegate.all_known_entries() {
                let id = if is_bucket {
                    TreeNodeId::Bucket(bucket.clone())
                } else {
                    TreeNodeId::Object {
                        bucket: bucket.clone(),
                        key: entry.key.clone(),
                    }
                };
                if delegate.selected_nodes.contains(&id) && seen.insert(id) {
                    out.push((bucket, entry, is_bucket));
                }
            }
            return out;
        }
        if let Some(row_ix) = table.selected_row()
            && let Some(VisibleRow::Node {
                bucket,
                entry,
                is_bucket,
                ..
            }) = delegate.visible_row(row_ix)
        {
            return vec![(bucket.clone(), entry.clone(), *is_bucket)];
        }
        Vec::new()
    }

    fn navigate_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.bucket.is_none() {
            return;
        }
        if self.prefix.is_empty() {
            let acc = self.account.clone();
            self.navigate_to_location(acc, None, String::new(), window, cx);
            return;
        }
        let parent = parent_prefix(&self.prefix);
        let acc = self.account.clone();
        let bkt = self.bucket.clone();
        self.navigate_to_location(acc, bkt, parent, window, cx);
    }

    fn load_page(&mut self, append: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.error_message = None;
        self.table_state.update(cx, |table, cx| {
            table.delegate_mut().loading = true;
            cx.notify();
        });

        let pool = self.services.pool.clone();
        let account = self.account.clone();

        let Some(bucket) = self.bucket.clone() else {
            let rx = spawn_tokio(async move {
                let client = pool.get_client(&account);
                let buckets = ops::list_buckets(&client).await?;
                for b in &buckets {
                    if let Some(region) = b.region.as_deref() {
                        pool.remember_bucket_region(&account.id, &b.name, region);
                    }
                }
                let entries = buckets
                    .into_iter()
                    .map(|b| S3Entry {
                        key: b.name.clone(),
                        display_name: b.name,
                        is_folder: true,
                        size: 0,
                        last_modified: b.created_at,
                        storage_class: b.region,
                        etag: None,
                    })
                    .collect();
                Ok::<_, s3fast_core::S3FastError>(s3fast_core::ListPage {
                    entries,
                    next_continuation_token: None,
                    is_truncated: false,
                })
            });

            cx.spawn_in(window, async move |this, cx| {
                let result = match rx.await {
                    Ok(r) => r,
                    Err(_) => return,
                };
                let _ = this.update_in(cx, |this, _, cx| {
                    this.table_state.update(cx, |table, cx| {
                        let del = table.delegate_mut();
                        del.loading = false;
                        del.is_bucket_list = true;
                        del.current_bucket = None;
                        if let Ok(ref page) = result {
                            del.set_root_entries(page.entries.clone(), false);
                        }
                        cx.notify();
                    });
                    if let Err(err) = result {
                        this.error_message = Some(err.to_string().into());
                    }
                    this.next_token = None;
                    this.is_truncated = false;
                    cx.notify();
                });
            })
            .detach();
            return;
        };

        let token = if append {
            self.next_token.clone()
        } else {
            None
        };
        let prefix = self.prefix.clone();

        let rx = spawn_tokio(async move {
            let client = pool.get_client_for_bucket(&account, &bucket).await;
            ops::list_objects_page(&client, &bucket, &prefix, token.as_deref(), 1000).await
        });

        cx.spawn_in(window, async move |this, cx| {
            let result = match rx.await {
                Ok(r) => r,
                Err(_) => return,
            };
            let _ = this.update_in(cx, |this, _, cx| {
                this.table_state.update(cx, |table, cx| {
                    let del = table.delegate_mut();
                    del.loading = false;
                    del.is_bucket_list = false;
                    if let Ok(ref page) = result {
                        del.set_root_entries(page.entries.clone(), append);
                    }
                    cx.notify();
                });

                match result {
                    Ok(page) => {
                        this.next_token = page.next_continuation_token;
                        this.is_truncated = page.is_truncated;
                    }
                    Err(err) => {
                        this.error_message = Some(err.to_string().into());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn upload_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((bucket, prefix)) = self.active_target_location(cx) else {
            toast::warning(i18n::strings().warn_select_bucket_or_folder, window, cx);
            return;
        };
        self.upload_files_to(bucket, prefix, window, cx);
    }

    fn upload_files_to(
        &mut self,
        bucket: String,
        prefix: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let account = self.account.clone();
        let transfers = self.services.transfers.clone();

        let rx = spawn_tokio(async move {
            let handles = rfd::AsyncFileDialog::new().pick_files().await?;
            let paths: Vec<PathBuf> = handles
                .into_iter()
                .map(|h| h.path().to_path_buf())
                .collect();
            Some(paths)
        });

        cx.spawn_in(window, async move |this, cx| {
            let Ok(Some(paths)) = rx.await else {
                return;
            };
            let count = paths.len();
            for path in paths {
                let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                let key = format!("{prefix}{file_name}");
                transfers.enqueue_upload(account.clone(), bucket.clone(), key, path);
            }
            let _ = this.update_in(cx, |_, window, cx| {
                toast::info(i18n::strings().uploads_queued(count), window, cx);
            });
        })
        .detach();
    }

    fn upload_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((bucket, prefix)) = self.active_target_location(cx) else {
            toast::warning(i18n::strings().warn_select_bucket_or_folder, window, cx);
            return;
        };
        self.upload_folder_to(bucket, prefix, window, cx);
    }

    fn upload_folder_to(
        &mut self,
        bucket: String,
        prefix: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let account = self.account.clone();
        let transfers = self.services.transfers.clone();

        let rx = spawn_tokio(async move {
            let handle = rfd::AsyncFileDialog::new().pick_folder().await?;
            let dir = handle.path().to_path_buf();
            transfers
                .enqueue_folder_upload(account, bucket, prefix, dir)
                .await
                .ok()
        });

        cx.spawn_in(window, async move |this, cx| {
            let Ok(Some(count)) = rx.await else {
                return;
            };
            let _ = this.update_in(cx, |_, window, cx| {
                toast::info(i18n::strings().folder_uploads_queued(count), window, cx);
            });
        })
        .detach();
    }

    fn download_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut selected = self.selected_entries_with_bucket(cx);
        let current_prefix = self.prefix.clone();
        let transfers = self.services.transfers.clone();
        let account = self.account.clone();

        if selected.is_empty()
            && let Some(bucket) = &self.bucket
            && !current_prefix.is_empty()
        {
            selected.push((
                bucket.clone(),
                S3Entry {
                    key: current_prefix.clone(),
                    display_name: current_prefix
                        .trim_end_matches('/')
                        .rsplit('/')
                        .next()
                        .unwrap_or(bucket)
                        .to_string(),
                    is_folder: true,
                    size: 0,
                    last_modified: None,
                    storage_class: None,
                    etag: None,
                },
                false,
            ));
        }

        if selected.is_empty() {
            toast::warning(i18n::strings().warn_select_download, window, cx);
            return;
        }

        let rx = spawn_tokio(async move {
            let folder = rfd::AsyncFileDialog::new().pick_folder().await?;
            let dest_dir = folder.path().to_path_buf();
            let mut total_queued = 0usize;
            for (bucket, entry, is_bucket) in selected {
                if is_bucket {
                    if let Ok(n) = transfers
                        .enqueue_prefix_download(
                            account.clone(),
                            bucket,
                            String::new(),
                            dest_dir.clone(),
                        )
                        .await
                    {
                        total_queued += n;
                    }
                } else if entry.is_folder {
                    if let Ok(n) = transfers
                        .enqueue_prefix_download(
                            account.clone(),
                            bucket,
                            entry.key,
                            dest_dir.clone(),
                        )
                        .await
                    {
                        total_queued += n;
                    }
                } else {
                    let file_name = entry
                        .key
                        .rsplit('/')
                        .next()
                        .filter(|s| !s.is_empty())
                        .unwrap_or("download")
                        .to_string();
                    transfers.enqueue_download(
                        account.clone(),
                        bucket,
                        entry.key,
                        dest_dir.join(file_name),
                        Some(entry.size),
                    );
                    total_queued += 1;
                }
            }
            Some(total_queued)
        });

        cx.spawn_in(window, async move |this, cx| {
            let Ok(Some(count)) = rx.await else {
                return;
            };
            let _ = this.update_in(cx, |_, window, cx| {
                toast::info(i18n::strings().downloads_queued(count), window, cx);
            });
        })
        .detach();
    }

    fn download_single_object(
        &mut self,
        bucket: String,
        entry: S3Entry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let account = self.account.clone();
        let transfers = self.services.transfers.clone();

        let rx = spawn_tokio(async move {
            let folder = rfd::AsyncFileDialog::new().pick_folder().await?;
            let dest_dir = folder.path().to_path_buf();
            let file_name = entry
                .key
                .rsplit('/')
                .next()
                .filter(|s| !s.is_empty())
                .unwrap_or("download")
                .to_string();
            transfers.enqueue_download(
                account,
                bucket,
                entry.key,
                dest_dir.join(file_name),
                Some(entry.size),
            );
            Some(())
        });

        cx.spawn_in(window, async move |this, cx| {
            let Ok(Some(())) = rx.await else {
                return;
            };
            let _ = this.update_in(cx, |_, window, cx| {
                toast::info(i18n::strings().download_queued, window, cx);
            });
        })
        .detach();
    }

    fn download_object_as(
        &mut self,
        bucket: String,
        entry: S3Entry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let account = self.account.clone();
        let transfers = self.services.transfers.clone();
        let default_name = entry
            .key
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or("download")
            .to_string();

        let rx = spawn_tokio(async move {
            let file = rfd::AsyncFileDialog::new()
                .set_file_name(&default_name)
                .save_file()
                .await?;
            transfers.enqueue_download(
                account,
                bucket,
                entry.key,
                file.path().to_path_buf(),
                Some(entry.size),
            );
            Some(())
        });

        cx.spawn_in(window, async move |this, cx| {
            let Ok(Some(())) = rx.await else {
                return;
            };
            let _ = this.update_in(cx, |_, window, cx| {
                toast::info(i18n::strings().download_queued, window, cx);
            });
        })
        .detach();
    }

    fn download_folder_entry(
        &mut self,
        bucket: String,
        entry: S3Entry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let account = self.account.clone();
        let transfers = self.services.transfers.clone();

        let rx = spawn_tokio(async move {
            let folder = rfd::AsyncFileDialog::new().pick_folder().await?;
            let dest_dir = folder.path().to_path_buf();
            transfers
                .enqueue_prefix_download(account, bucket, entry.key, dest_dir)
                .await
                .ok()
        });

        cx.spawn_in(window, async move |this, cx| {
            let Ok(Some(count)) = rx.await else {
                return;
            };
            let _ = this.update_in(cx, |_, window, cx| {
                toast::info(i18n::strings().downloads_queued(count), window, cx);
            });
        })
        .detach();
    }

    fn download_bucket(
        &mut self,
        bucket_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let account = self.account.clone();
        let transfers = self.services.transfers.clone();

        let rx = spawn_tokio(async move {
            let folder = rfd::AsyncFileDialog::new().pick_folder().await?;
            let dest_dir = folder.path().to_path_buf();
            transfers
                .enqueue_prefix_download(account, bucket_name, String::new(), dest_dir)
                .await
                .ok()
        });

        cx.spawn_in(window, async move |this, cx| {
            let Ok(Some(count)) = rx.await else {
                return;
            };
            let _ = this.update_in(cx, |_, window, cx| {
                toast::info(i18n::strings().bucket_downloads_queued(count), window, cx);
            });
        })
        .detach();
    }

    fn create_new_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((bucket, prefix)) = self.active_target_location(cx) else {
            toast::warning(i18n::strings().warn_select_bucket_or_folder, window, cx);
            return;
        };
        self.create_new_folder_in(bucket, prefix, window, cx);
    }

    fn create_new_folder_in(
        &mut self,
        bucket: String,
        prefix: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let panel_weak = cx.weak_entity();
        open_new_folder_dialog(
            Rc::new(move |name, window, cx| {
                let bucket_clone = bucket.clone();
                let prefix_clone = prefix.clone();
                let _ = panel_weak.update(cx, |this, cx| {
                    let full_prefix = format!("{prefix_clone}{name}/");
                    let pool = this.services.pool.clone();
                    let account = this.account.clone();
                    let bkt_req = bucket_clone.clone();
                    let rx = spawn_tokio(async move {
                        let client = pool.get_client_for_bucket(&account, &bkt_req).await;
                        ops::create_folder(&client, &bkt_req, &full_prefix).await
                    });
                    cx.spawn_in(window, async move |this, cx| {
                        let Ok(res) = rx.await else {
                            return;
                        };
                        let _ = this.update_in(cx, |this, window, cx| match res {
                            Ok(()) => {
                                toast::success(i18n::strings().folder_created, window, cx);
                                this.refresh_affected_parents(
                                    &bucket_clone,
                                    &[prefix_clone],
                                    window,
                                    cx,
                                );
                            }
                            Err(err) => {
                                toast::error(
                                    format!("{}: {err}", i18n::strings().failed_to_create_folder),
                                    window,
                                    cx,
                                );
                            }
                        });
                    })
                    .detach();
                });
            }),
            window,
            cx,
        );
    }

    fn copy_presigned_url(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selected = self.selected_entries_with_bucket(cx);
        let Some((bucket, entry, _)) = selected
            .into_iter()
            .find(|(_, e, is_bkt)| !is_bkt && !e.is_folder)
        else {
            toast::warning(i18n::strings().warn_select_file_presign, window, cx);
            return;
        };
        self.copy_presigned_url_for_entry(bucket, entry, window, cx);
    }

    fn copy_presigned_url_for_entry(
        &mut self,
        bucket: String,
        entry: S3Entry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if entry.is_folder {
            toast::warning(i18n::strings().warn_select_file_presign, window, cx);
            return;
        }

        let panel_weak = cx.weak_entity();
        let bucket_for_cb = bucket.clone();
        let key_for_cb = entry.key.clone();
        open_presign_dialog(
            bucket,
            entry.key,
            Rc::new(move |duration, expiry_label, window, cx| {
                let bkt = bucket_for_cb.clone();
                let key = key_for_cb.clone();
                let _ = panel_weak.update(cx, |this, cx| {
                    this.generate_presigned_url(bkt, key, duration, expiry_label, window, cx);
                });
            }),
            window,
            cx,
        );
    }

    fn generate_presigned_url(
        &mut self,
        bucket: String,
        key: String,
        duration: Duration,
        expiry_label: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pool = self.services.pool.clone();
        let account = self.account.clone();

        let rx = spawn_tokio(async move {
            let client = pool.get_client_for_bucket(&account, &bucket).await;
            ops::presigned_get_url(&client, &bucket, &key, duration).await
        });

        cx.spawn_in(window, async move |this, cx| {
            let Ok(res) = rx.await else {
                return;
            };
            let _ = this.update_in(cx, |_, window, cx| match res {
                Ok(url) => {
                    cx.write_to_clipboard(ClipboardItem::new_string(url));
                    toast::success(
                        i18n::strings().presigned_url_copied_custom(expiry_label),
                        window,
                        cx,
                    );
                }
                Err(err) => {
                    toast::error(
                        format!("{}: {err}", i18n::strings().failed_to_presign),
                        window,
                        cx,
                    );
                }
            });
        })
        .detach();
    }

    fn prompt_create_bucket(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let default_region = self.account.region.clone();
        let panel_weak = cx.weak_entity();
        open_create_bucket_dialog(
            default_region,
            Rc::new(move |bucket_name, region, window, cx| {
                let _ = panel_weak.update(cx, |this, cx| {
                    let pool = this.services.pool.clone();
                    let account = this.account.clone();
                    let bkt = bucket_name.clone();
                    let reg = region.clone();
                    let rx = spawn_tokio(async move {
                        let client = if reg.trim().is_empty() {
                            pool.get_client(&account)
                        } else {
                            pool.get_client_in_region(&account, &reg)
                        };
                        ops::create_bucket(&client, &bkt, &reg).await
                    });
                    cx.spawn_in(window, async move |this, cx| {
                        let Ok(res) = rx.await else {
                            return;
                        };
                        let _ = this.update_in(cx, |this, window, cx| match res {
                            Ok(()) => {
                                toast::success(i18n::strings().bucket_created, window, cx);
                                this.refresh_all(window, cx);
                            }
                            Err(err) => {
                                toast::error(
                                    format!("{}: {err}", i18n::strings().failed_to_create_bucket),
                                    window,
                                    cx,
                                );
                            }
                        });
                    })
                    .detach();
                });
            }),
            window,
            cx,
        );
    }

    fn confirm_delete_bucket(
        &mut self,
        bucket: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let panel_weak = cx.weak_entity();
        window.open_alert_dialog(cx, move |alert: AlertDialog, _, _| {
            let s = i18n::strings();
            let bkt = bucket.clone();
            let panel_weak = panel_weak.clone();

            alert
                .confirm()
                .keyboard(true)
                .close_button(true)
                .title(s.delete_bucket)
                .description(s.delete_bucket_desc(&bkt))
                .ok_text(s.delete)
                .cancel_text(s.cancel)
                .on_ok(move |_, window, cx| {
                    let bkt_inner = bkt.clone();
                    let _ = panel_weak.update(cx, |this, cx| {
                        let pool = this.services.pool.clone();
                        let account = this.account.clone();
                        let rx = spawn_tokio(async move {
                            let client = pool.get_client_for_bucket(&account, &bkt_inner).await;
                            ops::delete_bucket(&client, &bkt_inner).await
                        });
                        cx.spawn_in(window, async move |this, cx| {
                            let Ok(res) = rx.await else {
                                return;
                            };
                            let _ = this.update_in(cx, |this, window, cx| match res {
                                Ok(()) => {
                                    toast::success(i18n::strings().bucket_deleted, window, cx);
                                    this.refresh_all(window, cx);
                                }
                                Err(err) => {
                                    toast::error(
                                        format!(
                                            "{}: {err}",
                                            i18n::strings().failed_to_delete_bucket
                                        ),
                                        window,
                                        cx,
                                    );
                                }
                            });
                        })
                        .detach();
                    });
                    true
                })
        });
    }

    fn prompt_move_or_copy_object(
        &mut self,
        is_move: bool,
        src_bucket: String,
        entry: S3Entry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let panel_weak = cx.weak_entity();
        let src_bkt_cb = src_bucket.clone();
        let src_key_cb = entry.key.clone();

        open_move_copy_dialog(
            is_move,
            src_bucket,
            entry.key,
            Rc::new(move |dst_bucket, dst_key, window, cx| {
                let src_bkt = src_bkt_cb.clone();
                let src_key = src_key_cb.clone();
                let _ = panel_weak.update(cx, |this, cx| {
                    let pool = this.services.pool.clone();
                    let account = this.account.clone();
                    let src_parent = parent_prefix(&src_key);
                    let dst_parent = parent_prefix(&dst_key);
                    let src_bkt_ref = src_bkt.clone();
                    let dst_bkt_ref = dst_bucket.clone();
                    let rx = spawn_tokio(async move {
                        let client = pool.get_client_for_bucket(&account, &dst_bucket).await;
                        if is_move {
                            ops::move_object(&client, &src_bkt, &src_key, &dst_bucket, &dst_key)
                                .await
                        } else {
                            ops::copy_object(&client, &src_bkt, &src_key, &dst_bucket, &dst_key)
                                .await
                        }
                    });
                    cx.spawn_in(window, async move |this, cx| {
                        let Ok(res) = rx.await else {
                            return;
                        };
                        let _ = this.update_in(cx, |this, window, cx| match res {
                            Ok(()) => {
                                let s = i18n::strings();
                                toast::success(
                                    if is_move {
                                        s.object_moved
                                    } else {
                                        s.object_copied
                                    },
                                    window,
                                    cx,
                                );
                                this.refresh_affected_parents(
                                    &src_bkt_ref,
                                    &[src_parent],
                                    window,
                                    cx,
                                );
                                this.refresh_affected_parents(
                                    &dst_bkt_ref,
                                    &[dst_parent],
                                    window,
                                    cx,
                                );
                            }
                            Err(err) => {
                                let s = i18n::strings();
                                toast::error(
                                    format!(
                                        "{}: {err}",
                                        if is_move {
                                            s.failed_to_move
                                        } else {
                                            s.failed_to_copy
                                        }
                                    ),
                                    window,
                                    cx,
                                );
                            }
                        });
                    })
                    .detach();
                });
            }),
            window,
            cx,
        );
    }

    fn handle_dropped_paths(
        &mut self,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if paths.is_empty() {
            return;
        }
        let Some((bucket, prefix)) = self.active_target_location(cx) else {
            toast::warning(i18n::strings().warn_select_bucket_or_folder, window, cx);
            return;
        };

        let account = self.account.clone();
        let transfers = self.services.transfers.clone();

        let rx = spawn_tokio(async move {
            let mut total = 0usize;
            for path in paths {
                if path.is_dir() {
                    if let Ok(n) = transfers
                        .enqueue_folder_upload(
                            account.clone(),
                            bucket.clone(),
                            prefix.clone(),
                            path,
                        )
                        .await
                    {
                        total += n;
                    }
                } else if path.is_file()
                    && let Some(file_name) = path.file_name().and_then(|n| n.to_str())
                {
                    let key = format!("{prefix}{file_name}");
                    transfers.enqueue_upload(account.clone(), bucket.clone(), key, path);
                    total += 1;
                }
            }
            total
        });

        cx.spawn_in(window, async move |this, cx| {
            let Ok(count) = rx.await else {
                return;
            };
            if count == 0 {
                return;
            }
            let _ = this.update_in(cx, |_, window, cx| {
                toast::info(i18n::strings().drop_files_queued(count), window, cx);
            });
        })
        .detach();
    }

    fn query_remote_prefix(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(bucket) = self.bucket.clone() else {
            return;
        };
        let raw = self
            .filter_input
            .read(cx)
            .value()
            .trim()
            .trim_start_matches('/')
            .to_string();
        if raw.is_empty() {
            self.load_page(false, window, cx);
            return;
        }

        let target_prefix = format!("{}{}", self.prefix, raw);
        self.error_message = None;
        self.table_state.update(cx, |table, cx| {
            let del = table.delegate_mut();
            del.loading = true;
            del.filter_query.clear();
            cx.notify();
        });

        let pool = self.services.pool.clone();
        let account = self.account.clone();
        let rx = spawn_tokio(async move {
            let client = pool.get_client_for_bucket(&account, &bucket).await;
            ops::list_objects_page(&client, &bucket, &target_prefix, None, 1000).await
        });

        cx.spawn_in(window, async move |this, cx| {
            let Ok(result) = rx.await else {
                return;
            };
            let _ = this.update_in(cx, |this, _, cx| {
                this.table_state.update(cx, |table, cx| {
                    let del = table.delegate_mut();
                    del.loading = false;
                    if let Ok(ref page) = result {
                        del.set_root_entries(page.entries.clone(), false);
                    }
                    cx.notify();
                });
                match result {
                    Ok(page) => {
                        this.next_token = page.next_continuation_token;
                        this.is_truncated = page.is_truncated;
                    }
                    Err(err) => {
                        this.error_message = Some(err.to_string().into());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn confirm_delete_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selected: Vec<(String, S3Entry)> = self
            .selected_entries_with_bucket(cx)
            .into_iter()
            .filter_map(|(bucket, entry, is_bucket)| (!is_bucket).then_some((bucket, entry)))
            .collect();
        if selected.is_empty() {
            toast::warning(i18n::strings().warn_select_delete, window, cx);
            return;
        }
        self.confirm_delete_entries(selected, window, cx);
    }

    fn confirm_delete_entries(
        &mut self,
        selected: Vec<(String, S3Entry)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if selected.is_empty() {
            return;
        }

        let count = selected.len();
        let panel_weak = cx.weak_entity();
        window.open_alert_dialog(cx, move |alert: AlertDialog, _, _| {
            let s = i18n::strings();
            let selected = selected.clone();
            let panel_weak = panel_weak.clone();

            alert
                .confirm()
                .keyboard(true)
                .close_button(true)
                .title(s.delete_objects_title)
                .description(s.delete_objects_desc(count))
                .ok_text(s.delete)
                .cancel_text(s.cancel)
                .on_ok(move |_, window, cx| {
                    let selected_inner = selected.clone();
                    let _ = panel_weak.update(cx, |this, cx| {
                        let pool = this.services.pool.clone();
                        let account = this.account.clone();
                        let mut by_bucket: HashMap<String, Vec<S3Entry>> = HashMap::new();
                        let mut affected_parents: HashMap<String, Vec<String>> = HashMap::new();

                        for (bucket, entry) in selected_inner {
                            affected_parents
                                .entry(bucket.clone())
                                .or_default()
                                .push(parent_prefix(&entry.key));
                            by_bucket.entry(bucket).or_default().push(entry);
                        }

                        let rx = spawn_tokio(async move {
                            let mut total = 0usize;
                            for (bucket, entries) in by_bucket {
                                let client = pool.get_client_for_bucket(&account, &bucket).await;
                                let mut single_keys = Vec::new();
                                for entry in entries {
                                    if entry.is_folder {
                                        total += ops::delete_prefix_recursive(
                                            &client, &bucket, &entry.key,
                                        )
                                        .await?;
                                    } else {
                                        single_keys.push(entry.key);
                                    }
                                }
                                if !single_keys.is_empty() {
                                    total +=
                                        ops::delete_keys(&client, &bucket, &single_keys).await?;
                                }
                            }
                            Ok::<usize, s3fast_core::S3FastError>(total)
                        });

                        cx.spawn_in(window, async move |this, cx| {
                            let Ok(res) = rx.await else {
                                return;
                            };
                            let _ = this.update_in(cx, |this, window, cx| match res {
                                Ok(n) => {
                                    toast::success(i18n::strings().objects_deleted(n), window, cx);
                                    this.table_state.update(cx, |table, _| {
                                        table.delegate_mut().selected_nodes.clear();
                                    });
                                    for (bucket, parents) in affected_parents {
                                        this.refresh_affected_parents(
                                            &bucket, &parents, window, cx,
                                        );
                                    }
                                }
                                Err(err) => {
                                    toast::error(
                                        format!("{}: {err}", i18n::strings().failed_to_delete),
                                        window,
                                        cx,
                                    );
                                }
                            });
                        })
                        .detach();
                    });
                    true
                })
        });
    }

    fn breadcrumbs(&self) -> Vec<(String, Option<String>, String)> {
        let mut crumbs = vec![(self.account.name.clone(), None, String::new())];
        if let Some(bucket) = &self.bucket {
            crumbs.push((bucket.clone(), Some(bucket.clone()), String::new()));
            let mut acc = String::new();
            for seg in self.prefix.split('/').filter(|s| !s.is_empty()) {
                acc.push_str(seg);
                acc.push('/');
                crumbs.push((seg.to_string(), Some(bucket.clone()), acc.clone()));
            }
        }
        crumbs
    }
}

impl EventEmitter<PanelEvent> for BucketBrowserPanel {}

impl Focusable for BucketBrowserPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl BasePanel for BucketBrowserPanel {
    fn panel_name(&self) -> &'static str {
        "BucketBrowserPanel"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }

    fn set_active(&mut self, active: bool, _window: &mut Window, cx: &mut Context<Self>) {
        if active {
            let panel_id = PanelId::from(cx.entity_id());
            let on_activated = self.on_activated.clone();
            App::defer(cx, move |cx| {
                on_activated(panel_id, cx);
            });
        }
    }
}

impl Panel for BucketBrowserPanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        None
    }

    fn title(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let panel_id = PanelId::from(cx.entity_id());
        let on_close_mid = self.on_close_tab.clone();
        let on_close_btn = self.on_close_tab.clone();
        let accent = parse_hex_color(self.account.color.as_deref());
        let account_name = self.account.name.clone();
        let bucket_suffix = self.bucket.as_ref().map(|b| format!(": {b}"));

        h_flex()
            .id(("tab-title-hit", panel_id.as_u64()))
            .h_full()
            .items_center()
            .gap_1p5()
            .on_mouse_down(MouseButton::Middle, move |_, window, cx| {
                cx.stop_propagation();
                on_close_mid(panel_id, window, cx);
            })
            .when_some(accent, |row, c| {
                row.child(
                    div()
                        .w(px(8.))
                        .h(px(8.))
                        .rounded_full()
                        .bg(c)
                        .flex_shrink_0(),
                )
            })
            .child(
                div()
                    .when_some(accent, |d, c| d.text_color(c))
                    .child(account_name),
            )
            .when_some(bucket_suffix, |row, b| row.child(b))
            .child(
                Button::new(("tab-close-btn", panel_id.as_u64()))
                    .icon(IconName::Close)
                    .xsmall()
                    .ghost()
                    .tab_stop(false)
                    .ml_1()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        on_close_btn(panel_id, window, cx);
                    }),
            )
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        None
    }

    fn toolbar_buttons(&mut self, _: &mut Window, cx: &mut Context<Self>) -> Option<Vec<Button>> {
        let s = i18n::strings();
        let acc_id = self.account.id.clone();
        let bucket = self.bucket.clone();
        let prefix = self.prefix.clone();
        let on_split = self.on_open_location.clone();
        let weak = cx.weak_entity();

        Some(vec![
            Button::new("tab-refresh")
                .xsmall()
                .ghost()
                .icon(IconName::RefreshCw)
                .tooltip(s.refresh_tree_tooltip)
                .on_click(move |_, window, cx| {
                    let _ = weak.update(cx, |this, cx| this.refresh_all(window, cx));
                }),
            Button::new("tab-split")
                .xsmall()
                .ghost()
                .icon(IconName::LayoutDashboard)
                .tooltip(s.open_split_tab_tooltip)
                .on_click(move |_, window, cx| {
                    on_split(
                        acc_id.clone(),
                        bucket.clone(),
                        prefix.clone(),
                        OpenMode::SplitRight,
                        window,
                        cx,
                    );
                }),
        ])
    }
}

impl Render for BucketBrowserPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = i18n::strings();
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let danger = cx.theme().danger;
        let accent = parse_hex_color(self.account.color.as_deref());
        let in_bucket = self.bucket.is_some();

        let (selected_count, visible_count, root_count, has_expanded) = {
            let table = self.table_state.read(cx);
            let del = table.delegate();
            (
                del.selected_nodes.len(),
                del.visible_rows.len(),
                del.root_entries.len(),
                !del.expanded_nodes.is_empty(),
            )
        };
        let selected_bytes = self.selected_total_bytes(cx);
        let selected_items = self.selected_entries_with_bucket(cx);
        let has_upload_target = self.active_target_location(cx).is_some();
        let has_download_target = selected_count > 0 || (in_bucket && !self.prefix.is_empty());
        let can_delete = selected_items.iter().any(|(_, _, is_bucket)| !*is_bucket);
        let can_presign = selected_items
            .iter()
            .any(|(_, e, is_bucket)| !*is_bucket && !e.is_folder);

        let crumbs = self.breadcrumbs();
        let crumbs_len = crumbs.len();
        let current_s3_uri = self
            .bucket
            .as_ref()
            .map(|b| format!("s3://{}/{}", b, self.prefix));

        v_flex()
            .size_full()
            .overflow_hidden()
            .track_focus(&self.focus_handle)
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                this.handle_dropped_paths(paths.paths().to_vec(), window, cx);
            }))
            .on_action(cx.listener(|this, _: &RefreshTree, window, cx| {
                this.refresh_all(window, cx);
            }))
            .on_action(cx.listener(|this, _: &FocusFilter, window, cx| {
                window.focus(&this.filter_input.focus_handle(cx), cx);
            }))
            .on_action(cx.listener(|this, _: &ClearSelectionOrFilter, window, cx| {
                this.clear_selection_or_filter(window, cx);
            }))
            .when_some(accent, |col, c| {
                col.child(div().h(px(3.)).w_full().flex_shrink_0().bg(c))
            })
            .child(
                // Breadcrumbs & Filter bar
                h_flex()
                    .w_full()
                    .flex_shrink_0()
                    .px_3()
                    .py_2()
                    .gap_2()
                    .items_center()
                    .when_some(accent, |row, c| row.bg(c.opacity(0.08)))
                    .border_b_1()
                    .border_color(border)
                    .when_some(accent, |row, c| {
                        row.child(
                            div()
                                .w(px(8.))
                                .h(px(8.))
                                .rounded_full()
                                .bg(c)
                                .flex_shrink_0(),
                        )
                    })
                    .child(
                        Button::new("nav-up")
                            .xsmall()
                            .secondary()
                            .disabled(!in_bucket)
                            .icon(IconName::ArrowUp)
                            .tooltip(s.parent_folder_tooltip)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.navigate_up(window, cx);
                            })),
                    )
                    .child(
                        h_flex()
                            .flex_1()
                            .items_center()
                            .gap_1()
                            .overflow_hidden()
                            .children(crumbs.into_iter().enumerate().map(
                                |(ix, (label, target_bucket, target_prefix))| {
                                    let is_last = ix + 1 == crumbs_len;
                                    h_flex()
                                        .items_center()
                                        .gap_1()
                                        .when(ix > 0, |row| {
                                            row.child(
                                                Icon::new(IconName::ChevronRight)
                                                    .size_3()
                                                    .text_color(muted),
                                            )
                                        })
                                        .child(
                                            Button::new(("crumb", ix))
                                                .xsmall()
                                                .ghost()
                                                .label(label)
                                                .when(is_last, |b| b.font_semibold())
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        let acc = this.account.clone();
                                                        this.navigate_to_location(
                                                            acc,
                                                            target_bucket.clone(),
                                                            target_prefix.clone(),
                                                            window,
                                                            cx,
                                                        );
                                                    },
                                                )),
                                        )
                                },
                            ))
                            .when_some(current_s3_uri, |row, uri| {
                                row.child(
                                    Button::new("crumb-copy-uri")
                                        .xsmall()
                                        .ghost()
                                        .icon(IconName::Copy)
                                        .tooltip(s.copy_current_s3_uri_tooltip)
                                        .on_click(move |_, window, cx| {
                                            let s = i18n::strings();
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                uri.clone(),
                                            ));
                                            toast::success(
                                                s.copied_to_clipboard(s.s3_uri_label),
                                                window,
                                                cx,
                                            );
                                        }),
                                )
                            }),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .items_center()
                            .child(
                                div()
                                    .w(px(235.))
                                    .child(Input::new(&self.filter_input).xsmall().cleanable(true)),
                            )
                            .when(in_bucket, |row| {
                                row.child(
                                    Button::new("filter-remote-prefix")
                                        .xsmall()
                                        .secondary()
                                        .icon(IconName::Search)
                                        .label(s.remote_prefix_btn)
                                        .tooltip(s.remote_prefix_tooltip)
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.query_remote_prefix(window, cx);
                                        })),
                                )
                            }),
                    ),
            )
            .child(
                // Action toolbar
                h_flex()
                    .w_full()
                    .flex_shrink_0()
                    .px_3()
                    .py_1p5()
                    .gap_1p5()
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(border)
                    .child(
                        h_flex()
                            .gap_1p5()
                            .flex_wrap()
                            .when(!in_bucket, |row| {
                                row.child(
                                    Button::new("act-new-bucket")
                                        .small()
                                        .primary()
                                        .icon(IconName::Plus)
                                        .label(s.new_bucket)
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.prompt_create_bucket(window, cx);
                                        })),
                                )
                            })
                            .child(
                                Button::new("act-upload-files")
                                    .small()
                                    .with_variant(if in_bucket {
                                        gpui_kit::component::button::ButtonVariant::Primary
                                    } else {
                                        gpui_kit::component::button::ButtonVariant::Secondary
                                    })
                                    .disabled(!has_upload_target)
                                    .icon(IconName::ArrowUp)
                                    .label(s.upload_files)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.upload_files(window, cx);
                                    })),
                            )
                            .child(
                                Button::new("act-upload-folder")
                                    .small()
                                    .secondary()
                                    .disabled(!has_upload_target)
                                    .icon(IconName::FolderOpen)
                                    .label(s.upload_folder)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.upload_folder(window, cx);
                                    })),
                            )
                            .child(
                                Button::new("act-new-folder")
                                    .small()
                                    .secondary()
                                    .disabled(!has_upload_target)
                                    .icon(IconName::Plus)
                                    .label(s.new_folder)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.create_new_folder(window, cx);
                                    })),
                            )
                            .child(
                                Button::new("act-download")
                                    .small()
                                    .secondary()
                                    .disabled(!has_download_target)
                                    .icon(IconName::ArrowDown)
                                    .label(if selected_count > 0 {
                                        format!("{} ({selected_count})", s.download)
                                    } else {
                                        s.download.to_string()
                                    })
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.download_selected(window, cx);
                                    })),
                            )
                            .child(
                                Button::new("act-presign")
                                    .small()
                                    .secondary()
                                    .disabled(!can_presign)
                                    .icon(IconName::ExternalLink)
                                    .label(s.presigned_url)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.copy_presigned_url(window, cx);
                                    })),
                            )
                            .child(
                                Button::new("act-delete")
                                    .small()
                                    .danger()
                                    .disabled(!can_delete)
                                    .icon(IconName::Delete)
                                    .label(if selected_count > 0 {
                                        format!("{} ({selected_count})", s.delete)
                                    } else {
                                        s.delete.to_string()
                                    })
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.confirm_delete_selected(window, cx);
                                    })),
                            )
                            .child(
                                Button::new("act-collapse-all")
                                    .small()
                                    .ghost()
                                    .disabled(!has_expanded)
                                    .icon(IconName::Minimize)
                                    .tooltip(s.collapse_all_tooltip)
                                    .label(s.collapse_all)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.collapse_all(cx);
                                    })),
                            ),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1p5()
                            .when(selected_count > 0, |row| {
                                row.child(
                                    Button::new("act-clear-sel")
                                        .xsmall()
                                        .ghost()
                                        .icon(IconName::Close)
                                        .label(s.clear)
                                        .tooltip(s.clear_selection_tooltip)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.clear_selection(cx);
                                        })),
                                )
                            })
                            .child(
                                Label::new({
                                    let bytes_fmt =
                                        (selected_bytes > 0).then(|| format_bytes(selected_bytes));
                                    s.item_count_summary(
                                        selected_count,
                                        bytes_fmt.as_deref(),
                                        visible_count,
                                        root_count,
                                        in_bucket,
                                    )
                                })
                                .id("browser-item-count")
                                .text_xs()
                                .text_color(muted),
                            ),
                    ),
            )
            .when_some(self.error_message.clone(), |col, err| {
                col.child(
                    h_flex()
                        .w_full()
                        .px_3()
                        .py_1p5()
                        .gap_2()
                        .items_center()
                        .justify_between()
                        .bg(danger.opacity(0.10))
                        .border_b_1()
                        .border_color(danger.opacity(0.35))
                        .child(
                            h_flex()
                                .flex_1()
                                .gap_2()
                                .items_center()
                                .overflow_hidden()
                                .child(
                                    Icon::new(IconName::TriangleAlert)
                                        .size_4()
                                        .text_color(danger),
                                )
                                .child(div().text_xs().text_color(danger).truncate().child(err)),
                        )
                        .child(
                            h_flex()
                                .gap_1()
                                .flex_shrink_0()
                                .child(
                                    Button::new("err-retry")
                                        .xsmall()
                                        .ghost()
                                        .icon(IconName::RefreshCw)
                                        .label(s.retry)
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.refresh_all(window, cx);
                                        })),
                                )
                                .child(
                                    Button::new("err-dismiss")
                                        .xsmall()
                                        .ghost()
                                        .icon(IconName::Close)
                                        .tooltip(s.dismiss)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.error_message = None;
                                            cx.notify();
                                        })),
                                ),
                        ),
                )
            })
            .child(
                div().flex_1().min_h_0().w_full().overflow_hidden().child(
                    DataTable::new(&self.table_state)
                        .stripe(true)
                        .bordered(false),
                ),
            )
            .when(self.is_truncated, |col| {
                col.child(
                    h_flex()
                        .px_3()
                        .py_1p5()
                        .justify_center()
                        .border_t_1()
                        .border_color(border)
                        .child(
                            Button::new("load-more")
                                .small()
                                .secondary()
                                .label(s.load_more_objects)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.load_page(true, window, cx);
                                })),
                        ),
                )
            })
    }
}
