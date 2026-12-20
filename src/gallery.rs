use std::fs;
use std::path::{Path, PathBuf};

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
pub fn scan_dir(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(entries) = fs::read_dir(dir) {
        let mut items: Vec<PathBuf> = entries
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| p.is_file() && is_image_file(p))
            .collect();
        items.sort_by(|a, b| natural_cmp(a, b));
        out = items;
    }
    out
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
}

impl Gallery {
    pub fn new(dir: PathBuf) -> Self {
        let files = scan_dir(&dir);
        Self {
            dir,
            files,
            index: 0,
            shuffle_order: None,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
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
        self.files = scan_dir(&self.dir);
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
        }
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
        let dir = std::env::temp_dir().join(format!("seepic_rescan_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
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
        for name in ["a.png", "b.png", "c.png", "d.png"] {
            std::fs::remove_file(dir.join(name)).unwrap();
        }
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn scan_finds_common_image_extensions_case_insensitive() {
        let dir = std::env::temp_dir().join("seepic_test_scan_1234");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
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
        let dir = std::env::temp_dir().join("seepic_test_sort_1234");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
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
}
