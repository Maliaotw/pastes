use super::*;

fn t(op: Op, text: &str) -> Result<String, String> {
    apply(op, Source { text: Some(text), html: None })
}

fn h(html: &str) -> String {
    apply(Op::HtmlMd, Source { text: Some(""), html: Some(html) }).unwrap()
}

fn ids(src: Source) -> Vec<String> {
    options(src).into_iter().map(|o| o.id).collect()
}

#[test]
fn json_keeps_order_and_numbers() {
    let src = r#"{"b":1.0,"a":[1,2,{}],"s":"x, y: {z}","e":[],"n":null,"u":"\"q\"","big":12345678901234567890}"#;
    let pretty = t(Op::JsonPretty, src).unwrap();
    assert_eq!(
        pretty,
        "{\n  \"b\": 1.0,\n  \"a\": [\n    1,\n    2,\n    {}\n  ],\n  \"s\": \"x, y: {z}\",\n  \"e\": [],\n  \"n\": null,\n  \"u\": \"\\\"q\\\"\",\n  \"big\": 12345678901234567890\n}"
    );
    assert_eq!(t(Op::JsonMinify, &pretty).unwrap(), src);
    // 中文與跳脫照原樣
    assert_eq!(t(Op::JsonMinify, "[ \"中 文\" , \"\\u4e2d\" ]").unwrap(), "[\"中 文\",\"\\u4e2d\"]");
}

#[test]
fn json_rejects_non_json() {
    assert!(t(Op::JsonPretty, "hello").is_err());
    assert!(t(Op::JsonPretty, "42").is_err());
    let e = t(Op::JsonPretty, "{\"a\": 1,}").unwrap_err();
    assert!(e.contains("JSON 有錯"), "{e}");
    // 已經排好的不出現排版、會出現壓成一行
    let pretty = "{\n  \"a\": 1\n}";
    let o = ids(Source { text: Some(pretty), html: None });
    assert!(!o.contains(&"json_pretty".to_string()) && o.contains(&"json_minify".to_string()), "{o:?}");
}

#[test]
fn sql_layout() {
    let q = "select a, count(*) as n, b.c from t left join b on b.id = t.id and b.x > 1 where t.d between 1 and 5 and t.s = 'it''s, AND' or x in (select id from u where y = 2) group by a, b.c order by n desc limit 10;";
    let out = t(Op::Sql, q).unwrap();
    let want = "SELECT
  a,
  COUNT(*) AS n,
  b.c
FROM t
LEFT JOIN b
  ON b.id = t.id
  AND b.x > 1
WHERE t.d BETWEEN 1 AND 5
  AND t.s = 'it''s, AND'
  OR x IN (
    SELECT
      id
    FROM u
    WHERE y = 2
  )
GROUP BY
  a,
  b.c
ORDER BY
  n DESC
LIMIT 10;";
    assert_eq!(out, want, "\n{out}");
    // 排好的再排一次不變
    assert_eq!(t(Op::Sql, &out).unwrap(), out);
}

#[test]
fn sql_keeps_comments_and_quoted_names() {
    let out = t(Op::Sql, "-- 今天的\nSELECT \"Order\", `select` FROM [from] /* x */ WHERE a::int = 1").unwrap();
    assert!(out.starts_with("-- 今天的\nSELECT"), "{out}");
    assert!(out.contains("\"Order\"") && out.contains("`select`") && out.contains("[from] /* x */"), "{out}");
    assert!(out.contains("a::int = 1"), "{out}");
    assert!(t(Op::Sql, "請 select 一個").is_err());
    assert!(t(Op::Sql, "SELECT 'oops").is_err());
    let ins = t(Op::Sql, "insert into t (a, b) values (1, 'x'), (2, 'y')").unwrap();
    assert_eq!(ins, "INSERT INTO t (a, b)\nVALUES (1, 'x'), (2, 'y')");
}

