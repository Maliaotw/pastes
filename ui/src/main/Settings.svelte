<script lang="ts">
  import { onMount } from "svelte";
  import { api } from "../lib/api";
  import { bytes, eventToHotkey, hotkeyLabel, pauseText } from "../lib/format";
  import type { ImportStats, Settings, Status } from "../lib/types";

  let { status, onchange, onOnboarding }: { status: Status | null; onchange: () => void; onOnboarding?: () => void } = $props();
  let newNoSum = $state("");
  let exportSecrets = $state(false);
  let exportMsg = $state("");

  let s = $state<Settings | null>(null);
  let saved = $state<Settings | null>(null);
  let msg = $state("");
  let err = $state("");
  // 正在錄哪一組快捷鍵
  type HotkeyField = "hotkey" | "capture_hotkey" | "pin_clipboard_hotkey";
  let recording = $state<HotkeyField | null>(null);
  let newApp = $state("");
  let importPath = $state("~/.pastes");
  let importing = $state(false);
  let importResult = $state<ImportStats | null>(null);

  const dirty = $derived(JSON.stringify(s) !== JSON.stringify(saved));

  // 模型服務
  const PROVIDERS = [
    { id: "ollama", name: "本機 Ollama", url: "http://localhost:11434", model: "qwen2.5:7b" },
    { id: "openai", name: "OpenAI 相容 API（vLLM、LM Studio、OpenRouter、OpenAI）", url: "https://api.openai.com/v1", model: "例如 qwen3.8-flash-next" },
    { id: "anthropic", name: "Claude（Anthropic API）", url: "https://api.anthropic.com", model: "例如 claude-haiku-5-5" },
  ] as const;
  const prov = $derived(PROVIDERS.find((p) => p.id === s?.llm_provider) ?? PROVIDERS[0]);
  let isLocal = $state(true);
  let hasKey = $state(false);
  let keyInput = $state("");
  let keyMsg = $state("");
  let testMsg = $state("");
  let testOk = $state(false);
  let testing = $state(false);

  $effect(() => {
    if (!s) return;
    const p = s.llm_provider;
    const u = s.llm_base_url;
    testMsg = "";
    api.llmIsLocal(p, u).then((v) => (isLocal = v)).catch(() => (isLocal = false));
    if (p === "ollama") hasKey = false;
    else api.llmKeyStatus(p).then((v) => (hasKey = v)).catch(() => (hasKey = false));
  });

  async function saveKey(clear = false) {
    if (!s) return;
    keyMsg = "";
    try {
      await api.llmSetKey(s.llm_provider, clear ? "" : keyInput.trim());
      keyInput = "";
      hasKey = !clear;
      keyMsg = clear ? "已從鑰匙圈刪除" : "已存進鑰匙圈";
    } catch (e) {
      keyMsg = String(e);
    }
  }

  async function testLlm() {
    if (!s) return;
    testing = true;
    testMsg = "";
    try {
      testMsg = await api.llmTest($state.snapshot(s) as Settings);
      testOk = true;
    } catch (e) {
      testMsg = String(e);
      testOk = false;
    } finally {
      testing = false;
    }
  }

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
      recording = null;
      return;
    }
    // 截圖與釘剪貼簿可以用 Delete 清掉（不用這個快捷鍵）；快速面板一定要有
    if ((e.key === "Backspace" || e.key === "Delete") && recording !== "hotkey") {
      s[recording] = "";
      recording = null;
      return;
    }
    const hk = eventToHotkey(e);
    if (hk) {
      s[recording] = hk;
      recording = null;
    }
  }

  function addApp() {
    const v = newApp.trim();
    if (!s || !v || s.excluded_apps.includes(v)) return;
    s.excluded_apps = [...s.excluded_apps, v];
    newApp = "";
  }

  function addNoSummary() {
    const v = newNoSum.trim();
    if (!s || !v || s.no_summary_apps.includes(v)) return;
    s.no_summary_apps = [...s.no_summary_apps, v];
    newNoSum = "";
  }

  async function exportAll(format: "md" | "json") {
    exportMsg = "";
    try {
      const r = await api.exportData(null, format, exportSecrets);
      exportMsg = `已匯出 ${r.count} 筆到 ${r.path}`;
    } catch (e) {
      err = String(e);
    }
  }

  async function rerunOcr(onlyFailed: boolean) {
    const n = await api.resetOcr(onlyFailed);
    flash(n ? `已排入重新辨識 ${n} 張` : "沒有需要重新辨識的圖片");
    onchange();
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
{#snippet keycap(field: HotkeyField, what: string)}
  <button type="button" class={["btn keycap", { "rec": recording === field }]} onclick={() => (recording = recording === field ? null : field)} onkeydown={recordKey} onblur={() => { if (recording === field) recording = null; }} aria-label={recording === field ? `請按下${what}的新快捷鍵，Esc 取消` : `${what}目前是 ${s?.[field] ? hotkeyLabel(s[field]) : "沒有設定"}，按這裡重新設定`}>
    {recording === field ? "請按下新的快捷鍵…" : s?.[field] ? hotkeyLabel(s[field]) : "未設定"}
  </button>
{/snippet}
  <section>
    <h2>快捷鍵</h2>
    <div class="row">
      <span class="lbl">快速面板</span>
      {@render keycap("hotkey", "快速面板")}
      <span class="hint">需要至少一個 ⌘、⌥ 或 ⌃。⌥⇧⌘V 是系統的「貼上並符合樣式」，不建議用。</span>
    </div>
    <div class="row">
      <span class="lbl">框選截圖</span>
      {@render keycap("capture_hotkey", "框選截圖")}
      <span class="hint">錄的時候按 Delete 可以不用這組快捷鍵（選單列還是可以叫）。</span>
    </div>
    <div class="row">
      <span class="lbl">把剪貼簿釘到螢幕</span>
      {@render keycap("pin_clipboard_hotkey", "把剪貼簿釘到螢幕")}
      <span class="hint">F 鍵可以單按。MacBook 要按 fn＋F3，或在系統設定把 F 鍵設成標準功能鍵。</span>
    </div>
  </section>

  <section>
    <h2>框選截圖</h2>
    <label>存檔資料夾 <input placeholder="空白：桌面" bind:value={s.capture_save_dir} spellcheck="false" /></label>
    <p class="hint">框好後：Enter 或 ⌘C 複製、⌘T 釘到螢幕、⌘S 存成 PNG、Esc 取消。工具列有矩形、箭頭、文字、馬賽克；C 複製游標下的顏色。</p>
    {#if status?.platform === "macos"}
      <div class="row">
        <span class={{ "ok": status.screen_capture, "bad": !status.screen_capture }}>{status.screen_capture ? "已有螢幕錄製權限" : "沒有螢幕錄製權限：框選截圖拍不到其他 App 的畫面"}</span>
        {#if !status.screen_capture}<button type="button" class="btn" onclick={async () => { await api.requestScreenCapture(); onchange(); }}>打開系統設定</button>{/if}
      </div>
      <p class="hint">在系統設定的「隱私權與安全性 → 螢幕與系統錄音」打開 pastes，打開後要重新啟動 pastes 才會生效。</p>
    {/if}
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
      <label>每筆上限（MB）
        <input type="number" min="1" max="500" bind:value={s.max_image_mb} />
      </label>
    </div>
    <p class="hint">釘選的、寫了備註的不受保留天數限制。每筆上限：剪貼簿原樣（各 App 的原生格式）超過時只留文字、HTML、RTF、圖片等基本格式；圖片原圖超過時只留 256px 縮圖。</p>
    <h3>圖片文字辨識</h3>
    <label class="check"><input type="checkbox" bind:checked={s.ocr_enabled} /> 辨識圖片與截圖裡的文字，讓它們可以用字搜尋</label>
    <p class="hint">
      {#if status?.ocr_engine}
        使用 {status.ocr_engine}，在這台電腦上執行，不需要網路。{status.ocr_backlog ? `還有 ${status.ocr_backlog} 張等待辨識。` : "目前沒有等待辨識的圖片。"}辨識出的文字一樣套用遮蔽規則。
      {:else}
        這台電腦沒有可用的文字辨識（macOS 會用內建的 Vision）。
      {/if}
    </p>
    <div class="row wrap">
      <button type="button" class="btn" onclick={() => rerunOcr(true)}>重新辨識失敗或跳過的</button>
      <button type="button" class="btn" onclick={() => rerunOcr(false)}>全部重新辨識</button>
    </div>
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
    <h3>記錄但不寫進日報的 App</h3>
    <p class="hint">這些 App 複製的內容照常記錄、可以搜尋，但每晚總結不會讀它們（例如私人聊天）。比對方式和上面相同。</p>
    <ul class="chips" aria-label="記錄但不總結的 App">
      {#each s.no_summary_apps as a (a)}
        <li>{a}<button type="button" aria-label={`從不總結清單移除 ${a}`} onclick={() => (s!.no_summary_apps = s!.no_summary_apps.filter((x) => x !== a))}>×</button></li>
      {:else}
        <li class="none">（目前沒有）</li>
      {/each}
    </ul>
    <div class="row">
      <label class="sr-only" for="nosum">加入不總結的 App</label>
      <input id="nosum" placeholder="例如 LINE 或 jp.naver.line.mac" bind:value={newNoSum} onkeydown={(e) => e.key === "Enter" && addNoSummary()} />
      <button type="button" class="btn" onclick={addNoSummary} disabled={!newNoSum.trim()}>加入</button>
    </div>
    <p class="hint">API key、token、私鑰、password=、通過檢查的信用卡號會在列表、搜尋與總結裡遮蔽。遮蔽靠規則比對，抓不到每一種敏感內容；資料庫裡仍存原文，只在這台電腦。</p>
  </section>

  <section>
    <h2>每日總結</h2>
    <div class="fields">
      <label class="check"><input type="checkbox" bind:checked={s.summary_auto} /> 每天自動產生</label>
      <label>時間 <input type="time" bind:value={s.summary_time} /></label>
      <label>模型服務
        <select bind:value={s.llm_provider}>
          {#each PROVIDERS as p (p.id)}<option value={p.id}>{p.name}</option>{/each}
        </select>
      </label>
      <label>服務網址 <input placeholder={prov.url} bind:value={s.llm_base_url} /></label>
      <label>模型名稱 <input placeholder={prov.model} bind:value={s.summary_model} /></label>
      {#if s.llm_provider !== "ollama"}
        <label class="wide">API key
          <span class="row">
            <input type="password" autocomplete="off" placeholder={hasKey ? "已存在鑰匙圈（要換再填）" : "沒有 key 的服務可以空白"} bind:value={keyInput} />
            <button type="button" class="btn" disabled={!keyInput.trim()} onclick={() => saveKey()}>存進鑰匙圈</button>
            {#if hasKey}<button type="button" class="btn" onclick={() => saveKey(true)}>刪除</button>{/if}
          </span>
        </label>
      {/if}
      <label>看圖模型 <input placeholder="空白：不描述圖片" bind:value={s.vision_model} /></label>
      <label>日報資料夾 <input placeholder="~/Documents/pastes-daily" bind:value={s.summary_out_dir} /></label>
      <label>python3 路徑 <input placeholder="自動尋找" bind:value={s.python_path} /></label>
      <label>總結的做法
        <select bind:value={s.summary_strategy}>
          <option value="auto">自動（建議）</option>
          <option value="direct">直接總結</option>
          <option value="cluster">先分群再總結</option>
        </select>
      </label>
    </div>
    <div class="row">
      <button type="button" class="btn" disabled={testing} onclick={testLlm}>{testing ? "測試中…" : "測試連線"}</button>
      {#if testMsg}<span class={testOk ? "ok" : "bad"} role="status">{testMsg}</span>{/if}
      {#if keyMsg}<span class="hint" role="status">{keyMsg}</span>{/if}
    </div>
    {#if !isLocal}
      <p class="hint warn">這個網址是<strong>雲端服務</strong>：剪貼簿內容會送出這台電腦。</p>
    {/if}
    <label class="check"><input type="checkbox" bind:checked={s.llm_allow_cloud} /> 允許把剪貼簿內容送到雲端模型</label>
    {#if s.llm_allow_cloud}
      <p class="hint warn">送出前會遮蔽密碼、API key 等敏感字串，但遮蔽靠規則比對，抓不到每一種敏感內容。「不寫進日報的 App」的內容不會送。</p>
    {/if}
    <p class="hint">本機與內網的網址（localhost、192.168.*、10.*、*.local 等）不受這個開關限制。API key 存在 macOS 鑰匙圈，不放進資料庫、日報或匯出檔。</p>
    <p class="hint">「自動」先直接總結；日報裡帶來源編號的要點不到八成時，改用「先分群再總結」重寫一次（多花一次模型時間），每一點都能點回原始片段。</p>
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
    <h3>匯出</h3>
    <p class="hint">匯出到 ~/Documents/pastes-export/。圖片不複製，只寫原圖的路徑。某一天的匯出在「時間軸」頁。</p>
    <div class="row wrap">
      <button type="button" class="btn" onclick={() => exportAll("md")}>匯出全部 Markdown</button>
      <button type="button" class="btn" onclick={() => exportAll("json")}>匯出全部 JSON</button>
      <label class="check"><input type="checkbox" bind:checked={exportSecrets} /> 含敏感字串原文</label>
    </div>
    {#if exportMsg}<p role="status" class="ok">{exportMsg}</p>{/if}
    <h3>匯入舊版 pastes</h3>
    <p class="hint">讀取 YYYYMMDD/HHMMSS 格式的資料夾（舊版 pastes 與每晚總結腳本的封存）。重複匯入不會產生重複資料。匯入的舊資料不受保留天數限制。</p>
    <div class="row">
      <label class="sr-only" for="imp">要匯入的資料夾</label>
      <input id="imp" bind:value={importPath} />
      <button type="button" class="btn" disabled={importing} onclick={runImport}>{importing ? "匯入中…" : "匯入"}</button>
    </div>
    {#if onOnboarding}
      <h3>首次啟動引導</h3>
      <button type="button" class="btn" onclick={onOnboarding}>再走一次引導</button>
    {/if}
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
  .lbl { min-width: 9em; font-size: 13px; }
  label { display: flex; flex-direction: column; gap: 4px; font-size: 13px; color: var(--fg-2); }
  label.check { flex-direction: row; align-items: center; }
  input, select { font: inherit; font-size: 13px; padding: 6px 8px; border-radius: 8px; border: 1px solid var(--border-strong); background: var(--bg); color: var(--fg); min-height: 32px; }
  input[type="checkbox"] { min-height: auto; width: 16px; height: 16px; }
  .keycap { font-family: var(--mono); font-size: 15px; min-width: 120px; }
  .keycap.rec { border-color: var(--accent); color: var(--accent-text); }
  .chips { list-style: none; margin: 0; padding: 0; display: flex; flex-wrap: wrap; gap: 6px; }
  .chips li { display: inline-flex; align-items: center; gap: 6px; border: 1px solid var(--border-strong); border-radius: 999px; padding: 3px 4px 3px 12px; font-size: 12px; }
  .chips li.none { border-style: dashed; color: var(--fg-3); padding-right: 12px; }
  .chips button { border: 0; background: var(--bg-muted); border-radius: 999px; width: 24px; height: 24px; }
  .savebar { position: sticky; bottom: 0; z-index: 2; background: var(--bg); padding: 12px 0; display: flex; gap: 8px; align-items: center; border-top: 1px solid var(--border); box-shadow: 0 -8px 12px -10px rgba(0, 0, 0, 0.25); }
  .ok { color: #15803d; font-size: 13px; }
  label.wide { grid-column: 1 / -1; }
  .hint.warn { color: var(--danger); }
  .bad { color: var(--danger); font-size: 13px; }
  .note { border: 1px solid var(--border); background: var(--bg-soft); border-radius: 8px; padding: 10px 12px; font-size: 13px; margin-bottom: 8px; }
  .note.danger { border-color: var(--danger-border); background: var(--danger-bg); color: var(--danger); }
  .mono { font-family: var(--mono); }
  @media (prefers-color-scheme: dark) { .ok { color: #86efac; } }
</style>
