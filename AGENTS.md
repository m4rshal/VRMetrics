# AGENTS.md — VRMetrics 開発・運用規約

この文書は Codex、Claude Code その他の開発 Agent に共通するリポジトリルールである。配下に個別の AGENTS.md がある場合は、その適用範囲の追加規則も確認する。ユーザーの明示的な指示を優先し、設計変更や例外は記録する。

## 1. プロジェクトの目的

- Windows 11 x64 向け SteamVR 汎用パフォーマンス・テレメトリ監視ツール。Rust / GPUI / GPUI Kit を採用する。
- 個人利用を第一優先とし、計測精度、低オーバーヘッド、障害分離、日常運用の容易さを重視する。
- VRChat を起動条件としない。固有機能は独立した任意 Integration（既定無効）とする。
- 旧 C# 版 VRCMetrics は仕様参照のみ。Electron、WebView、Tauri への置き換えは行わない。
- マルチユーザー対応・別ユーザー実機試験は主要機能完成後。既存の同一ユーザーアクセス制御は弱めない。
- 過剰な抽象化、未要求の機能、不要な依存追加を避ける。

## 2. 作業開始・引き継ぎ

作業前に README.md、docs/ARCHITECTURE.md、docs/METRICS.md、docs/ROADMAP.md、CHANGELOG.md と担当機能の設計文書を読む。現在のブランチと最新コミット、PR、CI、作業ツリーを確認する。

```powershell
git status --short --branch
git log -5 --oneline --decorate
git diff
git diff --cached
git ls-files --others --exclude-standard
```

- ローカルの実際の状態を根拠とする。過去の報告だけで変更の有無を決めない。
- 他 Agent の変更、未追跡ファイル、ステージ済み変更を無断で破棄・上書きしない。実装担当は原則一名。調査・読み取りレビューは並列可。
- 引き継ぎ時は既存差分を理解し、完了済みの処理を再実装しない。意図が不明な重大な変更や競合は報告する。
- ユーザーが許可した範囲内で実装、修正、テスト、Commit、Push、PR 作成を自律的に進める。レビュー専任の場合は編集・Git 書き込み・プロセス停止を行わない。
- 実機操作、破壊的操作、重要な仕様変更、権限不足で進めない場合のみ確認する。未実施の作業を完了と報告しない。

## 3. リポジトリ構成と責任分界

| Crate | 責任 |
| --- | --- |
| vrmetrics-core | 共通モデル、Collector インターフェース |
| vrmetrics-cli | Collector Host、Windows / GPU / SteamVR / Process / Session の収集・集約 |
| vrmetrics-ipc | Snapshot、Named Pipe、制御・互換性 |
| vrmetrics-desktop | GPUI、ダッシュボード、トレイ、設定、IPC クライアント |
| vrmetrics-output | 出力関連の既存基盤。外部出力の最終方針は HTTP Pull |

- Collector と GUI は独立プロセス。Collector に GPUI・描画依存を追加しない。
- GUI 終了・異常終了・トレイ格納で Collector を停止しない。明示的な停止操作のみで協調停止する。
- ワーカー → bounded queue → Snapshot Store → IPC / 外部 Exporter の責任分界を維持する。
- 二重起動防止、キュー上限、障害分離、古い Snapshot の失効を維持する。バッファや履歴は無制限に増やさない。
- 設定・履歴は既存の保存場所と互換性を尊重する。破損時は可能な限り退避し、原子的な保存を行う。

## 4. メトリクス・収集規約

- 基本収集周期は1秒。SteamVR はフレーム履歴を高頻度で取得し、Frame Index で重複排除した上で1秒窓に集約する。ビジーループは禁止。
- 取得不能、欠損、非有限値、古い値を正常なゼロとして扱わない。GUI は Unavailable、外部出力では欠損指標を省略する。
- 単位、計測元、集約窓、分母、カウンターの意味を明確にする。推定値・実測値・推奨値を混同しない。
- 累積カウンターの差分、リセット、初回サンプル、PID 再利用、デバイス着脱、セッション境界を考慮する。
- パーセンタイルの単純平均は禁止。分布を統合する場合は量子化誤差、範囲外サンプル、欠損の扱いを定義する。
- SteamVR の実行状態と OpenVR 接続状態を区別する。CPU interval を CPU 実処理時間と混同せず、Compositor FPS 推定値と Application FPS を区別する。
- Collector の異常で他の Collector を停止させない。エラーを握りつぶさず、診断可能にする。連続ログは抑制する。
- GPU は NVIDIA 正式対応（P0）、AMD 将来対応（P1）。Intel Arc / iGPU は正式対象外。共通 DXGI / PDH 指標は排除せず、Intel 専用 API・SDK・依存は導入しない。
- NVIDIA 固有処理は NVML に分離し、DLL 不在や初期化失敗でも共通指標を収集する。
- PCI ID による名称解決と GPU 個体識別を分離する。LUID のみを永続識別子にしない。対応表はオフラインで利用し、出典と再配布条件を維持する。

