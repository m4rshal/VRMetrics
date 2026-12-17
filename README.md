# VRMetrics

Windows 11向けのSteamVR汎用パフォーマンス・テレメトリ収集ツール。Rust / GPUIで新規開発する。VRChat固有機能は任意のIntegrationとして提供予定。

旧C#版: https://github.com/m4rshal/VRCMetrics

## 開発状況
Pre-Alpha。現在は共通モデル、Collectorインターフェース、Line Protocol出力の基盤。cargo run -p vrmetrics-desktop で UI プレビューを起動。Collector との IPC は未実装。

## 開発
```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -p vrmetrics-cli
```
CLIは現時点では起動確認のみ（stdoutにはメトリクス以外を出さない）。

[Architecture](docs/ARCHITECTURE.md) / [Metrics](docs/METRICS.md) / [Roadmap](docs/ROADMAP.md)

## Phase 1 の実機検証
- [Windows システム指標](docs/SYSTEM_POC.md)
- [SteamVR 接続とフレームタイミング](docs/OPENVR_POC.md)
- [デスクトップ負荷の計測結果と手順](docs/BENCHMARK.md)

診断用 example は stderr に出力する。UI へのデータ転送は Phase 2 以降。
