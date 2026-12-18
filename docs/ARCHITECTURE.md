# Architecture

Windows 11 x64 / Rust / GPUI・GPUI Kit。旧C#版は仕様参照のみ。個人利用を優先し、マルチユーザー対応は主要機能完成後に進める。

Collector 内の各ワーカーが上限付きキューに計測結果を送り、集約処理が Snapshot Store を更新する。desktop は Named Pipe 経由でスナップショットを読み取る。

GPUI と Collector は別プロセス。[Collector Host と IPC](COLLECTOR_HOST.md) を参照。トレイ常駐時は描画不要。CLI/desktopの二重収集を防止し、GUI終了・異常終了でも収集継続。IPCは同一ユーザーACL、バージョン付きメッセージ、最大サイズ制限を設ける。外部DBは任意。

[ダッシュボード](DASHBOARD.md) は表示用の300秒履歴、ドライブ対応表、通知領域、ユーザー設定を所有する。GUI からの明示的な停止要求は Snapshot とは別の制御用 Named Pipe で送る。GUI の寿命には連動させない。

## Collector
System (Win32/PDH), GPU (DXGI/PDH + vendor extensions), Process (PID), SteamVR (OpenVR compositor), Hardware (任意センサー提供元)。
VRChat Integrationは独立・既定無効。SteamVRのattach/detachとアプリセッションを別管理する。

1秒周期を基本とし、SteamVRは重複frame indexを除去して1秒窓で集約する。欠損・非有限値は保存しない。収集不能はCollector単位で隔離。キュー上限とドロップ数を定義し、停止は協調的に行う。

## GPU（Phase 5）

GPU は独立した1秒周期のワーカー。DXGI でハードウェアアダプターを列挙し、LUID で PDH のインスタンスに対応付ける。Collector で PCI ID と API 名からモデルを解決し、識別キーと表示用フィールドを分離する。GPU ごとに1行を既存の Snapshot Store に送る。GUI は既存の Named Pipe を読み、選択と履歴だけを管理する。デバイス照合と欠損処理は [GPUCollector](GPU_COLLECTOR.md) を参照。

NVIDIA（P0、正式対応）の固有処理を `gpu/nvml.rs` に分離する。NVML は NVIDIA の PCI アドレスがある場合のみ動的に読み込む。DLL やドライバーがなくても Collector の起動条件にしない。AMD（P1）は将来の正式対応を予定し、現時点は共通処理のみ。Intel Arc / iGPU は正式サポート対象外で、共通指標は排除しない。Intel 専用 API・SDK・依存は導入しない。

## HTTP Metrics Exporter（Phase 8、未実装）

外部ツールからの HTTP Pull に一本化する。GUI 用の Named Pipe は維持する。stdout にはメトリクスを出力せず、ログは stderr に送る。Collector は InfluxDB に直接接続しない。

|項目|仕様|
|---|---|
|起動|既定は無効。無効時は待ち受けない|
|待ち受け|既定は `127.0.0.1`、TCP `9800`。Bind Address と Port は変更可能。全インターフェースを含む LAN 公開は明示設定時のみ|
|`GET /metrics`|Snapshot Store の最新の計測値を Prometheus Text Format で返す。欠損値をゼロで補わない|
|`GET /health`|稼働状態を返す|
|障害時|ポート競合時は Exporter の待ち受け失敗を stderr に記録し、収集・Snapshot 更新・Named Pipe 配信を継続する|

どちらの要求でも Snapshot Store を参照し、再収集しない。リクエストの頻度にかかわらず、システム指標の既定収集周期は1秒とする。

Telegraf 用の取得設定サンプルと Grafana Dashboard JSON を同梱予定。サンプルに認証情報を含めない。トークンの保管には DPAPI または OS 資格情報ストアを使う。
