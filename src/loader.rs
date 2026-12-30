use crate::config::ScaleFilter;
use egui::{Color32, ColorImage, Context, TextureFilter, TextureHandle, TextureOptions, TextureWrapMode};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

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
    pub raw: crate::raw::RawDecodeParams,
}

impl Default for ImageLoadParams {
    fn default() -> Self {
        Self {
            scale_filter: ScaleFilter::Bicubic,
            smooth_upscaling: true,
            mipmaps: true,
            raw: crate::raw::RawDecodeParams::default(),
        }
    }
}

/// EXIF 信息摘要
#[derive(Debug, Clone, Default)]
pub struct ExifInfo {
    pub entries: Vec<(String, String)>,
}

/// 后台解码出的原始像素结果（不含 GPU 纹理）。
/// 后台线程只解码像素，纹理统一在 UI 线程按需创建：
/// 过期结果被丢弃时只释放 CPU 内存，不会在 egui `TexturesDelta` 中留下
/// “同帧既 set 又 free”的纹理记录（会导致 wgpu `Queue::submit` 校验失败并 panic/abort）。
struct DecodedPixels {
    path: PathBuf,
    width: u32,
    height: u32,
    orig_width: u32,
    orig_height: u32,
    rgba: Vec<u8>,
    exif: Option<ExifInfo>,
}

/// 加载结果（GPU 纹理只在 UI 线程创建）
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

/// 在 UI 线程把解码好的像素上传为 egui 纹理
fn upload_decoded(cc: &Context, decoded: DecodedPixels, params: ImageLoadParams) -> Loaded {
    let (color_image, has_alpha) =
        rgba_bytes_to_color_image(decoded.width, decoded.height, decoded.rgba);
    let texture = cc.load_texture(
        "main",
        color_image,
        image_texture_options(params.smooth_upscaling, params.mipmaps),
    );
    Loaded {
        path: decoded.path,
        texture,
        width: decoded.width,
        height: decoded.height,
        orig_width: decoded.orig_width,
        orig_height: decoded.orig_height,
        exif: decoded.exif,
        has_alpha,
    }
}

/// `get_current_texture` 出错（导致本帧 `queue.submit` 被跳过）的次数。
/// 由 `main.rs` 的 `on_surface_error` 回调递增；延迟释放队列据此确认 wgpu 的
/// `pending_writes` 已真正随一次成功的 `queue.submit` 提交，而不是按墙上时间猜测。
pub static SURFACE_ERRORS: AtomicU64 = AtomicU64::new(0);

struct RetiredTexture {
    epoch: u64,
    since: Instant,
    bytes: usize,
    texture: TextureHandle,
}

/// 退役纹理延迟释放队列。
///
/// egui-wgpu 0.29 在 `paint_and_update_textures` 中的顺序是：
/// 1. `textures_delta.set` → `queue.write_texture`（写入 wgpu 的 `pending_writes`）；
/// 2. 录制绘制命令 → `get_current_texture`（若返回 Err 则直接 return，本帧 `queue.submit` 被跳过，
///    而 `pending_writes` 里的纹理写入和 `dst_textures` 引用会一直滞留到下一次 submit）；
/// 3. `textures_delta.free` → `texture.destroy()`（在 `queue.submit` 之前调用）；
/// 4. `queue.submit`（wgpu-core 会校验绘制命令引用的纹理和 `pending_writes.dst_textures`
///    中所有纹理均未被销毁，否则在 release `panic = "abort"` 下直接退出进程）。
///
/// 因此释放 `TextureHandle` 必须同时满足两条规则：
/// - 只在每帧开始、尚未绘制任何内容时 drop 句柄（避免“本帧已画它，又在提交前销毁它”）；
/// - 入队后必须至少再经历若干次**确认无 surface 错误的 `queue.submit`** 才能 drop，
///   确保之前因跳帧滞留在 `pending_writes` 里的上传已先行提交完成。
pub struct TextureRetireQueue {
    items: VecDeque<RetiredTexture>,
    bytes: usize,
    submit_epoch: u64,
    last_surface_errors: u64,
    last_frame: u64,
}

impl Default for TextureRetireQueue {
    fn default() -> Self {
        Self::new()
    }
}

