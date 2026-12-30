use crate::config::{
    FolderOrder, GroupBy, SortDirection, SortField, SortMode, SortSettings,
};
use std::cmp::Ordering;
use std::collections::HashMap;
use std::fs;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use std::sync::{Arc, atomic::{AtomicU64, Ordering as AtomicOrdering}, mpsc};

#[derive(Debug)]
struct ScanRequest {
    generation: u64,
    dir: PathBuf,
    settings: SortSettings,
}

#[derive(Debug)]
struct GalleryWorker {
    tx: mpsc::Sender<ScanRequest>,
    rx: mpsc::Receiver<(u64, Gallery)>,
    generation: Arc<AtomicU64>,
    pending: bool,
    applied_settings: SortSettings,
}

impl Drop for GalleryWorker {
    fn drop(&mut self) {
        self.generation.fetch_add(1, AtomicOrdering::Relaxed);
    }
}

/// 支持的图片扩展名（小写，不含点；与 Path::extension() 返回值一致），含常见相机 RAW 格式。
/// RAW 扩展名须与 `raw::RAW_EXTS` 保持一致（有测试校验）。
pub const IMAGE_EXTS: &[&str] = &[
    "jpg", "jpeg", "jpe", "jfif", "png", "apng", "gif", "bmp", "dib", "webp", "tif", "tiff", "ico",
    "hdr", // 以下为相机 RAW 格式
    "3fr", "arw", "cr2", "cr3", "crw", "dcr", "dng", "erf", "fff", "iiq", "k25", "kdc", "mef", "mos",
    "mrw", "nef", "nrw", "orf", "pef", "raf", "rw2", "rwl", "sr2", "srf", "srw", "x3f",
];

const FILE_ATTRIBUTE_READONLY: u32 = 0x1;
const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
const FILE_ATTRIBUTE_SYSTEM: u32 = 0x4;

/// 判断文件是否为支持的图片格式
pub fn is_image_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| {
            let lower = e.to_lowercase();
            IMAGE_EXTS.contains(&lower.as_str())
        })
        .unwrap_or(false)
}

/// 图片类型名（用于“类型”排序与分组）
pub fn image_type_name(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .as_deref()
    {
        Some("jpg" | "jpeg" | "jpe" | "jfif") => "JPEG",
        Some("png" | "apng") => "PNG",
        Some("gif") => "GIF",
        Some("bmp" | "dib") => "BMP",
        Some("webp") => "WEBP",
        Some("tif" | "tiff") => "TIFF",
        Some("ico") => "ICO",
        Some("hdr") => "HDR",
        _ => {
            if let Some(raw_name) = crate::raw::raw_type_name(path) {
                raw_name
            } else {
                "OTHER"
            }
        }
    }
}

/// 扫描目录中的图片文件，按文件名自然排序
#[cfg(test)]
pub fn scan_dir(dir: &Path) -> Vec<PathBuf> {
    scan_dir_sorted(dir, SortMode::NameAsc)
}

/// 按指定排序模式扫描目录中的图片文件（不分组，文件夹排在前）
#[allow(dead_code)]
pub fn scan_dir_sorted(dir: &Path, mode: SortMode) -> Vec<PathBuf> {
    Gallery::with_settings(
        dir.to_path_buf(),
        SortSettings {
            mode,
            group_by: GroupBy::None,
            folder_order: FolderOrder::First,
        },
    )
    .files
}

/// 文件/文件夹元数据缓存
#[derive(Clone, Debug, Default)]
pub struct FileMeta {
    pub is_dir: bool,
    pub size: u64,
    pub modified: u128,
    pub created: u128,
    pub attributes: u32,
    /// 图片像素尺寸（仅在按尺寸排序/分组时按需读取）
    pub dimensions: Option<(u32, u32)>,
    /// 动画总时长（毫秒；静态图片为 0，仅在按时长排序/分组时按需读取）
    pub duration_ms: Option<u64>,
}

impl FileMeta {
    /// 属性排序等级：普通 < 只读 < 隐藏 < 系统
    fn attribute_rank(&self) -> u8 {
        if self.attributes & FILE_ATTRIBUTE_SYSTEM != 0 {
            3
        } else if self.attributes & FILE_ATTRIBUTE_HIDDEN != 0 {
            2
        } else if self.attributes & FILE_ATTRIBUTE_READONLY != 0 {
            1
        } else {
            0
        }
    }

    fn area(&self) -> u64 {
        self.dimensions
            .map(|(w, h)| w as u64 * h as u64)
            .unwrap_or(0)
    }
}

/// 图片墙中的一项：子文件夹或图片文件
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WallEntry {
    pub path: PathBuf,
    /// 图片在画廊显示顺序中的索引；文件夹为 None
    pub image_index: Option<usize>,
    pub is_dir: bool,
}

struct ScannedDir {
    files: Vec<PathBuf>,
    folders: Vec<PathBuf>,
    meta: HashMap<PathBuf, FileMeta>,
}

fn is_hidden_name(path: &Path) -> bool {
    path.file_name()
        .map(|n| n.to_string_lossy().starts_with('.'))
        .unwrap_or(false)
}

fn metadata_attributes(meta: &fs::Metadata, path: &Path) -> u32 {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        let _ = path;
        meta.file_attributes()
    }
    #[cfg(not(windows))]
    {
        let mut attrs = 0u32;
        if meta.permissions().readonly() {
            attrs |= FILE_ATTRIBUTE_READONLY;
        }
        if is_hidden_name(path) {
            attrs |= FILE_ATTRIBUTE_HIDDEN;
        }
        attrs
    }
}

