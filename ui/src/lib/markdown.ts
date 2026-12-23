// 日報 Markdown 的簡易轉換：標題、清單、引言、程式碼區塊、行內程式碼、粗體，
// 以及來源編號 [#123] 轉成可點的按鈕。先整段跳脫 HTML，所以日報內容不會被當成網頁程式碼執行。
// 網址只顯示成文字，不做成連結，避免在 App 視窗裡被導到別的網站。

export function escapeHtml(s: string): string {
  return s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;").replace(/'/g, "&#39;");
}

/** 找出一行裡的來源編號：[#12]、[#12, #34]、[#12][#34] */
export function citations(line: string): number[] {
  const ids: number[] = [];
  for (const m of line.matchAll(/\[(#\d+(?:\s*[,，、]\s*#\d+)*)\]/g)) {
    for (const n of m[1].matchAll(/#(\d+)/g)) ids.push(Number(n[1]));
  }
  return ids;
}

function inline(s: string): string {
  let out = escapeHtml(s);
  out = out.replace(/`([^`]+)`/g, "<code>$1</code>");
  out = out.replace(/\*\*([^*]+)\*\*/g, "<strong>$1</strong>");
  // 來源編號：整組換成一顆按鈕，data-ids 給點擊時用
  out = out.replace(/\[(#\d+(?:\s*[,，、]\s*#\d+)*)\]((?:\[#\d+\])*)/g, (whole) => {
    const ids = citations(whole);
    const label = ids.length === 1 ? "1 筆" : `${ids.length} 筆`;
    return `<button type="button" class="cite" data-ids="${ids.join(",")}" aria-label="查看這一點根據的 ${ids.length} 筆原始片段">${label}</button>`;
  });
  return out;
}

export function renderMarkdown(md: string): string {
  const lines = md.replace(/\r\n/g, "\n").split("\n");
  const html: string[] = [];
  let list: "ul" | "ol" | null = null;
  let inCode = false;
  let code: string[] = [];
  const closeList = () => {
    if (list) html.push(`</${list}>`);
    list = null;
  };
  for (const raw of lines) {
    if (raw.trim().startsWith("```")) {
      if (inCode) {
        html.push(`<pre><code>${escapeHtml(code.join("\n"))}</code></pre>`);
        code = [];
        inCode = false;
      } else {
        closeList();
        inCode = true;
      }
      continue;
    }
    if (inCode) {
      code.push(raw);
      continue;
    }
    const line = raw.trimEnd();
    let m: RegExpMatchArray | null;
    if (!line.trim()) {
      closeList();
    } else if ((m = line.match(/^(#{1,4})\s+(.*)$/))) {
      closeList();
      const level = Math.min(4, m[1].length + 1); // 頁面已有 h1，日報的 # 降一級
      html.push(`<h${level}>${inline(m[2])}</h${level}>`);
    } else if ((m = line.match(/^\s*[-*•]\s+(.*)$/))) {
      if (list !== "ul") {
        closeList();
        html.push("<ul>");
        list = "ul";
      }
      html.push(`<li>${inline(m[1])}</li>`);
    } else if ((m = line.match(/^\s*\d+[.)、]\s+(.*)$/))) {
      if (list !== "ol") {
        closeList();
        html.push("<ol>");
        list = "ol";
      }
      html.push(`<li>${inline(m[1])}</li>`);
    } else if ((m = line.match(/^>\s?(.*)$/))) {
      closeList();
      html.push(`<blockquote>${inline(m[1])}</blockquote>`);
    } else {
      closeList();
      html.push(`<p>${inline(line)}</p>`);
    }
  }
  if (inCode) html.push(`<pre><code>${escapeHtml(code.join("\n"))}</code></pre>`);
  closeList();
  return html.join("\n");
}

/**
 * 日報要點帶來源編號的比例：「今天做了什麼」與「重要片段」底下的條列項目裡，有 [#編號] 的有幾點。
 * 規格的目標是八成以上；低於這個比例，每晚腳本的 auto 模式會改用「先分群再總結」。
 */
// 日報要點的寫法，和 scripts/pastes_daily.py 的 citation_rate 同一套規則；兩邊都跑 rules/citation_cases.json。
const HEADING_RE = /^(?:#{1,6}\s+(.+?)\s*#*|\*\*(.+?)\*\*\s*[:：]?)$/;
const BULLET_RE = /^(?:[-*+]\s+|[•・●▪]\s*|\d+[.)．]\s+|\d+、\s*|[（(]\d+[)）]\s*)/;
const NONE_RE = /^(?:無|沒有|暫無|无)(?:特別|重要)?(?:的)?(?:片段|事項|內容|待辦)?$/;

/** 「今天做了什麼」與「重要片段」底下的要點，有幾點帶 [#編號]。寫「無」的不算一點。 */
export function citationRate(md: string): { cited: number; total: number } {
  let section = "";
  let cited = 0;
  let total = 0;
  for (const raw of md.split("\n")) {
    const line = raw.trim();
    const h = line.match(HEADING_RE);
    if (h) {
      section = h[1] ?? h[2] ?? "";
      continue;
    }
    const b = line.match(BULLET_RE);
    if (!/今天做了什麼|重要片段/.test(section) || !b) continue;
    const rest = line.slice(b[0].length).replace(/[\s。.！!（）()]/g, "");
    if (NONE_RE.test(rest)) continue;
    total++;
    if (citations(line).length) cited++;
  }
  return { cited, total };
}
