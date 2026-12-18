# GPUCollector（Phase 5）

NVIDIA を P0 の正式対応対象とし、AMD は P1 の将来対応とする。Intel Arc / iGPU は正式サポート外。AMD と Intel も Windows 共通の指標が得られる場合は表示する。NVIDIA の有無は起動条件にしない。

## デバイスの照合

1. DXGI のハードウェアアダプターを列挙し、名前・LUID・PCI ベンダー ID・デバイス ID・専用メモリ容量を取得する。ファクトリーが古くなったら再列挙する。
2. LUID の上位・下位各32ビットを PDH のインスタンス名と照合する。プロセス別の GPU Engine 使用率を物理ノード・エンジン番号ごとに合計し、最も高い値を100%上限で `engine_peak_pct` とする。初回の差分は使わない。
3. D3DKMT で LUID から PCI バス・デバイス・関数番号を得る。ドメイン 0000 を想定し、同じ PCI アドレスが複数ある場合は対応付けない。NVIDIA だけ PCI アドレスで NVML ハンドルを取得し、ベンダー ID とデバイス ID も照合する。API ごとの列挙順は使用しない。
4. GPU 選択用のキーはベンダー ID、デバイス ID と PCI アドレス。PCI 不明時は LUID をセッション内でのみ使い、設定への保存・復元を行わない。同型でもスロットごとに区別し、モデル名をキーにしない。カードの差し替えや移動を追跡する機能はない。複数 GPU を一つの DXGI アダプターにまとめる構成は個別 GPU としての識別を保証しない。

## GPU Model Resolver（Phase 5.1）

DXGI の値を小文字16進4桁のタグ `vendor_id`、`device_id`、`subsystem_vendor_id`、`subsystem_device_id` で渡す。SubSysId の下位16ビットがメーカー、上位が製品。全体がゼロなら後者2項目は省く。

Snapshot の gpu 行と Named Pipe で次の文字列を共有する。将来の Exporter もこの行から読み取れる。

- `name_source` は4項目一致（`pci_subsystem`）、先頭2項目一致（`pci_device`）、`nvml`、`dxgi`、`unknown` の順で決める。名称がなくても計測を継続する。
- `model` は解決した名称（不明時は Unknown）、`display_name` は画面用の短縮名。選択肢には位置情報も付ける。
- `name` は従来の DXGI 名、`nvml_name` は取得できた NVML 名。`raw_name` は NVML 優先、次に DXGI の加工前の値。両方空なら省く。

### 対応表と再配布

