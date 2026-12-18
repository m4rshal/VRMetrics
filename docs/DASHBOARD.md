# Phase 4 ダッシュボード

## 操作

`cargo build --workspace` で GUI と Collector を同じフォルダーに作成する。GUI を単独起動して **Start collector** を押すか、起動済みの Collector に接続する。**Stop collector** は協調終了、**Restart collector** は終了を確認してから同じフォルダーの CLI を起動する。更新時は Settings の Launch target で起動先を確認し、GUI と CLI を同時に更新する。[制御パイプの仕様と新旧版の試験手順](COLLECTOR_HOST.md) を参照。

**Hide to tray** でウィンドウを隠す。通知領域の VRMetrics アイコンを左クリックすると復元する。右クリックメニューから表示、格納、GUI 終了を選べる。× と Exit dashboard は Collector を停止しない。アイコン登録に失敗した場合は格納ボタンを表示しない。

Settings のログオン起動は初期値 Off。On にすると現在のユーザーの `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` に VRMetrics という名前で引用符付きの GUI パスと `--login` を登録し、ログオン時に GUI が Collector も起動する。Off で当該値を削除する。配置場所を変える場合は一度 Off にし、新しい場所で再度 On にする。

## 表示と履歴

Overview と System の上部で CPU と RAM 使用率、ディスク稼働率、最も送受信量の大きい物理 NIC の RX / TX を表示する。NIC は時点ごとに選び直す。縦軸上限は使用率が100%、通信量は表示期間の最大値（目盛りの下限 1 B/s）。横軸は右端が最新、左端が5分前。起動直後は右側から埋まる。

GUI が約1秒ごとに Snapshot を読み、単調時計による直近300秒、最大300点をメモリ上のリングバッファに保持する。欠損点と2秒以上の空白は線で結ばない。格納・最小化中も履歴取得は継続し、定期的な描画要求を止める。履歴は GUI 終了時に破棄する。

### ディスク

- Primary は C: 固定。Secondary は None が初期値。Overview または Settings で C: 以外のローカル固定・リムーバブルドライブを選べる。選択変更時は Secondary の履歴だけを消す。
- `HKCU\Software\VRMetrics` の Secondary にドライブ文字を保存し、None で削除する。切断中は選択を残して Unavailable とし、同じ文字で復帰すると再表示する。機器のシリアル番号には追従しない。
- GUI のバックグラウンド処理で約3秒ごとに `IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS` を照会し、単一 extent のディスク番号を PDH インスタンス先頭の番号と照合する。問い合わせ失敗や複数 extent は欠損とする。マウント先がフォルダーのみのボリューム、ネットワークドライブは選択対象外。
- 値はパーティション単位ではなく物理ディスク全体の I/O。C: と同一ディスクなら Secondary に共有と表示し、数値とグラフを重複させない。System と Collector の監視対象は常に全物理ディスク。

## Windows 実機 QA（2026-12-18）

`cargo build --workspace` 後に PowerShell で `./scripts/phase4-smoke.ps1` を実行。Debug 専用のテスト ID でパイプと設定を分離する。通常起動の設定は変更しない。

- 実機で C: → 1、D: と G: → 0、E: → 2、J: → 3、H: → 4、I: → 5 を確認。別名のパーティション、C: との共有、切断と再接続、None、300点の上限と時間切れは合成データで試験。
- 追加テストは `$env:VRMETRICS_TEST_ID=[string]$PID` を指定した専用端末で `cargo test -p vrmetrics-desktop -- --ignored --skip upgrade_from_previous_collector --nocapture` を実行。選択の保存・読み戻し・解除と、隔離したレジストリでのログオンコマンド登録・解除を確認。端末を閉じるとテスト ID は引き継がれない。
- GUI の起動引数 `--login` で Collector が起動。グラフの線の描画呼び出しは表示中15→100回、格納中の17秒間は100回のまま。CPU の履歴は格納中23→40点。自ウィンドウでトレイ左クリック通知を再現して復元後、描画は120回に増加した。
- System への切り替え、再起動・停止・起動、GUI ループ終了後の Snapshot の sequence 増加を確認。試験用 Collector はその後停止。終了コード0。

|Debug GUI|CPU 全体比|Working Set|GPU|専用 GPU メモリ|
|---|---:|---:|---:|---:|
|表示|0.2638%|65.26 MiB|0%|42.36 MiB|
|トレイ格納|0.1196%|65.13 MiB|0%|42.36 MiB|

各状態で3秒待ち、1秒以上の間隔で5点。CPU は経過時間と論理 CPU 数で正規化。GPU は PID ごとのエンジン使用率の最大値を各回取得して平均した。0% はカウンターの観測値で、短い GPU 処理がないことは保証しない。Collector は集計外。短時間の参考値であり、常時の上限ではない。

Phase 4 最終実機 QA はユーザー報告で全項目 PASS（PR #6、65aefd9）。上記の自動試験時点の未検証項目はグラフとレイアウトの目視、実アイコンのマウス操作、ドライブの物理的な抜き差し、実際のログオフと再ログオン、Release 版の負荷。

## 依存関係

既存のロック済み依存を desktop から直接使用。新規パッケージはない。[raw-window-handle](https://github.com/rust-windowing/raw-window-handle) 0.6.2（MIT / Apache-2.0 / Zlib の選択制）は GPUI の Win32 ハンドル取得に使用。[windows-sys](https://github.com/microsoft/windows-rs) 0.61.2（MIT / Apache-2.0 の選択制）は IPC と同版。両者の公開リポジトリとライセンスを確認し Windows x64 で動作確認した。