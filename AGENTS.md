# RDNA Native development

## Objective and current state

- Develop an AMD-first graphics translation runtime. The reference system is an RX 6900 XT 16 GB (Navi 21), Ryzen 7 5700X3D, 32 GB RAM, and Windows 11. Use Series X, 2560×1440 output, FSR, and hardware RT for matched gameplay tests. Keep frame generation off for base FPS and check XeSS 2× separately.
- `v0.1.0-alpha` at `5527a5c` is the published reference for this repo. It derives from stable MiniXS `v2.1.2` at `bd01c3c`. The old MiniXS control is `64810c9`, tagged `rdna2-known-good-64810c9` in `johanneslink777/MiniXS_AMD`. Preserve both tags, their artifacts, and the historical experiment branches.
- Migration gate: compile the current alpha runtime and pass the local smoke and regression tests on the Windows reference PC before starting another optimization experiment. See [Local development](docs/local-development.md). Keep normal iteration local and use GitHub Actions for official release and independent verification.

## Architecture and invariants

- Keep the working Direct3D 12 path and the existing PE loader, ABI, audio, input, filesystem, saves, and launcher arguments. Keep graphics scheduling, command recording, shader lowering, resource ownership, and presentation boundaries explicit. See [Architecture](docs/architecture.md).
- The alpha shares an immutable generation of in-flight write ranges and backing owners in `crates/larp-gpu/src/host/flight_hazards.rs`. It skips redundant publication for submissions without declared writes. `RDNA_SHARED_FLIGHT_HAZARDS=0` selects per-query copies for same-binary A/B testing. Keep barrier scopes, queue dependencies, retire points, and backing ownership correct.
- Pinned DXC `v1.9.2602` matches the control compiler revision and validator. All 86 embedded DXIL containers in the published alpha matched `64810c9` byte for byte. Preserve that comparison baseline when changing the compiler or replacements.
- Keep hardware RT and full graphical fidelity in the main mode. Keep the XeSS depth and motion-vector extents separate. Any future quality trade-off needs a distinct opt-in mode and its own benchmarks.

## Evidence and priorities

- E01 through E03 produced no repeatable meaningful FPS gain. The reflection/geometry experiments and the combined synchronization and heap experiment failed to establish a benefit. The latter also had a historical GPU hang and a DRED-confounded run. Read [Performance history](docs/performance-history.md) before revisiting them.
- The long capture averaged 36.53 ms per present, with 26.61 ms in measured graphics command ranges and 9.88 ms between lists. The replayed-wait label preceded substantial gaps, and mesh pipelines dominated measured draw ranges. One RGP frame showed 25.13% GPU idle and 10,298 mesh dispatches. Timing windows, nested gap categories, and single-frame trace overhead limit causal attribution.
- First validate the alpha on the reference PC. Then use matched captures to separate command preparation from driver enqueue and GPU dependency delays. Correlate RGP PSO identifiers with translated mesh and compute shader families. Use RGA and on-device timings before choosing a larger shader or scheduling rewrite.
- Consider async compute once context slots, aliased resources, copy/graphics fences, and retirement can be tracked across queues. Treat Vulkan as a separate feasibility decision. Benchmark real frame time and 1% lows with fixed settings and warmed caches before making a performance claim.

## Working agreements

- Prefer reversible, independently testable changes. Record the hypothesis, dependency and lifetime invariants, verification, and the performance result with the revision tested.
- Run `cargo xtask policy` and the relevant local tests. Use the release profile for performance comparisons and identify the driver, SDKs, settings, save, route, and capture conditions.
- Keep titles, vendor SDK DLLs, raw runtime logs, large RGP captures, and machine-local configuration outside Git. Follow the [asset policy](docs/asset-policy.md). Share sanitized aggregate results in the repo. Use official dependency sources and checksums. Leave Windows security settings alone.
