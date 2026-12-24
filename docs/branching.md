# 分支規劃：dev 與 master

日期：2026-12-24（使用者：「幫我合併吧，也規劃 dev、master」）。

## 兩條主線

| 分支 | 放什麼 | 誰改 | 怎麼進來 |
| --- | --- | --- | --- |
| `master` | **可以裝來每天用的版本**。每一次合進來都要本機驗收全過 | 不直接 commit | 只從 `dev` 開 PR 合併（合併提交，不壓成一個） |
| `dev` | 開發中、已經過單元測試的東西；下一批要上 master 的都在這 | 小修可以直接 commit | 功能分支開 PR 合進來，或直接 commit |
| `feat/<主題>`、`fix/<主題>` | 一個功能或一個修正 | 開發時 | 從 `dev` 開出來，做完開 PR 回 `dev`，合併後刪掉 |
| `v1-legacy` | 舊版 wxPython 1.0 | 不動 | — |

`stability` 是穩定期到整理功能用的分支，已經整個合進 `master`（PR #2），之後不再使用。

## 什麼時候從 dev 合到 master

1. `dev` 上 CI 全過（`ci`：Rust、前端、Python 測試；`lint`：Python 腳本）。
2. 在這台 Mac 跑 `scripts/verify/verify-local.sh`：0 fail（螢幕鎖定造成的全螢幕 skip 可以接受，要寫在 PR 裡）。
3. README「手動驗收」裡跟這批有關的項目做完。
4. 開 PR `dev → master`，標題寫這批的內容，說明附驗收結果（pass／fail／skip 數字）。合併後在 master 打標籤 `v0.<期>.<序號>`（要不要打標籤之後再定，見 spec.md 待決事項）。

## 規則

- 推 GitHub、開 PR、合併到 `master` 前先問使用者；強制推送不做。
- GitHub 上的 Mac 驗收（`verify-macos.yml`）是手動執行，只有要在乾淨的 Mac 上確認時才跑，不在這台 Mac 跑它的腳本。
- 規格與文件跟著程式一起進同一個 PR。
