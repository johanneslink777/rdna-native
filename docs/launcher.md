# RDNA Native Launcher

## Build on Windows

From the RDNA Native checkout, use the pinned Rust toolchain and x64 MSVC setup from the [Windows build guide](build-and-setup.md).

```powershell
cargo build --locked --release --manifest-path apps/launcher/Cargo.toml --target x86_64-pc-windows-msvc --target-dir target/launcher
cargo test --locked --release --manifest-path apps/launcher/Cargo.toml --target x86_64-pc-windows-msvc --target-dir target/launcher
```

The executable is `target/launcher/x86_64-pc-windows-msvc/release/RDNANativeLauncher.exe`. The independent Cargo lockfile keeps UI dependencies out of runtime builds.

## Play

Open **Settings** and select the installed game directory containing MicrosoftGame.config or its x64 executable. **Home** shows the selected runtime, required components, graphics profile, hardware and recent session. Choose **Stable · RDNA Native**, then press **Play** when the required components are ready. Development is available when you provide a second runtime under the development folder. The first launch imports the latest available v4 or v3 settings into settings-v5.json under %LOCALAPPDATA%/RDNA-Native/Launcher. It retains paths, graphics, benchmark profiles and session records. Older v2 and original configurations migrate through the stable build and Shader A defaults. Previous files remain intact. Save settings explicitly or exit normally to persist changes.

The Home selector and Runtime management list show one executable from the lab’s stable folder and one from its development folder. Developer mode exposes experiment controls. Switching builds uses the same runtime data and cache paths.

