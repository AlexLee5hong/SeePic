use crate::config::SortMode;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// 支持的图片扩展名（小写，不含点；与 Path::extension() 返回值一致）
pub const IMAGE_EXTS: &[&str] = &[
    "jpg", "jpeg", "jpe", "jfif", "png", "apng", "gif", "bmp", "dib", "webp", "tif", "tiff", "ico",
    "hdr",
];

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

/// 扫描目录中的图片文件，按文件名自然排序
#[cfg(test)]
pub fn scan_dir(dir: &Path) -> Vec<PathBuf> {
    scan_dir_sorted(dir, SortMode::NameAsc)
}

/// 按指定排序模式扫描目录中的图片文件
pub fn scan_dir_sorted(dir: &Path, mode: SortMode) -> Vec<PathBuf> {
    let mut items: Vec<PathBuf> = Vec::new();
    if let Ok(entries) = fs::read_dir(dir) {
        for e in entries.filter_map(|e| e.ok()) {
            let p = e.path();
            // 先按扩展名过滤，避免对目录/非图片文件逐个查询元数据
            if !is_image_file(&p) {
                continue;
            }
            let is_file = e
                .file_type()
                .map(|t| t.is_file())
                .unwrap_or_else(|_| p.is_file());
            if is_file {
                items.push(p);
            }
        }
        match mode {
            SortMode::NameAsc => items.sort_by(|a, b| natural_cmp(a, b)),
            SortMode::NameDesc => items.sort_by(|a, b| natural_cmp(b, a)),
            SortMode::Newest => {
                let mut keyed: Vec<(u128, PathBuf)> = items
                    .into_iter()
                    .map(|p| (modified_nanos(&p), p))
                    .collect();
                keyed.sort_by(|a, b| {
                    b.0.cmp(&a.0).then_with(|| natural_cmp(&a.1, &b.1))
                });
                items = keyed.into_iter().map(|(_, p)| p).collect();
            }
            SortMode::Oldest => {
                let mut keyed: Vec<(u128, PathBuf)> = items
                    .into_iter()
                    .map(|p| (modified_nanos(&p), p))
                    .collect();
                keyed.sort_by(|a, b| {
                    a.0.cmp(&b.0).then_with(|| natural_cmp(&a.1, &b.1))
                });
                items = keyed.into_iter().map(|(_, p)| p).collect();
            }
            SortMode::Largest => {
                let mut keyed: Vec<(u64, PathBuf)> = items
                    .into_iter()
                    .map(|p| (file_size(&p), p))
                    .collect();
                keyed.sort_by(|a, b| {
                    b.0.cmp(&a.0).then_with(|| natural_cmp(&a.1, &b.1))
                });
                items = keyed.into_iter().map(|(_, p)| p).collect();
            }
            SortMode::Smallest => {
                let mut keyed: Vec<(u64, PathBuf)> = items
                    .into_iter()
                    .map(|p| (file_size(&p), p))
                    .collect();
                keyed.sort_by(|a, b| {
                    a.0.cmp(&b.0).then_with(|| natural_cmp(&a.1, &b.1))
                });
                items = keyed.into_iter().map(|(_, p)| p).collect();
            }
        }
    }
    items
}

fn modified_nanos(path: &Path) -> u128 {
    fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

fn file_size(path: &Path) -> u64 {
    fs::metadata(path).map(|m| m.len()).unwrap_or(0)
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
fn natural_cmp(a: &Path, b: &Path) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let sa = a.file_name().and_then(|s| s.to_str()).unwrap_or("");
    let sb = b.file_name().and_then(|s| s.to_str()).unwrap_or("");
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

/// 画廊：维护当前目录、图片列表、当前索引
#[derive(Debug)]
pub struct Gallery {
    pub dir: PathBuf,
    pub files: Vec<PathBuf>,
    pub index: usize,
    /// 随机播放顺序（打乱的索引序列），None 表示顺序播放
    pub shuffle_order: Option<Vec<usize>>,
    /// 当前排序模式
    pub sort_mode: SortMode,
}

impl Gallery {
    #[cfg(test)]
    pub fn new(dir: PathBuf) -> Self {
        Self::with_sort(dir, SortMode::NameAsc)
    }

    pub fn with_sort(dir: PathBuf, sort_mode: SortMode) -> Self {
        let files = scan_dir_sorted(&dir, sort_mode);
        Self {
            dir,
            files,
            index: 0,
            shuffle_order: None,
            sort_mode,
        }
    }

    /// 更改排序模式并保持当前图片（若仍存在）
    pub fn set_sort_mode(&mut self, mode: SortMode) {
        if self.sort_mode != mode {
            self.sort_mode = mode;
            self.rescan();
        }
    }

    pub fn len(&self) -> usize {
        self.files.len()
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
    }

    /// 从文件列表重建，保持当前文件
    pub fn rescan(&mut self) {
        let cur = self.current().cloned();
        let shuffled = self.shuffle_order.take().is_some();
        self.files = scan_dir_sorted(&self.dir, self.sort_mode);
        if let Some(c) = cur {
            if let Some(pos) = self.files.iter().position(|f| f == &c) {
                self.index = pos;
                if shuffled {
                    self.toggle_shuffle();
                }
                return;
            }
        }
        if self.index >= self.files.len() {
            self.index = self.files.len().saturating_sub(1);
        }
        if shuffled {
            self.toggle_shuffle();
        }
    }

    /// 移除指定真实索引的文件（删除后调用）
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
            index: 1,
            shuffle_order: Some(vec![2, 0, 1]),
            sort_mode: SortMode::NameAsc,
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