[PCI ID Project の pci.ids](https://github.com/pciutils/pciids/blob/623ee2b88f3009fa970de859611a504b021effaf/pci.ids)（2026.12.18）の選択ライセンスから BSD-3-Clause を採用。再配布時は[著作権表示・条件・免責条項](../crates/vrmetrics-cli/PCI-IDS-LICENSE.txt)をソースに保持し、バイナリには同文書を添付する。許可なく権利者や貢献者の名前を推奨・宣伝に使わない。

更新時のみ上記ファイルを手元に用意し、`python scripts/gpu-models.py target/pci.ids` で SHA-256 を照合して生成する。版変更時は出典・条件・抽出差分を再確認する。NVIDIA と AMD の一部を抽出し、複数候補を含む行などを除外する。Intel 用の表は持たない。生成済みの models.in を Rust に組み込み、ビルド・実行時に表をダウンロードしない。

実機では nvidia-smi の 10de:2783、1043:896e と IPC の4項目が一致した。NVML 有効・無効ともに pci_device で RTX 4070 SUPER と解決した。AMD と同型複数枚は単体テストのみ。

## 表示と収集

- GPU 画面の Auto は NVIDIA 優先、非搭載なら列挙された先頭の GPU。明示選択は `HKCU\Software\VRMetrics` の Gpu に保存する。切断中は別の GPU へ切り替えず Unavailable。選択変更時や Auto の対象変更時は GPU 履歴をリセットする。
- Overview と GPU の Utilization は NVML の GPU 使用率を優先し、失敗時は PDH の最繁忙エンジンに切り替える。詳細画面では出典と Busiest engine を併記する。タスクマネージャーと照合する際は Busiest engine を参照する。動画エンコード等で値が異なる。
- Dedicated used と Shared used は GPU Adapter Memory の Dedicated Usage と Shared Usage、Dedicated total は DXGI の DedicatedVideoMemory。専用メモリの値がなければ NVML で補う。NVML の使用量・総量・予約量は別欄に表示する。Windows とドライバーで集計範囲が異なるため加算しない。
- [NVML ヘッダー](https://github.com/NVIDIA/go-nvml/blob/main/pkg/nvml/nvml.h) の形式で温度、ボード電力（mW を W に変換）、グラフィックス・メモリクロック、メモリコントローラー使用率、ファン速度（%）、PCIe RX / TX を取得する。PCIe は API が返す短い区間の KB/s で、1秒間の積算値ではない。
- GPU 画面では使用率、専用・共有メモリ、クロックを直近300秒で描画。GUI を格納すると履歴取得のみ継続する。
- 1秒周期の GPU ワーカーから既存 Snapshot の `gpu` ソースへ送る。NVML は System32 の DLL のみ動的ロードし、初期化失敗時は30秒後に再試行する。DLL は同梱しない。古いドライバー等でシンボルがない項目、照合不能、API エラーは欠損にする。PDH のクエリ障害は次周期に再初期化する。ネイティブドライバーのプロセスクラッシュ自体は隔離できない。

## 実機での再現

Windows PowerShell でリポジトリ直下から実行する。通常の Collector と異なる Debug 専用パイプを使う。nvidia-smi が必要。負荷試験に限り CUDA フィルターと NVENC を使用できる FFmpeg が必要。

```powershell
cargo build --workspace
cargo build -p vrmetrics-cli --example system
./scripts/phase5-gpu.ps1 -Count 20
./scripts/phase5-gpu.ps1 -Load -Count 20
./scripts/phase5-gpu.ps1 -NoNvml -Count 6
```

## RTX 4070 SUPER 実測

Windows、ドライバー 610.88。各回 nvidia-smi の直後に Named Pipe から最新 Snapshot を取得した。追加負荷なしと、FFmpeg による合成映像の CUDA 拡大・4K NVENC エンコード時の各20点の平均。非同期であり、nvidia-smi と NVML は取得元も共通する。独立した精度保証ではない。

|指標|追加負荷なし|nvidia-smi|負荷あり|nvidia-smi|
|---|---:|---:|---:|---:|
|GPU 使用率 %|25.25|26.80|28.10|29.50|
|NVML 使用量 MiB|6543.27|6557.35|7393.12|7392.90|
|温度 °C|56.10|56.05|58.05|58.10|
|電力 W|42.03|41.37|70.91|71.14|
|GPU クロック MHz|1697.25|1653|2754|2754|
|メモリクロック MHz|6426|6426|10451|10451|
|メモリコントローラー %|15.10|15.50|12.35|12.95|
|ファン %|0|0|32.70|32.80|

|Collector の指標|追加負荷なし|負荷あり|
|---|---:|---:|
|最繁忙エンジン %|29.63|87.70|
|専用使用量 MiB|6555.25|7406.14|
|共有使用量 MiB|218.93|670.26|
|PCIe RX / TX KB/s|92443 / 21037|314248 / 44550|
|Collector CPU 全体比 %|0.0436|0.0438|
|Collector Working Set MiB|38.21|38.18|

DXGI の専用容量は11999 MiB、NVML の総量は12282 MiB、予約分は283 MiB。CPU は約22秒間のプロセス CPU 時間差を経過秒と論理 CPU 数で割った。Debug Collector 全体の短時間の参考値であり、GUI、計測ツール、他プロセスを含まない。

`VRMETRICS_DISABLE_NVML=1` で NVML を読み込まない試験を6点実施。PDH 使用率平均34.19%、専用・共有メモリを取得し、NVML 指標がなくても CPU、メモリ、ディスク、NIC の配信が継続した。個別センサーの失敗、デバイス ID 不一致、複数 GPU 選択は合成テストで確認。

Debug 版のトレイ結合試験では GPU 画面に切り替え、17秒の格納中は描画回数37回・グラフの線の描画189回のまま、復元後は40回・207回になった。Collector の再起動、GUI 終了後の収集継続、隔離した設定領域での GPU 選択の保存と解除も確認した。

追加負荷なしの区間にも他の GPU 処理がある。完全なアイドル、タスクマネージャーとの同時目視比較、複数 GPU 実機、NVIDIA 非搭載機、実ドライバーの停止・復旧、AMD / Intel 実機は未検証。