# Architecture

## Compatibility and graphics boundary

`apps/larp` selects the title and configures the launch. The PE loader, ABI and system compatibility modules
remain in `larp-pe`, `larp-loader`, `larp-hle`, `larp-game`, and `larp-formats`. These own the executable
mapping and title services. D3D12 translation starts when those services forward graphics work into `larp-gpu`.
`larp-shader` parses the title's containers, lifts console instructions, and lowers the result to DXIL. The
existing pipeline crate owns the cached translation artifacts. The AMD driver still produces the final ISA.

| Component | Current boundary |
|---|---|
| Shader lowering | `larp-shader` GFX10 lifting, IR and DXIL emission with targeted AMD workarounds |
| Mesh and graphics recording | `larp-gpu` list, draw and pipeline modules own PSOs, root arguments and calls |
| Submission and async compute | Logical title queues feed graphics and compute host queues. The host relay retires work and publishes writes after completion |
| Resources and residency | Shadow buffers, placed resources, heap feed, sparse resources, and copy staging own CPU and GPU visibility |
| DXR and presentation | DXR structure modules own build and geometry dependencies. Swapchain and vendor upscaler/frame-generation integrations retain independent lifetimes |

A portable backend will require explicit command/resource interfaces where the runtime currently embeds D3D12
objects into those boundaries. Keep ownership and ordering separate from API-specific encoding, using static dispatch
where hot paths require it. The alpha keeps D3D12 as the working backend.

## First subsystem change

The inherited relay keeps the merged title-address ranges that live submissions can write, as well as the same
ranges grouped by backing buffer. Recording workers read the published ranges. Planning, blocked-submission
detection, and read diagnostics previously deep-copied those vectors under the flight-line lock.

RDNA Native publishes both indexes together in an immutable snapshot. The planners retain it after releasing
the flight-line lock. The relay publishes a new generation only at the established update points and skips publication
for a submission that declares no writes. Fence issuance, GPU ordering, alias checks, and resource ownership are
unchanged. The owner resources still use the existing strong references from the relay and planner. The snapshot
has numeric identities and cannot keep a stale resource pointer live.

`RDNA_SHARED_FLIGHT_HAZARDS=0` provides the copying path for A/B tests. The expected benefit is lower CPU preparation
and lock contention when many lists and aliased ranges are in flight. Validate it through matched gameplay, sustained
background streaming, textures and meshes at boundaries, DXR, and a separate XeSS presentation check.

## Workload evidence

One RX 6900 XT RGP trace measured 59.184 ms with 25.13% GPU idle and 481 command buffers. It carried substantial
trace traffic and coincided with transition activity. Earlier gameplay measurements attributed 7.28 of 9.54 ms
of draw ranges to mesh pipelines. Submitted copy counters averaged 56.82 MiB per frame. These observations
prioritize queue readiness and material or geometry data preparation ahead of speculative changes to ray distance
or forced wave width.
