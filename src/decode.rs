//! 低内存图片解码：
//! - JPEG 走 zune-jpeg 的 reduced-IDCT（按目标尺寸直接缩放解码，避免分配整张原图的像素缓冲）
//! - 其它格式走 image 通用解码，超大图解码后缩到显示上限
//! - 统一输出 RGBA8 原始字节，供 egui 纹理零拷贝使用

use crate::config::ScaleFilter;
use image::imageops::FilterType;
use image::ImageReader;
use std::path::Path;
use zune_core::bytestream::ZCursor;
use zune_core::colorspace::ColorSpace;
use zune_core::options::{DecoderOptions, JpegScale};
use zune_jpeg::JpegDecoder;

/// 主图纹理最长边上限（像素）。超过则缩放解码，避免上亿像素的纹理常驻内存。
///
/// 之前是 2048：一张 6000×4000 的照片会被缩到 2250×1500（JPEG 1/8 步进里选最小的
/// ≥2048 档），2.5K/3K 屏全屏 fit 时还要再被双线性放大 1.1~1.5 倍，等于先丢掉一半
/// 以上真实像素再插值糊回去，清晰度必然不如直接按原图显示的 qimgv。提到 8192 后
/// 照片/截图基本按原分辨率（或最接近的高档位）进纹理，全屏 1:1 或靠 GPU mipmap
/// 平滑缩小，和 qimgv 观感一致；8192 也低于所有桌面 GPU 的 MAX_TEXTURE_SIZE（≥16384 或 8192）。
pub const MAX_DISPLAY_SIDE: u32 = 8192;
/// 按输出从小到大的缩放档位
const SCALES: &[JpegScale] = &[
    JpegScale::Eighth,
    JpegScale::Quarter,
    JpegScale::ThreeEighths,
    JpegScale::Half,
    JpegScale::FiveEighths,
    JpegScale::ThreeQuarters,
    JpegScale::SevenEighths,
];

/// 选出不超过 cap（且最接近 cap）的最大缩放档位。
/// 纹理最长边绝不能超过 wgpu 设备的 max_texture_dimension_2d（8192），
/// 否则 `create_texture` 会触发 wgpu 校验错误并在 `panic = "abort"` 下直接退出进程。
fn pick_scale(max_side: u32, cap: u32) -> Option<JpegScale> {
    if max_side <= cap {
        return None;
    }
    for &s in SCALES.iter().rev() {
        let out = (max_side as u64 * s.numerator() as u64).div_ceil(s.denominator() as u64);
        if out <= cap as u64 {
            return Some(s);
        }
    }
    // 极端超大图（连 1/8 档都超过 cap）：先用最小档位解码，解码后再缩小到 cap 内
    Some(JpegScale::Eighth)
}

/// 读取文件头判断是否为 JPEG（SOI + 标记 0xFF）
fn is_jpeg_file(path: &Path) -> bool {
    use std::io::Read;
    let mut head = [0u8; 3];
    match std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut head)) {
        Ok(()) => head == [0xFF, 0xD8, 0xFF],
        Err(_) => false,
    }
}

/// 用 zune-jpeg 解码 JPEG 为 RGBA（alpha=255）；按 cap 选择 reduced-IDCT 档位
/// 返回 (输出宽, 输出高, 原始宽, 原始高, RGBA 像素)
/// 用 zune-jpeg 解码 JPEG 字节为 RGBA（alpha=255）；按 cap 选择 reduced-IDCT 档位（RAW 内嵌预览复用）。
/// 返回 (输出宽, 输出高, 原始宽, 原始高, RGBA 像素)
pub(crate) fn decode_jpeg_rgba(bytes: &[u8], cap: u32) -> Result<(u32, u32, u32, u32, Vec<u8>), String> {
    let opts = DecoderOptions::default()
        .set_strict_mode(false)
        .set_max_width(usize::MAX)
        .set_max_height(usize::MAX)
        .jpeg_set_out_colorspace(ColorSpace::RGBA);
    let mut dec = JpegDecoder::new_with_options(ZCursor::new(bytes), opts);
    dec.decode_headers()
        .map_err(|e| format!("JPEG 头解析失败: {e}"))?;
    let (w, h) = dec
        .dimensions()
        .ok_or_else(|| "JPEG 尺寸未知".to_string())?;
    let max_side = w.max(h) as u32;
    if let Some(scale) = pick_scale(max_side, cap) {
        let o = dec.options().jpeg_set_scale(scale);
        dec.set_options(o);
    }
    let pixels = dec.decode().map_err(|e| format!("JPEG 解码失败: {e}"))?;
    let (ow, oh) = dec
        .output_dimensions()
        .ok_or_else(|| "JPEG 输出尺寸未知".to_string())?;
    Ok((ow as u32, oh as u32, w as u32, h as u32, pixels))
}

