// 瀏覽器示範模式用的假資料與假後端（只在 npm run dev 直接開網頁時使用）。
import type { Clip, DayEntry, DayInfo, DayNote, Kind, PinGroup, Settings, Status, SummaryInfo } from "./types";

const now = Date.now();
const min = 60_000;
const svg = (w: number, h: number) =>
  "data:image/svg+xml;utf8," +
  encodeURIComponent(
    `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}" viewBox="0 0 320 200"><rect width="320" height="200" fill="#1f2430"/><rect x="16" y="16" width="200" height="12" rx="3" fill="#374151"/><rect x="16" y="40" width="260" height="12" rx="3" fill="#374151"/><rect x="16" y="70" width="230" height="26" rx="4" fill="#7f1d1d"/><text x="26" y="88" font-family="monospace" font-size="12" fill="#fecaca">ValidationError: field required</text></svg>`,
  );

function clip(id: number, kind: Kind, text: string, app: string, ago: number, extra: Partial<Clip> = {}): Clip {
  return {
    id,
    kind,
    title: text.split("\n")[0].slice(0, 60),
    body: text,
    body_truncated: false,
    char_count: text.length,
    redacted: false,
    redact_label: null,
    source_app: app,
    source_bundle: null,
    first_seen: now - ago * min,
    last_seen: now - ago * min,
    copy_count: 1,
    pinned: false,
    pin_slot: null,
    image: null,
    files: [],
    has_rich: false,
    shot: false,
    ocr: null,
    ocr_redacted: false,
    ocr_status: kind === "image" ? "done" : null,
    pin_group: null,
    pin_group_name: null,
    ...extra,
  };
}

let clips: Clip[] = [
  clip(13, "code", "git status -sb", "iTerm2", 1800, { pinned: true, pin_slot: 1 }),
  clip(10, "code", "docker compose -f docker-compose.dev.yml up -d", "iTerm2", 1500, { pinned: true, pin_slot: 2, pin_group: 1, pin_group_name: "RMS" }),
  clip(14, "code", "kubectl -n rms logs deploy/rms-web --tail=200", "iTerm2", 1900, { pinned: true, pin_slot: 3, pin_group: 1, pin_group_name: "RMS" }),
  clip(11, "text", "收到，我這邊確認後再回覆你。", "LINE", 1600, { pinned: true, pin_slot: 4, pin_group: 2, pin_group_name: "常用回覆" }),
  clip(1, "code", "kubectl -n demo rollout restart deploy/web", "iTerm2", 3, { copy_count: 4, item_count: 1, note: "部署卡住時先跑這個", note_at: now - 2 * min }),
  clip(2, "text", "明天 10 點跟 PM 對報表的匯出欄位", "Slack", 12, { has_rich: true }),
  clip(3, "image", "", "Chrome", 25, {
    image: { path: svg(1440, 900), thumb: svg(256, 160), width: 1440, height: 900, bytes: 312_000 },
    shot: true,
    ocr: "ValidationError: field required\n訂單編號\n送出",
    ocr_status: "done",
  }),
  clip(15, "image", "", "Figma", 50, { image: { path: svg(800, 500), thumb: svg(256, 160), width: 800, height: 500, bytes: 98_000 }, ocr_status: "empty" }),
  clip(4, "link", "https://htmx.org/attributes/hx-swap/", "Chrome", 40),
  clip(5, "code", "SELECT order_id, status, updated_at\nFROM demo_order\nWHERE created_at >= '2026-12-16'\nORDER BY updated_at DESC;", "DataGrip", 70),
  clip(6, "text", "OPENAI_API_KEY=[已遮蔽]", "VS Code", 80, { redacted: true, redact_label: "API key" }),
  clip(7, "file", "/Users/demo/Downloads/report-1222.xlsx", "Finder", 130, { title: "report-1222.xlsx", files: ["/Users/demo/Downloads/report-1222.xlsx"] }),
  clip(8, "code", "def build_digest(items):\n    return '\\n'.join(i.text for i in items)", "VS Code", 200),
  clip(9, "color", "#2563EB", "Figma", 260),
  clip(12, "link", "https://v2.tauri.app/plugin/global-shortcut/", "Chrome", 1700),
];

