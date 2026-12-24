export type Kind = "text" | "code" | "link" | "image" | "file" | "color";
export type Filter = "all" | Kind | "shot";
export type PasteMode = "paste" | "plain" | "copy";

export interface ImageView {
  path: string | null;
  thumb: string;
  width: number;
  height: number;
  bytes: number;
}

/** ⌘K 選單裡的整理動作（docs/tidy-spec.md） */
export interface TidyOption {
  id: string;
  label: string;
}

export interface Clip {
  id: number;
  kind: Kind;
  title: string;
  body: string;
  body_truncated: boolean;
  char_count: number;
  redacted: boolean;
  redact_label: string | null;
  source_app: string | null;
  source_bundle: string | null;
  first_seen: number;
  last_seen: number;
  copy_count: number;
  pinned: boolean;
  pin_slot: number | null;
  image: ImageView | null;
  files: string[];
  has_rich: boolean;
  shot: boolean;
  ocr: string | null;
  ocr_redacted: boolean;
  /** null：還沒辨識；done、empty、failed、skipped */
  ocr_status: string | null;
  pin_group: number | null;
  pin_group_name: string | null;
  /** 使用者寫在這一筆上的備註（第四期） */
  note?: string | null;
  note_at?: number | null;
  /** 存了剪貼簿原樣時的項目數（多選兩張圖是 2）；0 表示沒有原樣 */
  item_count?: number;
  /** 原樣沒存的原因（例如超過每筆上限） */
  raw_note?: string | null;
}

export interface PinGroup {
  id: number;
  name: string;
  sort: number;
  count: number;
}

export interface DayInfo {
  date: string;
  count: number;
  copies: number;
  summary_status: string | null;
  summary_path: string | null;
  headline: string | null;
}

export interface DayEntry {
  clip: Clip;
  at: number;
  times: number;
}

export interface ExportResult {
  path: string;
  count: number;
}

export interface PasteResult {
  pasted: boolean;
  copied: boolean;
  message: string;
}

export interface Status {
  recording: boolean;
  paused_until: number | null;
  paused_forever: boolean;
  ignore_next: boolean;
  accessibility: boolean;
  hotkey: string;
  today: number;
  total: number;
  db_path: string;
  blob_dir: string;
  db_bytes: number;
  blob_bytes: number;
  platform: string;
  last_note: string | null;
  ocr_engine: string | null;
  ocr_enabled: boolean;
  ocr_backlog: number;
  pins_open: number;
  onboarded: boolean;
  /** 有沒有螢幕錄製權限（框選截圖） */
  screen_capture: boolean;
}

export interface Settings {
  hotkey: string;
  retention_days: number;
  excluded_apps: string[];
  max_image_mb: number;
  summary_auto: boolean;
  summary_time: string;
  summary_model: string;
  /** 日報用的模型服務 */
  llm_provider: "ollama" | "openai" | "anthropic";
  /** 服務網址；空字串用預設值 */
  llm_base_url: string;
  /** 允許送到雲端模型（預設關） */
  llm_allow_cloud: boolean;
  /** 看圖模型；空字串不描述圖片 */
  vision_model: string;
  /** 框選截圖快捷鍵；空字串不用 */
  capture_hotkey: string;
  /** 把剪貼簿釘到螢幕的快捷鍵；空字串不用 */
  pin_clipboard_hotkey: string;
  /** 截圖存檔資料夾；空字串是桌面 */
  capture_save_dir: string;
  summary_out_dir: string;
  python_path: string;
  panel_limit: number;
  no_summary_apps: string[];
  ocr_enabled: boolean;
  summary_strategy: "auto" | "direct" | "cluster";
  onboarded: boolean;
}

export interface SummaryRow {
  date: string;
  model: string | null;
  path: string | null;
  created_at: number | null;
  clip_count: number | null;
  status: string;
  message: string | null;
}

export interface SummaryInfo {
  date: string;
  markdown: string | null;
  path: string;
  row: SummaryRow | null;
  running: boolean;
  clip_count: number;
  hourly: number[];
  auto: boolean;
  time: string;
  model: string;
  /** 日報檔的各區塊；還沒有檔案時是 null */
  note: DayNote | null;
}

/** 日報檔拆成的區塊：模型總結、我的筆記、重點片段（第四期）。 */
export interface DayNote {
  header: string;
  model: string | null;
  model_edited: boolean;
  notes: string;
  marked: string;
  extra: string;
  legacy: boolean;
  /** 複製用、沒有標記的 Markdown */
  plain: string;
}

export interface ImportStats {
  days: number;
  files: number;
  new_clips: number;
  merged: number;
  skipped: number;
  already: number;
  errors: string[];
}

export const FILTERS: { id: Filter; label: string }[] = [
  { id: "all", label: "全部" },
  { id: "text", label: "文字" },
  { id: "code", label: "程式碼" },
  { id: "link", label: "連結" },
  { id: "image", label: "圖片" },
  { id: "shot", label: "截圖" },
  { id: "file", label: "檔案" },
];

export const KIND_INFO: Record<Kind, { label: string; badge: string }> = {
  text: { label: "文字", badge: "文" },
  code: { label: "程式碼", badge: "碼" },
  link: { label: "連結", badge: "連" },
  image: { label: "圖片", badge: "圖" },
  file: { label: "檔案", badge: "檔" },
  color: { label: "顏色", badge: "色" },
};

/** 列表與預覽用的類型名稱：截圖是圖片的一種。 */
export function kindLabel(c: { kind: Kind; shot?: boolean }): string {
  return c.kind === "image" && c.shot ? "截圖" : KIND_INFO[c.kind].label;
}
