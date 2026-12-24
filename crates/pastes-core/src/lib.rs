//! pastes 的核心程式庫。和平台無關：剪貼簿擷取、貼上、快捷鍵這些 macOS 專屬的部分在 src-tauri。

pub mod classify;
pub mod legacy;
pub mod llm;
pub mod model;
pub mod privacy;
pub mod query;
pub mod redact;
pub mod daynote;
pub mod export;
pub mod settings;
pub mod shot;
pub mod store;
pub mod tidy;
pub mod timeline;

pub use model::{AppInfo, Capture, ClipPayload, ClipView, ImageData, Kind};
pub use settings::Settings;
pub use store::{SearchOpts, Store};

#[cfg(test)]
mod review_tests;
#[cfg(test)]
mod store_tests;
