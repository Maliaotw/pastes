<script lang="ts">
  // 時間軸：左邊依天列出（筆數、日報第一句），右邊是那天複製過的紀錄。可以一直往前翻，也可以直接跳到某一天。
  import { onMount, tick } from "svelte";
  import { api, fileSrc, on } from "../lib/api";
  import { dateLabel, isoDate, shiftDate } from "../lib/format";
  import { composing } from "../lib/keymap";
  import { KIND_INFO, kindLabel, type DayEntry, type DayInfo } from "../lib/types";

  let { focus = null, onSummary }: { focus?: { date: string; clip: number | null } | null; onSummary: (date: string) => void } = $props();

  let days = $state<DayInfo[]>([]);
  let selected = $state<string | null>(null);
  let entries = $state<DayEntry[]>([]);
  let loading = $state(false);
  let more = $state(true);
  let error = $state("");
  let toast = $state("");
  let jump = $state("");
  let highlight = $state<number | null>(null);
  let includeSecrets = $state(false);
  // 第四期：在時間軸直接寫備註
  let noteFor = $state<number | null>(null);
  let noteDraft = $state("");
  const PAGE = 30;

  const selInfo = $derived(days.find((d) => d.date === selected) ?? null);

  function say(m: string) {
    toast = m;
    setTimeout(() => (toast = ""), 2600);
  }

  async function loadDays(reset: boolean, before?: string) {
    loading = true;
    error = "";
    try {
      const got = await api.days(before ?? (reset ? undefined : days[days.length - 1]?.date), PAGE);
      days = reset ? got : [...days, ...got.filter((g) => !days.some((d) => d.date === g.date))];
      more = got.length === PAGE;
    } catch (e) {
      error = String(e);
    } finally {
      loading = false;
    }
  }

  async function select(date: string, clip: number | null = null) {
    selected = date;
    highlight = clip;
    try {
      entries = await api.dayClips(date);
    } catch (e) {
      error = String(e);
      entries = [];
    }
    if (clip !== null) {
      await tick();
      document.getElementById(`tl-${clip}`)?.scrollIntoView({ block: "center" });
      (document.getElementById(`tl-${clip}`) as HTMLElement | null)?.focus();
    }
  }

  async function startNote(e: DayEntry) {
    noteFor = e.clip.id;
    noteDraft = e.clip.note ?? "";
    await tick();
    (document.getElementById(`tl-note-${e.clip.id}`) as HTMLTextAreaElement | null)?.focus();
  }

  async function saveNote(e: DayEntry) {
    const text = noteDraft.trim();
    try {
      await api.setNote(e.clip.id, text);
      e.clip.note = text || null;
      noteFor = null;
      say(text ? "已存備註，會列進日報的重點片段" : "已刪掉備註");
    } catch (err) {
      say(String(err));
    }
  }

  function onNoteKey(ev: KeyboardEvent, e: DayEntry) {
    if (composing(ev)) return;
    if (ev.key === "Escape") {
      ev.preventDefault();
      noteFor = null;
    } else if (ev.key === "Enter" && !ev.shiftKey) {
      ev.preventDefault();
      void saveNote(e);
    }
  }

  /** 跳到某一天：載入那天（含）以前的日子，有紀錄就選它，沒有就選最近的前一天。 */
  async function jumpTo(date: string, clip: number | null = null) {
    if (!date) return;
    await loadDays(true, shiftDate(date, 1));
    const hit = days.find((d) => d.date <= date);
    if (!hit) {
      // 那天以前什麼都沒有：回到最近的日子，不要留一個空清單
      await loadDays(true);
      say(`${date} 以前沒有紀錄，回到最近的日子`);
      if (days[0]) await select(days[0].date);
      return;
    }
    if (hit.date !== date) say(`${date} 沒有紀錄，改看 ${hit.date}`);
    await select(hit.date, hit.date === date ? clip : null);
    if (clip !== null && hit.date === date && !entries.some((e) => e.clip.id === clip)) {
      say(`這一筆在 ${date} 的複製紀錄已經被清掉，只剩內容本身`);
    }
  }

  async function exportDay(format: "md" | "json") {
    if (!selected) return;
    try {
      const r = await api.exportData(selected, format, includeSecrets);
      say(`已匯出 ${r.count} 筆到 ${r.path}`);
    } catch (e) {
      say(String(e));
    }
  }

  async function copy(e: DayEntry) {
    await api.paste(e.clip.id, "copy");
    say("已複製");
  }

  async function togglePin(e: DayEntry) {
    await api.setPinned(e.clip.id, !e.clip.pinned);
    say(e.clip.pinned ? "已取消釘選" : "已釘選");
    if (selected) entries = await api.dayClips(selected);
  }

  async function pinScreen(e: DayEntry) {
    try {
      await api.pinImage(e.clip.id);
    } catch (err) {
      say(String(err));
    }
  }

  function hhmm(ms: number): string {
    const d = new Date(ms);
    return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
  }

  function title(e: DayEntry): string {
    const c = e.clip;
    if (c.kind === "image") return `${kindLabel(c)} ${c.image?.width ?? ""} × ${c.image?.height ?? ""}${c.ocr ? `：${c.ocr.split("\n")[0]}` : ""}`;
    return c.title || "（空白）";
  }

  function onDayKey(e: KeyboardEvent, i: number) {
    const t = e.key === "ArrowDown" ? i + 1 : e.key === "ArrowUp" ? i - 1 : -1;
    if (t < 0 || t >= days.length) return;
    e.preventDefault();
    void select(days[t].date);
    (document.getElementById(`day-${days[t].date}`) as HTMLElement | null)?.focus();
  }

  $effect(() => {
    const f = focus;
    if (f) void jumpTo(f.date, f.clip);
  });

  onMount(() => {
    if (!focus) {
      void loadDays(true).then(() => {
        if (days.length) void select(days[0].date);
      });
    }
    const off = on("clips-changed", () => {
      if (selected) void api.dayClips(selected).then((r) => (entries = r));
    });
    return () => void off.then((f) => f());
  });