/// 配置里的缩放滤波器 → image crate 的滤波器
pub fn image_filter(filter: ScaleFilter) -> FilterType {
    match filter {
        ScaleFilter::Nearest => FilterType::Nearest,
        ScaleFilter::Bilinear => FilterType::Triangle,
        ScaleFilter::Bicubic => FilterType::CatmullRom,
        ScaleFilter::Lanczos3 => FilterType::Lanczos3,
    }
}

/// 主图解码：返回 (纹理宽, 纹理高, 原始宽, 原始高, RGBA 字节)。EXIF 方向在此统一应用。
/// `filter` 用于超大图按显示上限缩小时的滤波。
#[cfg(test)]
pub fn decode_for_display(
    path: &Path,
    orientation: u32,
    filter: ScaleFilter,
) -> Result<(u32, u32, u32, u32, Vec<u8>), String> {
    decode_for_display_cancellable(
        path,
        orientation,
        filter,
        None,
        crate::raw::RawDecodeParams::default(),
    )
}

/// 同 [`decode_for_display`]，但 RAW 解码可通过 `cancel` 令牌中断（快速翻图时丢弃过期解码），
/// 并按 `raw` 选择内嵌预览 / 半尺寸 / 完整尺寸解码。
pub fn decode_for_display_cancellable(
    path: &Path,
    orientation: u32,
    filter: ScaleFilter,
    cancel: Option<&crate::raw::CancelToken>,
    raw: crate::raw::RawDecodeParams,
) -> Result<(u32, u32, u32, u32, Vec<u8>), String> {
    // 相机 RAW：由 LibRaw 解码并自行处理方向，忽略传入的 EXIF Orientation
    if crate::raw::is_raw_path(path) {
        return crate::raw::decode_for_display(path, filter, cancel, raw);
    }
    if is_jpeg_file(path) {
        if let Ok(bytes) = std::fs::read(path) {
            if let Ok((w, h, ow, oh, px)) = decode_jpeg_rgba(&bytes, MAX_DISPLAY_SIDE) {
                let (w, h, px) = if w.max(h) > MAX_DISPLAY_SIDE {
                    // 兜底：任何情况下送入 GPU 的纹理边长都不超过上限
                    let raw_img = image::RgbaImage::from_raw(w, h, px)
                        .ok_or_else(|| "JPEG 像素尺寸与缓冲不匹配".to_string())?;
                    let img = image::DynamicImage::ImageRgba8(raw_img);
                    let resized = img.resize(MAX_DISPLAY_SIDE, MAX_DISPLAY_SIDE, FilterType::Triangle);
                    let rgba = resized.into_rgba8();
                    let dims = rgba.dimensions();
                    (dims.0, dims.1, rgba.into_raw())
                } else {
                    (w, h, px)
                };
                let mut px = px;
                let (tw, th) = apply_orientation_rgba(w, h, &mut px, orientation);
                // 原始尺寸同样按方向交换宽高
                let (ow, oh) = if orientation >= 5 && orientation <= 8 {
                    (oh, ow)
                } else {
                    (ow, oh)
                };
                return Ok((tw, th, ow, oh, px));
            }
            // JPEG 快速路径失败（少见的色彩空间等）→ 回退到通用解码
        }
    }

    let img = ImageReader::open(path)
        .map_err(|e| format!("无法打开: {e}"))?
        .with_guessed_format()
        .map_err(|e| format!("无法识别格式: {e}"))?
        .decode()
        .map_err(|e| format!("解码失败: {e}"))?;
    let (ow, oh) = (img.width(), img.height());
    let mut img = apply_orientation_dyn(img, orientation);
    let (ow, oh) = if orientation >= 5 && orientation <= 8 {
        (oh, ow)
    } else {
        (ow, oh)
    };
    if img.width().max(img.height()) > MAX_DISPLAY_SIDE {
        // 默认 Catmull-Rom（双三次），可在“缩放质量”中改为最近邻/双线性/Lanczos3
        img = img.resize(MAX_DISPLAY_SIDE, MAX_DISPLAY_SIDE, image_filter(filter));
    }
    let rgba = img.into_rgba8();
    let (w, h) = rgba.dimensions();
    Ok((w, h, ow, oh, rgba.into_raw()))
}