let status: Status = {
  recording: true,
  paused_until: null,
  paused_forever: false,
  ignore_next: false,
  accessibility: true,
  hotkey: "Shift+CommandOrControl+V",
  today: 9,
  total: clips.length,
  db_path: "~/.pastes/pastes.sqlite",
  blob_dir: "~/.pastes/blobs",
  db_bytes: 1_234_567,
  blob_bytes: 4_567_890,
  platform: "browser",
  last_note: null,
  ocr_engine: "macOS Vision（示範）",
  ocr_enabled: true,
  ocr_backlog: 0,
  pins_open: 0,
  onboarded: true,
  screen_capture: true,
};

let groups: PinGroup[] = [
  { id: 1, name: "RMS", sort: 1, count: 2 },
  { id: 2, name: "常用回覆", sort: 2, count: 1 },
];

function renumberPins() {
  const order = (c: Clip) => (c.pin_group === null ? -1 : groups.findIndex((g) => g.id === c.pin_group));
  const pins = clips.filter((c) => c.pinned).sort((a, b) => order(a) - order(b) || (a.pin_slot ?? 99) - (b.pin_slot ?? 99));
  pins.forEach((c, i) => {
    c.pin_slot = i < 9 ? i + 1 : null;
    c.pin_group_name = groups.find((g) => g.id === c.pin_group)?.name ?? null;
  });
  clips.filter((c) => !c.pinned).forEach((c) => ((c.pin_slot = null), (c.pin_group = null), (c.pin_group_name = null)));
  groups = groups.map((g) => ({ ...g, count: pins.filter((c) => c.pin_group === g.id).length }));
  clips = [...pins, ...clips.filter((c) => !c.pinned)];
}

const dayStr = (offset: number) => {
  const d = new Date(now - offset * 86_400_000);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
};

let settings: Settings = {
  hotkey: "Shift+CommandOrControl+V",
  retention_days: 90,
  excluded_apps: ["com.1password", "com.bitwarden.desktop", "com.apple.keychainaccess", "com.apple.Passwords"],
  max_image_mb: 20,
  summary_auto: true,
  summary_time: "23:50",
  summary_model: "qwen2.5:7b",
  llm_provider: "ollama",
  llm_base_url: "",
  llm_allow_cloud: false,
  vision_model: "",
  capture_hotkey: "Control+Shift+CommandOrControl+A",
  pin_clipboard_hotkey: "F3",
  capture_save_dir: "",
  summary_out_dir: "",
  python_path: "",
  panel_limit: 200,
  no_summary_apps: ["LINE"],
  ocr_enabled: true,
  summary_strategy: "auto",
  onboarded: true,
};

const listeners = new Map<string, Set<(p: unknown) => void>>();
function emit(event: string, payload: unknown) {
  listeners.get(event)?.forEach((cb) => cb(payload));
}
export function on(event: string, cb: (p: unknown) => void): () => void {
  if (!listeners.has(event)) listeners.set(event, new Set());
  listeners.get(event)!.add(cb);
  return () => listeners.get(event)?.delete(cb);
}

const SUMMARY_MODEL = `## 今天做了什麼
- 重啟 demo 環境的 web 服務並確認部署狀態 [#1]
- 查 12/16 之後的訂單狀態，匯出報表給 PM [#5][#7][#2]
- 處理表單送出時的必填欄位錯誤 [#3]
- 查 htmx 的 hx-swap 用法 [#4]

## 重要片段
- 訂單狀態查詢 SQL [#5]

## 待辦或未完成
- 明天 10 點跟 PM 對報表的匯出欄位 [#2]`;

