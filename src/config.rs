use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

/// 到达文件夹首/尾图片时的行为
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum NavMode {
    /// 停在边界
    Stop,
    /// 在当前文件夹内循环
    Loop,
    /// 跳到相邻（有图片的）文件夹
    NextFolder,
}

impl Default for NavMode {
    fn default() -> Self {
        Self::Loop
    }
}

/// 默认排序模式
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum SortMode {
    NameAsc,
    NameDesc,
    Newest,
    Oldest,
    Largest,
    Smallest,
}

impl Default for SortMode {
    fn default() -> Self {
        Self::NameAsc
    }
}

/// 缩略图面板位置
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum PanelPosition {
    Bottom,
    Top,
    Left,
    Right,
}

impl Default for PanelPosition {
    fn default() -> Self {
        Self::Bottom
    }
}

/// 界面主题
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    Dark,
    Light,
}

impl Default for ThemeMode {
    fn default() -> Self {
        Self::Dark
    }
}

/// 缩放/重采样滤波器（大图缩小时与“缩放到指定尺寸”使用）
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum ScaleFilter {
    Nearest,
    Bilinear,
    Bicubic,
    Lanczos3,
}

impl Default for ScaleFilter {
    fn default() -> Self {
        Self::Bicubic
    }
}

/// 应用配置：快速复制/移动的目标目录 + 偏好设置
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Config {
    /// 快速复制/移动面板的 9 个目标目录
    pub destinations: Vec<String>,
    /// 用户手动添加到侧边栏「快速访问」的目录
    pub quick_access: Vec<String>,
    /// 幻灯片间隔（秒）
    pub slideshow_secs: f32,
    /// 缩略图面板高度（像素）
    pub panel_height: f32,
    /// 是否显示缩略图面板
    pub show_panel: bool,

    // ── 常规 ──
    /// 界面语言代码（"" 表示跟随系统）
    pub language: String,
    /// 到达首/尾图片时的行为
    pub nav_mode: NavMode,
    /// 默认排序模式
    pub sort_mode: SortMode,
    /// 幻灯片是否循环
    pub slideshow_loop: bool,
    /// 缩略图面板位置
    pub panel_position: PanelPosition,
    /// 缩略图是否裁剪填满方框
    pub crop_thumbnails: bool,
    /// 图片墙单个缩略图尺寸
    pub wall_cell: f32,
    /// 窗口标题显示图片信息
    pub window_title_info: bool,
    /// 全屏时显示信息条
    pub fullscreen_info_bar: bool,
    /// 显示底部状态栏
    pub show_status_bar: bool,

    // ── 外观 ──
    /// 界面主题
    pub theme: ThemeMode,
    /// 强调色（RGB）
    pub accent_color: [u8; 3],
    /// 透明图片下方绘制棋盘格
    pub checkerboard: bool,
    /// 界面缩放系数（1.0 = 100%）
    pub ui_scale: f32,

    // ── 缩放 ──
    /// 缩放滤波器
    pub scale_filter: ScaleFilter,
    /// 平滑放大（关闭则使用最近邻）
    pub smooth_upscaling: bool,
    /// 平滑缩小（mipmap）
    pub mipmaps: bool,
    /// 缩放步长（相对模式为比例，绝对模式为倍数差）
    pub zoom_step: f32,
    /// 绝对缩放步长（否则按比例相乘）
    pub zoom_absolute: bool,

    // ── 控制 ──
    /// 滚轮直接缩放图片（关闭则滚轮切换图片、Ctrl+滚轮缩放）
    pub wheel_zooms: bool,
    /// 自定义快捷键（动作 id → 按键绑定字符串；未列出则用默认值）
    pub shortcuts: BTreeMap<String, String>,

    // ── 高级 ──
    /// JPEG 保存质量（1–100）
    pub jpeg_quality: u8,
    /// 移到回收站前确认
    pub confirm_trash: bool,
    /// 永久删除前确认
    pub confirm_delete: bool,
    /// 缩略图纹理缓存上限（张）
    pub thumb_cache_size: usize,
    /// 是否把缩略图持久化到硬盘缓存
    pub thumb_disk_cache: bool,
    /// 缩略图后台生成线程数
    pub thumb_threads: usize,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            destinations: vec![
                "C:\\WorkBuddy工作目录".into(),
                "~".into(),
                "~\\Desktop".into(),
                "~\\Downloads".into(),
                "~\\Pictures".into(),
                "~\\Documents".into(),
                "".into(),
                "".into(),
                "".into(),
            ],
            quick_access: Vec::new(),
            slideshow_secs: 3.0,
            panel_height: 120.0,
            show_panel: false,

            language: String::new(),
            nav_mode: NavMode::Loop,
            sort_mode: SortMode::NameAsc,
            slideshow_loop: true,
            panel_position: PanelPosition::Bottom,
            crop_thumbnails: false,
            wall_cell: 180.0,
            window_title_info: true,
            fullscreen_info_bar: true,
            show_status_bar: true,

            theme: ThemeMode::Dark,
            accent_color: [48, 140, 198],
            checkerboard: true,
            ui_scale: 1.0,

            scale_filter: ScaleFilter::Bicubic,
            smooth_upscaling: true,
            mipmaps: true,
            zoom_step: 0.10,
            zoom_absolute: false,

            wheel_zooms: false,
            shortcuts: BTreeMap::new(),

            jpeg_quality: 95,
            confirm_trash: true,
            confirm_delete: true,
            thumb_cache_size: 240,
            thumb_disk_cache: true,
            thumb_threads: 4,
        }
    }
}