fn system_time_nanos(t: Option<SystemTime>) -> u128 {
    t.and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

fn meta_for(path: &Path, meta: Option<&fs::Metadata>, is_dir: bool) -> FileMeta {
    let Some(meta) = meta else {
        return FileMeta {
            is_dir,
            ..FileMeta::default()
        };
    };
    let modified = system_time_nanos(meta.modified().ok());
    let created = system_time_nanos(meta.created().ok().or_else(|| meta.modified().ok()));
    FileMeta {
        is_dir,
        size: if is_dir { 0 } else { meta.len() },
        modified,
        created,
        attributes: metadata_attributes(meta, path),
        dimensions: None,
        duration_ms: None,
    }
}

/// 扫描目录中的图片与子文件夹，并缓存基础元数据（不读取图片头）
fn scan_dir_raw(dir: &Path) -> ScannedDir {
    scan_dir_cancellable(dir, &|| false)
}

fn scan_dir_cancellable(dir: &Path, cancelled: &dyn Fn() -> bool) -> ScannedDir {
    let mut scanned = ScannedDir {
        files: Vec::new(),
        folders: Vec::new(),
        meta: HashMap::new(),
    };
    let Ok(entries) = fs::read_dir(dir) else {
        return scanned;
    };
    for entry in entries.filter_map(|e| e.ok()) {
        if cancelled() { break; }
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_dir() {
            if is_hidden_name(&path) {
                continue;
            }
            let meta = entry.metadata().ok();
            scanned
                .meta
                .insert(path.clone(), meta_for(&path, meta.as_ref(), true));
            scanned.folders.push(path);
        } else if file_type.is_file() && is_image_file(&path) {
            let meta = entry.metadata().ok();
            scanned
                .meta
                .insert(path.clone(), meta_for(&path, meta.as_ref(), false));
            scanned.files.push(path);
        }
    }
    scanned
}

/// 判断两个目录项的“身份”是否相同（忽略按需探测的图片尺寸/时长）。
fn same_entry_identity(a: &FileMeta, b: &FileMeta) -> bool {
    a.is_dir == b.is_dir
        && a.size == b.size
        && a.modified == b.modified
        && a.created == b.created
        && a.attributes == b.attributes
}

/// 对比旧元数据与新扫描结果，返回新增、修改或删除涉及的路径。
fn changed_paths(
    old: &HashMap<PathBuf, FileMeta>,
    new: &HashMap<PathBuf, FileMeta>,
) -> Vec<PathBuf> {
    let mut changed = Vec::new();
    for (path, new_meta) in new {
        match old.get(path) {
            Some(old_meta) if same_entry_identity(old_meta, new_meta) => {}
            _ => changed.push(path.clone()),
        }
    }
    for path in old.keys() {
        if !new.contains_key(path) {
            changed.push(path.clone());
        }
    }
    changed
}

fn extension_lower(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
}

fn now_nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

fn probe_dimensions(path: &Path) -> Option<(u32, u32)> {
    if crate::raw::is_raw_path(path) {
        return crate::raw::probe_dimensions(path);
    }
    let reader = image::ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?;
    reader.into_dimensions().ok()
}

fn sum_frame_delays_cancellable<I>(frames: I, cancelled: &dyn Fn() -> bool) -> u64
where
    I: Iterator<Item = image::ImageResult<image::Frame>>,
{
    // 用微秒累计，避免逐帧取整带来的误差
    let mut total_us: u64 = 0;
    for frame in frames.flatten() {
        if cancelled() { break; }
        let (num, den) = frame.delay().numer_denom_ms();
        if den > 0 {
            total_us = total_us.saturating_add((num as u64).saturating_mul(1_000) / den as u64);
        }
    }
    total_us / 1_000
}

/// 读取动画图片的总时长（毫秒）。静态图片与无法解码的文件返回 0。
fn probe_duration_ms(path: &Path) -> u64 {
    probe_duration_cancellable(path, &|| false)
}

fn probe_duration_cancellable(path: &Path, cancelled: &dyn Fn() -> bool) -> u64 {
    use image::AnimationDecoder;
    let Ok(reader) = image::ImageReader::open(path)
        .and_then(|r| r.with_guessed_format())
    else {
        return 0;
    };
    let Some(format) = reader.format() else {
        return 0;
    };
    let Ok(file) = fs::File::open(path) else {
        return 0;
    };
    match format {
        image::ImageFormat::Gif => {
            let Ok(decoder) = image::codecs::gif::GifDecoder::new(BufReader::new(file)) else {
                return 0;
            };
            sum_frame_delays_cancellable(decoder.into_frames(), cancelled)
        }
        image::ImageFormat::Png => {
            let Ok(decoder) = image::codecs::png::PngDecoder::new(BufReader::new(file)) else {
                return 0;
            };
            if !decoder.is_apng().unwrap_or(false) {
                return 0;
            }
            let Ok(apng) = decoder.apng() else {
                return 0;
            };
            sum_frame_delays_cancellable(apng.into_frames(), cancelled)
        }
        image::ImageFormat::WebP => {
            let Ok(decoder) = image::codecs::webp::WebPDecoder::new(BufReader::new(file)) else {
                return 0;
            };
            sum_frame_delays_cancellable(decoder.into_frames(), cancelled)
        }
        _ => 0,
    }
}

fn attribute_group_key(meta: &FileMeta) -> &'static str {
    match meta.attribute_rank() {
        1 => "attr_readonly",
        2 => "attr_hidden",
        3 => "attr_system",
        _ => "attr_normal",
    }
}

