//! 缩略图生成与缓存（参考 qimgv 的策略）：
//! - 后台线程池并行解码，可见项优先，按滚动方向排序，空闲后预加载视口前后区域
//! - 磁盘缓存（PNG）：缓存键 = 路径 + 目标尺寸的稳定哈希；文件内嵌源文件 mtime/大小，
//!   源文件修改后自动失效重建，未修改时跨启动直接读取，不再重新解码原图
//! - 内存 LRU 纹理缓存控制显存/内存上限

use crate::decode;
use crate::loader::TextureRetireQueue;
use egui::TextureHandle;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::io::{BufReader, BufWriter};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::UNIX_EPOCH;

/// 视口前后预加载区域（逻辑像素，与 qimgv 的 offscreenPreloadArea 同思路）
pub const PRELOAD_MARGIN_PX: f32 = 1500.0;
/// 滚动停止后延迟预加载的时间（秒），避免快速滚动时做无用功
pub const PRELOAD_DELAY_SECS: f64 = 0.15;
/// 单次预加载最多排队的缩略图数量：视口外只需就近预热少量几行，
/// 避免启动或滚动时一次性把大片离屏区域（数百张）全部解码。
pub const PRELOAD_MAX_ITEMS: usize = 48;
/// 每帧最多上传的缩略图纹理数量：把纹理创建与解码结果处理分摊到多帧，
/// 避免启动/滚动时大量结果同时就绪导致一帧长时间阻塞。
const POLL_TEXTURE_BUDGET: usize = 8;

/// 缩略图缓存键：同一张图在不同显示尺寸下使用不同的缩略图档位
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct ThumbKey {
    pub path: PathBuf,
    pub size: u32,
}

/// 一帧内图片墙对缩略图的请求：
/// `visible` 按绘制/滚动方向排好优先级，`preload` 为视口外预加载项
pub struct ThumbWant {
    pub size: u32,
    pub visible: Vec<PathBuf>,
    pub preload: Vec<PathBuf>,
}

/// 后台解码/读取出的缩略图像素
struct ThumbPixels {
    key: ThumbKey,
    /// 生成时源文件的时间戳与大小，用于丢弃已过期（文件刚被修改）的结果
    stamp: (u128, u64),
    width: u32,
    height: u32,
    pixels: Vec<u8>, // RGBA
}

enum ThumbEvent {
    Done(ThumbPixels),
    Err(ThumbKey),
}

/// 把逻辑显示尺寸（乘以 DPI 缩放）映射到离散的缩略图像素档位。
/// 小缩略图用更小的档位（更快、更省内存/磁盘），大图墙在高 DPI 下自动用更大档位保持清晰。
pub fn thumb_pixel_size(display_size: f32, pixels_per_point: f32) -> u32 {
    let need = (display_size * pixels_per_point).ceil().max(1.0) as u32;
    const BUCKETS: [u32; 6] = [128, 192, 256, 384, 512, 768];
    for b in BUCKETS {
        if need <= b {
            return b;
        }
    }
    *BUCKETS.last().unwrap()
}

// ───────────────────────────── 磁盘缓存 ─────────────────────────────

struct DiskCache {
    dir: Option<PathBuf>,
    enabled: AtomicBool,
}

impl DiskCache {
    fn new(enabled: bool) -> Self {
        let dir = directories::ProjectDirs::from("", "", "SeePic")
            .map(|p| p.cache_dir().join("thumbnails"));
        Self {
            dir,
            enabled: AtomicBool::new(enabled),
        }
    }

    fn enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    fn set_enabled(&self, on: bool) {
        self.enabled.store(on, Ordering::Relaxed);
    }

    fn file_path(&self, key: &ThumbKey) -> Option<PathBuf> {
        let dir = self.dir.as_ref()?;
        Some(dir.join(format!("{}.png", thumb_id(key))))
    }
}

