use crate::config::ScaleFilter;
use egui::{Color32, ColorImage, TextureFilter, TextureHandle, TextureOptions, TextureWrapMode};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

/// 根据“缩放质量”设置生成纹理采样选项（平滑放大 + 可选 mipmap 平滑缩小）
pub fn image_texture_options(smooth_upscaling: bool, mipmaps: bool) -> TextureOptions {
    TextureOptions {
        magnification: if smooth_upscaling {
            TextureFilter::Linear
        } else {
            TextureFilter::Nearest
        },
        minification: TextureFilter::Linear,
        wrap_mode: TextureWrapMode::ClampToEdge,
        mipmap_mode: if mipmaps {
            Some(TextureFilter::Linear)
        } else {
            None
        },
    }
}

/// 主图加载参数（由设置传入后台线程）
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImageLoadParams {
    pub scale_filter: ScaleFilter,
    pub smooth_upscaling: bool,
    pub mipmaps: bool,
}

impl Default for ImageLoadParams {
    fn default() -> Self {
        Self {
            scale_filter: ScaleFilter::Bicubic,
            smooth_upscaling: true,
            mipmaps: true,
        }
    }
}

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
    /// 是否含有半透明/透明像素（用于棋盘格背景）
    pub has_alpha: bool,
}

/// 加载请求：路径 + egui 上下文（用于创建纹理）+ 缩放/采样参数
pub struct LoadRequest {
    pub path: PathBuf,
    pub cc: eframe::egui::Context,
    pub params: ImageLoadParams,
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
        bool,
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
                let result = load_image(&req.path, req.cc.clone(), req.params);
                let event = match result {
                    Ok((tex, w, h, ow, oh, exif, has_alpha)) => {
                        LoadEvent::Done(tex, req.path, w, h, ow, oh, exif, has_alpha)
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
    pub fn request(&mut self, path: PathBuf, cc: eframe::egui::Context, params: ImageLoadParams) {
        let req = LoadRequest {
            path: path.clone(),
            cc,
            params,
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
                Some(LoadEvent::Done(tex, path, w, h, ow, oh, exif, has_alpha)) => {
                    if self.wanted.as_deref() == Some(path.as_path()) {
                        return Some(Loaded {
                            path,
                            texture: tex,
                            width: w,
                            height: h,
                            orig_width: ow,
                            orig_height: oh,
                            exif,
                            has_alpha,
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
/// 同时返回是否含有非不透明像素（用于透明图棋盘格背景）。
pub fn rgba_bytes_to_color_image(width: u32, height: u32, raw: Vec<u8>) -> (ColorImage, bool) {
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
    (
        ColorImage {
            size: [width as usize, height as usize],
            pixels,
        },
        has_alpha,
    )
}

/// 读取图片 + EXIF，应用方向修正，返回 egui 纹理
#[allow(clippy::type_complexity)]
fn load_image(
    path: &Path,
    cc: eframe::egui::Context,
    params: ImageLoadParams,
) -> Result<(TextureHandle, u32, u32, u32, u32, Option<ExifInfo>, bool), String> {
    // 1. 先尝试提取 EXIF（失败不影响显示）
    let exif = extract_exif(path);

    // 2. 方向（EXIF Orientation，默认 1）
    let orient: u32 = exif
        .as_ref()
        .and_then(|info| info.entries.iter().find(|(k, _)| k == "Orientation"))
        .and_then(|(_, v)| v.parse().ok())
        .unwrap_or(1);

    // 3. 低内存解码（JPEG 走缩放解码，超大图按显示上限与设置的滤波器缩放）
    let (w, h, ow, oh, pixels) = crate::decode::decode_for_display(path, orient, params.scale_filter)?;

    // 4. 直接转为 egui 像素缓冲（零拷贝）
    let (color_image, has_alpha) = rgba_bytes_to_color_image(w, h, pixels);
    let texture = cc.load_texture(
        "main",
        color_image,
        image_texture_options(params.smooth_upscaling, params.mipmaps),
    );
    Ok((texture, w, h, ow, oh, exif, has_alpha))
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