fn config_path() -> PathBuf {
    directories::ProjectDirs::from("", "", "SeePic")
        .map(|p| p.config_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."))
        .join("config.json")
}

impl Config {
    pub fn load() -> Self {
        let path = config_path();
        fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<Self>(&s).ok())
            .map(|mut config| {
                config.sanitize();
                config
            })
            .unwrap_or_default()
    }

    /// 修正越界或非法字段（读取旧配置、手动编辑配置后都调用）
    pub fn sanitize(&mut self) {
        self.destinations.resize(9, String::new());
        self.destinations.truncate(9);
        self.quick_access.retain(|s| !s.trim().is_empty());
        self.slideshow_secs = clamp_finite(self.slideshow_secs, 0.5, 3600.0, 3.0);
        self.panel_height = clamp_finite(self.panel_height, 60.0, 320.0, 120.0);
        self.wall_cell = clamp_finite(self.wall_cell, 90.0, 320.0, 180.0);
        self.ui_scale = clamp_finite(self.ui_scale, 0.8, 1.5, 1.0);
        self.zoom_step = clamp_finite(self.zoom_step, 0.05, 1.0, 0.10);
        self.jpeg_quality = self.jpeg_quality.clamp(1, 100);
        self.thumb_cache_size = self.thumb_cache_size.clamp(32, 1024);
        self.thumb_threads = self.thumb_threads.clamp(1, 16);
    }

    pub fn save(&self) {
        let path = config_path();
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let _ = fs::write(&path, s);
        }
    }

    /// 展开 `~` 为用户主目录
    pub fn resolve_dest(&self, i: usize) -> Option<PathBuf> {
        expand_tilde(self.destinations.get(i)?)
    }

    /// 已展开并去重后的用户自定义「快速访问」目录
    pub fn quick_access_dirs(&self) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = Vec::new();
        for s in &self.quick_access {
            if let Some(p) = expand_tilde(s) {
                if p.is_dir() && !out.iter().any(|q| q == &p) {
                    out.push(p);
                }
            }
        }
        out
    }

    /// 添加一个目录到「快速访问」；已存在时返回 false
    pub fn add_quick_access(&mut self, dir: &std::path::Path) -> bool {
        if self
            .quick_access
            .iter()
            .filter_map(|s| expand_tilde(s))
            .any(|p| p == dir)
        {
            return false;
        }
        self.quick_access
            .push(dir.to_string_lossy().into_owned());
        true
    }
}

