//! Sequential FIFO maintenance scheduler, shared state, and RAII turn guards.

use crate::commands::*;
use std::collections::{HashSet, VecDeque};
use std::sync::Condvar;

#[derive(Serialize, Clone, Default)]
pub struct MaintenanceProgress {
    pub running: bool,
    pub current: u32,
    pub total: u32,
    pub message: String,
    pub started_at: Option<String>,
}

#[derive(Serialize, Clone)]
pub struct QueuedMaintenanceJob {
    pub id: u64,
    pub kind: String,
    pub label: String,
}

#[derive(Serialize, Clone, Default)]
pub struct MaintenanceQueueSnapshot {
    pub active: Option<QueuedMaintenanceJob>,
    pub queued: Vec<QueuedMaintenanceJob>,
}

#[derive(Default)]
pub(super) struct MaintenanceQueueInner {
    pub active: Option<QueuedMaintenanceJob>,
    pub queued: VecDeque<QueuedMaintenanceJob>,
    pub cancelled_ids: HashSet<u64>,
    pub next_id: u64,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct DeletedPostInfo {
    pub post_id: i64,
    pub item_id: i64,
    pub reason: String,
    pub tag_applied: String,
}

pub struct MaintenanceState {
    pub deleted_check: Mutex<MaintenanceProgress>,
    pub deleted_cancel: Arc<AtomicBool>,
    pub deleted_results: Mutex<Vec<DeletedPostInfo>>,
    pub metadata_update: Mutex<MaintenanceProgress>,
    pub metadata_cancel: Arc<AtomicBool>,
    pub fa_upgrade: Mutex<MaintenanceProgress>,
    pub fa_upgrade_cancel: Arc<AtomicBool>,
    pub thumb_backfill: Mutex<MaintenanceProgress>,
    pub thumb_cancel: Arc<AtomicBool>,
    pub health_repair: Mutex<MaintenanceProgress>,
    pub health_repair_cancel: Arc<AtomicBool>,
    pub(super) queue: Mutex<MaintenanceQueueInner>,
    pub(super) queue_cv: Condvar,
}

impl Default for MaintenanceState {
    fn default() -> Self {
        Self {
            deleted_check: Mutex::new(MaintenanceProgress::default()),
            deleted_cancel: Arc::new(AtomicBool::new(false)),
            deleted_results: Mutex::new(Vec::new()),
            metadata_update: Mutex::new(MaintenanceProgress::default()),
            metadata_cancel: Arc::new(AtomicBool::new(false)),
            fa_upgrade: Mutex::new(MaintenanceProgress::default()),
            fa_upgrade_cancel: Arc::new(AtomicBool::new(false)),
            thumb_backfill: Mutex::new(MaintenanceProgress::default()),
            thumb_cancel: Arc::new(AtomicBool::new(false)),
            health_repair: Mutex::new(MaintenanceProgress::default()),
            health_repair_cancel: Arc::new(AtomicBool::new(false)),
            queue: Mutex::new(MaintenanceQueueInner::default()),
            queue_cv: Condvar::new(),
        }
    }
}

pub(in crate::commands) struct MaintenanceTurnGuard {
    state: Arc<MaintenanceState>,
    app: AppHandle,
    job_id: u64,
    kind: String,
}

impl Drop for MaintenanceTurnGuard {
    fn drop(&mut self) {
        // Ensure `running` is always cleared even if the worker thread panics mid-flight
        let reset = |m: &Mutex<MaintenanceProgress>| {
            if let Ok(mut st) = m.lock() {
                if st.running {
                    st.running = false;
                    if st.message.is_empty() || st.message.ends_with("...") {
                        st.message = "Task terminated unexpectedly.".into();
                    }
                }
            }
        };
        match self.kind.as_str() {
            "deleted_check" => reset(&self.state.deleted_check),
            "metadata_update" => reset(&self.state.metadata_update),
            "fa_upgrade" => reset(&self.state.fa_upgrade),
            "thumb_backfill" => reset(&self.state.thumb_backfill),
            "repair_missing" | "orphan_import" => reset(&self.state.health_repair),
            _ => {}
        }

        let snapshot = {
            if let Ok(mut q) = self.state.queue.lock() {
                if q.active.as_ref().map(|a| a.id) == Some(self.job_id) {
                    q.active = None;
                }
                q.cancelled_ids.remove(&self.job_id);
                self.state.queue_cv.notify_all();
                Some(MaintenanceQueueSnapshot {
                    active: q.active.clone(),
                    queued: q.queued.iter().cloned().collect(),
                })
            } else {
                None
            }
        };
        if let Some(snap) = snapshot {
            let _ = self.app.emit("maintenance-queue-changed", &snap);
        }
    }
}

impl MaintenanceState {
    pub fn queue_snapshot(&self) -> MaintenanceQueueSnapshot {
        match self.queue.lock() {
            Ok(q) => MaintenanceQueueSnapshot {
                active: q.active.clone(),
                queued: q.queued.iter().cloned().collect(),
            },
            Err(_) => MaintenanceQueueSnapshot::default(),
        }
    }

