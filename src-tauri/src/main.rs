// 正式版不要開終端機視窗（Windows 用；macOS 沒影響）
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    pastes_lib::run();
}
