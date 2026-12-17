# GPUI PoC

公式 GPUI 0.3.0 と gpui_platform 0.3.0 を固定。GPUI Kitは後続で検証する。Collectorとは独立したプロセスであり、画面は仮表示。メトリクスの捏造はしない。

参考: https://gpui.rs/docs/

## Windows QA

- cargo build -p vrmetrics-desktop
- cargo run -p vrmetrics-desktop
- 起動、リサイズ、100/125/150% DPI、閉じるとプロセス終了
- Releaseビルドでidle CPU/GPU/RAMを記録（初回は基準値測定、合格閾値は後続で決定）
- Cargo.lockを更新・commitする

CI成功・実機起動は未確認。
