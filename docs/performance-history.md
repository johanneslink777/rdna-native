# Performance history

This handoff records the previous MiniXS work and its implications for RDNA Native. Source revisions in the MiniXS tables refer to the public [historical fork](https://github.com/johanneslink777/MiniXS_AMD). Keep original captures and full logs on the reference PC. Percentiles from dissimilar routes, capture modes, or report windows cannot establish a controlled improvement.

## Baselines and experiments

| Revision | Result and constraint |
| --- | --- |
| `64810c9` | Known-good rollback after an earlier HUD-only black-world incident cleared. Dependencies were reinstalled and paging and settings were changed before recovery, so its root cause is unconfirmed. One Series X, 1080p-to-1440p FSR Quality, hardware RT, FG-off run recorded 29.9 average FPS, 18.7 FPS 1% low, 33.39 ms average frame time, 32.83 ms GPU busy, and 0.47 ms CPU submit. [Rollback build](https://github.com/johanneslink777/MiniXS_AMD/actions/runs/48812907319/artifacts/16537863019) |
| `789f399` (E01) | Ray-traced shadow material sampling experiment. A/B averages were 28.5 versus 27.2 FPS. The runs averaged 8,239 versus 8,968 draws per frame. Both rendered correctly, and the workload difference limits the comparison. |
| E02 and E03 | User testing found no noticeable gain over the control. Later opt-in RT structure trials are archived on `experiment/rdna2-rt` at `d851b6a`. |
| `d64bdf8` | Added runtime GPU timestamp diagnostics and captured the long session below. The profile branch is `experiment/rdna2-overhaul`. |
| `8abbabf` and `c274447` | The geometry cache and reduced-quality Performance mode failed the fidelity/performance gate at 27.9 median in-world FPS. The `offset=61984 element=12` null buffer-view warning was observed in that run. It provided no causal link to the cache. `c274447` restored full quality and retained the XeSS depth and motion-vector extent correction. |
| `7857e0b` | Combined replay-tail and dirty heap upload experiments. Disabled versus enabled medians were 26.6 versus 25.0 FPS. Mean FPS across reporting windows was 26.91 versus 26.96. Median CPU preparation was 8.6 versus 11.3 ms. The enabled session used DRED after a prior hang. The routes, draw counts, and run durations differed. Both long runs exited cleanly and reported the same historical crash entry. Use a matched run with the same DRED state before attributing cost to either switch. |
| `c9c9a6f` | Archived mesh-binding and single-queue submission experiments with RGP labels on `experiment/rdna2-mesh-scheduling`. No measured gain was established in this conversation. |
| RDNA Native `5527a5c` | Published alpha on stable MiniXS with shared flight hazard snapshots and the XeSS extent correction. Windows CI passed 64 tests. All 86 embedded shaders matched the known-good rollback. RX 6900 XT gameplay performance and fidelity are awaiting local validation. [Alpha release](https://github.com/johanneslink777/rdna-native/releases/tag/v0.1.0-alpha) |

## Long gameplay capture

The d64bdf8 capture `MiniXS-GPU-1797022164417-6004` contains 124,380 timing records. The frame-weighted analysis used gameplay windows 9–51, 5,992 presents, and approximately 219 seconds. Averages were 27.37 FPS, 36.53 ms between presents, 26.61 ms of measured graphics queue ranges, and 8.14 ms of CPU preparation summed across threads. The scene averaged 8,940 draws and 3,214 compute dispatches per frame.

| Metric | Per present |
| --- | ---: |
| Between-list gaps, total | 9.88 ms |
| Submitted but waiting to begin, all cases | 6.98 ms |
| Submitted but waiting to begin, without an explicit queue wait | 6.08 ms |
| Behind a copy queue wait | 0.90 ms |
| Submission still pending | 2.01 ms |
| Between lists of one submission | 0.89 ms |
| Gap following the replayed title-wait marker | 4.97 ms |
| Compute shader ranges | 11.61 ms |
| Graphics draw ranges | 9.54 ms |
| Mesh pipelines within the draw ranges | 7.28 ms |
| DXR structure operations | about 1.8 ms |
| FSR upscaling | 1.32 ms |

The gap rows include subtotals and should not be added together. The replay marker is an attribution to the preceding list. In the baseline source, `Host::sync_list` in `crates/larp-gpu/src/host.rs` records the title's earlier-work wait through `barriers::sync_on` for a repeated list. Check the submission boundary, actual barrier scopes, device queue, and CPU enqueue time before proposing any change. Timestamp points and list spans may include dependent work, waits, and the cost of instrumenting the capture. The compute-queue view was unavailable.

Submitted copy commands averaged 56.82 MiB per present. Descriptor heaps accounted for 29.30 MiB, buffer objects for 17.62 MiB, taken buffers for 7.76 MiB, and pieces for 2.14 MiB. The counters describe commands the runtime submitted. RGP or hardware counters are needed to measure traffic and critical-path cost.

The top 20 compute shader ranges contributed about 4.08 ms per present. The highest-ranked hashes were `0a4eca09cad151c0` (0.483 ms), `6d7fe7745ab9c6d8` (0.437), `39f0e9aeb156a61c` (0.382), `f8425d3c03df62a0` (0.361), `ede59e0c382bd4d9` (0.253), `037ba4fa5aecbf89` (0.245), `a53a7977fe762268` (0.211), and `36f04a4ed0ad1d9b` (0.183). Look up exact labels and resource dependencies on the archived `experiment/rdna2-scheduling` branch at `7857e0b` and correlate further with actual PSOs before attributing individual stages.

## RGP hardware capture

`MiniXS-20261212-024331831.rgp` was captured on RX 6900 XT using RGP 2.7.1.13. Frame Summary classified the 59.184 ms traced frame as CPU-bound with 25.13% GPU idle, approximately 14.87 ms. Trace overhead was 129.47 MB at 2.24 GB/s. Use surrounding frames for context and record representative steady gameplay separately.

- 17,830 events included 10,298 mesh dispatches, 3,628 compute dispatches, 1,265 indexed draws, 1,167 barriers, 495 draws, 436 texture-copy events, and 251 BVH build events.
- RGP showed 11 graphics and 22 copy submissions, 459 graphics and 22 copy command buffers, no recorded synchronization primitives, and no visible async compute. Cross-check runtime fence logs and CPU submission markers before inferring absence of dependencies.
- Occupancy buckets 282, 286, 319, 1712, 318, and 1713 each contributed approximately 0.74–1.09 ms. The latter high-pressure stages reached about 239–241 VGPRs. The RGP API PSO hash for bucket 282 was `0xA623D7B0BAF9D7BC`. Match exact PSOs, stage, wave width, and cache behavior before selecting a shader family. High VGPR usage alone cannot predict a speedup.

## Next measurements after the local build gate

1. Establish a warmed, repeated alpha route with identical settings, fixed driver and SDKs, and FG off. Alternate `RDNA_SHARED_FLIGHT_HAZARDS=0` and `1` using the same executable. Record base FPS, 1% lows, p95/p99 frame times, CPU preparation, and the graphics queue idle intervals. Check XeSS 2× and visual correctness separately.
2. Compare CPU submission and GPU begin times around a long idle interval in **Overview → System activity** using CPU submission markers. Correlate with **Events → Wavefront occupancy**, queue identity, and neighboring barriers. Capture a comparable frame outside menu or traversal transitions. Save the RGP and a sanitized summary with settings and revision.
3. Use **Pipeline summary** and **Pipeline state** to map expensive mesh and compute PSOs. Use RGA to compare instructions, wave mode, VGPR/SGPR use, spills, and memory operations. Check on-device execution rather than assuming that a change in theoretical occupancy improves the frame.

Dependency-aware compute overlap requires an explicit context model for the title's twelve-slot accounting, including lifetime and queue ownership. Earlier worker-count changes alone failed to establish a gain. Treat resource copy reduction, GPU upload placement, and alternative backends as follow-on experiments once captures establish critical-path impact.