/// 分组排序键与显示键（同一分组内键相同）。排序键越大越“新/大/晚”。
fn group_rank_key(
    path: &Path,
    meta: &FileMeta,
    group: GroupBy,
    now: u128,
) -> (i32, String) {
    match group {
        GroupBy::None => (0, String::new()),
        GroupBy::Name => {
            let name = path
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            let first = name.chars().next().unwrap_or('#');
            if first.is_ascii_digit() {
                (0, "#".to_string())
            } else if first.is_alphabetic() {
                let upper = first
                    .to_uppercase()
                    .next()
                    .unwrap_or(first)
                    .to_string();
                (1, upper)
            } else {
                (0, "#".to_string())
            }
        }
        GroupBy::Modified | GroupBy::Created => {
            let time = if group == GroupBy::Modified {
                meta.modified
            } else {
                meta.created
            };
            if time == 0 {
                return (0, "date_earlier".to_string());
            }
            let age_days = now.saturating_sub(time) / (24 * 60 * 60 * 1_000_000_000u128);
            if age_days == 0 {
                (4, "date_today".to_string())
            } else if age_days == 1 {
                (3, "date_yesterday".to_string())
            } else if age_days < 7 {
                (2, "date_week".to_string())
            } else if age_days < 30 {
                (1, "date_month".to_string())
            } else {
                (0, "date_earlier".to_string())
            }
        }
        GroupBy::Type => {
            if meta.is_dir {
                (0, "folder".to_string())
            } else {
                (0, image_type_name(path).to_ascii_lowercase())
            }
        }
        GroupBy::Size => {
            let size = meta.size;
            if size < 100 * 1024 {
                (0, "size_0".to_string())
            } else if size < 1024 * 1024 {
                (1, "size_1".to_string())
            } else if size < 10 * 1024 * 1024 {
                (2, "size_2".to_string())
            } else if size < 100 * 1024 * 1024 {
                (3, "size_3".to_string())
            } else {
                (4, "size_4".to_string())
            }
        }
        GroupBy::Extension => {
            if meta.is_dir {
                (0, "folder".to_string())
            } else {
                let ext = extension_lower(path);
                if ext.is_empty() {
                    (0, "ext_none".to_string())
                } else {
                    (0, format!(".{ext}"))
                }
            }
        }
        GroupBy::Attributes => (meta.attribute_rank() as i32, attribute_group_key(meta).to_string()),
        GroupBy::Dimensions => {
            if meta.is_dir {
                return (0, "dim_unknown".to_string());
            }
            let area = meta.area();
            if area == 0 {
                (0, "dim_unknown".to_string())
            } else if area <= 1_000_000 {
                (1, "dim_lt1".to_string())
            } else if area <= 4_000_000 {
                (2, "dim_1_4".to_string())
            } else if area <= 16_000_000 {
                (3, "dim_4_16".to_string())
            } else {
                (4, "dim_gt16".to_string())
            }
        }
        GroupBy::Duration => {
            let ms = if meta.is_dir {
                0
            } else {
                meta.duration_ms.unwrap_or(0)
            };
            if ms == 0 {
                (0, "dur_static".to_string())
            } else if ms < 5_000 {
                (1, "dur_lt5".to_string())
            } else if ms < 30_000 {
                (2, "dur_5_30".to_string())
            } else {
                (3, "dur_gt30".to_string())
            }
        }
    }
}

/// 字段比较（包含方向）；不包含分组与文件夹优先
fn compare_field(
    a: &Path,
    b: &Path,
    meta: &HashMap<PathBuf, FileMeta>,
    mode: SortMode,
) -> Ordering {
    let default_meta = FileMeta::default();
    let ma = meta.get(a).unwrap_or(&default_meta);
    let mb = meta.get(b).unwrap_or(&default_meta);
    let ord = match mode.field() {
        SortField::Name => natural_cmp(a, b),
        SortField::Modified => ma.modified.cmp(&mb.modified),
        SortField::Created => ma.created.cmp(&mb.created),
        SortField::Type => {
            let ka = if ma.is_dir {
                "0_folder".to_string()
            } else {
                image_type_name(a).to_ascii_lowercase()
            };
            let kb = if mb.is_dir {
                "0_folder".to_string()
            } else {
                image_type_name(b).to_ascii_lowercase()
            };
            natural_str_cmp(&ka, &kb)
        }
        SortField::Size => ma.size.cmp(&mb.size),
        SortField::Extension => {
            let ea = if ma.is_dir {
                String::new()
            } else {
                extension_lower(a)
            };
            let eb = if mb.is_dir {
                String::new()
            } else {
                extension_lower(b)
            };
            natural_str_cmp(&ea, &eb)
        }
        SortField::Attributes => ma
            .attribute_rank()
            .cmp(&mb.attribute_rank())
            .then_with(|| ma.attributes.cmp(&mb.attributes)),
        SortField::Dimensions => {
            let da = ma.dimensions.unwrap_or((0, 0));
            let db = mb.dimensions.unwrap_or((0, 0));
            (ma.area(), da.0, da.1).cmp(&(mb.area(), db.0, db.1))
        }
        SortField::Duration => ma
            .duration_ms
            .unwrap_or(0)
            .cmp(&mb.duration_ms.unwrap_or(0)),
    };
    let ord = if mode.direction() == SortDirection::Descending {
        ord.reverse()
    } else {
        ord
    };
    // 主键相同时按自然文件名升序，保证顺序稳定
    ord.then_with(|| natural_cmp(a, b))
}

fn compare_group(
    a: &Path,
    b: &Path,
    meta: &HashMap<PathBuf, FileMeta>,
    group: GroupBy,
    direction: SortDirection,
    now: u128,
) -> Ordering {
    let default_meta = FileMeta::default();
    let ma = meta.get(a).unwrap_or(&default_meta);
    let mb = meta.get(b).unwrap_or(&default_meta);
    let (ra, ka) = group_rank_key(a, ma, group, now);
    let (rb, kb) = group_rank_key(b, mb, group, now);
    let ord = ra.cmp(&rb).then_with(|| natural_str_cmp(&ka, &kb));
    if direction == SortDirection::Descending {
        ord.reverse()
    } else {
        ord
    }
}

fn compare_entries(
    a: &Path,
    b: &Path,
    meta: &HashMap<PathBuf, FileMeta>,
    mode: SortMode,
    group: GroupBy,
    folder_order: FolderOrder,
    now: u128,
    apply_folder_order: bool,
) -> Ordering {
    if group != GroupBy::None {
        let ord = compare_group(a, b, meta, group, mode.direction(), now);
        if ord != Ordering::Equal {
            return ord;
        }
    }
    if apply_folder_order {
        let default_meta = FileMeta::default();
        let a_dir = meta.get(a).unwrap_or(&default_meta).is_dir;
        let b_dir = meta.get(b).unwrap_or(&default_meta).is_dir;
        if a_dir != b_dir {
            return match folder_order {
                FolderOrder::First => {
                    if a_dir {
                        Ordering::Less
                    } else {
                        Ordering::Greater
                    }
                }
                FolderOrder::Last => {
                    if a_dir {
                        Ordering::Greater
                    } else {
                        Ordering::Less
                    }
                }
            };
        }
    }
    compare_field(a, b, meta, mode)
}

/// 目录是否包含至少一张支持的图片
pub fn dir_has_images(dir: &Path) -> bool {
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    for e in entries.flatten() {
        let p = e.path();
        if !is_image_file(&p) {
            continue;
        }
        if e.file_type().map(|t| t.is_file()).unwrap_or(false) {
            return true;
        }
    }
    false
}

fn same_dir(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => false,
    }
}

