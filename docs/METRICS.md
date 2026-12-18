# Metrics
以下は内部の計測モデル。Phase 8 の [HTTP Metrics Exporter](ARCHITECTURE.md) は Snapshot Store の値を Prometheus Text Format に変換して `GET /metrics` で提供する。外部公開用の指標名とラベルの対応は Phase 8 で定義する。

[Phase 3 の収集範囲](SYSTEM_COLLECTOR.md) 以外は初期仕様。snake_case、容量bytes、時間ms、温度C、電力W、クロックMHz、比率0–100。整数はi64、実数は有限f64。欠損値はfield省略。時刻はUnix epoch nanoseconds。

| measurement | fields (例) |
|---|---|
| system | cpu_usage_pct, ram_used_bytes, ram_total_bytes, ram_available_bytes, ram_usage_pct, commit_used_bytes, commit_limit_bytes, pagefile_used_bytes, pagefile_total_bytes, pagefile_usage_pct |
| disk | read_bytes_sec, write_bytes_sec, read_iops, write_iops, read_latency_ms, write_latency_ms, active_pct |
| network | rx_bytes_sec, tx_bytes_sec, rx_packets_sec, tx_packets_sec |
| [gpu](GPU_COLLECTOR.md) | name, nvml_name, raw_name, model, display_name, name_source, utilization_pct, engine_peak_pct, dedicated_used_bytes, dedicated_total_bytes, shared_used_bytes, temperature_c, power_w, graphics_mhz, memory_mhz, memory_controller_pct, pcie_rx_kb_sec, pcie_tx_kb_sec, fan_pct, nvml_gpu_pct, nvml_used_bytes, nvml_total_bytes, nvml_reserved_bytes |
| process | cpu_usage_pct, working_set_bytes, dedicated_vram_bytes |
| [steamvr](STEAMVR_COLLECTOR.md) | steamvr_status: state, runtime, vrserver_pid, openvr_connected, attempts, retry_sec, error_stage, error_code, error_symbol, error_description, hmd_connected, hmd_model, hmd_refresh_hz, frame_budget_ms, recommended_render_width/height, session_resets / steamvr_frame: app_fps, compositor_fps, frames, missing_frames, dropped_frames, reprojected_frames, motion_smoothing_frames, reprojection_rate_pct, cpu/gpu/compositor_frame_{avg,min,max,p95,p99}_ms |
| [process / session](SESSION_COLLECTOR.md) | process: pid, app, kind, cpu_pct, working_bytes, private_bytes, dedicated_bytes, shared_bytes / active_session・session_history: id, app, start_ms, end_ms, elapsed_sec, reason, average_fps, cpu_interval_{min,avg,max,p95,p99}_ms, gpu_frame_{min,avg,max,p95,p99}_ms, peak_ram_bytes, peak_vram_bytes, reprojected_frames, dropped_frames |
| vrchat | optional integration; 固有fieldは別途設計 |

識別tag: host, gpu, disk, interface, core, runtime。動的値をtagにしない。セッションIDのcardinalityは保存期間と合わせて評価する。SteamVR未起動は0 FPSとしない。累積counterとwindow deltaを区別。
