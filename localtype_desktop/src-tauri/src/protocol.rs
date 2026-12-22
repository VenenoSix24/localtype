//! 协议 v2：二进制帧头与通道常量
//!
//! 帧格式（20 字节头 + payload）：
//! ```text
//! 0      4     5     6      8          12         16         20
//! +------+-----+-----+------+----------+----------+----------+---------+
//! | LTF2 | ver | ch  |flags |stream_id | seq(u32) | ts_ms_u32| payload |
//! +------+-----+-----+------+----------+----------+----------+---------+
//! ```
//! 旧版语音帧 `"LTV1"` 仍由 `voice.rs` 处理，`Frame::decode` 对非 LTF2 返回 None。

// 已启用：CH_FILE（文件分块）、CH_AUDIO_DOWN（系统音频）、CH_VIDEO（摄像头）；其余为预留
#![allow(dead_code)]

pub const MAGIC: &[u8; 4] = b"LTF2";
pub const VERSION: u8 = 1;
pub const HEADER_LEN: usize = 20;

/// 手机麦克风上行（PCM16LE）
pub const CH_AUDIO_UP: u8 = 1;
/// 电脑系统音频下行（Opus/PCM，预留）
pub const CH_AUDIO_DOWN: u8 = 2;
/// 摄像头视频（H.264，预留）
pub const CH_VIDEO: u8 = 3;
/// 文件分块
pub const CH_FILE: u8 = 4;
/// 电脑屏幕流（预留）
pub const CH_SCREEN: u8 = 5;
/// 高频输入事件（预留）
pub const CH_CONTROL: u8 = 6;

pub const FLAG_KEYFRAME: u16 = 1 << 0;
pub const FLAG_LAST: u16 = 1 << 1;
pub const FLAG_RETRANSMIT: u16 = 1 << 2;

#[derive(Clone, Debug)]
pub struct Frame {
    pub channel: u8,
    pub flags: u16,
    pub stream_id: u32,
    pub seq: u32,
    pub timestamp_ms: u32,
    pub payload: Vec<u8>,
}

impl Frame {
    pub fn new(channel: u8, stream_id: u32, seq: u32, payload: Vec<u8>) -> Self {
        let timestamp_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u32)
            .unwrap_or(0);
        Frame {
            channel,
            flags: 0,
            stream_id,
            seq,
            timestamp_ms,
            payload,
        }
    }

    pub fn is_last(&self) -> bool {
        self.flags & FLAG_LAST != 0
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(HEADER_LEN + self.payload.len());
        out.extend_from_slice(MAGIC);
        out.push(VERSION);
        out.push(self.channel);
        out.extend_from_slice(&self.flags.to_le_bytes());
        out.extend_from_slice(&self.stream_id.to_le_bytes());
        out.extend_from_slice(&self.seq.to_le_bytes());
        out.extend_from_slice(&self.timestamp_ms.to_le_bytes());
        out.extend_from_slice(&self.payload);
        out
    }

    /// 非 LTF2 数据（如旧版 LTV1 语音帧）返回 None
    pub fn decode(data: &[u8]) -> Option<Frame> {
        if data.len() < HEADER_LEN || &data[0..4] != MAGIC {
            return None;
        }
        let channel = data[5];
        let flags = u16::from_le_bytes([data[6], data[7]]);
        let stream_id = u32::from_le_bytes([data[8], data[9], data[10], data[11]]);
        let seq = u32::from_le_bytes([data[12], data[13], data[14], data[15]]);
        let timestamp_ms = u32::from_le_bytes([data[16], data[17], data[18], data[19]]);
        Some(Frame {
            channel,
            flags,
            stream_id,
            seq,
            timestamp_ms,
            payload: data[HEADER_LEN..].to_vec(),
        })
    }
}

/// 本端能力列表（hello/welcome 协商用）
pub fn server_capabilities() -> Vec<&'static str> {
    vec![
        "text",
        "voice",
        "file",
        "audio.down",
        "camera",
        "screen.view",
        "remote.input",
        "power",
    ]
}

/// 默认授予的能力
pub fn default_granted() -> Vec<&'static str> {
    vec![
        "text",
        "voice",
        "file",
        "audio.down",
        "camera",
        "screen.view",
        "remote.input",
        "power",
    ]
}

/// 通知手机开始播放电脑音频（PCM16LE）
pub fn audio_stream_start_msg(sample_rate: u32, channels: u16) -> String {
    serde_json::json!({
        "type": "audiostreamstart",
        "sample_rate": sample_rate,
        "channels": channels,
        "codec": "pcm16",
    })
    .to_string()
}

/// 通知手机停止播放电脑音频
pub fn audio_stream_stop_msg() -> String {
    serde_json::json!({ "type": "audiostreamstop" }).to_string()
}

/// 通知手机开始接收电脑屏幕（JPEG 帧，channel = screen）
pub fn screen_stream_start_msg(width: u32, height: u32, fps: u32) -> String {
    serde_json::json!({
        "type": "screenstreamstart",
        "width": width,
        "height": height,
        "fps": fps,
        "codec": "jpeg",
    })
    .to_string()
}

/// 通知手机停止接收屏幕
pub fn screen_stream_stop_msg() -> String {
    serde_json::json!({ "type": "screenstreamstop" }).to_string()
}
