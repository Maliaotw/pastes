//! pastes 的核心程式庫。和平台無關：剪貼簿擷取、貼上、快捷鍵這些 macOS 專屬的部分在 src-tauri。

pub mod classify;
pub mod legacy;
pub mod model;
pub mod privacy;
pub mod query;
pub mod redact;
pub mod settings;
pub mod store;

pub use model::{AppInfo, Capture, ClipPayload, ClipView, ImageData, Kind};
pub use settings::Settings;
pub use store::{SearchOpts, Store};

#[cfg(test)]
mod store_tests;
