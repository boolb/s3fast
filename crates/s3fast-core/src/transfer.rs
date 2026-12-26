use std::collections::{HashMap, HashSet};
use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use aws_sdk_s3::Client;
use aws_sdk_s3::primitives::ByteStream;
use aws_sdk_s3::types::{CompletedMultipartUpload, CompletedPart};
use serde::{Deserialize, Serialize};
use tokio::sync::{Notify, Semaphore, broadcast};
use tokio::task::JoinSet;
use uuid::Uuid;
use walkdir::WalkDir;

use crate::accounts::{AccountConfig, AppConfig, TransferSettings};
use crate::client::AccountPool;
use crate::error::{Result, S3FastError};
use crate::ops;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransferDirection {
    Download,
    Upload,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransferStatus {
    Queued,
    Running,
    Paused,
    Completed,
    Failed(String),
    Cancelled,
}

impl TransferStatus {
    pub fn is_finished(&self) -> bool {
        matches!(self, Self::Completed | Self::Failed(_) | Self::Cancelled)
    }
}

#[derive(Debug, Clone)]
pub struct TransferSnapshot {
    pub id: String,
    pub account_id: String,
    pub account_name: String,
    pub bucket: String,
    pub key: String,
    pub local_path: PathBuf,
    pub direction: TransferDirection,
    pub status: TransferStatus,
    pub total_bytes: u64,
    pub transferred_bytes: u64,
    pub speed_bytes_per_sec: f64,
    pub eta_secs: Option<u64>,
    pub total_parts: usize,
    pub completed_parts: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PersistedTransfer {
    id: String,
    account_id: String,
    account_name: String,
    bucket: String,
    key: String,
    local_path: PathBuf,
    direction: TransferDirection,
    status: TransferStatus,
    total_bytes: u64,
    #[serde(default)]
    chunk_size_bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    etag: Option<String>,
    #[serde(default)]
    total_parts: usize,
    #[serde(default)]
    completed_download_parts: Vec<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    upload_id: Option<String>,
    #[serde(default)]
    completed_upload_parts: HashMap<i32, String>,
}

fn default_store_version() -> u32 {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PersistedTransferStore {
    #[serde(default = "default_store_version")]
    version: u32,
    #[serde(default)]
    transfers: Vec<PersistedTransfer>,
}

impl Default for PersistedTransferStore {
    fn default() -> Self {
        Self {
            version: default_store_version(),
            transfers: Vec::new(),
        }
    }
}

#[derive(Default)]
struct JobRuntime {
    status: Option<TransferStatus>,
    total_bytes: u64,
    chunk_size_bytes: u64,
    etag: Option<String>,
    total_parts: usize,
    completed_download_parts: HashSet<usize>,
    upload_id: Option<String>,
    completed_upload_parts: HashMap<i32, String>,
    speed_bytes_per_sec: f64,
    eta_secs: Option<u64>,
}

struct TransferJob {
    id: String,
    account_id: String,
    account_name: RwLock<String>,
    account: RwLock<Option<AccountConfig>>,
    bucket: String,
    key: String,
    local_path: PathBuf,
    direction: TransferDirection,
    transferred_bytes: AtomicU64,
    runner_active: AtomicBool,
    control_notify: Notify,
    runtime: Mutex<JobRuntime>,
}

struct RunnerGuard {
    job: Arc<TransferJob>,
}

impl Drop for RunnerGuard {
    fn drop(&mut self) {
        self.job.runner_active.store(false, Ordering::Release);
    }
}

fn completed_download_bytes(
    total_bytes: u64,
    chunk_size: u64,
    completed_parts: &HashSet<usize>,
) -> u64 {
    if total_bytes == 0 || chunk_size == 0 {
        return 0;
    }
    completed_parts
        .iter()
        .filter_map(|&ix| {
            let start = (ix as u64).checked_mul(chunk_size)?;
            if start >= total_bytes {
                return None;
            }
            let end = start.saturating_add(chunk_size).min(total_bytes);
            Some(end - start)
        })
        .sum()
}

fn completed_upload_bytes(
    total_bytes: u64,
    chunk_size: u64,
    completed_parts: &HashMap<i32, String>,
) -> u64 {
    if total_bytes == 0 || chunk_size == 0 {
        return 0;
    }
    completed_parts
        .keys()
        .filter_map(|&part_num| {
            if part_num < 1 {
                return None;
            }
            let ix = (part_num - 1) as u64;
            let start = ix.checked_mul(chunk_size)?;
            if start >= total_bytes {
                return None;
            }
            let end = start.saturating_add(chunk_size).min(total_bytes);
            Some(end - start)
        })
        .sum()
}

impl TransferJob {
    fn snapshot(&self) -> TransferSnapshot {
        let rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
        let status = rt.status.clone().unwrap_or(TransferStatus::Queued);
        let completed_parts = match self.direction {
            TransferDirection::Download => rt.completed_download_parts.len(),
            TransferDirection::Upload => rt.completed_upload_parts.len(),
        };
        let account_name = self
            .account_name
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        TransferSnapshot {
            id: self.id.clone(),
            account_id: self.account_id.clone(),
            account_name,
            bucket: self.bucket.clone(),
            key: self.key.clone(),
            local_path: self.local_path.clone(),
            direction: self.direction,
            status,
            total_bytes: rt.total_bytes,
            transferred_bytes: self.transferred_bytes.load(Ordering::Relaxed),
            speed_bytes_per_sec: rt.speed_bytes_per_sec,
            eta_secs: rt.eta_secs,
            total_parts: rt.total_parts,
            completed_parts,
        }
    }

    fn to_persisted(&self) -> PersistedTransfer {
        let rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
        let status = rt.status.clone().unwrap_or(TransferStatus::Queued);
        let mut completed_download_parts: Vec<usize> =
            rt.completed_download_parts.iter().copied().collect();
        completed_download_parts.sort_unstable();
        let account_name = self
            .account_name
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        PersistedTransfer {
            id: self.id.clone(),
            account_id: self.account_id.clone(),
            account_name,
            bucket: self.bucket.clone(),
            key: self.key.clone(),
            local_path: self.local_path.clone(),
            direction: self.direction,
            status,
            total_bytes: rt.total_bytes,
            chunk_size_bytes: rt.chunk_size_bytes,
            etag: rt.etag.clone(),
            total_parts: rt.total_parts,
            completed_download_parts,
            upload_id: rt.upload_id.clone(),
            completed_upload_parts: rt.completed_upload_parts.clone(),
        }
    }

    fn status(&self) -> TransferStatus {
        self.runtime
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .status
            .clone()
            .unwrap_or(TransferStatus::Queued)
    }

    fn set_status(&self, status: TransferStatus) {
        let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
        if status.is_finished() || matches!(status, TransferStatus::Paused) {
            rt.speed_bytes_per_sec = 0.0;
            rt.eta_secs = None;
        }
        rt.status = Some(status);
        self.control_notify.notify_waiters();
    }

    fn is_paused_or_cancelled(&self) -> Option<bool> {
        match self.status() {
            TransferStatus::Cancelled => Some(true),
            TransferStatus::Paused => Some(false),
            _ => None,
        }
    }
}

pub struct TransferManager {
    pool: Arc<AccountPool>,
    rt: tokio::runtime::Handle,
    settings: RwLock<TransferSettings>,
    concurrency: Arc<Semaphore>,
    jobs: Mutex<Vec<Arc<TransferJob>>>,
    tx: broadcast::Sender<Vec<TransferSnapshot>>,
    storage_path: Option<PathBuf>,
    persist_dirty: AtomicBool,
    persist_notify: Notify,
    save_lock: Mutex<()>,
}

impl TransferManager {
    pub fn default_storage_path() -> Option<PathBuf> {
        AppConfig::app_data_dir()
            .ok()
            .map(|dir| dir.join("transfers.json"))
    }

    pub fn new(pool: Arc<AccountPool>, settings: TransferSettings) -> Arc<Self> {
        Self::new_with_storage(pool, settings, &[], Self::default_storage_path())
    }

    pub fn new_with_accounts(
        pool: Arc<AccountPool>,
        settings: TransferSettings,
        accounts: &[AccountConfig],
    ) -> Arc<Self> {
        Self::new_with_storage(pool, settings, accounts, Self::default_storage_path())
    }

    pub fn new_with_storage(
        pool: Arc<AccountPool>,
        settings: TransferSettings,
        accounts: &[AccountConfig],
        storage_path: Option<PathBuf>,
    ) -> Arc<Self> {
        let (tx, _) = broadcast::channel(64);
        let max_transfers = settings.max_concurrent_transfers.max(1);
        let (restored_jobs, needs_save) = storage_path
            .as_deref()
            .map(|path| Self::load_persisted_jobs(path, accounts))
            .unwrap_or_default();

        let manager = Arc::new(Self {
            pool,
            rt: tokio::runtime::Handle::current(),
            settings: RwLock::new(settings),
            concurrency: Arc::new(Semaphore::new(max_transfers)),
            jobs: Mutex::new(restored_jobs),
            tx,
            storage_path,
            persist_dirty: AtomicBool::new(needs_save),
            persist_notify: Notify::new(),
            save_lock: Mutex::new(()),
        });
        manager.spawn_telemetry_loop();
        manager.spawn_persistence_loop();
        if needs_save {
            manager.persist_notify.notify_one();
        }
        manager
    }

    fn load_persisted_jobs(
        path: &Path,
        accounts: &[AccountConfig],
    ) -> (Vec<Arc<TransferJob>>, bool) {
        let store = read_store_from_disk(path);
        let Some(store) = store else {
            return (Vec::new(), false);
        };

        let mut needs_save = false;
        let mut jobs = Vec::with_capacity(store.transfers.len());
        for item in store.transfers {
            let account = accounts.iter().find(|a| a.id == item.account_id).cloned();
            let account_name = account
                .as_ref()
                .map(|a| a.name.clone())
                .unwrap_or_else(|| item.account_name.clone());

            let status = match item.status {
                TransferStatus::Running | TransferStatus::Queued => {
                    needs_save = true;
                    if account.is_some() {
                        TransferStatus::Paused
                    } else {
                        TransferStatus::Failed("Account no longer exists".into())
                    }
                }
                TransferStatus::Paused if account.is_none() => {
                    needs_save = true;
                    TransferStatus::Failed("Account no longer exists".into())
                }
                other => other,
            };

            let completed_download_parts: HashSet<usize> =
                item.completed_download_parts.into_iter().collect();

            let transferred = if status == TransferStatus::Completed {
                item.total_bytes
            } else {
                match item.direction {
                    TransferDirection::Download => completed_download_bytes(
                        item.total_bytes,
                        item.chunk_size_bytes,
                        &completed_download_parts,
                    ),
                    TransferDirection::Upload => completed_upload_bytes(
                        item.total_bytes,
                        item.chunk_size_bytes,
                        &item.completed_upload_parts,
                    ),
                }
            };

            jobs.push(Arc::new(TransferJob {
                id: item.id,
                account_id: item.account_id,
                account_name: RwLock::new(account_name),
                account: RwLock::new(account),
                bucket: item.bucket,
                key: item.key,
                local_path: item.local_path,
                direction: item.direction,
                transferred_bytes: AtomicU64::new(transferred),
                runner_active: AtomicBool::new(false),
                control_notify: Notify::new(),
                runtime: Mutex::new(JobRuntime {
                    status: Some(status),
                    total_bytes: item.total_bytes,
                    chunk_size_bytes: item.chunk_size_bytes,
                    etag: item.etag,
                    total_parts: item.total_parts,
                    completed_download_parts,
                    upload_id: item.upload_id,
                    completed_upload_parts: item.completed_upload_parts,
                    speed_bytes_per_sec: 0.0,
                    eta_secs: None,
                }),
            }));
        }

        (jobs, needs_save)
    }

    fn spawn_persistence_loop(self: &Arc<Self>) {
        if self.storage_path.is_none() {
            return;
        }
        let weak = Arc::downgrade(self);
        self.rt.spawn(async move {
            loop {
                let Some(mgr) = weak.upgrade() else {
                    break;
                };
                mgr.persist_notify.notified().await;
                drop(mgr);
                tokio::time::sleep(Duration::from_millis(150)).await;
                let Some(mgr) = weak.upgrade() else {
                    break;
                };
                if mgr.persist_dirty.load(Ordering::Acquire) {
                    let _ = tokio::task::spawn_blocking(move || mgr.persist_now()).await;
                }
            }
        });
    }

    fn mark_dirty(&self) {
        if self.storage_path.is_some() {
            self.persist_dirty.store(true, Ordering::Release);
            self.persist_notify.notify_one();
        }
    }

    pub fn flush_persistence(&self) {
        self.persist_now();
    }

    fn persist_now(&self) {
        let Some(path) = self.storage_path.as_ref() else {
            self.persist_dirty.store(false, Ordering::Release);
            return;
        };

        let _save_guard = self.save_lock.lock().unwrap_or_else(|e| e.into_inner());
        self.persist_dirty.store(false, Ordering::Release);

        let transfers: Vec<PersistedTransfer> = {
            let jobs = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
            jobs.iter().map(|job| job.to_persisted()).collect()
        };

        let store = PersistedTransferStore {
            version: default_store_version(),
            transfers,
        };

        if let Some(parent) = path.parent()
            && let Err(err) = std::fs::create_dir_all(parent)
        {
            tracing::warn!("Failed to create transfer store directory: {err}");
            return;
        }

        let serialized = match serde_json::to_string_pretty(&store) {
            Ok(s) => s,
            Err(err) => {
                tracing::warn!("Failed to serialize transfer store: {err}");
                return;
            }
        };

        let tmp_path = path.with_extension("json.tmp");
        if let Err(err) = std::fs::write(&tmp_path, serialized) {
            tracing::warn!("Failed to write transfer store temp file: {err}");
            return;
        }
        if path.exists() {
            let _ = std::fs::remove_file(path);
        }
        if let Err(err) = std::fs::rename(&tmp_path, path) {
            tracing::warn!("Failed to commit transfer store file: {err}");
        }
    }

    pub fn update_account(&self, account: &AccountConfig) {
        let mut changed = false;
        {
            let jobs = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
            for job in jobs.iter() {
                if job.account_id == account.id {
                    *job.account.write().unwrap_or_else(|e| e.into_inner()) = Some(account.clone());
                    *job.account_name.write().unwrap_or_else(|e| e.into_inner()) =
                        account.name.clone();
                    changed = true;
                }
            }
        }
        if changed {
            self.mark_dirty();
            self.broadcast_now();
        }
    }

    pub fn update_settings(&self, settings: TransferSettings) {
        if let Ok(mut guard) = self.settings.write() {
            *guard = settings;
        }
    }

    pub fn snapshots(&self) -> Vec<TransferSnapshot> {
        self.jobs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .map(|j| j.snapshot())
            .collect()
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Vec<TransferSnapshot>> {
        self.tx.subscribe()
    }

    fn broadcast_now(&self) {
        let _ = self.tx.send(self.snapshots());
    }

    fn spawn_telemetry_loop(self: &Arc<Self>) {
        let weak = Arc::downgrade(self);
        self.rt.spawn(async move {
            let mut prev_bytes: HashMap<String, (u64, Instant)> = HashMap::new();
            let mut interval = tokio::time::interval(Duration::from_millis(200));
            loop {
                interval.tick().await;
                let Some(mgr) = weak.upgrade() else {
                    break;
                };

                let jobs: Vec<Arc<TransferJob>> =
                    { mgr.jobs.lock().unwrap_or_else(|e| e.into_inner()).clone() };

                let now = Instant::now();
                let mut any_running = false;
                for job in &jobs {
                    let status = job.status();
                    if status == TransferStatus::Running {
                        any_running = true;
                        let bytes = job.transferred_bytes.load(Ordering::Relaxed);
                        let mut rt = job.runtime.lock().unwrap_or_else(|e| e.into_inner());
                        if let Some((last_bytes, last_time)) = prev_bytes.get(&job.id) {
                            let dt = now.duration_since(*last_time).as_secs_f64();
                            if dt > 0.05 {
                                let instant_speed = bytes.saturating_sub(*last_bytes) as f64 / dt;
                                rt.speed_bytes_per_sec = if rt.speed_bytes_per_sec > 0.0 {
                                    rt.speed_bytes_per_sec * 0.65 + instant_speed * 0.35
                                } else {
                                    instant_speed
                                };
                                rt.eta_secs = if rt.speed_bytes_per_sec > 1.0
                                    && rt.total_bytes > bytes
                                {
                                    Some(
                                        ((rt.total_bytes - bytes) as f64 / rt.speed_bytes_per_sec)
                                            as u64,
                                    )
                                } else {
                                    None
                                };
                                prev_bytes.insert(job.id.clone(), (bytes, now));
                            }
                        } else {
                            prev_bytes.insert(job.id.clone(), (bytes, now));
                        }
                    } else {
                        prev_bytes.remove(&job.id);
                    }
                }

                if any_running {
                    mgr.broadcast_now();
                }
            }
        });
    }

    pub fn enqueue_download(
        self: &Arc<Self>,
        account: AccountConfig,
        bucket: impl Into<String>,
        key: impl Into<String>,
        local_path: PathBuf,
        known_size: Option<u64>,
    ) -> String {
        self.enqueue_job(
            account,
            bucket.into(),
            key.into(),
            local_path,
            TransferDirection::Download,
            known_size.unwrap_or(0),
        )
    }

    pub fn enqueue_upload(
        self: &Arc<Self>,
        account: AccountConfig,
        bucket: impl Into<String>,
        key: impl Into<String>,
        local_path: PathBuf,
    ) -> String {
        let size = std::fs::metadata(&local_path).map(|m| m.len()).unwrap_or(0);
        self.enqueue_job(
            account,
            bucket.into(),
            key.into(),
            local_path,
            TransferDirection::Upload,
            size,
        )
    }

    pub async fn enqueue_folder_upload(
        self: &Arc<Self>,
        account: AccountConfig,
        bucket: String,
        target_prefix: String,
        local_dir: PathBuf,
    ) -> Result<usize> {
        let dir_name = local_dir
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| S3FastError::InvalidPath(local_dir.display().to_string()))?
            .to_string();

        let base_prefix = if target_prefix.is_empty() || target_prefix.ends_with('/') {
            format!("{target_prefix}{dir_name}/")
        } else {
            format!("{target_prefix}/{dir_name}/")
        };

        let root_clone = local_dir.clone();
        let files = tokio::task::spawn_blocking(move || {
            let mut items = Vec::new();
            for entry in WalkDir::new(&root_clone).into_iter().filter_map(|e| e.ok()) {
                if entry.file_type().is_file()
                    && let Ok(rel) = entry.path().strip_prefix(&root_clone)
                {
                    let rel_key = rel
                        .components()
                        .filter_map(|c| c.as_os_str().to_str())
                        .collect::<Vec<_>>()
                        .join("/");
                    if !rel_key.is_empty() {
                        items.push((entry.path().to_path_buf(), rel_key));
                    }
                }
            }
            items
        })
        .await
        .map_err(|err| S3FastError::Io(std::io::Error::other(err.to_string())))?;

        let count = files.len();
        for (path, rel_key) in files {
            let key = format!("{base_prefix}{rel_key}");
            self.enqueue_upload(account.clone(), bucket.clone(), key, path);
        }
        Ok(count)
    }

    pub async fn enqueue_prefix_download(
        self: &Arc<Self>,
        account: AccountConfig,
        bucket: String,
        prefix: String,
        local_root_dir: PathBuf,
    ) -> Result<usize> {
        let client = self.pool.get_client_for_bucket(&account, &bucket).await;
        let entries = ops::list_all_objects_recursive(&client, &bucket, &prefix, false).await?;

        let trimmed_prefix = prefix.trim_end_matches('/');
        let folder_name = trimmed_prefix
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or(&bucket);
        let dest_base = local_root_dir.join(folder_name);

        let count = entries.len();
        for entry in entries {
            let rel = entry.key.strip_prefix(&prefix).unwrap_or(&entry.key);
            let mut dest = dest_base.clone();
            for part in rel
                .split('/')
                .filter(|p| !p.is_empty() && *p != ".." && *p != ".")
            {
                dest.push(part);
            }
            self.enqueue_download(
                account.clone(),
                bucket.clone(),
                entry.key,
                dest,
                Some(entry.size),
            );
        }
        Ok(count)
    }

    fn enqueue_job(
        self: &Arc<Self>,
        account: AccountConfig,
        bucket: String,
        key: String,
        local_path: PathBuf,
        direction: TransferDirection,
        total_bytes: u64,
    ) -> String {
        let id = Uuid::new_v4().to_string();
        let account_id = account.id.clone();
        let account_name = account.name.clone();
        let job = Arc::new(TransferJob {
            id: id.clone(),
            account_id,
            account_name: RwLock::new(account_name),
            account: RwLock::new(Some(account)),
            bucket,
            key,
            local_path,
            direction,
            transferred_bytes: AtomicU64::new(0),
            runner_active: AtomicBool::new(false),
            control_notify: Notify::new(),
            runtime: Mutex::new(JobRuntime {
                status: Some(TransferStatus::Queued),
                total_bytes,
                ..Default::default()
            }),
        });

        {
            let mut jobs = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
            jobs.push(job.clone());
        }
        self.mark_dirty();
        self.broadcast_now();
        self.spawn_job_runner(job);
        id
    }

    fn spawn_job_runner(self: &Arc<Self>, job: Arc<TransferJob>) {
        if job.runner_active.swap(true, Ordering::AcqRel) {
            return;
        }
        let manager = Arc::clone(self);
        self.rt.spawn(async move {
            let guard = RunnerGuard {
                job: Arc::clone(&job),
            };
            let result = manager.run_job(&job).await;
            match result {
                Ok(()) => {
                    if job.status() != TransferStatus::Cancelled {
                        job.set_status(TransferStatus::Completed);
                    }
                }
                Err(S3FastError::Cancelled) => {
                    job.set_status(TransferStatus::Cancelled);
                }
                Err(err) => {
                    job.set_status(TransferStatus::Failed(err.to_string()));
                }
            }
            drop(guard);
            manager.mark_dirty();
            manager.broadcast_now();
        });
    }

    pub fn pause(&self, id: &str) {
        if let Some(job) = self.find_job(id) {
            let st = job.status();
            if matches!(st, TransferStatus::Queued | TransferStatus::Running) {
                job.set_status(TransferStatus::Paused);
                self.mark_dirty();
                self.broadcast_now();
            }
        }
    }

    pub fn resume(self: &Arc<Self>, id: &str) {
        if let Some(job) = self.find_job(id)
            && job.status() == TransferStatus::Paused
        {
            job.set_status(TransferStatus::Queued);
            self.mark_dirty();
            self.broadcast_now();
            self.spawn_job_runner(job);
        }
    }

    pub fn pause_all(&self) {
        let jobs: Vec<Arc<TransferJob>> =
            { self.jobs.lock().unwrap_or_else(|e| e.into_inner()).clone() };
        let mut changed = false;
        for job in jobs {
            if matches!(
                job.status(),
                TransferStatus::Queued | TransferStatus::Running
            ) {
                job.set_status(TransferStatus::Paused);
                changed = true;
            }
        }
        if changed {
            self.mark_dirty();
            self.broadcast_now();
        }
    }

    pub fn resume_all(self: &Arc<Self>) {
        let jobs: Vec<Arc<TransferJob>> =
            { self.jobs.lock().unwrap_or_else(|e| e.into_inner()).clone() };
        let mut resumed = Vec::new();
        for job in jobs {
            if job.status() == TransferStatus::Paused {
                job.set_status(TransferStatus::Queued);
                resumed.push(job);
            }
        }
        if !resumed.is_empty() {
            self.mark_dirty();
            self.broadcast_now();
            for job in resumed {
                self.spawn_job_runner(job);
            }
        }
    }

    pub fn cancel(&self, id: &str) {
        if let Some(job) = self.find_job(id)
            && !job.status().is_finished()
        {
            job.set_status(TransferStatus::Cancelled);
            self.mark_dirty();
            self.broadcast_now();
        }
    }

    pub fn retry(self: &Arc<Self>, id: &str) {
        if let Some(job) = self.find_job(id)
            && matches!(
                job.status(),
                TransferStatus::Failed(_) | TransferStatus::Cancelled
            )
        {
            let was_cancelled_upload = job.status() == TransferStatus::Cancelled
                && job.direction == TransferDirection::Upload;
            {
                let mut rt = job.runtime.lock().unwrap_or_else(|e| e.into_inner());
                if was_cancelled_upload {
                    rt.upload_id = None;
                    rt.completed_upload_parts.clear();
                    job.transferred_bytes.store(0, Ordering::Relaxed);
                }
                rt.status = Some(TransferStatus::Queued);
                rt.speed_bytes_per_sec = 0.0;
                rt.eta_secs = None;
            }
            self.mark_dirty();
            self.broadcast_now();
            self.spawn_job_runner(job);
        }
    }

    pub fn retry_all_failed(self: &Arc<Self>) {
        let jobs: Vec<Arc<TransferJob>> =
            { self.jobs.lock().unwrap_or_else(|e| e.into_inner()).clone() };
        let mut retried = Vec::new();
        for job in jobs {
            if matches!(job.status(), TransferStatus::Failed(_)) {
                {
                    let mut rt = job.runtime.lock().unwrap_or_else(|e| e.into_inner());
                    rt.status = Some(TransferStatus::Queued);
                    rt.speed_bytes_per_sec = 0.0;
                    rt.eta_secs = None;
                }
                retried.push(job);
            }
        }
        if !retried.is_empty() {
            self.mark_dirty();
            self.broadcast_now();
            for job in retried {
                self.spawn_job_runner(job);
            }
        }
    }

    pub fn clear_finished(&self) {
        let mut jobs = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        let len_before = jobs.len();
        jobs.retain(|j| !j.status().is_finished());
        let changed = jobs.len() != len_before;
        drop(jobs);
        if changed {
            self.mark_dirty();
            self.broadcast_now();
        }
    }

    pub fn remove(&self, id: &str) {
        let mut jobs = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        let len_before = jobs.len();
        jobs.retain(|j| !(j.id == id && j.status().is_finished()));
        let changed = jobs.len() != len_before;
        drop(jobs);
        if changed {
            self.mark_dirty();
            self.broadcast_now();
        }
    }

    fn find_job(&self, id: &str) -> Option<Arc<TransferJob>> {
        self.jobs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .find(|j| j.id == id)
            .cloned()
    }

    async fn wait_if_paused(&self, job: &TransferJob) -> Result<()> {
        loop {
            match job.status() {
                TransferStatus::Cancelled => return Err(S3FastError::Cancelled),
                TransferStatus::Paused => {
                    job.control_notify.notified().await;
                }
                _ => return Ok(()),
            }
        }
    }

    async fn run_job(self: &Arc<Self>, job: &Arc<TransferJob>) -> Result<()> {
        loop {
            self.wait_if_paused(job).await?;

            let _permit = self
                .concurrency
                .acquire()
                .await
                .map_err(|_| S3FastError::Cancelled)?;

            if job.status() == TransferStatus::Cancelled {
                return Err(S3FastError::Cancelled);
            }
            if job.status() == TransferStatus::Paused {
                drop(_permit);
                continue;
            }

            let account = job
                .account
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .clone()
                .ok_or_else(|| S3FastError::Config("Account no longer exists".into()))?;

            job.set_status(TransferStatus::Running);
            self.mark_dirty();
            self.broadcast_now();

            let settings = self
                .settings
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            let client = self.pool.get_client_for_bucket(&account, &job.bucket).await;

            let res = match job.direction {
                TransferDirection::Download => self.execute_download(job, &client, &settings).await,
                TransferDirection::Upload => self.execute_upload(job, &client, &settings).await,
            };

            match res {
                Ok(()) => return Ok(()),
                Err(S3FastError::Cancelled) if job.status() == TransferStatus::Paused => {
                    // Release concurrency slot while paused, then loop back to wait.
                    drop(_permit);
                    continue;
                }
                Err(err) => return Err(err),
            }
        }
    }

    async fn execute_download(
        self: &Arc<Self>,
        job: &Arc<TransferJob>,
        client: &Client,
        settings: &TransferSettings,
    ) -> Result<()> {
        let head = client
            .head_object()
            .bucket(&job.bucket)
            .key(&job.key)
            .send()
            .await
            .map_err(|err| S3FastError::S3(ops::format_sdk_error(&err)))?;

        let total_bytes = head.content_length().unwrap_or(0).max(0) as u64;
        let remote_etag = head.e_tag().map(|s| s.to_string());
        if let Some(parent) = job.local_path.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }

        let existing_len = tokio::fs::metadata(&job.local_path)
            .await
            .ok()
            .map(|m| m.len());

        let local_path = job.local_path.clone();
        let file = tokio::task::spawn_blocking(move || -> std::io::Result<Arc<File>> {
            let f = OpenOptions::new()
                .create(true)
                .write(true)
                .read(true)
                .truncate(false)
                .open(&local_path)?;
            f.set_len(total_bytes)?;
            Ok(Arc::new(f))
        })
        .await
        .map_err(|err| S3FastError::Io(std::io::Error::other(err.to_string())))??;

        if total_bytes == 0 {
            {
                let mut rt = job.runtime.lock().unwrap_or_else(|e| e.into_inner());
                rt.total_bytes = 0;
                rt.etag = remote_etag;
                rt.chunk_size_bytes = settings.chunk_size_bytes.max(1024 * 1024);
                rt.total_parts = 1;
                rt.completed_download_parts.insert(0);
            }
            let file_sync = Arc::clone(&file);
            let _ = tokio::task::spawn_blocking(move || file_sync.sync_data()).await;
            self.mark_dirty();
            return Ok(());
        }

        let (ranges, already_done) = {
            let mut rt = job.runtime.lock().unwrap_or_else(|e| e.into_inner());
            let can_resume = !rt.completed_download_parts.is_empty()
                && existing_len == Some(total_bytes)
                && rt.total_bytes == total_bytes
                && rt.chunk_size_bytes >= 1024 * 1024
                && (rt.etag.is_none() || rt.etag == remote_etag);

            if !can_resume {
                rt.completed_download_parts.clear();
                rt.chunk_size_bytes = settings.chunk_size_bytes.max(1024 * 1024);
            }

            rt.total_bytes = total_bytes;
            rt.etag = remote_etag;
            rt.chunk_size_bytes = rt.chunk_size_bytes.max(1024 * 1024);
            let chunk_size = rt.chunk_size_bytes;

            let mut ranges = Vec::new();
            let mut offset = 0u64;
            let mut part_ix = 0usize;
            while offset < total_bytes {
                let end = (offset + chunk_size - 1).min(total_bytes - 1);
                ranges.push((part_ix, offset, end));
                offset = end + 1;
                part_ix += 1;
            }

            rt.total_parts = ranges.len();
            let resumed_bytes =
                completed_download_bytes(total_bytes, chunk_size, &rt.completed_download_parts);
            job.transferred_bytes
                .store(resumed_bytes, Ordering::Relaxed);
            (ranges, rt.completed_download_parts.clone())
        };
        self.mark_dirty();

        let max_parts = settings.max_concurrent_parts.max(1);
        let mut join_set = JoinSet::new();

        for (ix, start, end) in ranges {
            if already_done.contains(&ix) {
                continue;
            }
            while join_set.len() >= max_parts {
                if let Some(joined) = join_set.join_next().await {
                    match joined {
                        Ok(Ok(())) => {}
                        Ok(Err(err)) => {
                            join_set.abort_all();
                            return Err(err);
                        }
                        Err(err) => {
                            join_set.abort_all();
                            return Err(S3FastError::Io(std::io::Error::other(err.to_string())));
                        }
                    }
                }
            }
            if job.is_paused_or_cancelled().is_some() {
                join_set.abort_all();
                return Err(S3FastError::Cancelled);
            }

            let client = client.clone();
            let manager = Arc::clone(self);
            let job = Arc::clone(job);
            let file = Arc::clone(&file);
            let max_retries = settings.max_retries;

            join_set.spawn(async move {
                let mut attempt = 0usize;
                loop {
                    if job.is_paused_or_cancelled().is_some() {
                        return Err(S3FastError::Cancelled);
                    }

                    match download_range_part(&client, &job, &file, start, end).await {
                        Ok(()) => {
                            {
                                let mut rt = job.runtime.lock().unwrap_or_else(|e| e.into_inner());
                                rt.completed_download_parts.insert(ix);
                            }
                            manager.mark_dirty();
                            return Ok(());
                        }
                        Err(S3FastError::Cancelled) => return Err(S3FastError::Cancelled),
                        Err(err) if attempt < max_retries => {
                            attempt += 1;
                            tokio::time::sleep(Duration::from_millis(250 * attempt as u64)).await;
                            let _ = err;
                        }
                        Err(err) => return Err(err),
                    }
                }
            });
        }

        while let Some(joined) = join_set.join_next().await {
            match joined {
                Ok(Ok(())) => {}
                Ok(Err(err)) => {
                    join_set.abort_all();
                    return Err(err);
                }
                Err(err) => {
                    join_set.abort_all();
                    return Err(S3FastError::Io(std::io::Error::other(err.to_string())));
                }
            }
        }

        let file_sync = Arc::clone(&file);
        tokio::task::spawn_blocking(move || file_sync.sync_data())
            .await
            .map_err(|err| S3FastError::Io(std::io::Error::other(err.to_string())))??;

        Ok(())
    }

    async fn execute_upload(
        self: &Arc<Self>,
        job: &Arc<TransferJob>,
        client: &Client,
        settings: &TransferSettings,
    ) -> Result<()> {
        let meta = tokio::fs::metadata(&job.local_path).await?;
        let total_bytes = meta.len();

        let should_reset_multipart = {
            let mut rt = job.runtime.lock().unwrap_or_else(|e| e.into_inner());
            let invalid_existing = rt.upload_id.is_some()
                && (rt.total_bytes != total_bytes || rt.chunk_size_bytes < 5 * 1024 * 1024);
            if invalid_existing {
                rt.upload_id = None;
                rt.completed_upload_parts.clear();
                rt.chunk_size_bytes = settings.chunk_size_bytes.max(5 * 1024 * 1024);
                job.transferred_bytes.store(0, Ordering::Relaxed);
            }
            rt.total_bytes = total_bytes;
            invalid_existing
        };
        if should_reset_multipart {
            self.mark_dirty();
        }

        if total_bytes <= settings.multipart_threshold_bytes || total_bytes == 0 {
            {
                let mut rt = job.runtime.lock().unwrap_or_else(|e| e.into_inner());
                rt.total_parts = 1;
                rt.chunk_size_bytes = settings.chunk_size_bytes.max(1024 * 1024);
            }
            if job.is_paused_or_cancelled().is_some() {
                return Err(S3FastError::Cancelled);
            }
            let body = ByteStream::from_path(&job.local_path)
                .await
                .map_err(|err| S3FastError::Io(std::io::Error::other(err.to_string())))?;

            client
                .put_object()
                .bucket(&job.bucket)
                .key(&job.key)
                .body(body)
                .send()
                .await
                .map_err(|err| S3FastError::S3(ops::format_sdk_error(&err)))?;

            job.transferred_bytes.store(total_bytes, Ordering::Relaxed);
            {
                let mut rt = job.runtime.lock().unwrap_or_else(|e| e.into_inner());
                rt.completed_upload_parts.insert(1, String::new());
            }
            self.mark_dirty();
            return Ok(());
        }

        let upload_id = {
            let existing = job
                .runtime
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .upload_id
                .clone();
            match existing {
                Some(id) => id,
                None => {
                    let created = client
                        .create_multipart_upload()
                        .bucket(&job.bucket)
                        .key(&job.key)
                        .send()
                        .await
                        .map_err(|err| S3FastError::S3(ops::format_sdk_error(&err)))?;
                    let id = created
                        .upload_id()
                        .ok_or_else(|| S3FastError::S3("Missing upload_id".into()))?
                        .to_string();
                    {
                        let mut rt = job.runtime.lock().unwrap_or_else(|e| e.into_inner());
                        rt.upload_id = Some(id.clone());
                        if rt.chunk_size_bytes < 5 * 1024 * 1024 {
                            rt.chunk_size_bytes = settings.chunk_size_bytes.max(5 * 1024 * 1024);
                        }
                    }
                    self.mark_dirty();
                    id
                }
            }
        };

        let (parts, completed_map) = {
            let mut rt = job.runtime.lock().unwrap_or_else(|e| e.into_inner());
            if rt.chunk_size_bytes < 5 * 1024 * 1024 {
                rt.chunk_size_bytes = settings.chunk_size_bytes.max(5 * 1024 * 1024);
            }
            let chunk_size = rt.chunk_size_bytes;

            let mut parts = Vec::new();
            let mut offset = 0u64;
            let mut part_number = 1i32;
            while offset < total_bytes {
                let len = chunk_size.min(total_bytes - offset) as usize;
                parts.push((part_number, offset, len));
                offset += len as u64;
                part_number += 1;
            }

            rt.total_parts = parts.len();
            let resumed_bytes =
                completed_upload_bytes(total_bytes, chunk_size, &rt.completed_upload_parts);
            job.transferred_bytes
                .store(resumed_bytes, Ordering::Relaxed);
            (parts, rt.completed_upload_parts.clone())
        };
        self.mark_dirty();

        let local_path = job.local_path.clone();
        let file = tokio::task::spawn_blocking(move || File::open(&local_path).map(Arc::new))
            .await
            .map_err(|err| S3FastError::Io(std::io::Error::other(err.to_string())))??;

        let max_parts = settings.max_concurrent_parts.max(1);
        let mut join_set = JoinSet::new();

        for (pnum, offset, len) in parts {
            if completed_map.contains_key(&pnum) {
                continue;
            }
            while join_set.len() >= max_parts {
                if let Some(joined) = join_set.join_next().await {
                    match joined {
                        Ok(Ok(())) => {}
                        Ok(Err(err)) => {
                            join_set.abort_all();
                            if job.status() == TransferStatus::Cancelled {
                                let _ = client
                                    .abort_multipart_upload()
                                    .bucket(&job.bucket)
                                    .key(&job.key)
                                    .upload_id(&upload_id)
                                    .send()
                                    .await;
                            }
                            return Err(err);
                        }
                        Err(err) => {
                            join_set.abort_all();
                            return Err(S3FastError::Io(std::io::Error::other(err.to_string())));
                        }
                    }
                }
            }
            if job.is_paused_or_cancelled().is_some() {
                join_set.abort_all();
                if job.status() == TransferStatus::Cancelled {
                    let _ = client
                        .abort_multipart_upload()
                        .bucket(&job.bucket)
                        .key(&job.key)
                        .upload_id(&upload_id)
                        .send()
                        .await;
                }
                return Err(S3FastError::Cancelled);
            }

            let client = client.clone();
            let manager = Arc::clone(self);
            let job = Arc::clone(job);
            let file = Arc::clone(&file);
            let upload_id = upload_id.clone();
            let max_retries = settings.max_retries;

            join_set.spawn(async move {
                let mut attempt = 0usize;
                loop {
                    if job.is_paused_or_cancelled().is_some() {
                        return Err(S3FastError::Cancelled);
                    }

                    let f_clone = Arc::clone(&file);
                    let data =
                        tokio::task::spawn_blocking(move || read_exact_at(&f_clone, offset, len))
                            .await
                            .map_err(|err| {
                                S3FastError::Io(std::io::Error::other(err.to_string()))
                            })??;

                    let res = client
                        .upload_part()
                        .bucket(&job.bucket)
                        .key(&job.key)
                        .upload_id(&upload_id)
                        .part_number(pnum)
                        .body(ByteStream::from(data))
                        .send()
                        .await;

                    match res {
                        Ok(out) => {
                            let etag = out.e_tag().unwrap_or_default().to_string();
                            job.transferred_bytes
                                .fetch_add(len as u64, Ordering::Relaxed);
                            {
                                let mut rt = job.runtime.lock().unwrap_or_else(|e| e.into_inner());
                                rt.completed_upload_parts.insert(pnum, etag);
                            }
                            manager.mark_dirty();
                            return Ok(());
                        }
                        Err(err) if attempt < max_retries => {
                            attempt += 1;
                            tokio::time::sleep(Duration::from_millis(250 * attempt as u64)).await;
                            let _ = err;
                        }
                        Err(err) => {
                            let msg = ops::format_sdk_error(&err);
                            if msg.contains("NoSuchUpload") {
                                {
                                    let mut rt =
                                        job.runtime.lock().unwrap_or_else(|e| e.into_inner());
                                    rt.upload_id = None;
                                    rt.completed_upload_parts.clear();
                                }
                                job.transferred_bytes.store(0, Ordering::Relaxed);
                                manager.mark_dirty();
                            }
                            return Err(S3FastError::S3(msg));
                        }
                    }
                }
            });
        }

        while let Some(joined) = join_set.join_next().await {
            match joined {
                Ok(Ok(())) => {}
                Ok(Err(err)) => {
                    join_set.abort_all();
                    if job.status() == TransferStatus::Cancelled {
                        let _ = client
                            .abort_multipart_upload()
                            .bucket(&job.bucket)
                            .key(&job.key)
                            .upload_id(&upload_id)
                            .send()
                            .await;
                    }
                    return Err(err);
                }
                Err(err) => {
                    join_set.abort_all();
                    return Err(S3FastError::Io(std::io::Error::other(err.to_string())));
                }
            }
        }

        let mut completed_parts: Vec<CompletedPart> = {
            let rt = job.runtime.lock().unwrap_or_else(|e| e.into_inner());
            let mut list: Vec<(i32, String)> = rt
                .completed_upload_parts
                .iter()
                .map(|(&p, e)| (p, e.clone()))
                .collect();
            list.sort_by_key(|(p, _)| *p);
            list.into_iter()
                .map(|(p, etag)| CompletedPart::builder().part_number(p).e_tag(etag).build())
                .collect()
        };
        let completed = CompletedMultipartUpload::builder()
            .set_parts(Some(std::mem::take(&mut completed_parts)))
            .build();

        if let Err(err) = client
            .complete_multipart_upload()
            .bucket(&job.bucket)
            .key(&job.key)
            .upload_id(&upload_id)
            .multipart_upload(completed)
            .send()
            .await
        {
            let msg = ops::format_sdk_error(&err);
            if msg.contains("NoSuchUpload") {
                {
                    let mut rt = job.runtime.lock().unwrap_or_else(|e| e.into_inner());
                    rt.upload_id = None;
                    rt.completed_upload_parts.clear();
                }
                job.transferred_bytes.store(0, Ordering::Relaxed);
                self.mark_dirty();
            }
            return Err(S3FastError::S3(msg));
        }

        Ok(())
    }
}

fn read_store_from_disk(path: &Path) -> Option<PersistedTransferStore> {
    let try_read = |p: &Path| -> Option<PersistedTransferStore> {
        let raw = std::fs::read_to_string(p).ok()?;
        match serde_json::from_str::<PersistedTransferStore>(&raw) {
            Ok(store) => Some(store),
            Err(err) => {
                tracing::warn!("Failed to parse transfer store {}: {err}", p.display());
                None
            }
        }
    };

    try_read(path).or_else(|| {
        let tmp = path.with_extension("json.tmp");
        try_read(&tmp)
    })
}

const DOWNLOAD_WRITE_BUFFER_BYTES: usize = 512 * 1024;

async fn flush_download_buffer(
    file: &Arc<File>,
    offset: u64,
    mut buf: Vec<u8>,
) -> Result<(Vec<u8>, u64)> {
    let written_len = buf.len() as u64;
    let f_clone = Arc::clone(file);
    let reused = tokio::task::spawn_blocking(move || -> std::io::Result<Vec<u8>> {
        write_all_at(&f_clone, offset, &buf)?;
        buf.clear();
        Ok(buf)
    })
    .await
    .map_err(|err| S3FastError::Io(std::io::Error::other(err.to_string())))?
    .map_err(S3FastError::Io)?;
    Ok((reused, written_len))
}

async fn download_range_part(
    client: &Client,
    job: &Arc<TransferJob>,
    file: &Arc<File>,
    start: u64,
    end: u64,
) -> Result<()> {
    let range = format!("bytes={start}-{end}");
    let mut resp = client
        .get_object()
        .bucket(&job.bucket)
        .key(&job.key)
        .range(range)
        .send()
        .await
        .map_err(|err| S3FastError::S3(ops::format_sdk_error(&err)))?;

    let mut write_offset = start;
    let mut counted = 0u64;
    let mut buf = Vec::with_capacity(DOWNLOAD_WRITE_BUFFER_BYTES);

    loop {
        let next = match resp.body.next().await.transpose() {
            Ok(Some(chunk)) => chunk,
            Ok(None) => break,
            Err(err) => {
                job.transferred_bytes.fetch_sub(counted, Ordering::Relaxed);
                return Err(S3FastError::S3(format!("Stream error: {err}")));
            }
        };

        if job.is_paused_or_cancelled().is_some() {
            job.transferred_bytes.fetch_sub(counted, Ordering::Relaxed);
            return Err(S3FastError::Cancelled);
        }

        let chunk_len = next.len() as u64;
        buf.extend_from_slice(&next);
        counted += chunk_len;
        job.transferred_bytes
            .fetch_add(chunk_len, Ordering::Relaxed);

        if buf.len() >= DOWNLOAD_WRITE_BUFFER_BYTES {
            match flush_download_buffer(file, write_offset, buf).await {
                Ok((reused, written)) => {
                    buf = reused;
                    write_offset += written;
                }
                Err(err) => {
                    job.transferred_bytes.fetch_sub(counted, Ordering::Relaxed);
                    return Err(err);
                }
            }
        }
    }

    if !buf.is_empty() {
        if job.is_paused_or_cancelled().is_some() {
            job.transferred_bytes.fetch_sub(counted, Ordering::Relaxed);
            return Err(S3FastError::Cancelled);
        }
        if let Err(err) = flush_download_buffer(file, write_offset, buf).await {
            job.transferred_bytes.fetch_sub(counted, Ordering::Relaxed);
            return Err(err);
        }
    }

    Ok(())
}

fn write_all_at(file: &File, mut offset: u64, mut buf: &[u8]) -> std::io::Result<()> {
    #[cfg(unix)]
    use std::os::unix::fs::FileExt;
    #[cfg(windows)]
    use std::os::windows::fs::FileExt;

    while !buf.is_empty() {
        #[cfg(windows)]
        let written = file.seek_write(buf, offset)?;
        #[cfg(unix)]
        let written = file.write_at(buf, offset)?;
        if written == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::WriteZero,
                "failed to write whole buffer",
            ));
        }
        offset += written as u64;
        buf = &buf[written..];
    }
    Ok(())
}