impl TextureRetireQueue {
    /// 至少再经历 2 次无 surface 错误的提交周期后才释放句柄
    const MIN_CLEAN_SUBMITS: u64 = 2;
    const MIN_AGE: Duration = Duration::from_millis(60);
    const MIN_AGE_UNDER_PRESSURE: Duration = Duration::from_millis(40);
    const MAX_BYTES: usize = 512 * 1024 * 1024;

    pub fn new() -> Self {
        Self {
            items: VecDeque::new(),
            bytes: 0,
            submit_epoch: 0,
            last_surface_errors: SURFACE_ERRORS.load(Ordering::Relaxed),
            last_frame: 0,
        }
    }

    /// 在每帧 `App::update` 的最开始调用（同一帧重复调用是幂等的）。
    /// 只有这里会真正 drop 队列中的 `TextureHandle`。
    pub fn begin_frame(&mut self, frame_seq: u64) {
        if self.last_frame == frame_seq {
            return;
        }
        self.last_frame = frame_seq;

        let errors = SURFACE_ERRORS.load(Ordering::Relaxed);
        if errors == self.last_surface_errors {
            // 自上次帧首以来没有发生 surface 错误，上一帧的 queue.submit 已正常执行，
            // 之前积压在 pending_writes 中的纹理写入已随其一起提交。
            self.submit_epoch = self.submit_epoch.saturating_add(1);
        }
        self.last_surface_errors = errors;

        let now = Instant::now();
        loop {
            let Some(front) = self.items.front() else {
                break;
            };
            let min_age = if self.bytes > Self::MAX_BYTES {
                Self::MIN_AGE_UNDER_PRESSURE
            } else {
                Self::MIN_AGE
            };
            let ready = self.submit_epoch >= front.epoch.saturating_add(Self::MIN_CLEAN_SUBMITS)
                && now.duration_since(front.since) >= min_age;
            if !ready {
                break;
            }
            let Some(item) = self.items.pop_front() else {
                break;
            };
            self.bytes = self.bytes.saturating_sub(item.bytes);
            drop(item.texture);
        }
    }

    /// 将淘汰/替换下来的纹理放入延迟释放队列。只入队，绝不在当前位置 drop 句柄。
    pub fn push(&mut self, texture: TextureHandle) {
        let bytes = texture.byte_size();
        self.bytes = self.bytes.saturating_add(bytes);
        self.items.push_back(RetiredTexture {
            epoch: self.submit_epoch,
            since: Instant::now(),
            bytes,
            texture,
        });
    }
}

/// 加载请求：路径 + egui 上下文（仅用于完成后唤醒重绘）+ 缩放/采样参数
pub struct LoadRequest {
    pub path: PathBuf,
    pub cc: Context,
    pub params: ImageLoadParams,
    /// 用于取消正在进行的旧 RAW 解码
    pub cancel: crate::raw::CancelToken,
}

enum LoadEvent {
    Done(DecodedPixels),
    Err(PathBuf, String),
}

