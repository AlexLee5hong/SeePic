//! 相机 RAW 文件支持（基于内置的 LibRaw 0.22.x，C ABI 桥接见 `third_party/libraw/seepic_shim.cpp`）。
//!
//! 覆盖常见厂商：Canon（CR2/CR3/CRW）、Nikon（NEF/NRW）、Sony（ARW/SRF/SR2）、Fujifilm（RAF，含 X-Trans）、
//! Olympus / OM System（ORF）、Panasonic（RW2）、Pentax / Ricoh（PEF/DNG）、Samsung（SRW）、
//! Leica（RWL/DNG）、Hasselblad（3FR/FFF）、Phase One（IIQ）、Sigma（X3F）、Minolta（MRW）、
//! Epson（ERF）、Mamiya/Leaf（MEF/MOS）、Kodak（DCR/KDC/K25）及 Adobe DNG 等。
//!
//! 解码策略：
//! - 单图主视图（可在首选项 RAW 页切换，参考 FastStone）：
//!   * 内嵌预览（默认，最快）：直接解码相机写入的 JPEG/位图预览（通常 10–30ms）；
//!     预览过小（如仅 640px 缩略图）或无预览时自动回退半尺寸 / 完整 RAW 解码。
//!   * 半尺寸（较快）：LibRaw `half_size = 1`，每 2×2 感光单元合并像素、不做去马赛克。
//!   * 实际大小：完整 RAW 去马赛克（Bayer AHD / 高质量 DHT，X-Trans 单遍 / 三遍）。
//!   半尺寸与实际大小可配置相机白平衡 / 自动白平衡、高质量颜色与亮度；超过 `MAX_DISPLAY_SIDE`
//!   时按配置滤波器缩小。快速连续翻图时可通过 `CancelToken` 中断解码；完整解码失败时回退内嵌预览。
//! - 缩略图：优先抽取内嵌 JPEG/位图预览（不解码传感器数据，速度快），用 zune-jpeg reduced-IDCT
//!   按目标尺寸档位解码；没有可用预览时回退到 LibRaw 半尺寸快速解码。

use crate::config::{RawDecodeMode, ScaleFilter};
use image::imageops::FilterType;
use std::ffi::{c_char, c_int, c_void, CStr};
use std::path::Path;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::Arc;

/// 解码取消令牌：快速翻图时由加载器置位，用于中断正在进行的 RAW 解码
#[derive(Clone)]
pub struct CancelToken(Arc<AtomicI32>);

impl CancelToken {
    pub fn new() -> Self {
        Self(Arc::new(AtomicI32::new(0)))
    }

    pub fn cancel(&self) {
        self.0.store(1, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst) != 0
    }
}

const RAW_CANCELLED_MSG: &str = "已取消解码";

/// RAW 单图解码选项（由配置生成，随 `ImageLoadParams` 传给后台解码线程）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RawDecodeParams {
    pub mode: RawDecodeMode,
    pub high_quality: bool,
    pub auto_wb: bool,
    pub camera_wb: bool,
    pub brightness: f32,
}

impl Default for RawDecodeParams {
    fn default() -> Self {
        Self {
            mode: RawDecodeMode::Embedded,
            high_quality: false,
            auto_wb: false,
            camera_wb: true,
            brightness: 1.0,
        }
    }
}

impl RawDecodeParams {
    /// 导出/另存为：始终用完整尺寸、相机白平衡、默认亮度（不受浏览档位影响）
    pub fn export() -> Self {
        Self {
            mode: RawDecodeMode::FullSize,
            ..Self::default()
        }
    }
}

/// “隐含的预览图”档位下，内嵌预览最长边小于该值且半尺寸明显更大时，回退到半尺寸解码
const EMBEDDED_MIN_SIDE: u32 = 1024;