/// 在同级目录中向前/向后查找下一个包含图片的文件夹（不循环）。
/// `delta` 为 +1（下一个）或 -1（上一个）。
pub fn sibling_dir_with_images(current: &Path, delta: i32) -> Option<PathBuf> {
    if delta == 0 {
        return None;
    }
    let parent = current.parent()?;
    let mut dirs: Vec<PathBuf> = fs::read_dir(parent)
        .ok()?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .filter(|p| {
            !p.file_name()
                .map(|n| n.to_string_lossy().starts_with('.'))
                .unwrap_or(false)
        })
        .collect();
    dirs.sort_by(|a, b| natural_cmp(a, b));
    let pos = dirs.iter().position(|d| same_dir(d, current))?;
    let step = if delta > 0 { 1 } else { -1 };
    let mut i = pos as isize + step;
    while i >= 0 && (i as usize) < dirs.len() {
        let candidate = &dirs[i as usize];
        if dir_has_images(candidate) {
            return Some(candidate.clone());
        }
        i += step;
    }
    None
}

/// 自然排序：file2.png < file10.png
fn natural_cmp(a: &Path, b: &Path) -> Ordering {
    let sa = a.file_name().and_then(|s| s.to_str()).unwrap_or("");
    let sb = b.file_name().and_then(|s| s.to_str()).unwrap_or("");
    natural_str_cmp(sa, sb)
}

fn natural_str_cmp(sa: &str, sb: &str) -> Ordering {
    let mut ia = 0usize;
    let mut ib = 0usize;
    loop {
        let (ca, _) = next_chunk(sa, ia);
        let (cb, _) = next_chunk(sb, ib);
        ia += ca.len();
        ib += cb.len();
        let na: Option<u64> = ca.parse().ok();
        let nb: Option<u64> = cb.parse().ok();
        match (na, nb) {
            (Some(x), Some(y)) => match x.cmp(&y) {
                Ordering::Equal => {}
                o => return o,
            },
            _ => match ca.to_lowercase().cmp(&cb.to_lowercase()) {
                Ordering::Equal => {}
                o => return o,
            },
        }
        if ia >= sa.len() || ib >= sb.len() {
            return sa.len().cmp(&sb.len());
        }
    }
}

fn next_chunk(s: &str, from: usize) -> (&str, usize) {
    let bytes = s.as_bytes();
    let start = from;
    let mut i = start;
    let digit = i < bytes.len() && bytes[i].is_ascii_digit();
    while i < bytes.len() && bytes[i].is_ascii_digit() == digit {
        i += 1;
    }
    (&s[start..i], i)
}

/// 画廊：维护当前目录、图片列表、子文件夹、当前索引与排序元数据
#[derive(Debug)]
pub struct Gallery {
    pub dir: PathBuf,
    pub files: Vec<PathBuf>,
    /// 当前目录下的子文件夹（受文件夹排序影响，但不参与图片导航）
    pub folders: Vec<PathBuf>,
    pub index: usize,
    /// 随机播放顺序（打乱的索引序列），None 表示顺序播放
    pub shuffle_order: Option<Vec<usize>>,
    /// 当前排序模式
    pub sort_mode: SortMode,
    /// 当前分组依据
    pub group_by: GroupBy,
    /// 文件夹排在文件前面或后面
    pub folder_order: FolderOrder,
    /// 路径 → 元数据
    meta: HashMap<PathBuf, FileMeta>,
    /// 图片墙显示顺序（文件夹 + 图片，已按分组/文件夹设置排列）
    wall_order: Vec<WallEntry>,
    worker: Option<GalleryWorker>,
}

impl Gallery {
    /// UI 使用的非阻塞画廊；所有磁盘扫描和媒体探测都在专用线程完成。
    pub fn background(dir: PathBuf, settings: SortSettings) -> Self {
        let (tx, requests) = mpsc::channel::<ScanRequest>();
        let (results, rx) = mpsc::channel();
        let generation = Arc::new(AtomicU64::new(0));
        let latest = Arc::clone(&generation);
        std::thread::spawn(move || {
            let mut cached_dir = PathBuf::new();
            let mut cached_meta: HashMap<PathBuf, FileMeta> = HashMap::new();
            while let Ok(mut request) = requests.recv() {
                while let Ok(newer) = requests.try_recv() {
                    request = newer;
                }
                let stale = || latest.load(AtomicOrdering::Relaxed) != request.generation;
                if stale() { continue; }
                let scanned = scan_dir_cancellable(&request.dir, &stale);
                if stale() { continue; }
                let mut gallery = Self::empty(request.dir, request.settings);
                gallery.files = scanned.files;
                gallery.folders = scanned.folders;
                gallery.meta = scanned.meta;
                if gallery.dir == cached_dir {
                    for (path, meta) in &mut gallery.meta {
                        if let Some(old) = cached_meta.get(path).filter(|old| same_entry_identity(old, meta)) {
                            meta.dimensions = old.dimensions;
                            meta.duration_ms = old.duration_ms;
                        }
                    }
                }
                let need_dims = request.settings.mode.field() == SortField::Dimensions
                    || request.settings.group_by == GroupBy::Dimensions;
                let need_duration = request.settings.mode.field() == SortField::Duration
                    || request.settings.group_by == GroupBy::Duration;
                for path in &gallery.files {
                    if stale() { break; }
                    let Some(meta) = gallery.meta.get_mut(path) else { continue; };
                    if need_dims && meta.dimensions.is_none() {
                        meta.dimensions = probe_dimensions(path);
                    }
                    if need_duration && meta.duration_ms.is_none() {
                        meta.duration_ms = Some(probe_duration_cancellable(path, &stale));
                    }
                }
                if stale() { continue; }
                gallery.sort_files_and_folders();
                gallery.rebuild_wall_order();
                cached_dir = gallery.dir.clone();
                cached_meta = gallery.meta.clone();
                if results.send((request.generation, gallery)).is_err() { break; }
            }
        });
        let mut gallery = Self::empty(dir, settings);
        gallery.worker = Some(GalleryWorker { tx, rx, generation, pending: false, applied_settings: settings });
        gallery.rescan();
        gallery
    }

    fn empty(dir: PathBuf, settings: SortSettings) -> Self {
        Self {
            dir, files: Vec::new(), folders: Vec::new(), index: 0,
            shuffle_order: None, sort_mode: settings.mode, group_by: settings.group_by,
            folder_order: settings.folder_order, meta: HashMap::new(), wall_order: Vec::new(),
            worker: None,
        }
    }

