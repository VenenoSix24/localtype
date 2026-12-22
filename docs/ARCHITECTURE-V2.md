# LocalType 架构设计 v2（全面方案）

> 目标：在不破坏现有「手机→电脑文字注入 / 语音输入」的前提下，引入
> 手机摄像头、双向文件传输、电脑音频推流、双向远程控制与电源管理，
> 并为「内网 → 互联网」的传输演进预留抽象层。
>
> 文档版本：2026-12-14 · 对应代码：`localtype_desktop` (Tauri v2) + `localtype_flutter`

---

## 1. 现状基线

| 项 | 现状 |
| --- | --- |
| 桌面端 | Tauri v2 + React/TS；Rust 模块 `lib.rs`(服务/协议)、`server_state.rs`(配置/信任设备)、`hotkey.rs`、`voice.rs`、`asr.rs`、`audio_out.rs`、`model.rs` |
| 安卓端 | Flutter + Kotlin（`MicForegroundService`、MethodChannel `localtype/voice`） |
| 传输 | 局域网 WSS `wss://<PC-IP>:8765`（自签 TLS），UDP `45678` 广播发现，6 位配对码 + 32 位 token |
| 协议 | JSON `ClientMessage`/`ServerResponse`（`serde(tag="type")`）+ 二进制帧 `"LTV1"` + kind + request_id + PCM |
| 能力 | 文本注入（unicode/clipboard）、语音输入（手机麦→sherpa-onnx→注入 / VB-Cable 虚拟麦克风） |

**主要缺口**：协议没有能力协商与多路复用；传输层与业务耦合（WSS 写死在 `lib.rs`）；无文件/视频/音频下行通道；无权限模型；无电源控制。

---

## 2. 总体架构（四层）

```
┌──────────────────────────── 应用层（UI） ────────────────────────────┐
│ 桌面 Tauri 前端（设置/仪表盘/预览）        手机 Flutter（会话/文件/相机）│
└───────────────▲─────────────────────────────────────▲───────────────┘
                │ Tauri command / event               │ Provider / Service
┌───────────────┴──────────── 能力层（Capability） ────┴───────────────┐
│ VoiceService │ FileTransfer │ CameraStream │ AudioShare │ Remote │ Power │
└───────────────▲─────────────────────────────────────▲───────────────┘
                │ 统一 Stream 接口（MediaSource/Sink, ChunkSource/Sink）
┌───────────────┴──────────── 会话层（Session / Protocol v2） ─────────┴──┐
│ hello 协商 → capability ACL → 多路流(stream_id) → 流控/重传 → 审计       │
└───────────────▲─────────────────────────────────────▲──────────────────┘
                │ Link trait（send_ctrl / send_frame / rtt / caps）
┌───────────────┴──────────── 传输层（Transport） ─────┴──────────────────┐
│ LanWss（现网） │ RelayWss（互联网中继） │ P2P(QUIC/DTLS) │ AdbUsb（预留）  │
└────────────────────────────────────────────────────────────────────────┘
```

**核心原则**

1. **传输可替换**：业务只依赖 `Link`，内网/互联网/中继只是不同实现；切换不改业务代码。
2. **通道分离**：控制（JSON）与媒体（二进制帧）分道；媒体帧自带 `channel + stream_id + seq`，天然多路复用。
3. **能力最小授权**：每次连接协商能力集，危险能力（远程输入、电源）需单独授权 + 二次确认。
4. **降级可用**：无虚拟摄像头驱动 → 预览窗口；无 Opus → PCM；无摄像头权限 → 明确错误码。
5. **前后兼容**：旧客户端无 `hello` 时按 protocol=1 处理，仅开放 text/voice。

---

## 3. 传输层抽象

```rust
pub enum LinkKind { LanWss, RelayWss, P2p, Usb }

pub struct LinkCaps { pub mtu: usize, pub rtt: Duration, pub uplink_kbps: u32, pub downlink_kbps: u32 }

#[async_trait]
pub trait Link: Send + Sync {
    fn kind(&self) -> LinkKind;
    fn caps(&self) -> LinkCaps;
    async fn send_ctrl(&self, msg: &ControlMessage) -> Result<()>;
    async fn send_frame(&self, frame: Frame) -> Result<()>;      // 非阻塞，内部有界队列
    fn subscribe(&self) -> broadcast::Receiver<Inbound>;         // 控制 + 二进制统一入站
}
```