fn expand_tilde(s: &str) -> Option<PathBuf> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    if let Some(rest) = s.strip_prefix("~/").or_else(|| s.strip_prefix("~\\")) {
        Some(dirs_home()?.join(rest))
    } else if s == "~" {
        dirs_home()
    } else {
        Some(PathBuf::from(s))
    }
}

fn clamp_finite(v: f32, min: f32, max: f32, fallback: f32) -> f32 {
    if v.is_finite() {
        v.clamp(min, max)
    } else {
        fallback
    }
}

fn dirs_home() -> Option<PathBuf> {
    directories::UserDirs::new().map(|u| u.home_dir().to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_config_keeps_preferences_and_defaults_new_fields() {
        let config: Config = serde_json::from_str(r#"{"show_panel":true}"#).unwrap();
        assert!(config.show_panel);
        assert_eq!(config.panel_height, Config::default().panel_height);
        assert_eq!(config.destinations.len(), 9);
        assert_eq!(config.theme, ThemeMode::Dark);
        assert_eq!(config.nav_mode, NavMode::Loop);
        assert_eq!(config.scale_filter, ScaleFilter::Bicubic);
        assert!(config.confirm_trash);
        assert!(config.confirm_delete);
        assert!(!config.wheel_zooms);
        assert!(config.thumb_disk_cache);
        assert_eq!(config.thumb_threads, 4);
    }

    #[test]
    fn home_paths_support_both_separators() {
        let config = Config {
            destinations: vec!["~/Pictures".into(), "~\\Pictures".into()],
            ..Config::default()
        };
        let expected = dirs_home().unwrap().join("Pictures");
        assert_eq!(config.resolve_dest(0), Some(expected.clone()));
        assert_eq!(config.resolve_dest(1), Some(expected));
    }

    #[test]
    fn sanitize_clamps_out_of_range_values() {
        let mut config = Config {
            destinations: vec!["only".into()],
            slideshow_secs: 0.0,
            panel_height: 9999.0,
            wall_cell: 1.0,
            ui_scale: f32::NAN,
            zoom_step: 50.0,
            jpeg_quality: 0,
            thumb_cache_size: 0,
            thumb_threads: 0,
            ..Config::default()
        };
        config.sanitize();
        assert_eq!(config.destinations.len(), 9);
        assert_eq!(config.destinations[0], "only");
        assert_eq!(config.slideshow_secs, 0.5);
        assert_eq!(config.panel_height, 320.0);
        assert_eq!(config.wall_cell, 90.0);
        assert_eq!(config.ui_scale, 1.0);
        assert_eq!(config.zoom_step, 1.0);
        assert_eq!(config.jpeg_quality, 1);
        assert_eq!(config.thumb_cache_size, 32);
        assert_eq!(config.thumb_threads, 1);
    }

    #[test]
    fn quick_access_adds_dedupes_and_round_trips() {
        let dir = std::env::temp_dir();
        let mut config = Config::default();
        assert!(config.add_quick_access(&dir));
        assert!(!config.add_quick_access(&dir));
        let json = serde_json::to_string(&config).unwrap();
        let back: Config = serde_json::from_str(&json).unwrap();
        assert_eq!(back.quick_access.len(), 1);
        assert!(back.quick_access_dirs().iter().any(|p| p == &dir));
    }

    #[test]
    fn new_fields_round_trip_through_json() {
        let mut config = Config {
            language: "en-US".into(),
            nav_mode: NavMode::NextFolder,
            sort_mode: SortMode::Newest,
            panel_position: PanelPosition::Left,
            theme: ThemeMode::Light,
            scale_filter: ScaleFilter::Lanczos3,
            wheel_zooms: true,
            ..Config::default()
        };
        config.shortcuts.insert("next_image".into(), "N".into());
        let json = serde_json::to_string(&config).unwrap();
        let back: Config = serde_json::from_str(&json).unwrap();
        assert_eq!(back, config);
    }
}
