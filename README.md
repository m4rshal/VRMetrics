# VRMetrics

Windows 11向けのSteamVR汎用パフォーマンス・テレメトリ収集ツール。Rust / GPUIで新規開発する。VRChat固有機能は任意のIntegrationとして提供予定。

旧C#版: https://github.com/m4rshal/VRCMetrics

## 開発状況
Pre-Alpha。Windows で CPU・メモリ・物理ディスク・NIC を既定1秒周期で収集し、ユーザー別 Named Pipe で公開する。[起動と停止、IPC 仕様](docs/COLLECTOR_HOST.md)

## ダッシュボード

`cargo build --workspace` 後に `target\debug\vrmetrics-desktop.exe` を開き、未接続なら **Start collector** を押す。GUI は同じフォルダーの `vrmetrics-cli.exe` を起動する。**Hide to tray** で格納し、通知領域のアイコンをクリックして復元する。× は GUI だけを終了する。

Overview の Primary は C: 固定。Secondary は None（初期値）または任意のローカルドライブを選べる。Settings で Windows ログオン時の自動起動を切り替えられる（既定は無効）。[グラフ、設定、動作確認](docs/DASHBOARD.md)

## 開発
```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -p vrmetrics-cli
```
別の端末で `cargo run -p vrmetrics-desktop` を実行すると、Overview に主要指標、System に論理 CPU・物理ディスク・物理 NIC 別の値を表示する。[収集仕様と比較結果](docs/SYSTEM_COLLECTOR.md) を参照。起動順は任意。GUI を閉じても Collector は継続する。Collector の終了は Ctrl+C。ログは stderr に出力する。

[Architecture](docs/ARCHITECTURE.md) / [Metrics](docs/METRICS.md) / [Roadmap](docs/ROADMAP.md)

## 外部連携（Phase 8 で実装予定）

HTTP Metrics Exporter は既定で無効とし、有効にすると `127.0.0.1:9800` で待ち受ける。外部ツールは `GET /metrics` で Prometheus Text Format の指標を取得し、`GET /health` で稼働状態を確認できる。アドレスとポートは変更可能で、LAN 公開には明示的な設定が必要となる。

外部への指標提供は HTTP Pull に一本化する。stdout への指標出力や InfluxDB への直接接続は行わない。Telegraf 設定サンプルと Grafana Dashboard JSON は Phase 8 で同梱予定。現行版は HTTP ポートを開かない。

## Phase 1 の実機検証
- [Windows システム指標](docs/SYSTEM_POC.md)
- [SteamVR 接続とフレームタイミング](docs/OPENVR_POC.md)
- [デスクトップ負荷の計測結果と手順](docs/BENCHMARK.md)

診断用 example は stderr に出力する。常駐 Collector と独立した単発診断に使用する。
