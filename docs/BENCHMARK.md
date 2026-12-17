# デスクトップの初回負荷計測

2026-12-17 Windows 実機。UI プレビューのみ、Collector 未接続。各ビルド1回ずつ表示、非表示の順に測定した。

|ビルド|状態|CPU %|Working Set MiB|GPU %|専用 GPU メモリ MiB|
|---|---|---:|---:|---:|---:|
|Debug|表示|0.2769|60.43|0|23.97|
|Debug|非表示|0.0446|60.36|0|23.97|
|Release|表示|0.0741|68.48|0|31.48|
|Release|非表示|0.0297|68.66|0|33.36|

再表示して通常終了を要求してからプロセス消滅まで Debug 65 ms、Release 286 ms。両方とも終了コード 0。消滅後は PID 別の負荷を測定できないため表に含めない。終了処理中の瞬間ピークは未計測。

## 再現

リポジトリ直下で Windows PowerShell を使用する。各状態で3秒待ち、1秒以上の間隔で5点計測する。ウィンドウを操作せずに待つ。

```powershell
cargo build --locked -p vrmetrics-desktop
cargo build --locked --release -p vrmetrics-desktop
./scripts/benchmark.ps1 | Format-Table -AutoSize
```

CPU はプロセス CPU 時間の差を実経過時間と論理プロセッサ数で割った全体比。RAM は Working Set の平均。GPU は対象 PID の各エンジンの整数使用率の最大値を毎回採り平均、専用メモリはアダプター間の合計を平均した。GPU の 0 はカウンターの実測で、微小な利用を否定できない。欠損時は空欄。計測スクリプトの CPU 時間は集計外だが、CIM 照会や他プロセスの影響は残る。

両ビルドで非表示時の CPU 比率が低かった。メモリ解放は確認できない。比較は同一端末の短時間の参考値で、合格閾値の設定には反復測定が必要。
