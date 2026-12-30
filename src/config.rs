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

/// 排序字段（与递增/递减组合成完整的排序方式）
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[serde(rename_all = "snake_case")]
pub enum SortField {
    Name,
    Modified,
    Type,
    Size,
    Created,
    Extension,
    Attributes,
    Dimensions,
    Duration,
}

impl Default for SortField {
    fn default() -> Self {
        Self::Name
    }
}

/// 排序方向
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SortDirection {
    Ascending,
    Descending,
}

impl Default for SortDirection {
    fn default() -> Self {
        Self::Ascending
    }
}

/// 分组依据（None 表示不分组）
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum GroupBy {
    None,
    Name,
    Modified,
    Type,
    Size,
    Created,
    Extension,
    Attributes,
    Dimensions,
    Duration,
}

impl Default for GroupBy {
    fn default() -> Self {
        Self::None
    }
}

/// 文件夹相对图片文件的排列位置
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum FolderOrder {
    /// 排在文件前面
    First,
    /// 排在文件后面
    Last,
}

/// 图片墙显示内容。对应 qimgv 的 Simple / Extended / Extended + Folders。
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum WallViewMode {
    Simple,
    Extended,
    ExtendedFolders,
}

impl Default for WallViewMode {
    fn default() -> Self {
        Self::ExtendedFolders
    }
}

impl Default for FolderOrder {
    fn default() -> Self {
        Self::First
    }
}

/// 排序模式（字段 + 方向）
///
/// 保留旧版配置中的 `name_asc` / `newest` / `largest` 等名称，以兼容旧 `config.json`。
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum SortMode {
    NameAsc,
    NameDesc,
    Newest,
    Oldest,
    Largest,
    Smallest,
    TypeAsc,
    TypeDesc,
    CreatedAsc,
    CreatedDesc,
    ExtensionAsc,
    ExtensionDesc,
    AttributesAsc,
    AttributesDesc,
    DimensionsAsc,
    DimensionsDesc,
    DurationAsc,
    DurationDesc,
}

impl Default for SortMode {
    fn default() -> Self {
        Self::NameAsc
    }
}

impl SortMode {
    pub fn field(self) -> SortField {
        match self {
            Self::NameAsc | Self::NameDesc => SortField::Name,
            Self::Newest | Self::Oldest => SortField::Modified,
            Self::Largest | Self::Smallest => SortField::Size,
            Self::TypeAsc | Self::TypeDesc => SortField::Type,
            Self::CreatedAsc | Self::CreatedDesc => SortField::Created,
            Self::ExtensionAsc | Self::ExtensionDesc => SortField::Extension,
            Self::AttributesAsc | Self::AttributesDesc => SortField::Attributes,
            Self::DimensionsAsc | Self::DimensionsDesc => SortField::Dimensions,
            Self::DurationAsc | Self::DurationDesc => SortField::Duration,
        }
    }

    pub fn direction(self) -> SortDirection {
        match self {
            Self::NameAsc
            | Self::Oldest
            | Self::Smallest
            | Self::TypeAsc
            | Self::CreatedAsc
            | Self::ExtensionAsc
            | Self::AttributesAsc
            | Self::DimensionsAsc
            | Self::DurationAsc => SortDirection::Ascending,
            Self::NameDesc
            | Self::Newest
            | Self::Largest
            | Self::TypeDesc
            | Self::CreatedDesc
            | Self::ExtensionDesc
            | Self::AttributesDesc
            | Self::DimensionsDesc
            | Self::DurationDesc => SortDirection::Descending,
        }
    }

    pub fn from_field_direction(field: SortField, direction: SortDirection) -> Self {
        match (field, direction) {
            (SortField::Name, SortDirection::Ascending) => Self::NameAsc,
            (SortField::Name, SortDirection::Descending) => Self::NameDesc,
            // 修改日期：递增 = 最早优先，递减 = 最新优先
            (SortField::Modified, SortDirection::Ascending) => Self::Oldest,
            (SortField::Modified, SortDirection::Descending) => Self::Newest,
            (SortField::Type, SortDirection::Ascending) => Self::TypeAsc,
            (SortField::Type, SortDirection::Descending) => Self::TypeDesc,
            // 大小：递增 = 最小优先，递减 = 最大优先
            (SortField::Size, SortDirection::Ascending) => Self::Smallest,
            (SortField::Size, SortDirection::Descending) => Self::Largest,
            (SortField::Created, SortDirection::Ascending) => Self::CreatedAsc,
            (SortField::Created, SortDirection::Descending) => Self::CreatedDesc,
            (SortField::Extension, SortDirection::Ascending) => Self::ExtensionAsc,
            (SortField::Extension, SortDirection::Descending) => Self::ExtensionDesc,
            (SortField::Attributes, SortDirection::Ascending) => Self::AttributesAsc,
            (SortField::Attributes, SortDirection::Descending) => Self::AttributesDesc,
            (SortField::Dimensions, SortDirection::Ascending) => Self::DimensionsAsc,
            (SortField::Dimensions, SortDirection::Descending) => Self::DimensionsDesc,
            (SortField::Duration, SortDirection::Ascending) => Self::DurationAsc,
            (SortField::Duration, SortDirection::Descending) => Self::DurationDesc,
        }
    }
}

