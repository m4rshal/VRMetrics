# Process / Session Collector

Phase 7 の仕様。SteamVR の描画アプリケーション（フォーカスを持つプロセス）を 1 秒周期で観測し、セッションを記録する。

## Process Collector

- 対象: `VRCompositor` の現在のフォーカスプロセス（`GetCurrentSceneFocusProcess`）。0 の場合は対象なし。`steamtours.exe`（SteamVR Home）は `kind = SteamVR Home` として別扱いし、セッションを作らない。
- 識別: PID と「プロセス開始時刻（FILETIME）」の組。PID が再利用された場合は別プロセスとして扱い、前のセッションを終了する（`Process exited`）。
- 値: 実行ファイル名、CPU 使用率（前回との差分。初回は欠損）、Working Set、Private Usage、GPU Process Memory（PDH の `Dedicated Usage` / `Shared Usage`、PID 単位で合算）。
- 終了したプロセスの値は採用しない。取得できない値は欠損として省略する。

## Session Manager

- セッション開始: 対象プロセスが HMD 接続中に変化したとき。ID は開始時刻・Collector PID・開始時刻キーから生成。
- 終了理由: `Application changed` / `HMD disconnected` / `Process exited` / `Process unavailable` / `Scene ended` / `Home` / `SteamVR timeout` / `Collector stopped` / `Interrupted`（異常終了からの復元）。
- 平均 FPS: 窓ごとのフレーム番号増分 ÷ SteamVR 時刻増分を、セッション全体で合算して算出。
- CPU interval / GPU frame: 窓ごとの Min・Avg・Max をセッション全体で集約。Avg は標本数による重み付き平均。
- P95 / P99: 1 秒窓の P95 / P99 を平均せず、固定幅ヒストグラム（0.05ms 刻み、0〜100ms）を窓ごとに加算して求める。精度は ±0.025ms。100ms を超える値は範囲外として別に数え、順位が範囲外に入る分位点は欠損（Unavailable）にする。上限値に丸めて実際より小さい値を出さない。
- 最大 RAM / VRAM: 観測した Working Set / Dedicated Usage の最大値。
- Reprojection / Dropped Frames: 窓ごとの累計。

## Session History

- 保存先: `%LOCALAPPDATA%\VRMetrics\sessions.json`（テスト時は一時ディレクトリ）。
- 保存は一時ファイルへの書き込み、同期、置換（アトミック）。
- 件数上限: 50 件。新しいものから保持。
- チェックポイント: 進行中のセッションを 10 秒ごとに保存。異常終了時は次回起動時に `Interrupted` として復元する。
- 破損: 読み込みに失敗したファイルは `sessions.corrupt.json` に退避し、空の履歴から再開する。サイズ上限（256KB）・件数上限・未知フィールドを検証する。
- 履歴削除: GUI から確認付きで実行。Collector は IPC の `CLRH` 制御で受け取り、履歴をクリアする。

## Collector 能力

`process`、`sessions` を Capabilities に追加。GUI は両方を満たさない Collector を互換性なしとして警告する。

## 検証結果（2026-12-18、標準 Release、Agent 実測）

| 項目 | 結果 |
|---|---|
| 標準 Release の GUI・Collector（`target/release`） | 両方を再ビルドし起動。版 0.1.0、Capabilities に process・sessions を含む。互換性警告なし |
| 負荷（SteamVR 稼働・HMD 未接続・GUI 起動中、30 秒） | CPU 4.48%（1 コア比）、全コア比 0.28%（16 論理コア）、Working Set 約 49MB。IPC 読み取り 30/30 成功 |
| プロセス別リソース | VRChat.exe（SteamVR フォーカス）の CPU・Working Set・Private・GPU 専用・共有を取得 |
| 単体・統合テスト | 71 件成功、失敗 0。clippy（-D warnings）成功 |

負荷は IPC 読み取りスクリプトを同時に動かしたため、わずかに多く出ている可能性がある。CPU 分母は全体と 1 コアの両方で記録した。

## 未検証項目（実機が必要。PASS 扱いしない）

- SteamVR 起動中の実アプリケーションでのセッション開始・終了・切り替え
- PID 再利用の実機での挙動、GPU Process Memory の PDH 名が実機で一致するか
- Collector の異常終了（強制終了）後の `Interrupted` 復元
- 長時間（数時間）の動作と履歴の上限、Collector の負荷計測（release）
- GUI の Sessions 画面の表示確認、履歴削除の確認ダイアログ操作

## ユーザー向け最終 QA 手順（実機）

前提: 既存の GUI と Collector は終了済み。SteamVR と HMD を用意する。VRMetrics は標準の `target\release` から起動する。

```powershell
Get-CimInstance Win32_Process | Where-Object { $_.Name -match '^vrmetrics' } | Select-Object ProcessId, Name, ExecutablePath
.\target\release\vrmetrics-desktop.exe
```

起動パスが `E:\repos\VRMetrics\target\release` 以外の場合は停止して、標準 Release から起動し直す。

1. **セッション開始**: SteamVR で VR アプリを起動する。Sessions 画面の Active session にアプリ名と経過時間が表示され、経過時間が増えること。Average FPS が有限値になること。
2. **セッション終了**: アプリを終了する。Session history に終了理由（`Process exited` など）が追加されること。
3. **切り替え**: アプリ A の実行中に別のアプリ B へ切り替える。A が `Application changed` で履歴へ入り、B が Active になること。
4. **統計の妥当性**: 同じ時間帯の SteamVR の Frame Timing（SteamVR の統計表示など）と、Average FPS・CPU / GPU Frametime の平均・P95 / P99 を比べる。差が大きい場合は報告する。
5. **履歴削除**: Sessions で Clear history を押し、確認ボタンを押す。履歴が空になること。キャンセルで消えないこと。
6. **Collector 再起動の保持**: 履歴が 1 件以上ある状態で GUI の Restart collector を実行する。履歴が残ること。
7. **異常終了の復元**: アクティブなセッションの実行中に、Collector（`vrmetrics-cli.exe`）だけを強制終了する。再起動後、そのセッションが `Interrupted` として履歴に出ること。強制終了は VRMetrics の Collector に限る。SteamVR・VRChat は止めない。
8. **負荷**: SteamVR 稼働中、VR アプリ実行中の Collector CPU（タスクマネージャー）を記録する。
9. **IPC**: GUI の Overview で Offline / Connected が繰り返し切り替わらないこと。

結果は PASS / FAIL / 未検証 / 対象外で記録する。
