# SteamVR Collector

Phase 1.4 の [OpenVR PoC](OPENVR_POC.md) を本番 Collector に昇格したもの。SteamVR 汎用の指標を扱い、HMD 固有の処理は持たない（PICO 4 Ultra は主な実機検証対象）。

## 状態

同じ Windows セッションのプロセスを毎周期列挙する。steamvr_status の runtime は vrserver があれば running（vrserver_pid 付き）、vrmonitor / vrcompositor のみなら starting、全て不在で stopped、観測失敗で unknown。openvr_connected は Context の有無を示す。

| state | 条件 |
|---|---|
| not_running | プロセス不在を確認。Background 初期化を行わず次の起動を待つ |
| connecting | 起動・PID 変更・終了通知の直後、または終了中・再試行要求の初期段階 |
| no_hmd | HMD 検出失敗、または接続済み Context で HMD が未接続 |
| active | HMD に接続。新しいフレームがある窓でのみ集約を出す |
| connection_error | 初期化・インターフェース取得失敗など。121 もここに含む |

既存の openvr_sys 2.1.4 を直接使い、未知の番号も保持する。SteamVR 画面には失敗段階、SDK の番号・シンボル・英文、連続失敗回数、再試行までの秒数を表示する。同じ失敗は stderr に連続出力しない。再試行間隔は 1、2、4、8 秒（以後 8 秒）。終了通知・PID 変更・停止・API 喪失で Context と集約履歴を破棄し、初期化成功ごとに終了処理を一度行う。

## 接続障害の実機検証

- SteamVR 2.19.7 の vrserver 稼働中に VR_InitInternal が 121（VRInitError_Init_NoServerForBackgroundApp）を返した。旧版はこれを未起動と表示した。SteamVR_Namespace 待機タイムアウトの原因は未確定。失敗4回で同一ログ1回、Snapshot 6回すべてで System・GPU を確認。
- Collector を維持した通常終了・起動で not_running → connecting → active、PICO 4S 90 Hz とフレーム取得を確認。SteamVR 先行起動でも active を確認。
- 接続済みからの再終了で停止を検出。2回目の起動は SteamVR 側に HmdNotFound が出て安定せず、同一 Collector の復帰は未確認。その後 Ready に復帰。停止検出だけを模擬し実機で Context を再取得する試験は cargo test -p vrmetrics-cli --lib reconnect_after_context_drop -- --ignored で実行する。

## 1 秒集約

- 1 回の `collect` は約 1 秒間、20ms 間隔で `get_frame_timing(1..16)` を読む。最新のフレームは提示回数が変化し得るため、1フレーム遅らせて読む。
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
| Application FPS | `m_nFrameIndex` と `m_flSystemTimeInSeconds` | 同一番号の再提示を加算しない。欠番も番号差には含む |
| Compositor FPS（推定） | 区間内の `m_nNumFramePresents` 合計 ÷ 同じ時刻差 | 再提示を含む。欠番、初回、時刻不進行では欠損。HMD 実走査頻度とは異なる |
| CPU Frametime | `m_flClientFrameIntervalMs` | WaitGetPoses 間隔。CPU 実行時間を意味しない。正の有限値のみを採用し、全て無効なら Unavailable |
| GPU Frametime | `m_flTotalRenderGpuMs` | コンポジター作業を含む GPU 時間 |
| Compositor Frametime | `m_flCompositorRenderGpuMs` | コンポジターの GPU 時間 |
| Reprojection Rate | `m_nReprojectionFlags` の CPU / GPU 理由フラグまたは提示回数 > 1 | 該当する観測フレームの割合。重複は1件。Async モード単独は除外 |
| Dropped Frames | `m_nNumDroppedFrames` の合計 | 前フレームの追加走査回数。欠番や予測と異なるタイミングの提示は加算しない |
| Motion Smoothing | `VRCompositor_ReprojectionMotion` フラグ | フレーム単位の発動回数。有効設定そのものは取得していない |
| HMD Refresh Rate | `Prop_DisplayFrequency_Float` | |
| Frame Budget | 1000 ÷ HMD Refresh Rate | |
| HMD Model | `Prop_ModelNumber_String` | |
| Render Resolution | `recommended_render_target_size()` | 片眼あたりの推奨値であり、実際の描画解像度ではない |
| Render Application | 未取得 | Unavailable。取得経路を別途確認する |
| Motion Smoothing 有効設定 | 未取得 | Unavailable。`Compositor` の FnTable が非公開のため |

