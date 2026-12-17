# GPUI PoC

公式 GPUI 0.3.0 と gpui_platform 0.3.0 を固定。[GPUI Kit](https://github.com/longbridge/gpui-kit) 1.0.0（Apache-2.0、2026-12-17 に更新を確認）の gpui-pre のみ有効化。標準部品集とアセットは未使用。Collectorとは独立したプロセスであり、画面は仮表示。メトリクスの捏造はしない。

参考: https://gpui.rs/docs/

## Windows QA

- cargo build -p vrmetrics-desktop
- cargo run -p vrmetrics-desktop
- 起動、リサイズ、100/125/150% DPI、閉じるとプロセス終了
- Releaseビルドでidle CPU/GPU/RAMを記録（初回は基準値測定、合格閾値は後続で決定）
- Cargo.lockを更新・commitする

PR #2 の CI は両方成功。1.2 の Windows Debug でウィンドウ生成・応答・通常終了を確認。その後、ユーザーによる Phase 1 GUI 実機 QA は全10項目 PASS。PR #3 を a50e452 で main に統合。
