# Changelog

## v0.1.1-alpha

- Added the standalone Windows launcher, with SDK setup, graphics profiles, controls, local saves, logs, shader preparation, and PresentMon recording.
- Added rendered and displayed FPS reporting and an explicit uncapped mode.
- Retained AMD FSR upscaling and independent Intel XeSS or AMD FSR frame generation.
- Improved frame-generation resource lifetime handling, texture streaming reads, and pipeline cache tracking.
- Packaged the launcher and runtime in one Windows x64 release ZIP with license notices and checksums.

## v0.1.0-alpha

- Established the RDNA Native project on the stable MiniXS v2.1.2 source and retained its upstream history.
- Published a shared, immutable flight hazard snapshot so the submission planner and recording threads use
  the same dependency generation. The original per-submission copying behavior is available through
  `RDNA_SHARED_FLIGHT_HAZARDS=0`.
- Retained separate XeSS depth and motion-vector extents.
- Established Windows x64 CI, an independent cache, and checksum-bearing release packaging.
- Removed the inherited mod installer and automatic local mod extension loading. Vendor SDK setup stays
  user-initiated.

The alpha includes no measured performance claim. The first target test compares the shared-snapshot path
with its copying fallback on the same executable and gameplay route.
