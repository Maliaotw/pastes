<script lang="ts">
  import { onMount, tick } from "svelte";
  import { api, on, fileSrc } from "../lib/api";
  import { keyToAction, clampIndex, composing, type Action } from "../lib/keymap";
  import { highlight, searchTerms } from "../lib/highlight";
  import { relTime, clockTime, pauseText, bytes } from "../lib/format";
  import { FILTERS, KIND_INFO, kindLabel, type Clip, type Filter, type PasteMode, type Status, type TidyOption } from "../lib/types";
  import { actionsFor, filterActions, type ActionId } from "../lib/actions";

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
  // 第二期：⌘K 動作選單、Space 大預覽、圖中文字顯示原文
  let menuOpen = $state(false);
  let menuQuery = $state("");
  let menuSel = $state(0);
  /** 選單開著的那筆可以用的整理動作；null 是還在問後端 */
  let tidyOpts: TidyOption[] | null = $state(null);
  let menuInput: HTMLInputElement | undefined = $state();
  let previewOpen = $state(false);
  let ocrRevealed = $state<{ id: number; text: string } | null>(null);
  // 第四期：⌘E 在這一筆寫備註
  let noteFor = $state<number | null>(null);
  let noteDraft = $state("");
  let noteEl: HTMLTextAreaElement | undefined = $state();

  let seq = 0;
  let toastTimer: ReturnType<typeof setTimeout> | undefined;

  const current = $derived(clips.length ? clips[clampIndex(sel, clips.length)] : null);
  const terms = $derived(searchTerms(query));
  const pinnedCount = $derived(clips.filter((c) => c.pinned).length);
  const filtering = $derived(query.trim() !== "" || filter !== "all");
  const menuItems = $derived(filterActions(actionsFor(current, status?.ocr_enabled ?? true, tidyOpts), menuQuery));

  /** 第 i 列上方要不要顯示分組標題：釘選依分組分段，接著是「最近」。 */
  function groupHeader(i: number): string | null {
    const c = clips[i];
    const prev = i > 0 ? clips[i - 1] : null;
    if (c.pinned) {
      if (prev && prev.pinned && prev.pin_group === c.pin_group) return null;
      return c.pin_group_name ? `釘選 · ${c.pin_group_name}` : "釘選";
    }
    if (pinnedCount > 0 && (!prev || prev.pinned)) return "最近";
    return null;
  }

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
    ocrRevealed = null;
    menuOpen = false;
    noteFor = null;
    previewOpen = false;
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
      case "preview":
        if (current) previewOpen = !previewOpen;
        break;
      case "menu":
        if (!current) break;
        loadTidy(current.id);
        menuOpen = true;
        menuQuery = "";
        menuSel = 0;
        await tick();
        menuInput?.focus();
        break;
      case "pinScreen":
        await pinScreen();
        break;
      case "note":
        await startNote();
        break;
    }
  }

  async function startNote() {
    const c = current;
    if (!c) return;
    previewOpen = false;
    noteFor = c.id;
    noteDraft = c.note ?? "";
    await tick();
    noteEl?.focus();
    noteEl?.setSelectionRange(noteDraft.length, noteDraft.length);
  }

  function cancelNote() {
    noteFor = null;
    input?.focus();
  }

  async function saveNote() {
    const id = noteFor;
    if (id === null) return;
    const text = noteDraft.trim();
    try {
      await api.setNote(id, text);
      noteFor = null;
      say(text ? "已存備註，會列進今天日報的重點片段" : "已刪掉備註");
      await load(query, filter, true);
    } catch (e) {
      say(String(e));
    }
    input?.focus();
  }

  function onNoteKey(e: KeyboardEvent) {
    if (composing(e)) return;
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      cancelNote();
    } else if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      void saveNote();
    }
  }

  async function pinScreen() {
    const c = current;
    if (!c) return;
    try {
      await api.pinImage(c.id);
    } catch (e) {
      say(String(e));
    }
  }

  function loadTidy(id: number) {
    tidyOpts = null;
    api.tidyOptions(id).then(
      (r) => {
        if (current?.id === id) tidyOpts = r;
      },
      () => {
        if (current?.id === id) tidyOpts = [];
      },
    );
  }

  async function pasteTidied(c: Clip, op: string, copy: boolean) {
    try {
      const r = await api.pasteTidied(c.id, op, copy ? "copy" : "paste");
      if (r.pasted) return;
      if (copy) {
        say("已複製整理後的內容，面板保持開著");
        await load(query, filter, true);
        return;
      }
      say(r.message, 1800);
      setTimeout(() => api.hidePanel(), 1600);
    } catch (e) {
      say(String(e));
    }
  }

  function closeMenu() {
    menuOpen = false;
    input?.focus();
  }

  async function runAction(id: ActionId, copy = false) {
    const c = current;
    const item = actionsFor(c, status?.ocr_enabled ?? true, tidyOpts).find((a) => a.id === id);
    if (!c || !item) return;
    if (item.disabled) {
      say(item.disabled);
      return;
    }
    closeMenu();
    if (id.startsWith("tidy:")) {
      await pasteTidied(c, id.slice(5), copy);
      return;
    }
    switch (id) {
      case "paste":
      case "plain":
      case "copy":
        await doPaste(id);
        break;
      case "pin":
        await run({ type: "pin" });
        break;
      case "pinScreen":
        await pinScreen();
        break;
      case "note":
        await startNote();
        break;
      case "copyOcr":
        try {
          say(await api.copyOcr(c.id));
        } catch (e) {
          say(String(e));
        }
        break;
      case "toggleShot":
        await api.setShot(c.id, !c.shot);
        say(c.shot ? "已取消截圖標記" : "已標成截圖");
        await load(query, filter, true);
        break;
      case "showInMain": {
        const d = new Date(c.last_seen);
        const date = `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
        await api.openMain(`timeline:${date}:${c.id}`);
        break;
      }
      case "delete":
        await run({ type: "delete" });
        break;
    }
  }

  function onMenuKey(e: KeyboardEvent) {
    if (composing(e)) return;
    const n = menuItems.length;
    if (e.key === "Escape" || ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k")) {
      e.preventDefault();
      closeMenu();
    } else if (e.key === "ArrowDown" || (e.ctrlKey && e.key === "n")) {
      e.preventDefault();
      menuSel = n ? (menuSel + 1) % n : 0;
    } else if (e.key === "ArrowUp" || (e.ctrlKey && e.key === "p")) {
      e.preventDefault();
      menuSel = n ? (menuSel - 1 + n) % n : 0;
    } else if (e.key === "Enter") {
      e.preventDefault();
      const it = menuItems[clampIndex(menuSel, n)];
      // ⌘↵：整理後只複製
      if (it) void runAction(it.id, e.metaKey);
    }
  }

  $effect(() => {
    // 篩選字一變，選回第一項
    void menuQuery;
    menuSel = 0;
  });

  function onKey(e: KeyboardEvent) {
    // 大預覽開著時：Esc 先關預覽
    if (previewOpen && e.key === "Escape" && !composing(e)) {
      e.preventDefault();
      previewOpen = false;
      return;
    }
    const a = keyToAction(e, query === "");
    if (!a) return;
    e.preventDefault();
    void run(a);
  }

  async function revealOcr(c: Clip) {
    if (ocrRevealed?.id === c.id) {
      ocrRevealed = null;
      return;
    }
    const text = await api.revealOcr(c.id);
    ocrRevealed = text === null ? null : { id: c.id, text };
  }

  function ocrNote(c: Clip): string {
    switch (c.ocr_status) {
      case null:
        if (status && !status.ocr_enabled) return "文字辨識已在設定裡關閉，打開後會補辨識這張圖";
        return status?.ocr_engine ? "正在辨識圖中文字…" : "這台電腦沒有可用的文字辨識";
      case "empty":
        return "圖裡沒有辨識出文字";
      case "failed":
        return "文字辨識失敗，可以在設定頁重新辨識";
      case "skipped":
        return "原圖超過大小上限或文字辨識已關閉，沒有辨識文字";
      default:
        return "";
    }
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
    if (c.kind === "image") {
      const base = c.image ? `${kindLabel(c)} ${c.image.width} × ${c.image.height}` : kindLabel(c);
      if (!c.ocr) return base;
      // 有辨識出文字時，顯示命中搜尋字的那一行（沒有就第一行），列表上就看得到為什麼搜到它
      const lines = c.ocr.split("\n").filter((l) => l.trim());
      const hit = lines.find((l) => terms.some((t) => l.toLowerCase().includes(t.toLowerCase()))) ?? lines[0];
      return hit ? `${base} · ${hit}` : base;
    }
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

<div class={["panel", { "previewing": previewOpen || menuOpen }]} role="dialog" aria-label="pastes 快速面板">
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
          {#if groupHeader(i)}
            <p class="group" role="presentation">{groupHeader(i)}</p>
          {/if}
          <div
            id={`opt-${c.id}`}
            class={["row", { "on": current?.id === c.id }]}
            role="option"
            tabindex="-1"
            aria-selected={current?.id === c.id}
            aria-label={`${kindLabel(c)}，${rowTitle(c)}，${c.source_app ?? "未知來源"}，${relTime(c.last_seen)}${c.pin_slot ? `，⌘${c.pin_slot} 直接貼上` : ""}`}
            onclick={() => { sel = i; revealed = null; ocrRevealed = null; input?.focus(); }}
            ondblclick={() => { sel = i; void doPaste("paste"); }}
            onkeydown={onKey}
          >
            {#if c.kind === "image" && c.image}
              <span class="thumb-wrap">
                <img class="thumb" src={fileSrc(c.image.thumb)} alt="" />
                {#if c.shot}<span class="shot-dot" aria-hidden="true">截</span>{/if}
              </span>
            {:else}
              <span class={`badge ${c.kind}`} aria-hidden="true">{c.redacted ? "密" : KIND_INFO[c.kind].badge}</span>
            {/if}
            <span class="txt">
              <span class={["title", { "mono": c.kind === "code" }]}>
                {#each highlight(rowTitle(c), terms) as s}{#if s.hit}<mark>{s.text}</mark>{:else}{s.text}{/if}{/each}
              </span>
              {#if c.note}<span class="rnote">✎ {#each highlight(c.note.split("\n")[0], terms) as s}{#if s.hit}<mark>{s.text}</mark>{:else}{s.text}{/if}{/each}</span>{/if}
              <span class="meta">{kindLabel(c)} · {c.source_app ?? "未知來源"} · {relTime(c.last_seen)}{c.copy_count > 1 ? ` · ${c.copy_count} 次` : ""}{(c.item_count ?? 0) > 1 ? ` · 共 ${c.item_count} 個` : ""}</span>
            </span>
            {#if c.pin_slot}<span class="hk" aria-label={`⌘${c.pin_slot} 直接貼上`}>⌘{c.pin_slot}</span>{/if}
          </div>
        {/each}
      {/if}
    </div>

    <div class="preview" aria-label="預覽">
      {#if current}
        <div class="phead">
          <span class="plabel">{kindLabel(current)}{current.has_rich ? " · 含格式" : ""}</span>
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
            <div class="ocr">
              <p class="ocr-head">圖中文字{#if current.ocr_redacted}<span class="ocr-tag">已遮蔽</span>{/if}{#if !current.ocr}<span class="ocr-note">{ocrNote(current)}</span>{/if}</p>
              {#if current.ocr}
                <pre>{ocrRevealed?.id === current.id ? ocrRevealed.text : current.ocr}</pre>
                {#if current.ocr_redacted}<button type="button" class="btn" onclick={() => revealOcr(current!)}>{ocrRevealed?.id === current.id ? "隱藏" : "顯示原文"}</button>{/if}
              {/if}
            </div>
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
        {#if (current.item_count ?? 0) > 1}<p class="small">共 {current.item_count} 個項目，貼上時全部一起貼（預覽只顯示第一個）</p>{/if}
        {#if current.raw_note}<p class="small">{current.raw_note}</p>{/if}
        {#if noteFor === current.id}
          <div class="note-edit">
            <label for="note-in" class="small">這一筆的備註（↵ 存、⇧↵ 換行、Esc 取消；清空再存＝刪掉）</label>
            <textarea id="note-in" bind:this={noteEl} bind:value={noteDraft} onkeydown={onNoteKey} rows="3"
              placeholder="這是什麼、為什麼留著…會列進今天日報的重點片段"></textarea>
          </div>
        {:else if current.note}
          <button type="button" class="note-show" onclick={startNote} title="⌘E 改備註"><span aria-hidden="true">✎</span> {current.note}</button>
        {/if}
        {#if current.pin_slot}<p class="small accent">已釘選 · ⌘{current.pin_slot} 可直接貼上</p>{:else if current.pinned}<p class="small accent">已釘選</p>{/if}
        <div class="actions">
          <button type="button" class="btn primary" onclick={() => doPaste("paste")}>貼上 ↵</button>
          <button type="button" class="btn" onclick={() => doPaste("plain")}>純文字 ⇧↵</button>
          <button type="button" class="btn" onclick={() => run({ type: "pin" })}>{current.pinned ? "取消釘選" : "釘選"} ⌘P</button>
          <button type="button" class="btn" onclick={pinScreen}>釘到螢幕 ⌘T</button>
          <button type="button" class="btn" onclick={() => run({ type: "menu" })}>更多 ⌘K</button>
          <button type="button" class="btn danger" onclick={() => run({ type: "delete" })} aria-label="刪除這一筆（⌘⌫）">刪除</button>
        </div>
      {:else}
        <p class="none">沒有選取的項目</p>
      {/if}
    </div>
  </div>

  <div class="foot" aria-hidden="true">
    <span>↵ 貼上</span><span>⇧↵ 純文字</span><span>⌘K 動作</span><span>{query ? "⌘Y" : "Space"} 大預覽</span>{#if current}<span>⌘T 釘到螢幕</span>{/if}<span>⌘P 釘選</span>{#if current}<span>⌘E 備註</span>{/if}<span>Esc 收起</span>
  </div>

  {#if previewOpen && current}
    <div class="big" role="dialog" aria-label="大預覽" aria-modal="false">
      <div class="big-head">
        <span class="plabel">{kindLabel(current)} · {current.source_app ?? "未知來源"} · {clockTime(current.last_seen)}</span>
        <span class="small">{query ? "⌘Y" : "Space"} 或 Esc 關閉 · ↑↓ 換一筆</span>
      </div>
      <div class="big-body">
        {#if current.kind === "image" && current.image}
          <img src={fileSrc(current.image.path ?? current.image.thumb)} alt={`圖片 ${current.image.width} × ${current.image.height}`} />
        {:else if current.redacted}
          <pre class="mono">{revealed?.id === current.id ? revealed.text : current.body}</pre>
        {:else if current.kind === "file"}
          <pre class="mono">{current.files.join("\n")}</pre>
        {:else if current.kind === "color"}
          <div class="color-row"><span class="swatch big-swatch" style={`background:${current.body}`} aria-hidden="true"></span><span class="mono">{current.body}</span></div>
        {:else}
          <pre class={{ "mono": current.kind === "code" }}>{current.body}</pre>
        {/if}
      </div>
    </div>
  {/if}

  {#if menuOpen && current}
    <div class="menu-back" role="presentation" onclick={closeMenu}></div>
    <div class="menu" role="dialog" aria-label="動作選單">
      <label for="menu-q" class="sr-only">篩選動作</label>
      <input
        id="menu-q"
        bind:this={menuInput}
        bind:value={menuQuery}
        onkeydown={onMenuKey}
        placeholder="輸入動作名稱，↵ 執行，⌘↵ 整理後只複製，Esc 關閉"
        autocomplete="off"
        spellcheck="false"
        role="combobox"
        aria-expanded="true"
        aria-controls="menu-list"
        aria-activedescendant={menuItems.length ? `act-${menuItems[clampIndex(menuSel, menuItems.length)].id}` : undefined}
      />
      <div id="menu-list" role="listbox" aria-label="動作">
        {#each menuItems as a, i (a.id)}
          <div
            id={`act-${a.id}`}
            class={["act", { "on": i === clampIndex(menuSel, menuItems.length), "off": a.disabled, "danger": a.danger }]}
            role="option"
            tabindex="-1"
            aria-selected={i === clampIndex(menuSel, menuItems.length)}
            aria-disabled={a.disabled ? "true" : undefined}
            onclick={() => runAction(a.id)}
            onkeydown={onMenuKey}
            onmousemove={() => (menuSel = i)}
          >
            <span>{a.label}{#if a.disabled}<span class="why">　{a.disabled}</span>{/if}</span>
            {#if a.key}<span class="hk">{a.key}</span>{/if}
          </div>
        {:else}
          <p class="small none-act">沒有符合的動作</p>
        {/each}
      </div>
    </div>
  {/if}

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
  .thumb { width: 26px; height: 26px; object-fit: cover; border-radius: 6px; flex: none; background: var(--bg-muted); display: block; }
  .thumb-wrap { position: relative; flex: none; }
  .shot-dot { position: absolute; right: -4px; bottom: -4px; font-size: 9px; font-weight: 700; line-height: 1; padding: 2px 3px; border-radius: 4px; background: var(--k-shot); color: var(--k-shot-fg); border: 1px solid var(--bg); }
  .ocr { display: flex; flex-direction: column; gap: 6px; margin-top: 10px; align-items: flex-start; }
  .ocr pre { width: 100%; max-height: 120px; overflow: auto; font-size: 12.5px; }
  .ocr-head { margin: 0; font-size: 12px; font-weight: 600; color: var(--fg-2); display: flex; gap: 6px; align-items: center; }
  .ocr-note { font-weight: 400; color: var(--fg-3); }
  .ocr-tag { font-weight: 600; font-size: 11px; color: var(--warn-fg); background: var(--warn-bg); border: 1px solid var(--warn-border); border-radius: 4px; padding: 0 5px; }
  .previewing .search input { caret-color: transparent; }
  .big { position: absolute; inset: 0 0 34px 0; background: var(--bg); display: flex; flex-direction: column; z-index: 5; border-bottom: 1px solid var(--border); }
  .big-head { display: flex; justify-content: space-between; gap: 8px; padding: 10px 14px; border-bottom: 1px solid var(--border); font-size: 12px; }
  .big-body { flex: 1; min-height: 0; overflow: auto; padding: 14px; display: flex; align-items: flex-start; justify-content: center; }
  .big-body img { max-width: 100%; max-height: 100%; object-fit: contain; border-radius: 6px; border: 1px solid var(--border); }
  .big-body pre { width: 100%; }
  .big-swatch { width: 160px; height: 160px; }
  .menu-back { position: absolute; inset: 0; background: rgba(15, 23, 42, 0.18); z-index: 9; }
  .menu { position: absolute; z-index: 10; top: 64px; left: 50%; transform: translateX(-50%); width: 380px; background: var(--bg); border: 1px solid var(--border-strong); border-radius: 12px; box-shadow: 0 16px 40px rgba(0, 0, 0, 0.25); overflow: hidden; }
  .menu input { width: 100%; border: 0; border-bottom: 1px solid var(--border); padding: 11px 14px; font-size: 14px; background: transparent; color: var(--fg); outline: none; font-family: inherit; }
  #menu-list { padding: 6px; max-height: 320px; overflow-y: auto; }
  .act { display: flex; justify-content: space-between; align-items: center; gap: 8px; padding: 7px 10px; border-radius: 7px; font-size: 13px; min-height: 32px; cursor: default; }
  .act.on { background: var(--accent-soft); color: var(--accent-text); }
  .act.off { color: var(--fg-3); }
  .act.danger:not(.off) { color: var(--danger); }
  .why { font-size: 12px; color: var(--fg-3); }
  .none-act { padding: 8px 10px; }
  .txt { display: flex; flex-direction: column; min-width: 0; flex: 1; gap: 2px; }
  .title { font-size: 13px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .rnote { font-size: 12px; color: var(--accent-text); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .note-edit { display: flex; flex-direction: column; gap: 4px; margin-top: 8px; }
  .note-edit textarea { font: inherit; font-size: 13px; line-height: 1.5; border: 1px solid var(--accent); border-radius: 8px; padding: 6px 8px; background: var(--bg); color: var(--fg); resize: vertical; }
  .note-show { margin-top: 8px; text-align: left; border: 1px dashed var(--border-strong); background: var(--accent-soft); color: var(--accent-text); border-radius: 8px; padding: 6px 8px; font-size: 13px; white-space: pre-wrap; }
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
  .big-img { max-width: 100%; max-height: 140px; border-radius: 8px; border: 1px solid var(--border); display: block; }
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
