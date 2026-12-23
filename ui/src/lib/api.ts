// 前端呼叫後端的唯一入口。在 Tauri 裡用 invoke；直接用瀏覽器開（npm run dev）時改用示範資料，
// 方便調整畫面，不必每次都建置 App。
import type { Clip, Filter, ImportStats, PasteMode, PasteResult, Settings, Status, SummaryInfo } from "./types";
import * as mock from "./mock";

export const inTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (!inTauri) return mock.handle(cmd, args) as Promise<T>;
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<T>(cmd, args);
}

export const api = {
  search: (query: string, filter: Filter, limit?: number) =>
    call<Clip[]>("search", { query, kind: filter === "all" ? null : filter, limit: limit ?? null }),
  getClip: (id: number) => call<Clip | null>("get_clip", { id }),
  reveal: (id: number) => call<string | null>("reveal", { id }),
  paste: (id: number, mode: PasteMode) => call<PasteResult>("paste", { id, mode }),
  pasteSlot: (slot: number, mode: PasteMode) => call<PasteResult>("paste_slot", { slot, mode }),
  setPinned: (id: number, pinned: boolean) => call<void>("set_pinned", { id, pinned }),
  deleteClip: (id: number) => call<void>("delete_clip", { id }),
  deleteRecent: (minutes: number) => call<number>("delete_recent", { minutes }),
  status: () => call<Status>("status"),
  setPause: (minutes: number) => call<void>("set_pause", { minutes }),
  ignoreNext: () => call<void>("ignore_next"),
  hidePanel: () => call<void>("hide_panel"),
  openMain: (page?: string) => call<void>("open_main", { page: page ?? null }),
  takePage: () => call<string | null>("take_page"),
  requestAccessibility: () => call<boolean>("request_accessibility"),
  getSettings: () => call<Settings>("get_settings"),
  saveSettings: (settings: Settings) => call<Settings>("save_settings", { settings }),
  importLegacy: (path?: string) => call<ImportStats>("import_legacy", { path: path ?? null }),
  summaryGet: (date: string) => call<SummaryInfo>("summary_get", { date }),
  summaryRun: (date: string) => call<void>("summary_run", { date }),
  revealInFinder: (path: string) => call<void>("reveal_in_finder", { path }),
};

/** 監聽後端事件；在瀏覽器示範模式下什麼都不做。回傳取消函式。 */
export async function on<T>(event: string, cb: (payload: T) => void): Promise<() => void> {
  if (!inTauri) return mock.on(event, cb as (p: unknown) => void);
  const { listen } = await import("@tauri-apps/api/event");
  return listen<T>(event, (e) => cb(e.payload));
}

/** 本機圖片路徑轉成網頁能顯示的網址。 */
export function fileSrc(path: string): string {
  if (!inTauri) return path;
  // convertFileSrc 是同步的，從全域取以免多一次動態載入
  const internals = (window as unknown as { __TAURI_INTERNALS__: { convertFileSrc: (p: string, proto?: string) => string } }).__TAURI_INTERNALS__;
  return internals.convertFileSrc(path, "asset");
}