/// 在 LibRaw 解码期间：1) 设置进度回调标志；2) 起一个小看门线程，在令牌取消时调用 setCancelFlag()
/// 以中断 `checkCancel()` 循环（如传感器解包循环）。Drop 时先清理回调再回收线程。
struct CancelGuard {
    h_addr: usize,
    done: Arc<AtomicI32>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl CancelGuard {
    fn install(rf: &RawFile, token: &CancelToken) -> Self {
        let h_addr = rf.ptr as usize;
        unsafe {
            seepic_raw_set_progress_flag(
                rf.ptr,
                Arc::as_ptr(&token.0) as *const i32 as *const std::ffi::c_void,
            );
        }
        let done = Arc::new(AtomicI32::new(0));
        let done_thread = Arc::clone(&done);
        let token_thread = token.clone();
        let thread = std::thread::Builder::new()
            .name("raw-cancel".to_string())
            .spawn(move || {
                loop {
                    if done_thread.load(Ordering::Relaxed) != 0 {
                        break;
                    }
                    if token_thread.is_cancelled() {
                        unsafe { seepic_raw_set_cancel_flag(h_addr as *mut c_void) };
                        break;
                    }
                    std::thread::park_timeout(std::time::Duration::from_millis(40));
                }
            })
            .ok();
        Self { h_addr, done, thread }
    }
}

impl Drop for CancelGuard {
    fn drop(&mut self) {
        self.done.store(1, Ordering::Relaxed);
        unsafe {
            seepic_raw_set_progress_flag(self.h_addr as *mut c_void, std::ptr::null());
        }
        if let Some(t) = self.thread.take() {
            t.thread().unpark();
            let _ = t.join();
        }
    }
}

/// 支持的相机 RAW 扩展名（小写，不含点）
pub const RAW_EXTS: &[&str] = &[
    "3fr", "arw", "cr2", "cr3", "crw", "dcr", "dng", "erf", "fff", "iiq", "k25", "kdc", "mef", "mos",
    "mrw", "nef", "nrw", "orf", "pef", "raf", "rw2", "rwl", "sr2", "srf", "srw", "x3f",
];

// LibRaw/dcraw 内部 flip 码 → EXIF Orientation 值（与 LibRaw tiff_head 的 "12435867" 映射一致）
const FLIP_TO_EXIF: [u32; 8] = [1, 2, 4, 3, 5, 8, 6, 7];

const LIBRAW_IMAGE_JPEG: i32 = 1;
const LIBRAW_IMAGE_BITMAP: i32 = 2;

#[allow(dead_code)]
extern "C" {
    fn seepic_raw_new() -> *mut c_void;
    fn seepic_raw_free(h: *mut c_void);
    fn seepic_raw_open_wpath(h: *mut c_void, path: *const u16) -> c_int;
    fn seepic_raw_open_path(h: *mut c_void, path: *const c_char) -> c_int;
    fn seepic_raw_strerror(code: c_int) -> *const c_char;

    fn seepic_raw_configure(
        h: *mut c_void,
        half_size: c_int,
        high_quality: c_int,
        auto_wb: c_int,
        camera_wb: c_int,
        brightness: f32,
    ) -> c_int;
    fn seepic_raw_configure_fast(h: *mut c_void) -> c_int;
    fn seepic_raw_unpack(h: *mut c_void) -> c_int;
    fn seepic_raw_process(h: *mut c_void) -> c_int;
    fn seepic_raw_make_mem_image(h: *mut c_void, errcode: *mut c_int) -> *mut c_void;
    fn seepic_raw_make_mem_thumb(h: *mut c_void, errcode: *mut c_int) -> *mut c_void;
    fn seepic_raw_free_mem(img: *mut c_void);
    fn seepic_raw_set_progress_flag(h: *mut c_void, flag: *const c_void);
    fn seepic_raw_set_cancel_flag(h: *mut c_void);

    fn seepic_raw_img_type(img: *mut c_void) -> c_int;
    fn seepic_raw_img_width(img: *mut c_void) -> c_int;
    fn seepic_raw_img_height(img: *mut c_void) -> c_int;
    fn seepic_raw_img_colors(img: *mut c_void) -> c_int;
    fn seepic_raw_img_bits(img: *mut c_void) -> c_int;
    fn seepic_raw_img_data_size(img: *mut c_void) -> c_int;
    fn seepic_raw_img_data(img: *mut c_void) -> *const u8;

    fn seepic_raw_iwidth(h: *mut c_void) -> c_int;
    fn seepic_raw_iheight(h: *mut c_void) -> c_int;
    fn seepic_raw_flip(h: *mut c_void) -> c_int;

    fn seepic_raw_thumb_count(h: *mut c_void) -> c_int;
    fn seepic_raw_thumb_item_width(h: *mut c_void, i: c_int) -> c_int;
    fn seepic_raw_thumb_item_height(h: *mut c_void, i: c_int) -> c_int;
    fn seepic_raw_thumb_item_flip(h: *mut c_void, i: c_int) -> c_int;
    fn seepic_raw_thumb_item_is_jpeg(h: *mut c_void, i: c_int) -> c_int;
    fn seepic_raw_unpack_thumb_ex(h: *mut c_void, i: c_int) -> c_int;

    fn seepic_raw_make(h: *mut c_void) -> *const c_char;
    fn seepic_raw_model(h: *mut c_void) -> *const c_char;
    fn seepic_raw_normalized_make(h: *mut c_void) -> *const c_char;
    fn seepic_raw_normalized_model(h: *mut c_void) -> *const c_char;
    fn seepic_raw_software(h: *mut c_void) -> *const c_char;
    fn seepic_raw_lens_make(h: *mut c_void) -> *const c_char;
    fn seepic_raw_lens_model(h: *mut c_void) -> *const c_char;
    fn seepic_raw_iso(h: *mut c_void) -> f64;
    fn seepic_raw_shutter(h: *mut c_void) -> f64;
    fn seepic_raw_aperture(h: *mut c_void) -> f64;
    fn seepic_raw_focal_len(h: *mut c_void) -> f64;
}

/// 是否为支持的相机 RAW 文件（按扩展名判断）
pub fn is_raw_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| {
            let lower = e.to_ascii_lowercase();
            RAW_EXTS.contains(&lower.as_str())
        })
        .unwrap_or(false)
}