/// 稳定、跨平台的 128 位 FNV-1a 缓存键哈希（作用等同 qimgv 的 MD5）。
fn thumb_id(key: &ThumbKey) -> String {
    let mut h: u128 = 0x6c62272e07bb014262b821756295c58d;
    const PRIME: u128 = 0x0000000001000000000000000000013B;
    let mix = |h: &mut u128, bytes: &[u8]| {
        for b in bytes {
            *h ^= *b as u128;
            *h = h.wrapping_mul(PRIME);
        }
    };
    mix(&mut h, b"seepic-thumb-v1|");
    hash_os_str(&key.path, &mut h, &mix);
    mix(&mut h, b"|");
    mix(&mut h, key.size.to_string().as_bytes());
    format!("{h:032x}")
}

#[cfg(windows)]
fn hash_os_str<F: Fn(&mut u128, &[u8])>(path: &Path, h: &mut u128, mix: &F) {
    use std::os::windows::ffi::OsStrExt;
    for unit in path.as_os_str().encode_wide() {
        mix(h, &unit.to_le_bytes());
    }
}

#[cfg(not(windows))]
fn hash_os_str<F: Fn(&mut u128, &[u8])>(path: &Path, h: &mut u128, mix: &F) {
    mix(h, path.as_os_str().as_encoded_bytes());
}

/// 源文件的 (修改时间毫秒, 文件大小)，用于校验缓存是否过期
fn file_stamp(path: &Path) -> Option<(u128, u64)> {
    let meta = fs::metadata(path).ok()?;
    let mtime = meta
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_millis();
    Some((mtime, meta.len()))
}

fn unique_suffix() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    format!(
        "{}_{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    )
}

fn to_rgba8(data: &[u8], color: png::ColorType, w: u32, h: u32) -> Option<Vec<u8>> {
    let n = (w as usize).checked_mul(h as usize)?;
    match color {
        png::ColorType::Rgba => {
            let need = n.checked_mul(4)?;
            if data.len() < need {
                return None;
            }
            Some(data[..need].to_vec())
        }
        png::ColorType::Rgb => {
            let need = n.checked_mul(3)?;
            if data.len() < need {
                return None;
            }
            let mut out = Vec::with_capacity(n * 4);
            for px in data[..need].chunks_exact(3) {
                out.extend_from_slice(&[px[0], px[1], px[2], 255]);
            }
            Some(out)
        }
        _ => None,
    }
}

/// 读取磁盘缓存的缩略图；仅当内嵌的源文件时间戳与大小都匹配时才采用
fn read_cached_thumb(cache_path: &Path, stamp: (u128, u64)) -> Option<(u32, u32, Vec<u8>)> {
    let file = fs::File::open(cache_path).ok()?;
    let mut decoder = png::Decoder::new(BufReader::new(file));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    {
        let info = reader.info();
        if info.width == 0 || info.height == 0 || info.width > 4096 || info.height > 4096 {
            return None;
        }
        let find = |key: &str| {
            info.uncompressed_latin1_text
                .iter()
                .find(|t| t.keyword == key)
                .map(|t| t.text.as_str())
        };
        let stored_mtime = find("lastModified")?.parse::<u128>().ok()?;
        if stored_mtime != stamp.0 {
            return None;
        }
        if let Some(stored_size) = find("fileSize").and_then(|s| s.parse::<u64>().ok()) {
            if stored_size != stamp.1 {
                return None;
            }
        }
    }
    let mut buf = vec![0u8; reader.output_buffer_size()?];
    let out = reader.next_frame(&mut buf).ok()?;
    let rgba = to_rgba8(&buf[..out.buffer_size()], out.color_type, out.width, out.height)?;
    Some((out.width, out.height, rgba))
}

