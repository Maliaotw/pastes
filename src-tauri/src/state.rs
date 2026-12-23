use crate::platform::Frontmost;
use pastes_core::store::now_ms;
use pastes_core::Store;
use serde::Serialize;
use std::collections::HashSet;
use std::sync::{Mutex, MutexGuard};

/// 暫停到手動恢復時用的時間點。
pub const PAUSE_FOREVER: i64 = i64::MAX;

#[derive(Default)]
pub struct Runtime {
    /// 暫停記錄到這個時間（毫秒）。
    pub paused_until: Option<i64>,
    pub ignore_next: bool,
    /// pastes 自己寫入剪貼簿後的 changeCount，監看執行緒看到這個值就略過。
    pub self_change: i64,
    /// 叫出面板前的前景 App，貼上時要切回去。
    pub prev_app: Option<Frontmost>,
    pub summary_running: HashSet<String>,
    /// 這次啟動後自動產生過（或失敗過）的日期，避免每分鐘重試。
    pub summary_attempted: HashSet<String>,
    /// 最近一次擷取的說明（例如圖片太大只留縮圖），給設定頁顯示。
    pub last_note: Option<String>,
    /// 主視窗要切到的頁面。視窗剛建立時網頁可能還沒開始監聽事件，所以也存一份讓網頁自己來拿。
    pub nav_page: Option<String>,
}

impl Runtime {
    pub fn is_paused(&mut self) -> bool {
        match self.paused_until {
            Some(t) if t > now_ms() => true,
            Some(_) => {
                self.paused_until = None;
                false
            }
            None => false,
        }
    }
}

pub struct AppState {
    pub store: Mutex<Store>,
    pub rt: Mutex<Runtime>,
}

impl AppState {
    pub fn store(&self) -> MutexGuard<'_, Store> {
        self.store.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn rt(&self) -> MutexGuard<'_, Runtime> {
        self.rt.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[derive(Serialize, Clone)]
pub struct Status {
    pub recording: bool,
    pub paused_until: Option<i64>,
    pub paused_forever: bool,
    pub ignore_next: bool,
    pub accessibility: bool,
    pub hotkey: String,
    pub today: i64,
    pub total: i64,
    pub db_path: String,
    pub blob_dir: String,
    pub db_bytes: u64,
    pub blob_bytes: u64,
    pub platform: &'static str,
    pub last_note: Option<String>,
}