**Graphics** controls Series X/S, output resolution, upscaler and quality, hardware RT, HDR, display mode, cap, overlay and generation. Advanced graphics contains the streaming budget. A fresh setup uses Series X at 4K output with FSR Quality and hardware RT on the reference GPU. Below 12 GiB of dedicated memory the starting resolution is 1080p, with Series S at or below 8 GiB. Generation starts off. **Settings** checks pinned D3D12 Agility and FidelityFX files. SDK installations only run on explicit request. XeSS requires the corresponding verified files in the [Intel XeSS SDK 3.0.2](https://github.com/intel/xess/releases/tag/v3.0.2) bin directory.

### Graphics and pacing

The reference profile is Series X, 3840×2160 output, FSR Quality at 2560×1440 input and hardware RT. Start with generation off for base FPS. **Intel XeSS 2×** is the recommended generation option for RDNA2. **AMD FSR 2×** remains available. The RX 6900 XT reports a maximum of one interpolated picture per rendered frame. The XeSS FG component needs libxell.dll and libxess_fg.dll in the xess directory. Settings verifies both independently of FidelityFX.

FSR offers native, ultra quality, quality, balanced, performance and ultra performance. The native preset keeps the temporal pass at output scale, subject to the 16-pixel grid. **Native / Off** bypasses the external upscaler and uses the title's own internal scaling. It cannot provide the FG inputs. Select the FSR native preset for full-resolution input with generation.

**Uncapped** is the default. Presets cover 30, 40, 60, 90, 120, 144, 165 and 240 rendered FPS. Custom accepts 1 through 500. The selected rate wins over a saved title setting even when uncapped. The performance overlay shows native rendered cadence and frame time, presentation cadence including generated frames, the render limit and the active backends. Displayed FPS counts successful presents and extra pictures reported by the proxy. Physical display timing and dropped frames still require a matching PresentMon capture.

The launcher keeps previous settings files intact, maps removed upscaler selections to FSR and skips retired experimental executables. The earlier stable binaries retain their original pacing and overlay behavior.

## Controls

Use the title’s **Default** pad scheme. The GTA V-inspired PC layout is the new default. In **Controls**, select a binding, press the new key and resolve conflicts before launch. The two trigger actions can also use mouse buttons. Reuse across disjoint driving and foot actions is allowed. Reset asks for confirmation. Choose automatic input to keep a controller available. Keyboard mode prefers mouse and keys, while controller mode disables raw mouse capture. The launcher validates settings and manages LARP_CONTROLS, LARP_CONTROLS_INI and LARP_PROMPTS. Do not enter these under advanced overrides.

| Action | PC default |
|---|---|
| Move or steer, accelerate and brake | W A S D |
| Camera and perspective | Mouse and V |
| Sprint, jump and stealth | Left Shift, Space and Left Ctrl |
| Enter or exit, reload or melee, cover | F, R and Q |
| Shoot, aim, weapon wheel | Left click, right click and Tab |
| Cycle | Scroll, including LT/RT item selection inside an open radial slot |
| Character selection, phone, pause | Left Alt, Up and Esc |
| Handbrake, horn and headlights | Space, E and H |
| Map, look back and puzzle stick | M, C and Z |

Driver detection switches W/S to the triggers, Space to handbrake, E to horn and fire to RB. Shift and Ctrl lean. Right click applies the configured precision-look multiplier in ordinary driving. Independent drive-by aim is unavailable through the current pad bridge. Scrolling outside the radial uses the title’s directional cycling, which depends on context. Scoped zoom can take priority. Cinematic and scripted seats can behave differently. F5 temporarily selects the foot bindings. F8 cycles auto-centering. The automatic camera waits for mouse inactivity before centering. The viewpoint toggle uses the existing first-person hook. Dynamic key caps follow the seat on supported builds. Animated icons, flight and some menu prompts remain title-controlled.

The launcher writes a separate validated INI under the runtime data directory's launcher-controls folder. Existing manual control files stay in place. Launcher settings apply on the next launch. An F10 session edit is preserved separately. Change persistent bindings in the launcher. Standalone runtime launches still honor existing controls.ini files.

## Saves

Create a save once to initialize the title profile. Close the runtime before changing saves. The launcher matches the installed title ID, single runtime account and service folder under the configured data directory. Ambiguous profiles, linked paths, unsupported versions and incomplete containers block changes. The story list reads the UTF-16 slot title, payload modification time in UTC and container size. Progress percentages have no established decoder.

**Back up profile** creates a named, SHA-256 checked .rdnasave under the lab backups folder. **Export** writes one story slot. **Export profile** includes player data, settings and all story slots. Import only trusted launcher packages for the same title and account. A digest detects corruption but cannot authenticate the sender. Individual imports merge by slot ID. Full restore replaces the entire profile. Previous launcher backup folders can also be selected for restoration after structural checks. This implementation accepts one complete v6 header and matching data blob per versioned container, with a 64 MiB package limit.

Review the affected slots before confirming any restore, import or deletion. The launcher checks running processes, locks out concurrent save operations, verifies a backup of any existing data, writes a sibling staging folder and reads it back. It checks the source again immediately before swapping directories. A failed publication attempts rollback. The previous directory is retained under .previous-* next to the active profile. Power loss between the two renames may require recovery from that directory or a verified backup. Keep the runtime closed during the entire operation. Never use your only copy to test a restore.

## Performance and diagnostics

**Performance** captures the running session's PID through the configured trusted PresentMon or imports CSV files. History reports present and display cadence, grouped FPS, frame-time peaks, p95/p99, slowest 1% and 0.1% rates and GPU busy time where available. Compare equal-length warmed routes, leaving FG off. Test XeSS compatibility separately. **Settings → Developer mode** unlocks the collapsed comparison profiles on Performance.

**Settings → Logs & crash diagnostics** opens the command preview, session log, failure digest and local export. Every launch records the working directory, arguments and managed environment in a launcher-*.launch.json. Review logs before sharing them because they can contain local paths.

## Attribution

The launcher is part of RDNA Native under the repository's GPL-3.0-or-later license. The runtime's upstream attribution and notices remain in [ATTRIBUTION.md](../ATTRIBUTION.md) and [NOTICE](../NOTICE). The launcher uses [egui and eframe](https://github.com/emilk/egui) and [Rusty File Dialog](https://github.com/PolyMeilex/rfd). Vendor SDKs and local game files are supplied separately.

## In-game PresentMon

In **Performance**, select a duration and hotkey before launching. The default is **F9** and **120 seconds**. Manual mode runs until the next key press. F11, F13 and F14 are alternatives that preserve F12 screenshots. The runtime starts the configured trusted PresentMon for its own PID, displays a small notification after the XeSS HUDless input is tagged, and publishes completed CSVs for the launcher to import. **Settings** lets you select a local PresentMon executable. No elevation is requested by the integrated feature.

Reports retain the launch manifest, runtime build, graphics preset, hardware, experiment and log location. Application timing and display cadence are separate. A generated-frame count is shown only when PresentMon identifies generated events. Existing CSVs can still be imported manually. If the game or recorder exits abruptly, use Import on any readable CSV left in the capture folder.

## Shader and pipeline preparation

**Settings → Shader & Pipeline Cache** shows the target folder and file size. **Prepare** starts the installed title in the inherited menu warmup mode, prepares the known set of pipelines, and automatically exits after flushing cache entries. **Verify** uses that mode to recheck cached pipeline names and blobs against their descriptions. These are player-initiated operations. Compilation can take several minutes. Progress reports queue totals where known and shader cache lookups, including misses. A lookup can revisit a shader, and the total can grow as jobs are discovered. An ETA is unavailable while work is still being discovered.

The runtime can translate individual shaders offline, but pipeline combinations and the adapter-specific D3D12 blobs require title and device context. Gameplay can encounter additional work. Cancel ends only the preparation process. Completed entries remain, and atomic cache writes keep incomplete files separate. Verification uses the inherited shader keys and adapter/driver compatibility checks. A build or configuration change can refresh the warm manifest while retaining compatible compiled blobs. **Clear cache** moves active shader and pipeline folders to a reversible archive after confirmation. Other cache data and saves stay in place. The automatic option runs before a player-requested Play only when the shader and pipeline cache folders are empty.

## Graphics detail

The default game configuration is preserved. FSR Ultra Quality or a higher custom FSR render scale can improve fine-detail reconstruction at the cost of more GPU work. Native mode has a separate title render-scale control. Texture quality uses the existing streamed mip controls. Motion blur uses the title's settings hook. The FSR sharpening override is optional and limited to 0.60 in the launcher. Advanced anisotropy and mip bias affect regular dynamic anisotropic samplers with a mip range. Increasing anisotropy can add sampling cost, especially on oblique surfaces. Negative bias can cause shimmer. The defaults preserve the reference sampling behavior. The optional title mip compensation reads the console descriptor’s secondary bias under FSR and caps the combined change at half a mip level. **Restore graphics defaults** drops these overrides.
