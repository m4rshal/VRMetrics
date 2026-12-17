# Architecture

Windows 11 x64 / Rust / GPUI。旧C#版は仕様参照のみ。

Collectorプロセス → bounded queue → aggregation → local snapshot / Influx Line Protocol → Telegraf → InfluxDB。
GPUI と Collector は別プロセス。[Collector Host と IPC](COLLECTOR_HOST.md) を参照。トレイ常駐時は描画不要。CLI/desktopの二重収集を防止し、GUI終了・異常終了でも収集継続。IPCは同一ユーザーACL、バージョン付きメッセージ、最大サイズ制限を設ける。外部DBは任意。

## Collector
System (Win32/PDH), GPU (DXGI/PDH + vendor extensions), Process (PID), SteamVR (OpenVR compositor), Hardware (任意センサー提供元)。
VRChat Integrationは独立・既定無効。SteamVRのattach/detachとアプリセッションを別管理する。

1秒周期を基本とし、SteamVRは重複frame indexを除去して1秒窓で集約する。欠損・非有限値は保存しない。収集不能はCollector単位で隔離。キュー上限とドロップ数を定義し、停止は協調的に行う。

GPUIとOpenVRの依存バージョン・Windows実機負荷はPoCで決定。トークン保管はDPAPIまたはOS資格情報ストア、Telegrafの秘密情報は設定ファイルへ不用意に展開しない。
