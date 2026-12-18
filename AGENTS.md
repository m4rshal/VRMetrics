# 開発規則
- 日本語のドキュメントとConventional Commits（英語type、日本語summary）。
- mainは検証済み基準。短命なfeat/fix/test/docsブランチとPRを使用。
- 他Agentの変更を破棄しない。調査は並列、競合する実装は直列。
- cargo fmt、clippy、testを実行し、未検証項目を明記する。
- 精度、低負荷、障害分離、保守性を優先。取得不能値は欠損としゼロで代用しない。
- stdout にメトリクスを出力しない。ログと診断は stderr に出す。
- 外部連携は Phase 8 の HTTP Metrics Exporter（Pull、Prometheus Text Format）に一本化する。InfluxDB へ直接接続しない。
- Exporter は既定無効、127.0.0.1:9800。LAN 公開は明示設定時のみ。Snapshot Store を読み、要求時の再収集は禁止。ポート競合で Collector を停止させない。
- 個人利用を優先し、マルチユーザー対応は主要機能の完成後に進める。
- VRChatを起動条件にしない。VRChat固有処理はオプション。
- GPUIはdesktopに隔離し、Collectorに描画依存を持ち込まない。
- 認証情報を平文保存・ログ出力しない。Windows API/FFIのunsafeは限定し安全条件を記載。
- 新規依存のライセンス、保守状況、Windows互換性を確認。実機計測は結果を捏造しない。

## Releaseビルド運用ルール
- 標準ビルド先は `target/release` とする。実機QA前は `cargo build --release --workspace --target-dir target` でGUIとCollectorを同一コミットからビルドする。
- 別targetディレクトリでのビルドは隔離検証用途に限定する。実機QAへ引き渡す前に標準ビルド先の両実行ファイルを更新し、起動先とCapabilitiesを確認する。
- 実行中のプロセスによるファイルロックで更新できない場合は、無断停止せずユーザーに明示し、標準Release未更新として報告する。
- GUI単体の更新や別targetでのビルド成功を標準Release版の更新完了として扱わない。
- ビルド失敗時や互換性警告が残る場合は実機QAを開始せず、GUIとCollectorの起動パス・ビルド状態を照合する。
