# SystemCollector

Phase 3 最終実機 QA は全項目 PASS（ユーザー報告）。PR #5 は ee90831 に統合済み。以下の計測記録の検証範囲は各試験時点のもの。

## 取得と表示

Windows x64。Phase 1 の診断例と常駐版で同じコードを使う。4つのワーカーが別々に1秒周期で収集し、既存の16バッチキューと Snapshot Store に送る。取得時刻は各行の Unix epoch ナノ秒で、4系統の同時取得は保証しない。

|系統|取得元と識別|計算・欠損条件|
|---|---|---|
|CPU|PDH Processor Information の % Processor Time。全体とグループ番号・論理 CPU 番号の組|初回は差分の基準。グループ小計を省き、全体は _Total を採用|
|メモリ|GetPerformanceInfo、EnumPageFilesW|物理使用量は合計から利用可能分を引く。Commit とページファイルは独立。全ページファイルの使用ページ数と容量を合計し、容量ゼロや列挙失敗時は欠損|
|ディスク|PDH PhysicalDisk のインスタンス名（ディスク番号とドライブ文字等）|読み書き別の B/s、IOPS、平均秒を ms に変換。操作のない方向の遅延は欠損。Active は 100 − Idle %|
|NIC|GetIfTable2 の LUID と表示名。HardwareInterface が有効な行から FilterInterface と IfOperStatusNotPresent を除外。リンクダウンだけでは除外しない|単一宛先と非単一宛先パケットを方向別に合算。バイト・パケット差分を実経過秒で割る。新規 NIC、逆行したカウンターは差分が取れるまで欠損|

PDH のワイルドカード配列と NIC 表を各周期に読み直し、前回のデバイス一覧を置き換える。PDH は初回を捨て、登録できなかったカウンターは再試行する。無効な値はフィールド単位で省く。クエリ障害では当該系統だけを再初期化する。デバイス名と LUID は再起動をまたいだ恒久 ID ではない。

Phase 4 の [Overview](DASHBOARD.md) は C: と任意の Secondary を物理ディスクに対応付ける。Phase 3 の合計表示は廃止した。ネットワークは物理 NIC のうち、送受信合計が最大の1インターフェースを明示する。System は論理 CPU、ディスク、NIC の各行を表示する。切断時、取得失敗時、3秒間更新されず Stale になった場合は値を残さず Unavailable とする。

## 再現

```powershell
cargo build --workspace
cargo run -p vrmetrics-cli --example system
# 稼働中の Collector から読む場合
cargo run -p vrmetrics-cli --example system -- --snapshot
# GUI の起動・通常終了・強制終了と Collector の再接続
./scripts/phase2-smoke.ps1
```

診断出力は stderr。接続先のパイプは同一ユーザー限定で、1接続1メッセージ、上限64 KiB。GUI と診断クライアントが同時に接続すると一時的に競合する。Debug 版のみ、両端で同じ数値の環境変数 VRMETRICS_TEST_ID を設定すると試験用パイプに分離できる。

## Windows 実機比較（2026-12-17）

Debug 版で論理 CPU 16個、物理ディスク6台、4系統の IPC 受信を確認。Performance Monitor と同じカウンターを PowerShell の Get-Counter で1秒間隔で60回取得し、各回の直後に検証用 Collector の最新 Snapshot を読んだ。表は各60点の平均。ディスクは全デバイス合計、NIC は同じ有線アダプター1台を比較した。

|指標|Collector|Performance Monitor|
|---|---:|---:|
|CPU %|24.71|25.23|
|RAM 利用可能 bytes|36,499,304,038|36,498,740,702|
|Commit 使用 bytes|42,455,879,543|42,465,864,567|
|Commit 上限 bytes|73,204,051,968|73,204,051,968|
|Disk 読み取り B/s|464,488|442,774|
|Disk 書き込み B/s|1,393,661|1,349,977|
|Disk 読み取り IOPS|6.93|6.77|
|Disk 書き込み IOPS|60.65|60.80|
|NIC 受信 B/s|22,481|21,606|
|NIC 送信 B/s|14,623|14,321|

CPU の平均差は約0.51ポイント。ディスク読み取りは平均約4.9%高かった。計測区間は非同期で、負荷変動の影響を含む。PDH を共有する値もあり、独立した精度保証や合否判定には使わない。

約64.1秒間、検証用 Collector の CPU 時間差を経過時間と論理 CPU 数で割った全体比は **0.0107%**、Working Set 平均は **13.65 MiB**。GUI、既存 Release 版、計測ツールのプロセスは集計外。短時間の参考値。

GUI 先行起動、重複起動拒否、Collector 強制終了後の再接続、GUI の通常・強制終了後の収集継続を確認した。NIC とディスクの増減は合成データで検証。物理的な抜き差しと全指標の個別照合は未検証。

## タスクマネージャーとの画面比較

ユーザー提供の同一画面で、タスクマネージャーは RAM 使用中 29.8 GB、コミット済み 39.3 / 68.2 GB、VRMetrics は RAM 29.75 GiB、Commit 39.23 GiB。表示値は近いが、更新時刻と表示桁数が異なるため厳密な一致判定は行わない。CPU は 26% に対して Unavailable で比較不能。撮影秒の情報がないため別の計測ログとの突き合わせはしていない。

Snapshot 553 で接続中でも CPU、RAM 使用率、Disk、NIC が欠損していた。稼働中の旧 Release Collector のパイプで ram_used_bytes と commit_used_bytes だけを確認した。IPC v1 の接続成立だけでは収集項目は保証されない。メモリ系統のみの状態が続くと GUI は Memory only と案内する。旧 Collector を Ctrl+C で終了してから、同じブランチの `cargo run --release -p vrmetrics-cli` を起動する。GUI は自動再接続する。

### Phase 3 Release 版の画面比較と物理 NIC の確認

提供画像の Snapshot 508、532 で CPU は順に 26.2%、31.4%（タスクマネージャーは 25%、36%）。どちらも Dropped 0。Snapshot 532 の RAM 使用量は 30.49 GiB、Commit は 40.09 GiB（同 30.5 GB、40.1 GB）。論理 CPU 16件、ディスク 0〜5 を確認。Disk 0 の表示名は D: のみで、タスクマネージャーの G: D: と異なる。I/O がない方向の遅延は Unavailable。更新時刻が同期していないため瞬時値の一致は評価していない。

変更前の IPC は16件。物理フラグだけでは不在状態のイーサネット 2 が残った。除外後の Release 版では Get-NetAdapter -Physical -IncludeHidden と同じ有線 NIC 1件で送受信を確認した。