## 5. IPC・プロセス管理・安全性

- Named Pipe は同一ユーザー SID / DACL、所有者照合、ローカル接続制限、メッセージサイズ上限を維持する。
- Snapshot の形式を変更する場合はプロトコル互換性、Collector バージョン、Capabilities、旧版の復号・警告・再接続を確認する。
- 必要機能不足を正常 Connected と表示しない。新しい機能は必要に応じて Capabilities と互換性テストを更新する。
- Restart は起動候補の互換性を停止前に検査し、停止対象の PID とパイプ所有者を照合し、旧プロセス終了・パイプ解放後に新プロセスを起動する。起動後も PID・Capabilities を照合する。
- 再試行には期限を設ける。一時的なパイプ使用中を恒久的な切断と混同しない。二重操作、停止・起動の競合を防ぐ。
- ユーザーが起動した GUI、Collector、SteamVR、VRChat を無断で停止しない。無関係なプロセスの強制終了は禁止。実機試験のため必要な停止は明示的に許可を得る。
- Windows API / FFI の unsafe は最小化し、所有権、寿命、バッファ、スレッド条件を SAFETY コメントで示す。
- 認証情報を平文保存・ログ出力しない。必要な場合は DPAPI または OS 資格情報ストアを使用する。

## 6. GUI・設定

- GPUI / GPUI Kit の既存デザイン、ナビゲーション、用語、単位を維持する。
- Overview は主要指標に絞る。Disk Primary は C: 固定、Secondary は任意のドライブまたは None（既定）。同一物理ディスクの I/O を重複集計しない。System の全ディスク収集は継続する。
- ローカルの時系列履歴は直近300秒を基本とする。欠損は欠損として描画し、根拠のない補間やゼロ埋めをしない。
- トレイ格納中は描画を抑制し、必要な履歴収集は継続する。
- 設定変更は永続化し、ログオン自動起動は既定無効。破壊的な履歴削除には確認を設ける。
- GUI の実操作・DPI・リサイズ・トレイ動作は、結合テストのみで目視確認済みとしない。

## 7. 外部連携（Phase 8）

外部出力は HTTP Metrics Exporter のみに一本化する。GUI 用 Named Pipe は維持する。

| 項目 | 規約 |
| --- | --- |
| 形式 | Prometheus Text Format / HTTP Pull |
| 既定 | Disabled、127.0.0.1:9800/TCP |
| Endpoint | GET /metrics、GET /health |
| LAN 公開 | 明示設定時のみ |
| Bind / Port | 変更可能 |
| データ源 | Snapshot Store |
| ポート競合 | Exporter のみ失敗、収集・IPC 継続 |

- HTTP 要求ごとの再収集は禁止。リクエスト数で収集周期を変えない。
- stdout にメトリクスを出力しない。ログ・診断は stderr。InfluxDB 直接接続や Push 出力を復活させない。
- Telegraf 設定例と Grafana Dashboard JSON を同梱する。秘密情報をサンプルに含めない。
- 長期の時系列保存・可視化は外部システムへ委任する。ローカルのセッションサマリーは上限付きで保持する。

## 8. ビルド・実機QAの引き渡し（必須）

Windows のリポジトリルートで実行する。依存関係の変更時は Cargo.lock を更新し、コミットする。

```powershell
cargo fmt --all -- --check
cargo build --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --release --workspace --target-dir target
```

標準 Release は次の2ファイルを一組として扱う。

- target/release/vrmetrics-cli.exe
- target/release/vrmetrics-desktop.exe

**GUI だけを更新して実機 QA に渡すことは禁止。**

