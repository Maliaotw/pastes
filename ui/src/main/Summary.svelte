<script lang="ts">
  import { onMount } from "svelte";
  import { api, on, inTauri, fileSrc } from "../lib/api";
  import { citationRate, renderMarkdown } from "../lib/markdown";
  import { clockTime, dateLabel, isoDate, shiftDate, relTime } from "../lib/format";
  import { KIND_INFO, kindLabel, type Clip, type SummaryInfo } from "../lib/types";

  // 時間軸點「看這天的總結」會帶日期進來
  let { initialDate = null, onShowDay }: { initialDate?: string | null; onShowDay?: (date: string, clip?: number) => void } = $props();
  let date = $state(isoDate(new Date()));
  $effect(() => {
    if (initialDate) date = initialDate;
  });
  let info = $state<SummaryInfo | null>(null);
  let error = $state("");
  let running = $state(false);
  let runMsg = $state("");
  let sources = $state<Clip[]>([]);
  let sourceIds = $state<number[]>([]);
  let missing = $state(0);
  let toast = $state("");

  // 第四期：日報分成模型總結、我的筆記、重點片段
  let editingModel = $state(false);
  let modelDraft = $state("");
  let askOverwrite = $state(false);
  let notesText = $state("");
  let notesState = $state<"" | "saving" | "saved" | "error">("");
  let notesErr = $state("");
  let notesTimer: ReturnType<typeof setTimeout> | null = null;
  let notesDate = "";
  // 上次從檔案讀到的筆記；存檔時檔案裡的跟它不一樣，就是在別處（例如 Obsidian）改過
  let notesBase: string | null = null;
  let conflict = $state(false);

  const today = $derived(isoDate(new Date()));
  const note = $derived(info?.note ?? null);
  const modelMd = $derived(note?.model ? `${note.header}\n\n${note.model}` : "");
  const html = $derived(modelMd ? renderMarkdown(modelMd) : "");
  const markedHtml = $derived(note?.marked ? renderMarkdown(note.marked) : "");
  const rate = $derived(note?.model ? citationRate(note.model) : { cited: 0, total: 0 });
  const max = $derived(Math.max(1, ...(info?.hourly ?? [0])));
  const busiest = $derived(info ? info.hourly.indexOf(Math.max(...info.hourly)) : -1);
  const failed = $derived(info?.row?.status === "error" && !info?.markdown);
  const runOllama = $derived(/ollama|11434|連不到/i.test(runMsg));
  const ollamaDown = $derived(failed && /ollama|11434|連不到/i.test(info?.row?.message ?? ""));

  async function load(keepNotes = false) {
    error = "";
    sources = [];
    sourceIds = [];
    try {
      const got = await api.summaryGet(date);
      if (got.date !== date) return;
      info = got;
      running = info.running;
      // 正在打字時不要用檔案內容蓋掉文字框
      if (!keepNotes || (!notesTimer && !conflict && notesText === (notesBase ?? ""))) {
        notesText = info.note?.notes ?? "";
        notesDate = date;
        conflict = false;
      }
      if (!notesTimer && !conflict) notesBase = info.note?.notes ?? "";
    } catch (e) {
      error = String(e);
      info = null;
    }
  }

  $effect(() => {
    const d = date;
    void flushNotes();
    editingModel = false;
    askOverwrite = false;
    notesState = "";
    void d;
    void load();
  });

  async function saveNotes(d: string, text: string, force = false) {
    notesState = "saving";
    try {
      const saved = await api.saveDayNotes(d, text, d === notesDate ? notesBase : null, force);
      if (d === date && info) info.note = saved;
      if (d === notesDate) notesBase = saved.notes;
      notesState = "saved";
      notesErr = "";
      conflict = false;
    } catch (e) {
      const msg = String(e);
      if (msg.startsWith("conflict:")) {
        conflict = true;
        notesState = "";
      } else {
        notesState = "error";
        notesErr = msg;
      }
    }
  }

  /** 檔案在別處改過：用檔案的版本（丟掉這邊沒存的字）。 */
  async function takeFile() {
    conflict = false;
    notesBase = null;
    const got = await api.summaryGet(date);
    info = got;
    notesText = got.note?.notes ?? "";
    notesBase = notesText;
  }

  function onNotesInput() {
    notesState = "";
    if (notesTimer) clearTimeout(notesTimer);
    const d = notesDate || date;
    notesTimer = setTimeout(() => {
      notesTimer = null;
      void saveNotes(d, notesText);
    }, 1000);
  }

  /** 換日期或關掉前，把還沒存的筆記先存起來。 */
  async function flushNotes() {
    if (!notesTimer) return;
    clearTimeout(notesTimer);
    notesTimer = null;
    await saveNotes(notesDate, notesText);
  }

  function startEdit() {
    modelDraft = note?.model ?? "";
    editingModel = true;
  }

  async function saveModel() {
    try {
      const saved = await api.saveDayModel(date, modelDraft);
      if (info) info.note = saved;
      editingModel = false;
      await load(true);
    } catch (e) {
      runMsg = String(e);
    }
  }

  async function regen(overwrite = false) {
    runMsg = "";
    if (note?.model_edited && !overwrite) {
      askOverwrite = true;
      return;
    }
    askOverwrite = false;
    await flushNotes();
    try {
      running = true;
      await api.summaryRun(date, overwrite);
      if (!inTauri) setTimeout(() => { running = false; }, 1200);
    } catch (e) {
      running = false;
      runMsg = String(e);
    }
  }

  async function showSources(ids: number[]) {
    sourceIds = ids;
    const got = await Promise.all(ids.map((id) => api.getClip(id).catch(() => null)));
    sources = got.filter((c): c is Clip => c !== null);
    missing = ids.length - sources.length;
  }

  function onBodyClick(e: MouseEvent) {
    const btn = (e.target as HTMLElement).closest("button.cite") as HTMLButtonElement | null;
    if (!btn) return;
    const ids = (btn.dataset.ids ?? "").split(",").map(Number).filter(Boolean);
    document.querySelectorAll("button.cite[aria-pressed]").forEach((b) => b.removeAttribute("aria-pressed"));
    btn.setAttribute("aria-pressed", "true");
    void showSources(ids);
  }

  async function copyMd() {
    const text = note?.plain ?? info?.markdown;
    if (!text) return;
    await navigator.clipboard.writeText(text);
    toast = "已複製這天的 Markdown 日報";
    setTimeout(() => (toast = ""), 2000);
  }

  function onKey(e: KeyboardEvent) {
    const t = e.target as HTMLElement;
    if (t && /INPUT|TEXTAREA|SELECT/.test(t.tagName)) return;
    if (e.key === "ArrowLeft") date = shiftDate(date, -1);
    else if (e.key === "ArrowRight" && date < today) date = shiftDate(date, 1);
  }

  onMount(() => {
    const off = on<{ date: string; status: string; message: string | null }>("summary-status", (ev) => {
      if (ev.date !== date) return;
      running = ev.status === "running";
      if (!running) void load(true);
      if (ev.status === "error") runMsg = ev.message ?? "產生失敗";
      // 在 Obsidian 改了模型那一段、畫面還不知道：照樣先問要不要蓋掉
      if (ev.status === "edited") askOverwrite = true;
    });
    // 改了某一筆的備註：重點片段可能變了
    const off2 = on("daynote-changed", () => void load(true));
    const flush = () => void flushNotes();
    // 回到這個視窗時重讀檔案：可能剛在 Obsidian 改過（正在打字、還沒存的不蓋掉）
    const onFocus = () => { if (!notesTimer && !editingModel) void load(true); };
    window.addEventListener("focus", onFocus);
    window.addEventListener("keydown", onKey);
    window.addEventListener("beforeunload", flush);
    document.addEventListener("visibilitychange", flush);
    return () => {
      void flushNotes();
      off.then((f) => f());
      off2.then((f) => f());
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("beforeunload", flush);
      window.removeEventListener("focus", onFocus);
      document.removeEventListener("visibilitychange", flush);
    };
  });
