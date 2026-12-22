//! ASR 模型下载与解压

use std::{
    fs::File,
    io::{BufReader, Write},
    path::{Path, PathBuf},
};

use futures_util::StreamExt;
use log::{info, warn};
use tauri::{AppHandle, Emitter};

pub const MODEL_ARCHIVE: &str = "sherpa-onnx-paraformer-zh-small-2024-03-09.tar.bz2";

fn candidate_urls() -> Vec<String> {
    let path = format!(
        "k2-fsa/sherpa-onnx/releases/download/asr-models/{MODEL_ARCHIVE}"
    );
    vec![
        format!("https://github.com/{path}"),
        format!("https://ghproxy.net/https://github.com/{path}"),
        format!("https://gh-proxy.com/https://github.com/{path}"),
    ]
}

fn emit_progress(app: &AppHandle, payload: serde_json::Value) {
    let _ = app.emit("model-progress", payload);
}

/// 下载模型压缩包到 `root`，返回压缩包路径
async fn download(app: &AppHandle, root: &Path) -> Result<PathBuf, String> {
    tokio::fs::create_dir_all(root)
        .await
        .map_err(|e| format!("创建模型目录失败: {e}"))?;
    let archive = root.join(MODEL_ARCHIVE);
    let part = root.join(format!("{MODEL_ARCHIVE}.part"));

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(1800))
        .build()
        .map_err(|e| e.to_string())?;

    let mut last_error = String::new();
    for url in candidate_urls() {
        info!("尝试下载 ASR 模型: {}", url);
        let response = match client.get(&url).send().await {
            Ok(r) if r.status().is_success() => r,
            Ok(r) => {
                last_error = format!("{url} 返回 {}", r.status());
                continue;
            }
            Err(e) => {
                last_error = format!("{url} 请求失败: {e}");
                continue;
            }
        };

        let total = response.content_length().unwrap_or(0);
        let mut file = match tokio::fs::File::create(&part).await {
            Ok(f) => f,
            Err(e) => return Err(format!("创建临时文件失败: {e}")),
        };

        let mut downloaded: u64 = 0;
        let mut stream = response.bytes_stream();
        let mut failed = None;
        while let Some(chunk) = stream.next().await {
            match chunk {
                Ok(bytes) => {
                    use tokio::io::AsyncWriteExt;
                    if let Err(e) = file.write_all(&bytes).await {
                        failed = Some(format!("写入文件失败: {e}"));
                        break;
                    }
                    downloaded += bytes.len() as u64;
                    let percent = if total > 0 {
                        (downloaded as f64 / total as f64 * 100.0) as u32
                    } else {
                        0
                    };
                    emit_progress(
                        app,
                        serde_json::json!({
                            "stage": "download",
                            "downloaded": downloaded,
                            "total": total,
                            "percent": percent,
                        }),
                    );
                }
                Err(e) => {
                    failed = Some(format!("下载中断: {e}"));
                    break;
                }
            }
        }
        if let Some(e) = failed {
            last_error = e;
            continue;
        }
        if total > 0 && downloaded < total {
            last_error = format!("下载不完整（{downloaded}/{total}）");
            continue;
        }

        tokio::fs::rename(&part, &archive)
            .await
            .map_err(|e| format!("保存模型文件失败: {e}"))?;
        return Ok(archive);
    }

    Err(format!("模型下载失败：{last_error}"))
}

fn extract(archive: &Path, root: &Path) -> Result<PathBuf, String> {
    let file = File::open(archive).map_err(|e| format!("打开模型压缩包失败: {e}"))?;
    let decoder = bzip2::read::BzDecoder::new(BufReader::new(file));
    let mut tar = tar::Archive::new(decoder);
    tar.unpack(root)
        .map_err(|e| format!("解压模型失败: {e}"))?;

    let stem = MODEL_ARCHIVE.trim_end_matches(".tar.bz2");
    let candidates = [root.join(stem), root.to_path_buf()];
    for dir in candidates {
        let tokens = dir.join("tokens.txt");
        if tokens.is_file() {
            return Ok(dir);
        }
    }
    Err("解压完成但未找到 tokens.txt".to_string())
}

/// 下载并解压模型，返回模型目录
pub async fn download_model(app: &AppHandle, root: &Path) -> Result<PathBuf, String> {
    let stem = MODEL_ARCHIVE.trim_end_matches(".tar.bz2");
    let model_dir = root.join(stem);
    if model_dir.join("tokens.txt").is_file() {
        return Ok(model_dir);
    }

    let archive = download(app, root).await?;
    emit_progress(app, serde_json::json!({"stage": "extract"}));

    let archive_clone = archive.clone();
    let root_clone = root.to_path_buf();
    let dir = tokio::task::spawn_blocking(move || extract(&archive_clone, &root_clone))
        .await
        .map_err(|e| format!("解压线程失败: {e}"))??;

    // 解压成功后删除压缩包，节省磁盘
    if let Err(e) = std::fs::remove_file(&archive) {
        warn!("删除模型压缩包失败: {}", e);
    }

    emit_progress(app, serde_json::json!({"stage": "done"}));
    info!("模型解压完成: {}", dir.display());

    // 触发一次 flush，确保进度事件落地
    let _ = std::io::stdout().flush();
    Ok(dir)
}
