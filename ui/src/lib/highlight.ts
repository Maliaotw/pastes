// 把標題切成一般文字與命中片段，給列表標亮搜尋字。

export interface Seg {
  text: string;
  hit: boolean;
}

/** 從搜尋字串取出要標亮的字（去掉 app:、type:、date: 前綴）。 */
export function searchTerms(query: string): string[] {
  return query
    .split(/\s+/)
    .filter((t) => t && !/^(app|type|date):/i.test(t))
    .map((t) => t.toLowerCase());
}

export function highlight(text: string, terms: string[]): Seg[] {
  if (!terms.length || !text) return [{ text, hit: false }];
  const lower = text.toLowerCase();
  const marks = new Array<boolean>(text.length).fill(false);
  for (const t of terms) {
    let from = 0;
    while (t && from <= lower.length) {
      const i = lower.indexOf(t, from);
      if (i < 0) break;
      for (let k = i; k < i + t.length; k++) marks[k] = true;
      from = i + t.length;
    }
  }
  const segs: Seg[] = [];
  for (let i = 0; i < text.length; i++) {
    const last = segs[segs.length - 1];
    if (last && last.hit === marks[i]) last.text += text[i];
    else segs.push({ text: text[i], hit: marks[i] });
  }
  return segs;
}
