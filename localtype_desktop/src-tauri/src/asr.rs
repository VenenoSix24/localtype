//! 本地离线语音识别（sherpa-onnx）
//!
//! 默认使用 Paraformer 中文小模型目录：
//! `%APPDATA%/com.localtype.desktop/models/sherpa-onnx-paraformer-zh-small-2024-03-09`

use std::{
    path::{Path, PathBuf},
    sync::Mutex,
};

use log::{info, warn};
use sherpa_onnx::{OfflineParaformerModelConfig, OfflineRecognizer, OfflineRecognizerConfig};

pub const SAMPLE_RATE: i32 = 16000;
pub const DEFAULT_MODEL_NAME: &str = "sherpa-onnx-paraformer-zh-small-2024-03-09";

pub struct AsrEngine {
    recognizer: Mutex<Option<OfflineRecognizer>>,
    model_dir: Mutex<Option<PathBuf>>,
}

impl Default for AsrEngine {
    fn default() -> Self {
        Self {
            recognizer: Mutex::new(None),
            model_dir: Mutex::new(None),
        }
    }
}

/// 默认模型根目录（`<config_dir>/models`）
pub fn models_root() -> PathBuf {
    directories::ProjectDirs::from("com", "localtype", "desktop")
        .map(|d| d.config_dir().join("models"))
        .unwrap_or_else(|| PathBuf::from("models"))
}

pub fn default_model_dir() -> PathBuf {
    models_root().join(DEFAULT_MODEL_NAME)
}

/// 在目录中查找 Paraformer 模型文件
fn find_model_files(dir: &Path) -> Result<(PathBuf, PathBuf), String> {
    let tokens = dir.join("tokens.txt");
    if !tokens.is_file() {
        return Err(format!("缺少 tokens.txt: {}", dir.display()));
    }
    for name in ["model.int8.onnx", "model.onnx"] {
        let model = dir.join(name);
        if model.is_file() {
            return Ok((model, tokens));
        }
    }
    Err(format!("缺少 model.int8.onnx / model.onnx: {}", dir.display()))
}

impl AsrEngine {
    /// 加载模型；重复调用同一目录会复用已加载实例
    pub fn load(&self, dir: &Path) -> Result<(), String> {
        let mut loaded = self.model_dir.lock().unwrap();
        if loaded.as_deref() == Some(dir) && self.recognizer.lock().unwrap().is_some() {
            return Ok(());
        }

        let (model, tokens) = find_model_files(dir)?;

        let mut config = OfflineRecognizerConfig::default();
        config.feat_config.sample_rate = SAMPLE_RATE;
        config.model_config.paraformer = OfflineParaformerModelConfig {
            model: Some(model.to_string_lossy().into_owned()),
        };
        config.model_config.tokens = Some(tokens.to_string_lossy().into_owned());
        config.model_config.num_threads = 2;
        config.model_config.provider = Some("cpu".to_string());
        config.model_config.debug = false;

        let recognizer = OfflineRecognizer::create(&config)
            .ok_or_else(|| "sherpa-onnx 识别器初始化失败（模型文件可能损坏）".to_string())?;

        *self.recognizer.lock().unwrap() = Some(recognizer);
        *loaded = Some(dir.to_path_buf());
        info!("ASR 模型已加载: {}", dir.display());
        Ok(())
    }

    pub fn is_loaded(&self) -> bool {
        self.recognizer.lock().unwrap().is_some()
    }

    pub fn loaded_dir(&self) -> Option<PathBuf> {
        self.model_dir.lock().unwrap().clone()
    }

    /// 识别 16kHz 单声道浮点采样
    pub fn transcribe(&self, samples: &[f32]) -> Result<String, String> {
        let guard = self.recognizer.lock().unwrap();
        let recognizer = guard.as_ref().ok_or("ASR 模型尚未加载")?;
        if samples.is_empty() {
            return Ok(String::new());
        }

        let stream = recognizer.create_stream();
        stream.accept_waveform(SAMPLE_RATE, samples);
        recognizer.decode(&stream);
        let result = stream.get_result();
        let text = result.map(|r| r.text).unwrap_or_default();
        Ok(text.trim().to_string())
    }

    /// 未加载时按配置目录尝试加载
    pub fn ensure_loaded(&self, configured: Option<&str>) -> Result<(), String> {
        if self.is_loaded() {
            return Ok(());
        }
        let dir = configured
            .map(PathBuf::from)
            .filter(|p| p.is_dir())
            .unwrap_or_else(default_model_dir);
        if !dir.is_dir() {
            return Err(format!(
                "未找到语音模型，请先在设置中下载。期望目录: {}",
                dir.display()
            ));
        }
        self.load(&dir)
    }
}

/// 将 i16 采样转换为 f32
pub fn pcm16_slice_to_f32(samples: &[i16]) -> Vec<f32> {
    samples.iter().map(|&s| s as f32 / 32768.0).collect()
}

/// 剔除过长/过短的静音片段（简单能量裁剪，减少识别耗时）
pub fn trim_silence(samples: &[f32]) -> Vec<f32> {
    const THRESHOLD: f32 = 0.008;
    let mut start = 0usize;
    let mut end = samples.len();
    while start < end && samples[start].abs() < THRESHOLD {
        start += 1;
    }
    while end > start && samples[end - 1].abs() < THRESHOLD {
        end -= 1;
    }
    if end <= start {
        warn!("语音片段能量过低，可能未采集到声音");
        return Vec::new();
    }
    samples[start..end].to_vec()
}
