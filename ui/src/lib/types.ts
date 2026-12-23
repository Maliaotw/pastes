export type Kind = "text" | "code" | "link" | "image" | "file" | "color";
export type Filter = "all" | Kind;
export type PasteMode = "paste" | "plain" | "copy";

export interface ImageView {
  path: string | null;
  thumb: string;
  width: number;
  height: number;
  bytes: number;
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
}

export interface Settings {
  hotkey: string;
  retention_days: number;
  excluded_apps: string[];
  max_image_mb: number;
  summary_auto: boolean;
  summary_time: string;
  summary_model: string;
  summary_out_dir: string;
  python_path: string;
  panel_limit: number;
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