- **LanWss**：现有 WSS 8765 + UDP 45678 发现，保持默认；TLS 自签证书指纹在配对时固定（防中间人）。
- **RelayWss**（未来互联网）：手机与电脑各自向信令服务注册 `device_id + 公钥`；优先 ICE/STUN 打洞建立 P2P，失败回落中继（TURN 式转发）；中继只看密文（应用层 E2E 加密）。
- **P2p**：QUIC（多流、0-RTT、抗丢包）或 DTLS-SRTP（媒体）；作为 `Link` 的另一实现。
- **Usb**：`adb forward` 隧道，用于无 Wi-Fi 场景（预留）。
- **路径选择**：`TransportManager` 维护候选链路（局域网 > P2P > 中继 > USB），按 RTT 与可用带宽择优，失败自动切换并迁移 `stream_id` 订阅。

---

## 4. 协议 v2

### 4.1 控制通道（JSON，保留 tag="type" 风格）

```jsonc
// 手机 → 电脑
{ "type": "hello", "protocol": 2, "device_id": "...", "token": "...",
  "caps": ["text", "audio.up", "audio.down", "file", "camera",
           "screen.view", "remote.input", "power.sleep"],
  "codecs": { "audio": ["opus", "pcm16"], "video": ["h264"] } }

// 电脑 → 手机
{ "type": "welcome", "session_id": 7, "server_caps": ["..."],
  "granted": ["text", "audio.up", "file"],
  "streams": [{ "stream_id": 11, "channel": "audio.up",
                "codec": "opus", "rate": 48000, "channels": 1 }],
  "limits": { "file.chunk": 524288, "audio.up.window": 8 } }
```

- 旧客户端（无 `hello`，直接 `auth`）→ 服务端按 protocol=1，仅开放 `text`、`voice.*`（旧 `startmic` 系列原样保留）。
- 新增控制消息族：`file.offer/accept/chunk_ack/complete/abort`、`cam.start/stop/params`、`audio.down.start/stop`、`remote.request/confirm/deny`、`power.request/confirm/result`、`ping/pong`（现有）。

### 4.2 媒体通道（二进制，v2 帧头 20B）

```
 0        4      5      6      8           12          16          20
+--------+------+------+------+------------+-----------+-----------+---------+
| "LTF2" | ver  | ch   |flags | stream_id  | seq (u32) | ts_ms u32 | payload |
+--------+------+------+------+------------+-----------+-----------+---------+
```

| 字段 | 说明 |
| --- | --- |
| magic | `"LTF2"`，与旧 `"LTV1"` 区分 |
| ver | 1（帧格式版本） |
| ch | `1=audio.up` `2=audio.down` `3=video` `4=file` `5=screen` `6=control` |
| flags | bit0 关键帧 / bit1 末块 / bit2 重传 / bit3 加密 |
| stream_id | 多路复用；0 表示单次短消息 |
| seq | 通道内递增，用于丢包检测与重组 |
| ts_ms | 采集/发送时间（抖动缓冲、A/V 同步、统计） |

**流控与背压**

- 每个 stream 有有界队列（音频 4 帧、视频 2 帧、文件 8 块）；满时：音频/视频**丢最旧**，文件**阻塞发送方**。
- 文件与视频有关键帧重传（NAK）；音频不做重传，只做丢包隐藏（Opus PLC）。
- 链路带宽预算来自 `LinkCaps`，编码器据此调整码率（视频 0.5–4 Mbps）。

---

## 5. 能力模块设计

### 5.1 手机摄像头 → 电脑（虚拟摄像头）

```
CameraX(手机) → MediaCodec H.264 硬编 → LTF2/ch=video → 桌面 H.264 解码
   → 帧缓冲(30fps) → VirtualCameraSink → UnityCapture / OBS / 预览窗口
```

- 参数：默认 1280×720@30，码率 2 Mbps，GOP 1s，前后摄像头可切换，支持悬停/旋转。
- 桌面抽象 `trait VirtualCameraSink { fn push(&self, frame: VideoFrame) -> Result<()>; }`
  - `UnityCaptureSink`：共享内存 + 事件名，需 `regsvr32 UnityCapture.ax`（管理员，安装向导引导）。
  - `ObsSink`：OBS Virtual Camera 共享内存协议（用户已装 OBS 时优先）。
  - `PreviewSink`：Tauri 窗口内预览（无驱动时的降级路径，保证功能可用）。
