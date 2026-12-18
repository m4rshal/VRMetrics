# 変更履歴

## 未リリース
- Phase 7 (進行中) — SteamVR 描画アプリのプロセス別リソース、セッション記録（平均 FPS・CPU / GPU 統計・P95 / P99・最大 RAM / VRAM・累計 Reprojection / Dropped）、ローカル履歴（50 件、アトミック保存、破損時の退避）、Sessions 画面を追加。実機 QA は未実施。
- Phase 6 — SteamVR の稼働と OpenVR の接続を分離し、エラー番号、再試行、Context 再作成と GUI 診断を追加。
- Phase 6 — Restart 前の起動候補の機能照合、終了と両パイプ解放の待機、新 PID の照合を追加。起動先を表示し、処理中の連打と警告の重複を防止。
- Phase 6 (進行中) — SteamVR Collector を本番化（OpenVR PoC から昇格）。Frame Timing の 1 秒集約（FPS・CPU / GPU / Compositor Frametime の Average・P95・P99、Reprojection・Dropped Frame を分離）、SteamVR 未起動・HMD 未接続の区別、Overview 先頭の SteamVR と詳細の300秒グラフ、Compositor FPS 推定、片眼あたりの推奨解像度を追加。CI に libclang の準備を追加。第一段階の VRChat 実機確認と第二段階の Release 負荷測定を記録。
- Phase 5 最終実機 QA は全項目 PASS（ユーザー報告）。PR #7 を main に統合（8042783）。
- Phase 5.1 — PCI ID による GPU 名の解決、元の名称と出典の表示を追加。PCI アドレス不明時の選択はセッション内に限定。
- Phase 5 — DXGI / PDH と NVIDIA NVML による GPU 収集、GPU 選択の保存、Overview と GPU 詳細、300秒グラフを追加。AMD は将来の正式対応を予定。Intel Arc / iGPU は共通指標のみで正式サポート対象外。
- Phase 4 最終実機 QA は全項目 PASS（ユーザー報告）。PR #6 を main に統合（65aefd9）。
- Phase 4 — Overview / System を2列化し、300秒グラフ、物理ディスクに対応する C: と任意ドライブの表示、トレイ格納、Collector 管理、設定保存、任意のログオン起動を追加。
- Phase 3 最終実機 QA は全項目 PASS（ユーザー報告）。PR #5 を main に統合（ee90831）。
- Phase 8 の外部連携設計を HTTP Metrics Exporter に変更。stdout への指標出力計画を廃止し、Prometheus Text Format の HTTP Pull に一本化。HTTP 機能は未実装。
- ネットワーク収集を実在する物理 NIC に限定。仮想 NIC と取り外し済みの機器を除外。
- メモリ系統だけを送る旧 Collector との接続時に GUI でバージョン確認を案内。タスクマネージャーとの画面比較を記録。
- Phase 3 — Performance Monitor の10指標と比較し、検証用 Collector の負荷を記録。機器増減・カウンター欠損の回帰テストを追加。
- Phase 3 — Overview と System に論理 CPU、メモリ、物理ディスク、インターフェースの実測値を表示。
- Phase 3 — CPU・メモリ・物理ディスク・NIC を1秒周期で個別収集し Snapshot に統合。
- Phase 2 最終実機 QA は全7項目 PASS（ユーザー実施）。
- Phase 2 — GPUI で RAM・Commit の実測表示、切断時の欠損表示、自動再接続、GUI の二重起動防止を追加。
- Phase 2 — Collector Host、メモリ収集、上限付きキュー、Snapshot、ユーザー別 Named Pipe を追加。
- Phase 1 の GUI 実機 QA 全10項目 PASS（ユーザー実施）。
- 1.5 — Debug / Release の表示・非表示と終了時間を実測（[計測結果](docs/BENCHMARK.md)）
- 1.4 — OpenVR 起動・終了・再接続、Frame Timing を実機確認（[検証結果](docs/OPENVR_POC.md)）
- 1.3 — [Windows API](docs/SYSTEM_POC.md) の6系統を実機で取得
- 1.2 — desktop に GPUI Kit と7画面のナビゲーションを追加。未接続値は Unavailable と表示。
- 1.1 — Windows 用 GPUI ウィンドウを追加。
