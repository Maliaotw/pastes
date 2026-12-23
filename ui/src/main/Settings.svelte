<script lang="ts">
  import { onMount } from "svelte";
  import { api } from "../lib/api";
  import { bytes, eventToHotkey, hotkeyLabel, pauseText } from "../lib/format";
  import type { ImportStats, Settings, Status } from "../lib/types";

  let { status, onchange }: { status: Status | null; onchange: () => void } = $props();

  let s = $state<Settings | null>(null);
  let saved = $state<Settings | null>(null);
  let msg = $state("");
  let err = $state("");
  let recording = $state(false);
  let newApp = $state("");
  let importPath = $state("~/.pastes");
  let importing = $state(false);
  let importResult = $state<ImportStats | null>(null);

  const dirty = $derived(JSON.stringify(s) !== JSON.stringify(saved));

  onMount(async () => {
    try {
      s = await api.getSettings();
      saved = structuredClone($state.snapshot(s));
    } catch (e) {
      err = String(e);
    }
  });

  function flash(m: string) {
    msg = m;
    err = "";
    setTimeout(() => (msg = ""), 2500);
  }

  async function save() {
    if (!s) return;
    try {
      s = await api.saveSettings($state.snapshot(s) as Settings);
      saved = structuredClone($state.snapshot(s));
      flash("已儲存");
      onchange();
    } catch (e) {
      err = String(e);
    }
  }

  function recordKey(e: KeyboardEvent) {
    if (!recording || !s) return;
    e.preventDefault();
    if (e.key === "Escape") {
      recording = false;
      return;
    }
    const hk = eventToHotkey(e);
    if (hk) {
      s.hotkey = hk;
      recording = false;
    }
  }

  function addApp() {
    const v = newApp.trim();
    if (!s || !v || s.excluded_apps.includes(v)) return;
    s.excluded_apps = [...s.excluded_apps, v];
    newApp = "";
  }

  async function pause(m: number) {
    await api.setPause(m);
    onchange();
  }

  async function delRecent(m: number) {
    const n = await api.deleteRecent(m);
    flash(`已刪除最近 ${m} 分鐘的 ${n} 筆`);
    onchange();
  }

  async function runImport() {
    importing = true;
    importResult = null;
    err = "";
    try {
      importResult = await api.importLegacy(importPath);
      onchange();
    } catch (e) {
      err = String(e);
    } finally {
      importing = false;
    }
  }
</script>

