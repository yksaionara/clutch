//! Progress tracking for long-running background jobs (exports, uploads).

use parking_lot::Mutex;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[derive(Serialize, Clone, Debug)]
pub struct JobInfo {
    pub id: String,
    pub kind: String,
    pub clip_id: String,
    pub title: String,
    /// queued | running | paused | done | failed | cancelled
    pub state: String,
    pub progress: f64,
    pub message: String,
    pub result: Option<serde_json::Value>,
    pub created_at: i64,
}

#[derive(Default)]
pub struct Jobs {
    map: Mutex<HashMap<String, JobInfo>>,
    cancel: Mutex<HashMap<String, Arc<AtomicBool>>>,
}

impl Jobs {
    pub fn create(&self, kind: &str, clip_id: &str, title: &str) -> (String, Arc<AtomicBool>) {
        let id = crate::util::random_id(10);
        let flag = Arc::new(AtomicBool::new(false));
        self.map.lock().insert(
            id.clone(),
            JobInfo {
                id: id.clone(),
                kind: kind.into(),
                clip_id: clip_id.into(),
                title: title.into(),
                state: "queued".into(),
                progress: 0.0,
                message: String::new(),
                result: None,
                created_at: crate::util::now_ms(),
            },
        );
        self.cancel.lock().insert(id.clone(), flag.clone());
        (id, flag)
    }

    pub fn update(&self, id: &str, state: &str, progress: f64, message: &str) {
        if let Some(j) = self.map.lock().get_mut(id) {
            j.state = state.into();
            j.progress = progress.clamp(0.0, 1.0);
            j.message = message.into();
        }
    }

    pub fn finish(&self, id: &str, result: Result<serde_json::Value, String>) {
        if let Some(j) = self.map.lock().get_mut(id) {
            match result {
                Ok(v) => {
                    j.state = "done".into();
                    j.progress = 1.0;
                    j.result = Some(v);
                    j.message.clear();
                }
                Err(e) => {
                    j.state = if e == "cancelled" { "cancelled".into() } else { "failed".into() };
                    j.message = e;
                }
            }
        }
        self.cancel.lock().remove(id);
    }

    pub fn cancel(&self, id: &str) -> bool {
        match self.cancel.lock().get(id) {
            Some(f) => {
                f.store(true, Ordering::SeqCst);
                true
            }
            None => false,
        }
    }

    pub fn get(&self, id: &str) -> Option<JobInfo> {
        self.map.lock().get(id).cloned()
    }

    pub fn list(&self) -> Vec<JobInfo> {
        let mut v: Vec<JobInfo> = self.map.lock().values().cloned().collect();
        v.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        v.truncate(100);
        v
    }

    pub fn clear_finished(&self) {
        self.map.lock().retain(|_, j| matches!(j.state.as_str(), "queued" | "running" | "paused"));
    }
}