- 失败码：`NO_CAMERA_PERMISSION`、`CODEC_UNSUPPORTED`、`SINK_NOT_REGISTERED`。

### 5.2 双向文件传输

- 分块默认 512KB（按 `limits.file.chunk` 协商），接收窗口 8 块 + ACK/NAK。
- 元数据：`name, size, sha256, mtime`；传输文件 `.ltpart`，完成后校验 sha256 再原子重命名；支持断点续传（记录 offset）。
- 路径安全：接收目录固定 `%APPDATA%\localtype\desktop\received\`（可配置白名单目录）；拒绝 `..`、绝对路径、盘符，写入前 `canonicalize` 校验前缀；符号链接不跟随。
- 冲突策略：`rename / overwrite / ask`（手机端选择，默认 rename）。
- 进度与限速：每秒上报进度；可选限速（避免打满 Wi-Fi 影响语音）。

### 5.3 电脑音频 → 手机

```
WASAPI Loopback（系统混音，48k/立体声）→ 降混/重采样 → Opus 64kbps
   → LTF2/ch=audio.down → 手机 AudioTrack 播放（抖动缓冲 120ms）
```

- 采集用 WASAPI loopback（`wasapi` crate 或 cpal loopback 设备）；进阶可选「仅捕获某个应用」（Windows 10 2004+ Process Loopback）。
- 手机端 `AudioTrack`（USAGE_MEDIA）+ 可选「记为通话音频」开关（影响蓝牙路由）。
- 与语音上行互不影响（不同 stream/channel）。

### 5.4 远程控制（预留，双通道）

抽象 `ControlEvent = Pointer{dx,dy,btn} | Key{vk,down} | Scroll | Text(string) | Clipboard`。

- **手机控电脑**：`screen` 流（Windows.Graphics.Capture + 硬件 H.264）+ `control` 通道 → `enigo` 注入（复用现有依赖）。
- **电脑控手机**：Android 端 `AccessibilityService` 或 ADB 授权；桌面渲染手机画面（scrcpy 协议或自研 MediaCodec 流）。
- 授权：`remote.input` 不在默认 granted 中；手机端每次会话弹确认，电脑端托盘显示「正在被控制」红点；随时一键断开。
- 该模块只依赖 `Link`，与传输方式无关（内网/互联网行为一致）。

### 5.5 电源管理（休眠，不是关机/注销）

```rust
// Windows：AdjustTokenPrivileges(SeShutdownPrivilege) 后调用
SetSuspendState(false /*hibernate=false → 睡眠*/, false, false);
SetSuspendState(true  /*hibernate=true  → 休眠 S4*/, false, false);
```

- 暴露两条：`power.sleep`（睡眠）与 `power.hibernate`（休眠），手机端分别标注，默认睡眠。
- 安全：仅在已配对且本次会话二次确认（手机端 3 秒倒计时确认）后执行；电脑端记录审计；不支持「关机/注销」（按需求排除）。
- 桌面端预留 `power.lock`（锁屏）以便后续扩展。

---

## 6. 安全模型

| 层 | 措施 |
| --- | --- |
| 配对 | 6 位码 + 32B token；配对成功即固定 TLS 证书指纹（防 ARP/中间人） |
| 会话 | `hello` 携带 token；服务端签发 `session_id`；能力从 `granted` 白名单派生 |
| 权限 | `TrustedClient.permissions: u32` 位图（见下），默认只开 `text/voice`；危险能力需会话内二次确认 |
| 数据 | 敏感通道（远程输入、屏幕）要求 `flags.bit3` 加密；互联网模式强制应用层 E2E（X25519 + ChaCha20-Poly1305） |
| 审计 | `%APPDATA%\localtype\desktop\logs\audit.log`：谁、何时、执行了什么能力、结果 |
| 防滥用 | 单设备并发流上限、速率限制、电源类命令冷却时间（≥30s） |

权限位：`TEXT=1<<0`、`AUDIO_UP=1<<1`、`AUDIO_DOWN=1<<2`、`FILE=1<<3`、`CAMERA=1<<4`、`SCREEN=1<<5`、`REMOTE_INPUT=1<<6`、`POWER=1<<7`。

---

## 7. 会话生命周期

```
IDLE ──(连接)──> HANDSHAKE(hello/welcome) ──> ACTIVE ──> DRAINING ──> IDLE
                     │ 失败(版本/令牌)            │ 断链/超时
                     └──> REJECTED               └──> 流清理 + 审计
