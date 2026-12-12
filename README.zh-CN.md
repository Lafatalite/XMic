# XMic

[English](README.md) | **简体中文**

XMic 是一款纯本地运行的 Windows 麦克风处理工具。它从物理麦克风和当前播放设备采集音频，在实时处理后将声音输出到虚拟麦克风，适用于使用音响通话、游戏语音和日常连麦。

前往 **[GitHub Releases](https://github.com/mengshouer/XMic/releases/latest)** 下载最新的 Windows x64 安装包、单文件版或便携包。

## 软件截图

![XMic 声音处理页，使用模拟音频数据](docs/images/xmic-processing-chain-zh-CN.png)

## 功能

- 使用 WebRTC AEC3 消除音响回声，能够实现麦克风接收到的音响声音在对方听到时被消除。
- 使用 RNNoise 降低键盘、风扇和环境底噪。
- 提供 Natural、Balanced 和 Strong 三种 AEC 处理强度。
- 提供可调节的 VAD Gate、AGC2、High-pass Filter、麦克风增益加强（-12 至 +30 dB）和 Limiter。
- 支持指定麦克风以及多通道 USB 麦克风。
- 默认自动识别标准 VB-CABLE，并支持手动确认其他具有 render/capture endpoint pair 的虚拟音频设备。
- 所选/默认播放设备或麦克风变化并稳定 1 秒后自动重建音频链路；无关 endpoint 变化不会打断音频，所有设备共用一份全局 DSP 设置。
- 音频处理运行在独立 helper process；可恢复故障按有界退避自动重试。60 秒内连续异常退出三次后会阻止恢复，必须明确关闭再开启主开关。
- 通过「降级时的输出」决定已请求处理但链路暂不可用时的内容：原始麦克风或静音。Raw 会绕过包括 Limiter 在内的全部 DSP；静音会在虚拟输出可用时使用 output-only session。
- 持续 CPU 过载时整条 DSP 链统一退化，并在设备与负载稳定后自动恢复。
- 主开关关闭时虚拟输出保持未激活。临时 capture-only probe 检测到持续语音后每次应用运行最多提醒一次，但不会转发麦克风声音。
- 支持系统托盘后台运行。DSP 控件统一修改 draft，并通过一次由 fallback 承接的 Apply 提交；“当前活动路由”始终显示已应用设置和实际 endpoint，跟随默认麦克风时会明确标注解析结果。
- 「控制台」显示语音概率、回声衰减和信号路径。点击模块卡片可进入参数页，卡片上的开关可直接修改草稿。底部常驻输入输出电平表和启停按钮。
- 支持跟随系统、浅色和深色主题，动效遵循 Windows 动画设置。「声音处理」提供 AEC3 运行诊断，「关于」可一键复制脱敏诊断摘要。
- 「关于」页提供零录音的 Debug 全链路追踪：按秒记录播放参考、原始麦克风、AEC3 输出与最终输出四级峰值，以及硬件流格式、时钟漂移、队列与断流事件，并附自动判读提示。
- 支持开机启动以及启动后自动开始处理。
- 锁屏、断开 Windows 会话或睡眠时暂停处理并释放音频设备；会话恢复后根据保留的用户意图自动恢复。
- 所有音频均在本机处理，软件运行时不需要联网。

## 使用要求

- 目标系统为 Windows 10 22H2 / Windows 11 x64，需要可用的 Direct3D 图形驱动。
- 推荐单独安装 [VB-CABLE](https://vb-audio.com/Cable/)。XMic 不会下载、安装或捆绑虚拟音频驱动。
- 使用标准 VB-CABLE 时，XMic 会自动匹配 `CABLE Input` 写入端和 `CABLE Output` 读取端。
- 使用其他虚拟音频设备时，需要在 XMic 中手动选择写入端和读取端，并确认该 endpoint pair。驱动重装导致 endpoint ID 或已记录的 friendly identity 变化后需要重新确认。
- 在游戏或通话软件中选择虚拟设备的 capture/microphone 读取端作为麦克风。

XMic 不会修改 Windows 默认播放设备或默认麦克风。使用自动播放参考时，实际发声的音响或耳机应保持为 Windows 默认播放设备。若将虚拟麦克风设为 Windows 默认麦克风，需要在 XMic 中明确选择实际使用的物理麦克风，避免形成回授路由。

## 下载

前往 [GitHub Releases](https://github.com/mengshouer/XMic/releases/latest) 下载最新版本。每次发布提供 Windows x64 安装包、单文件和便携包，全部登记在 `SHA256SUMS.txt` 中；只有依赖要求时才额外提供对应的 MPL 源码包：

| 产物                                | 用途                                       |
| ----------------------------------- | ------------------------------------------ |
| `XMic_<version>_x64-setup.exe`      | NSIS 安装包，适合常规的当前用户安装。      |
| `XMic.exe`                          | 单文件可执行程序。复制到任意位置即可运行。 |
| `XMic_x64-portable.zip`             | 便携包。解压后直接运行其中的 `XMic.exe`。  |
| `XMic_<version>_MPL-2.0-source.zip` | MPL-2.0 依赖对应的 Source Code Form。      |

当前仅发布 x64，界面使用原生 GPUI，不再需要安装 WebView2。可在「关于 → 软件更新」中检查、下载并手动确认安装；不会自动下载安装。Scoop 用户仍可使用 `scoop update`。

### 替换 DSP 库

官方 WebRTC DSP 库已内嵌在 `XMic.exe` 中并在每次运行时落盘，因此单个文件即可运行 XMic。替换库按以下顺序解析，必须在完全退出 XMic 后替换，且不支持热替换：

1. 该次启动的命令行参数 `--dsp-library <path>`，按当前工作目录解析；该路径不会被保存，文件也不会被复制。
2. 与可执行文件同目录的 `xmic_webrtc_dsp.dll`。
3. 模式专属 `overrides` 目录中的 `xmic_webrtc_dsp.dll`：安装版与裸 EXE 使用 `%APPDATA%\com.mengshouer.xmic\overrides\`，便携模式使用 `data\overrides\`。
4. 内嵌的官方库。

替换库不做 checksum 或签名校验，只检查导出符号与 ABI 版本。若选中的库缺失、损坏或不兼容，XMic 不会静默回退到内嵌库：验证会 fail closed，音频遵循已配置的降级输出策略。所有形态同一时间只允许一个 XMic 实例，因此在已有实例运行时再执行带 `--dsp-library` 的副本只会聚焦现有窗口并提示 override 未生效。

### 启用 AEC3 神经残余回声估计

「声音处理 → AEC3」默认开启 **NREE**。安装支持 NREE 的 DSP DLL 后，将你有权使用的兼容 TFLite 模型命名为 `residual_echo_estimator.tflite`，放在「关于」显示的数据目录下的 `overrides` 文件夹。标准模式使用 `%APPDATA%\com.mengshouer.xmic\overrides`，便携模式使用 `data\overrides`。放置新模型后，关闭再开启音频处理即可重新加载。修改 NREE 开关后点击「应用」。

已应用状态会显示模型是否加载，以及 WebRTC 是否调用了估计器。未找到模型、模型无法加载或当前 DLL 缺少 NREE 时，仍会运行经典 AEC3。模型文件从本地读取。

构建可选 DLL 需要 Visual Studio 2022 C++ 工具、带 Windows 调试工具的 Windows SDK 10.0.26100.0，以及 PATH 中可用的 `python3`。执行 `pwsh -File scripts/bootstrap-webrtc.ps1` 同步源码后，运行 `pwsh -File scripts/build-webrtc.ps1 -Nree`。脚本使用 WebRTC 锁定的 GN 和 Ninja，将 DLL 和第三方声明写入 `artifacts/webrtc-nree/win-x64/`，保留原有内嵌 DSP。先从托盘退出 XMic，再用 `--dsp-library` 指定该 DLL 启动。

## 从源码构建

需要 Windows、`rust-toolchain.toml` 固定的 Rust、Visual Studio C++ tools、带 `fxc.exe` 的 Windows SDK 和 NSIS 3.11。无需 Node.js、npm 或 WebView2。仓库包含经过校验的 WebRTC DSP DLL，普通构建无需重编 WebRTC。

```powershell
cargo xtask prepare
cargo run -p xmic-desktop --bin xmic
```

完整检查与打包：

```powershell
cargo fmt --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo xtask bundle
./scripts/verify-native-release.ps1
```

`cargo xtask bundle` 校验锁定的依赖许可与 WebRTC 来源，构建原生 EXE 和 NSIS，再生成并核对 `artifacts/release/`。许可资源只在打开「关于」页面时展示。可通过 `GPUI_FXC_PATH` 与 `XMIC_MAKENSIS` 指定编译器位置。

仅修改 native DSP 或其锁定版本时才需 PowerShell 7、完整 WebRTC 工具链及额外磁盘空间：

```powershell
pwsh -File scripts/bootstrap-webrtc.ps1
pwsh -File scripts/build-webrtc.ps1
cargo xtask artifacts
```

现有音频设置与可信设备配对沿用原路径；语言和主题保存在 `app-preferences.json`。首次切换原生版时，旧 WebView 中的语言和主题会使用默认值，可重新选择。升级前请从托盘完全退出旧实例。详见 [CONTRIBUTING.md](CONTRIBUTING.md)。

## 致谢

- **[WebRTC](https://webrtc.googlesource.com/src)** — 提供实时 AEC3 声学回声消除、AGC2 自动增益控制与语音活动检测（VAD）算法。
- **[RNNoise](https://gitlab.xiph.org/xiph/rnnoise)** 与 **[nnnoiseless](https://github.com/jneem/nnnoiseless)** — Xiph.Org 的循环神经网络实时降噪模型及其纯 Rust 实现。
- **[Rubato](https://github.com/HEnquist/rubato)** 与 **[rtrb](https://github.com/mgeier/rtrb)** — 异步音频重采样与实时无锁环形缓冲区（Wait-free Ring Buffer）。
- **[windows-rs](https://github.com/microsoft/windows-rs)** — 支撑底层 Windows WASAPI 音频采集、Loopback 参考流与端点拓扑监控的 Rust 绑定。
- **[GPUI](https://gpui.rs/)** 与 **[Lucide](https://lucide.dev/)** — 原生界面框架与内嵌图标。
- **[VB-CABLE](https://vb-audio.com/Cable/)** — 常与 XMic 配合使用、将处理后麦克风音频桥接至语音或游戏软件的虚拟声卡驱动。
- **[Linux Do Community](https://linux.do/)** — 社区交流、测试与反馈。

## 许可证

XMic 使用 [MIT License](LICENSE)。第三方组件的归属说明见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。每个 release 都会把完整的依赖许可清单内嵌到「关于」页面，并在实际发布依赖要求时额外提供 MPL-2.0 Source Code Form：`XMic_<version>_MPL-2.0-source.zip`。

Windows installer、裸 EXE 与便携包均未进行 code signing。发布页会提供 `SHA256SUMS.txt` 和 unsigned 提示，GitHub build attestation 记录构建来源；运行任何产物前请先核对 SHA-256，并注意 Windows SmartScreen 可能显示未知发布者。
