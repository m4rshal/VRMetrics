# Roadmap
- [x] Phase 0 初期workspace、仕様、モデル・出力基盤
- [x] 1.1 GPUI ウィンドウ起動、PR #2 の Windows CI
- [x] 1.2 UI 基盤、実機 GUI QA 全10項目 PASS
- [x] 1.3 [Windows API](SYSTEM_POC.md) の6系統を実機で取得
- [x] 1.4 OpenVR 起動・終了・再接続、Frame Timing を実機確認（OPENVR_POC.md）
- [x] 1.5 Debug / Release の表示・非表示と終了時間を実測（BENCHMARK.md）
- [x] Phase 2.1 Collector Host、bounded queue、Snapshot、Named Pipe、CLI ライフサイクル
- [x] Phase 2.2 [GPUI クライアントと再接続](COLLECTOR_HOST.md)、終了・再起動試験
- [x] Phase 2 最終実機 QA 全7項目 PASS
- [x] Phase 3.1〜3.5 CPU、Memory、Disk、Network と常駐収集
- [x] Phase 3.6 Overview と System の実測表示
- [x] Phase 3.7 [Performance Monitor 比較と負荷測定](SYSTEM_COLLECTOR.md)、再接続試験
- [x] Phase 3.7 タスクマネージャーと RAM・Commit を画面比較
- [x] Phase 3.7 Release 版 CPU の画面比較と物理 NIC の絞り込みを確認
- [ ] Phase 4 GPUI dashboard / tray
- [ ] Phase 5 GPU collector
- [ ] Phase 6 SteamVR frame timing
- [ ] Phase 7 process / session
- [ ] Phase 8 [HTTP Metrics Exporter](ARCHITECTURE.md)（HTTP Pull、Prometheus Text Format）
  - [ ] 既定無効、`127.0.0.1:9800`、アドレス・ポート変更、LAN 公開の明示設定
  - [ ] Snapshot Store を使う `GET /metrics` と `GET /health`。連続要求時も再収集しないことを検証
  - [ ] ポート競合時に収集・IPC が継続することを検証
  - [ ] Telegraf 設定サンプルと Grafana Dashboard JSON の同梱・疎通確認
- [ ] Phase 9 optional VRChat integration
- [ ] Phase 10 自己負荷測定、配布、初回release

個人利用を優先し、マルチユーザー対応は主要機能の完成後に扱う。