/// 缩略图解码：返回 (缩略图宽, 缩略图高, 原图宽, 原图高, RGBA 像素)，最长边不超过 `size`。
/// `size` 由显示尺寸与 DPI 决定（见 `thumbs::thumb_pixel_size`）。
pub fn decode_thumbnail_rgba(path: &Path, size: u32) -> Option<(u32, u32, u32, u32, Vec<u8>)> {
    // 相机 RAW：优先内嵌预览，无需解码传感器数据
    if crate::raw::is_raw_path(path) {
        return crate::raw::decode_thumbnail_rgba(path, size);
    }
    let size = size.clamp(32, 2048);
    let orientation = std::fs::File::open(path)
        .ok()
        .and_then(|file| {
            exif::Reader::new()
                .read_from_container(&mut std::io::BufReader::new(file))
                .ok()
        })
        .and_then(|exif| {
            exif.get_field(exif::Tag::Orientation, exif::In::PRIMARY)
                .and_then(|field| field.value.get_uint(0))
        })
        .unwrap_or(1);
    // JPEG 先按约 2× 目标尺寸做 reduced-IDCT，再平滑缩到目标尺寸，兼顾速度与质量
    let decode_cap = size.saturating_mul(2).max(512);
    if is_jpeg_file(path) {
        if let Ok(bytes) = std::fs::read(path) {
            if let Ok((w, h, ow, oh, mut px)) = decode_jpeg_rgba(&bytes, decode_cap) {
                let (w, h) = apply_orientation_rgba(w, h, &mut px, orientation);
                let (ow, oh) = if orientation >= 5 && orientation <= 8 {
                    (oh, ow)
                } else {
                    (ow, oh)
                };
                if w.max(h) <= size {
                    return Some((w, h, ow, oh, px));
                }
                let img = image::RgbaImage::from_raw(w, h, px)?;
                let thumb = image::DynamicImage::ImageRgba8(img).resize(
                    size,
                    size,
                    image::imageops::FilterType::CatmullRom,
                );
                let rgba = thumb.into_rgba8();
                let (tw, th) = rgba.dimensions();
                return Some((tw, th, ow, oh, rgba.into_raw()));
            }
        }
    }

    let reader = ImageReader::open(path).ok()?.with_guessed_format().ok()?;
    let img = apply_orientation_dyn(reader.decode().ok()?, orientation);
    let (ow, oh) = (img.width(), img.height());
    let (ow, oh) = if orientation >= 5 && orientation <= 8 {
        (oh, ow)
    } else {
        (ow, oh)
    };
    let thumb = img.thumbnail(size, size);
    let rgba = thumb.into_rgba8();
    let (w, h) = rgba.dimensions();
    Some((w, h, ow, oh, rgba.into_raw()))
}