/// 写入磁盘缓存（先写临时文件再原子替换；不透明缩略图按 RGB 存以减小体积）
fn write_cached_thumb(
    cache_path: &Path,
    w: u32,
    h: u32,
    rgba: &[u8],
    stamp: (u128, u64),
) -> Option<()> {
    let dir = cache_path.parent()?;
    fs::create_dir_all(dir).ok()?;
    let opaque = rgba.chunks_exact(4).all(|p| p[3] == 255);
    let rgb: Vec<u8>;
    let (color, bytes): (png::ColorType, &[u8]) = if opaque {
        rgb = rgba
            .chunks_exact(4)
            .flat_map(|p| [p[0], p[1], p[2]])
            .collect();
        (png::ColorType::Rgb, &rgb)
    } else {
        (png::ColorType::Rgba, rgba)
    };
    let tmp = cache_path.with_extension(format!("tmp_{}", unique_suffix()));
    let res = (|| -> Result<(), Box<dyn std::error::Error>> {
        let file = fs::File::create(&tmp)?;
        let mut enc = png::Encoder::new(BufWriter::new(file), w, h);
        enc.set_color(color);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_compression(png::Compression::Fast);
        enc.add_text_chunk("lastModified".to_string(), stamp.0.to_string())?;
        enc.add_text_chunk("fileSize".to_string(), stamp.1.to_string())?;
        let mut writer = enc.write_header()?;
        writer.write_image_data(bytes)?;
        writer.finish()?;
        Ok(())
    })();
    if res.is_err() {
        let _ = fs::remove_file(&tmp);
        return None;
    }
    if fs::rename(&tmp, cache_path).is_err() {
        // Windows 上目标已存在时 rename 可能失败：删除旧文件后重试
        let _ = fs::remove_file(cache_path);
        if fs::rename(&tmp, cache_path).is_err() {
            let _ = fs::remove_file(&tmp);
            return None;
        }
    }
    Some(())
}

fn load_or_generate(key: &ThumbKey, disk: &DiskCache) -> Option<ThumbPixels> {
    let stamp = file_stamp(&key.path)?;
    let cache_path = if disk.enabled() {
        disk.file_path(key)
    } else {
        None
    };
    if let Some(cp) = &cache_path {
        if let Some((width, height, pixels)) = read_cached_thumb(cp, stamp) {
            return Some(ThumbPixels {
                key: key.clone(),
                stamp,
                width,
                height,
                pixels,
            });
        }
    }
    let (width, height, orig_w, orig_h, pixels) =
        decode::decode_thumbnail_rgba(&key.path, key.size)?;
    // 只有原图大于缩略图时才值得落盘（与 qimgv 相同）
    if let Some(cp) = &cache_path {
        if orig_w > key.size || orig_h > key.size {
            // 解码期间源文件被修改，则不要写入过期缓存
            if file_stamp(&key.path) == Some(stamp) {
                let _ = write_cached_thumb(cp, width, height, &pixels, stamp);
            }
        }
    }
    Some(ThumbPixels {
        key: key.clone(),
        stamp,
        width,
        height,
        pixels,
    })
}

// ───────────────────────────── 后台线程池 ─────────────────────────────

struct PoolState {
    generation: u64,
    queue: VecDeque<ThumbKey>,
    /// 正在处理（或结果尚未被 UI 取走）的键，避免重复入队
    running: HashSet<ThumbKey>,
}

struct Shared {
    state: Mutex<PoolState>,
    cv: Condvar,
}

fn worker_loop(
    shared: Arc<Shared>,
    disk: Arc<DiskCache>,
    tx: Sender<ThumbEvent>,
    generation: u64,
) {
    loop {
        let key = {
            let mut st = match shared.state.lock() {
                Ok(g) => g,
                Err(_) => return,
            };
            loop {
                if st.generation != generation {
                    return;
                }
                if let Some(k) = st.queue.pop_front() {
                    st.running.insert(k.clone());
                    break k;
                }
                st = match shared.cv.wait(st) {
                    Ok(g) => g,
                    Err(_) => return,
                };
            }
        };
        // 解码器遇到损坏文件时可能 panic：兜底为失败结果，避免工作线程退出或键永久卡在 running 中
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            load_or_generate(&key, &disk)
        }));
        let event = match result {
            Ok(Some(pixels)) => ThumbEvent::Done(pixels),
            _ => ThumbEvent::Err(key),
        };
        if tx.send(event).is_err() {
            return;
        }
    }
}