/// 当前目录的完整排序设置（排序字段/方向 + 分组 + 文件夹位置）
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct SortSettings {
    pub mode: SortMode,
    pub group_by: GroupBy,
    pub folder_order: FolderOrder,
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

/// RAW 单图查看解码方式（对应 FastStone 的“查看 RAW 文件时使用”）
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum RawDecodeMode {
    /// 内嵌预览（最快）：直接解码相机写入的 JPEG/位图预览
    Embedded,
    /// 半尺寸（较快）：半分辨率去马赛克，每像素保留 2×2 感光单元颜色
    HalfSize,
    /// 实际大小（较慢）：完整 RAW 去马赛克
    FullSize,
}

impl Default for RawDecodeMode {
    fn default() -> Self {
        Self::Embedded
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

    // ── 常规 ──
    /// 界面语言代码（"" 表示跟随系统）
    pub language: String,
    /// 到达首/尾图片时的行为
    pub nav_mode: NavMode,
    /// 默认排序模式
    pub sort_mode: SortMode,
    /// 图片墙分组依据
    pub group_by: GroupBy,
    /// 文件夹排在图片前面或后面
    pub folder_order: FolderOrder,
    /// 幻灯片是否循环
    pub slideshow_loop: bool,
    /// 缩略图是否裁剪填满方框
    pub crop_thumbnails: bool,
    /// 图片墙单个缩略图尺寸
    pub wall_cell: f32,
    pub wall_scroll_factor: f32,
    /// 图片墙显示模式：仅图片、图片+文件名、图片+文件名+文件夹
    pub wall_view_mode: WallViewMode,
    /// 窗口标题显示图片信息
    pub window_title_info: bool,
    /// 全屏时显示信息条
    pub fullscreen_info_bar: bool,
    /// 显示顶部状态栏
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

    // ── RAW 解码 ──
    /// RAW 单图查看解码方式（嵌入预览 / 半尺寸 / 实际大小）
    pub raw_decode_mode: RawDecodeMode,
    /// 高质量颜色（更慢）：Bayer DCB / X-Trans 三遍插值（半尺寸与实际大小生效）
    pub raw_high_quality: bool,
    /// 自动白平衡（半尺寸与实际大小生效）
    pub raw_auto_wb: bool,
    /// 如果可能，使用相机白平衡（半尺寸与实际大小生效）
    pub raw_camera_wb: bool,
    /// 亮度（0.25–4.0，默认 1.0；半尺寸与实际大小生效）
    pub raw_brightness: f32,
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

            language: String::new(),
            nav_mode: NavMode::Loop,
            sort_mode: SortMode::NameAsc,
            group_by: GroupBy::None,
            folder_order: FolderOrder::First,
            slideshow_loop: true,
            crop_thumbnails: false,
            wall_cell: 180.0,
            wall_scroll_factor: 1.0,
            wall_view_mode: WallViewMode::ExtendedFolders,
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

            raw_decode_mode: RawDecodeMode::Embedded,
            raw_high_quality: false,
            raw_auto_wb: false,
            raw_camera_wb: true,
            raw_brightness: 1.0,
        }
    }
}

