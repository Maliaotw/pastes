<script lang="ts">
  import { onMount, tick } from "svelte";
  import { api, on, fileSrc } from "../lib/api";
  import { keyToAction, clampIndex, type Action } from "../lib/keymap";
  import { highlight, searchTerms } from "../lib/highlight";
  import { relTime, clockTime, pauseText, bytes } from "../lib/format";
  import { FILTERS, KIND_INFO, type Clip, type Filter, type PasteMode, type Status } from "../lib/types";

  let query = $state("");
  let filter = $state<Filter>("all");
  let clips = $state<Clip[]>([]);
  let sel = $state(0);
  let status = $state<Status | null>(null);
  let toast = $state("");
  let error = $state("");
  let revealed = $state<{ id: number; text: string } | null>(null);
  let loaded = $state(false);
  let input: HTMLInputElement | undefined = $state();
  let listEl: HTMLDivElement | undefined = $state();

  let seq = 0;
  let toastTimer: ReturnType<typeof setTimeout> | undefined;

  const current = $derived(clips.length ? clips[clampIndex(sel, clips.length)] : null);
  const terms = $derived(searchTerms(query));
  const pinnedCount = $derived(clips.filter((c) => c.pinned).length);
  const filtering = $derived(query.trim() !== "" || filter !== "all");

  async function load(q: string, f: Filter, keepSel: boolean) {
    const my = ++seq;
    try {
      const res = await api.search(q, f);
      if (my !== seq) return;
      clips = res;
      sel = keepSel ? clampIndex(sel, res.length) : 0;
      error = "";
    } catch (e) {
      error = String(e);
    } finally {
      loaded = true;
    }
  }

  async function loadStatus() {
    try {
      status = await api.status();
    } catch (e) {
      error = String(e);
    }
  }

  // 搜尋字或類型一變就重查（後端很快，不需要延遲）
  $effect(() => {
    const q = query;
    const f = filter;
    void load(q, f, false);
  });

  // 選取的列保持在可視範圍
  $effect(() => {
    const c = current;
    if (!c || !listEl) return;
    const el = listEl.querySelector(`#opt-${c.id}`);
    el?.scrollIntoView({ block: "nearest" });
  });

  function say(msg: string, ms = 2200) {
    toast = msg;
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => (toast = ""), ms);
  }

  async function reset() {
    query = "";
    filter = "all";
    sel = 0;
    revealed = null;
    toast = "";
    await Promise.all([load("", "all", false), loadStatus()]);
    await tick();
    input?.focus();
  }

  async function doPaste(mode: PasteMode, slot?: number) {
    const c = current;
    if (slot === undefined && !c) return;
    try {
      const r = slot !== undefined ? await api.pasteSlot(slot, mode) : await api.paste(c!.id, mode);
      if (r.pasted) return; // 後端已收起面板並貼上
      if (mode === "copy") {
        say("已複製，面板保持開著");
        return;
      }
      // 沒有輔助使用權限：已複製，提示後自己收起
      say(r.message, 1800);
      setTimeout(() => api.hidePanel(), 1600);
    } catch (e) {
      say(String(e));
    }
  }

  async function run(a: Action) {
    switch (a.type) {
      case "move":
        sel = clampIndex(sel + a.delta, clips.length);
        revealed = null;
        break;
      case "edge":
        sel = a.to === "first" ? 0 : Math.max(0, clips.length - 1);
        revealed = null;
        break;
      case "paste":
        await doPaste(a.mode);
        break;
      case "slot":
        await doPaste("paste", a.n);
        break;
      case "filter": {
        const i = FILTERS.findIndex((f) => f.id === filter);
        filter = FILTERS[(i + a.delta + FILTERS.length) % FILTERS.length].id;
        break;
      }
      case "escape":
        if (query) query = "";
        else if (filter !== "all") filter = "all";
        else await api.hidePanel();
        break;
      case "pin":
        if (current) {
          await api.setPinned(current.id, !current.pinned);
          say(current.pinned ? "已取消釘選" : "已釘選，可以用 ⌘ 加數字直接貼上");
          await load(query, filter, true);
        }
        break;
      case "delete":
        if (current) {
          await api.deleteClip(current.id);
          say("已刪除這一筆");
          await load(query, filter, true);
        }
        break;
      case "openMain":
        await api.openMain("summary");
        break;
    }
  }

  function onKey(e: KeyboardEvent) {
    const a = keyToAction(e);
    if (!a) return;
    e.preventDefault();
    void run(a);
  }

  async function reveal(c: Clip) {
    if (revealed?.id === c.id) {
      revealed = null;
      return;
    }
    const text = await api.reveal(c.id);
    revealed = text === null ? null : { id: c.id, text };
  }

  async function resume() {
    await api.setPause(0);
    await loadStatus();
    input?.focus();
  }

  async function askPermission() {
    await api.requestAccessibility();
    say("請在系統設定的「輔助使用」打開 pastes，回來後再按一次 ↵");
  }

  function rowTitle(c: Clip): string {
    if (c.kind === "image") return c.image ? `圖片 ${c.image.width} × ${c.image.height}` : "圖片";
    return c.title || "（空白）";
  }

  function domain(url: string): string {
    try {
      return new URL(url).hostname;
    } catch {
      return "";
    }
  }

  onMount(() => {
    const offs: Promise<() => void>[] = [
      on("panel-shown", () => void reset()),
      on("clips-changed", () => void load(query, filter, true)),
      on("status-changed", () => void loadStatus()),
    ];
    void loadStatus();
    input?.focus();
    // 視窗重新取得焦點時（例如從系統設定回來）更新權限狀態
    const onFocus = () => void loadStatus();
    window.addEventListener("focus", onFocus);
    return () => {
      offs.forEach((p) => p.then((off) => off()));
      window.removeEventListener("focus", onFocus);
    };
  });