1. 実機QAに使用するブランチ・コミットを確認する。
2. 実行中の GUI / Collector と、その実行ファイルのパスを確認する。
3. ファイルがロックされている場合はユーザーに正常終了を依頼する。許可なく停止しない。
4. 標準 target を明示し、workspace 全体を Release ビルドする。失敗した場合はそこで止める。
5. 両 exe が存在すること、起動対象が同じディレクトリであることを確認する。起動後はバージョン・Capabilities・互換性警告を確認する。
6. 標準 Release で起動する手順をユーザーに提示する。ビルドした場所と起動した場所を混同しない。

```powershell
Get-Process vrmetrics* -ErrorAction SilentlyContinue |
    Select-Object ProcessName, Id, Path

cargo build --release --workspace --target-dir target
if ($LASTEXITCODE -ne 0) { throw "Release build failed" }

Get-Item .\target\release\vrmetrics-cli.exe, .\target\release\vrmetrics-desktop.exe |
    Select-Object FullName, LastWriteTime, Length

.\target\release\vrmetrics-desktop.exe
```

- 別 target ディレクトリは隔離試験用。成功しても標準 Release 更新済みとは報告しない。
- 隔離試験では実運用のパイプや設定・履歴を占有・破壊しない。隔離設定の有無を記録する。
- ファイルロックなどで標準 Release を更新できない場合は「標準Release未更新・実機QA保留」と明記し、必要な操作を具体的に示す。
- 互換性警告が残った状態で機能QAを開始しない。起動パス・バイナリ・Capabilities を先に照合する。
- ビルド成功と実機起動成功は別項目。ファイル時刻だけで同一コミットの証明とはしない。

## 9. テスト・計測

- 変更した処理には正常系、異常系、境界条件の回帰テストを追加する。既存テストを削除・弱体化して通過させない。
- IPC は旧版、機能不足、再起動、切断、サイズ上限、所有者照合を考慮する。
- 外部機器がない場合はテスト用データで検証し、実機未検証と明記する。
- 負荷測定には Debug / Release、計測時間、稼働 Collector、GUI の表示状態、SteamVR 状態、CPU 分母（全体 / 1コア）、メモリ指標を記録する。
- 測定条件が異なる数値を厳密な性能差として扱わない。計測値・QA結果を捏造しない。
- QA の状態は PASS / FAIL / 未検証 / 対象外を区別する。ユーザー報告による PASS と Agent の実測も区別する。
- Windows CI の対象コミットと結果を確認する。CI 成功だけで実機QAを代替しない。

## 10. Git・PR・ドキュメント

- main は検証済み基準。短命な feat/、fix/、test/、docs/ ブランチと PR を使用する。
- Conventional Commits（英語 type、日本語 summary）。無関係な変更や生成物、秘密情報をコミットしない。ステージ前に diff を確認する。
- git reset --hard、git clean、force push、履歴書き換え、他 Agent の変更破棄は明示的な許可なしに行わない。
- 作業単位ごとに Commit / Push / PR を行い、最新 head の CI を確認する。CI 実行中は成功と報告しない。
- main への統合はユーザーの最終QAおよび統合判断後に行う。既存 PR のレビュー条件を迂回しない。
- README、ARCHITECTURE、METRICS、ROADMAP、CHANGELOG、機能別文書を変更内容に応じて更新する。ROADMAP は実際の進捗と未検証項目を記録する。
- 日本語を主文書言語とする。既存コードの命名規則を尊重し、新規依存のライセンス・保守状況・Windows 互換性を確認する。

## 11. 完了報告・引き継ぎの必須項目

- ブランチ、コミット、PR URL、作業ツリーの状態。
- 実装内容、設計変更、既存変更を引き継いだ範囲。
- fmt / build / clippy / test / CI の実際の結果。
- 標準 Release の更新状況、実機起動パス、GUI と Collector の互換性確認結果。
- 実機QA、負荷計測、未検証事項、既知の不具合、延期した項目。
- 次に必要な作業と、ユーザー操作が必要ならその最小限の手順。

未完了の機能、実機未検証、別 target のみのビルド、CI 未完了を隠さない。開発フェーズの最新状態は docs/ROADMAP.md と Git / PR を参照し、この規約に一時的なコミット番号や進捗を固定しない。