</script>

<div class="head">
  <h1>時間軸</h1>
  <div class="jump">
    <label for="jump">跳到</label>
    <input id="jump" type="date" max={isoDate(new Date())} bind:value={jump} onchange={() => jumpTo(jump)} />
    <button type="button" class="btn" onclick={() => { jump = ""; void loadDays(true).then(() => { if (days.length) void select(days[0].date); }); }}>回到今天</button>
  </div>
</div>
{#if error}<div class="note danger" role="alert">{error}</div>{/if}

<div class="cols">
  <div class="days" role="listbox" aria-label="有紀錄的日子">
    {#each days as d, i (d.date)}
      <div
        id={`day-${d.date}`}
        class={["day", { on: d.date === selected }]}
        role="option"
        tabindex={d.date === selected || (!selected && i === 0) ? 0 : -1}
        aria-selected={d.date === selected}
        onclick={() => select(d.date)}
        onkeydown={(e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); void select(d.date); } else onDayKey(e, i); }}
      >
        <span class="dl">{dateLabel(d.date)}<span class="dc">{d.count} 筆</span></span>
        <span class="hl">{d.headline ?? (d.summary_status === "error" ? "總結失敗" : d.summary_status ? "沒有總結內容" : "還沒有總結")}</span>
      </div>
    {:else}
      {#if !loading}<p class="hint pad">還沒有紀錄。複製任何東西，它就會出現在這裡。</p>{/if}
    {/each}
    {#if more && days.length}
      <button type="button" class="btn more" disabled={loading} onclick={() => loadDays(false)}>{loading ? "載入中…" : "載入更早"}</button>
    {/if}
  </div>

  <section class="entries" aria-label={selected ? `${dateLabel(selected)}的紀錄` : "紀錄"}>
    {#if selected && selInfo}
      <div class="ehead">
        <div>
          <h2>{dateLabel(selected)}</h2>
          <p class="hint">{selInfo.count} 筆、複製 {selInfo.copies} 次{selInfo.headline ? ` · ${selInfo.headline}` : ""}</p>
        </div>
        <div class="tools">
          <button type="button" class="btn" onclick={() => onSummary(selected!)}>看這天的總結</button>
          <button type="button" class="btn" onclick={() => exportDay("md")}>匯出 Markdown</button>
          <button type="button" class="btn" onclick={() => exportDay("json")}>匯出 JSON</button>
          <label class="check"><input type="checkbox" bind:checked={includeSecrets} /> 匯出含敏感字串原文</label>
        </div>
      </div>
      <ul class="list">
        {#each entries as e (e.clip.id)}
          <li id={`tl-${e.clip.id}`} class={{ hit: highlight === e.clip.id }} tabindex="-1">
            <span class="time">{hhmm(e.at)}</span>
            {#if e.clip.kind === "image" && e.clip.image}
              <img class="thumb" src={fileSrc(e.clip.image.thumb)} alt="" />
            {:else}
              <span class={`badge ${e.clip.kind}`} aria-hidden="true">{e.clip.redacted ? "密" : KIND_INFO[e.clip.kind].badge}</span>
            {/if}
            <span class="txt">
              <span class={["t", { mono: e.clip.kind === "code" }]}>{title(e)}</span>
              {#if noteFor === e.clip.id}
                <textarea id={`tl-note-${e.clip.id}`} class="note-in" rows="2" bind:value={noteDraft} onkeydown={(ev) => onNoteKey(ev, e)}
                  aria-label={`備註：${title(e)}`} placeholder="↵ 存、⇧↵ 換行、Esc 取消；清空再存＝刪掉"></textarea>
              {:else if e.clip.note}
                <span class="nt">✎ {e.clip.note}</span>
              {/if}
              <span class="m">{kindLabel(e.clip)} · {e.clip.source_app ?? "未知來源"}{e.times > 1 ? ` · 這天 ${e.times} 次` : ""}{e.clip.pinned ? ` · 釘選${e.clip.pin_group_name ? `：${e.clip.pin_group_name}` : ""}` : ""}</span>
            </span>
            <span class="acts">
              <button type="button" class="btn sm" onclick={() => copy(e)} aria-label={`複製：${title(e)}`}>複製</button>
              <button type="button" class="btn sm" onclick={() => togglePin(e)} aria-label={`${e.clip.pinned ? "取消釘選" : "釘選"}：${title(e)}`}>{e.clip.pinned ? "取消釘選" : "釘選"}</button>
              <button type="button" class="btn sm" onclick={() => pinScreen(e)} aria-label={`釘到螢幕：${title(e)}`}>釘到螢幕</button>
              {#if noteFor === e.clip.id}
                <button type="button" class="btn sm primary" onclick={() => saveNote(e)}>存備註</button>
              {:else}
                <button type="button" class="btn sm" onclick={() => startNote(e)} aria-label={`${e.clip.note ? "改備註" : "寫備註"}：${title(e)}`}>{e.clip.note ? "改備註" : "備註"}</button>
              {/if}
            </span>
          </li>
        {:else}
          <li class="hint">這天的紀錄都已刪除或超過保留天數。</li>
        {/each}
      </ul>
    {:else if days.length}
      <p class="hint">選左邊的一天。</p>
    {/if}
  </section>
</div>
{#if toast}<div class="toast" role="status">{toast}</div>{/if}

<style>
  .head { display: flex; justify-content: space-between; align-items: center; gap: 12px; margin-bottom: 14px; flex-wrap: wrap; }
  h1 { margin: 0; font-size: 20px; }
  h2 { margin: 0; font-size: 16px; }
  .jump { display: flex; align-items: center; gap: 8px; font-size: 13px; }
  input[type="date"] { font: inherit; font-size: 13px; padding: 5px 8px; border-radius: 8px; border: 1px solid var(--border-strong); background: var(--bg); color: var(--fg); }
  .cols { display: flex; gap: 18px; align-items: flex-start; }
  .days { width: 250px; flex: none; display: flex; flex-direction: column; gap: 2px; position: sticky; top: 0; max-height: calc(100vh - 110px); overflow-y: auto; padding-right: 4px; }
  .day { border-radius: 8px; padding: 8px 10px; display: flex; flex-direction: column; gap: 3px; cursor: default; border: 1px solid transparent; }
  .day:hover { background: var(--bg-muted); }
  .day.on { background: var(--accent-soft); border-color: var(--accent); }
  .day:focus-visible { outline: 2px solid var(--focus); outline-offset: 1px; }
  .dl { font-size: 13px; font-weight: 600; display: flex; justify-content: space-between; gap: 6px; }
  .dc { font-weight: 400; color: var(--fg-3); font-size: 12px; }
  .day.on .dl, .day.on .dc { color: var(--accent-text); }
  .hl { font-size: 12px; color: var(--fg-3); line-height: 1.4; display: -webkit-box; -webkit-line-clamp: 2; line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden; }
  .more { margin-top: 6px; }
  .entries { flex: 1; min-width: 0; }
  .ehead { display: flex; justify-content: space-between; align-items: flex-start; gap: 12px; flex-wrap: wrap; padding-bottom: 10px; border-bottom: 1px solid var(--border); }
  .tools { display: flex; gap: 6px; flex-wrap: wrap; align-items: center; }
  .check { display: flex; align-items: center; gap: 4px; font-size: 12px; color: var(--fg-2); }
  .list { list-style: none; margin: 0; padding: 6px 0; display: flex; flex-direction: column; gap: 2px; }
  .list li { display: flex; align-items: center; gap: 10px; padding: 6px 8px; border-radius: 8px; min-height: 44px; }
  .list li:hover, .list li:focus-within { background: var(--bg-muted); }
  .list li.hit { box-shadow: inset 0 0 0 2px var(--accent); background: var(--accent-soft); }
  .time { font-family: var(--mono); font-size: 12px; color: var(--fg-3); width: 40px; flex: none; }
  .thumb { width: 26px; height: 26px; object-fit: cover; border-radius: 6px; flex: none; }
  .txt { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 2px; }
  .t { font-size: 13px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .m { font-size: 12px; color: var(--fg-3); }
  .mono { font-family: var(--mono); }
  .acts { display: flex; gap: 4px; opacity: 0; }
  .list li:hover .acts, .list li:focus-within .acts { opacity: 1; }
  .btn.sm { min-height: 26px; padding: 2px 8px; font-size: 12px; }
  .hint { margin: 4px 0 0; font-size: 12px; color: var(--fg-3); line-height: 1.5; }
  .pad { padding: 8px; }
  .nt { font-size: 12px; color: var(--accent-text); white-space: pre-wrap; }
  .note-in { font: inherit; font-size: 13px; border: 1px solid var(--accent); border-radius: 8px; padding: 4px 8px; background: var(--bg); color: var(--fg); resize: vertical; margin: 2px 0; }
  .note.danger { border: 1px solid var(--danger-border); background: var(--danger-bg); color: var(--danger); border-radius: 8px; padding: 10px 12px; font-size: 13px; margin-bottom: 8px; }
  .toast { position: fixed; left: 50%; bottom: 24px; transform: translateX(-50%); background: #111827; color: #fff; padding: 9px 16px; border-radius: 10px; font-size: 13px; max-width: 80%; text-align: center; box-shadow: 0 8px 24px rgba(0, 0, 0, 0.25); z-index: 20; }
  @media (prefers-reduced-motion: no-preference) { .acts { transition: opacity 0.1s; } }
</style>
