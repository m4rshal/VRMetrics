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
- P95 / P99: 1 秒窓の P95 / P99 を平均せず、固定幅ヒストグラム（0.05ms 刻み、0〜100ms）を窓ごとに加算して求める。精度は ±0.025ms。100ms を超える値は上限値として扱う。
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

## 未検証項目（実機が必要。PASS 扱いしない）

- SteamVR 起動中の実アプリケーションでのセッション開始・終了・切り替え
- PID 再利用の実機での挙動、GPU Process Memory の PDH 名が実機で一致するか
- Collector の異常終了（強制終了）後の `Interrupted` 復元
- 長時間（数時間）の動作と履歴の上限、Collector の負荷計測（release）
- GUI の Sessions 画面の表示確認、履歴削除の確認ダイアログ操作