#[test]
fn markup_layout() {
    let x = "<?xml version=\"1.0\"?><root><item id=\"1\"><name>蘋果</name><tags><tag>a</tag><tag/></tags></item><!-- c --></root>";
    assert_eq!(
        t(Op::Markup, x).unwrap(),
        "<?xml version=\"1.0\"?>\n<root>\n  <item id=\"1\">\n    <name>蘋果</name>\n    <tags>\n      <tag>a</tag>\n      <tag/>\n    </tags>\n  </item>\n  <!-- c -->\n</root>"
    );
    let html = "<div><p>hi<br>there</p><pre>  a\n    b</pre><img src=x></div>";
    assert_eq!(t(Op::Markup, html).unwrap(), "<div>\n  <p>\n    hi\n    <br>\n    there\n  </p>\n  <pre>  a\n    b</pre>\n  <img src=x>\n</div>");
    // RSS 的 <link> 有結束標籤，不當成空元素
    assert_eq!(t(Op::Markup, "<item><link>http://a</link></item>").unwrap(), "<item>\n  <link>http://a</link>\n</item>");
    assert!(t(Op::Markup, "a < b and c > d").is_err());
}

#[test]
fn clean_spaces() {
    let s = "\n\n  縮排  保留   中間\t\t變一個   \n\n\n\nb\u{00A0}\u{00A0}c\r\n\n";
    assert_eq!(t(Op::Clean, s).unwrap(), "  縮排 保留 中間 變一個\n\nb c");
}

#[test]
fn join_cjk_and_latin() {
    assert_eq!(t(Op::Join, "這是從 PDF\n複製的句子，\n斷成好幾行。\nThe quick\nbrown fox is ex-\ntraordinary.\n\nEnd").unwrap(), "這是從 PDF 複製的句子，斷成好幾行。The quick brown fox is extraordinary. End");
    // 大寫開頭的連字號保留（例：Jean-\nLuc 的情況罕見，保守留著）
    assert_eq!(t(Op::Join, "self-\nService").unwrap(), "self- Service");
    assert!(t(Op::Join, "只有一行\n\n").is_err());
}

#[test]
fn unbullet_lines() {
    let s = "- 一\n  * 二\n• 三\n1. 四\n2) 五\n(3) 六\n四、七\n1、八\n- [x] 九\na. 十\n不是清單的行\n1.5 公升";
    assert_eq!(t(Op::Unbullet, s).unwrap(), "一\n二\n三\n四\n五\n六\n七\n八\n九\n十\n不是清單的行\n1.5 公升");
    assert!(t(Op::Unbullet, "普通文字\n-5 度").is_err());
}

#[test]
fn table_from_tsv_with_quoted_newline() {
    // Excel：儲存格裡有換行時加引號
    let tsv = "品名\t價格\t備註\n琴酒\t800\t\"有|分隔\n第二行\"\n\"他說 \"\"好\"\"\"\t1,200\t\n";
    let src = Source { text: Some(tsv), html: None };
    assert_eq!(
        apply(Op::TableMd, src).unwrap(),
        "| 品名 | 價格 | 備註 |\n| --- | --- | --- |\n| 琴酒 | 800 | 有\\|分隔<br>第二行 |\n| 他說 \"好\" | 1,200 |  |"
    );
    assert_eq!(apply(Op::TableCsv, src).unwrap(), "品名,價格,備註\n琴酒,800,\"有|分隔\n第二行\"\n\"他說 \"\"好\"\"\",\"1,200\",");
    assert!(apply(Op::TableTsv, src).is_err());
    let o = ids(src);
    assert!(o.contains(&"table_md".into()) && o.contains(&"table_csv".into()) && !o.contains(&"table_tsv".into()), "{o:?}");
}

#[test]
fn table_from_csv_and_markdown() {
    let csv = "a,b\n1,\"x,y\"";
    assert_eq!(t(Op::TableTsv, csv).unwrap(), "a\tb\n1\tx,y");
    assert!(t(Op::TableCsv, csv).is_err());
    let md = "| a | b |\n|---|:---:|\n| 1 | x\\|y |\n| 2 |";
    assert_eq!(t(Op::TableCsv, md).unwrap(), "a,b\n1,x|y\n2,");
    // 有逗號的句子不是表格
    assert!(t(Op::TableMd, "你好，世界, hello\n再見").is_err());
    assert!(t(Op::TableMd, "one, two\nthree").is_err());
}