/// 根据各视图请求规划待生成队列：全部可见项优先（保持传入顺序），
/// 其次是受「缓存剩余容量」和 `PRELOAD_MAX_ITEMS` 限制的预加载项；
/// 同时返回本帧所有被需要的键（用于 LRU 淘汰时保护，避免刚加载的可见/预加载项被淘汰后反复重建）。
fn plan_queue(
    wants: &[ThumbWant],
    cache: &HashMap<ThumbKey, TextureHandle>,
    failed: &HashSet<ThumbKey>,
    running: &HashSet<ThumbKey>,
    max_cache: usize,
) -> (VecDeque<ThumbKey>, HashSet<ThumbKey>) {
    let mut pending: VecDeque<ThumbKey> = VecDeque::new();
    let mut wanted: HashSet<ThumbKey> = HashSet::new();

    // 1) 可见项：不限制数量，去重并保持传入优先级
    let mut visible_keys: Vec<ThumbKey> = Vec::new();
    for want in wants {
        for path in &want.visible {
            let key = ThumbKey {
                path: path.clone(),
                size: want.size,
            };
            if wanted.insert(key.clone()) {
                visible_keys.push(key);
            }
        }
    }
    for key in visible_keys {
        if cache.contains_key(&key) || failed.contains(&key) || running.contains(&key) {
            continue;
        }
        pending.push_back(key);
    }

    // 2) 预加载项：为可见项留出缓存空间，并且一次最多预加载固定数量
    let budget_by_cache = max_cache.saturating_sub(wanted.len());
    let preload_budget = budget_by_cache.min(PRELOAD_MAX_ITEMS);
    let mut preload_selected = 0usize;
    'preload: for want in wants {
        for path in &want.preload {
            if preload_selected >= preload_budget {
                break 'preload;
            }
            let key = ThumbKey {
                path: path.clone(),
                size: want.size,
            };
            if failed.contains(&key) || !wanted.insert(key.clone()) {
                continue;
            }
            preload_selected += 1;
            if cache.contains_key(&key) || running.contains(&key) {
                continue;
            }
            pending.push_back(key);
        }
    }
    (pending, wanted)
}

fn spawn_workers(
    shared: &Arc<Shared>,
    disk: &Arc<DiskCache>,
    tx: &Sender<ThumbEvent>,
    generation: u64,
    count: usize,
) {
    for _ in 0..count {
        let shared = Arc::clone(shared);
        let disk = Arc::clone(disk);
        let tx = tx.clone();
        thread::spawn(move || worker_loop(shared, disk, tx, generation));
    }
}

/// 缩略图缓存：后台线程池生成/读取，UI 线程分配纹理，LRU 淘汰控制内存上限
pub struct ThumbCache {
    shared: Arc<Shared>,
    disk: Arc<DiskCache>,
    tx: Sender<ThumbEvent>,
    rx: Receiver<ThumbEvent>,
    cache: HashMap<ThumbKey, TextureHandle>,
    /// LRU 顺序（最近使用在尾部）
    order: VecDeque<ThumbKey>,
    /// 解码失败的键（避免每帧重复尝试）
    failed: HashSet<ThumbKey>,
    /// 本帧需要的键（可见 + 选中的预加载），LRU 淘汰时优先淘汰已不再需要的旧缓存
    wanted: HashSet<ThumbKey>,
    /// 本帧预算用完，仍有已完成的缩略图结果等待下一帧处理
    poll_deferred: bool,
    /// 缓存上限（可在设置中调整）
    max_cache: usize,
    /// 从缓存淘汰/失效/清空的缩略图纹理：延迟到确认多帧成功提交后再 drop，
    /// 避免同帧“刚在图片墙/拖拽预览里画了它，又在 queue.submit 前销毁它”（wgpu 致命校验）。
    retired: TextureRetireQueue,
}

impl ThumbCache {
    pub fn new(max_cache: usize, threads: usize, disk_enabled: bool) -> Self {
        let max_cache = max_cache.max(8);
        let threads = threads.clamp(1, 16);
        let shared = Arc::new(Shared {
            state: Mutex::new(PoolState {
                generation: 1,
                queue: VecDeque::new(),
                running: HashSet::new(),
            }),
            cv: Condvar::new(),
        });
        let disk = Arc::new(DiskCache::new(disk_enabled));
        let (tx, rx) = mpsc::channel();
        spawn_workers(&shared, &disk, &tx, 1, threads);
        Self {
            shared,
            disk,
            tx,
            rx,
            cache: HashMap::new(),
            order: VecDeque::new(),
            failed: HashSet::new(),
            wanted: HashSet::new(),
            poll_deferred: false,
            max_cache,
            retired: TextureRetireQueue::new(),
        }
    }