// 示範用的日報檔（第四期：分成模型總結、我的筆記、重點片段）
const isoToday = () => dayStr(0);
const notes = new Map<string, Omit<DayNote, "plain">>([
  [isoToday(), {
    header: `# ${isoToday()} 剪貼簿日報\n\n> 42 筆文字、3 張圖片，遮蔽敏感字串 1 處。模型：qwen2.5:7b`,
    model: SUMMARY_MODEL,
    model_edited: false,
    notes: "結論：表單錯誤是後端少驗一個欄位，明天補測試。\n- 報表欄位等 PM 回覆",
    marked: "- `kubectl -n demo rollout restart deploy/web` — 部署卡住時先跑這個 [#1]",
    extra: "",
    legacy: false,
  }],
]);
function dayNote(date: string) {
  if (!notes.has(date)) {
    notes.set(date, { header: `# ${date} 剪貼簿日報\n\n> 還沒產生總結。`, model: null, model_edited: false, notes: "", marked: "", extra: "", legacy: false });
  }
  return notes.get(date)!;
}
function plain(d: Omit<DayNote, "plain">): string {
  const parts = [d.header, d.model ?? "", d.notes ? `## 我的筆記\n\n${d.notes}` : "", d.marked ? `## 重點片段（我加了備註的）\n\n${d.marked}` : "", d.extra];
  return parts.filter((p) => p.trim()).join("\n\n") + "\n";
}