    pub(in crate::commands) fn enqueue_job(&self, app: &AppHandle, kind: &str, label: &str) -> Result<(u64, Option<String>), String> {
        let (job_id, waiting_for, snap) = {
            let mut q = self.queue.lock().map_err(|_| "Lock poisoned")?;
            q.next_id = q.next_id.wrapping_add(1).max(1);
            let id = q.next_id;
            let waiting_for = q.active.as_ref().map(|a| a.label.clone()).or_else(|| {
                q.queued.front().map(|f| f.label.clone())
            });
            q.queued.push_back(QueuedMaintenanceJob {
                id,
                kind: kind.to_string(),
                label: label.to_string(),
            });
            let snap = MaintenanceQueueSnapshot {
                active: q.active.clone(),
                queued: q.queued.iter().cloned().collect(),
            };
            (id, waiting_for, snap)
        };
        let _ = app.emit("maintenance-queue-changed", &snap);
        Ok((job_id, waiting_for))
    }

    pub(in crate::commands) fn acquire_turn(self: &Arc<Self>, app: &AppHandle, job_id: u64) -> Option<MaintenanceTurnGuard> {
        let mut q = self.queue.lock().ok()?;
        loop {
            if q.cancelled_ids.remove(&job_id) {
                q.queued.retain(|j| j.id != job_id);
                let snap = MaintenanceQueueSnapshot {
                    active: q.active.clone(),
                    queued: q.queued.iter().cloned().collect(),
                };
                drop(q);
                let _ = app.emit("maintenance-queue-changed", &snap);
                return None;
            }
            let is_next = q.active.is_none() && q.queued.front().map(|j| j.id) == Some(job_id);
            if is_next {
                let job = q.queued.pop_front()?;
                let kind = job.kind.clone();
                q.active = Some(job);
                let snap = MaintenanceQueueSnapshot {
                    active: q.active.clone(),
                    queued: q.queued.iter().cloned().collect(),
                };
                drop(q);
                let _ = app.emit("maintenance-queue-changed", &snap);
                return Some(MaintenanceTurnGuard {
                    state: Arc::clone(self),
                    app: app.clone(),
                    job_id,
                    kind,
                });
            }
            q = self.queue_cv.wait(q).ok()?;
        }
    }

    pub fn cancel_queued_by_kind(&self, app: Option<&AppHandle>, kind: &str) {
        let snap = {
            let Ok(mut q) = self.queue.lock() else { return };
            let ids: Vec<u64> = q
                .queued
                .iter()
                .filter(|job| job.kind == kind)
                .map(|job| job.id)
                .collect();
            for id in ids {
                q.cancelled_ids.insert(id);
            }
            self.queue_cv.notify_all();
            MaintenanceQueueSnapshot {
                active: q.active.clone(),
                queued: q.queued.iter().cloned().collect(),
            }
        };
        if let Some(a) = app {
            let _ = a.emit("maintenance-queue-changed", &snap);
        }
    }

    pub fn cancel_all_queued(&self) {
        if let Ok(mut q) = self.queue.lock() {
            let ids: Vec<u64> = q.queued.iter().map(|job| job.id).collect();
            for id in ids {
                q.cancelled_ids.insert(id);
            }
            self.queue_cv.notify_all();
        }
    }
}

#[tauri::command]
pub fn maintenance_queue_status(
    state: tauri::State<'_, Arc<MaintenanceState>>,
) -> Result<MaintenanceQueueSnapshot, String> {
    Ok(state.queue_snapshot())
}

#[tauri::command]
pub fn maintenance_cancel_queued(
    app: AppHandle,
    state: tauri::State<'_, Arc<MaintenanceState>>,
    job_id: u64,
) -> Result<(), String> {
    let snap = {
        let mut q = state.queue.lock().map_err(|_| "Lock poisoned")?;
        q.cancelled_ids.insert(job_id);
        state.queue_cv.notify_all();
        MaintenanceQueueSnapshot {
            active: q.active.clone(),
            queued: q.queued.iter().cloned().collect(),
        }
    };
    let _ = app.emit("maintenance-queue-changed", &snap);
    Ok(())
}

