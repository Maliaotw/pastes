// 前端呼叫後端的唯一入口。在 Tauri 裡用 invoke；直接用瀏覽器開（npm run dev）時改用示範資料，
// 方便調整畫面，不必每次都建置 App。
import type { Clip, DayEntry, DayInfo, ExportResult, Filter, ImportStats, PasteMode, PasteResult, PinGroup, Settings, Status, SummaryInfo, DayNote, TidyOption } from "./types";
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
  tidyOptions: (id: number) => call<TidyOption[]>("tidy_options", { id }),
  pasteTidied: (id: number, op: string, mode: "paste" | "copy") => call<PasteResult>("paste_tidied", { id, op, mode }),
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
  summaryRun: (date: string, overwrite = false) => call<void>("summary_run", { date, overwrite }),
  // 第四期：備註與日報筆記
  setNote: (id: number, note: string) => call<void>("clip_set_note", { id, note }),
  saveDayNotes: (date: string, notes: string, base: string | null, force = false) =>
    call<DayNote>("daynote_save_notes", { date, notes, base, force }),
  saveDayModel: (date: string, model: string) => call<DayNote>("daynote_save_model", { date, model }),
  llmKeyStatus: (provider: string) => call<boolean>("llm_key_status", { provider }),
  llmSetKey: (provider: string, key: string) => call<void>("llm_set_key", { provider, key }),
  llmTest: (settings: Settings) => call<string>("llm_test", { settings }),
  llmIsLocal: (provider: string, baseUrl: string) => call<boolean>("llm_is_local", { provider, baseUrl }),
  revealInFinder: (path: string) => call<void>("reveal_in_finder", { path }),
  // 第二期
  setShot: (id: number, shot: boolean) => call<void>("set_shot", { id, shot }),
  revealOcr: (id: number) => call<string | null>("reveal_ocr", { id }),
  copyOcr: (id: number) => call<string>("copy_ocr", { id }),
  resetOcr: (onlyFailed: boolean) => call<number>("reset_ocr", { onlyFailed }),
  groups: () => call<PinGroup[]>("groups"),
  pinnedAll: () => call<Clip[]>("pinned_all"),
  createGroup: (name: string) => call<number>("create_group", { name }),
  renameGroup: (id: number, name: string) => call<void>("rename_group", { id, name }),
  deleteGroup: (id: number) => call<void>("delete_group", { id }),
  reorderGroups: (ids: number[]) => call<void>("reorder_groups", { ids }),
  reorderPins: (group: number | null, ids: number[]) => call<void>("reorder_pins", { group, ids }),
  days: (before?: string, limit?: number) => call<DayInfo[]>("days", { before: before ?? null, limit: limit ?? null }),
  dayClips: (date: string) => call<DayEntry[]>("day_clips", { date, limit: null, offset: null }),
  exportData: (date: string | null, format: "md" | "json", includeSecrets: boolean) =>
    call<ExportResult>("export", { date, format, includeSecrets }),
  pinImage: (id: number) => call<string>("pin_image", { id }),
  pinClip: () => call<Clip | null>("pin_clip"),
  pinClose: () => call<void>("pin_close"),
  requestScreenCapture: () => call<boolean>("request_screen_capture"),
  pinAlpha: (delta: number) => call<number>("pin_alpha", { delta }),
  pinCloseAll: () => call<void>("pin_close_all"),
  finishOnboarding: () => call<Settings>("finish_onboarding"),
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