/// RAW 图片的格式名（用于“类型”排序/分组），非 RAW 返回 None
pub fn raw_type_name(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    let name = match ext.as_str() {
        "3fr" => "3FR",
        "arw" => "ARW",
        "cr2" => "CR2",
        "cr3" => "CR3",
        "crw" => "CRW",
        "dcr" => "DCR",
        "dng" => "DNG",
        "erf" => "ERF",
        "fff" => "FFF",
        "iiq" => "IIQ",
        "k25" => "K25",
        "kdc" => "KDC",
        "mef" => "MEF",
        "mos" => "MOS",
        "mrw" => "MRW",
        "nef" => "NEF",
        "nrw" => "NRW",
        "orf" => "ORF",
        "pef" => "PEF",
        "raf" => "RAF",
        "rw2" => "RW2",
        "rwl" => "RWL",
        "sr2" => "SR2",
        "srf" => "SRF",
        "srw" => "SRW",
        "x3f" => "X3F",
        _ => return None,
    };
    Some(name)
}

fn err_msg(code: i32) -> String {
    unsafe {
        let p = seepic_raw_strerror(code);
        if p.is_null() {
            return format!("错误码 {code}");
        }
        let s = CStr::from_ptr(p).to_string_lossy().into_owned();
        if s.is_empty() {
            format!("错误码 {code}")
        } else {
            s
        }
    }
}

/// LibRaw 实例封装：只在本函数/线程内创建与使用，禁止跨线程传递。
struct RawFile {
    ptr: *mut c_void,
}

impl Drop for RawFile {
    fn drop(&mut self) {
        unsafe { seepic_raw_free(self.ptr) };
    }
}

/// libraw_processed_image_t* 的 RAII 封装，确保及时释放 C 侧内存
struct MemImage(*mut c_void);

impl Drop for MemImage {
    fn drop(&mut self) {
        unsafe { seepic_raw_free_mem(self.0) };
    }
}

impl MemImage {
    unsafe fn w(&self) -> i32 {
        seepic_raw_img_width(self.0)
    }
    unsafe fn h(&self) -> i32 {
        seepic_raw_img_height(self.0)
    }
    unsafe fn data(&self) -> Vec<u8> {
        let size = seepic_raw_img_data_size(self.0);
        if size <= 0 || self.0.is_null() {
            return Vec::new();
        }
        std::slice::from_raw_parts(seepic_raw_img_data(self.0), size as usize).to_vec()
    }
}

