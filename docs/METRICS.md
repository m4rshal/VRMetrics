# Metrics
初期仕様（実装済みを意味しない）。snake_case、容量bytes、時間ms、温度C、電力W、クロックMHz、比率0–100。整数はi64、実数は有限f64。欠損値はfield省略。時刻はUnix epoch nanoseconds。

| measurement | fields (例) |
|---|---|
| system | cpu_usage_pct, ram_used_bytes, ram_total_bytes, commit_used_bytes, pagefile_used_bytes |
| disk | read_bytes_sec, write_bytes_sec, read_iops, write_iops |
| network | rx_bytes_sec, tx_bytes_sec |
| gpu | utilization_pct, vram_used_bytes, temperature_c, power_w |
| process | cpu_usage_pct, working_set_bytes, dedicated_vram_bytes |
| steamvr | fps_mean, gpu_frametime_p95_ms, dropped_frames, reprojected_frames |
| session | active, mode |
| vrchat | optional integration; 固有fieldは別途設計 |

識別tag: host, gpu, disk, interface, core, runtime。動的値をtagにしない。セッションIDのcardinalityは保存期間と合わせて評価する。SteamVR未起動は0 FPSとしない。累積counterとwindow deltaを区別。