/// 后台图片解码器：串行解码像素，纹理在 `poll`（UI 线程）中创建
pub struct ImageLoader {
    tx: Sender<LoadRequest>,
    rx: Receiver<LoadEvent>,
    /// 期望的最新路径与参数（丢弃过期结果用）
    wanted: Option<(PathBuf, ImageLoadParams)>,
    /// 最近一次请求是否失败
    last_failed: bool,
    /// 正在执行/排队的最近一次请求的取消令牌；新请求到达时取消它
    current_cancel: Option<crate::raw::CancelToken>,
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
                // 解码器遇到畸形文件可能 panic：拦截为加载失败，避免后台线程静默退出导致一直转圈
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    decode_image(
                        &req.path,
                        req.params.scale_filter,
                        req.params.raw,
                        Some(&req.cancel),
                    )
                }))
                .unwrap_or_else(|_| Err("图片解码器内部异常".to_string()));
                // 过期/被取消的请求不再回传结果或错误（避免旧错误误判为最新请求失败）
                if req.cancel.is_cancelled() {
                    next = req_rx.recv();
                    continue;
                }
                let event = match result {
                    Ok(decoded) => LoadEvent::Done(decoded),
                    Err(e) => LoadEvent::Err(req.path, e),
                };
                if ev_tx.send(event).is_err() {
                    break;
                }
                // 解码完成后唤醒 UI 线程立即取走结果
                req.cc.request_repaint();
                next = req_rx.recv();
            }
        });
        Self {
            tx: req_tx,
            rx: ev_rx,
            wanted: None,
            last_failed: false,
            current_cancel: None,
        }
    }

    /// 请求加载某路径（会取消并丢弃之前的未完成请求）
    pub fn request(&mut self, path: PathBuf, cc: Context, params: ImageLoadParams) {
        if let Some(prev) = self.current_cancel.take() {
            prev.cancel();
        }
        let cancel = crate::raw::CancelToken::new();
        let req = LoadRequest {
            path: path.clone(),
            cc,
            params,
            cancel: cancel.clone(),
        };
        let _ = self.tx.send(req);
        self.current_cancel = Some(cancel);
        self.wanted = Some((path, params));
        self.last_failed = false;
    }

    /// 最近一次请求是否失败
    pub fn failed(&self) -> bool {
        self.last_failed
    }

    /// 当前正在加载/最近请求的路径
    pub fn wanted(&self) -> Option<&Path> {
        self.wanted.as_ref().map(|(p, _)| p.as_path())
    }

    /// 在 UI 线程轮询结果；仅当结果路径与最新请求一致时创建纹理并返回，过期像素直接丢弃
    pub fn poll(&mut self, cc: &Context) -> Option<Loaded> {
        while let Ok(event) = self.rx.try_recv() {
            match event {
                LoadEvent::Done(decoded) => {
                    let matches = self
                        .wanted
                        .as_ref()
                        .is_some_and(|(w, _)| w.as_path() == decoded.path.as_path());
                    if matches {
                        let params = self.wanted.as_ref().map(|(_, p)| *p).unwrap_or_default();
                        return Some(upload_decoded(cc, decoded, params));
                    }
                }
                LoadEvent::Err(path, msg) => {
                    if self.wanted.as_ref().is_some_and(|(w, _)| w == &path) {
                        eprintln!("加载失败 {}: {msg}", path.display());
                        self.last_failed = true;
                        return None;
                    }
                }
            }
        }
        None
    }
}

/// 悬停预加载的全屏图缓存：最多保留几张（按像素字节数与条目数双重限制），
/// 避免鼠标扫过图片墙时把大量全屏纹理常驻内存。
const PREFETCH_CACHE_MAX_ENTRIES: usize = 3;
const PREFETCH_CACHE_MAX_BYTES: usize = 256 * 1024 * 1024;

enum PrefetchEvent {
    Done {
        generation: u64,
        params: ImageLoadParams,
        decoded: DecodedPixels,
    },
    Err {
        generation: u64,
        path: PathBuf,
    },
}

struct PrefetchRequest {
    path: PathBuf,
    cc: Context,
    params: ImageLoadParams,
    generation: u64,
}

struct PrefetchEntry {
    loaded: Loaded,
    params: ImageLoadParams,
    bytes: usize,
}

/// 悬停预加载器：鼠标进入图片卡片时在后台解码全屏像素，
/// UI 线程 `poll` 时再上传为有界 LRU 纹理缓存；双击打开时可直接取走，无需等待解码。
pub struct ImagePrefetcher {
    tx: Sender<PrefetchRequest>,
    rx: Receiver<PrefetchEvent>,
    /// 清空/失效时递增；旧代的后台结果直接丢弃
    generation: Arc<AtomicU64>,
    /// LRU 顺序（最近使用的在尾部）
    order: VecDeque<PathBuf>,
    cache: HashMap<PathBuf, PrefetchEntry>,
    cache_bytes: usize,
    failed: HashSet<PathBuf>,
    /// 从缓存淘汰/清空的纹理延迟释放，避免与未提交完成的 GPU 写入冲突
    retired: TextureRetireQueue,
}

