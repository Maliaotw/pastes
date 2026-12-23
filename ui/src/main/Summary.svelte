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

  const today = $derived(isoDate(new Date()));
  const html = $derived(info?.markdown ? renderMarkdown(info.markdown) : "");
  const rate = $derived(info?.markdown ? citationRate(info.markdown) : { cited: 0, total: 0 });
  const max = $derived(Math.max(1, ...(info?.hourly ?? [0])));
  const busiest = $derived(info ? info.hourly.indexOf(Math.max(...info.hourly)) : -1);
  const failed = $derived(info?.row?.status === "error" && !info?.markdown);
  const runOllama = $derived(/ollama|11434|連不到/i.test(runMsg));
  const ollamaDown = $derived(failed && /ollama|11434|連不到/i.test(info?.row?.message ?? ""));

  async function load() {
    error = "";
    sources = [];
    sourceIds = [];
    try {
      info = await api.summaryGet(date);
      running = info.running;
    } catch (e) {
      error = String(e);
      info = null;
    }
  }

  $effect(() => {
    void date;
    void load();
  });

  async function regen() {
    runMsg = "";
    try {
      running = true;
      await api.summaryRun(date);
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
    if (!info?.markdown) return;
    await navigator.clipboard.writeText(info.markdown);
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
      if (!running) void load();
      if (ev.status === "error") runMsg = ev.message ?? "產生失敗";
    });
    window.addEventListener("keydown", onKey);
    return () => {
      off.then((f) => f());
      window.removeEventListener("keydown", onKey);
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
    <button type="button" class="btn" disabled={!info?.markdown} onclick={copyMd}>複製 Markdown</button>
    {#if info?.markdown}<button type="button" class="btn" onclick={() => api.revealInFinder(info!.path)}>在 Finder 顯示</button>{/if}
    <button type="button" class="btn primary" disabled={running || !info?.clip_count} onclick={regen}>{info?.markdown ? "重新產生" : "現在產生"}</button>
  </div>
</div>

{#if info}
  <p class="meta">
    {info.clip_count} 筆紀錄
    {#if info.row?.created_at && info.markdown} · {info.row.model ?? info.model} 於 {clockTime(info.row.created_at)} 產生{/if}
    {#if info.markdown && rate.total} · <span title="「今天做了什麼」與「重要片段」裡帶來源編號的要點；目標八成以上">{rate.cited}/{rate.total} 點有來源編號</span>{/if}
    · 日報檔案：<span class="mono">{info.path}</span>
    {#if onShowDay && info.clip_count} · <button type="button" class="linkish" onclick={() => onShowDay!(date)}>在時間軸看這天的 {info.clip_count} 筆</button>{/if}
  </p>
{/if}

{#if error}
  <div class="box danger" role="alert"><strong>讀取失敗</strong><span>{error}</span></div>
{:else if running}
  <div class="box info" role="status">正在用 {info?.model ?? "本機模型"} 整理 {info?.clip_count ?? ""} 筆紀錄。7B 模型通常要一到幾分鐘，可以先關掉這個視窗。</div>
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

{#if info && !running}
  {#if info.markdown}
    <div class="grid">
      <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
      <article class="md" onclick={onBodyClick}>{@html html}</article>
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
              <span class="st">{s.kind === "image" ? `${kindLabel(s)} ${s.image?.width ?? ""}×${s.image?.height ?? ""}${s.ocr ? `：${s.ocr.split("\n")[0]}` : ""}` : s.title}</span>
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
    </div>
  {:else if info.clip_count === 0}
    <div class="box">這天沒有紀錄，所以沒有總結。</div>
  {:else if !failed}
    <div class="box">
      {#if date === today}
        {info.auto ? `今天的總結會在 ${info.time} 自動產生。` : "自動產生已關閉。"}也可以按「現在產生」。
      {:else}
        這天還沒有總結。按「現在產生」用 {info.model} 整理 {info.clip_count} 筆紀錄。
      {/if}
    </div>
  {/if}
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
  .md { flex: 999 1 380px; min-width: 0; line-height: 1.7; font-size: 14px; }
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