</script>

<div class="head">
  <div class="nav">
    <button type="button" class="btn icon" aria-label="前一天（←）" onclick={() => (date = shiftDate(date, -1))}>‹</button>
    <h1>{dateLabel(date)}</h1>
    <button type="button" class="btn icon" aria-label="後一天（→）" disabled={date >= today} onclick={() => (date = shiftDate(date, 1))}>›</button>
  </div>
  <div class="tools">
    <button type="button" class="btn" disabled={!note} onclick={copyMd}>複製 Markdown</button>
    {#if note}<button type="button" class="btn" onclick={() => api.revealInFinder(info!.path)}>在 Finder 顯示</button>{/if}
    <button type="button" class="btn primary" disabled={running || editingModel || (!info?.clip_count && !note?.notes)} onclick={() => regen()}>{note?.model ? "重新產生" : "現在產生"}</button>
  </div>
</div>

{#if info}
  <p class="meta">
    {info.clip_count} 筆紀錄
    {#if info.row?.created_at && note?.model} · {info.row.model ?? info.model} 於 {clockTime(info.row.created_at)} 產生{/if}
    {#if note?.model_edited} · 模型總結你改過{/if}
    {#if note?.model && rate.total} · <span title="「今天做了什麼」與「重要片段」裡帶來源編號的要點；目標八成以上">{rate.cited}/{rate.total} 點有來源編號</span>{/if}
    · 日報檔案：<span class="mono">{info.path}</span>
    {#if onShowDay && info.clip_count} · <button type="button" class="linkish" onclick={() => onShowDay!(date)}>在時間軸看這天的 {info.clip_count} 筆</button>{/if}
  </p>
{/if}

{#if error}
  <div class="box danger" role="alert"><strong>讀取失敗</strong><span>{error}</span></div>
{:else if running}
  <div class="box info" role="status">正在用 {info?.model ?? "本機模型"} 整理 {info?.clip_count ?? ""} 筆紀錄。7B 模型通常要一到幾分鐘，可以先關掉這個視窗。</div>
{/if}

{#if askOverwrite}
  <div class="box warn" role="alertdialog" aria-labelledby="ow-t">
    <strong id="ow-t">你改過模型總結那一段</strong>
    <span>重新產生會蓋掉你對模型段落的修改。「我的筆記」和「重點片段」不受影響。</span>
    <div class="row">
      <button type="button" class="btn danger" onclick={() => regen(true)}>蓋掉並重新產生</button>
      <button type="button" class="btn" onclick={() => (askOverwrite = false)}>取消</button>
    </div>
  </div>
{/if}

{#if runMsg && !running}
  <div class="box danger" role="alert">
    <strong>{runOllama ? "連不到 Ollama（localhost:11434）" : "總結沒有產生"}</strong>
    <span class="pre">{runMsg}</span>
    {#if runOllama}
      <span>紀錄都還在，只是還沒總結。打開 Ollama，或在終端機執行 <code>ollama serve</code>，再按「重新產生」。</span>
    {/if}
  </div>
{:else if failed && !running}
  <div class="box danger" role="alert">
    <strong>{ollamaDown ? "連不到 Ollama（localhost:11434）" : "上次產生失敗"}</strong>
    <span class="pre">{info?.row?.message}</span>
    {#if ollamaDown}<span>打開 Ollama，或在終端機執行 <code>ollama serve</code>，再按「現在產生」。</span>{/if}
  </div>
{/if}

{#if info}
  <div class="grid">
    <div class="main-col">
      {#if running}
        <!-- 產生中：上面已經有提示；筆記照樣可以寫 -->
      {:else if editingModel}
        <section class="block" aria-label="編輯模型總結">
          <textarea class="model-edit" bind:value={modelDraft} aria-label="模型總結（Markdown）" spellcheck="false"></textarea>
          <div class="row">
            <button type="button" class="btn primary" onclick={saveModel}>儲存</button>
            <button type="button" class="btn" onclick={() => (editingModel = false)}>取消</button>
            <span class="hint">改過之後，重新產生會先問你。</span>
          </div>
        </section>
      {:else if note?.model}
        <div class="model-wrap">
          <button type="button" class="btn small edit" onclick={startEdit} title="改模型寫的這一段；改過之後重新產生會先問你">編輯</button>
          <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
          <article class="md" onclick={onBodyClick}>{@html html}</article>
        </div>
      {:else if info.clip_count === 0}
        <div class="box">這天沒有紀錄，所以沒有總結。{date === today ? "還是可以在下面寫筆記。" : ""}</div>
      {:else if !failed}
        <div class="box">
          {#if date === today}
            {info.auto ? `今天的總結會在 ${info.time} 自動產生。` : "自動產生已關閉。"}也可以按「現在產生」。
          {:else}
            這天還沒有總結。按「現在產生」用 {info.model} 整理 {info.clip_count} 筆紀錄。
          {/if}
        </div>
      {/if}

      <section class="block" aria-labelledby="notes-h">
        <div class="block-title">
          <h2 id="notes-h">我的筆記</h2>
          <span class="save-state" role="status">
            {#if notesState === "saving"}儲存中…{:else if notesState === "saved"}已儲存{:else if notesState === "error"}<span class="bad">沒存到：{notesErr}</span>{/if}
          </span>
        </div>
        {#if conflict}
          <div class="box warn" role="alertdialog" aria-labelledby="cf-t">
            <strong id="cf-t">日報檔的「我的筆記」在別處改過了（例如 Obsidian）</strong>
            <span>這邊打的字還沒存。要用哪一份？</span>
            <div class="row">
              <button type="button" class="btn" onclick={takeFile}>用檔案裡的（丟掉這邊的）</button>
              <button type="button" class="btn danger" onclick={() => saveNotes(notesDate || date, notesText, true)}>用這邊的蓋掉檔案</button>
            </div>
          </div>
        {/if}
        <textarea class="notes" bind:value={notesText} oninput={onNotesInput} onblur={() => void flushNotes()}
          placeholder="直接寫：今天的結論、想法、明天要做的…（停手 1 秒自動存，重新產生總結也不會動到）"
          aria-label="我的筆記"></textarea>
      </section>

      {#if note?.marked}
        <section class="block" aria-labelledby="marked-h">
          <h2 id="marked-h">重點片段（我加了備註的）</h2>
          <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
          <article class="md" onclick={onBodyClick}>{@html markedHtml}</article>
        </section>
      {/if}
      {#if note?.extra}
        <p class="hint">檔案裡還有你在別處加的內容，App 不顯示但會原樣保留。</p>
      {/if}
    </div>
    {#if note?.model || info.clip_count}
      <aside aria-label="來源與時間分布">
        <section class="side">
          <h2>{sourceIds.length ? `這一點根據的 ${sourceIds.length} 筆` : "來源片段"}</h2>
          {#if !sourceIds.length}
            <p class="hint">點左邊任一點後面的「n 筆」，這裡會列出它根據的原始片段。</p>
          {/if}
          {#each sources as s (s.id)}
            <div class="src">
              {#if s.kind === "image" && s.image}
                <img class="sthumb" src={fileSrc(s.image.thumb)} alt="" />
              {:else}
                <span class={`badge ${s.kind}`} aria-hidden="true">{KIND_INFO[s.kind].badge}</span>
              {/if}
              <span class="st">{s.kind === "image" ? `${kindLabel(s)} ${s.image?.width ?? ""}×${s.image?.height ?? ""}${s.ocr ? `：${s.ocr.split("\n")[0]}` : ""}` : s.title}{#if s.note}<span class="snote"> ✎ {s.note.split("\n")[0]}</span>{/if}</span>
              <span class="sm">{relTime(s.last_seen)}</span>
            </div>
          {/each}
          {#if missing > 0}<p class="hint">{missing} 筆已刪除或超過保留天數。</p>{/if}
        </section>
        <section class="side">
          <h2>每小時複製量</h2>
          <div class="bars" role="img" aria-label={busiest >= 0 && info.hourly[busiest] > 0 ? `每小時複製量，${busiest} 點最多，${info.hourly[busiest]} 次` : "這天沒有複製紀錄"}>
            {#each info.hourly as n, h}
              <div class="bar-col">
                <div class={["bar", { peak: h === busiest && n > 0 }]} style={`height:${Math.max(2, Math.round((n / max) * 70))}px`}></div>
                <span class="hl">{h % 3 === 0 ? h : ""}</span>
              </div>
            {/each}
          </div>
        </section>
      </aside>
    {/if}
  </div>
{/if}

{#if toast}<div class="toast" role="status">{toast}</div>{/if}

<style>
  .head { display: flex; justify-content: space-between; align-items: center; gap: 12px; flex-wrap: wrap; }
  .nav { display: flex; gap: 8px; align-items: center; }
  h1 { margin: 0; font-size: 20px; min-width: 200px; text-align: center; }
  .btn.icon { width: 36px; height: 36px; padding: 0; font-size: 16px; }
  .tools { display: flex; gap: 8px; flex-wrap: wrap; }
  .meta { margin: 10px 0 16px; font-size: 12px; color: var(--fg-3); }
  .mono { font-family: var(--mono); }
  .box { border: 1px solid var(--border); border-radius: 10px; padding: 14px; font-size: 14px; color: var(--fg-2); display: flex; flex-direction: column; gap: 6px; margin-bottom: 14px; }
  .box.info { border-color: var(--accent); background: var(--accent-soft); color: var(--accent-text); }
  .box.danger { border-color: var(--danger-border); background: var(--danger-bg); color: var(--danger); }
  .box.danger span { color: var(--fg-2); }
  .pre { white-space: pre-wrap; font-family: var(--mono); font-size: 12px; }
  .grid { display: flex; gap: 24px; flex-wrap: wrap; }
  .main-col { flex: 999 1 380px; min-width: 0; display: flex; flex-direction: column; gap: 14px; }
  .md { min-width: 0; line-height: 1.7; font-size: 14px; }
  .block { display: flex; flex-direction: column; gap: 8px; }
  .block h2 { font-size: 15px; margin: 0; }
  .model-wrap { position: relative; }
  .model-wrap .edit { position: absolute; top: 0; right: 0; z-index: 1; }
  .model-wrap :global(h2:first-child) { padding-right: 64px; }
  .block-title { display: flex; align-items: baseline; justify-content: space-between; gap: 8px; }
  .save-state { font-size: 12px; color: var(--fg-3); }
  .bad { color: var(--danger); }
  .btn.small { min-height: 26px; padding: 0 10px; font-size: 12px; }
  textarea.notes, textarea.model-edit { width: 100%; box-sizing: border-box; border: 1px solid var(--border); border-radius: 10px; padding: 10px 12px; font: inherit; font-size: 14px; line-height: 1.6; background: var(--bg); color: var(--fg); resize: vertical; }
  textarea.notes { min-height: 120px; }
  textarea.model-edit { min-height: 320px; font-family: var(--mono); font-size: 13px; }
  textarea:focus { outline: 2px solid var(--accent); outline-offset: 1px; }
  .row { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
  .box.warn { border-color: var(--danger-border); background: var(--bg-muted); color: var(--fg); }
  .box.warn span { color: var(--fg-2); }
  .snote { color: var(--accent-text); }
  .md :global(h2) { font-size: 18px; margin: 0 0 8px; }
  .md :global(h3) { font-size: 15px; margin: 18px 0 6px; }
  .md :global(blockquote) { margin: 0 0 8px; padding: 6px 12px; border-left: 3px solid var(--border-strong); color: var(--fg-3); font-size: 13px; }
  .md :global(ul), .md :global(ol) { margin: 0; padding-left: 20px; }
  .md :global(code) { font-family: var(--mono); font-size: 12.5px; background: var(--bg-muted); padding: 1px 5px; border-radius: 4px; }
  .md :global(pre) { background: var(--bg-muted); padding: 10px; border-radius: 8px; overflow-x: auto; }
  .md :global(button.cite) { margin-left: 6px; border: 1px solid var(--border-strong); background: var(--bg); color: var(--fg-2); border-radius: 999px; padding: 0 9px; font-size: 12px; min-height: 22px; vertical-align: 1px; }
  .md :global(button.cite[aria-pressed="true"]) { border-color: var(--accent); background: var(--accent-soft); color: var(--accent-text); }
  aside { flex: 1 1 260px; min-width: 0; display: flex; flex-direction: column; gap: 14px; }
  .side { border: 1px solid var(--border); border-radius: 10px; padding: 12px; display: flex; flex-direction: column; gap: 8px; }
  .side h2 { margin: 0; font-size: 13px; }
  .hint { margin: 0; font-size: 12px; color: var(--fg-3); }
  .src { display: flex; gap: 8px; align-items: center; }
  .st { flex: 1; min-width: 0; font-size: 12px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .sm { font-size: 11px; color: var(--fg-3); }
  .bars { display: flex; align-items: flex-end; gap: 2px; height: 90px; }
  .bar-col { flex: 1; display: flex; flex-direction: column; align-items: center; justify-content: flex-end; height: 100%; gap: 4px; }
  .bar { width: 100%; border-radius: 2px 2px 0 0; background: #93c5fd; }
  .bar.peak { background: var(--accent); }
  .hl { font-size: 10px; color: var(--fg-3); height: 12px; }
  .toast { position: fixed; left: 50%; bottom: 20px; transform: translateX(-50%); background: #111827; color: #fff; padding: 9px 16px; border-radius: 10px; font-size: 13px; }
  .linkish { border: 0; background: none; padding: 0; color: var(--accent-text); text-decoration: underline; font-size: inherit; }
  .sthumb { width: 26px; height: 26px; object-fit: cover; border-radius: 6px; flex: none; }
</style>
