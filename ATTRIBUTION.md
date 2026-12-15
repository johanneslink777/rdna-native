# Upstream attribution

RDNA Native is based on [Androtim/MiniXS](https://github.com/Androtim/MiniXS) v2.1.2, commit
`bd01c3c1bf38f01c8ee3ce5c5198c5e37013c1b9`. The Git history identifies the original authors and
subsequent modifications. The earlier MiniXS experiment branches remain in their original repository.
The alpha imports the prior fork’s XeSS input extent correction from `c274447`.

Key upstream projects include [larp](https://github.com/larpcity/larp), [larp-amd](https://github.com/iceboerg00/larp-amd),
[Boxon](https://github.com/CaullenOmdahl/Boxon), [Direct3D 12 Memory Allocator](https://github.com/GPUOpen-LibrariesAndSDKs/D3D12MemoryAllocator),
and [mimalloc](https://github.com/microsoft/mimalloc). For the full set of projects, contributors, commit-specific
attributions and bundled component agreements, see the preserved [NOTICE](NOTICE) and license files.

The diagnostic-free VBuffer variants follow SKUZA's [VODKA shader-counter policy](https://git.gtahub.st/github/skuza-oss--vodka/src/commit/18918459d5c196a6a7704b281de2ac7b06334567).
The integer-lowering experiment adapts vezlin1's [DXIL bitfield extraction](https://github.com/larpcity/larp/pull/5516)
and Bud-Open's [static descriptor-table bases](https://github.com/larpcity/larp/pull/2805), also combined in
[Androtim's MiniXS Wave 4A checkpoint](https://github.com/Androtim/MiniXS/commit/1aa5d77).
These contributions and their RDNA Native adaptations are available under GPL-3.0-or-later.

RDNA Native modifications include the project metadata and packaging, default DLL-loading policy, independent
cache settings, and the published flight hazard snapshots. The inherited implementation remains attributable to
its contributors.

RDNA Native is an independent community project without affiliation with or endorsement by AMD, Microsoft, Rockstar Games, or the upstream developers.
