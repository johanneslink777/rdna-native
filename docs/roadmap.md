# Development roadmap

**Alpha.** Keep the D3D12 compatibility path and verify shared hazard accounting against the copying fallback on
RX 6900 XT and Ryzen 7 5700X3D. Use the stable preset at 1440p with hardware RT, FSR and frame generation off.
Measure frame times, CPU submission preparation, and the timing of the next GPU packet after a queue gap.

**Scheduling and memory.** Determine whether the critical frames are delayed by preparation, a fence, or driver
enqueue latency. Track context lifetime explicitly before changing the title's twelve-slot accounting that prevents
eight workers with async compute. Compare real compute engine overlap while preserving upload and readback
order. Prototype versioned GPU-upload allocations for CPU-owned transient regions once the DMA fence data shows
a bottleneck. GPU-written ranges retain distinct ownership and lifetime rules.

**Mesh and shaders.** Correlate RGP PSO and shader IDs with translated programs, then use Radeon GPU Analyzer
to examine the expensive individual stages and families. Compare wave width, register allocation, spills, and total
execution time. Prefer changes that reduce repeated work or state traffic. Preserve depth and MRT outputs,
indirect dispatch ordering, primitive visibility, and ray-traced output.

**Alternative graphics backend.** Compare native D3D12 and a Vulkan prototype only after resource and command
boundaries stabilize. Reuse published design techniques from [Mesa RADV](https://docs.mesa3d.org/drivers/radv.html),
[VKD3D-Proton](https://github.com/HansKristian-Work/vkd3d-proton), [AMD GPUOpen](https://gpuopen.com/),
and [AMD GPU Services](https://gpuopen.com/ags/). The comparison must account for shader lowering, resource layouts,
ray tracing, synchronization, and equivalent presentation. Retain the tested D3D12 path during experimentation.

**Performance gate.** Preserve graphical correctness and the XeSS path. Compare warmed, repeatable workloads with
frame generation disabled. The long-term 30–50% target is an engineering objective. Results require measurements
on the reference hardware.