    /// 在帧首统一释放退役缩略图句柄（只在尚未绘制本帧内容时 drop TextureHandle）
    pub fn flush_retired(&mut self, frame_seq: u64) {
        self.retired.begin_frame(frame_seq);
    }

    /// 调整内存缓存上限（立即按 LRU 淘汰超出部分）
    pub fn set_capacity(&mut self, max_cache: usize) {
        self.max_cache = max_cache.max(8);
        self.evict_if_needed();
    }

    /// 调整后台线程数（立即生效；旧线程处理完手头任务后退出）
    pub fn set_thread_count(&mut self, threads: usize) {
        let threads = threads.clamp(1, 16);
        let generation = match self.shared.state.lock() {
            Ok(mut st) => {
                st.generation += 1;
                st.generation
            }
            Err(_) => return,
        };
        self.shared.cv.notify_all();
        spawn_workers(&self.shared, &self.disk, &self.tx, generation, threads);
    }

    /// 开关磁盘缓存（关闭后不再读写磁盘，已缓存的磁盘文件保留）
    pub fn set_disk_cache(&mut self, enabled: bool) {
        self.disk.set_enabled(enabled);
    }

    /// 更新当前图片墙需要的缩略图。
    /// 先收集所有可见项（按传入顺序即优先级），再收集视口外预加载项；
    /// 用新的优先队列替换尚未开始的任务（等价于 qimgv 的 clearTasks + 重新提交）。
    pub fn set_wanted(&mut self, wants: &[ThumbWant]) {
        let mut st = match self.shared.state.lock() {
            Ok(g) => g,
            Err(_) => return,
        };
        let (desired, wanted) = plan_queue(
            wants,
            &self.cache,
            &self.failed,
            &st.running,
            self.max_cache,
        );
        self.wanted = wanted;
        if st.queue != desired {
            st.queue = desired;
            self.shared.cv.notify_all();
        }
    }

    /// 取消尚未开始的任务（离开图片墙/面板视图时调用，避免后台继续解码不再可见的缩略图）
    pub fn cancel_pending(&mut self) {
        if let Ok(mut st) = self.shared.state.lock() {
            st.queue.clear();
        }
        self.wanted.clear();
    }

    /// UI 线程轮询：分配纹理并入缓存。
    /// 每帧最多处理固定数量的结果，剩余结果留到下一帧，避免一帧内集中创建大量纹理而卡住界面。
    pub fn poll(&mut self, cc: eframe::egui::Context, options: egui::TextureOptions) {
        self.poll_deferred = false;
        let mut processed = 0usize;
        while processed < POLL_TEXTURE_BUDGET {
            let event = match self.rx.try_recv() {
                Ok(e) => e,
                Err(_) => return,
            };
            processed += 1;
            match event {
                ThumbEvent::Done(pixels) => {
                    let key = pixels.key.clone();
                    if let Ok(mut st) = self.shared.state.lock() {
                        st.running.remove(&key);
                    }
                    if self.cache.contains_key(&key) {
                        continue;
                    }
                    // 生成期间源文件被修改：丢弃过期结果，后续请求会按新内容重建
                    if file_stamp(&key.path) != Some(pixels.stamp) {
                        continue;
                    }
                    // 零拷贝：缩略图解码结果全不透明，直接复用像素缓冲转成 ColorImage
                    let (color, _) = crate::loader::rgba_bytes_to_color_image(
                        pixels.width,
                        pixels.height,
                        pixels.pixels,
                    );
                    let tex = cc.load_texture(
                        &format!("thumb_{}_{}", key.size, key.path.display()),
                        color,
                        options,
                    );
                    // 本帧刚上传的纹理标记为 wanted，避免在同一 poll 循环里被 LRU 淘汰
                    // 造成同一帧内 set + free（会触发 wgpu Queue::submit 纹理已销毁错误）
                    self.wanted.insert(key.clone());
                    self.cache.insert(key.clone(), tex);
                    self.order.push_back(key);
                    self.evict_if_needed();
                }
                ThumbEvent::Err(key) => {
                    if let Ok(mut st) = self.shared.state.lock() {
                        st.running.remove(&key);
                    }
                    self.failed.insert(key);
                }
            }
        }
        // 达到本帧处理上限：后台可能还有结果等待，下一帧继续轮询
        self.poll_deferred = true;
    }