impl RawFile {
    fn open(path: &Path) -> Result<Self, String> {
        let ptr = unsafe { seepic_raw_new() };
        if ptr.is_null() {
            return Err("RAW 解码器初始化失败".to_string());
        }
        let this = Self { ptr };
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStrExt;
            let wide: Vec<u16> = path
                .as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            let code = unsafe { seepic_raw_open_wpath(this.ptr, wide.as_ptr()) };
            if code != 0 {
                return Err(format!("无法识别 RAW 格式: {}", err_msg(code)));
            }
        }
        #[cfg(not(windows))]
        {
            let cs = std::ffi::CString::new(path.as_os_str().as_encoded_bytes())
                .map_err(|_| "文件路径包含 NUL 字符".to_string())?;
            let code = unsafe { seepic_raw_open_path(this.ptr, cs.as_ptr()) };
            if code != 0 {
                return Err(format!("无法识别 RAW 格式: {}", err_msg(code)));
            }
        }
        Ok(this)
    }

    /// 方向修正后的原始尺寸（按相机方向翻转 90° 时交换宽高）
    fn dims(&self) -> (u32, u32) {
        unsafe {
            let w = seepic_raw_iwidth(self.ptr).max(0) as u32;
            let h = seepic_raw_iheight(self.ptr).max(0) as u32;
            if seepic_raw_flip(self.ptr) & 4 != 0 {
                (h, w)
            } else {
                (w, h)
            }
        }
    }

    fn flip(&self) -> i32 {
        unsafe { seepic_raw_flip(self.ptr) }
    }

    fn cstr_text(&self, f: unsafe extern "C" fn(*mut c_void) -> *const c_char) -> String {
        unsafe {
            let p = f(self.ptr);
            if p.is_null() {
                String::new()
            } else {
                CStr::from_ptr(p).to_string_lossy().trim().to_string()
            }
        }
    }
}

fn flip_to_orientation(flip: i32) -> u32 {
    if (0..=7).contains(&flip) {
        FLIP_TO_EXIF[flip as usize]
    } else {
        1
    }
}

/// 解析 JPEG 中内嵌 EXIF 的 Orientation（用于内嵌预览方向修正）
fn jpeg_exif_orientation(bytes: &[u8]) -> Option<u32> {
    // 只扫描文件开头寻找 APP1 Exif 段
    let head = &bytes[..bytes.len().min(256 * 1024)];
    let pos = head.windows(6).position(|w| w == b"Exif\0\0")?;
    let tiff_start = pos + 6;
    if tiff_start >= bytes.len() {
        return None;
    }
    let exif = exif::Reader::new().read_raw(bytes[tiff_start..].to_vec()).ok()?;
    exif.get_field(exif::Tag::Orientation, exif::In::PRIMARY)
        .and_then(|f| f.value.get_uint(0))
        .filter(|o| (1..=8).contains(o))
}

fn rgb_bytes_to_rgba(bytes: &[u8], w: u32, h: u32, colors: i32, bits: i32) -> Option<Vec<u8>> {
    if bits != 8 || w == 0 || h == 0 {
        return None;
    }
    let count = (w as usize).checked_mul(h as usize)?;
    let channels = match colors {
        1 => 1usize,
        3 => 3usize,
        4 => 4usize,
        _ => return None,
    };
    if bytes.len() < count * channels {
        return None;
    }
    let mut rgba = Vec::with_capacity(count * 4);
    match channels {
        1 => {
            for &g in &bytes[..count] {
                rgba.extend_from_slice(&[g, g, g, 255]);
            }
        }
        3 => {
            for px in bytes[..count * 3].chunks_exact(3) {
                rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
            }
        }
        4 => {
            for px in bytes[..count * 4].chunks_exact(4) {
                rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
            }
        }
        _ => return None,
    }
    Some(rgba)
}

fn resize_rgba_to_fit(
    w: u32,
    h: u32,
    rgba: Vec<u8>,
    max_side: u32,
    filter: FilterType,
) -> (u32, u32, Vec<u8>) {
    if w == 0 || h == 0 || (w.max(h) <= max_side) {
        return (w, h, rgba);
    }
    let Some(img) = image::RgbaImage::from_raw(w, h, rgba) else {
        return (0, 0, Vec::new());
    };
    let resized = image::DynamicImage::ImageRgba8(img).resize(max_side, max_side, filter);
    let rgba = resized.into_rgba8();
    let dims = rgba.dimensions();
    (dims.0, dims.1, rgba.into_raw())
}

