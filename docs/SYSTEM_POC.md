# Windows 取得検証（Phase 1.3 時点）

Phase 3 で診断例と常駐 Collector の実装を共通化した。[現在の仕様と試験結果](SYSTEM_COLLECTOR.md) を参照。

Windows x64 で `cargo run -p vrmetrics-cli --example system` を実行する。約1秒の単発診断で、取得した値だけを stderr に出す。通常の CLI には組み込まない。windows-rs 0.62.2（MIT / Apache-2.0、Microsoft の更新を2026-12-17確認）を開発依存に限定した。

[旧版のマッピング](https://github.com/m4rshal/VRCMetrics/blob/HEAD/src/VRCMetrics/Collectors/System/SystemMetricMapper.cs) に合わせ、容量は bytes、転送は bytes/s、使用率は % とする。

|対象|今回の取得範囲|旧版との差|
|---|---|---|
|CPU|PDH Processor 合計の cpu_usage_pct|コア別なし|
|RAM / Commit|GetPerformanceInfo のページ数をバイト換算。RAM 合計・使用、Commit 使用・上限|RAM 空き・比率は出力しない|
|Pagefile|EnumPageFilesW の TotalInUse 合計|Commit と独立に計測|
|Disk|PDH PhysicalDisk 合計の読み書き転送量と IOPS|個別ディスク、稼働率、遅延なし|
|Network|GetIfTable2 の受送信バイト差分を実経過秒で除算|LUID 別、パケット数なし。仮想層を含むため合算禁止|

2026-12-17 実機で全系統の値を確認。例として RAM 合計 68,640,649,216 bytes、Commit 使用 38,022,287,360 bytes、Pagefile 使用 724,484,096 bytes。同時計測による精度比較、長期安定性、再起動をまたぐ識別は未検証。
