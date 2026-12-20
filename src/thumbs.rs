use crate::decode;
use egui::TextureHandle;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

/// 后台解码出的缩略图像素
struct ThumbPixels {
    path: PathBuf,
    width: u32,
    height: u32,
    pixels: Vec<u8>, // RGBA
}

enum ThumbEvent {
    Done(ThumbPixels),
    Err(PathBuf),
}

/// 缩略图缓存：后台线程解码，UI 线程分配纹理，LRU 淘汰控制内存上限
pub struct ThumbCache {
    tx: Sender<PathBuf>,
    rx: Receiver<ThumbEvent>,
    cache: HashMap<PathBuf, TextureHandle>,
    /// LRU 顺序（最近使用在尾部）
    order: VecDeque<PathBuf>,
    /// 正在请求中的路径，避免重复入队
    inflight: HashMap<PathBuf, ()>,
    /// 缓存上限（可在设置中调整）
    max_cache: usize,
}

impl ThumbCache {
    pub fn with_capacity(max_cache: usize) -> Self {
        let max_cache = max_cache.max(8);
        let (req_tx, req_rx): (Sender<PathBuf>, Receiver<PathBuf>) = mpsc::channel();
        let (ev_tx, ev_rx): (Sender<ThumbEvent>, Receiver<ThumbEvent>) = mpsc::channel();
        thread::spawn(move || {
            for path in req_rx {
                let event = match generate_thumb_pixels(&path) {
                    Some(pixels) => ThumbEvent::Done(pixels),
                    None => ThumbEvent::Err(path),
                };
                if ev_tx.send(event).is_err() {
                    break;
                }
            }
        });
        Self {
            tx: req_tx,
            rx: ev_rx,
            cache: HashMap::new(),
            order: VecDeque::new(),
            inflight: HashMap::new(),
            max_cache,
        }
    }

    /// 调整缓存上限（立即按 LRU 淘汰超出部分）
    pub fn set_capacity(&mut self, max_cache: usize) {
        self.max_cache = max_cache.max(8);
        self.evict_if_needed();
    }

    /// 请求生成缩略图（若未缓存且不在队列中）
    pub fn request(&mut self, path: &Path) {
        if self.cache.contains_key(path) || self.inflight.contains_key(path) {
            return;
        }
        self.inflight.insert(path.to_path_buf(), ());
        let _ = self.tx.send(path.to_path_buf());
    }

    /// UI 线程轮询：分配纹理并入缓存
    pub fn poll(&mut self, cc: eframe::egui::Context, options: egui::TextureOptions) {
        loop {
            let event = self.rx.try_recv().ok();
            match event {
                Some(ThumbEvent::Done(pixels)) => {
                    // 零拷贝：缩略图解码结果全不透明，直接复用像素缓冲转成 ColorImage
                    let (color, _) = crate::loader::rgba_bytes_to_color_image(
                        pixels.width,
                        pixels.height,
                        pixels.pixels,
                    );
                    let tex = cc.load_texture(
                        &format!("thumb_{}", pixels.path.display()),
                        color,
                        options,
                    );
                    let existed = self.cache.contains_key(&pixels.path);
                    self.cache.insert(pixels.path.clone(), tex);
                    if !existed {
                        self.order.push_back(pixels.path.clone());
                        self.evict_if_needed();
                    }
                    self.inflight.remove(&pixels.path);
                }
                Some(ThumbEvent::Err(path)) => {
                    self.inflight.remove(&path);
                }
                None => return,
            }
        }
    }

    fn evict_if_needed(&mut self) {
        while self.cache.len() > self.max_cache {
            if let Some(old) = self.order.pop_front() {
                self.cache.remove(&old);
            } else {
                break;
            }
        }
    }

    /// 取纹理并把该路径标记为最近使用
    pub fn get_mut(&mut self, path: &Path) -> Option<&TextureHandle> {
        if !self.cache.contains_key(path) {
            return None;
        }
        if let Some(pos) = self.order.iter().position(|p| p == path) {
            if let Some(p) = self.order.remove(pos) {
                self.order.push_back(p);
            }
        }
        self.cache.get(path)
    }

    /// 是否还有缩略图在后台生成中（用于持续请求重绘）
    pub fn has_inflight(&self) -> bool {
        !self.inflight.is_empty()
    }

    /// 清空已缓存的纹理（纹理采样选项变化时调用，后台生成中的任务继续使用新选项入缓存）
    pub fn clear(&mut self) {
        self.cache.clear();
        self.order.clear();
    }
}

/// 后台解码：读取图片并缩放到 256px 以内，返回 RGBA 像素
fn generate_thumb_pixels(path: &Path) -> Option<ThumbPixels> {
    let (w, h, pixels) = decode::decode_thumbnail_rgba(path)?;
    Some(ThumbPixels {
        path: path.to_path_buf(),
        width: w,
        height: h,
        pixels,
    })
}
