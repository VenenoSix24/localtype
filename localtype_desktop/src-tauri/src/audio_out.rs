//! 虚拟麦克风输出：把手机回传的 PCM 写入系统播放设备（通常是 VB-Cable 的 CABLE Input）

use std::{
    collections::VecDeque,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::FromSample;
use log::info;

pub const SOURCE_RATE: f32 = 16000.0;

/// 列出所有输出设备名称（供设置页选择）
pub fn list_output_devices() -> Vec<String> {
    let host = cpal::default_host();
    let mut names: Vec<String> = host
        .output_devices()
        .map(|devices| devices.filter_map(|d| d.name().ok()).collect())
        .unwrap_or_default();
    names.sort();
    names
}

pub struct VirtualMic {
    buffer: Arc<Mutex<VecDeque<f32>>>,
    running: Arc<AtomicBool>,
    ratio: f32,
    max_len: usize,
}

impl VirtualMic {
    /// 按名称模糊匹配输出设备并启动常驻输出流（无音频时输出静音）
    pub fn start(query: &str) -> Result<Self, String> {
        let query = if query.trim().is_empty() {
            "CABLE Input"
        } else {
            query.trim()
        };
        let host = cpal::default_host();
        let device = host
            .output_devices()
            .map_err(|e| format!("枚举音频输出设备失败: {e}"))?
            .find(|d| {
                d.name()
                    .map(|n| n.to_lowercase().contains(&query.to_lowercase()))
                    .unwrap_or(false)
            })
            .ok_or_else(|| {
                format!("未找到输出设备「{query}」，请先安装 VB-Cable 并在系统声音设置中确认设备名")
            })?;

        let supported = device
            .default_output_config()
            .map_err(|e| format!("读取设备默认格式失败: {e}"))?;
        let sample_format = supported.sample_format();
        let config: cpal::StreamConfig = supported.config();
        let channels = config.channels as usize;
        let dst_rate = config.sample_rate.0 as f32;
        let device_name = device.name().unwrap_or_else(|_| query.to_string());
        info!("虚拟麦克风输出设备: {}", device_name);

        let buffer = Arc::new(Mutex::new(VecDeque::<f32>::new()));
        let running = Arc::new(AtomicBool::new(true));
        let buffer_for_stream = buffer.clone();
        let running_for_stream = running.clone();

        std::thread::Builder::new()
            .name("localtype-audio-out".into())
            .spawn(move || {
                let stream = match sample_format {
                    cpal::SampleFormat::F32 => {
                        build_stream::<f32>(&device, &config, channels, buffer_for_stream)
                    }
                    cpal::SampleFormat::I16 => {
                        build_stream::<i16>(&device, &config, channels, buffer_for_stream)
                    }
                    cpal::SampleFormat::U16 => {
                        build_stream::<u16>(&device, &config, channels, buffer_for_stream)
                    }
                    cpal::SampleFormat::I32 => {
                        build_stream::<i32>(&device, &config, channels, buffer_for_stream)
                    }
                    other => Err(format!("不支持的音频采样格式: {other:?}")),
                };

                let stream = match stream {
                    Ok(s) => s,
                    Err(e) => {
                        log::error!("启动虚拟麦克风失败: {}", e);
                        running_for_stream.store(false, Ordering::Relaxed);
                        return;
                    }
                };

                if let Err(e) = stream.play() {
                    log::error!("虚拟麦克风播放失败: {}", e);
                    running_for_stream.store(false, Ordering::Relaxed);
                    return;
                }
                info!("虚拟麦克风输出已启动");
                while running_for_stream.load(Ordering::Relaxed) {
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
            })
            .map_err(|e| format!("创建音频线程失败: {e}"))?;

        Ok(Self {
            buffer,
            running,
            ratio: dst_rate / SOURCE_RATE,
            max_len: (dst_rate * 2.0) as usize,
        })
    }

    /// 写入手机回传的 PCM16LE 数据（自动重采样到设备采样率）
    pub fn push_pcm16(&self, bytes: &[u8]) {
        let samples: Vec<f32> = bytes
            .chunks_exact(2)
            .map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0)
            .collect();
        if samples.is_empty() {
            return;
        }

        let mut buffer = self.buffer.lock().unwrap();
        if self.ratio <= 1.01 {
            buffer.extend(samples);
        } else {
            let out_len = (samples.len() as f32 * self.ratio) as usize;
            for i in 0..out_len {
                let idx = (i as f32 / self.ratio) as usize;
                buffer.push_back(samples.get(idx).copied().unwrap_or(0.0));
            }
        }
        // 避免缓冲无限增长导致延迟累积
        while buffer.len() > self.max_len {
            buffer.pop_front();
        }
    }
}

impl Drop for VirtualMic {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Relaxed);
    }
}

fn build_stream<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    channels: usize,
    buffer: Arc<Mutex<VecDeque<f32>>>,
) -> Result<cpal::Stream, String>
where
    T: cpal::SizedSample + FromSample<f32>,
{
    device
        .build_output_stream(
            config,
            move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
                let mut queue = match buffer.lock() {
                    Ok(q) => q,
                    Err(_) => return,
                };
                for frame in data.chunks_mut(channels) {
                    let sample = queue.pop_front().unwrap_or(0.0);
                    for out in frame.iter_mut() {
                        *out = T::from_sample(sample);
                    }
                }
            },
            |err| log::error!("虚拟麦克风输出流错误: {}", err),
            None,
        )
        .map_err(|e| format!("创建音频输出流失败: {e}"))
}
