use egui::{Color32, ColorImage, TextureHandle};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

/// EXIF 信息摘要
#[derive(Debug, Clone, Default)]
pub struct ExifInfo {
    pub entries: Vec<(String, String)>,
}

/// 加载结果
pub struct Loaded {
    pub path: PathBuf,
    pub texture: TextureHandle,
    /// 纹理宽高（可能因大图缩放解码小于原始尺寸）
    pub width: u32,
    pub height: u32,
    /// 原图宽高（方向修正后），用于状态栏显示和裁剪坐标换算
    pub orig_width: u32,
    pub orig_height: u32,
    pub exif: Option<ExifInfo>,
}

/// 加载请求：路径 + egui 上下文（用于创建纹理）
pub struct LoadRequest {
    pub path: PathBuf,
    pub cc: eframe::egui::Context,
}

enum LoadEvent {
    Done(
        egui::TextureHandle,
        PathBuf,
        u32,
        u32,
        u32,
        u32,
        Option<ExifInfo>,
    ),
    Err(PathBuf, String),
}

/// 后台图片加载器：串行解码，避免 UI 卡顿
pub struct ImageLoader {
    tx: Sender<LoadRequest>,
    rx: Receiver<LoadEvent>,
    /// 期望的最新路径（丢弃过期结果用）
    wanted: Option<PathBuf>,
    /// 已处理但尚未取走的结果
    pending: Option<LoadEvent>,
    /// 最近一次请求是否失败
    last_failed: bool,
}

impl ImageLoader {
    pub fn new() -> Self {
        let (req_tx, req_rx): (Sender<LoadRequest>, Receiver<LoadRequest>) = mpsc::channel();
        let (ev_tx, ev_rx): (Sender<LoadEvent>, Receiver<LoadEvent>) = mpsc::channel();
        thread::spawn(move || {
            let mut next = req_rx.recv();
            while let Ok(mut req) = next {
                // 快速翻图时只保留队列里最新的请求，跳过中间图片的解码（省 CPU 和峰值内存）
                while let Ok(newer) = req_rx.try_recv() {
                    req = newer;
                }
                let result = load_image(&req.path, req.cc.clone());
                let event = match result {
                    Ok((tex, w, h, ow, oh, exif)) => {
                        LoadEvent::Done(tex, req.path, w, h, ow, oh, exif)
                    }
                    Err(e) => LoadEvent::Err(req.path, e),
                };
                if ev_tx.send(event).is_err() {
                    break;
                }
                next = req_rx.recv();
            }
        });
        Self {
            tx: req_tx,
            rx: ev_rx,
            wanted: None,
            pending: None,
            last_failed: false,
        }
    }

    /// 请求加载某路径（会丢弃之前的未完成请求）
    pub fn request(&mut self, path: PathBuf, cc: eframe::egui::Context) {
        let req = LoadRequest {
            path: path.clone(),
            cc,
        };
        let _ = self.tx.send(req);
        self.wanted = Some(path);
        self.last_failed = false;
        // 清空旧结果
        self.pending = None;
    }

    /// 最近一次请求是否失败
    pub fn failed(&self) -> bool {
        self.last_failed
    }

    /// 轮询结果；仅当结果路径等于最新请求路径时返回
    pub fn poll(&mut self) -> Option<Loaded> {
        loop {
            let event = if let Some(ev) = self.pending.take() {
                Some(ev)
            } else {
                self.rx.try_recv().ok()
            };
            match event {
                Some(LoadEvent::Done(tex, path, w, h, ow, oh, exif)) => {
                    if self.wanted.as_deref() == Some(path.as_path()) {
                        return Some(Loaded {
                            path,
                            texture: tex,
                            width: w,
                            height: h,
                            orig_width: ow,
                            orig_height: oh,
                            exif,
                        });
                    }
                    // 过期结果，丢弃并继续轮询
                }
                Some(LoadEvent::Err(path, msg)) => {
                    if self.wanted.as_deref() == Some(path.as_path()) {
                        eprintln!("加载失败 {}: {msg}", path.display());
                        self.last_failed = true;
                        return None;
                    }
                }
                None => return None,
            }
        }
    }
}

/// 把 RGBA 原始字节（未预乘）零拷贝转成 egui ColorImage。
/// 全不透明（JPEG/大多数 BMP）时完全不改数据；含半透明像素时就地做预乘。
pub fn rgba_bytes_to_color_image(width: u32, height: u32, raw: Vec<u8>) -> ColorImage {
    debug_assert_eq!(raw.len(), width as usize * height as usize * 4);
    let mut pixels: Vec<Color32> = bytemuck::cast_vec(raw);
    let mut has_alpha = false;
    for p in pixels.iter() {
        if p.a() != 255 {
            has_alpha = true;
            break;
        }
    }
    if has_alpha {
        for p in pixels.iter_mut() {
            let a = p.a();
            if a != 255 {
                *p = Color32::from_rgba_unmultiplied(p.r(), p.g(), p.b(), a);
            }
        }
    }
    ColorImage {
        size: [width as usize, height as usize],
        pixels,
    }
}

/// 读取图片 + EXIF，应用方向修正，返回 egui 纹理
fn load_image(
    path: &Path,
    cc: eframe::egui::Context,
) -> Result<(TextureHandle, u32, u32, u32, u32, Option<ExifInfo>), String> {
    // 1. 先尝试提取 EXIF（失败不影响显示）
    let exif = extract_exif(path);

    // 2. 方向（EXIF Orientation，默认 1）
    let orient: u32 = exif
        .as_ref()
        .and_then(|info| info.entries.iter().find(|(k, _)| k == "Orientation"))
        .and_then(|(_, v)| v.parse().ok())
        .unwrap_or(1);

    // 3. 低内存解码（JPEG 走缩放解码，超大图按显示上限缩放）
    let (w, h, ow, oh, pixels) = crate::decode::decode_for_display(path, orient)?;

    // 4. 直接转为 egui 像素缓冲（零拷贝）
    let color_image = rgba_bytes_to_color_image(w, h, pixels);
    let texture = cc.load_texture("main", color_image, egui::TextureOptions::LINEAR);
    Ok((texture, w, h, ow, oh, exif))
}

/// 提取 EXIF 关键信息
fn extract_exif(path: &Path) -> Option<ExifInfo> {
    let file = std::fs::File::open(path).ok()?;
    let mut buf = std::io::BufReader::new(file);
    let exif_reader = exif::Reader::new();
    let exif = exif_reader.read_from_container(&mut buf).ok()?;

    let mut entries: Vec<(String, String)> = Vec::new();
    for f in exif.fields() {
        let name = format!("{}", f.tag);
        let value = if f.tag == exif::Tag::Orientation {
            f.value.get_uint(0).unwrap_or(1).to_string()
        } else {
            f.display_value().to_string()
        };
        // 只保留常见字段，过滤过长的
        if value.len() <= 200 {
            entries.push((name, value));
        }
    }
    // 限制条目数量，避免面板过长
    entries.truncate(60);
    if entries.is_empty() {
        None
    } else {
        Some(ExifInfo { entries })
    }
}