<h1>設定與隱私</h1>
{#if err}<div class="note danger" role="alert">{err}</div>{/if}
{#if status?.last_note}<div class="note">{status.last_note}</div>{/if}

{#if s}
  <section>
    <h2>叫出快速面板</h2>
    <div class="row">
      <button type="button" class={["btn keycap", { "rec": recording }]} onclick={() => (recording = !recording)} onkeydown={recordKey} aria-label={recording ? "請按下新的快捷鍵，Esc 取消" : `目前是 ${hotkeyLabel(s.hotkey)}，按這裡重新設定`}>
        {recording ? "請按下新的快捷鍵…" : hotkeyLabel(s.hotkey)}
      </button>
      <span class="hint">需要至少一個 ⌘、⌥ 或 ⌃。⌥⇧⌘V 是系統的「貼上並符合樣式」，不建議用。</span>
    </div>
  </section>

  <section>
    <h2>權限</h2>
    {#if status?.platform === "macos"}
      <div class="row">
        <span class={{ "ok": status.accessibility, "bad": !status.accessibility }}>{status.accessibility ? "已有輔助使用權限，可以直接貼上" : "沒有輔助使用權限：↵ 只會複製，要自己按 ⌘V"}</span>
        {#if !status.accessibility}<button type="button" class="btn" onclick={async () => { await api.requestAccessibility(); onchange(); }}>打開系統設定</button>{/if}
      </div>
      <p class="hint">輔助使用權限只用來送出 ⌘V。給權限後如果沒有生效，把 pastes 從清單移除再加一次，或重新啟動 App。</p>
    {:else}
      <p class="hint">自動貼上目前只支援 macOS。</p>
    {/if}
  </section>

  <section>
    <h2>記錄</h2>
    <div class="fields">
      <label>保留天數
        <select bind:value={s.retention_days}>
          <option value={30}>30 天</option>
          <option value={90}>90 天</option>
          <option value={180}>180 天</option>
          <option value={365}>1 年</option>
          <option value={0}>永久</option>
        </select>
      </label>
      <label>單張圖片原圖上限（MB）
        <input type="number" min="1" max="500" bind:value={s.max_image_mb} />
      </label>
    </div>
    <p class="hint">釘選的與日報不受保留天數限制。超過上限的圖片只留 256px 縮圖。</p>
  </section>

  <section>
    <h2>隱私</h2>
    <p class="hint">從這些 App 複製的內容不記錄（比對 bundle id 或名稱的一部分）。標成機密的剪貼簿格式（密碼管理器常用）一律不記錄。</p>
    <ul class="chips" aria-label="不記錄的 App">
      {#each s.excluded_apps as a (a)}
        <li>{a}<button type="button" aria-label={`從排除清單移除 ${a}`} onclick={() => (s!.excluded_apps = s!.excluded_apps.filter((x) => x !== a))}>×</button></li>
      {/each}
    </ul>
    <div class="row">
      <label class="sr-only" for="newapp">加入 App 的 bundle id 或名稱</label>
      <input id="newapp" placeholder="例如 com.microsoft.teams2 或 Teams" bind:value={newApp} onkeydown={(e) => e.key === "Enter" && addApp()} />
      <button type="button" class="btn" onclick={addApp} disabled={!newApp.trim()}>加入</button>
    </div>
    <div class="row wrap">
      <span>{status ? (status.recording ? "記錄中" : pauseText(status.paused_until, status.paused_forever)) : ""}</span>
      {#if status && !status.recording}
        <button type="button" class="btn" onclick={() => pause(0)}>恢復記錄</button>
      {:else}
        <button type="button" class="btn" onclick={() => pause(30)}>暫停 30 分鐘</button>
        <button type="button" class="btn" onclick={() => pause(60)}>暫停 1 小時</button>
        <button type="button" class="btn" onclick={() => pause(-1)}>暫停到手動恢復</button>
        <button type="button" class="btn" onclick={async () => { await api.ignoreNext(); flash("下一次複製不會記錄"); onchange(); }}>忽略下一次複製</button>
      {/if}
    </div>
    <div class="row wrap">
      <span>刪除最近的紀錄（釘選的保留）</span>
      <button type="button" class="btn" onclick={() => delRecent(5)}>5 分鐘</button>
      <button type="button" class="btn" onclick={() => delRecent(15)}>15 分鐘</button>
      <button type="button" class="btn" onclick={() => delRecent(60)}>1 小時</button>
    </div>
    <p class="hint">API key、token、私鑰、password=、通過檢查的信用卡號會在列表、搜尋與總結裡遮蔽。遮蔽靠規則比對，抓不到每一種敏感內容；資料庫裡仍存原文，只在這台電腦。</p>
  </section>

  <section>
    <h2>每日總結</h2>
    <div class="fields">
      <label class="check"><input type="checkbox" bind:checked={s.summary_auto} /> 每天自動產生</label>
      <label>時間 <input type="time" bind:value={s.summary_time} /></label>
      <label>本機模型（Ollama） <input bind:value={s.summary_model} /></label>
      <label>日報資料夾 <input placeholder="~/Documents/pastes-daily" bind:value={s.summary_out_dir} /></label>
      <label>python3 路徑 <input placeholder="自動尋找" bind:value={s.python_path} /></label>
    </div>
    <p class="hint">App 開著時才會自動產生；Mac 在那個時間睡著的話，下次開 App 會補做前一天。送給模型前會再遮蔽一次敏感字串。</p>
  </section>

  <div class="savebar">
    <button type="button" class="btn primary" disabled={!dirty} onclick={save}>儲存設定</button>
    {#if dirty}<button type="button" class="btn" onclick={() => (s = structuredClone($state.snapshot(saved)) as Settings)}>還原</button>{/if}
    {#if msg}<span role="status" class="ok">{msg}</span>{/if}
  </div>

  <section>
    <h2>資料</h2>
    {#if status}
      <p class="hint">資料庫 <span class="mono">{status.db_path}</span>（{bytes(status.db_bytes)}）· 圖片 <span class="mono">{status.blob_dir}</span>（{bytes(status.blob_bytes)}）</p>
      <button type="button" class="btn" onclick={() => api.revealInFinder(status!.db_path)}>在 Finder 顯示</button>
    {/if}
    <h3>匯入舊版 pastes</h3>
    <p class="hint">讀取 YYYYMMDD/HHMMSS 格式的資料夾（舊版 pastes 與每晚總結腳本的封存）。重複匯入不會產生重複資料。匯入的舊資料不受保留天數限制。</p>
    <div class="row">
      <label class="sr-only" for="imp">要匯入的資料夾</label>
      <input id="imp" bind:value={importPath} />
      <button type="button" class="btn" disabled={importing} onclick={runImport}>{importing ? "匯入中…" : "匯入"}</button>
    </div>
    {#if importResult}
      <p role="status" class="ok">讀了 {importResult.days} 天、{importResult.files} 個檔案：新增 {importResult.new_clips} 筆、合併 {importResult.merged} 筆、之前匯入過 {importResult.already} 筆、略過 {importResult.skipped} 個。{importResult.errors.length ? `${importResult.errors.length} 個錯誤：${importResult.errors.slice(0, 3).join("；")}` : ""}</p>
    {/if}
  </section>
{/if}

<style>
  h1 { margin: 0 0 16px; font-size: 20px; }
  h2 { margin: 0 0 8px; font-size: 15px; }
  h3 { margin: 14px 0 4px; font-size: 13px; }
  section { padding: 14px 0; border-bottom: 1px solid var(--border); display: flex; flex-direction: column; gap: 8px; }
  .row { display: flex; gap: 8px; align-items: center; }
  .row.wrap { flex-wrap: wrap; }
  .row input { flex: 1; max-width: 420px; }
  .hint { margin: 0; font-size: 12px; color: var(--fg-3); line-height: 1.5; }
  .fields { display: grid; grid-template-columns: repeat(auto-fill, minmax(220px, 1fr)); gap: 12px; }
  label { display: flex; flex-direction: column; gap: 4px; font-size: 13px; color: var(--fg-2); }
  label.check { flex-direction: row; align-items: center; }
  input, select { font: inherit; font-size: 13px; padding: 6px 8px; border-radius: 8px; border: 1px solid var(--border-strong); background: var(--bg); color: var(--fg); min-height: 32px; }
  input[type="checkbox"] { min-height: auto; width: 16px; height: 16px; }
  .keycap { font-family: var(--mono); font-size: 15px; min-width: 120px; }
  .keycap.rec { border-color: var(--accent); color: var(--accent-text); }
  .chips { list-style: none; margin: 0; padding: 0; display: flex; flex-wrap: wrap; gap: 6px; }
  .chips li { display: inline-flex; align-items: center; gap: 6px; border: 1px solid var(--border-strong); border-radius: 999px; padding: 3px 4px 3px 12px; font-size: 12px; }
  .chips button { border: 0; background: var(--bg-muted); border-radius: 999px; width: 24px; height: 24px; }
  .savebar { position: sticky; bottom: 0; z-index: 2; background: var(--bg); padding: 12px 0; display: flex; gap: 8px; align-items: center; border-top: 1px solid var(--border); box-shadow: 0 -8px 12px -10px rgba(0, 0, 0, 0.25); }
  .ok { color: #15803d; font-size: 13px; }
  .bad { color: var(--danger); font-size: 13px; }
  .note { border: 1px solid var(--border); background: var(--bg-soft); border-radius: 8px; padding: 10px 12px; font-size: 13px; margin-bottom: 8px; }
  .note.danger { border-color: var(--danger-border); background: var(--danger-bg); color: var(--danger); }
  .mono { font-family: var(--mono); }
  @media (prefers-color-scheme: dark) { .ok { color: #86efac; } }
</style>
