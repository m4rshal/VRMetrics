# OpenVR 接続検証

Windows x64 の開発用 example（Phase 6 で削除）。openvr 0.9.0 / openvr_sys 2.1.4（MIT、同梱 OpenVR SDK は BSD-3-Clause）。[上流](https://github.com/rust-openvr/rust-openvr) は 2026-04-27 更新。通常ビルドでは無効。Visual Studio C++、CMake、libclang が必要。実機では libclang 18.1.1 を target 以下に限定した。

```powershell
python -m pip install --target target/vr-tools --only-binary=:all: --no-deps libclang==18.1.1
$env:LIBCLANG_PATH="$PWD/target/vr-tools/clang/native"
$env:CMAKE_POLICY_VERSION_MINIMUM='3.5'
cargo test -p vrmetrics-cli --example steamvr --features openvr
cargo run -p vrmetrics-cli --example steamvr --features openvr -- --watch
```

Background で約1秒ごとに最大90回試行（引数なしは3回）。取得失敗や終了通知でコンテキストを破棄する。最新フレームだけを stderr に出し、FPS や期間内の総ドロップ数には換算しない。

2026-12-17 実機で未起動時 NoServerForBackgroundApp、起動後に frame 72 / GPU 0.46214402 ms を確認。監視中の終了で切断し、同一プロセスで再接続後に frame 16 / GPU 0.433472 ms を取得。再終了も検出。監視中の stdout は空。観測後に初期時刻・重複除外のテストを追加した。全フレーム集約と長時間の再接続試験は未実施。

> Phase 6 で本番 Collector に昇格した。`examples/steamvr.rs` は削除し、実装と指標の定義は [SteamVR Collector](STEAMVR_COLLECTOR.md) を参照。上記の PoC 検証結果は履歴として残す。