impl ImagePrefetcher {
    pub fn new() -> Self {
        let (tx, req_rx): (Sender<PrefetchRequest>, Receiver<PrefetchRequest>) = mpsc::channel();
        let (ev_tx, rx): (Sender<PrefetchEvent>, Receiver<PrefetchEvent>) = mpsc::channel();
        let generation = Arc::new(AtomicU64::new(0));
        let worker_generation = Arc::clone(&generation);
        thread::spawn(move || {
            let mut next = req_rx.recv();
            while let Ok(mut req) = next {
                // 鼠标快速扫过卡片时只保留最新请求，跳过已经离开的图片
                while let Ok(newer) = req_rx.try_recv() {
                    req = newer;
                }
                if req.generation != worker_generation.load(Ordering::Relaxed) {
                    next = req_rx.recv();
                    continue;
                }
                let cc = req.cc.clone();
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    decode_image(&req.path, req.params.scale_filter, req.params.raw, None)
                }));
                // 解码期间若缓存被清空（切换目录/文件被修改），直接丢弃过期像素（不创建纹理）
                if req.generation != worker_generation.load(Ordering::Relaxed) {
                    next = req_rx.recv();
                    continue;
                }
                let event = match result {
                    Ok(Ok(decoded)) => PrefetchEvent::Done {
                        generation: req.generation,
                        params: req.params,
                        decoded,
                    },
                    _ => PrefetchEvent::Err {
                        generation: req.generation,
                        path: req.path,
                    },
                };
                if ev_tx.send(event).is_err() {
                    break;
                }
                // 后台线程完成后唤醒 UI，让下一帧取走预加载结果
                cc.request_repaint();
                next = req_rx.recv();
            }
        });
        Self {
            tx,
            rx,
            generation,
            order: VecDeque::new(),
            cache: HashMap::new(),
            cache_bytes: 0,
            failed: HashSet::new(),
            retired: TextureRetireQueue::new(),
        }
    }

    /// 请求预加载某路径（当前参数下已缓存/已失败则跳过）
    pub fn request(&self, path: PathBuf, cc: Context, params: ImageLoadParams) {
        if self.contains(&path, params) {
            return;
        }
        let _ = self.tx.send(PrefetchRequest {
            path,
            cc,
            params,
            generation: self.generation.load(Ordering::Relaxed),
        });
    }

    /// 当前参数下是否已有可用的预加载结果（或已确认失败）
    pub fn contains(&self, path: &Path, params: ImageLoadParams) -> bool {
        self.cache
            .get(path)
            .is_some_and(|entry| entry.params == params)
            || self.failed.contains(path)
    }

    /// 取走匹配当前参数的预加载结果（并移出缓存，交给主视图使用）
    pub fn take(&mut self, path: &Path, params: ImageLoadParams) -> Option<Loaded> {
        let matches = self
            .cache
            .get(path)
            .is_some_and(|entry| entry.params == params);
        if !matches {
            return None;
        }
        let entry = self.remove_entry(path)?;
        Some(entry.loaded)
    }

    /// 在帧首统一释放延迟队列中的预加载纹理（句柄 drop 只在绘制前发生）
    pub fn flush_retired(&mut self, frame_seq: u64) {
        self.retired.begin_frame(frame_seq);
    }

    /// 轮询后台预加载结果，在 UI 线程为仍有效的结果创建纹理并写入 LRU 缓存。
    /// 必须先完成旧条目淘汰、再上传新纹理，避免“本帧刚 load_texture 又在本帧被淘汰”导致 set/free 同帧。
    pub fn poll(&mut self, cc: &Context, params: ImageLoadParams, current_loaded: Option<&Path>) {
        let mut incoming: Vec<(DecodedPixels, ImageLoadParams)> = Vec::new();
        while let Ok(event) = self.rx.try_recv() {
            match event {
                PrefetchEvent::Done {
                    generation,
                    params: event_params,
                    decoded,
                } => {
                    if generation != self.generation.load(Ordering::Relaxed)
                        || event_params != params
                        || current_loaded == Some(decoded.path.as_path())
                        || self.contains(&decoded.path, event_params)
                    {
                        continue;
                    }
                    // 同一路径只保留最新的一份解码结果
                    incoming.retain(|(d, _)| d.path != decoded.path);
                    incoming.push((decoded, event_params));
                }
                PrefetchEvent::Err { generation, path } => {
                    if generation == self.generation.load(Ordering::Relaxed) {
                        self.failed.insert(path);
                    }
                }
            }
        }

        if incoming.len() > PREFETCH_CACHE_MAX_ENTRIES {
            let excess = incoming.len() - PREFETCH_CACHE_MAX_ENTRIES;
            incoming.drain(0..excess);
        }
        if incoming.is_empty() {
            return;
        }

        let incoming_bytes: usize = incoming
            .iter()
            .map(|(d, _)| d.width as usize * d.height as usize * 4)
            .sum();
        // 预先为即将插入的条目腾出空间（只淘汰缓存里的旧条目，并延迟释放其纹理）
        while self.cache.len() + incoming.len() > PREFETCH_CACHE_MAX_ENTRIES
            || (self.cache_bytes + incoming_bytes > PREFETCH_CACHE_MAX_BYTES
                && !self.cache.is_empty())
        {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            if let Some(entry) = self.cache.remove(&oldest) {
                self.cache_bytes = self.cache_bytes.saturating_sub(entry.bytes);
                self.retired.push(entry.loaded.texture);
            }
        }

        // 现在才把确定会入缓存的结果创建为 GPU 纹理（同一 poll 内不会再淘汰它们）
        for (decoded, event_params) in incoming {
            let width = decoded.width;
            let height = decoded.height;
            let bytes = width as usize * height as usize * 4;
            let loaded = upload_decoded(cc, decoded, event_params);
            self.cache_bytes += bytes;
            self.order.push_back(loaded.path.clone());
            self.cache.insert(
                loaded.path.clone(),
                PrefetchEntry {
                    loaded,
                    params: event_params,
                    bytes,
                },
            );
        }
    }

    fn remove_entry(&mut self, path: &Path) -> Option<PrefetchEntry> {
        let entry = self.cache.remove(path)?;
        self.order.retain(|p| p != path);
        self.cache_bytes = self.cache_bytes.saturating_sub(entry.bytes);
        Some(entry)
    }

    fn drain_cache_to_retired(&mut self) {
        let old_entries: Vec<PrefetchEntry> = self.cache.drain().map(|(_, e)| e).collect();
        self.order.clear();
        self.cache_bytes = 0;
        for entry in old_entries {
            self.retired.push(entry.loaded.texture);
        }
    }

    /// 清空缓存并让进行中的旧预加载结果失效（退役句柄由帧首统一释放）
    pub fn clear(&mut self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
        self.drain_cache_to_retired();
        self.failed.clear();
    }

    /// 路径对应的文件发生变化后调用：整体清空，避免旧图/旧参数被复用
    pub fn invalidate(&mut self, _path: &Path) {
        self.clear();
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

/// 后台读取图片 + EXIF，应用方向修正，返回 RGBA 原始像素（不创建纹理）
fn decode_image(
    path: &Path,
    scale_filter: ScaleFilter,
    raw: crate::raw::RawDecodeParams,
    cancel: Option<&crate::raw::CancelToken>,
) -> Result<DecodedPixels, String> {
    // 1. 先尝试提取 EXIF（失败不影响显示）
    let exif = extract_exif(path);

    // 2. 方向（EXIF Orientation，默认 1；RAW 由 LibRaw 自行处理方向）
    let orient: u32 = exif
        .as_ref()
        .and_then(|info| info.entries.iter().find(|(k, _)| k == "Orientation"))
        .and_then(|(_, v)| v.parse().ok())
        .unwrap_or(1);

    // 3. 低内存解码（JPEG 走缩放解码，超大图按显示上限与设置的滤波器缩放，RAW 走 LibRaw）
    let (w, h, ow, oh, pixels) =
        crate::decode::decode_for_display_cancellable(path, orient, scale_filter, cancel, raw)?;

    Ok(DecodedPixels {
        path: path.to_path_buf(),
        width: w,
        height: h,
        orig_width: ow,
        orig_height: oh,
        rgba: pixels,
        exif,
    })
}

/// 提取 EXIF 关键信息
fn extract_exif(path: &Path) -> Option<ExifInfo> {
    let entries = exif_entries_from_container(path).or_else(|| {
        // CR3/部分 RAF 等容器 kamadak-exif 无法读取时，回退到 LibRaw 元数据
        crate::raw::is_raw_path(path)
            .then(|| crate::raw::raw_exif_entries(path))
            .flatten()
    })?;
    if entries.is_empty() {
        None
    } else {
        Some(ExifInfo { entries })
    }
}

fn exif_entries_from_container(path: &Path) -> Option<Vec<(String, String)>> {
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
    Some(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefetcher_caches_and_takes_result() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("test_images/test_1.png");
        let ctx = Context::default();
        let params = ImageLoadParams::default();
        let mut prefetcher = ImagePrefetcher::new();
        prefetcher.request(path.clone(), ctx.clone(), params);
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            prefetcher.poll(&ctx, params, None);
            if let Some(loaded) = prefetcher.take(&path, params) {
                assert_eq!(loaded.path, path);
                assert!(loaded.width > 0 && loaded.height > 0);
                assert!(!prefetcher.contains(&path, params));
                break;
            }
            assert!(Instant::now() < deadline, "prefetch timed out");
            thread::sleep(Duration::from_millis(10));
        }
    }
}