fn config_dir() -> PathBuf {
    directories::ProjectDirs::from("", "", "SeePic")
        .map(|p| p.config_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."))
}

fn config_path() -> PathBuf {
    config_dir().join("config.json")
}

fn session_path() -> PathBuf {
    config_dir().join("session.json")
}

/// 上次关闭时的浏览状态（目录与图片墙滚动位置），与偏好设置分开保存。
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct SessionState {
    pub last_dir: String,
    pub wall_scroll_offset: f32,
}

impl SessionState {
    pub fn load() -> Self {
        let mut session = fs::read_to_string(session_path())
            .ok()
            .and_then(|s| serde_json::from_str::<Self>(&s).ok())
            .unwrap_or_default();
        session.sanitize();
        session
    }

    pub fn sanitize(&mut self) {
        if self.last_dir.trim().is_empty() {
            self.last_dir.clear();
        }
        self.wall_scroll_offset = if self.wall_scroll_offset.is_finite() {
            self.wall_scroll_offset.max(0.0)
        } else {
            0.0
        };
    }

    pub fn save(&self) {
        let path = session_path();
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let _ = fs::write(&path, s);
        }
    }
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
        self.wall_cell = clamp_finite(self.wall_cell, 90.0, 320.0, 180.0);
        self.wall_scroll_factor = clamp_finite(self.wall_scroll_factor, 0.25, 4.0, 1.0);
        self.ui_scale = clamp_finite(self.ui_scale, 0.8, 1.5, 1.0);
        self.zoom_step = clamp_finite(self.zoom_step, 0.05, 1.0, 0.10);
        self.jpeg_quality = self.jpeg_quality.clamp(1, 100);
        self.thumb_cache_size = self.thumb_cache_size.clamp(32, 1024);
        self.thumb_threads = self.thumb_threads.clamp(1, 16);
        self.raw_brightness = clamp_finite(self.raw_brightness, 0.25, 4.0, 1.0);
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

    /// 当前配置对应的完整排序设置
    pub fn sort_settings(&self) -> SortSettings {
        SortSettings {
            mode: self.sort_mode,
            group_by: self.group_by,
            folder_order: self.folder_order,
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
        self.quick_access.push(dir.to_string_lossy().into_owned());
        true
    }

    /// 从「快速访问」移除一个目录；不存在时返回 false
    pub fn remove_quick_access(&mut self, dir: &std::path::Path) -> bool {
        let before = self.quick_access.len();
        self.quick_access
            .retain(|s| expand_tilde(s).map(|p| p != dir).unwrap_or(true));
        self.quick_access.len() != before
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
        // 旧版本写入的缩略图面板字段应被忽略，其余配置正常读取
        let config: Config = serde_json::from_str(
            r#"{"show_panel":true,"panel_height":300.0,"panel_position":"left","language":"zh-CN"}"#,
        )
        .unwrap();
        assert_eq!(config.language, "zh-CN");
        assert_eq!(config.destinations.len(), 9);
        assert_eq!(config.theme, ThemeMode::Dark);
        assert_eq!(config.nav_mode, NavMode::Loop);
        assert_eq!(config.group_by, GroupBy::None);
        assert_eq!(config.folder_order, FolderOrder::First);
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
        let mut back = back;
        assert!(back.remove_quick_access(&dir));
        assert!(!back.remove_quick_access(&dir));
        assert!(back.quick_access.is_empty());
    }

    #[test]
    fn new_fields_round_trip_through_json() {
        let mut config = Config {
            language: "en-US".into(),
            nav_mode: NavMode::NextFolder,
            sort_mode: SortMode::Newest,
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

    #[test]
    fn legacy_sort_mode_maps_to_fields_and_directions() {
        assert_eq!(SortMode::NameAsc.field(), SortField::Name);
        assert_eq!(SortMode::NameDesc.direction(), SortDirection::Descending);
        assert_eq!(SortMode::Newest.field(), SortField::Modified);
        assert_eq!(SortMode::Newest.direction(), SortDirection::Descending);
        assert_eq!(SortMode::Oldest.direction(), SortDirection::Ascending);
        assert_eq!(SortMode::Largest.field(), SortField::Size);
        assert_eq!(SortMode::Largest.direction(), SortDirection::Descending);
        assert_eq!(SortMode::Smallest.direction(), SortDirection::Ascending);
        for field in [
            SortField::Name,
            SortField::Modified,
            SortField::Type,
            SortField::Size,
            SortField::Created,
            SortField::Extension,
            SortField::Attributes,
            SortField::Dimensions,
            SortField::Duration,
        ] {
            for direction in [SortDirection::Ascending, SortDirection::Descending] {
                let mode = SortMode::from_field_direction(field, direction);
                assert_eq!(mode.field(), field);
                assert_eq!(mode.direction(), direction);
            }
        }
    }

    #[test]
    fn sorting_and_grouping_settings_round_trip() {
        let config = Config {
            sort_mode: SortMode::DimensionsDesc,
            group_by: GroupBy::Type,
            folder_order: FolderOrder::Last,
            ..Config::default()
        };
        let json = serde_json::to_string(&config).unwrap();
        let back: Config = serde_json::from_str(&json).unwrap();
        assert_eq!(back.sort_mode, SortMode::DimensionsDesc);
        assert_eq!(back.group_by, GroupBy::Type);
        assert_eq!(back.folder_order, FolderOrder::Last);
        // 旧版 sort_mode 名称仍可读取
        let legacy: Config =
            serde_json::from_str(r#"{"sort_mode":"largest","group_by":"size"}"#).unwrap();
        assert_eq!(legacy.sort_mode, SortMode::Largest);
        assert_eq!(legacy.group_by, GroupBy::Size);
        assert_eq!(legacy.folder_order, FolderOrder::First);
    }
}
