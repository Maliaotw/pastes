// 時間、大小、快捷鍵等顯示格式。都是純函式，方便測試。

const pad = (n: number) => String(n).padStart(2, "0");

/** 相對時間：剛剛、3 分鐘前、2 小時前、昨天 18:02、12/20 14:05、2025/12/20 */
export function relTime(ms: number, now = Date.now()): string {
  const diff = now - ms;
  const d = new Date(ms);
  const hm = `${pad(d.getHours())}:${pad(d.getMinutes())}`;
  if (diff < 60_000) return "剛剛";
  if (diff < 3_600_000) return `${Math.floor(diff / 60_000)} 分鐘前`;
  const today = new Date(now);
  today.setHours(0, 0, 0, 0);
  if (ms >= today.getTime()) return `${Math.floor(diff / 3_600_000)} 小時前`;
  if (ms >= today.getTime() - 86_400_000) return `昨天 ${hm}`;
  if (d.getFullYear() === new Date(now).getFullYear()) return `${d.getMonth() + 1}/${d.getDate()} ${hm}`;
  return `${d.getFullYear()}/${d.getMonth() + 1}/${d.getDate()}`;
}

export function clockTime(ms: number): string {
  const d = new Date(ms);
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

export function bytes(n: number): string {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${Math.round(n / 1024)} KB`;
  if (n < 1024 ** 3) return `${(n / 1024 / 1024).toFixed(1)} MB`;
  return `${(n / 1024 ** 3).toFixed(2)} GB`;
}

/** Tauri 的快捷鍵字串轉成 macOS 符號：Shift+CommandOrControl+V → ⇧⌘V */
export function hotkeyLabel(hk: string): string {
  const map: Record<string, string> = {
    commandorcontrol: "⌘", cmdorctrl: "⌘", command: "⌘", cmd: "⌘", super: "⌘", meta: "⌘",
    shift: "⇧", alt: "⌥", option: "⌥", control: "⌃", ctrl: "⌃",
  };
  const order = ["⌃", "⌥", "⇧", "⌘"];
  const parts = hk.split("+").map((p) => p.trim()).filter(Boolean);
  const mods = parts.slice(0, -1).map((p) => map[p.toLowerCase()] ?? p);
  mods.sort((a, b) => order.indexOf(a) - order.indexOf(b));
  const key = (parts[parts.length - 1] ?? "").replace(/^Key/, "").replace(/^Digit/, "");
  return mods.join("") + key.toUpperCase();
}

/** 把鍵盤事件轉成 Tauri 快捷鍵字串（設定頁錄快捷鍵用）。單按修飾鍵、或沒有修飾鍵（F 鍵除外）時回傳 null。 */
export function eventToHotkey(e: { key: string; code: string; metaKey: boolean; shiftKey: boolean; altKey: boolean; ctrlKey: boolean }): string | null {
  if (["Meta", "Shift", "Alt", "Control"].includes(e.key)) return null;
  const mods: string[] = [];
  if (e.ctrlKey) mods.push("Control");
  if (e.altKey) mods.push("Alt");
  if (e.shiftKey) mods.push("Shift");
  if (e.metaKey) mods.push("CommandOrControl");
  let key = e.code;
  // F1～F20 可以單按（例如 F3 釘剪貼簿）；其他鍵至少要一個 ⌘、⌥ 或 ⌃
  if (/^F\d{1,2}$/.test(key) && !mods.length) return key;
  if (!mods.length || (mods.length === 1 && mods[0] === "Shift")) return null;
  if (/^Key[A-Z]$/.test(key)) key = key.slice(3);
  else if (/^Digit\d$/.test(key)) key = key.slice(5);
  return [...mods, key].join("+");
}

export function pauseText(until: number | null, forever: boolean, now = Date.now()): string {
  if (forever) return "已暫停記錄，直到手動恢復";
  if (!until) return "記錄中";
  const mins = Math.max(1, Math.ceil((until - now) / 60_000));
  if (mins >= 60) return `已暫停記錄，剩 ${Math.floor(mins / 60)} 小時 ${mins % 60} 分`;
  return `已暫停記錄，剩 ${mins} 分鐘`;
}

export function isoDate(d: Date): string {
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
}

export function shiftDate(iso: string, days: number): string {
  const [y, m, d] = iso.split("-").map(Number);
  const dt = new Date(y, m - 1, d + days);
  return isoDate(dt);
}

export function dateLabel(iso: string, now = new Date()): string {
  const today = isoDate(now);
  const [, m, d] = iso.split("-").map(Number);
  const base = `${m} 月 ${d} 日`;
  if (iso === today) return `${base}（今天）`;
  if (iso === shiftDate(today, -1)) return `${base}（昨天）`;
  return base;
}
