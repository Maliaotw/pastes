"""格式相容的模擬情境：各 App 複製時實際會放上剪貼簿的格式組合（App 私有格式用假的二進位內容）。

    python3 format_cases.py <圖片資料夾>   產生 <圖片資料夾>/json/*.json，給 pbtool load 用
圖片資料夾要有 a.png a.tiff a.gif a.jpg a.pdf b.png（可以用 sips 從 fixtures 的 PNG 轉）。
"""
import base64, json, os, sys
F = sys.argv[1]
def t(s): return {"text": s}
def f(p): return {"file": os.path.join(F, p)}
def b(n, seed): return {"b64": base64.b64encode(bytes((i * seed + 7) % 256 for i in range(n))).decode()}
tsv = "品項\t數量\t單價\n咖啡豆\t3\t450\n濾紙\t10\t2.5\n"
table = "<table><tr><td><b>品項</b></td><td>數量</td><td>單價</td></tr><tr><td>咖啡豆</td><td style='text-align:right'>3</td><td>450</td></tr><tr><td>濾紙</td><td>10</td><td>2.5</td></tr></table>"
rtf = r"{\rtf1\ansi\ansicpg1252\cocoartf2822 {\fonttbl\f0\fswiss Helvetica;} \f0\b 品項\b0 \tab 數量\par}"
code = "def total(items):\n\treturn sum(i.qty * i.price for i in items)  \r\n"
S = {
 "01 Excel 儲存格": [{"public.utf8-plain-text": t(tsv + "excel"), "public.utf16-external-plain-text": b(120, 3), "public.html": t(table + "<!--excel-->"),
    "public.rtf": t(rtf + "x"), "com.microsoft.Biff12": b(4000, 5), "com.microsoft.XML-Spreadsheet": t("<?xml version='1.0'?><Workbook/>"),
    "com.microsoft.Link-Source": b(300, 11), "public.png": f("b.png"), "com.adobe.pdf": f("a.pdf")}],
 "02 Numbers 表格": [{"public.utf8-plain-text": t(tsv + "numbers"), "public.html": t(table + "<!--numbers-->"), "public.rtf": t(rtf + "n"),
    "com.apple.iWork.TSPNativeData": b(9000, 7), "com.apple.iWork.TSPNativeMetadata": b(500, 13), "com.apple.iWork.TSPDescription": t("table"),
    "public.tiff": f("a.tiff"), "com.adobe.pdf": f("a.pdf")}],
 "03 Google 試算表（Chrome）": [{"public.utf8-plain-text": t(tsv + "gsheets"), "public.html": t("<google-sheets-html-origin>" + table + "</google-sheets-html-origin>"),
    "org.chromium.web-custom-data": b(200, 17), "org.chromium.source-url": t("https://docs.google.com/spreadsheets/d/x")}],
 "04 VS Code 程式碼": [{"public.utf8-plain-text": t(code), "public.html": t("<div style='color:#d4d4d4'><span style='color:#569cd6'>def</span> total(items):</div>"),
    "org.chromium.web-custom-data": t('{"version":1,"isFromEmptySelection":false,"multicursorText":null,"mode":"python"}')}],
 "05 純文字程式碼（Tab、行尾空白、CRLF）": [{"public.utf8-plain-text": t("SELECT *\r\n\tFROM t  \r\n\tWHERE a = 1;\t\r\n")}],
 "06 Word 段落": [{"public.utf8-plain-text": t("報告第一段，粗體與表格。"), "public.rtf": t(rtf + "word"), "public.html": t("<p><b>報告</b>第一段</p>" + table),
    "com.apple.flat-rtfd": b(6000, 19), "com.microsoft.Word.Document.8": b(3000, 23), "public.png": f("b.png"), "com.adobe.pdf": f("a.pdf")}],
 "07 備忘錄／TextEdit 含圖": [{"public.utf8-plain-text": t("會議紀錄\n￼\n下一步"), "com.apple.flat-rtfd": b(20000, 29), "public.rtf": t(rtf + "notes"),
    "public.html": t("<p>會議紀錄</p><img src='x.png'><p>下一步</p>"), "com.apple.notes.richtext": b(800, 31)}],
 "08 網頁選取（Safari）": [{"public.utf8-plain-text": t("文章標題 段落內容"), "public.html": t("<h1>文章標題</h1><p>段落<a href='https://e.com'>內容</a></p>"),
    "com.apple.webarchive": b(5000, 37), "public.rtf": t(rtf + "web")}],
 "09 兩張圖片（預覽程式多選）": [{"public.tiff": f("a.tiff"), "public.png": f("a.png")}, {"public.png": f("b.png")}],
 "10 GIF（瀏覽器拷貝影像）": [{"com.compuserve.gif": f("a.gif"), "public.tiff": f("a.tiff"), "public.url": t("https://e.com/a.gif"), "public.utf8-plain-text": t("https://e.com/a.gif")}],
 "11 JPEG 照片": [{"public.jpeg": f("a.jpg")}],
 "12 PDF 向量圖（Keynote 圖形）": [{"com.adobe.pdf": f("a.pdf"), "public.png": f("a.png"), "com.apple.iWork.TSPNativeData": b(3000, 41)}],
 "13 Figma 圖層": [{"public.html": t("<meta charset='utf-8'><span data-metadata='<!--(figmeta)x(/figmeta)-->'></span>"), "public.utf8-plain-text": t("Frame 1")}],
 "14 網址（Safari 網址列）": [{"public.url": t("https://example.com/p?q=1"), "public.url-name": t("範例頁"), "public.utf8-plain-text": t("https://example.com/p?q=1")}],
}
os.makedirs(os.path.join(F, "json"), exist_ok=True)
for name, items in S.items():
    json.dump(items, open(os.path.join(F, "json", name + ".json"), "w"), ensure_ascii=False)
print(len(S))