## 第二段階の表示と確認範囲

[Valve OpenVR の定義](https://github.com/ValveSoftware/openvr/blob/master/headers/openvr.h) に基づく。両 FPS は Frame Timing からの区間推定。提示回数からアプリの固有フレーム数を逆算しない。新しい観測がない窓は frame 行を出さない。GPU 時間やイベント件数の実測ゼロは保持する。

Overview の先頭に SteamVR を配置。詳細では直近300秒の両 FPS、CPU 間隔・GPU 時間の平均と各時点の Frame Budget、約1秒の窓ごとの再投影対象フレーム数・追加走査回数を表示する。欠損区間は線を切る。旧版との混在は能力 `steamvr_present` と `steamvr_diagnostics` で検出する。

- Debug GUI の隔離試験で SteamVR の履歴19点、非表示中の描画抑制、トレイ復元直後のグラフ描画、Collector の再起動・停止・起動、GUI 終了後の Collector 継続を確認した。
- 第一段階の VRChat 実機確認（ユーザー報告）では SteamVR 接続、HMD 90 Hz、Application FPS の 90.0 → 72.9 の変動、CPU / GPU Frametime、P95 / P99、Observed 73・Missing 0、System / GPU 同時収集を確認。
- 第二段階のローカル実測では SteamVR active、90 Hz、片眼 2704 × 2704、予算 11.111 ms。IPC 読み取り30点で Missing 0、CPU 間隔は全点欠損。GPU 時間と両 FPS は取得できた。VRChat 負荷時の再現性は未確認。
- 全 Collector を有効にした Release 版を4秒予熱後、約31.79秒測定。CPU 時間差 ÷ 経過時間は1論理 CPU 換算 1.327%、16論理 CPU 全体で 0.083%。ワーキングセット30点の平均 48.58 MiB、最大 48.71 MiB。既存 Collector と並行し、パイプ分離のため `vrmetrics-ipc` のみ debug-assertions を有効化した。SteamVR 単独の増分ではない。

## 未検証項目

以下は実機または SteamVR 稼働環境が必要で、このリポジトリの検証では PASS としていない。

- 連続再起動の安定性、HMD 接続・切断時の状態遷移
- PICO 4 Ultra での Application FPS、Frametime、Reprojection の値の妥当性
- SteamVR Frame Timing との比較、フレーム欠損・カウンターリセットの実測
- 履歴 128 フレームで 1 秒分が覆われるか（高リフレッシュレートでの欠損率）
- SteamVR が異常終了した場合に `Lost` へ遷移するか
- 長時間試験、VRChat 高負荷時の Release 計測
- 第二段階の VRChat でのグラフ目視確認、再投影やドロップを実際に発生させての比較

## 検証済み（ローカル・CI で確認できるもの）

- 集約ロジックの単体テスト（重複、欠損、リセット、FPS、パーセンタイル、非有限値、上限超過、空窓）
- SteamVR 未起動時の統合テスト。`steamvr` 状態が報告され、System・GPU 収集と並行して動くこと
- GUI の欠損表示（`Unavailable`）、状態別の見出し、単位表示の回帰テスト
- 1 秒周期の SteamVR 未起動状態での CPU（debug ビルド、全 Collector 稼働、約 2% of 1 core、15 秒計測）

## ビルド

`openvr-sys` が bindgen で libclang を必要とする。CI では `libclang==18.1.1` を pip で取得して `LIBCLANG_PATH` を設定する。ローカルでは PoC と同じく `target/vr-tools/clang/native` を指定する。