    pub fn scanning(&self) -> bool {
        self.worker.as_ref().is_some_and(|worker| worker.pending)
    }

    /// 在 UI 线程原子采用最新快照，并按路径保留用户在扫描期间选中的图片。
    pub fn poll_scan(&mut self) -> Option<Vec<PathBuf>> {
        let worker = self.worker.as_mut()?;
        let mut ready = None;
        while let Ok((generation, gallery)) = worker.rx.try_recv() {
            if generation == worker.generation.load(AtomicOrdering::Relaxed) {
                ready = Some(gallery);
            }
        }
        let mut gallery = ready?;
        worker.pending = false;
        let changed = changed_paths(&self.meta, &gallery.meta);
        let same_order = self.files == gallery.files && self.folders == gallery.folders;
        let same_settings = worker.applied_settings == gallery.current_settings();
        worker.applied_settings = gallery.current_settings();
        if changed.is_empty() && same_order && same_settings { return None; }
        let current = self.current().cloned();
        gallery.index = current.as_ref().and_then(|path| gallery.files.iter().position(|p| p == path))
            .unwrap_or(self.index.min(gallery.files.len().saturating_sub(1)));
        if self.shuffle_order.is_some() {
            gallery.toggle_shuffle();
        }
        gallery.worker = self.worker.take();
        *self = gallery;
        Some(changed)
    }

    pub fn select_path(&mut self, path: &Path) {
        if let Some(index) = self.files.iter().position(|p| p == path) {
            self.index = index;
        }
    }

    #[cfg(test)]
    pub fn new(dir: PathBuf) -> Self {
        Self::with_sort(dir, SortMode::NameAsc)
    }

    #[allow(dead_code)]
    pub fn with_sort(dir: PathBuf, sort_mode: SortMode) -> Self {
        Self::with_settings(
            dir,
            SortSettings {
                mode: sort_mode,
                group_by: GroupBy::None,
                folder_order: FolderOrder::First,
            },
        )
    }

    pub fn with_settings(dir: PathBuf, settings: SortSettings) -> Self {
        let scanned = scan_dir_raw(&dir);
        let mut gallery = Self {
            dir,
            files: scanned.files,
            folders: scanned.folders,
            index: 0,
            shuffle_order: None,
            sort_mode: settings.mode,
            group_by: settings.group_by,
            folder_order: settings.folder_order,
            meta: scanned.meta,
            wall_order: Vec::new(),
            worker: None,
        };
        gallery.ensure_media();
        gallery.sort_files_and_folders();
        gallery.rebuild_wall_order();
        gallery
    }

    fn ensure_media(&mut self) {
        let need_dims = self.sort_mode.field() == SortField::Dimensions
            || self.group_by == GroupBy::Dimensions;
        let need_duration = self.sort_mode.field() == SortField::Duration
            || self.group_by == GroupBy::Duration;
        if !need_dims && !need_duration {
            return;
        }
        for path in &self.files {
            let Some(meta) = self.meta.get_mut(path) else {
                continue;
            };
            if need_dims && meta.dimensions.is_none() {
                meta.dimensions = probe_dimensions(path);
            }
            if need_duration && meta.duration_ms.is_none() {
                meta.duration_ms = Some(probe_duration_ms(path));
            }
        }
    }

    fn sort_files_and_folders(&mut self) {
        let mode = self.sort_mode;
        let group = self.group_by;
        let folder_order = self.folder_order;
        let now = now_nanos();
        let meta = &self.meta;
        self.files.sort_by(|a, b| {
            compare_entries(a, b, meta, mode, group, folder_order, now, false)
        });
        self.folders.sort_by(|a, b| {
            compare_entries(a, b, meta, mode, group, folder_order, now, false)
        });
    }

    /// 当前生效的分组（随机播放时暂停分组，避免同一组被打散成多个标题）
    pub fn active_group_by(&self) -> GroupBy {
        if self.shuffle_order.is_some() {
            GroupBy::None
        } else {
            self.group_by
        }
    }

    pub fn current_settings(&self) -> SortSettings {
        SortSettings {
            mode: self.sort_mode,
            group_by: self.group_by,
            folder_order: self.folder_order,
        }
    }

    /// 更改完整排序设置并保持当前图片（若仍存在）
    pub fn set_sort_settings(&mut self, settings: SortSettings) {
        if self.current_settings() != settings {
            self.sort_mode = settings.mode;
            self.group_by = settings.group_by;
            self.folder_order = settings.folder_order;
            self.rescan();
        }
    }

    /// 更改排序模式并保持当前图片（若仍存在）
    #[allow(dead_code)]
    pub fn set_sort_mode(&mut self, mode: SortMode) {
        let mut settings = self.current_settings();
        settings.mode = mode;
        self.set_sort_settings(settings);
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn wall_items(&self) -> &[WallEntry] {
        &self.wall_order
    }

    /// 某个路径所属的分组键；未分组或随机播放时返回 None
    pub fn group_for(&self, path: &Path) -> Option<String> {
        let group = self.active_group_by();
        if group == GroupBy::None {
            return None;
        }
        let default_meta = FileMeta::default();
        let meta = self.meta.get(path).unwrap_or(&default_meta);
        Some(group_rank_key(path, meta, group, now_nanos()).1)
    }

    /// 当前显示的图片（考虑随机顺序）
    pub fn current(&self) -> Option<&PathBuf> {
        if self.files.is_empty() {
            return None;
        }
        let real = match &self.shuffle_order {
            Some(order) => order.get(self.index).copied().unwrap_or(0),
            None => self.index,
        };
        self.files.get(real)
    }

    /// 获取第 i 张（按显示顺序）
    pub fn at(&self, i: usize) -> Option<&PathBuf> {
        if self.files.is_empty() {
            return None;
        }
        let real = match &self.shuffle_order {
            Some(order) => order.get(i).copied().unwrap_or(0),
            None => i,
        };
        self.files.get(real)
    }

    /// 真实索引（files 中的位置）
    pub fn real_index(&self) -> Option<usize> {
        if self.files.is_empty() {
            return None;
        }
        match &self.shuffle_order {
            Some(order) => order.get(self.index).copied(),
            None => Some(self.index),
        }
    }

    pub fn next(&mut self) {
        if !self.files.is_empty() {
            self.index = (self.index + 1) % self.files.len();
        }
    }

    pub fn prev(&mut self) {
        if !self.files.is_empty() {
            self.index = if self.index == 0 {
                self.files.len() - 1
            } else {
                self.index - 1
            };
        }
    }

    pub fn first(&mut self) {
        self.index = 0;
    }

    pub fn last(&mut self) {
        if !self.files.is_empty() {
            self.index = self.files.len() - 1;
        }
    }

    pub fn goto(&mut self, i: usize) {
        if i < self.files.len() {
            self.index = i;
        }
    }

    pub fn toggle_shuffle(&mut self) {
        if self.shuffle_order.is_none() {
            let n = self.files.len();
            let mut order: Vec<usize> = (0..n).collect();
            // Fisher-Yates 洗牌（自带 xorshift 伪随机，避免引入 rand 依赖）
            let mut seed = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos() as u64)
                .unwrap_or(0x9E3779B97F4A7C15)
                | 1;
            for i in (1..n).rev() {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                let j = (seed % (i as u64 + 1)) as usize;
                order.swap(i, j);
            }
            // 保持当前图片位置
            let cur = self.real_index().unwrap_or(0);
            if let Some(pos) = order.iter().position(|&x| x == cur) {
                order.swap(0, pos);
                self.index = 0;
            }
            self.shuffle_order = Some(order);
        } else {
            self.index = self.real_index().unwrap_or(0);
            self.shuffle_order = None;
        }
        self.rebuild_wall_order();
    }