/// 通过 LibRaw 解码（半尺寸或完整尺寸，按 `params` 配置）
fn decode_main(
    path: &Path,
    filter: ScaleFilter,
    cancel: Option<&CancelToken>,
    params: RawDecodeParams,
) -> Result<(u32, u32, u32, u32, Vec<u8>), String> {
    let rf = RawFile::open(path)?;
    // 在配置 half_size 之前读取方向修正后的完整尺寸，供半尺寸模式保留原图尺寸信息
    let (full_w, full_h) = rf.dims();
    // 先声明 rf 再声明 _guard，保证 Drop 时 _guard 先于 rf 释放
    let _guard = cancel.map(|t| CancelGuard::install(&rf, t));
    if cancel.is_some_and(|t| t.is_cancelled()) {
        return Err(RAW_CANCELLED_MSG.to_string());
    }
    let half_size = matches!(params.mode, RawDecodeMode::HalfSize);
    unsafe {
        let rc = seepic_raw_configure(
            rf.ptr,
            if half_size { 1 } else { 0 },
            if params.high_quality { 1 } else { 0 },
            if params.auto_wb { 1 } else { 0 },
            if params.camera_wb { 1 } else { 0 },
            params.brightness,
        );
        if rc != 0 {
            return Err(format!("RAW 解码配置失败: {}", err_msg(rc)));
        }
        let rc = seepic_raw_unpack(rf.ptr);
        if rc != 0 {
            return Err(if cancel.is_some_and(|t| t.is_cancelled()) {
                RAW_CANCELLED_MSG.to_string()
            } else {
                format!("RAW 数据解包失败: {}", err_msg(rc))
            });
        }
        let rc = seepic_raw_process(rf.ptr);
        if rc != 0 {
            return Err(if cancel.is_some_and(|t| t.is_cancelled()) {
                RAW_CANCELLED_MSG.to_string()
            } else {
                format!("RAW 去马赛克处理失败: {}", err_msg(rc))
            });
        }
        let mut errcode = 0;
        let p = seepic_raw_make_mem_image(rf.ptr, &mut errcode);
        if p.is_null() {
            return Err(format!("RAW 图像生成失败: {}", err_msg(errcode)));
        }
        let img = MemImage(p);
        let w = img.w();
        let h = img.h();
        if w <= 0 || h <= 0 {
            return Err("RAW 解码尺寸无效".to_string());
        }
        let colors = seepic_raw_img_colors(p);
        let bits = seepic_raw_img_bits(p);
        let raw = img.data();
        let rgba = rgb_bytes_to_rgba(&raw, w as u32, h as u32, colors, bits)
            .ok_or_else(|| "RAW 像素格式不受支持".to_string())?;
        let (w, h) = (w as u32, h as u32);
        let (ow, oh) = if full_w > 0 && full_h > 0 {
            (full_w, full_h)
        } else {
            (w, h)
        };
        let (tw, th, out) = resize_rgba_to_fit(
            w,
            h,
            rgba,
            crate::decode::MAX_DISPLAY_SIDE,
            crate::decode::image_filter(filter),
        );
        if tw == 0 || th == 0 || out.len() != tw as usize * th as usize * 4 {
            return Err("RAW 图像缩放失败".to_string());
        }
        Ok((tw, th, ow, oh, out))
    }
}

