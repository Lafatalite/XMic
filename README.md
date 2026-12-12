# XMic

**English** | [简体中文](README.zh-CN.md)

XMic is a fully local Windows microphone processing application. It captures audio from a physical microphone and the active playback device, processes it in real time, and sends the result to a virtual microphone. It is designed for speakerphone calls, in-game voice chat, and everyday voice communication.

Download the latest Windows x64 installer, standalone executable, or portable archive from **[GitHub Releases](https://github.com/mengshouer/XMic/releases/latest)**.

## Screenshot

![XMic Processing view with simulated audio data](docs/images/xmic-processing-chain-en.png)

## Features

- Uses WebRTC AEC3 to cancel speaker audio picked up by the microphone before it reaches other participants.
- Reduces keyboard, fan, and ambient noise with RNNoise.
- Provides Natural, Balanced, and Strong AEC presets.
- Includes configurable VAD Gate, AGC2, High-pass Filter, Microphone Gain/Boost (-12 to +30 dB), and Limiter stages.
- Supports selected microphones and multichannel USB microphones.
- Automatically detects standard VB-CABLE installations by default and supports manually confirmed render/capture endpoint pairs from other virtual audio devices.
- Rebuilds the audio pipeline after the selected/default playback device or microphone remains stable for one second, while ignoring unrelated endpoint churn and keeping one global DSP configuration.
- Runs audio processing in a separate helper process and retries recoverable failures with bounded backoff. Three unexpected helper crashes within 60 seconds block recovery until the main switch is explicitly turned Off and On.
- Uses one “Output while degraded” setting while processing is requested but temporarily unavailable: raw microphone audio or silence. Raw bypasses every DSP stage, including the limiter; silence uses an output-only session when the virtual device is available.
- Falls back as one complete chain during sustained CPU overload and restores processing after load and devices stabilize.
- Keeps the virtual output inactive while the main switch is Off. A temporary capture-only probe can send one notification per app run after sustained speech is detected; it never forwards microphone audio.
- Supports background operation from the system tray. DSP controls edit a shared draft and are applied together through one fallback-backed Apply action; Current active route always shows applied settings and actual endpoints, explicitly identifying a resolved default microphone.
- The Console shows voice probability, echo attenuation, and the signal path. Select a module to edit its parameters or use its switch to update the draft. Input and output meters and the start/stop button stay visible across all tabs.
- Supports System, Light, and Dark themes and follows the Windows animation setting. Processing includes AEC3 runtime diagnostics. About lets you copy a redacted diagnostic summary in one click.
- Offers a zero-audio Debug trace in the About view that records per-second render, raw microphone, post-AEC3, and final output peaks together with stream formats, clock drift, queue depth, dropout events, and automatic findings.
- Supports launch at sign-in and optional automatic processing after startup.
- Pauses processing and releases audio devices while Windows is locked, disconnected, or sleeping, then automatically recovers the preserved desired state after the session returns.
- Processes all audio locally and requires no network connection at runtime.

## Requirements

- Targets Windows 10 22H2 and Windows 11 x64, with a usable Direct3D graphics driver.
- A separately installed [VB-CABLE](https://vb-audio.com/Cable/) is recommended. XMic does not download, install, or bundle a virtual audio driver.
- With a standard VB-CABLE installation, XMic automatically pairs the `CABLE Input` render endpoint with the `CABLE Output` capture endpoint.
- Other virtual audio devices require manually selecting and confirming their render/capture endpoint pair. The pair must be confirmed again if a driver reinstall changes its endpoint IDs or recorded friendly identities.
- Select the virtual device's capture/microphone endpoint as the microphone in games and calling applications.

XMic does not change the default Windows playback device or microphone. When automatic playback reference is enabled, keep the speakers or headphones that actually produce sound as the default Windows playback device. If the virtual microphone is the default Windows microphone, explicitly select the physical microphone in XMic to avoid a feedback route.

## Downloads

Download the latest build from [GitHub Releases](https://github.com/mengshouer/XMic/releases/latest). Releases publish Windows x64 installer, standalone and portable payloads, all listed in `SHA256SUMS.txt`. A matching MPL source archive is included only when required by the resolved dependencies:

| Payload                             | Use                                                                        |
| ----------------------------------- | -------------------------------------------------------------------------- |
| `XMic_<version>_x64-setup.exe`      | NSIS installer for a normal per-user installation.                         |
| `XMic.exe`                          | Standalone executable. Copy one file anywhere and run it.                  |
| `XMic_x64-portable.zip`             | Portable archive. Extract it and run `XMic.exe` from the extracted folder. |
| `XMic_<version>_MPL-2.0-source.zip` | Source Code Form for the MPL-2.0 dependencies.                             |

Only x64 is published. The interface is native GPUI and does not require or install WebView2. Open **About → Updates** to check, download and explicitly install an update; downloads are never installed automatically. Scoop users can continue to run `scoop update`.

### Replacing the DSP library

The official WebRTC DSP library is embedded in `XMic.exe` and materialized for each run, so a single file is enough to run XMic. A replacement library is resolved in this order and must be replaced while XMic is fully closed; there is no hot swap:

1. `--dsp-library <path>` on that one launch, resolved against the current directory. The path is never stored and the file is never copied.
2. `xmic_webrtc_dsp.dll` next to the executable.
3. `xmic_webrtc_dsp.dll` in the mode-specific `overrides` directory: `%APPDATA%\com.mengshouer.xmic\overrides\` for the standard and standalone editions, `data\overrides\` for portable mode.
4. The embedded official library.

A replacement library is not checksum- or signature-verified, and only the exported symbols and the ABI version are checked. If a selected library is missing, corrupt, or incompatible, XMic does not silently fall back to the embedded one: validation fails closed and audio follows the configured degraded-output policy. Only one XMic instance runs at a time across all editions, so starting a second copy with `--dsp-library` only focuses the running window and reports that the override was not applied.

## Building from Source

Use Windows, the Rust toolchain pinned in `rust-toolchain.toml`, Visual Studio C++ tools, a Windows SDK containing `fxc.exe`, and NSIS 3.11. Node.js, npm and WebView2 are not required. The repository contains a verified WebRTC DSP DLL; ordinary builds do not rebuild WebRTC.

```powershell
cargo xtask prepare
cargo run -p xmic-desktop --bin xmic
```

Validation and release packaging:

```powershell
cargo fmt --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo xtask bundle
./scripts/verify-native-release.ps1
```

`cargo xtask bundle` verifies locked dependency notices and WebRTC provenance, builds the native EXE and NSIS installer, then prepares `artifacts/release/` and its exact checksum list. Notices are displayed on demand in About. Override SDK/tool paths with `GPUI_FXC_PATH` and `XMIC_MAKENSIS` when needed.

Only changes to the native DSP or pinned WebRTC revision require PowerShell 7, the full WebRTC toolchain and additional disk space:

```powershell
pwsh -File scripts/bootstrap-webrtc.ps1
pwsh -File scripts/build-webrtc.ps1
cargo xtask artifacts
```

Existing audio settings and trusted endpoint pairs retain their paths. Language and theme are stored in `app-preferences.json`; the initial native launch starts these two preferences from defaults rather than reading the old WebView profile. Fully exit the old tray instance before upgrading. See [CONTRIBUTING.md](CONTRIBUTING.md).

### Optional AEC3 neural residual echo estimation (NREE)

After `scripts/bootstrap-webrtc.ps1` finishes, make sure `python3` is on PATH. Use Visual Studio 2022 C++ tools and Windows SDK 10.0.26100.0 with Debugging Tools for Windows. Run `pwsh -File scripts/build-webrtc.ps1 -Nree` to build the optional DLL and third-party notices in `artifacts/webrtc-nree/win-x64/`. The build uses the GN and Ninja versions pinned by WebRTC. The embedded DSP stays unchanged.

Fully exit XMic and start it with `--dsp-library` pointing to that DLL. Place a compatible model you have permission to use at `overrides/residual_echo_estimator.tflite` under the data directory shown in About. Restart processing after changing the model. **Processing → AEC3** enables NREE by default and reports when the estimator runs. Classic AEC3 remains available if the library lacks NREE support or the model cannot load.

## Acknowledgements

- **[WebRTC](https://webrtc.googlesource.com/src)** — real-time AEC3 acoustic echo cancellation, AGC2 automatic gain control, and voice activity detection.
- **[RNNoise](https://gitlab.xiph.org/xiph/rnnoise)** & **[nnnoiseless](https://github.com/jneem/nnnoiseless)** — Xiph.Org's recurrent neural network noise suppression model and its pure-Rust implementation.
- **[Rubato](https://github.com/HEnquist/rubato)** & **[rtrb](https://github.com/mgeier/rtrb)** — asynchronous audio resampling and realtime-safe wait-free ring buffers.
- **[windows-rs](https://github.com/microsoft/windows-rs)** — Rust bindings for Windows WASAPI audio capture, loopback reference, and endpoint topology monitoring.
- **[GPUI](https://gpui.rs/)** and **[Lucide](https://lucide.dev/)** — native interface framework and embedded iconography.
- **[VB-CABLE](https://vb-audio.com/Cable/)** — virtual audio driver commonly paired with XMic for routing processed microphone audio into voice and game apps.
- **[Linux Do Community](https://linux.do/)** — community discussion, testing, and feedback.

## License

XMic is licensed under the [MIT License](LICENSE). See [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) for third-party attribution. Every release embeds the complete dependency notices in the About page and, when required by the release graph, publishes MPL-2.0 Source Code Form as `XMic_<version>_MPL-2.0-source.zip`.

The Windows installer, the standalone executable, and the portable archive are all unsigned. Release pages provide `SHA256SUMS.txt` and an unsigned-binary warning, while a GitHub build attestation records build provenance. Verify the SHA-256 checksum before running any payload, and expect Windows SmartScreen to report an unknown publisher.