#[test]
fn table_from_html() {
    let html = "<meta charset='utf-8'><table><tr><th>名稱</th><th>酒精</th></tr><tr><td><b>琴通寧</b></td><td>12%</td></tr><tr><td>莫希托</td></tr></table>";
    let src = Source { text: Some("名稱 酒精\n琴通寧 12%\n莫希托"), html: Some(html) };
    assert_eq!(apply(Op::TableTsv, src).unwrap(), "名稱\t酒精\n**琴通寧**\t12%\n莫希托\t");
    assert_eq!(apply(Op::TableMd, src).unwrap(), "| 名稱 | 酒精 |\n| --- | --- |\n| **琴通寧** | 12% |\n| 莫希托 |  |");
}

#[test]
fn html_to_markdown_basic() {
    let html = r#"<html><body><!--StartFragment--><h2>標題 &amp; 副標</h2><p>一段<b>粗體</b>、<em>斜體</em>和 <a href="https://a.tw/x y">連結</a>。<br>第二行&nbsp;有 <code>a&lt;b</code></p>
<ul><li>一<ul><li>一之一</li></ul></li><li>二</li></ul><ol start="3"><li>三</li><li>四</li></ol>
<blockquote><p>引用</p></blockquote><pre><code class="language-py">def f():
    return 1</code></pre><hr><img src="https://a.tw/i.png" alt="圖"><img src="data:image/png;base64,AAA"><!--EndFragment--></body></html>"#;
    assert_eq!(
        h(html),
        "## 標題 & 副標

一段**粗體**、*斜體*和 [連結](https://a.tw/x%20y)。
第二行 有 `a<b`

- 一
  - 一之一
- 二

3. 三
4. 四

> 引用

```py
def f():
    return 1
```

---

![圖](https://a.tw/i.png)"
    );
}

#[test]
fn html_google_docs_styles_and_implied_tags() {
    // Google 文件：整段包在 font-weight:normal 的 <b>，粗體是 span 的 style
    let g = r#"<meta charset="utf-8"><b style="font-weight:normal;" id="docs-internal-guid-1"><p dir="ltr"><span style="font-weight:700;">重點</span><span style="font-weight:400;"> 一般</span><span style="font-style:italic">斜</span></p></b>"#;
    assert_eq!(h(g), "**重點** 一般*斜*");
    // 沒寫結束標籤的 p、li
    assert_eq!(h("<p>a<p>b<ul><li>x<li>y</ul>"), "a\n\nb\n\n- x\n- y");
    // script、style 不輸出
    assert_eq!(h("<style>p{}</style><script>alert(1)</script><p>只有這個</p>"), "只有這個");
}

#[test]
fn html_md_only_when_it_adds_something() {
    // 富文本只有純文字時不出現
    let src = Source { text: Some("hello world"), html: Some("<span>hello world</span>") };
    assert!(!ids(src).contains(&"html_md".to_string()));
    let src = Source { text: Some("hello world"), html: Some("<b>hello</b> world") };
    assert!(ids(src).contains(&"html_md".to_string()));
    // 沒有 HTML 不出現
    assert!(apply(Op::HtmlMd, Source { text: Some("x"), html: None }).is_err());
}

#[test]
fn options_for_plain_prose_and_size_limit() {
    let o = ids(Source { text: Some("就一句話"), html: None });
    assert!(o.is_empty(), "{o:?}");
    let o = ids(Source { text: Some("第一行\n第二行"), html: None });
    assert_eq!(o, vec!["join".to_string()]);
    let big = "a\n".repeat(MAX_BYTES);
    assert!(ids(Source { text: Some(&big), html: None }).is_empty());
    assert!(apply(Op::Join, Source { text: Some(&big), html: None }).unwrap_err().contains("2 MB"));
    // 只差結尾換行不出現「去掉多餘空白」；表格的富文本轉 Markdown 和轉 Markdown 表格一樣，只留一個
    let src = Source { text: Some("品名\t價格\n琴酒\t800\n"), html: Some("<table><tr><td>品名</td><td>價格</td></tr><tr><td>琴酒</td><td>800</td></tr></table>") };
    assert_eq!(ids(src), vec!["join", "table_md", "table_csv"]);
    for op in ALL {
        assert_eq!(Op::parse(op.id()), Some(op));
    }
}