/// 抽取出第 `idx` 个内嵌预览并解码为不超过 `max_side` 的 RGBA。
/// `jpeg_cap` 用于 reduced-IDCT 档位选择；`filter` 用于超过上限时的缩小滤波。
/// 返回 (预览宽, 预览高, RGBA 像素)。
fn decode_preview_item(
    rf: &RawFile,
    idx: i32,
    max_side: u32,
    jpeg_cap: u32,
    filter: FilterType,
) -> Option<(u32, u32, Vec<u8>)> {
    unsafe {
        let rc = seepic_raw_unpack_thumb_ex(rf.ptr, idx);
        if rc != 0 {
            return None;
        }
        let mut errcode = 0;
        let p = seepic_raw_make_mem_thumb(rf.ptr, &mut errcode);
        if p.is_null() {
            return None;
        }
        let img = MemImage(p);
        let kind = seepic_raw_img_type(p);
        let item_flip = seepic_raw_thumb_item_flip(rf.ptr, idx);
        let flip_fallback = flip_to_orientation(if item_flip != 0 {
            item_flip
        } else {
            rf.flip()
        });

        if kind == LIBRAW_IMAGE_JPEG {
            let bytes = img.data();
            drop(img);
            let (w, h, _, _, mut rgba) =
                crate::decode::decode_jpeg_rgba(&bytes, jpeg_cap.max(512)).ok()?;
            // 优先使用预览内嵌 EXIF 的方向（含 LibRaw 自动补写的 EXIF）；
            // 若没有 EXIF，再用 LibRaw 给出的该预览方向。
            let orientation = jpeg_exif_orientation(&bytes).unwrap_or(flip_fallback);
            let (w, h) = crate::decode::apply_orientation_rgba(w, h, &mut rgba, orientation);
            let (tw, th, out) = resize_rgba_to_fit(w, h, rgba, max_side, filter);
            Some((tw, th, out))
        } else if kind == LIBRAW_IMAGE_BITMAP {
            let w = img.w().max(0) as u32;
            let h = img.h().max(0) as u32;
            let colors = seepic_raw_img_colors(p);
            let bits = seepic_raw_img_bits(p);
            let raw = img.data();
            drop(img);
            let mut rgba = rgb_bytes_to_rgba(&raw, w, h, colors, bits)?;
            let (w, h) =
                crate::decode::apply_orientation_rgba(w, h, &mut rgba, flip_fallback);
            let (tw, th, out) = resize_rgba_to_fit(w, h, rgba, max_side, filter);
            Some((tw, th, out))
        } else {
            None
        }
    }
}

/// 按优先级排序的内嵌预览索引（优先 JPEG，其次尺寸大）
fn preview_indices(rf: &RawFile) -> Vec<i32> {
    let count = unsafe { seepic_raw_thumb_count(rf.ptr) }.clamp(0, 8);
    let mut idxs: Vec<i32> = (0..count).collect();
    idxs.sort_by(|&a, &b| {
        let key = |i: i32| {
            let area = (unsafe { seepic_raw_thumb_item_width(rf.ptr, i) } as i64)
                * (unsafe { seepic_raw_thumb_item_height(rf.ptr, i) } as i64);
            let jpg = unsafe { seepic_raw_thumb_item_is_jpeg(rf.ptr, i) };
            (jpg, area)
        };
        key(b).cmp(&key(a))
    });
    idxs
}

/// 用最大的内嵌预览作为单图显示：返回 (纹理宽, 纹理高, 原图宽, 原图高, RGBA)
fn decode_embedded_main(
    path: &Path,
    filter: FilterType,
    cancel: Option<&CancelToken>,
) -> Option<(u32, u32, u32, u32, Vec<u8>)> {
    let rf = RawFile::open(path).ok()?;
    let (ow0, oh0) = rf.dims();
    for idx in preview_indices(&rf).into_iter().take(4) {
        if cancel.is_some_and(|t| t.is_cancelled()) {
            return None;
        }
        if let Some((tw, th, out)) = decode_preview_item(
            &rf,
            idx,
            crate::decode::MAX_DISPLAY_SIDE,
            crate::decode::MAX_DISPLAY_SIDE,
            filter,
        ) {
            if tw == 0 || th == 0 {
                continue;
            }
            let (ow, oh) = if ow0 > 0 && oh0 > 0 {
                (ow0, oh0)
            } else {
                (tw, th)
            };
            return Some((tw, th, ow, oh, out));
        }
    }
    None
}

/// 主解码失败时的兜底：用最大内嵌预览图显示
fn decode_preview_full(
    path: &Path,
    filter: FilterType,
) -> Result<(u32, u32, u32, u32, Vec<u8>), String> {
    decode_embedded_main(path, filter, None)
        .ok_or_else(|| "RAW 解码失败且没有可用的内嵌预览".to_string())
}

