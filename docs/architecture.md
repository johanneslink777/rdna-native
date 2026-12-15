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

The current implementation uses D3D12 for command encoding, submission and presentation.
