# Changelog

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