fn read_exact_at(file: &File, mut offset: u64, len: usize) -> std::io::Result<Vec<u8>> {
    #[cfg(unix)]
    use std::os::unix::fs::FileExt;
    #[cfg(windows)]
    use std::os::windows::fs::FileExt;

    let mut buf = vec![0u8; len];
    let mut read_total = 0usize;
    while read_total < len {
        #[cfg(windows)]
        let n = file.seek_read(&mut buf[read_total..], offset)?;
        #[cfg(unix)]
        let n = file.read_at(&mut buf[read_total..], offset)?;
        if n == 0 {
            buf.truncate(read_total);
            break;
        }
        offset += n as u64;
        read_total += n;
    }
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::ProviderPreset;

    fn sample_account(id: &str, name: &str) -> AccountConfig {
        let mut acc = AccountConfig::new(
            name,
            ProviderPreset::Aws,
            "AKIAEXAMPLE",
            "secret",
            "us-east-1",
            None,
            false,
        );
        acc.id = id.to_string();
        acc
    }

    #[test]
    fn completed_byte_helpers_handle_partial_last_chunk_and_oob() {
        let chunk = 8 * 1024 * 1024;
        let total = chunk * 2 + 123_456;

        let dl_parts: HashSet<usize> = [0, 2, 99].into_iter().collect();
        assert_eq!(
            completed_download_bytes(total, chunk, &dl_parts),
            chunk + 123_456
        );

        let mut ul_parts = HashMap::new();
        ul_parts.insert(1, "\"e1\"".into());
        ul_parts.insert(3, "\"e3\"".into());
        ul_parts.insert(0, "\"invalid\"".into());
        ul_parts.insert(50, "\"oob\"".into());
        assert_eq!(
            completed_upload_bytes(total, chunk, &ul_parts),
            chunk + 123_456
        );
    }

    #[tokio::test]
    async fn persistence_restores_interrupted_jobs_and_updates_disk() {
        let tmp_dir = std::env::temp_dir().join(format!("s3fast_test_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let store_path = tmp_dir.join("transfers.json");

        let chunk = 8 * 1024 * 1024;
        let total = chunk * 2 + 500;
        let acc = sample_account("acc-1", "Prod");

        let seed = PersistedTransferStore {
            version: 1,
            transfers: vec![
                PersistedTransfer {
                    id: "job-running".into(),
                    account_id: "acc-1".into(),
                    account_name: "Prod".into(),
                    bucket: "bkt".into(),
                    key: "a.bin".into(),
                    local_path: tmp_dir.join("a.bin"),
                    direction: TransferDirection::Download,
                    status: TransferStatus::Running,
                    total_bytes: total,
                    chunk_size_bytes: chunk,
                    etag: Some("\"etag-a\"".into()),
                    total_parts: 3,
                    completed_download_parts: vec![0, 2],
                    upload_id: None,
                    completed_upload_parts: HashMap::new(),
                },
                PersistedTransfer {
                    id: "job-queued-ul".into(),
                    account_id: "acc-1".into(),
                    account_name: "Prod".into(),
                    bucket: "bkt".into(),
                    key: "b.bin".into(),
                    local_path: tmp_dir.join("b.bin"),
                    direction: TransferDirection::Upload,
                    status: TransferStatus::Queued,
                    total_bytes: total,
                    chunk_size_bytes: chunk,
                    etag: None,
                    total_parts: 3,
                    completed_download_parts: Vec::new(),
                    upload_id: Some("up-1".into()),
                    completed_upload_parts: HashMap::from([(2, "\"p2\"".into())]),
                },
                PersistedTransfer {
                    id: "job-done".into(),
                    account_id: "deleted-acc".into(),
                    account_name: "Old".into(),
                    bucket: "bkt".into(),
                    key: "done.bin".into(),
                    local_path: tmp_dir.join("done.bin"),
                    direction: TransferDirection::Download,
                    status: TransferStatus::Completed,
                    total_bytes: 1024,
                    chunk_size_bytes: chunk,
                    etag: None,
                    total_parts: 1,
                    completed_download_parts: vec![0],
                    upload_id: None,
                    completed_upload_parts: HashMap::new(),
                },
                PersistedTransfer {
                    id: "job-missing-acc".into(),
                    account_id: "deleted-acc".into(),
                    account_name: "Old".into(),
                    bucket: "bkt".into(),
                    key: "orphan.bin".into(),
                    local_path: tmp_dir.join("orphan.bin"),
                    direction: TransferDirection::Download,
                    status: TransferStatus::Paused,
                    total_bytes: 2048,
                    chunk_size_bytes: chunk,
                    etag: None,
                    total_parts: 1,
                    completed_download_parts: Vec::new(),
                    upload_id: None,
                    completed_upload_parts: HashMap::new(),
                },
            ],
        };
        std::fs::write(&store_path, serde_json::to_string_pretty(&seed).unwrap()).unwrap();

        let pool = Arc::new(AccountPool::new());
        let mgr = TransferManager::new_with_storage(
            pool,
            TransferSettings::default(),
            std::slice::from_ref(&acc),
            Some(store_path.clone()),
        );

        let snaps = mgr.snapshots();
        assert_eq!(snaps.len(), 4);

        let running_snap = snaps.iter().find(|s| s.id == "job-running").unwrap();
        assert_eq!(running_snap.status, TransferStatus::Paused);
        assert_eq!(running_snap.transferred_bytes, chunk + 500);
        assert_eq!(running_snap.completed_parts, 2);

        let ul_snap = snaps.iter().find(|s| s.id == "job-queued-ul").unwrap();
        assert_eq!(ul_snap.status, TransferStatus::Paused);
        assert_eq!(ul_snap.transferred_bytes, chunk);
        assert_eq!(ul_snap.completed_parts, 1);

        let done_snap = snaps.iter().find(|s| s.id == "job-done").unwrap();
        assert_eq!(done_snap.status, TransferStatus::Completed);
        assert_eq!(done_snap.transferred_bytes, 1024);

        let missing_snap = snaps.iter().find(|s| s.id == "job-missing-acc").unwrap();
        assert!(matches!(missing_snap.status, TransferStatus::Failed(_)));

        // Clearing finished should remove job-done and job-missing-acc and persist.
        mgr.clear_finished();
        mgr.flush_persistence();

        let mgr2 = TransferManager::new_with_storage(
            Arc::new(AccountPool::new()),
            TransferSettings::default(),
            &[acc],
            Some(store_path.clone()),
        );
        let snaps2 = mgr2.snapshots();
        assert_eq!(snaps2.len(), 2);
        assert!(snaps2.iter().any(|s| s.id == "job-running"));
        assert!(snaps2.iter().any(|s| s.id == "job-queued-ul"));

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[tokio::test]
    async fn resume_from_non_tokio_thread_does_not_panic() {
        let tmp_dir = std::env::temp_dir().join(format!("s3fast_test_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let store_path = tmp_dir.join("transfers.json");

        let mut acc = sample_account("acc-1", "Local");
        acc.provider = ProviderPreset::Custom;
        acc.endpoint_url = Some("http://127.0.0.1:9".into());

        let seed = PersistedTransferStore {
            version: 1,
            transfers: vec![
                PersistedTransfer {
                    id: "job-paused-1".into(),
                    account_id: "acc-1".into(),
                    account_name: "Local".into(),
                    bucket: "bkt".into(),
                    key: "a.bin".into(),
                    local_path: tmp_dir.join("a.bin"),
                    direction: TransferDirection::Download,
                    status: TransferStatus::Paused,
                    total_bytes: 1024,
                    chunk_size_bytes: 8 * 1024 * 1024,
                    etag: None,
                    total_parts: 1,
                    completed_download_parts: Vec::new(),
                    upload_id: None,
                    completed_upload_parts: HashMap::new(),
                },
                PersistedTransfer {
                    id: "job-paused-2".into(),
                    account_id: "acc-1".into(),
                    account_name: "Local".into(),
                    bucket: "bkt".into(),
                    key: "b.bin".into(),
                    local_path: tmp_dir.join("b.bin"),
                    direction: TransferDirection::Download,
                    status: TransferStatus::Paused,
                    total_bytes: 1024,
                    chunk_size_bytes: 8 * 1024 * 1024,
                    etag: None,
                    total_parts: 1,
                    completed_download_parts: Vec::new(),
                    upload_id: None,
                    completed_upload_parts: HashMap::new(),
                },
            ],
        };
        std::fs::write(&store_path, serde_json::to_string_pretty(&seed).unwrap()).unwrap();

        let mgr = TransferManager::new_with_storage(
            Arc::new(AccountPool::new()),
            TransferSettings::default(),
            &[acc],
            Some(store_path),
        );

        let mgr_thread = Arc::clone(&mgr);
        std::thread::spawn(move || {
            mgr_thread.resume("job-paused-1");
            mgr_thread.resume_all();
        })
        .join()
        .expect("resuming transfers from non-tokio thread must not panic");

        // Cancel immediately so spawned jobs don't linger during cleanup.
        mgr.cancel("job-paused-1");
        mgr.cancel("job-paused-2");
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }
}