export async function handle(cmd: string, args: Record<string, unknown> = {}): Promise<unknown> {
  switch (cmd) {
    case "llm_key_status":
      return false;
    case "llm_set_key":
      return undefined;
    case "llm_test":
      return "可以用 · 回應 0.3 秒（示範）";
    case "llm_is_local": {
      const u = String(args.baseUrl ?? "");
      return u === "" ? args.provider === "ollama" : /localhost|127\.|192\.168\.|10\.|\.local/.test(u);
    }
    case "search": {
      const q = String(args.query ?? "").toLowerCase().trim();
      const kind = args.kind as Kind | "shot" | null;
      return clips
        .filter((c) => !kind || (kind === "shot" ? c.shot : c.kind === kind))
        .filter((c) => !q || q.split(/\s+/).every((t) => (c.body + " " + c.title + " " + (c.ocr ?? "") + " " + (c.source_app ?? "") + " " + (c.note ?? "")).toLowerCase().includes(t)))
        .sort((a, b) => Number(b.pinned) - Number(a.pinned) || (a.pinned ? (a.pin_slot ?? 0) - (b.pin_slot ?? 0) : b.last_seen - a.last_seen));
    }
    case "get_clip":
      return clips.find((c) => c.id === args.id) ?? null;
    case "reveal":
      return "OPENAI_API_KEY=sk-proj-示範用假值";
    case "paste":
    case "paste_slot":
      if (args.mode === "copy") return { pasted: false, copied: true, message: "已複製" };
      return status.accessibility
        ? { pasted: true, copied: true, message: "已貼上（示範）" }
        : { pasted: false, copied: true, message: "已複製，按 ⌘V 貼上。給輔助使用權限後可直接貼上。" };
    case "set_pinned": {
      const c = clips.find((x) => x.id === args.id);
      if (c) {
        c.pinned = Boolean(args.pinned);
        c.pin_group = null;
        c.pin_slot = 99;
      }
      renumberPins();
      emit("clips-changed", args.id);
      return null;
    }
    case "groups":
      return groups;
    case "pinned_all":
      return clips.filter((c) => c.pinned);
    case "create_group": {
      const name = String(args.name).trim();
      if (!name) throw "分組名稱不能是空白";
      if (groups.some((g) => g.name === name)) throw `已經有叫「${name}」的分組`;
      const id = Math.max(0, ...groups.map((g) => g.id)) + 1;
      groups = [...groups, { id, name, sort: groups.length + 1, count: 0 }];
      return id;
    }
    case "rename_group":
      groups = groups.map((g) => (g.id === args.id ? { ...g, name: String(args.name) } : g));
      renumberPins();
      return null;
    case "delete_group":
      clips.filter((c) => c.pin_group === args.id).forEach((c) => ((c.pin_group = null), (c.pin_slot = 50)));
      groups = groups.filter((g) => g.id !== args.id);
      renumberPins();
      return null;
    case "reorder_groups": {
      const ids = args.ids as number[];
      groups = ids.map((id, i) => ({ ...groups.find((g) => g.id === id)!, sort: i + 1 }));
      renumberPins();
      return null;
    }
    case "reorder_pins": {
      const ids = args.ids as number[];
      ids.forEach((id, i) => {
        const c = clips.find((x) => x.id === id);
        if (c) {
          c.pinned = true;
          c.pin_group = (args.group as number | null) ?? null;
          c.pin_slot = i;
        }
      });
      renumberPins();
      emit("clips-changed", 0);
      return null;
    }
    case "days": {
      const out: DayInfo[] = [];
      const counts = [12, 31, 0, 18, 7, 0, 0, 22, 15, 9, 26, 11];
      for (let i = 0; i < counts.length; i++) {
        if (!counts[i]) continue;
        out.push({
          date: dayStr(i),
          count: counts[i],
          copies: counts[i] + 4,
          summary_status: i === 0 ? "ok" : i < 5 ? "ok" : null,
          summary_path: null,
          headline: i === 0 ? "重啟 demo 環境的 web 服務並確認部署狀態" : i === 1 ? "整理 RMS 報表匯出欄位，回覆 PM 的問題" : i === 3 ? "排查表單送出的必填欄位錯誤" : i === 4 ? "看 htmx 文件，改寫搜尋頁" : null,
        });
      }
      return out;
    }
    case "day_clips": {
      const entries: DayEntry[] = clips.filter((c) => !c.pinned || c.id === 10).map((c, i) => ({ clip: c, at: c.last_seen, times: i % 3 === 0 ? 2 : 1 }));
      return entries;
    }
    case "export":
      return { path: `~/Documents/pastes-export/pastes-${args.date ?? "all"}.${args.format}`, count: 12 };
    case "set_shot": {
      const c = clips.find((x) => x.id === args.id);
      if (c) c.shot = Boolean(args.shot);
      emit("clips-changed", args.id);
      return null;
    }
    case "reveal_ocr":
      return clips.find((x) => x.id === args.id)?.ocr ?? null;
    case "tidy_options": {
      // 示範用的粗略判斷；真正的規則在 pastes-core 的 tidy.rs
      const c = clips.find((x) => x.id === args.id);
      if (!c || c.kind === "image" || c.kind === "file" || c.redacted) return [];
      const b = c.body.trim();
      const out: { id: string; label: string }[] = [];
      if (/^[[{]/.test(b)) {
        out.push({ id: "json_pretty", label: "整理：JSON 排版" }, { id: "json_minify", label: "整理：JSON 壓成一行" });
      }
      if (/^select\b/i.test(b)) out.push({ id: "sql", label: "整理：SQL 排版" });
      if (b.includes("\t")) out.push({ id: "table_md", label: "整理：轉 Markdown 表格" }, { id: "table_csv", label: "整理：轉 CSV" });
      if (b.split("\n").length > 1) out.push({ id: "join", label: "整理：合併成一行" });
      return out;
    }
    case "paste_tidied":
      if (args.mode === "copy") return { pasted: false, copied: true, message: "已複製整理後的內容" };
      return status.accessibility
        ? { pasted: true, copied: true, message: "已貼上（示範）" }
        : { pasted: false, copied: true, message: "已複製，按 ⌘V 貼上。給輔助使用權限後可直接貼上。" };
    case "copy_ocr":
      return "已複製圖中文字（示範）";
    case "reset_ocr":
      return 0;
    case "pin_image":
      return "pin-1";
    case "pin_clip": {
      // 示範頁可以用 ?id= 換成別種紀錄（文字、顏色卡片）
      const want = Number(new URLSearchParams(location.search).get("id") ?? 3);
      return clips.find((x) => x.id === want) ?? null;
    }
    case "pin_alpha":
      return 0.9;
    case "pin_close":
    case "pin_close_all":
      return null;
    case "finish_onboarding":
      settings = { ...settings, onboarded: true };
      status = { ...status, onboarded: true };
      return settings;
    case "delete_clip":
      clips = clips.filter((c) => c.id !== args.id);
      emit("clips-changed", args.id);
      return null;
    case "delete_recent":
      return 0;
    case "status":
      return status;
    case "set_pause": {
      const m = Number(args.minutes);
      status = { ...status, recording: m === 0, paused_until: m === 0 ? null : m < 0 ? Number.MAX_SAFE_INTEGER : Date.now() + m * min, paused_forever: m === -1 };
      emit("status-changed", null);
      return null;
    }
    case "ignore_next":
      status = { ...status, ignore_next: true };
      return null;
    case "get_settings":
      return settings;
    case "save_settings":
      settings = args.settings as Settings;
      return settings;
    case "import_legacy":
      return { days: 12, files: 340, new_clips: 301, merged: 39, skipped: 2, already: 0, errors: [] };
    case "clip_set_note": {
      const c = clips.find((x) => x.id === args.id);
      if (!c) throw "這筆紀錄已經不在了";
      const t = String(args.note ?? "").trim();
      c.note = t || null;
      c.note_at = t ? Date.now() : null;
      emit("clips-changed", c.id);
      return null;
    }
    case "daynote_save_notes": {
      const d = dayNote(String(args.date));
      const base = args.base as string | null;
      if (!args.force && base !== null && base !== undefined && d.notes.trim() !== base.trim() && d.notes.trim() !== String(args.notes ?? "").trim())
        throw "conflict:日報檔裡的「我的筆記」在別處改過了";
      d.notes = String(args.notes ?? "").trimEnd();
      return { ...d, plain: plain(d) };
    }
    case "daynote_save_model": {
      const d = dayNote(String(args.date));
      d.model = String(args.model ?? "").trim();
      d.model_edited = true;
      return { ...d, plain: plain(d) };
    }
    case "summary_run": {
      const date = String(args.date);
      const d = dayNote(date);
      if (d.model_edited && !args.overwrite) {
        setTimeout(() => emit("summary-status", { date, status: "edited", message: "模型總結被手動改過，沒有重新產生" }), 100);
        return null;
      }
      emit("summary-status", { date, status: "running", message: null });
      setTimeout(() => {
        d.model = SUMMARY_MODEL;
        d.model_edited = false;
        emit("summary-status", { date, status: "ok", message: null });
      }, 800);
      return null;
    }
    case "summary_get": {
      const date = String(args.date);
      const today = isoToday();
      const note = notes.get(date) ?? null;
      const info: SummaryInfo = {
        date,
        markdown: note?.model ? plain(note) : null,
        note: note ? { ...note, plain: plain(note) } : null,
        path: `~/Documents/pastes-daily/${date}.md`,
        row: date === today ? { date, model: "qwen2.5:7b", path: null, created_at: Date.now() - 3 * 3600_000, clip_count: 42, status: "ok", message: null } : null,
        running: false,
        clip_count: date === today ? 42 : 0,
        hourly: [0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 5, 4, 3, 9, 12, 6, 3, 1, 0, 0, 0, 0, 0, 0],
        auto: true,
        time: "23:50",
        model: "qwen2.5:7b",
      };
      return info;
    }
    default:
      return null;
  }
}
