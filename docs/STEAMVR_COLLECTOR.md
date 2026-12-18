# SteamVR Collector

Phase 1.4 の [OpenVR PoC](OPENVR_POC.md) を本番 Collector に昇格したもの。SteamVR 汎用の指標を扱い、HMD 固有の処理は持たない（PICO 4 Ultra は主な実機検証対象）。

## 状態

| state | 意味 | 値の扱い |
|---|---|---|
| `not_running` | OpenVR 初期化が `NoServerForBackgroundApp` / `InstallationNotFound` などで失敗 | Frame 指標は出さない（Unavailable） |
| `no_hmd` | SteamVR は起動しているが HMD 未接続（`Init_HmdNotFound` または device 0 が接続されていない） | Frame 指標は出さない |
| `active` | HMD 接続中 | 1 秒集約を出す |

- 1 秒ごとに接続を試行する。終了通知（`Quit` / `DriverRequestedQuit`）を受けたら Context を破棄し、次の周期で再接続する。
- 取得インターフェースが失われた場合も破棄して再接続する。
- 既知の未起動以外の初期化エラーも `not_running` として扱い、OpenVR のエラーコードを stderr に 1 回記録する。SteamVR 未インストールの CI では `VRInitError_Init_PathRegistryNotFound` が返ることを CI ログで確認した。`Failed` にせず状態として報告する。他の Collector は独立して動く。

## 1 秒集約

- 1 回の `collect` は約 1 秒間、20ms 間隔で `get_frame_timing(0..16)` を読む。20ms は busy loop ではない。
- フレーム番号で重複を排除する。履歴より古い要求は最古のフレームを返すため、連続する同一番号を取り除く。
- 前回観測からの番号の欠け（`missing_frames`）を数える。履歴範囲外の欠損も含むため、下限値として扱う。
- 最新のフレーム番号が前回より小さい場合は、SteamVR 側のカウンターリセットとみなし基準を捨てる（`session_resets` で計数）。
- HMD が無い間は基準を捨てる。その間のフレームを欠損として数えない。
- `app_fps` は「フレーム番号の増分 ÷ `m_flSystemTimeInSeconds` の増分」。前回集約が無い、または時刻が進まない場合は欠損。
- 1 秒あたりの保持は最大 1024 フレーム。超過時はパーセンタイルを欠損にし、件数は数え続ける。
- Average / Min / Max / P95 / P99 は非有限値を除外して計算する。P95 / P99 は nearest-rank。

## 指標の対応

| 指標 | OpenVR の由来 | 備考 |
|---|---|---|
| Application FPS | `m_nFrameIndex` と `m_flSystemTimeInSeconds` | 再投影で表示されたフレームは含まない |
| CPU Frametime | `m_flClientFrameIntervalMs` | WaitGetPoses 間隔 |
| GPU Frametime | `m_flTotalRenderGpuMs` | PoC と同じ項目。定義の妥当性は実機比較で確認する |
| Compositor Frametime | `m_flCompositorRenderGpuMs` | コンポジターの GPU 時間 |
| Reprojection Rate | `m_nReprojectionFlags` の CPU / GPU 理由フラグ | 再投影が実際に適用されたフレームの割合 |
| Dropped Frames | `m_nNumDroppedFrames` の合計 | 再投影・再表示の回数とは別に数える |
| Motion Smoothing | `VRCompositor_ReprojectionMotion` フラグ | フレーム単位の発動回数。有効設定そのものは取得していない |
| HMD Refresh Rate | `Prop_DisplayFrequency_Float` | |
| Frame Budget | 1000 ÷ HMD Refresh Rate | |
| HMD Model | `Prop_ModelNumber_String` | |
| Render Resolution | `recommended_render_target_size()` | 推奨値であり、実際の描画解像度ではない |
| Render Application | 未取得 | Unavailable。取得経路を別途確認する |
| Motion Smoothing 有効設定 | 未取得 | Unavailable。`Compositor` の FnTable が非公開のため |

## 未検証項目

以下は実機または SteamVR 稼働環境が必要で、このリポジトリの検証では PASS としていない。

- SteamVR 起動・終了・再起動、HMD 接続・切断時の状態遷移
- PICO 4 Ultra での Application FPS、Frametime、Reprojection の値の妥当性
- SteamVR Frame Timing との比較、フレーム欠損・カウンターリセットの実測
- 履歴 128 フレームで 1 秒分が覆われるか（高リフレッシュレートでの欠損率）
- SteamVR が異常終了した場合に `Lost` へ遷移するか
- 長時間試験、Collector 負荷の release 計測、SteamVR 稼働時の負荷
- 300 秒の FPS・Reprojection グラフ、CPU・GPU Frametime の重ね合わせ、Frame Budget 基準線（未実装）

## 検証済み（ローカル・CI で確認できるもの）

- 集約ロジックの単体テスト（重複、欠損、リセット、FPS、パーセンタイル、非有限値、上限超過、空窓）
- SteamVR 未起動時の統合テスト。`steamvr` 状態が報告され、System・GPU 収集と並行して動くこと
- GUI の欠損表示（`Unavailable`）、状態別の見出し、単位表示の回帰テスト
- 1 秒周期の SteamVR 未起動状態での CPU（debug ビルド、全 Collector 稼働、約 2% of 1 core、15 秒計測）。release 計測と SteamVR 稼働時は未実施

## ビルド

`openvr-sys` が bindgen で libclang を必要とする。CI では `libclang==18.1.1` を pip で取得して `LIBCLANG_PATH` を設定する。ローカルでは PoC と同じく `target/vr-tools` を指定する。