/// 主图解码入口（RGBA8 字节 + 原始尺寸）。
/// 按 `params.mode` 选择内嵌预览 / 半尺寸 / 完整尺寸解码，方向由 LibRaw 或预览 EXIF 应用。
pub fn decode_for_display(
    path: &Path,
    filter: ScaleFilter,
    cancel: Option<&CancelToken>,
    params: RawDecodeParams,
) -> Result<(u32, u32, u32, u32, Vec<u8>), String> {
    if cancel.is_some_and(|t| t.is_cancelled()) {
        return Err(RAW_CANCELLED_MSG.to_string());
    }
    let image_filter = crate::decode::image_filter(filter);
    let cancelled = || cancel.is_some_and(|t| t.is_cancelled());
    match params.mode {
        RawDecodeMode::Embedded => {
            if let Some((tw, th, ow, oh, out)) = decode_embedded_main(path, image_filter, cancel) {
                if cancelled() {
                    return Err(RAW_CANCELLED_MSG.to_string());
                }
                let preview_max = tw.max(th);
                let full_max = ow.max(oh);
                // 预览本身足够大，或原图本来就不大（半尺寸不会更好）：直接用预览（最快）
                if preview_max >= EMBEDDED_MIN_SIDE
                    || full_max / 2 <= preview_max + preview_max / 4
                {
                    return Ok((tw, th, ow, oh, out));
                }
                // 预览过小（如老旧机型仅 640px 预览）：半尺寸解码获得更清晰的画面，失败则仍显示预览
                let half = RawDecodeParams {
                    mode: RawDecodeMode::HalfSize,
                    ..params
                };
                return match decode_main(path, filter, cancel, half) {
                    Ok(res) => Ok(res),
                    Err(_) if cancelled() => Err(RAW_CANCELLED_MSG.to_string()),
                    Err(_) => Ok((tw, th, ow, oh, out)),
                };
            }
            if cancelled() {
                return Err(RAW_CANCELLED_MSG.to_string());
            }
            // 没有内嵌预览：先用半尺寸快速解码，失败再试完整尺寸
            let half = RawDecodeParams {
                mode: RawDecodeMode::HalfSize,
                ..params
            };
            decode_main(path, filter, cancel, half).or_else(|primary_err| {
                if cancelled() {
                    Err(RAW_CANCELLED_MSG.to_string())
                } else {
                    decode_main(path, filter, cancel, params)
                        .or_else(|_| decode_preview_full(path, image_filter).or(Err(primary_err)))
                }
            })
        }
        RawDecodeMode::HalfSize | RawDecodeMode::FullSize => {
            match decode_main(path, filter, cancel, params) {
                Ok(v) => Ok(v),
                Err(primary_err) => {
                    if cancelled() {
                        Err(RAW_CANCELLED_MSG.to_string())
                    } else {
                        decode_preview_full(path, image_filter).or(Err(primary_err))
                    }
                }
            }
        }
    }
}

/// 缩略图解码入口：优先内嵌预览，缺失时回退半尺寸 RAW 解码
pub fn decode_thumbnail_rgba(path: &Path, size: u32) -> Option<(u32, u32, u32, u32, Vec<u8>)> {
    let size = size.clamp(32, 2048);
    let rf = RawFile::open(path).ok()?;
    let (ow0, oh0) = rf.dims();

    for idx in preview_indices(&rf) {
        // 先按约 2× 目标尺寸做 reduced-IDCT，再平滑缩到目标尺寸
        if let Some((tw, th, out)) = decode_preview_item(
            &rf,
            idx,
            size,
            size.saturating_mul(2).max(512),
            FilterType::CatmullRom,
        ) {
            if tw == 0 || th == 0 {
                continue;
            }
            let (ow, oh) = if ow0 > 0 && oh0 > 0 {
                (ow0, oh0)
            } else {
                (tw, th)
            };
            // 预览分辨率明显小于目标档位且原图本身较大时，改用半尺寸 RAW 解码以获得清晰缩略图
            if tw.max(th) < size / 2 && ow.max(oh) > size {
                if let Some(res) = decode_half_thumb(path, size, (ow, oh)) {
                    return Some(res);
                }
            }
            return Some((tw, th, ow, oh, out));
        }
    }

    decode_half_thumb(path, size, (ow0, oh0))
}