    fn evict_if_needed(&mut self) {
        while self.cache.len() > self.max_cache {
            // 优先淘汰当前不再需要的旧纹理。
            // 如果当前视口本身就超过缓存上限，不要强制淘汰仍在显示的纹理；
            // 否则下一帧会立刻重新排队生成它，密集的小缩略图会在图片与“…”之间闪烁。
            let Some(idx) = self.order.iter().position(|k| !self.wanted.contains(k)) else {
                break;
            };
            let Some(old) = self.order.remove(idx) else {
                break;
            };
            if let Some(tex) = self.cache.remove(&old) {
                self.retired.push(tex);
            }
        }
    }

    /// 取纹理并把该路径标记为最近使用
    pub fn get_mut(&mut self, path: &Path, size: u32) -> Option<&TextureHandle> {
        let key = ThumbKey {
            path: path.to_path_buf(),
            size,
        };
        if !self.cache.contains_key(&key) {
            return None;
        }
        if let Some(pos) = self.order.iter().position(|k| k == &key) {
            if let Some(k) = self.order.remove(pos) {
                self.order.push_back(k);
            }
        }
        self.cache.get(&key)
    }

    /// 非阻塞读取指定路径已缓存的最大尺寸缩略图（用于进入全屏时解码期间的占位显示）。
    /// 返回克隆的 TextureHandle（引用计数保护，不会被 LRU 淘汰释放），不触发后台生成。
    pub fn peek_any(&mut self, path: &Path) -> Option<TextureHandle> {
        let best_key = self
            .cache
            .keys()
            .filter(|k| &k.path == path)
            .max_by_key(|k| k.size)
            .cloned()?;
        if let Some(pos) = self.order.iter().position(|k| k == &best_key) {
            if let Some(k) = self.order.remove(pos) {
                self.order.push_back(k);
            }
        }
        self.cache.get(&best_key).cloned()
    }

    /// 使某张图片的所有尺寸缩略图失效（图片被编辑/替换后调用）。
    /// 已在后台处理中的旧任务结果会因文件时间戳不匹配而在 poll 中被丢弃。
    pub fn invalidate(&mut self, path: &Path) {
        let keys: Vec<ThumbKey> = self
            .cache
            .keys()
            .filter(|k| k.path == path)
            .cloned()
            .collect();
        for key in keys {
            if let Some(tex) = self.cache.remove(&key) {
                self.retired.push(tex);
            }
        }
        self.order.retain(|k| k.path != path);
        self.failed.retain(|k| k.path != path);
        if let Ok(mut st) = self.shared.state.lock() {
            st.queue.retain(|k| k.path != path);
        }
    }

    /// 清空失败记录（切换目录后允许重新尝试之前失败的文件）
    pub fn clear_failed(&mut self) {
        self.failed.clear();
    }

    /// 是否还有缩略图在后台生成中或待 UI 处理（用于持续请求重绘）
    pub fn has_inflight(&self) -> bool {
        if self.poll_deferred {
            return true;
        }
        match self.shared.state.lock() {
            Ok(st) => !st.queue.is_empty() || !st.running.is_empty(),
            Err(_) => false,
        }
    }

    /// 清空已缓存的纹理（纹理采样选项变化时调用，后台任务继续使用新选项入缓存）
    pub fn clear(&mut self) {
        for (_, tex) in self.cache.drain() {
            self.retired.push(tex);
        }
        self.order.clear();
    }
}