// ── 方向变换（直接操作 RGBA 原始字节，避免 DynamicImage 额外拷贝） ──

/// 方向变换（直接操作 RGBA 原始字节，避免 DynamicImage 额外拷贝）
pub(crate) fn apply_orientation_rgba(w: u32, h: u32, data: &mut Vec<u8>, orientation: u32) -> (u32, u32) {
    let (mut w, mut h) = (w as usize, h as usize);
    match orientation {
        2 => flip_h(w, h, data),
        3 => rotate180(w, h, data),
        4 => flip_v(w, h, data),
        5 => {
            let (nw, nh) = rotate90(w, h, data);
            w = nw;
            h = nh;
            flip_v(w, h, data);
        }
        6 => {
            let (nw, nh) = rotate90(w, h, data);
            w = nw;
            h = nh;
        }
        7 => {
            let (nw, nh) = rotate270(w, h, data);
            w = nw;
            h = nh;
            flip_v(w, h, data);
        }
        8 => {
            let (nw, nh) = rotate270(w, h, data);
            w = nw;
            h = nh;
        }
        _ => {}
    }
    (w as u32, h as u32)
}

fn flip_h(w: usize, h: usize, data: &mut Vec<u8>) {
    let row = w * 4;
    for y in 0..h {
        let start = y * row;
        let line = &mut data[start..start + row];
        for x in 0..w / 2 {
            let a = x * 4;
            let b = (w - 1 - x) * 4;
            for k in 0..4 {
                line.swap(a + k, b + k);
            }
        }
    }
}

fn flip_v(w: usize, h: usize, data: &mut Vec<u8>) {
    let row = w * 4;
    for y in 0..h / 2 {
        let a = y * row;
        let b = (h - 1 - y) * row;
        for k in 0..row {
            data.swap(a + k, b + k);
        }
    }
}

fn rotate180(w: usize, h: usize, data: &mut Vec<u8>) {
    let n = w * h;
    for i in 0..n / 2 {
        let a = i * 4;
        let b = (n - 1 - i) * 4;
        for k in 0..4 {
            data.swap(a + k, b + k);
        }
    }
}

/// 顺时针 90°，返回新 (宽, 高)
fn rotate90(w: usize, h: usize, data: &mut Vec<u8>) -> (usize, usize) {
    let mut out = vec![0u8; data.len()];
    let (nw, nh) = (h, w);
    for y in 0..h {
        for x in 0..w {
            let s = (y * w + x) * 4;
            let d = ((x * nw) + (h - 1 - y)) * 4;
            out[d..d + 4].copy_from_slice(&data[s..s + 4]);
        }
    }
    *data = out;
    (nw, nh)
}

/// 顺时针 270°（逆时针 90°），返回新 (宽, 高)
fn rotate270(w: usize, h: usize, data: &mut Vec<u8>) -> (usize, usize) {
    let mut out = vec![0u8; data.len()];
    let (nw, nh) = (h, w);
    for y in 0..h {
        for x in 0..w {
            let s = (y * w + x) * 4;
            let d = ((w - 1 - x) * nw + y) * 4;
            out[d..d + 4].copy_from_slice(&data[s..s + 4]);
        }
    }
    *data = out;
    (nw, nh)
}