/// 半尺寸 RAW 解码生成缩略图（无内嵌预览的机型兜底）
fn decode_half_thumb(
    path: &Path,
    size: u32,
    orig_hint: (u32, u32),
) -> Option<(u32, u32, u32, u32, Vec<u8>)> {
    let rf = RawFile::open(path).ok()?;
    unsafe {
        seepic_raw_configure_fast(rf.ptr);
        if seepic_raw_unpack(rf.ptr) != 0 {
            return None;
        }
        if seepic_raw_process(rf.ptr) != 0 {
            return None;
        }
        let mut errcode = 0;
        let p = seepic_raw_make_mem_image(rf.ptr, &mut errcode);
        if p.is_null() {
            return None;
        }
        let img = MemImage(p);
        let w = img.w();
        let h = img.h();
        if w <= 0 || h <= 0 {
            return None;
        }
        let colors = seepic_raw_img_colors(p);
        let bits = seepic_raw_img_bits(p);
        let raw = img.data();
        let rgba = rgb_bytes_to_rgba(&raw, w as u32, h as u32, colors, bits)?;
        let (w, h) = (w as u32, h as u32);
        let (ow, oh) = if orig_hint.0 > 0 && orig_hint.1 > 0 {
            orig_hint
        } else {
            (w.saturating_mul(2), h.saturating_mul(2))
        };
        let (tw, th, out) = resize_rgba_to_fit(w, h, rgba, size, FilterType::CatmullRom);
        Some((tw, th, ow, oh, out))
    }
}

/// 按尺寸排序/分组时快速读取 RAW 像素尺寸（只解析文件头，不读取像素数据）
pub fn probe_dimensions(path: &Path) -> Option<(u32, u32)> {
    let rf = RawFile::open(path).ok()?;
    let (w, h) = rf.dims();
    (w > 0 && h > 0).then_some((w, h))
}

/// 当常规 EXIF 解析失败（如 CR3/部分 RAF）时，从 LibRaw 元数据构造 EXIF 面板条目
pub fn raw_exif_entries(path: &Path) -> Option<Vec<(String, String)>> {
    let rf = RawFile::open(path).ok()?;
    let mut entries: Vec<(String, String)> = Vec::new();
    let mut push = |k: &str, v: String| {
        let v = v.trim().to_string();
        if !v.is_empty() {
            entries.push((k.to_string(), v));
        }
    };

    let mut make = rf.cstr_text(seepic_raw_normalized_make);
    if make.is_empty() {
        make = rf.cstr_text(seepic_raw_make);
    }
    let mut model = rf.cstr_text(seepic_raw_normalized_model);
    if model.is_empty() {
        model = rf.cstr_text(seepic_raw_model);
    }
    push("Make", make);
    push("Model", model);

    let lens_make = rf.cstr_text(seepic_raw_lens_make);
    let lens = rf.cstr_text(seepic_raw_lens_model);
    if !lens.is_empty() {
        let full = if lens_make.is_empty() || lens.contains(&lens_make) {
            lens
        } else {
            format!("{lens_make} {lens}")
        };
        push("Lens Model", full);
    }

    let (w, h) = rf.dims();
    if w > 0 && h > 0 {
        push("ExifImageWidth", w.to_string());
        push("ExifImageHeight", h.to_string());
    }

    unsafe {
        let iso = seepic_raw_iso(rf.ptr);
        if iso > 0.0 {
            push("ISOSpeedRatings", format!("{}", iso.round() as u64));
        }
        let shutter = seepic_raw_shutter(rf.ptr);
        if shutter > 0.0 {
            let s = if shutter < 1.0 {
                format!("1/{} s", (1.0 / shutter).round() as u64)
            } else {
                format!("{shutter:.2} s")
            };
            push("ExposureTime", s);
        }
        let aperture = seepic_raw_aperture(rf.ptr);
        if aperture > 0.0 {
            push("FNumber", format!("f/{aperture:.1}"));
        }
        let focal = seepic_raw_focal_len(rf.ptr);
        if focal > 0.0 {
            push("FocalLength", format!("{focal:.1} mm"));
        }
    }

    push("Software", rf.cstr_text(seepic_raw_software));

    if entries.is_empty() {
        None
    } else {
        Some(entries)
    }
}
