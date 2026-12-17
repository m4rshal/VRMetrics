# VRMetrics

Windows 11向けのSteamVR汎用パフォーマンス・テレメトリ収集ツール。Rust / GPUIで新規開発する。VRChat固有機能は任意のIntegrationとして提供予定。

旧C#版: https://github.com/m4rshal/VRCMetrics

## 開発状況
Pre-Alpha。Windows で CPU・メモリ・物理ディスク・NIC を既定1秒周期で収集し、ユーザー別 Named Pipe で公開する。[起動と停止、IPC 仕様](docs/COLLECTOR_HOST.md)

## 開発
```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -p vrmetrics-cli
```
別の端末で `cargo run -p vrmetrics-desktop` を実行すると、Overview に主要指標、System に論理 CPU とデバイス別の値を表示する。[収集仕様と比較結果](docs/SYSTEM_COLLECTOR.md) を参照。起動順は任意。GUI を閉じても Collector は継続する。Collector の終了は Ctrl+C。stdout は Line Protocol 専用。

[Architecture](docs/ARCHITECTURE.md) / [Metrics](docs/METRICS.md) / [Roadmap](docs/ROADMAP.md)

## Phase 1 の実機検証
- [Windows システム指標](docs/SYSTEM_POC.md)
- [SteamVR 接続とフレームタイミング](docs/OPENVR_POC.md)
- [デスクトップ負荷の計測結果と手順](docs/BENCHMARK.md)

診断用 example は stderr に出力する。常駐 Collector と独立した単発診断に使用する。