```

- `ACTIVE` 内可多次 `stream open/close`（相机启停、文件传输、音频共享）。
- 断链 3s 内可重连续传（文件 offset、流订阅保留）；超过则清理临时文件。
- 心跳：控制通道 `ping` 5s，连续 3 次失败判定断链。

---

## 8. 代码结构规划

桌面端（`localtype_desktop/src-tauri/src/`）：

```
protocol/{mod.rs, control.rs, frame.rs, capability.rs}   # 协议 v2 编解码 + 能力
transport/{mod.rs, lan.rs, relay.rs, p2p.rs}             # Link 实现 + 选择器
session.rs                                               # 会话状态机 / ACL / 审计
media/{mod.rs, h264.rs, virtual_cam.rs, audio_loopback.rs}
files.rs   remote.rs   power.rs   security.rs
# 现有：hotkey.rs voice.rs asr.rs audio_out.rs model.rs（保留，接入新会话层）
```

安卓端（`localtype_flutter/`）：

```
lib/services/{file_service.dart, camera_service.dart, audio_playback_service.dart, remote_service.dart}
android/.../{CameraStreamService.kt, AudioPlaybackService.kt, FileTransferService.kt}
lib/protocol/{control.dart, frame.dart, capability.dart}
```

前端新增页面：文件传输、相机预览与参数、音频共享开关、远程控制授权、设备权限管理。

---

## 9. 配置扩展（`AppConfig` 分层，全部 `#[serde(default)]`）

```jsonc
{
  "voice_hotkey": "Ctrl+Alt+Z",
  "security": { "default_permissions": 3, "require_confirm_for": ["remote.input", "power.sleep"] },
  "files": { "receive_dir": null, "chunk_size": 524288, "conflict": "rename", "max_parallel": 2 },
  "camera": { "sink": "auto", "width": 1280, "height": 720, "fps": 30, "bitrate_kbps": 2000 },
  "audio_share": { "codec": "opus", "bitrate_kbps": 64, "jitter_ms": 120, "capture": "system" },
  "remote": { "allow_screen": false, "allow_input": false, "max_fps": 30 },
  "power": { "allow_sleep": true, "allow_hibernate": false },
  "transport": { "prefer": ["lan", "p2p", "relay"], "relay_url": null }
}
```

---

## 10. 分阶段路线图

| 阶段 | 内容 | 关键交付 | 风险 |
| --- | --- | --- | --- |
| **P0（已完成）** | 热键 v2：修饰键+主键可自定义（`Ctrl+Alt+Z`、`Ctrl+Shift+F8`），长度限制与吞键规则 | `hotkey.rs` v2 + 前端校验 | 与微信等全局热键抢占 |
| M1 协议骨架 | `protocol/` + `transport/` + 会话层；旧客户端零感知回退 | 单元测试 + 现有功能回归 | 迁移面大，需严格兼容 |
| M2 文件传输 | 分块/续传/校验/冲突策略 | 手机↔电脑互传 1GB 验证 | 路径穿越、磁盘满 |
| M3 电脑音频→手机 | WASAPI loopback + Opus + AudioTrack | 音画不同步不敏感场景可用 | 蓝牙延迟、Doze |
| M4 摄像头 | CameraX+H.264 → 虚拟摄像头/预览 | 微信/腾讯会议识别到摄像头 | 驱动安装、编解码性能 |
| M5 远程控制 | 手机控电脑优先（屏幕流+输入注入） | 授权+托盘提示+一键断开 | 安全与误操作 |
| M6 互联网 | 信令/打洞/中继 + E2E + 证书体系 | 外网可用、断线重连 | NAT 穿透成功率、运维成本 |

---

## 11. 关键风险与对策

1. **虚拟摄像头驱动**：UnityCapture 需管理员注册 → 安装向导 + 无驱动时预览降级。
2. **安卓后台限制**：相机/音频需 FGS（`FOREGROUND_SERVICE_CAMERA/MICROPHONE`），息屏 Doze 需 `PARTIAL_WAKE_LOCK` + 心跳。
3. **Wi-Fi 带宽争用**：视频占用大 → 码率自适应 + 文件限速 + 音频优先（QoS 队列权重）。
4. **安全**：远程输入/电源属高危 → 默认关闭 + 二次确认 + 审计 + 会话可见提示。
5. **兼容性**：所有新字段 `Option` + `#[serde(default)]`；协议版本双栈（v1 保留到下一个大版本）。