</script>

<div class="panel" role="dialog" aria-label="pastes 快速面板">
  {#if status && !status.recording}
    <div class="banner warn" role="status">
      <span>{pauseText(status.paused_until, status.paused_forever)}。這段時間複製的內容不會保存。</span>
      <button type="button" class="btn" onclick={resume}>立即恢復</button>
    </div>
  {:else if status && !status.accessibility && status.platform === "macos"}
    <div class="banner info" role="status">
      <span>還沒有輔助使用權限：↵ 會先複製，要自己按 ⌘V。給權限後可以直接貼上。</span>
      <button type="button" class="btn" onclick={askPermission}>給權限</button>
    </div>
  {/if}

  <div class="search">
    <svg width="18" height="18" viewBox="0 0 20 20" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.6"><circle cx="9" cy="9" r="6"></circle><path d="M13.5 13.5L17 17"></path></svg>
    <label for="q" class="sr-only">搜尋剪貼簿紀錄</label>
    <input
      id="q"
      bind:this={input}
      bind:value={query}
      onkeydown={onKey}
      type="text"
      autocomplete="off"
      spellcheck="false"
      placeholder="搜尋，或輸入 app:chrome、type:img、date:昨天"
      role="combobox"
      aria-expanded="true"
      aria-controls="results"
      aria-activedescendant={current ? `opt-${current.id}` : undefined}
    />
    <span class="count" aria-live="polite">{clips.length} 筆</span>
  </div>

  <div class="filters" role="tablist" aria-label="類型篩選">
    {#each FILTERS as f (f.id)}
      <button class={{ "on": filter === f.id }} type="button" role="tab" aria-selected={filter === f.id} tabindex="-1" onclick={() => { filter = f.id; input?.focus(); }}>{f.label}</button>
    {/each}
  </div>

  <div class="body">
    <div class="list" id="results" role="listbox" aria-label="剪貼簿紀錄" bind:this={listEl}>
      {#if error}
        <div class="empty"><p class="big">讀取失敗</p><p>{error}</p></div>
      {:else if loaded && clips.length === 0}
        <div class="empty">
          {#if !filtering}
            <p class="big">還沒有紀錄</p>
            <p>複製任何東西，它就會出現在這裡。</p>
          {:else}
            <p class="big">找不到{query ? `「${query}」` : "這個類型的紀錄"}</p>
            <p>按 Esc 清空搜尋，或按 Tab 換類型。前綴 date:昨天、app:chrome 可以縮小範圍。</p>
          {/if}
        </div>
      {:else}
        {#each clips as c, i (c.id)}
          {#if pinnedCount > 0 && (i === 0 || i === pinnedCount)}
            <p class="group" role="presentation">{i === 0 ? "釘選" : "最近"}</p>
          {/if}
          <div
            id={`opt-${c.id}`}
            class={["row", { "on": current?.id === c.id }]}
            role="option"
            tabindex="-1"
            aria-selected={current?.id === c.id}
            aria-label={`${KIND_INFO[c.kind].label}，${rowTitle(c)}，${c.source_app ?? "未知來源"}，${relTime(c.last_seen)}`}
            onclick={() => { sel = i; revealed = null; input?.focus(); }}
            ondblclick={() => { sel = i; void doPaste("paste"); }}
            onkeydown={onKey}
          >
            {#if c.kind === "image" && c.image}
              <img class="thumb" src={fileSrc(c.image.thumb)} alt="" />
            {:else}
              <span class={`badge ${c.kind}`} aria-hidden="true">{c.redacted ? "密" : KIND_INFO[c.kind].badge}</span>
            {/if}
            <span class="txt">
              <span class={["title", { "mono": c.kind === "code" }]}>
                {#each highlight(rowTitle(c), terms) as s}{#if s.hit}<mark>{s.text}</mark>{:else}{s.text}{/if}{/each}
              </span>
              <span class="meta">{KIND_INFO[c.kind].label} · {c.source_app ?? "未知來源"} · {relTime(c.last_seen)}{c.copy_count > 1 ? ` · ${c.copy_count} 次` : ""}</span>
            </span>
            {#if c.pin_slot}<span class="hk" aria-label={`⌘${c.pin_slot} 直接貼上`}>⌘{c.pin_slot}</span>{/if}
          </div>
        {/each}
      {/if}
    </div>

    <div class="preview" aria-label="預覽">
      {#if current}
        <div class="phead">
          <span class="plabel">{KIND_INFO[current.kind].label}{current.has_rich ? " · 含格式" : ""}</span>
          <span class="pmeta" title={clockTime(current.last_seen)}>{current.source_app ?? "未知來源"} · {relTime(current.last_seen)}</span>
        </div>
        <div class="pbody">
          {#if current.redacted}
            <div class="secret">
              <p>這筆看起來含 {current.redact_label ?? "敏感內容"}，已遮蔽。列表、搜尋與每日總結都不會出現原文。</p>
              <pre class="mono">{revealed?.id === current.id ? revealed.text : current.body}</pre>
              <button type="button" class="btn" onclick={() => reveal(current!)}>{revealed?.id === current.id ? "隱藏" : "顯示原文"}</button>
            </div>
          {:else if current.kind === "image" && current.image}
            <img class="big-img" src={fileSrc(current.image.path ?? current.image.thumb)} alt={`剪貼簿圖片，${current.image.width} × ${current.image.height}，來自 ${current.source_app ?? "未知來源"}`} />
            <p class="small">{current.image.width} × {current.image.height}{current.image.bytes ? ` · ${bytes(current.image.bytes)}` : ""}{current.image.path ? "" : " · 原圖超過大小上限，只留縮圖"}</p>
          {:else if current.kind === "link"}
            <div class="card">
              <span class="strong">{domain(current.body)}</span>
              <span class="url">{current.body}</span>
            </div>
          {:else if current.kind === "file"}
            <div class="card">
              {#each current.files as f}<span class="mono path">{f}</span>{/each}
            </div>
          {:else if current.kind === "color"}
            <div class="color-row">
              <span class="swatch" style={`background:${current.body}`} aria-hidden="true"></span>
              <span class="mono">{current.body}</span>
            </div>
          {:else}
            <pre class={{ "mono": current.kind === "code" }}>{current.body}{current.body_truncated ? "\n…（太長，只顯示前 20000 字）" : ""}</pre>
          {/if}
        </div>
        {#if current.pin_slot}<p class="small accent">已釘選 · ⌘{current.pin_slot} 可直接貼上</p>{:else if current.pinned}<p class="small accent">已釘選</p>{/if}
        <div class="actions">
          <button type="button" class="btn primary" onclick={() => doPaste("paste")}>貼上 ↵</button>
          <button type="button" class="btn" onclick={() => doPaste("plain")}>純文字 ⇧↵</button>
          <button type="button" class="btn" onclick={() => run({ type: "pin" })}>{current.pinned ? "取消釘選" : "釘選"} ⌘P</button>
          <button type="button" class="btn danger" onclick={() => run({ type: "delete" })} aria-label="刪除這一筆（⌘⌫）">刪除</button>
        </div>
      {:else}
        <p class="none">沒有選取的項目</p>
      {/if}
    </div>
  </div>

  <div class="foot" aria-hidden="true">
    <span>↵ 貼上</span><span>⇧↵ 純文字</span><span>⌘↵ 只複製</span><span>Tab 換類型</span><span>⌘P 釘選</span><span>Esc 收起</span>
  </div>

  {#if toast}<div class="toast" role="status">{toast}</div>{/if}
</div>

<style>
  .panel { height: 100vh; display: flex; flex-direction: column; background: var(--bg); position: relative; overflow: hidden; }
  .banner { display: flex; justify-content: space-between; align-items: center; gap: 8px; padding: 6px 14px; font-size: 13px; border-bottom: 1px solid; }
  .banner.warn { background: var(--warn-bg); border-color: var(--warn-border); color: var(--warn-fg); }
  .banner.info { background: var(--bg-muted); border-color: var(--border); color: var(--fg-2); }
  .search { display: flex; align-items: center; gap: 10px; padding: 12px 14px 8px; color: var(--fg-3); }
  .search input { flex: 1; min-width: 0; border: 0; font-size: 17px; padding: 6px 0; color: var(--fg); background: transparent; outline: none; font-family: inherit; }
  .count { font-size: 12px; white-space: nowrap; }
  .filters { display: flex; gap: 6px; padding: 0 14px 10px; border-bottom: 1px solid var(--border); flex-wrap: wrap; }
  .filters button { border-radius: 6px; padding: 3px 10px; font-size: 12px; min-height: 26px; border: 1px solid var(--border); background: var(--bg); color: var(--fg-2); }
  .filters button.on { border-color: var(--accent); background: var(--accent-soft); color: var(--accent-text); font-weight: 600; }
  .body { flex: 1; min-height: 0; display: flex; }
  .list { flex: 1 1 52%; min-width: 0; overflow-y: auto; padding: 6px; border-right: 1px solid var(--border); }
  .group { margin: 8px 8px 4px; font-size: 11px; font-weight: 600; color: var(--fg-3); letter-spacing: 0.04em; }
  .row { display: flex; align-items: center; gap: 10px; border-radius: 8px; padding: 6px 8px; min-height: 44px; cursor: default; }
  .row:hover { background: var(--bg-muted); }
  .row.on { background: var(--accent-soft); box-shadow: inset 0 0 0 1px var(--accent); }
  .thumb { width: 26px; height: 26px; object-fit: cover; border-radius: 6px; flex: none; background: var(--bg-muted); }
  .txt { display: flex; flex-direction: column; min-width: 0; flex: 1; gap: 2px; }
  .title { font-size: 13px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .meta { font-size: 12px; color: var(--fg-3); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .mono { font-family: var(--mono); }
  .hk { font-size: 11px; color: var(--fg-3); font-family: var(--mono); }
  .empty { padding: 40px 20px; text-align: center; color: var(--fg-3); font-size: 13px; }
  .empty .big { font-size: 15px; font-weight: 600; color: var(--fg); margin: 0 0 6px; }
  .empty p { margin: 0 auto; max-width: 300px; }
  .preview { flex: 1 1 48%; min-width: 0; padding: 12px 14px; display: flex; flex-direction: column; gap: 10px; background: var(--bg-soft); }
  .phead { display: flex; justify-content: space-between; gap: 8px; font-size: 12px; }
  .plabel { font-weight: 600; color: var(--fg-2); }
  .pmeta { color: var(--fg-3); }
  .pbody { flex: 1; min-height: 0; overflow: auto; }
  pre { margin: 0; white-space: pre-wrap; word-break: break-word; border: 1px solid var(--border); background: var(--bg); border-radius: 8px; padding: 10px 12px; font-size: 13px; line-height: 1.6; font-family: inherit; }
  pre.mono { font-family: var(--mono); font-size: 12.5px; }
  .card { border: 1px solid var(--border); background: var(--bg); border-radius: 8px; padding: 12px; display: flex; flex-direction: column; gap: 6px; }
  .strong { font-weight: 600; }
  .url, .path { font-size: 12px; color: var(--accent-text); word-break: break-all; }
  .path { color: var(--fg); }
  .big-img { max-width: 100%; max-height: 240px; border-radius: 8px; border: 1px solid var(--border); display: block; }
  .color-row { display: flex; gap: 12px; align-items: center; }
  .swatch { width: 56px; height: 56px; border-radius: 10px; border: 1px solid var(--border); }
  .secret { border: 1px dashed var(--warn-border); background: var(--warn-bg); color: var(--warn-fg); border-radius: 8px; padding: 12px; display: flex; flex-direction: column; gap: 8px; align-items: flex-start; font-size: 13px; }
  .secret p { margin: 0; }
  .secret pre { width: 100%; color: var(--fg); }
  .small { margin: 0; font-size: 12px; color: var(--fg-3); }
  .accent { color: var(--accent-text); }
  .actions { display: flex; gap: 6px; flex-wrap: wrap; }
  .none { margin: auto; color: var(--fg-3); font-size: 13px; }
  .foot { display: flex; flex-wrap: wrap; gap: 14px; padding: 7px 14px; border-top: 1px solid var(--border); font-size: 12px; color: var(--fg-3); }
  .toast { position: absolute; left: 50%; bottom: 44px; transform: translateX(-50%); background: #111827; color: #fff; padding: 9px 16px; border-radius: 10px; font-size: 13px; max-width: 90%; text-align: center; box-shadow: 0 8px 24px rgba(0, 0, 0, 0.25); }
</style>
