# Collector Host と IPC

## 起動と停止

Windows で `cargo run -p vrmetrics-cli` を実行する。Ctrl+C または Ctrl+Break で停止する。短い検証には `cargo run -p vrmetrics-cli -- --run-for 10` を使う。サービス登録や管理者権限は不要。CLI が収集を所有する。Phase 4 の GUI は明示操作で起動・停止・再起動できる。stdout に指標を出力せず、ログは stderr に送る。

Phase 8 の [HTTP Metrics Exporter](ARCHITECTURE.md) は未実装。2026-12-18 10:09 JST に Windows 実機で `127.0.0.1:9800` の TCP 排他待ち受けに成功し、直後に解放した。確認時点でこのアドレスに競合はなかった。ポート使用中の Collector 継続試験は Phase 8 で行う。

## 収集と障害分離

- 1 Collector に1スレッド。初回は即時、その後は1秒周期。現在は [SystemCollector](SYSTEM_COLLECTOR.md) の CPU・メモリ・物理ディスク・NIC・[GPU](GPU_COLLECTOR.md) を別々に実行する。取得時刻は Unix epoch ナノ秒。
- 共有キューは16バッチ。満杯なら新着バッチを破棄し dropped を加算する。収集側は送信待ちしない。
- Host だけが Snapshot を更新する。sequence は更新・失効ごとに増え、プロセス再起動でリセットする。直近の成功から3秒で Stale とし値を消す。非有限値は除外する。
- 取得エラーは Failed として次周期に再試行する。panic は当該ワーカーだけを停止する。プロセス全体の abort、メモリ破壊は対象外。停止時は全ワーカーを起こし、合計2秒を上限に終了を待つ。
- `cargo test --workspace` の lifecycle は CLI の子プロセスを起動し、テスト自身が起動した PID だけを強制終了する。Debug 版の lifecycle と GUI 試験は PID 別の検証用パイプを使用する。Release 版では検証用の名前を無効化する。

## Named Pipe v1

ローカル専用の送信パイプ。Windows のプロセストークンからユーザー SID を取得し、名前をロールと SID で分離する。同一 SID にだけ許可する保護 DACL、明示的な所有者、リモート接続拒否、先頭インスタンス限定を組み合わせる。クライアントは偽装を許可せず、所有者 SID を照合する。異なるユーザーによる先取りは起動失敗となる。同じ Windows アカウント内のプロセス相互の認証は行わない。

1接続で1メッセージ。先頭4バイトが ASCII の VRMS、次の1バイトが版番号 1、残りが UTF-8 JSON の Snapshot。メッセージ境界はパイプが保持し、合計上限は 65,536 バイト。未知の版、壊れた JSON、上限超過は採用しない。Host は50 ms 間隔で非ブロッキング処理し、送信後350 ms で接続を解放する。クライアントの受信待ちは500 ms。GUI が切断しても次の収集は継続する。

## Phase 4 の制御

Snapshot は従来どおり読み取り専用。別の stop ロールのローカル Named Pipe に同じ SID 制限を適用する。GUI は所有者を照合し、接続先 PID の同期待機ハンドルを開き、4バイトの `STOP` を送る。Collector は非ブロッキングで確認して通常の終了処理に入る。終了を5秒以内に確認できない場合は強制終了せず、再起動も中止する。制御口の作成失敗時も収集は続ける。制御口のない初期の版は CLI で停止してから更新する。

## Phase 6 の更新と復旧

- GUI は同じディレクトリの `vrmetrics-cli.exe` を使用する。Settings、互換性警告、操作失敗時の Launch target と stderr で絶対パスを確認できる。Start は互換性がある既存 Collector を再利用する。
- Restart は停止前に候補の `--check-compatibility VERSION CAPABILITY...` を実行する。Snapshot と共通の機能一覧に `steamvr_present` と `steamvr_diagnostics` を含む。旧バイナリが照合コマンドに未対応、機能不足、または4秒以内に応答しない場合は稼働中の Collector を残し、ペアの更新を促す。
- Snapshot と stop の所有者 SID とサーバー PID を照合する。STOP 後に接続先の終了を待ち、両パイプが消えたことを追加で最大2秒確認する。他のプロセスが占有した場合は起動を中止する。プロセス名を使った一括終了はしない。
- 起動後は約6秒間、瞬間的なパイプ競合や機能不一致を再試行する。新しい PID から必要な機能を含む Snapshot を受けたときに表示を置き換える。処理中は操作を受け付けず、前の読み取り結果を破棄する。

### 更新試験

実機報告は互換性検出 PASS、Restart 復旧 FAIL。通常の Release ディレクトリに旧 CLI が残り、新 GUI と同じ 0.1.0 でも `steamvr_present` が欠けていた。最新ペアの別ディレクトリへのビルドだけでは GUI の起動先は変わらない。

旧版（5f3538e）の Debug CLI を別の作業ツリーと別の target でビルドする。新版のルートから `./scripts/collector-upgrade.ps1 -LegacyCli <旧版の絶対パス>` を実行する。Release バイナリは試験用パイプを使用しないため指定しない。

- 旧候補の拒否と旧プロセスの維持、新候補による協調停止・起動、再利用、停止後の解放を隔離パイプで確認。Debug GUI の自動試験でも旧版警告から Collector running に復帰し、再停止・起動・GUI 終了後の収集継続を確認した。
- 実機の通常 Release パスで起動した新 PID の機能一覧を確認。検証ツールから起動したプロセスはその後終了し、原因未特定。独立起動した新版で GUI の Connected を確認した。修正後の手動ボタン操作と SteamVR 接続中の復旧は未確認。

## Phase 2 最終 QA

ユーザーによる Windows 実機 QA は全7項目 PASS。PR #4 を 4a4e891 で main に統合。以下は Phase 2 時点の実装・試験記録。

## GPUI と実機検証

`cargo run -p vrmetrics-desktop` で起動する。GUI の二重起動は同じ SID の desktop 専用パイプで拒否する。Collector の起動や停止は行わない。バックグラウンドで受信し、完了から1秒後に再試行する。接続が切れた場合は前回の表示値を破棄する。Overview は RAM、System は RAM と Commit を GiB で表示する。

リポジトリ直下で `cargo build --workspace` の後、他の VRMetrics プロセスがない状態で Windows PowerShell から `./scripts/phase2-smoke.ps1` を実行する。テストが起動したプロセスに限り強制終了を含む。ログは target/debug 内。

Windows 実機で次を確認した。

- GUI 先行起動、ウィンドウ応答、GUI の二重起動拒否。
- Collector 起動後の接続、強制終了による切断、再起動時の自動再接続を GUI の stderr で確認。
- GUI 通常終了（終了コード 0）と強制終了の後、同じ Collector へ再起動した GUI が接続。
- GUI の stdout は全試行で空。CLI の時間指定終了と強制終了後の再起動は lifecycle テストで検証。
- 実パイプの DACL を読み戻し、対象 SID の許可 ACE 1件を確認。別ユーザーでの実接続、Ctrl+C の手動入力、画面上の数値の目視照合、長時間の連続運用は未検証。

## 依存

既存のロックファイルにある serde、serde_json、windows-sys、windows を直接利用。いずれも MIT または Apache-2.0。2026年12月の上流更新と Windows ビルドを確認した。GPUI は desktop のみ。