    /// 从文件列表重建，保持当前文件
    pub fn rescan(&mut self) {
        if let Some(worker) = &mut self.worker {
            let generation = worker.generation.fetch_add(1, AtomicOrdering::Relaxed) + 1;
            worker.pending = worker.tx.send(ScanRequest {
                generation, dir: self.dir.clone(),
                settings: SortSettings { mode: self.sort_mode, group_by: self.group_by, folder_order: self.folder_order },
            }).is_ok();
            return;
        }
        let scanned = scan_dir_raw(&self.dir);
        self.apply_scanned(scanned);
    }

    /// 检查当前目录是否有外部增删改（图片或子文件夹）。
    /// 有变化时重扫并保持当前图片，返回新增/修改/删除涉及的路径；无变化返回 None。
    #[cfg(test)]
    pub fn rescan_if_changed(&mut self) -> Option<Vec<PathBuf>> {
        let scanned = scan_dir_raw(&self.dir);
        let changed = changed_paths(&self.meta, &scanned.meta);
        if changed.is_empty() {
            return None;
        }
        self.apply_scanned(scanned);
        Some(changed)
    }

    fn apply_scanned(&mut self, scanned: ScannedDir) {
        let cur = self.current().cloned();
        let shuffled = self.shuffle_order.take().is_some();
        self.files = scanned.files;
        self.folders = scanned.folders;
        self.meta = scanned.meta;
        self.ensure_media();
        self.sort_files_and_folders();
        if let Some(c) = cur {
            if let Some(pos) = self.files.iter().position(|f| f == &c) {
                self.index = pos;
                if shuffled {
                    self.toggle_shuffle();
                } else {
                    self.rebuild_wall_order();
                }
                return;
            }
        }
        if self.index >= self.files.len() {
            self.index = self.files.len().saturating_sub(1);
        }
        if shuffled {
            self.toggle_shuffle();
        } else {
            self.rebuild_wall_order();
        }
    }

    /// 重建图片墙显示顺序：未分组时按文件夹设置放在图片前/后；
    /// 分组时把子文件夹与图片一起按分组和字段排序。
    fn rebuild_wall_order(&mut self) {
        let mut order: Vec<WallEntry> = Vec::with_capacity(self.files.len() + self.folders.len());
        let mut display_of: HashMap<PathBuf, usize> = HashMap::with_capacity(self.files.len());
        for di in 0..self.files.len() {
            if let Some(path) = self.at(di) {
                display_of.insert(path.clone(), di);
            }
        }

        if self.group_by != GroupBy::None && self.shuffle_order.is_none() {
            let mut all: Vec<PathBuf> = self
                .folders
                .iter()
                .cloned()
                .chain(self.files.iter().cloned())
                .collect();
            let now = now_nanos();
            let mode = self.sort_mode;
            let group = self.group_by;
            let folder_order = self.folder_order;
            let meta = &self.meta;
            all.sort_by(|a, b| {
                compare_entries(a, b, meta, mode, group, folder_order, now, true)
            });
            for path in all {
                let is_dir = self
                    .meta
                    .get(&path)
                    .map(|m| m.is_dir)
                    .unwrap_or(false);
                if is_dir {
                    order.push(WallEntry {
                        path,
                        image_index: None,
                        is_dir: true,
                    });
                } else if let Some(&image_index) = display_of.get(&path) {
                    order.push(WallEntry {
                        path,
                        image_index: Some(image_index),
                        is_dir: false,
                    });
                }
            }
        } else {
            let folder_entries: Vec<WallEntry> = self
                .folders
                .iter()
                .map(|path| WallEntry {
                    path: path.clone(),
                    image_index: None,
                    is_dir: true,
                })
                .collect();
            let image_entries: Vec<WallEntry> = self
                .files
                .iter()
                .enumerate()
                .map(|(real_index, path)| WallEntry {
                    path: path.clone(),
                    image_index: display_of.get(path).copied().or(match &self.shuffle_order {
                        Some(order) => order.iter().position(|&x| x == real_index),
                        None => Some(real_index),
                    }),
                    is_dir: false,
                })
                .collect();
            match self.folder_order {
                FolderOrder::First => {
                    order.extend(folder_entries);
                    order.extend(image_entries);
                }
                FolderOrder::Last => {
                    order.extend(image_entries);
                    order.extend(folder_entries);
                }
            }
        }
        self.wall_order = order;
    }