impl Drop for ThumbCache {
    fn drop(&mut self) {
        if let Ok(mut st) = self.shared.state.lock() {
            st.generation += 1;
            st.queue.clear();
        }
        self.shared.cv.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!("seepic_thumb_{tag}_{}.png", unique_suffix()))
    }

    #[test]
    fn thumb_id_is_stable_and_size_sensitive() {
        let a = ThumbKey {
            path: PathBuf::from("C:/pics/a.jpg"),
            size: 256,
        };
        let b = ThumbKey {
            path: PathBuf::from("C:/pics/a.jpg"),
            size: 384,
        };
        let c = ThumbKey {
            path: PathBuf::from("C:/pics/b.jpg"),
            size: 256,
        };
        assert_eq!(thumb_id(&a), thumb_id(&a.clone()));
        assert_ne!(thumb_id(&a), thumb_id(&b));
        assert_ne!(thumb_id(&a), thumb_id(&c));
        assert_eq!(thumb_id(&a).len(), 32);
    }

    #[test]
    fn pixel_buckets_scale_with_display_and_dpi() {
        assert_eq!(thumb_pixel_size(120.0, 1.0), 128);
        assert_eq!(thumb_pixel_size(180.0, 1.0), 192);
        assert_eq!(thumb_pixel_size(180.0, 2.0), 384);
        assert_eq!(thumb_pixel_size(320.0, 2.0), 768);
        assert_eq!(thumb_pixel_size(2000.0, 1.0), 768);
    }

    #[test]
    fn cached_thumb_round_trips_and_validates_stamp() {
        let p = temp_path("roundtrip");
        let w = 2;
        let h = 2;
        let rgba = vec![
            255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
        ];
        let stamp = (123456789u128, 4321u64);
        write_cached_thumb(&p, w, h, &rgba, stamp).expect("write");
        let (rw, rh, out) = read_cached_thumb(&p, stamp).expect("read");
        assert_eq!((rw, rh), (w, h));
        assert_eq!(out, rgba);
        // 源文件修改时间变化 → 缓存失效
        assert!(read_cached_thumb(&p, (123456790u128, 4321u64)).is_none());
        // 源文件大小变化 → 缓存失效
        assert!(read_cached_thumb(&p, (123456789u128, 9999u64)).is_none());
        let _ = fs::remove_file(&p);
    }

    #[test]
    fn disk_cache_round_trips_real_thumbnail() {
        let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("test_images/test_1.png");
        if !src.is_file() {
            return;
        }
        let key = ThumbKey {
            path: src,
            size: 128,
        };
        let dir = std::env::temp_dir().join(format!("seepic_thumb_cache_{}", unique_suffix()));
        let disk = DiskCache {
            dir: Some(dir.clone()),
            enabled: AtomicBool::new(true),
        };
        let first = load_or_generate(&key, &disk).expect("generate");
        let cache_path = disk.file_path(&key).expect("cache path");
        assert!(cache_path.is_file(), "cache file should be written");
        let stamp = file_stamp(&key.path).expect("stamp");
        let (w, h, px) = read_cached_thumb(&cache_path, stamp).expect("read cache");
        assert_eq!((w, h), (first.width, first.height));
        assert_eq!(px, first.pixels);
        // 关闭磁盘缓存时不会命中旧文件（仍能正常生成）
        disk.set_enabled(false);
        let second = load_or_generate(&key, &disk).expect("generate without disk");
        assert_eq!((second.width, second.height), (first.width, first.height));
        let _ = fs::remove_dir_all(&dir);
    }

    fn plan_keys(wants: &[ThumbWant]) -> Vec<(String, u32)> {
        plan_queue(
            wants,
            &HashMap::new(),
            &HashSet::new(),
            &HashSet::new(),
            240,
        )
        .0
        .iter()
        .map(|k| (k.path.display().to_string(), k.size))
        .collect()
    }

    #[test]
    fn set_wanted_prioritizes_visible_then_preload_and_dedupes() {
        let keys = plan_keys(&[ThumbWant {
            size: 128,
            visible: vec![PathBuf::from("v1.png"), PathBuf::from("v2.png")],
            preload: vec![PathBuf::from("p1.png"), PathBuf::from("v1.png")],
        }]);
        assert_eq!(
            keys,
            vec![
                ("v1.png".to_string(), 128),
                ("v2.png".to_string(), 128),
                ("p1.png".to_string(), 128),
            ]
        );
        // 两个视图同时请求：先收集全部可见项，再收集预加载项
        let keys = plan_keys(&[
            ThumbWant {
                size: 128,
                visible: vec![PathBuf::from("a.png")],
                preload: vec![PathBuf::from("a_pre.png")],
            },
            ThumbWant {
                size: 256,
                visible: vec![PathBuf::from("b.png")],
                preload: vec![PathBuf::from("b_pre.png")],
            },
        ]);
        assert_eq!(
            keys,
            vec![
                ("a.png".to_string(), 128),
                ("b.png".to_string(), 256),
                ("a_pre.png".to_string(), 128),
                ("b_pre.png".to_string(), 256),
            ]
        );
    }

    #[test]
    fn plan_queue_skips_failed_and_running_keys() {
        let failed: HashSet<ThumbKey> = [ThumbKey {
            path: PathBuf::from("bad.png"),
            size: 128,
        }]
        .into_iter()
        .collect();
        let running: HashSet<ThumbKey> = [ThumbKey {
            path: PathBuf::from("busy.png"),
            size: 128,
        }]
        .into_iter()
        .collect();
        let wants = [ThumbWant {
            size: 128,
            visible: vec![
                PathBuf::from("bad.png"),
                PathBuf::from("busy.png"),
                PathBuf::from("ok.png"),
            ],
            preload: vec![],
        }];
        let (keys, _wanted) =
            plan_queue(&wants, &HashMap::new(), &failed, &running, 240);
        let keys: Vec<String> = keys
            .iter()
            .map(|k| k.path.display().to_string())
            .collect();
        assert_eq!(keys, vec!["ok.png".to_string()]);
    }

    #[test]
    fn plan_queue_caps_preloads_to_cache_budget_and_item_limit() {
        // 缓存很小时：预加载只能占用除可见项外的剩余容量，避免加载后立刻被淘汰而反复重建
        let wants = [ThumbWant {
            size: 128,
            visible: vec![PathBuf::from("v1.png"), PathBuf::from("v2.png")],
            preload: (0..80).map(|i| PathBuf::from(format!("p{i}.png"))).collect(),
        }];
        let (pending, wanted) =
            plan_queue(&wants, &HashMap::new(), &HashSet::new(), &HashSet::new(), 10);
        assert_eq!(wanted.len(), 10);
        assert_eq!(pending.len(), 10);

        // 缓存充足时：预加载数量仍受 PRELOAD_MAX_ITEMS 限制
        let (pending, wanted) =
            plan_queue(&wants, &HashMap::new(), &HashSet::new(), &HashSet::new(), 240);
        assert_eq!(wanted.len(), 2 + PRELOAD_MAX_ITEMS);
        assert_eq!(pending.len(), 2 + PRELOAD_MAX_ITEMS);
    }

    #[test]
    fn worker_thread_generates_thumbnail_and_persists_cache() {
        let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("test_images/test_2.png");
        if !src.is_file() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("seepic_thumb_pool_{}", unique_suffix()));
        let cache = Arc::new(DiskCache {
            dir: Some(dir.clone()),
            enabled: AtomicBool::new(true),
        });
        let key = ThumbKey {
            path: src,
            size: 128,
        };
        let stamp = file_stamp(&key.path).expect("stamp");
        let cache_path = cache.file_path(&key).expect("cache path");
        let (tx, rx) = mpsc::channel();
        let shared = Arc::new(Shared {
            state: Mutex::new(PoolState {
                generation: 1,
                queue: VecDeque::from([key.clone()]),
                running: HashSet::new(),
            }),
            cv: Condvar::new(),
        });
        spawn_workers(&shared, &cache, &tx, 1, 2);
        match rx.recv_timeout(std::time::Duration::from_secs(10)).expect("event") {
            ThumbEvent::Done(pixels) => {
                assert!(pixels.width <= 128 && pixels.height <= 128);
                assert_eq!(pixels.pixels.len(), (pixels.width * pixels.height * 4) as usize);
            }
            ThumbEvent::Err(_) => panic!("thumbnail generation failed"),
        }
        assert!(cache_path.is_file(), "worker should write disk cache");
        assert!(read_cached_thumb(&cache_path, stamp).is_some());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn cached_thumb_preserves_alpha() {
        let p = temp_path("alpha");
        let rgba = vec![10, 20, 30, 128, 40, 50, 60, 255];
        let stamp = (1u128, 2u64);
        write_cached_thumb(&p, 2, 1, &rgba, stamp).expect("write");
        let (w, h, out) = read_cached_thumb(&p, stamp).expect("read");
        assert_eq!((w, h), (2, 1));
        assert_eq!(out, rgba);
        let _ = fs::remove_file(&p);
    }
}
