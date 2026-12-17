# Collector Host と IPC

## 起動と停止

Windows で `cargo run -p vrmetrics-cli` を実行する。Ctrl+C または Ctrl+Break で停止する。短い検証には `cargo run -p vrmetrics-cli -- --run-for 10` を使う。サービス登録や管理者権限は不要。CLI が収集を所有し、GUI からは停止できない。stdout は Line Protocol 用に予約し、現段階では出力しない。

## 収集と障害分離

- 1 Collector に1スレッド。初回は即時、その後は1秒周期。現在の実データは GetPerformanceInfo による RAM 使用量と Commit 使用量。取得時刻は Unix epoch ナノ秒。
- 共有キューは16バッチ。満杯なら新着バッチを破棄し dropped を加算する。収集側は送信待ちしない。
- Host だけが Snapshot を更新する。sequence は更新・失効ごとに増え、プロセス再起動でリセットする。直近の成功から3秒で Stale とし値を消す。非有限値は除外する。
- 取得エラーは Failed として次周期に再試行する。panic は当該ワーカーだけを停止する。プロセス全体の abort、メモリ破壊は対象外。停止時は全ワーカーを起こし、合計2秒を上限に終了を待つ。
- `cargo test --workspace` の lifecycle は CLI の子プロセスを起動し、テスト自身が起動した PID だけを強制終了する。通常の Collector と同じユーザー別パイプを使うため、テスト前に同一ユーザーの Collector を終了しておく。

## Named Pipe v1

ローカル専用の送信パイプ。Windows のプロセストークンからユーザー SID を取得し、名前をロールと SID で分離する。同一 SID にだけ許可する保護 DACL、明示的な所有者、リモート接続拒否、先頭インスタンス限定を組み合わせる。クライアントは偽装を許可せず、所有者 SID を照合する。異なるユーザーによる先取りは起動失敗となる。同じ Windows アカウント内のプロセス相互の認証は行わない。

1接続で1メッセージ。先頭4バイトが ASCII の VRMS、次の1バイトが版番号 1、残りが UTF-8 JSON の Snapshot。メッセージ境界はパイプが保持し、合計上限は 65,536 バイト。未知の版、壊れた JSON、上限超過は採用しない。Host は50 ms 間隔で非ブロッキング処理し、送信後350 ms で接続を解放する。クライアントの受信待ちは500 ms。GUI が切断しても次の収集は継続する。

## 依存

既存のロックファイルにある serde、serde_json、windows-sys、windows を直接利用。いずれも MIT または Apache-2.0。2026年12月の上流更新と Windows ビルドを確認した。GPUI は desktop のみ。