    /// 移除指定真实索引的文件（删除后调用）
    #[allow(dead_code)]
    pub fn remove_file(&mut self, real: usize) {
        if real < self.files.len() {
            self.files.remove(real);
            if let Some(order) = &mut self.shuffle_order {
                order.retain(|&i| i != real);
                for o in order.iter_mut() {
                    if *o > real {
                        *o -= 1;
                    }
                }
            }
            if self.index >= self.files.len() {
                self.index = self.files.len().saturating_sub(1);
            }
            self.rebuild_wall_order();
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    fn sample_gallery() -> Gallery {
        Gallery {
            dir: PathBuf::new(),
            files: ["a.png", "b.png", "c.png"]
                .iter()
                .map(PathBuf::from)
                .collect(),
            folders: Vec::new(),
            index: 1,
            shuffle_order: Some(vec![2, 0, 1]),
            sort_mode: SortMode::NameAsc,
            group_by: GroupBy::None,
            folder_order: FolderOrder::First,
            meta: HashMap::new(),
            wall_order: Vec::new(),
            worker: None,
        }
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("seepic_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn disabling_shuffle_preserves_current_image() {
        let mut gallery = sample_gallery();
        let current = gallery.current().cloned();
        gallery.toggle_shuffle();
        assert!(gallery.shuffle_order.is_none());
        assert_eq!(gallery.current().cloned(), current);
        assert_eq!(gallery.index, 0);
    }

    #[test]
    fn removing_shuffled_file_keeps_valid_order() {
        let mut gallery = sample_gallery();
        gallery.remove_file(1);
        let mut order = gallery.shuffle_order.clone().unwrap();
        order.sort();
        assert_eq!(order, vec![0, 1]);
        assert_eq!(gallery.current(), Some(&PathBuf::from("a.png")));
    }

    #[test]
    fn rescan_rebuilds_shuffle_after_directory_changes() {
        let dir = temp_dir("rescan");
        for name in ["a.png", "b.png", "c.png"] {
            std::fs::write(dir.join(name), b"x").unwrap();
        }
        let mut gallery = Gallery::new(dir.clone());
        gallery.index = 1;
        gallery.toggle_shuffle();
        let current = gallery.current().cloned();
        std::fs::write(dir.join("d.png"), b"x").unwrap();
        gallery.rescan();
        assert_eq!(gallery.current().cloned(), current);
        let mut order = gallery.shuffle_order.clone().unwrap();
        order.sort();
        assert_eq!(order, vec![0, 1, 2, 3]);
        gallery.toggle_shuffle();
        assert_eq!(gallery.current().cloned(), current);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rescan_if_changed_detects_add_modify_and_remove() {
        let dir = temp_dir("watch");
        std::fs::write(dir.join("a.png"), b"x").unwrap();
        let mut gallery = Gallery::new(dir.clone());
        assert!(gallery.rescan_if_changed().is_none());

        // 新增图片：返回新路径，图片列表更新
        let added = dir.join("b.png");
        std::fs::write(&added, b"x").unwrap();
        let changed = gallery.rescan_if_changed().expect("should detect added file");
        assert_eq!(changed, vec![added.clone()]);
        assert_eq!(names(&gallery.files), vec!["a.png", "b.png"]);

        // 修改文件内容/大小：返回被修改的路径
        std::fs::write(dir.join("a.png"), b"changed-content").unwrap();
        let changed = gallery.rescan_if_changed().expect("should detect modified file");
        assert_eq!(changed, vec![dir.join("a.png")]);

        // 删除当前图片：返回被删除路径，当前索引仍有效
        gallery.index = 1;
        std::fs::remove_file(&added).unwrap();
        let changed = gallery.rescan_if_changed().expect("should detect removed file");
        assert_eq!(changed, vec![added]);
        assert_eq!(names(&gallery.files), vec!["a.png"]);
        assert_eq!(gallery.index, 0);
        assert!(gallery.rescan_if_changed().is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn scan_finds_common_image_extensions_case_insensitive() {
        let dir = temp_dir("scan");
        for name in ["a.PNG", "b.jpg", "c.jpeg", "d.webp", "e.gif"] {
            std::fs::write(dir.join(name), b"x").unwrap();
        }
        for name in ["note.txt", "video.mp4", "noext"] {
            std::fs::write(dir.join(name), b"x").unwrap();
        }
        let files = scan_dir(&dir);
        let names: Vec<String> = files
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().to_string())
            .collect();
        assert_eq!(names.len(), 5, "unexpected: {:?}", names);
        assert!(names.contains(&"a.PNG".to_string()));
        assert!(names.contains(&"b.jpg".to_string()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn natural_sort_orders_numbers() {
        let dir = temp_dir("sort");
        for name in ["img10.png", "img2.png", "img1.png"] {
            std::fs::write(dir.join(name), b"x").unwrap();
        }
        let files = scan_dir(&dir);
        let names: Vec<String> = files
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().to_string())
            .collect();
        assert_eq!(names, vec!["img1.png", "img2.png", "img10.png"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn names(files: &[PathBuf]) -> Vec<String> {
        files
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().to_string())
            .collect()
    }

    #[test]
    fn sort_modes_order_by_name_reverse_and_size() {
        let dir = temp_dir("sort_modes");
        std::fs::write(dir.join("img2.png"), b"xx").unwrap();
        std::fs::write(dir.join("img10.png"), b"xxxxxx").unwrap();
        std::fs::write(dir.join("img1.png"), b"x").unwrap();

        assert_eq!(
            names(&scan_dir_sorted(&dir, SortMode::NameDesc)),
            vec!["img10.png", "img2.png", "img1.png"]
        );
        assert_eq!(
            names(&scan_dir_sorted(&dir, SortMode::Largest)),
            vec!["img10.png", "img2.png", "img1.png"]
        );
        assert_eq!(
            names(&scan_dir_sorted(&dir, SortMode::Smallest)),
            vec!["img1.png", "img2.png", "img10.png"]
        );
        let largest_first = scan_dir_sorted(&dir, SortMode::Largest);
        assert_eq!(
            names(&scan_dir_sorted(&dir, SortMode::Newest)).len(),
            largest_first.len()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn set_sort_mode_rescans_and_keeps_current_file() {
        let dir = temp_dir("sort_keep");
        std::fs::write(dir.join("a.png"), b"x").unwrap();
        std::fs::write(dir.join("b.png"), b"xx").unwrap();
        let mut gallery = Gallery::with_sort(dir.clone(), SortMode::NameAsc);
        gallery.index = 1; // b.png
        gallery.set_sort_mode(SortMode::NameDesc);
        assert_eq!(gallery.current(), Some(&dir.join("b.png")));
        assert_eq!(gallery.index, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sort_by_type_extension_created_dimensions_and_attributes() {
        let dir = temp_dir("sort_extra");
        let p_wide = dir.join("wide.png");
        let p_tall = dir.join("tall.jpg");
        image::RgbaImage::new(8, 2).save(&p_wide).unwrap();
        image::RgbImage::new(2, 10).save(&p_tall).unwrap();
        std::fs::write(dir.join("note.txt"), b"x").unwrap();

        let by_type = scan_dir_sorted(&dir, SortMode::TypeAsc);
        assert_eq!(names(&by_type), vec!["tall.jpg", "wide.png"]);
        let by_ext = scan_dir_sorted(&dir, SortMode::ExtensionDesc);
        assert_eq!(names(&by_ext), vec!["wide.png", "tall.jpg"]);
        let by_dim = scan_dir_sorted(&dir, SortMode::DimensionsAsc);
        assert_eq!(names(&by_dim), vec!["wide.png", "tall.jpg"]);
        let by_dim_desc = scan_dir_sorted(&dir, SortMode::DimensionsDesc);
        assert_eq!(names(&by_dim_desc), vec!["tall.jpg", "wide.png"]);
        // 创建日期可由配置排序；至少保证是有效排序并保留全部文件
        assert_eq!(scan_dir_sorted(&dir, SortMode::CreatedAsc).len(), 2);
        assert_eq!(scan_dir_sorted(&dir, SortMode::AttributesAsc).len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn folders_can_be_ordered_before_or_after_files_and_navigate_by_entry() {
        let dir = temp_dir("folders");
        std::fs::create_dir(dir.join("sub")).unwrap();
        std::fs::write(dir.join("a.png"), b"x").unwrap();
        std::fs::write(dir.join("b.png"), b"x").unwrap();

        let first = Gallery::with_settings(
            dir.clone(),
            SortSettings {
                mode: SortMode::NameAsc,
                group_by: GroupBy::None,
                folder_order: FolderOrder::First,
            },
        );
        let entries: Vec<String> = first
            .wall_items()
            .iter()
            .map(|e| e.path.file_name().unwrap().to_string_lossy().to_string())
            .collect();
        assert_eq!(entries, vec!["sub", "a.png", "b.png"]);
        assert!(first.wall_items()[0].is_dir);

        let last = Gallery::with_settings(
            dir.clone(),
            SortSettings {
                mode: SortMode::NameAsc,
                group_by: GroupBy::None,
                folder_order: FolderOrder::Last,
            },
        );
        let entries: Vec<String> = last
            .wall_items()
            .iter()
            .map(|e| e.path.file_name().unwrap().to_string_lossy().to_string())
            .collect();
        assert_eq!(entries, vec!["a.png", "b.png", "sub"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn grouping_orders_groups_and_keeps_them_contiguous() {
        let dir = temp_dir("grouping");
        std::fs::write(dir.join("b.png"), b"x").unwrap();
        std::fs::write(dir.join("a.png"), b"x").unwrap();
        std::fs::write(dir.join("c.jpg"), b"x").unwrap();

        let gallery = Gallery::with_settings(
            dir.clone(),
            SortSettings {
                mode: SortMode::NameDesc,
                group_by: GroupBy::Name,
                folder_order: FolderOrder::First,
            },
        );
        let groups: Vec<String> = gallery
            .files
            .iter()
            .map(|p| gallery.group_for(p).unwrap())
            .collect();
        assert_eq!(groups, vec!["C", "B", "A"]);
        assert_eq!(names(&gallery.files), vec!["c.jpg", "b.png", "a.png"]);

        let by_type = Gallery::with_settings(
            dir.clone(),
            SortSettings {
                mode: SortMode::NameAsc,
                group_by: GroupBy::Type,
                folder_order: FolderOrder::First,
            },
        );
        let types: Vec<String> = by_type
            .files
            .iter()
            .map(|p| by_type.group_for(p).unwrap())
            .collect();
        assert_eq!(types, vec!["jpeg", "png", "png"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn duration_sort_reads_animated_gif_lengths() {
        use image::{Delay, Frame};

        fn write_gif(path: &Path, ms: u64) {
            let file = std::fs::File::create(path).unwrap();
            let mut encoder = image::codecs::gif::GifEncoder::new(file);
            let mut img = image::RgbaImage::new(2, 2);
            img.put_pixel(0, 0, image::Rgba([255, 0, 0, 255]));
            let frame = Frame::from_parts(img.clone(), 0, 0, Delay::from_numer_denom_ms(ms as u32, 1));
            let frame2 = Frame::from_parts(img, 0, 0, Delay::from_numer_denom_ms(ms as u32, 1));
            encoder.encode_frames([frame, frame2]).unwrap();
        }

        let dir = temp_dir("duration");
        image::RgbaImage::new(2, 2).save(dir.join("still.png")).unwrap();
        write_gif(&dir.join("short.gif"), 100);
        write_gif(&dir.join("long.gif"), 300);

        assert_eq!(probe_duration_ms(&dir.join("still.png")), 0);
        assert_eq!(probe_duration_ms(&dir.join("short.gif")), 200);
        assert_eq!(probe_duration_ms(&dir.join("long.gif")), 600);

        assert_eq!(
            names(&scan_dir_sorted(&dir, SortMode::DurationAsc)),
            vec!["still.png", "short.gif", "long.gif"]
        );
        assert_eq!(
            names(&scan_dir_sorted(&dir, SortMode::DurationDesc)),
            vec!["long.gif", "short.gif", "still.png"]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sibling_navigation_skips_empty_folders_and_stops_at_edges() {
        let root = temp_dir("siblings");
        let a = root.join("a");
        let b = root.join("b");
        let c_empty = root.join("c");
        let d = root.join("d");
        for d in [&a, &b, &c_empty, &d] {
            std::fs::create_dir_all(d).unwrap();
        }
        std::fs::write(a.join("1.png"), b"x").unwrap();
        std::fs::write(b.join("2.png"), b"x").unwrap();
        std::fs::write(d.join("3.png"), b"x").unwrap();

        assert_eq!(sibling_dir_with_images(&a, 1), Some(b.clone()));
        assert_eq!(sibling_dir_with_images(&b, 1), Some(d.clone()));
        assert_eq!(sibling_dir_with_images(&d, 1), None);
        assert_eq!(sibling_dir_with_images(&b, -1), Some(a.clone()));
        assert_eq!(sibling_dir_with_images(&a, -1), None);
        let _ = std::fs::remove_dir_all(&root);
    }
}