fn apply_orientation_dyn(img: image::DynamicImage, orientation: u32) -> image::DynamicImage {
    match orientation {
        2 => img.fliph(),
        3 => img.rotate180(),
        4 => img.flipv(),
        5 => img.rotate90().flipv(),
        6 => img.rotate90(),
        7 => img.rotate270().flipv(),
        8 => img.rotate270(),
        _ => img,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn big_jpeg() -> Option<PathBuf> {
        let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".workbuddy/bigtest/img102.jpg");
        if p.is_file() {
            Some(p)
        } else {
            None
        }
    }

    #[test]
    fn pick_scale_never_exceeds_cap() {
        // 6400 → 上限 2048：ThreeEighths(2400) 超限，选不超过上限的 Quarter(1600)
        assert_eq!(pick_scale(6400, 2048), Some(JpegScale::Quarter));
        assert_eq!(pick_scale(2048, 2048), None);
        assert_eq!(pick_scale(1024, 2048), None);
        // 3840 → 上限 2048：Half(1920) 不超过 2048
        assert_eq!(pick_scale(3840, 2048), Some(JpegScale::Half));
    }

    #[test]
    fn jpeg_reduced_decode_respects_cap_and_is_valid_rgba() {
        let Some(p) = big_jpeg() else { return };
        let (w, h, ow, oh, px) =
            decode_for_display(&p, 1, ScaleFilter::Bicubic).expect("decode big jpeg");
        assert!(w.max(h) <= MAX_DISPLAY_SIDE, "too large: {w}x{h}");
        assert_eq!((ow, oh), (6400, 4000), "original dims preserved");
        assert_eq!(px.len(), (w * h * 4) as usize);
        assert!(
            px.chunks_exact(4).all(|c| c[3] == 255),
            "alpha must be opaque"
        );
    }

    #[test]
    fn pick_scale_large_cap_keeps_full_quality_for_photos() {
        // 24MP 照片在 8192 上限下直接全尺寸解码，不再降档
        assert_eq!(pick_scale(6000, MAX_DISPLAY_SIDE), None);
        // 上亿像素全景必须降到不超过纹理上限（8192）的最高档
        let s = pick_scale(20000, MAX_DISPLAY_SIDE).unwrap();
        let out = (20000 * s.numerator()).div_ceil(s.denominator()) as u32;
        assert!(out <= MAX_DISPLAY_SIDE, "scale output {out} exceeds cap");
        assert!(out >= MAX_DISPLAY_SIDE / 2, "scale output {out} too small");
    }

    #[test]
    fn thumbnail_decode_is_small() {
        let Some(p) = big_jpeg() else { return };
        let (w, h, ow, oh, px) = decode_thumbnail_rgba(&p, 256).expect("thumb");
        assert!(w <= 256 && h <= 256, "thumb too large: {w}x{h}");
        assert_eq!(px.len(), (w * h * 4) as usize);
        assert!(ow >= w && oh >= h, "original dims should be preserved");
        let (w2, h2, _, _, _) = decode_thumbnail_rgba(&p, 384).expect("thumb 384");
        assert!(w2 <= 384 && h2 <= 384);
        assert!(w2 >= w && h2 >= h, "larger bucket should yield larger thumb");
    }

    #[test]
    fn orientation_6_swaps_dimensions() {
        // 2x1 图，两个像素不同：A B
        let mut px = vec![
            10, 20, 30, 255, // (0,0) = A
            40, 50, 60, 255, // (1,0) = B
        ];
        let (w, h) = apply_orientation_rgba(2, 1, &mut px, 6);
        assert_eq!((w, h), (1, 2));
        // 顺时针 90°：[A B] → 竖排 [A; B]
        assert_eq!(&px[0..4], &[10, 20, 30, 255]);
        assert_eq!(&px[4..8], &[40, 50, 60, 255]);
    }

    #[test]
    fn orientation_2_3_4() {
        let base = vec![1, 1, 1, 255, 2, 2, 2, 255, 3, 3, 3, 255, 4, 4, 4, 255];
        // 2x2 rotate180 → 4,3,2,1
        let mut a = base.clone();
        apply_orientation_rgba(2, 2, &mut a, 3);
        assert_eq!(a[0], 4);
        assert_eq!(a[12], 1);
        // 2x2 flip_h → 2,1,4,3
        let mut b = base.clone();
        apply_orientation_rgba(2, 2, &mut b, 2);
        assert_eq!(b[0], 2);
        assert_eq!(b[4], 1);
        // 2x2 flip_v → 3,4,1,2
        let mut c = base.clone();
        apply_orientation_rgba(2, 2, &mut c, 4);
        assert_eq!(c[0], 3);
        assert_eq!(c[8], 1);
    }
}
