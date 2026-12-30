use crate::config::{
    Config, FolderOrder, GroupBy, NavMode, RawDecodeMode, SessionState, SortDirection, SortField,
    SortMode, WallViewMode,
};
use crate::file_ops::{self, MoveError, MoveItem};
use crate::gallery::{sibling_dir_with_images, Gallery, WallEntry};
use crate::i18n::{Lang, K};
use crate::loader::{
    image_texture_options, ImageLoadParams, ImageLoader, ImagePrefetcher, Loaded, TextureRetireQueue,
};
use crate::settings::{self, SettingsResult, SettingsUi};
use crate::shortcuts::{self, Action};
use crate::sidebar::SidebarState;
use crate::theme::{self, Palette};
use crate::thumbs::{
    thumb_pixel_size, ThumbCache, ThumbWant, PRELOAD_DELAY_SECS, PRELOAD_MARGIN_PX,
    PRELOAD_MAX_ITEMS,
};
use egui::containers::scroll_area::ScrollBarVisibility;
use egui::*;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// 适配模式
#[derive(PartialEq, Clone, Copy, Debug)]
enum FitMode {
    Window,
    Width,
    Actual,
}

/// 面板类型
#[derive(PartialEq, Clone, Copy, Debug)]
enum Panel {
    None,
    Exif,
    Help,
    Settings,
    QuickCopy,
    QuickMove,
}

/// 视图模式
#[derive(PartialEq, Clone, Copy, Debug)]
enum View {
    Gallery,
    Wall,
}

/// 编辑模式
#[derive(PartialEq, Clone, Copy, Debug)]
enum EditMode {
    None,
    Crop,
}

/// 应用内拖拽状态：把一个或多个项目拖到图片墙子文件夹卡片或侧边栏目录以移动
#[derive(Clone, Debug)]
struct InternalDrag {
    items: Vec<MoveItem>,
}

/// 图片墙空白处拖拽框选状态
#[derive(Clone, Debug)]
struct WallBand {
    /// 框选起点（相对图片墙内容左上角）
    start: Pos2,
    /// 开始框选时已有的选区（Ctrl 加选时保留，否则为空）
    base: HashSet<PathBuf>,
}

/// 图片墙中可见图片卡片的屏幕矩形与对应图片索引（用于在绘制前识别双击卡片）
#[derive(Clone, Debug)]
struct WallImageHit {
    rect: Rect,
    path: PathBuf,
    image_index: usize,
}

/// 排序菜单当前展开的子菜单
#[derive(PartialEq, Clone, Copy, Debug)]
enum SortSubmenu {
    None,
    Group,
    Folder,
}

/// 排序菜单产生的动作
#[derive(PartialEq, Clone, Copy, Debug)]
enum SortMenuAction {
    Field(SortField),
    Direction(SortDirection),
    Group(GroupBy),
    Folder(FolderOrder),
}

/// 自动检查当前目录变动的间隔（秒）
const DIR_WATCH_INTERVAL_SECS: f64 = 1.0;

const SORT_FIELDS: [SortField; 9] = [
    SortField::Name,
    SortField::Modified,
    SortField::Type,
    SortField::Size,
    SortField::Created,
    SortField::Extension,
    SortField::Attributes,
    SortField::Dimensions,
    SortField::Duration,
];

const SORT_GROUPS: [GroupBy; 10] = [
    GroupBy::None,
    GroupBy::Name,
    GroupBy::Modified,
    GroupBy::Type,
    GroupBy::Size,
    GroupBy::Created,
    GroupBy::Extension,
    GroupBy::Attributes,
    GroupBy::Dimensions,
    GroupBy::Duration,
];

/// 排序菜单与 egui 默认 Button/Body 文本保持一致（视图选项使用 12.5px）。
const SORT_MENU_FONT_SIZE: f32 = 12.5;

/// 应用主状态
pub struct App {
    gallery: Gallery,
    /// 后台目录首次扫描完成后定位的命令行/打开文件目标，或同级目录末项。
    scan_select_path: Option<PathBuf>,
    scan_select_last: bool,
    config: Config,
    lang: Lang,
    pal: Palette,
    loader: ImageLoader,
    /// 鼠标悬停时预加载全屏图片的缓存（双击打开时直接复用）
    prefetcher: ImagePrefetcher,
    /// 当前已发起过预加载的悬停路径与参数（避免每帧重复请求）
    hovered_prefetch: Option<(PathBuf, ImageLoadParams)>,
    thumbs: ThumbCache,
    sidebar_state: SidebarState,
    /// 侧边栏是否可见
    show_sidebar: bool,
    loaded: Option<Loaded>,
    /// 换图/清空时替换下来的主图纹理延迟释放队列（避免 GPU 未提交写入引用已销毁纹理）
    retired_textures: TextureRetireQueue,
    /// 帧序号：驱动退役纹理队列按“帧首 + 成功提交次数”安全释放句柄
    frame_seq: u64,
    loading: bool,
    load_error: bool,

    // 视图状态
    fit_mode: FitMode,
    zoom: f32,
    pan: Vec2,
    fullscreen: bool,
    slideshow: bool,
    slideshow_timer: f32,
    panel: Panel,
    view: View,
    edit_mode: EditMode,

    // 裁剪状态（屏幕坐标）
    crop_start: Option<Pos2>,
    crop_current: Option<Pos2>,

    // 缩放对话框
    resize_width: String,
    resize_height: String,
    resize_open: bool,

    // 状态栏
    status_message: Option<String>,
    status_timer: f32,

    // 待处理动作（由事件处理设置，在主循环执行）
    pending_nav: Option<i32>,
    pending_first: bool,
    pending_last: bool,
    pending_shuffle: bool,
    pending_rotate: Option<i32>,
    pending_delete_trash: bool,
    pending_delete_perm: bool,
    pending_save: bool,
    pending_save_as: bool,
    pending_open_file: bool,
    pending_open_dir: bool,
    pending_resize: Option<(u32, u32)>,
    pending_crop: Option<Rect>,           // 像素坐标
    pending_quick: Option<(bool, usize)>, // (is_copy, dest_index)
    pending_folder_open: Option<PathBuf>,
    pending_up_dir: bool,
    /// 请求切换侧边栏可见性
    pending_toggle_sidebar: bool,

    // 缓存的屏幕尺寸
    cached_screen_size: Vec2,
    cached_pixels_per_point: f32,
    /// 中央面板的实际显示区域（用于居中/裁剪坐标换算）
    viewport_rect: Rect,
    /// 图片墙视图下把当前选中缩略图滚动到可见区域
    wall_scroll_pending: bool,
    /// 启动时待恢复的上次关闭滚动位置（等待后台目录扫描完成后再应用）
    wall_restore_offset: Option<f32>,
    /// 图片墙滚动位置与方向（用于可见优先排序和预加载）
    wall_scroll_offset: Vec2,
    wall_scroll_dir: f32,
    /// 滚动停止后开始预加载的时间点（egui 时间，秒）
    wall_preload_at: f64,
    /// 本帧各视图提交的缩略图请求（绘制结束后统一提交给后台线程池）
    thumb_wants: Vec<ThumbWant>,
    /// 启动时是否已完成首帧初始化加载
    startup_done: bool,
    /// 下次自动检查当前目录变动的时间（egui 时间，秒）
    dir_watch_at: f64,

    // 首选项窗口
    settings_ui: SettingsUi,
    /// 待确认的删除操作：(是否永久删除, 目标文件列表)
    confirm_delete: Option<(bool, Vec<PathBuf>)>,
    /// 上次发送给窗口的原生全屏状态（用于去重，避免重复命令触发多余 WM_SIZE）
    last_sent_fullscreen: Option<bool>,
    /// 进入/退出全屏后持续补帧的截止时间（egui 时间，秒）。
    /// Windows borderless 全屏会异步触发多轮 WM_SIZE / ResizeBuffers / WM_PAINT，
    /// 窗口态与全屏态切换期间必须保持连续提交完整画面，避免停留在未绘制的黑缓冲上。
    fullscreen_settle_until: f64,
    /// 全屏左键平移是否已解锁（双击进入全屏后需先松开左键，避免残余按键位移触发平移偏移）。
    primary_pan_armed: bool,
    /// Windows 自定义闭合小手光标（winit 默认 Grabbing 在四向箭头上，参考 qimgv 改为抓握手型）。
    #[cfg(windows)]
    win_cursor: Option<crate::win_cursor::ClosedHandCursor>,
    /// 解码等待期间使用的目标图片缩略图占位纹理（避免全屏黑底 spinner）。
    loading_placeholder: Option<TextureHandle>,
    /// 图片布局使用的视口矩形（全屏期间对齐目标显示器尺寸，消除过渡帧黑边跳变）。
    image_viewport_rect: Rect,
    /// 上次发送给窗口标题栏的文本（仅在变化时发送命令）
    last_title: String,
    /// 右上角排序菜单是否展开
    sort_menu_open: bool,
    /// 排序菜单展开的子菜单
    sort_submenu: SortSubmenu,
    /// 图片墙视图模式菜单是否展开
    wall_view_menu_open: bool,
    /// 排序按钮屏幕矩形（用于菜单定位与点击外部关闭）
    sort_button_rect: Rect,
    /// 最近一次从图片墙拖出文件的结束时间（用于忽略拖回自身窗口产生的 dropped_files）
    drag_out_ended: Option<std::time::Instant>,
    /// 本帧请求拖出的路径列表（在帧末执行 OLE 拖拽，避免打断界面布局）
    pending_drag_out: Option<Vec<PathBuf>>,
    /// 应用内拖拽状态（拖到子文件夹或侧边栏目录以移动文件/文件夹）
    internal_drag: Option<InternalDrag>,
    /// 当前鼠标悬停的有效放置目标目录
    drag_drop_target: Option<PathBuf>,
    /// 图片墙多选中的路径集合（图片与子文件夹）
    wall_selection: HashSet<PathBuf>,
    /// Shift 连选的锚点路径
    wall_selection_anchor: Option<PathBuf>,
    /// 图片墙空白处框选状态
    wall_band: Option<WallBand>,
    /// 上一帧渲染出的可见图片卡片命中区域（最新一帧的布局，用于提前识别双击）
    wall_image_hits: Vec<WallImageHit>,
}

impl App {
    pub fn new(initial_path: Option<String>) -> Self {
        let mut config = Config::load();
        // 清理配置文件中被固定键占用或相互冲突的自定义快捷键
        shortcuts::sanitize_config(&mut config);
        let lang = Lang::from_config(&config.language);
        let pal = Palette::from_config(&config);
        // 未通过命令行显式指定路径时，恢复上次关闭的目录和滚动位置。
        let session = SessionState::load();
        let restore_session = initial_path.is_none()
            && !session.last_dir.is_empty()
            && Path::new(&session.last_dir).is_dir();
        let (dir, file) = if restore_session {
            (PathBuf::from(&session.last_dir), None)
        } else {
            resolve_initial_path(initial_path.as_deref())
        };
        let wall_restore_offset = restore_session.then_some(session.wall_scroll_offset);
        let mut gallery = Gallery::background(dir, config.sort_settings());
        if let Some(f) = &file {
            if let Some(pos) = gallery.files.iter().position(|p| p == f) {
                gallery.index = pos;
            }
        }
        // 命令行直接指定图片文件 → 打开单图视图；否则默认显示图片墙
        let initial_view = if file.is_some() {
            View::Gallery
        } else {
            View::Wall
        };
        let thumbs = ThumbCache::new(
            config.thumb_cache_size,
            config.thumb_threads,
            config.thumb_disk_cache,
        );

        let mut app = Self {
            gallery,
            scan_select_path: file,
            scan_select_last: false,
            config,
            lang,
            pal,
            loader: ImageLoader::new(),
            prefetcher: ImagePrefetcher::new(),
            hovered_prefetch: None,
            thumbs,
            sidebar_state: SidebarState::default(),
            show_sidebar: true,
            loaded: None,
            retired_textures: TextureRetireQueue::new(),
            frame_seq: 0,
            loading: false,
            load_error: false,
            fit_mode: FitMode::Window,
            zoom: 1.0,
            pan: Vec2::ZERO,
            fullscreen: false,
            slideshow: false,
            slideshow_timer: 0.0,
            panel: Panel::None,
            view: initial_view,
            edit_mode: EditMode::None,
            crop_start: None,
            crop_current: None,
            resize_width: String::new(),
            resize_height: String::new(),
            resize_open: false,
            status_message: None,
            status_timer: 0.0,
            pending_nav: None,
            pending_first: false,
            pending_last: false,
            pending_shuffle: false,
            pending_rotate: None,
            pending_delete_trash: false,
            pending_delete_perm: false,
            pending_save: false,
            pending_save_as: false,
            pending_open_file: false,
            pending_open_dir: false,
            pending_resize: None,
            pending_crop: None,
            pending_quick: None,
            pending_folder_open: None,
            pending_up_dir: false,
            pending_toggle_sidebar: false,
            cached_screen_size: Vec2::ZERO,
            cached_pixels_per_point: 0.0,
            viewport_rect: Rect::from_min_max(pos2(0.0, 0.0), pos2(800.0, 600.0)),
            wall_scroll_pending: false,
            wall_restore_offset,
            wall_scroll_offset: Vec2::new(0.0, wall_restore_offset.unwrap_or(0.0)),
            wall_scroll_dir: 0.0,
            wall_preload_at: f64::INFINITY,
            thumb_wants: Vec::new(),
            startup_done: false,
            dir_watch_at: 0.0,
            settings_ui: SettingsUi::default(),
            confirm_delete: None,
            last_sent_fullscreen: Some(false),
            fullscreen_settle_until: 0.0,
            primary_pan_armed: true,
            #[cfg(windows)]
            win_cursor: None,
            loading_placeholder: None,
            image_viewport_rect: Rect::from_min_max(pos2(0.0, 0.0), pos2(800.0, 600.0)),
            last_title: String::new(),
            sort_menu_open: false,
            sort_submenu: SortSubmenu::None,
            wall_view_menu_open: false,
            sort_button_rect: Rect::NOTHING,
            drag_out_ended: None,
            pending_drag_out: None,
            internal_drag: None,
            drag_drop_target: None,
            wall_selection: HashSet::new(),
            wall_selection_anchor: None,
            wall_band: None,
            wall_image_hits: Vec::new(),
        };
        app.last_title = app.window_title();
        app
    }

    /// 已加载的配置（主题初始化等使用）
    pub fn config(&self) -> &Config {
        &self.config
    }

    /// 窗口标题（根据设置决定是否附带当前图片/目录信息）
    pub fn window_title(&self) -> String {
        let base = self.lang.tr(K::AppTitle);
        if !self.config.window_title_info {
            return base.to_string();
        }
        if self.view == View::Gallery {
            if let Some(l) = &self.loaded {
                let name = l
                    .path
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default();
                if !name.is_empty() {
                    return format!(
                        "{} ({}/{}) - {}",
                        name,
                        self.gallery.index + 1,
                        self.gallery.len().max(1),
                        base
                    );
                }
            }
        }
        let dir_name = self
            .gallery
            .dir
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| self.gallery.dir.display().to_string());
        if dir_name.is_empty() {
            return base.to_string();
        }
        format!("{} ({}) - {}", dir_name, self.gallery.len(), base)
    }

    fn load_params(&self) -> ImageLoadParams {
        ImageLoadParams {
            scale_filter: self.config.scale_filter,
            smooth_upscaling: self.config.smooth_upscaling,
            mipmaps: self.config.mipmaps,
            raw: self.raw_params(),
        }
    }

    fn raw_params(&self) -> crate::raw::RawDecodeParams {
        crate::raw::RawDecodeParams {
            mode: self.config.raw_decode_mode,
            high_quality: self.config.raw_high_quality,
            auto_wb: self.config.raw_auto_wb,
            camera_wb: self.config.raw_camera_wb,
            brightness: self.config.raw_brightness,
        }
    }

    fn thumb_texture_options(&self) -> TextureOptions {
        image_texture_options(self.config.smooth_upscaling, self.config.mipmaps)
    }

    /// 加载当前图片
    fn load_current(&mut self, cc: &Context) {
        let path = match self.gallery.current() {
            Some(p) => p.clone(),
            None => {
                self.replace_loaded(None);
                self.loading = false;
                self.load_error = false;
                return;
            }
        };
        let params = self.load_params();
        // 悬停时已经预加载好全屏纹理：直接切换，避免解码等待和先显示低清图的拉伸感
        if let Some(loaded) = self.prefetcher.take(&path, params) {
            self.replace_loaded(Some(loaded));
            self.set_loading_placeholder(None);
            self.loading = false;
            self.load_error = false;
            self.reset_view_state();
            cc.request_repaint();
            return;
        }
        // 准备目标图片已缓存的缩略图作为解码期占位（解码完成后直接替换为高清纹理）
        let placeholder = self.thumbs.peek_any(&path);
        self.set_loading_placeholder(placeholder);
        self.loading = true;
        self.load_error = false;
        self.loader.request(path, cc.clone(), params);
        self.reset_view_state();
    }

    /// 替换当前主图纹理；旧纹理放入延迟释放队列，避免在 GPU 尚未完成提交时销毁
    fn replace_loaded(&mut self, next: Option<Loaded>) {
        if let Some(old) = std::mem::replace(&mut self.loaded, next) {
            self.retired_textures.push(old.texture);
        }
    }

    /// 替换解码期占位缩略图：旧句柄同样走延迟释放，绝不在绘制之后当场 drop
    fn set_loading_placeholder(&mut self, next: Option<TextureHandle>) {
        if let Some(old) = std::mem::replace(&mut self.loading_placeholder, next) {
            self.retired_textures.push(old);
        }
    }

    fn reset_view_state(&mut self) {
        self.zoom = 1.0;
        self.pan = Vec2::ZERO;
        self.fit_mode = FitMode::Window;
        self.crop_start = None;
        self.crop_current = None;
    }

    /// 正在等待主加载器时，如果同路径的悬停预加载结果先完成，直接切换显示
    fn adopt_prefetched_if_loading(&mut self, cc: &Context) {
        if self.view != View::Gallery || !self.loading {
            return;
        }
        let Some(path) = self.gallery.current().cloned() else {
            return;
        };
        let params = self.load_params();
        if let Some(loaded) = self.prefetcher.take(&path, params) {
            self.replace_loaded(Some(loaded));
            self.set_loading_placeholder(None);
            self.loading = false;
            self.load_error = false;
            cc.request_repaint();
        }
    }

    /// 图片墙悬停项变化时提交全屏预加载；离开卡片时允许再次进入重新触发
    fn update_hover_prefetch(&mut self, hovered: Option<PathBuf>, cc: &Context) {
        let params = self.load_params();
        let key = hovered.map(|p| (p, params));
        if self.hovered_prefetch == key {
            return;
        }
        self.hovered_prefetch = key.clone();
        if let Some((path, params)) = key {
            let already_loaded = self
                .loaded
                .as_ref()
                .is_some_and(|loaded| loaded.path == path);
            // RAW 在“内嵌预览/半尺寸”档位下解码快，悬停预加载让双击秒开；
            // “实际大小”全分辨率去马赛克仍较耗时，不在悬停时预加载。
            let raw_prefetch_ok = !matches!(
                self.config.raw_decode_mode,
                RawDecodeMode::FullSize
            );
            if !already_loaded
                && (!crate::raw::is_raw_path(&path) || raw_prefetch_ok)
            {
                self.prefetcher.request(path, cc.clone(), params);
            }
        }
    }

    /// 轮询加载结果
    fn poll_loader(&mut self, cc: &Context) {
        match self.loader.poll(cc) {
            Some(loaded) => {
                if self.view != View::Gallery || self.gallery.current() != Some(&loaded.path) {
                    // poll 内已经为本帧创建了 GPU 纹理（delta.set 已记录），此处若直接 drop
                    // 会造成同一帧 set + free 导致 Queue::submit 致命校验失败，必须延迟释放。
                    self.retired_textures.push(loaded.texture);
                    return;
                }
                self.replace_loaded(Some(loaded));
                self.set_loading_placeholder(None);
                self.loading = false;
                self.load_error = false;
                cc.request_repaint();
            }
            None => {
                // 有请求但没拿到结果：检查是否加载失败（loader 内部已打印日志）
                if self.loading && self.loader.failed() {
                    self.loading = false;
                    self.load_error = true;
                    self.replace_loaded(None);
                    cc.request_repaint();
                }
            }
        }
    }

    /// 设置适配模式
    fn set_fit_mode(&mut self, mode: FitMode) {
        self.fit_mode = mode;
        if mode == FitMode::Actual {
            self.zoom = 1.0;
        }
        self.pan = Vec2::ZERO;
    }

    // ───────────────────────────── 状态消息 ─────────────────────────────

    fn set_status_text(&mut self, msg: String) {
        self.status_message = Some(msg);
        self.status_timer = 3.0;
    }

    fn set_status(&mut self, key: K) {
        let msg = self.lang.tr(key).to_string();
        self.set_status_text(msg);
    }

    fn set_status_args(&mut self, key: K, args: &[(&str, &str)]) {
        let msg = self.lang.tr_args(key, args);
        self.set_status_text(msg);
    }

    fn set_status_err(&mut self, key: K, err: &str) {
        let msg = self.lang.tr_args(key, &[("err", err)]);
        self.set_status_text(msg);
    }

    // ───────────────────────────── 图片墙多选 ─────────────────────────────

    /// 把图片墙选区同步为当前图片（打开目录、从单图返回图片墙时使用）
    fn sync_wall_selection_to_current(&mut self) {
        self.wall_selection.clear();
        self.wall_selection_anchor = None;
        if let Some(current) = self.gallery.current().cloned() {
            self.wall_selection.insert(current.clone());
            self.wall_selection_anchor = Some(current);
        }
    }

    fn clear_wall_selection(&mut self) {
        self.wall_selection.clear();
        self.wall_selection_anchor = None;
    }

    fn select_only_wall(&mut self, path: &Path) {
        self.wall_selection.clear();
        self.wall_selection.insert(path.to_path_buf());
        self.wall_selection_anchor = Some(path.to_path_buf());
    }

    fn toggle_wall_selection(&mut self, path: &Path) {
        if !self.wall_selection.remove(path) {
            self.wall_selection.insert(path.to_path_buf());
        }
        self.wall_selection_anchor = Some(path.to_path_buf());
    }

    /// Shift 连选：从锚点到点击项（按图片墙显示顺序，跨分组连续）选中一段。
    fn select_wall_range(&mut self, clicked: &Path, additive: bool) {
        let items = self.gallery.wall_items();
        let Some(clicked_idx) = items.iter().position(|e| e.path == clicked) else {
            return;
        };
        let anchor_idx = self
            .wall_selection_anchor
            .as_ref()
            .and_then(|anchor| items.iter().position(|e| &e.path == anchor));
        if self.wall_selection_anchor.is_none() {
            self.wall_selection_anchor = Some(clicked.to_path_buf());
        }
        let start = anchor_idx.unwrap_or(clicked_idx);
        let (lo, hi) = if start <= clicked_idx {
            (start, clicked_idx)
        } else {
            (clicked_idx, start)
        };
        let paths: Vec<PathBuf> = items[lo..=hi].iter().map(|e| e.path.clone()).collect();
        if !additive {
            self.wall_selection.clear();
        }
        self.wall_selection.extend(paths);
    }

    fn select_all_wall(&mut self) {
        let paths: Vec<PathBuf> = self
            .gallery
            .wall_items()
            .iter()
            .map(|e| e.path.clone())
            .collect();
        self.wall_selection = paths.into_iter().collect();
        self.wall_selection_anchor = self.gallery.wall_items().first().map(|e| e.path.clone());
    }

    /// 丢弃已不在当前目录图片墙中的选区路径
    fn prune_wall_selection(&mut self) {
        let valid: HashSet<PathBuf> = self
            .gallery
            .wall_items()
            .iter()
            .map(|e| e.path.clone())
            .collect();
        self.wall_selection.retain(|p| valid.contains(p));
        if self
            .wall_selection_anchor
            .as_ref()
            .is_some_and(|anchor| !valid.contains(anchor))
        {
            self.wall_selection_anchor = None;
        }
    }

    /// 按图片墙显示顺序返回当前选中的项目（供拖拽/删除使用）
    fn selected_wall_items(&self) -> Vec<MoveItem> {
        self.gallery
            .wall_items()
            .iter()
            .filter(|entry| self.wall_selection.contains(&entry.path))
            .map(|entry| MoveItem {
                path: entry.path.clone(),
                is_dir: entry.is_dir,
            })
            .collect()
    }

    // ───────────────────────────── 目录与导航 ─────────────────────────────

    /// 打开目录（默认进入图片墙视图）
    fn open_directory(&mut self, dir: PathBuf) {
        self.internal_drag = None;
        self.drag_drop_target = None;
        self.wall_band = None;
        self.gallery = Gallery::background(dir, self.config.sort_settings());
        self.scan_select_path = None;
        self.scan_select_last = false;
        self.sync_wall_selection_to_current();
        self.slideshow = false;
        self.slideshow_timer = 0.0;
        self.view = View::Wall;
        self.replace_loaded(None);
        self.set_loading_placeholder(None);
        self.loading = false;
        self.load_error = false;
        self.edit_mode = EditMode::None;
        self.crop_start = None;
        self.crop_current = None;
        self.zoom = 1.0;
        self.pan = Vec2::ZERO;
        self.fit_mode = FitMode::Window;
        self.wall_scroll_pending = false;
        self.wall_restore_offset = None;
        self.sort_menu_open = false;
        self.sort_submenu = SortSubmenu::None;
        self.wall_image_hits.clear();
        self.reset_thumb_scroll();
    }

    /// 保存关闭时的目录与图片墙滚动位置，供下次无命令行参数启动时恢复。
    fn save_session(&self) {
        let offset = self
            .wall_restore_offset
            .unwrap_or(self.wall_scroll_offset.y)
            .max(0.0);
        SessionState {
            last_dir: self.gallery.dir.to_string_lossy().into_owned(),
            wall_scroll_offset: offset,
        }
        .save();
    }

    /// 切换目录后重置缩略图滚动/预加载状态，并允许重试之前失败的文件。
    /// 预加载先保持未启用（INFINITY），只有真正发生滚动后才在停止后启动，
    /// 避免启动/切换目录时立刻把视口外大片缩略图加入后台队列拖慢首屏。
    fn reset_thumb_scroll(&mut self) {
        self.wall_scroll_offset = Vec2::ZERO;
        self.wall_scroll_dir = 0.0;
        self.wall_preload_at = f64::INFINITY;
        self.thumbs.clear_failed();
        self.prefetcher.clear();
        self.hovered_prefetch = None;
    }

    /// 检查当前目录是否有外部增删改；有变化时自动刷新图片墙与单图视图。
    fn poll_directory_changes(&mut self, cc: &Context) {
        let was_empty = self.gallery.files.is_empty() && self.gallery.folders.is_empty();
        let Some(changed) = self.gallery.poll_scan() else {
            return;
        };
        if let Some(path) = self.scan_select_path.take() {
            self.gallery.select_path(&path);
        }
        if self.scan_select_last {
            self.gallery.last();
            self.scan_select_last = false;
        }
        if was_empty {
            self.sync_wall_selection_to_current();
        }
        self.prune_wall_selection();
        self.wall_band = None;
        for path in &changed {
            self.thumbs.invalidate(path);
        }
        self.prefetcher.clear();
        self.hovered_prefetch = None;
        if self
            .loaded
            .as_ref()
            .is_some_and(|l| changed.iter().any(|p| p == &l.path))
        {
            self.replace_loaded(None);
        }
        if self.view == View::Gallery {
            let current = self.gallery.current().cloned();
            let needs_reload = match current {
                None => self.loaded.is_some() || self.loading || self.load_error,
                Some(path) => {
                    let current_changed = changed.iter().any(|p| p == &path);
                    match &self.loaded {
                        Some(loaded) => loaded.path != path || current_changed,
                        None if current_changed => true,
                        None if self.loading => self.loader.wanted() != Some(path.as_path()),
                        None => true,
                    }
                }
            };
            if needs_reload {
                self.load_current(cc);
            }
        }
        cc.request_repaint();
    }

    /// 切换到同级的另一个目录（保持当前视图和幻灯片状态）
    fn replace_directory(&mut self, dir: PathBuf, select_last: bool, cc: &Context) {
        let mut gallery = Gallery::background(dir, self.config.sort_settings());
        self.scan_select_path = None;
        self.scan_select_last = select_last;
        if select_last && !gallery.files.is_empty() {
            gallery.last();
        }
        let was_gallery = self.view == View::Gallery;
        self.gallery = gallery;
        self.internal_drag = None;
        self.drag_drop_target = None;
        self.wall_band = None;
        self.sync_wall_selection_to_current();
        self.replace_loaded(None);
        self.set_loading_placeholder(None);
        self.loading = false;
        self.load_error = false;
        self.edit_mode = EditMode::None;
        self.crop_start = None;
        self.crop_current = None;
        self.zoom = 1.0;
        self.pan = Vec2::ZERO;
        self.fit_mode = FitMode::Window;
        self.wall_scroll_pending = true;
        self.wall_restore_offset = None;
        self.wall_image_hits.clear();
        self.reset_thumb_scroll();
        if was_gallery {
            self.load_current(cc);
        }
    }

    /// 切换到当前目录里的上/下一张（索引步进）
    fn step_image(&mut self, delta: i32, cc: &Context) {
        if delta > 0 {
            self.gallery.next();
        } else if delta < 0 {
            self.gallery.prev();
        } else {
            return;
        }
        self.after_index_jump(cc);
    }

    fn after_index_jump(&mut self, cc: &Context) {
        if self.view == View::Gallery {
            self.load_current(cc);
        } else {
            self.wall_scroll_pending = true;
        }
    }

    /// 按「到达边界时的行为」设置导航；`from_slideshow` 为 true 时受“循环播放幻灯片”控制。
    fn navigate(&mut self, delta: i32, cc: &Context, from_slideshow: bool) {
        if delta == 0 || self.gallery.files.is_empty() {
            return;
        }
        let n = self.gallery.len() as i32;
        let idx = self.gallery.index as i32;
        let target = idx + delta;
        if target >= 0 && target < n {
            self.step_image(delta, cc);
            return;
        }
        if from_slideshow && !self.config.slideshow_loop {
            self.slideshow = false;
            self.slideshow_timer = 0.0;
            return;
        }
        match self.config.nav_mode {
            NavMode::Stop => {}
            NavMode::Loop => self.step_image(delta, cc),
            NavMode::NextFolder => {
                if let Some(dir) = sibling_dir_with_images(&self.gallery.dir, delta) {
                    self.replace_directory(dir, delta < 0, cc);
                }
            }
        }
    }

    /// 打开单图视图（当前选中项）；图片未变化时保留已加载内容
    fn open_single(&mut self, cc: &Context) {
        self.view = View::Gallery;
        self.sort_menu_open = false;
        self.sort_submenu = SortSubmenu::None;
        let need_load = match &self.loaded {
            Some(l) => Some(&l.path) != self.gallery.current(),
            None => true,
        };
        if need_load {
            // 从图片墙打开新图片时，若已有的是上一张旧图，先用目标图的缩略图占位，
            // 避免先闪现一张无关旧图再切换。翻页导航不走 open_single，仍保留旧图。
            self.replace_loaded(None);
            self.load_current(cc);
        }
    }

    /// 切换全屏并立即排队原生窗口命令。
    ///
    /// eframe 会在本帧绘制完成后（`paint_and_update_textures` 之后）统一执行
    /// `ViewportCommand::Fullscreen`。本帧 UI 已切到全屏布局、且图片按目标显示器
    /// 尺寸布局好，因此原生窗口调整时无需先画一张尺寸不匹配的中间帧，也不会多等一帧。
    fn set_fullscreen(&mut self, fullscreen: bool, ctx: &Context) {
        self.primary_pan_armed = false;
        self.fullscreen = fullscreen;
        let now = ctx.input(|i| i.time);
        self.fullscreen_settle_until = self.fullscreen_settle_until.max(now + 0.45);
        if self.last_sent_fullscreen != Some(fullscreen) {
            self.last_sent_fullscreen = Some(fullscreen);
            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(fullscreen));
        }
        ctx.request_repaint();
    }

    /// 计算图片布局视口：全屏（含原生窗口尚未完成重配的过渡期）始终按目标显示器的
    /// 逻辑尺寸对齐，使进入全屏的第一帧图片位置/缩放与原生全屏完成后的最终帧完全一致，
    /// 消除“先出左右黑边、再放大铺满”的画面跳变。
    fn compute_image_viewport(&self, ctx: &Context) -> Rect {
        if self.fullscreen {
            if let Some(ms) = ctx.input(|i| i.viewport().monitor_size) {
                if ms.x.is_finite() && ms.y.is_finite() && ms.x > 0.0 && ms.y > 0.0 {
                    return Rect::from_min_size(Pos2::ZERO, ms);
                }
            }
        }
        self.viewport_rect
    }

    /// 执行待处理动作
    fn run_pending(&mut self, cc: &Context) {
        if let Some(delta) = self.pending_nav.take() {
            self.navigate(delta, cc, false);
        }
        if self.pending_first {
            self.pending_first = false;
            self.gallery.first();
            self.after_index_jump(cc);
        }
        if self.pending_last {
            self.pending_last = false;
            self.gallery.last();
            self.after_index_jump(cc);
        }
        if self.pending_shuffle {
            self.pending_shuffle = false;
            self.gallery.toggle_shuffle();
            self.after_index_jump(cc);
        }
        if let Some(deg) = self.pending_rotate.take() {
            if self.view != View::Gallery {
                // 图片墙视图下忽略编辑操作
            } else if let Some(path) = self.loaded.as_ref().map(|l| l.path.clone()) {
                if crate::raw::is_raw_path(&path) {
                    self.set_status(K::StatusRawNoInplace);
                } else {
                    let quality = self.config.jpeg_quality;
                    match rotate_image_file(&path, deg, quality) {
                        Ok(()) => {
                            self.thumbs.invalidate(&path);
                            self.prefetcher.invalidate(&path);
                            self.gallery.rescan();
                            let deg_text = deg.to_string();
                            self.set_status_args(K::StatusRotated, &[("deg", &deg_text)]);
                            self.load_current(cc);
                        }
                        Err(e) => self.set_status_err(K::StatusRotateFailed, &e),
                    }
                }
            }
        }
        if self.pending_delete_trash {
            self.pending_delete_trash = false;
            if self.config.confirm_trash {
                self.request_delete(false);
            } else {
                self.delete_current(cc, false);
            }
        }
        if self.pending_delete_perm {
            self.pending_delete_perm = false;
            if self.config.confirm_delete {
                self.request_delete(true);
            } else {
                self.delete_current(cc, true);
            }
        }
        if self.pending_save {
            self.pending_save = false;
            if self.view == View::Gallery {
                self.save_image(cc);
            }
        }
        if self.pending_save_as {
            self.pending_save_as = false;
            if self.view == View::Gallery {
                self.save_as();
            }
        }
        if self.pending_open_file {
            self.pending_open_file = false;
            self.open_file_dialog(cc);
        }
        if self.pending_open_dir {
            self.pending_open_dir = false;
            self.open_containing_dir();
        }
        if let Some((w, h)) = self.pending_resize.take() {
            if self.view == View::Gallery {
                if let Some(path) = self.loaded.as_ref().map(|l| l.path.clone()) {
                    if crate::raw::is_raw_path(&path) {
                        self.set_status(K::StatusRawNoInplace);
                    } else {
                        let filter = self.config.scale_filter;
                        let quality = self.config.jpeg_quality;
                        match resize_image_file(&path, w, h, filter, quality) {
                            Ok(()) => {
                                self.thumbs.invalidate(&path);
                                self.prefetcher.invalidate(&path);
                                self.gallery.rescan();
                                let ws = w.to_string();
                                let hs = h.to_string();
                                self.set_status_args(K::StatusResized, &[("w", &ws), ("h", &hs)]);
                                self.load_current(cc);
                            }
                            Err(e) => self.set_status_err(K::StatusResizeFailed, &e),
                        }
                    }
                }
            }
        }
        if let Some(rect) = self.pending_crop.take() {
            if self.view == View::Gallery {
                if let Some(path) = self.loaded.as_ref().map(|l| l.path.clone()) {
                    if crate::raw::is_raw_path(&path) {
                        self.set_status(K::StatusRawNoInplace);
                    } else {
                        let quality = self.config.jpeg_quality;
                        match crop_image_file(&path, rect, quality) {
                            Ok(()) => {
                                self.thumbs.invalidate(&path);
                                self.prefetcher.invalidate(&path);
                                self.gallery.rescan();
                                self.set_status(K::StatusCropped);
                                self.load_current(cc);
                            }
                            Err(e) => self.set_status_err(K::StatusCropFailed, &e),
                        }
                    }
                }
            }
        }
        if let Some((is_copy, idx)) = self.pending_quick.take() {
            if is_copy {
                self.quick_copy(idx);
            } else {
                self.quick_move(idx, cc);
            }
        }
        if let Some(dir) = self.pending_folder_open.take() {
            self.open_directory(dir);
        }
        if self.pending_up_dir {
            self.pending_up_dir = false;
            if let Some(parent) = self.gallery.dir.parent() {
                let dir = parent.to_path_buf();
                self.open_directory(dir);
            }
        }
        if self.pending_toggle_sidebar {
            self.pending_toggle_sidebar = false;
            self.show_sidebar = !self.show_sidebar;
        }
    }

    // ───────────────────────────── 删除 ─────────────────────────────

    /// 当前待删除的路径列表：图片墙下为选中的项目，单图视图下为当前图片
    fn current_delete_paths(&self) -> Vec<PathBuf> {
        match self.view {
            View::Wall => self
                .selected_wall_items()
                .into_iter()
                .map(|item| item.path)
                .collect(),
            View::Gallery => self
                .loaded
                .as_ref()
                .map(|l| vec![l.path.clone()])
                .unwrap_or_default(),
        }
    }

    fn request_delete(&mut self, permanent: bool) {
        let paths = self.current_delete_paths();
        if !paths.is_empty() {
            self.confirm_delete = Some((permanent, paths));
        }
    }

    fn delete_current(&mut self, cc: &Context, permanent: bool) {
        let paths = self.current_delete_paths();
        if !paths.is_empty() {
            self.perform_delete(cc, paths, permanent);
        }
    }

    fn perform_delete(&mut self, cc: &Context, paths: Vec<PathBuf>, permanent: bool) {
        let mut deleted = 0usize;
        let mut first_err: Option<String> = None;
        let mut removed_loaded = false;
        for path in &paths {
            let is_dir = std::fs::symlink_metadata(path)
                .map(|m| m.is_dir())
                .unwrap_or(false);
            let result: Result<(), String> = if permanent {
                if is_dir {
                    std::fs::remove_dir_all(path).map_err(|e| e.to_string())
                } else {
                    std::fs::remove_file(path).map_err(|e| e.to_string())
                }
            } else {
                trash::delete(path).map_err(|e| e.to_string())
            };
            match result {
                Ok(()) => {
                    deleted += 1;
                    self.thumbs.invalidate(path);
                    self.prefetcher.invalidate(path);
                    self.wall_selection.remove(path);
                    if self.wall_selection_anchor.as_ref() == Some(path) {
                        self.wall_selection_anchor = None;
                    }
                    if let Some(parent) = path.parent() {
                        self.sidebar_state.invalidate_dir(parent);
                    }
                    if is_dir {
                        self.sidebar_state.invalidate_dir(path);
                    }
                    if self.loaded.as_ref().is_some_and(|l| l.path == *path) {
                        self.replace_loaded(None);
                        self.loading = false;
                        self.load_error = false;
                        removed_loaded = true;
                    }
                }
                Err(e) => {
                    if first_err.is_none() {
                        first_err = Some(e);
                    }
                }
            }
        }
        self.gallery.rescan();
        self.prune_wall_selection();
        if self.view == View::Gallery {
            let current = self.gallery.current().cloned();
            let loaded_same = self
                .loaded
                .as_ref()
                .is_some_and(|l| Some(&l.path) == current.as_ref());
            if removed_loaded || !loaded_same {
                self.load_current(cc);
            }
        } else {
            self.wall_scroll_pending = true;
        }
        if let Some(err) = first_err {
            self.set_status_err(K::StatusDeleteFailed, &err);
        } else if permanent {
            if deleted > 1 {
                let count = deleted.to_string();
                self.set_status_args(K::StatusDeletedMany, &[("count", &count)]);
            } else {
                self.set_status(K::StatusDeleted);
            }
        } else if deleted > 1 {
            let count = deleted.to_string();
            self.set_status_args(K::StatusTrashedMany, &[("count", &count)]);
        } else {
            self.set_status(K::StatusTrashed);
        }
        cc.request_repaint();
    }

    // ───────────────────────────── 保存 / 复制 / 移动 ─────────────────────────────

    /// 保存图片（原地覆盖）
    fn save_image(&mut self, cc: &Context) {
        if let Some(path) = self.loaded.as_ref().map(|l| l.path.clone()) {
            if crate::raw::is_raw_path(&path) {
                self.set_status(K::StatusRawNoInplace);
                return;
            }
            let quality = self.config.jpeg_quality;
            match save_image_file(&path, &path, quality) {
                Ok(()) => {
                    self.thumbs.invalidate(&path);
                    self.prefetcher.invalidate(&path);
                    self.gallery.rescan();
                    self.set_status(K::StatusSaved);
                    self.load_current(cc);
                }
                Err(e) => self.set_status_err(K::StatusSaveFailed, &e),
            }
        }
    }

    /// 另存为
    fn save_as(&mut self) {
        if let Some(path) = self.loaded.as_ref().map(|l| l.path.clone()) {
            let default_name = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("image")
                .to_string();
            let filter_name = self.lang.tr(K::FileFilterImages);
            if let Some(save_path) = rfd::FileDialog::new()
                .set_file_name(format!("{default_name}.png"))
                .add_filter(filter_name, &["png"])
                .add_filter("JPEG", &["jpg", "jpeg"])
                .add_filter("WebP", &["webp"])
                .save_file()
            {
                let quality = self.config.jpeg_quality;
                let result = if crate::raw::is_raw_path(&path) {
                    save_raw_export(&path, &save_path, quality, self.config.scale_filter)
                } else {
                    save_image_file(&path, &save_path, quality)
                };
                match result {
                    Ok(()) => {
                        let saved = save_path.display().to_string();
                        self.set_status_args(K::StatusSavedAs, &[("path", &saved)]);
                    }
                    Err(e) => self.set_status_err(K::StatusSaveAsFailed, &e),
                }
            }
        }
    }

    /// 快速复制到目标目录
    fn quick_copy(&mut self, dest_index: usize) {
        if let Some(path) = self.loaded.as_ref().map(|l| l.path.clone()) {
            match self.config.resolve_dest(dest_index) {
                Some(dest_dir) => {
                    if !dest_dir.is_dir() {
                        self.set_status(K::StatusDestMissing);
                        return;
                    }
                    let file_name = path.file_name().unwrap_or_default();
                    let dest_path = dest_dir.join(file_name);
                    match std::fs::copy(&path, &dest_path) {
                        Ok(_) => {
                            let dest = dest_path.display().to_string();
                            self.set_status_args(K::StatusCopied, &[("path", &dest)]);
                        }
                        Err(e) => self.set_status_err(K::StatusCopyFailed, &e.to_string()),
                    }
                }
                None => self.set_status(K::StatusDestUnset),
            }
        }
    }

    /// 快速移动到目标目录
    fn quick_move(&mut self, dest_index: usize, cc: &Context) {
        if let Some(path) = self.loaded.as_ref().map(|l| l.path.clone()) {
            match self.config.resolve_dest(dest_index) {
                Some(dest_dir) => {
                    if !dest_dir.is_dir() {
                        self.set_status(K::StatusDestMissing);
                        return;
                    }
                    let file_name = path.file_name().unwrap_or_default();
                    let dest_path = dest_dir.join(file_name);
                    match std::fs::rename(&path, &dest_path) {
                        Ok(()) => {
                            let dest = dest_path.display().to_string();
                            self.thumbs.invalidate(&path);
                            self.prefetcher.invalidate(&path);
                            self.wall_selection.remove(&path);
                            if let Some(parent) = path.parent() {
                                self.sidebar_state.invalidate_dir(parent);
                            }
                            self.sidebar_state.invalidate_dir(&dest_dir);
                            self.set_status_args(K::StatusMoved, &[("path", &dest)]);
                            self.gallery.rescan();
                            self.prune_wall_selection();
                            if self.loaded.as_ref().is_some_and(|l| l.path == path) {
                                self.replace_loaded(None);
                                self.loading = false;
                                self.load_error = false;
                            }
                            if self.view == View::Gallery {
                                self.load_current(cc);
                            } else {
                                self.wall_scroll_pending = true;
                            }
                        }
                        Err(e) => self.set_status_err(K::StatusMoveFailed, &e.to_string()),
                    }
                }
                None => self.set_status(K::StatusDestUnset),
            }
        }
    }

    /// 应用内拖拽：根据鼠标状态更新/结束拖拽。
    /// - 在窗口内按住：保持拖拽并显示抓取光标；
    /// - 移出窗口：交给 Windows 原生拖拽（可继续拖到资源管理器等应用）；
    /// - 在窗口内松开：悬停在有效目录上则移动，否则取消。
    fn update_internal_drag(&mut self, ctx: &Context) {
        let Some(drag) = self.internal_drag.as_ref() else {
            self.drag_drop_target = None;
            return;
        };
        let drag_items = drag.items.clone();
        let (pointer, primary_down) =
            ctx.input(|i| (i.pointer.latest_pos(), i.pointer.primary_down()));
        if primary_down {
            let inside = pointer.is_some_and(|p| ctx.screen_rect().contains(p));
            if !inside {
                // 光标离开窗口：转为系统 OLE 拖出（支持一次拖出多张）
                self.internal_drag = None;
                self.drag_drop_target = None;
                self.pending_drag_out =
                    Some(drag_items.into_iter().map(|item| item.path).collect());
                return;
            }
            let icon = if self.drag_drop_target.is_some() {
                CursorIcon::Grabbing
            } else {
                CursorIcon::Grab
            };
            ctx.set_cursor_icon(icon);
            ctx.request_repaint();
        } else {
            // 左键松开：在有效目标上移动，否则取消
            let target = self.drag_drop_target.take();
            self.internal_drag = None;
            if let Some(dest_dir) = target {
                if file_ops::can_drop_any(&drag_items, &dest_dir) {
                    self.move_items_to_dir(&drag_items, &dest_dir, ctx);
                }
            }
            ctx.request_repaint();
        }
    }

    /// 把一个或多个项目移动到目标目录并刷新界面（应用内拖拽释放后调用）。
    fn move_items_to_dir(&mut self, items: &[MoveItem], dest_dir: &Path, ctx: &Context) {
        if items.is_empty() {
            return;
        }
        let outcome = file_ops::move_items_into(items, dest_dir);
        if !outcome.moved.is_empty() {
            let mut moved_loaded = false;
            for (source, dest_path) in &outcome.moved {
                self.thumbs.invalidate(source);
                self.thumbs.invalidate(dest_path);
                self.prefetcher.invalidate(source);
                self.prefetcher.invalidate(dest_path);
                if self
                    .hovered_prefetch
                    .as_ref()
                    .is_some_and(|(p, _)| p == source)
                {
                    self.hovered_prefetch = None;
                }
                if let Some(parent) = source.parent() {
                    self.sidebar_state.invalidate_dir(parent);
                }
                self.wall_selection.remove(source);
                if self.wall_selection_anchor.as_ref() == Some(source) {
                    self.wall_selection_anchor = None;
                }
                if self.loaded.as_ref().is_some_and(|l| l.path == *source) {
                    self.replace_loaded(None);
                    self.loading = false;
                    self.load_error = false;
                    moved_loaded = true;
                }
            }
            self.sidebar_state.invalidate_dir(dest_dir);
            self.gallery.rescan();
            self.prune_wall_selection();
            if self.view == View::Gallery {
                let current = self.gallery.current().cloned();
                let loaded_same = self
                    .loaded
                    .as_ref()
                    .is_some_and(|l| Some(&l.path) == current.as_ref());
                if moved_loaded || !loaded_same {
                    self.load_current(ctx);
                }
            } else {
                self.wall_scroll_pending = true;
            }
            if outcome.failed.is_empty() {
                if outcome.moved.len() == 1 {
                    let dest = outcome.moved[0].1.display().to_string();
                    self.set_status_args(K::StatusMoved, &[("path", &dest)]);
                } else {
                    let count = outcome.moved.len().to_string();
                    let dest = dest_dir.display().to_string();
                    self.set_status_args(K::StatusMovedMany, &[("count", &count), ("path", &dest)]);
                }
            }
        }
        if let Some((source, err)) = outcome.failed.into_iter().next() {
            match err {
                MoveError::AlreadyExists => {
                    let name = source
                        .file_name()
                        .map(|s| s.to_string_lossy().to_string())
                        .unwrap_or_else(|| source.display().to_string());
                    self.set_status_args(K::StatusMoveExists, &[("name", &name)]);
                }
                MoveError::IntoItself => self.set_status(K::StatusMoveIntoSelf),
                MoveError::DestinationMissing => self.set_status(K::StatusDestMissing),
                MoveError::SameDirectory => {}
                MoveError::Io(e) => self.set_status_err(K::StatusMoveFailed, &e),
            }
        }
        ctx.request_repaint();
    }

    /// 打开所在目录
    fn open_containing_dir(&mut self) {
        if let Some(dir) = self
            .loaded
            .as_ref()
            .and_then(|l| l.path.parent())
            .map(|p| p.to_path_buf())
        {
            if let Err(e) = open::that(&dir) {
                self.set_status_err(K::StatusOpenDirFailed, &e.to_string());
            }
        }
    }

    /// 打开单个图片文件：以所在目录重建画廊、选中该文件并切到单图视图
    fn open_path_as_single(&mut self, path: PathBuf, cc: &Context) {
        let Some(parent) = path.parent().map(Path::to_path_buf) else {
            return;
        };
        self.gallery = Gallery::background(parent, self.config.sort_settings());
        self.scan_select_path = Some(path.clone());
        self.scan_select_last = false;
        if let Some(pos) = self.gallery.files.iter().position(|p| p == &path) {
            self.gallery.index = pos;
        }
        self.internal_drag = None;
        self.drag_drop_target = None;
        self.wall_band = None;
        self.sync_wall_selection_to_current();
        self.view = View::Gallery;
        self.slideshow = false;
        self.slideshow_timer = 0.0;
        self.replace_loaded(None);
        self.loading = false;
        self.load_error = false;
        self.edit_mode = EditMode::None;
        self.crop_start = None;
        self.crop_current = None;
        self.zoom = 1.0;
        self.pan = Vec2::ZERO;
        self.fit_mode = FitMode::Window;
        self.sort_menu_open = false;
        self.sort_submenu = SortSubmenu::None;
        self.wall_scroll_pending = false;
        self.wall_restore_offset = None;
        self.reset_thumb_scroll();
        self.load_current(cc);
    }

    /// 打开文件对话框
    fn open_file_dialog(&mut self, cc: &Context) {
        let filter_name = self.lang.tr(K::FileFilterImages);
        if let Some(path) = rfd::FileDialog::new()
            .add_filter(filter_name, crate::gallery::IMAGE_EXTS)
            .pick_file()
        {
            self.open_path_as_single(path, cc);
        }
    }

    /// 处理从资源管理器等拖入窗口的文件/目录（由 eframe 的 dropped_files 提供）
    fn handle_dropped_files(&mut self, cc: &Context) {
        // 从图片墙拖出的文件若被拖回本窗口，winit 会把它当成外部拖入；
        // 短时间内忽略，避免误触发“打开图片”。
        if self
            .drag_out_ended
            .is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(400))
        {
            cc.input_mut(|i| {
                i.raw.dropped_files.clear();
                i.raw.hovered_files.clear();
            });
            return;
        }
        let dropped: Vec<PathBuf> = cc.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        if dropped.is_empty() {
            return;
        }
        // 优先打开拖入的目录，其次图片；都不匹配时给出不支持提示
        if let Some(dir) = dropped.iter().find(|p| p.is_dir()).cloned() {
            if dir == self.gallery.dir && self.view == View::Wall {
                self.gallery.rescan();
                self.prune_wall_selection();
            } else {
                self.open_directory(dir);
            }
            cc.request_repaint();
            return;
        }
        if let Some(image) = dropped
            .iter()
            .find(|p| crate::gallery::is_image_file(p))
            .cloned()
        {
            if self.view == View::Gallery && self.loaded.as_ref().is_some_and(|l| l.path == image) {
                return;
            }
            self.open_path_as_single(image, cc);
            cc.request_repaint();
            return;
        }
        let path = &dropped[0];
        let name = path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| path.display().to_string());
        self.set_status_args(K::StatusDropUnsupported, &[("name", &name)]);
    }

    /// 完成一次拖出：重置鼠标状态；若文件被目标应用移走则刷新当前目录
    fn finish_drag_out(
        &mut self,
        ctx: &Context,
        paths: &[PathBuf],
        outcome: crate::dragdrop::DragOutcome,
    ) {
        self.drag_out_ended = Some(std::time::Instant::now());
        // 拖拽期间鼠标松开事件可能被 OLE 模态循环吞掉，重置避免卡片保持“拖动中”
        ctx.input_mut(|i| {
            i.pointer = PointerState::default();
        });
        if outcome.moved {
            for path in paths {
                self.thumbs.invalidate(path);
                self.prefetcher.invalidate(path);
                self.wall_selection.remove(path);
                if self.wall_selection_anchor.as_ref() == Some(path) {
                    self.wall_selection_anchor = None;
                }
                if let Some(parent) = path.parent() {
                    self.sidebar_state.invalidate_dir(parent);
                }
                if self.loaded.as_ref().is_some_and(|l| l.path == *path) {
                    self.replace_loaded(None);
                    self.loading = false;
                    self.load_error = false;
                }
            }
            self.gallery.rescan();
            self.prune_wall_selection();
            self.wall_scroll_pending = true;
            self.thumbs.clear_failed();
            if self.view == View::Gallery {
                self.load_current(ctx);
            }
        }
        ctx.request_repaint();
    }

    // ───────────────────────────── 输入事件 ─────────────────────────────

    fn toggle_panel(&mut self, target: Panel) {
        // 顶部弹出菜单与其它面板互斥，切换到面板时不要让旧菜单继续悬浮。
        self.wall_view_menu_open = false;
        self.sort_menu_open = false;
        self.sort_submenu = SortSubmenu::None;
        if self.panel == target {
            if target == Panel::Settings {
                self.settings_ui.cancel();
            }
            self.panel = Panel::None;
        } else {
            self.panel = target;
            if target == Panel::Settings {
                self.settings_ui.begin(&self.config);
            }
        }
    }

    fn run_action(&mut self, action: Action, ctx: &Context) {
        match action {
            Action::Next => self.pending_nav = Some(1),
            Action::Prev => self.pending_nav = Some(-1),
            Action::First => self.pending_first = true,
            Action::Last => self.pending_last = true,
            Action::ToggleView => match self.view {
                View::Wall => {
                    if !self.gallery.files.is_empty() {
                        self.open_single(ctx);
                    }
                }
                View::Gallery => {
                    self.view = View::Wall;
                    self.wall_scroll_pending = true;
                    self.wall_band = None;
                    self.sync_wall_selection_to_current();
                }
            },
            Action::Fullscreen => self.set_fullscreen(!self.fullscreen, ctx),
            Action::FitCycle => {
                let next = match self.fit_mode {
                    FitMode::Window => FitMode::Width,
                    FitMode::Width => FitMode::Actual,
                    FitMode::Actual => FitMode::Window,
                };
                self.set_fit_mode(next);
            }
            Action::Slideshow => {
                self.slideshow = !self.slideshow;
                self.slideshow_timer = 0.0;
            }
            Action::Shuffle => self.pending_shuffle = true,
            Action::Exif => self.toggle_panel(Panel::Exif),
            Action::Help => self.toggle_panel(Panel::Help),
            Action::Preferences => self.toggle_panel(Panel::Settings),
            Action::Sidebar => self.pending_toggle_sidebar = true,
            Action::QuickCopy => self.toggle_panel(Panel::QuickCopy),
            Action::QuickMove => self.toggle_panel(Panel::QuickMove),
        }
    }

    /// 处理键盘事件
    fn handle_key_events(&mut self, ctx: &Context) {
        // 应用内拖拽进行中：忽略其它快捷键，Esc 取消拖拽
        if self.internal_drag.is_some() {
            if ctx.input(|i| i.key_pressed(Key::Escape)) {
                self.internal_drag = None;
                self.drag_drop_target = None;
                ctx.request_repaint();
            }
            return;
        }
        // 1. 删除确认框：只响应 Enter（确认）/ Esc（取消）
        if let Some((permanent, paths)) = self.confirm_delete.clone() {
            let (enter, esc) = ctx.input(|i| {
                let mut enter = false;
                let mut esc = false;
                for e in &i.events {
                    if let Event::Key {
                        key,
                        pressed: true,
                        repeat: false,
                        modifiers,
                        ..
                    } = e
                    {
                        if *key == Key::Enter && !modifiers.command && !modifiers.alt {
                            enter = true;
                        } else if *key == Key::Escape {
                            esc = true;
                        }
                    }
                }
                (enter, esc)
            });
            if esc {
                self.confirm_delete = None;
            } else if enter {
                self.confirm_delete = None;
                self.perform_delete(ctx, paths, permanent);
            }
            return;
        }

        // 排序菜单打开时，Esc 只关闭菜单，不触发下层视图的退出动作
        if self.sort_menu_open && ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.sort_menu_open = false;
            self.sort_submenu = SortSubmenu::None;
            return;
        }

        // 2. 首选项窗口正在录入快捷键：所有按键交给录入流程（含 Esc 取消）
        if self.panel == Panel::Settings && self.settings_ui.capture.is_some() {
            settings::handle_capture_key(ctx, &mut self.settings_ui, self.lang);
            return;
        }

        // 3. 首选项窗口打开时：快捷键停用，仅 Esc / P 关闭（放弃草稿）
        //    文本输入框聚焦时不把字母 P 当作关闭快捷键。
        if self.panel == Panel::Settings && !self.resize_open {
            let typing = ctx.wants_keyboard_input();
            let (esc, p) = ctx.input(|i| {
                let esc = i.key_pressed(Key::Escape);
                let mut p = false;
                if !typing {
                    for e in &i.events {
                        if let Event::Key {
                            key: Key::P,
                            pressed: true,
                            repeat: false,
                            modifiers,
                            ..
                        } = e
                        {
                            if !modifiers.command && !modifiers.alt && !modifiers.shift {
                                p = true;
                            }
                        }
                    }
                }
                (esc, p)
            });
            if esc || p {
                self.settings_ui.cancel();
                self.panel = Panel::None;
            }
            return;
        }

        // 缩放对话框打开时只响应 Esc 关闭，不处理其他快捷键
        if self.resize_open {
            if ctx.input(|i| i.key_pressed(Key::Escape)) {
                self.resize_open = false;
            }
            return;
        }
        // 全屏时 Esc 始终优先退出，不受输入框或面板焦点影响。
        if self.fullscreen && ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.set_fullscreen(false, ctx);
            self.view = View::Wall;
            self.slideshow = false;
            self.edit_mode = EditMode::None;
            self.panel = Panel::None;
            self.wall_band = None;
            self.wall_scroll_pending = true;
            self.sync_wall_selection_to_current();
            return;
        }
        if ctx.wants_keyboard_input() {
            return;
        }

        let events = ctx.input(|i| i.events.clone());
        for event in events {
            if let Event::Key {
                key,
                pressed: true,
                repeat: false,
                modifiers,
                ..
            } = event
            {
                let ctrl = modifiers.command;
                let shift = modifiers.shift;
                let alt = modifiers.alt;

                // 快速复制/移动面板打开时，数字键优先用于选择目标目录
                if self.panel == Panel::QuickCopy || self.panel == Panel::QuickMove {
                    if !ctrl && !alt && !shift {
                        let idx = match key {
                            Key::Num1 => Some(0),
                            Key::Num2 => Some(1),
                            Key::Num3 => Some(2),
                            Key::Num4 => Some(3),
                            Key::Num5 => Some(4),
                            Key::Num6 => Some(5),
                            Key::Num7 => Some(6),
                            Key::Num8 => Some(7),
                            Key::Num9 => Some(8),
                            _ => None,
                        };
                        if let Some(i) = idx {
                            let is_copy = self.panel == Panel::QuickCopy;
                            self.pending_quick = Some((is_copy, i));
                            continue;
                        }
                    }
                }

                // 固定快捷键（不可重新绑定）
                match key {
                    Key::Escape => {
                        if self.panel != Panel::None {
                            self.panel = Panel::None;
                        } else if self.edit_mode != EditMode::None {
                            self.edit_mode = EditMode::None;
                            self.crop_start = None;
                            self.crop_current = None;
                        } else if self.fullscreen {
                            self.set_fullscreen(false, ctx);
                        } else if self.view == View::Gallery {
                            self.view = View::Wall;
                            self.wall_scroll_pending = true;
                            self.wall_band = None;
                            self.sync_wall_selection_to_current();
                        } else if let Some(band) = self.wall_band.take() {
                            // 取消正在进行的框选，恢复框选前的选区
                            self.wall_selection = band.base;
                            if self
                                .wall_selection_anchor
                                .as_ref()
                                .is_some_and(|a| !self.wall_selection.contains(a))
                            {
                                self.wall_selection_anchor = None;
                            }
                        } else if !self.wall_selection.is_empty() {
                            self.clear_wall_selection();
                        }
                        continue;
                    }
                    Key::Backspace if !ctrl && !alt && !shift => {
                        self.pending_up_dir = true;
                        continue;
                    }
                    Key::Delete if !ctrl && !alt => {
                        if shift {
                            self.pending_delete_perm = true;
                        } else {
                            self.pending_delete_trash = true;
                        }
                        continue;
                    }
                    Key::F11 if !ctrl && !alt && !shift => {
                        self.set_fullscreen(!self.fullscreen, ctx);
                        continue;
                    }
                    Key::Num1 | Key::Num2 | Key::Num3 if !ctrl && !alt && !shift => {
                        if self.view == View::Gallery {
                            let mode = match key {
                                Key::Num1 => FitMode::Window,
                                Key::Num2 => FitMode::Width,
                                _ => FitMode::Actual,
                            };
                            self.set_fit_mode(mode);
                        }
                        continue;
                    }
                    Key::X if !ctrl && !alt && !shift => {
                        if self.view == View::Gallery {
                            self.edit_mode = if self.edit_mode == EditMode::Crop {
                                EditMode::None
                            } else {
                                EditMode::Crop
                            };
                            self.crop_start = None;
                            self.crop_current = None;
                        }
                        continue;
                    }
                    Key::R if !ctrl && !alt && !shift => {
                        if self.view == View::Gallery {
                            self.resize_open = true;
                        }
                        continue;
                    }
                    _ => {}
                }

                // 固定 Ctrl 组合（编辑 / 文件）
                if ctrl {
                    match key {
                        Key::A if !shift && !alt => {
                            if self.view == View::Wall
                                && self.panel == Panel::None
                                && !self.sort_menu_open
                            {
                                self.wall_band = None;
                                self.select_all_wall();
                                ctx.request_repaint();
                            }
                            continue;
                        }
                        Key::S if shift => {
                            self.pending_save_as = true;
                            continue;
                        }
                        Key::S => {
                            self.pending_save = true;
                            continue;
                        }
                        Key::O => {
                            self.pending_open_file = true;
                            continue;
                        }
                        Key::D => {
                            self.pending_open_dir = true;
                            continue;
                        }
                        Key::L => {
                            self.pending_rotate = Some(-90);
                            continue;
                        }
                        Key::R => {
                            self.pending_rotate = Some(90);
                            continue;
                        }
                        _ => {}
                    }
                }

                // 可自定义快捷键
                if let Some(action) = shortcuts::match_action(&self.config, key, modifiers) {
                    self.run_action(action, ctx);
                }
            }
        }
    }

    /// 处理滚轮：根据设置决定滚轮是翻图还是缩放；图片墙下 Ctrl+滚轮调整缩略图大小
    fn handle_scroll(&mut self, ctx: &Context) {
        if self.panel != Panel::None
            || self.resize_open
            || self.confirm_delete.is_some()
            || !ctx.input(|i| {
                i.pointer
                    .hover_pos()
                    .is_some_and(|p| self.viewport_rect.contains(p))
            })
        {
            return;
        }
        let scroll = ctx.input(|i| i.raw_scroll_delta.y);
        if scroll == 0.0 {
            return;
        }
        let ctrl = ctx.input(|i| i.modifiers.command);
        if self.view == View::Wall {
            let factor = self.config.wall_scroll_factor.clamp(0.25, 4.0);
            // 保留 egui 已经计算出的平滑滚动量，只调整幅度。
            // 直接用 raw_scroll_delta 覆盖会让滚动跳跃，尤其在触控板上更明显。
            ctx.input_mut(|i| i.smooth_scroll_delta *= factor);
            if ctrl {
                let step = if scroll > 0.0 { 12.0 } else { -12.0 };
                self.config.wall_cell = (self.config.wall_cell + step).clamp(90.0, 320.0);
                self.config.save();
                // 阻止同一事件继续滚动图片墙
                ctx.input_mut(|i| i.smooth_scroll_delta = Vec2::ZERO);
            }
            return;
        }
        // 单图视图：wheel_zooms=false 时 Ctrl+滚轮缩放、普通滚轮翻图；true 时相反
        let zooming = if self.config.wheel_zooms { !ctrl } else { ctrl };
        if zooming {
            self.zoom_at_pointer(ctx, scroll > 0.0);
        } else if scroll > 0.0 {
            // 上滚 = 上一张，下滚 = 下一张
            self.pending_nav = Some(-1);
        } else {
            self.pending_nav = Some(1);
        }
        // 滚轮已用于缩放/翻图，不再传递给底层滚动区域
        ctx.input_mut(|i| i.smooth_scroll_delta = Vec2::ZERO);
    }

    fn zoom_at_pointer(&mut self, ctx: &Context, up: bool) {
        let step = self.config.zoom_step.clamp(0.05, 1.0);
        let old_scale = self
            .loaded
            .as_ref()
            .map(|l| {
                self.compute_scale(
                    self.viewport_rect.size(),
                    vec2(l.width as f32, l.height as f32),
                )
                .x
            })
            .unwrap_or(self.zoom);
        let new_scale = if self.config.zoom_absolute {
            old_scale + if up { step } else { -step }
        } else if up {
            old_scale * (1.0 + step)
        } else {
            old_scale / (1.0 + step)
        };
        let new_scale = new_scale.clamp(0.05, 20.0);
        if let Some(pointer) = ctx.input(|i| i.pointer.hover_pos()) {
            let offset = pointer - self.viewport_rect.center();
            self.pan = offset - (offset - self.pan) * (new_scale / old_scale.max(0.0001));
        }
        self.zoom = new_scale;
        self.fit_mode = FitMode::Actual;
    }

    /// 设置平移时的手型光标：Windows 使用自定义抓握小手，其余平台回退到 Grabbing。
    fn set_grab_cursor(&mut self, ctx: &Context, active: bool) {
        #[cfg(windows)]
        if let Some(cursor) = &mut self.win_cursor {
            cursor.set_grabbing(active);
            return;
        }
        if active {
            ctx.set_cursor_icon(CursorIcon::Grabbing);
        }
    }

    /// 处理鼠标：拖动平移、双击全屏、裁剪框选
    fn handle_pointer(&mut self, ctx: &Context) {
        if self.view != View::Gallery
            || self.panel != Panel::None
            || self.resize_open
            || self.confirm_delete.is_some()
            || !ctx.input(|i| {
                i.pointer
                    .hover_pos()
                    .is_some_and(|p| self.viewport_rect.contains(p))
            })
        {
            self.set_grab_cursor(ctx, false);
            return;
        }
        // 平移图片：右键始终可拖动；全屏浏览时左键也用于平移，
        // 这样按空格/滚轮放大后可以直接用鼠标拖动查看（非全屏左键保留给拖出文件）。
        // 双击进入全屏时左键可能尚未松开：先等左键完全松开再解锁左键平移，
        // 防止把双击残余位移当成平移导致图片偏移、单侧冒出黑边。
        if !ctx.input(|i| i.pointer.primary_down()) {
            self.primary_pan_armed = true;
        }
        let primary_pan =
            self.fullscreen && self.edit_mode == EditMode::None && self.primary_pan_armed;
        let panning =
            ctx.input(|i| i.pointer.secondary_down() || (primary_pan && i.pointer.primary_down()));
        if panning {
            let delta = ctx.input(|i| i.pointer.delta());
            if delta != Vec2::ZERO {
                if let Some(l) = &self.loaded {
                    self.zoom = self
                        .compute_scale(
                            self.viewport_rect.size(),
                            vec2(l.width as f32, l.height as f32),
                        )
                        .x;
                }
                self.pan += delta;
                self.fit_mode = FitMode::Actual;
            }
        }
        // 退出全屏或进入非平移状态后需同步恢复普通箭头
        self.set_grab_cursor(ctx, panning && self.fullscreen);
        // 双击图片进入全屏；全屏浏览时再次双击退出全屏并返回图片墙
        if self.edit_mode == EditMode::None
            && ctx.input(|i| i.pointer.button_double_clicked(PointerButton::Primary))
        {
            if self.fullscreen {
                self.set_fullscreen(false, ctx);
                self.view = View::Wall;
                self.slideshow = false;
                self.panel = Panel::None;
                self.wall_band = None;
                self.wall_scroll_pending = true;
                self.sync_wall_selection_to_current();
            } else {
                self.set_fullscreen(true, ctx);
            }
        }
        // 裁剪框选
        if self.edit_mode == EditMode::Crop {
            if ctx.input(|i| i.pointer.button_pressed(PointerButton::Primary)) {
                self.crop_start = ctx.input(|i| i.pointer.latest_pos());
                self.crop_current = self.crop_start;
            } else if ctx.input(|i| i.pointer.button_down(PointerButton::Primary)) {
                self.crop_current = ctx.input(|i| i.pointer.latest_pos());
            } else if ctx.input(|i| i.pointer.button_released(PointerButton::Primary)) {
                if let (Some(start), Some(end)) = (self.crop_start, self.crop_current) {
                    if let Some(rect) =
                        self.screen_rect_to_pixel_rect(Rect::from_two_pos(start, end))
                    {
                        self.pending_crop = Some(rect);
                    }
                    self.crop_start = None;
                    self.crop_current = None;
                    self.edit_mode = EditMode::None;
                }
            }
        }
    }

    /// 在图片墙中双击图片卡片时，提前在绘制本帧前切到全屏单图视图。
    /// 这样双击当帧就直接绘制目标图片（而不是先画出旧图片墙、下一帧再切换），
    /// 避免进入全屏看图时出现画面闪动。
    fn handle_wall_image_double_click(&mut self, ctx: &Context) -> bool {
        if self.view != View::Wall
            || self.internal_drag.is_some()
            || self.panel != Panel::None
            || self.resize_open
            || self.confirm_delete.is_some()
            || self.sort_menu_open
        {
            return false;
        }
        let Some(pointer) = ctx.input(|i| {
            if i.pointer.button_double_clicked(PointerButton::Primary) {
                i.pointer.interact_pos()
            } else {
                None
            }
        }) else {
            return false;
        };
        let Some(hit) = self
            .wall_image_hits
            .iter()
            .rev()
            .find(|hit| hit.rect.contains(pointer))
            .cloned()
        else {
            return false;
        };
        // 卡片可能来自上一帧的布局：确认该索引/路径仍然对应当前目录中的同一张图片
        if self.gallery.at(hit.image_index).map(|p| p == &hit.path) != Some(true) {
            return false;
        }
        self.select_only_wall(&hit.path);
        self.gallery.goto(hit.image_index);
        self.wall_band = None;
        self.hovered_prefetch = None;
        self.open_single(ctx);
        self.set_fullscreen(true, ctx);
        ctx.request_repaint();
        true
    }

    /// 将屏幕坐标矩形转换为原图像素坐标矩形
    fn screen_rect_to_pixel_rect(&self, screen_rect: Rect) -> Option<Rect> {
        let loaded = self.loaded.as_ref()?;
        let viewport = self.viewport_rect;
        let img_size = Vec2::new(loaded.width as f32, loaded.height as f32);
        let scale = self.compute_scale(viewport.size(), img_size);
        let center = viewport.center() + self.pan;
        let img_rect = Rect::from_center_size(center, img_size * scale);
        // 屏幕坐标 -> 纹理内部坐标
        let x0 = ((screen_rect.min.x - img_rect.min.x) / scale.x).max(0.0);
        let y0 = ((screen_rect.min.y - img_rect.min.y) / scale.y).max(0.0);
        let x1 = ((screen_rect.max.x - img_rect.min.x) / scale.x).min(img_size.x);
        let y1 = ((screen_rect.max.y - img_rect.min.y) / scale.y).min(img_size.y);
        if x1 > x0 && y1 > y0 {
            // 纹理坐标 -> 原图像素坐标（大图被缩放解码时按比例放大）
            let kx = loaded.orig_width as f32 / loaded.width.max(1) as f32;
            let ky = loaded.orig_height as f32 / loaded.height.max(1) as f32;
            Some(Rect::from_min_max(
                pos2(x0 * kx, y0 * ky),
                pos2(
                    (x1 * kx).min(loaded.orig_width as f32),
                    (y1 * ky).min(loaded.orig_height as f32),
                ),
            ))
        } else {
            None
        }
    }

    /// 计算图片在屏幕上的缩放比例
    fn compute_scale(&self, screen_size: Vec2, img_size: Vec2) -> Vec2 {
        match self.fit_mode {
            FitMode::Window => {
                let scale_x = screen_size.x / img_size.x;
                let scale_y = screen_size.y / img_size.y;
                Vec2::splat(scale_x.min(scale_y))
            }
            FitMode::Width => Vec2::splat(screen_size.x / img_size.x),
            FitMode::Actual => Vec2::splat(self.zoom),
        }
    }

    // ───────────────────────────── 渲染 ─────────────────────────────

    /// 渲染图片
    /// 当前图片在视口中的显示矩形
    fn image_rect(&self) -> Option<Rect> {
        let loaded = self.loaded.as_ref()?;
        let viewport = self.image_viewport_rect;
        let img_size = Vec2::new(loaded.width as f32, loaded.height as f32);
        let scale = self.compute_scale(viewport.size(), img_size);
        let scaled_size = img_size * scale;
        let center = viewport.center() + self.pan;
        Some(Rect::from_center_size(center, scaled_size))
    }

    /// 解码等待期间绘制目标图片的缩略图占位（尺寸/比例与最终全图一致）。
    /// 返回是否成功绘制了占位图。
    fn render_placeholder_image(&self, ui: &mut Ui) -> bool {
        let Some(tex) = self.loading_placeholder.as_ref() else {
            return false;
        };
        let ts = tex.size_vec2();
        if ts.x <= 0.0 || ts.y <= 0.0 {
            return false;
        }
        let viewport = self.image_viewport_rect;
        let scale = (viewport.width() / ts.x).min(viewport.height() / ts.y);
        let scaled_size = ts * scale;
        let center = viewport.center() + self.pan;
        let img_rect = Rect::from_center_size(center, scaled_size);
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        ui.painter().image(tex.id(), img_rect, uv, Color32::WHITE);
        true
    }

    // ────────────────────────────────────────────── 渲染 ──────────────────────────────────────────────

    /// 渲染图片
    fn render_image(&mut self, ui: &mut Ui) {
        // 单图视图：按住左键拖动当前图片，可拖到侧边栏目录移动；移出窗口则交给系统拖放
        if self.edit_mode == EditMode::None && !self.fullscreen && self.loaded.is_some() {
            // 只覆盖顶部信息栏下方的图片区域，避免拦截排序/设置按钮的点击
            let drag_rect = ui.available_rect_before_wrap();
            let resp = ui.interact(
                drag_rect,
                Id::new("single_image_drag"),
                Sense::click_and_drag(),
            );
            if resp.drag_started_by(PointerButton::Primary) {
                let path = self.loaded.as_ref().map(|l| l.path.clone());
                if let Some(path) = path {
                    self.internal_drag = Some(InternalDrag {
                        items: vec![MoveItem {
                            path,
                            is_dir: false,
                        }],
                    });
                    self.drag_drop_target = None;
                }
            }
            // 只有真正开始拖动后才切换抓取光标。若仅按下左键也切换光标，
            // 双击时会在两次按下之间短暂显示“移动”光标。
            if resp.dragged_by(PointerButton::Primary) {
                ui.ctx().set_cursor_icon(CursorIcon::Grab);
            }
        }
        if let Some(loaded) = &self.loaded {
            let Some(img_rect) = self.image_rect() else {
                return;
            };
            let viewport = self.image_viewport_rect;
            let painter = ui.painter();

            // 透明图片时在图片下方绘制棋盘格
            if loaded.has_alpha && self.config.checkerboard {
                let visible = img_rect.intersect(viewport);
                if visible.is_positive() {
                    paint_checkerboard(
                        painter,
                        visible,
                        img_rect.min,
                        self.pal.checker_dark,
                        self.pal.checker_light,
                    );
                }
            }

            // 绘制图片
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            painter.image(loaded.texture.id(), img_rect, uv, Color32::WHITE);

            // 绘制裁剪框
            if self.edit_mode == EditMode::Crop {
                if let (Some(start), Some(end)) = (self.crop_start, self.crop_current) {
                    let crop_rect = Rect::from_two_pos(start, end);
                    painter.rect_stroke(
                        crop_rect,
                        0.0,
                        Stroke::new(2.0_f32, Color32::from_rgb(255, 220, 0)),
                    );
                }
            }
        }
    }

    fn image_info_line(&self) -> Option<String> {
        let loaded = self.loaded.as_ref()?;
        let file_name = loaded
            .path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("?");
        let scale = self
            .compute_scale(
                self.image_viewport_rect.size(),
                vec2(loaded.width as f32, loaded.height as f32),
            )
            .x;
        let pct = scale * loaded.width as f32 / loaded.orig_width.max(1) as f32 * 100.0;
        let preview = if loaded.width < loaded.orig_width {
            self.lang.tr(K::StatusPreviewSuffix)
        } else {
            ""
        };
        Some(format!(
            "{} | {}×{} | {}/{} | {:.0}%{}",
            file_name,
            loaded.orig_width,
            loaded.orig_height,
            self.gallery.index + 1,
            self.gallery.len(),
            pct,
            preview
        ))
    }

    /// 顶部信息栏文本：优先显示临时状态消息，其次按当前视图显示目录或图片信息
    fn status_bar_text(&self) -> String {
        if let Some(msg) = &self.status_message {
            msg.clone()
        } else if self.view == View::Wall {
            let n = self.gallery.len().to_string();
            let dir = self.gallery.dir.display().to_string();
            if !self.wall_selection.is_empty() {
                let k = self.wall_selection.len().to_string();
                self.lang.tr_args(
                    K::StatusWallSelected,
                    &[("dir", &dir), ("n", &n), ("k", &k)],
                )
            } else {
                self.lang
                    .tr_args(K::StatusWallShort, &[("dir", &dir), ("n", &n)])
            }
        } else if self.loading && self.loaded.is_none() {
            self.lang.tr(K::Loading).to_string()
        } else {
            self.image_info_line().unwrap_or_default()
        }
    }

    /// 渲染顶部信息栏：左侧显示状态/图片信息，右侧嵌入排序与设置按钮
    fn render_top_bar(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let is_wall = self.view == View::Wall;
        let show_status = self.config.show_status_bar;
        let status_text = self.status_bar_text();
        let dir_name = self
            .gallery
            .dir
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| self.gallery.dir.to_string_lossy().to_string());

        ui.horizontal(|ui| {
            ui.add_space(6.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(4.0);
                self.draw_settings_button(ui);
                ui.add_space(2.0);
                self.draw_sort_button(ui);
                if is_wall {
                    self.draw_wall_view_options(ui);
                    self.draw_wall_size_slider(ui);
                }
                ui.add_space(8.0);
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let max_w = ui.available_width().max(0.0);
                    if show_status && (!status_text.is_empty() || is_wall) {
                        ui.allocate_ui_with_layout(
                            vec2(max_w, 26.0),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                ui.set_max_width(max_w);
                                ui.add(
                                    Label::new(
                                        RichText::new(&status_text).color(pal.muted).size(12.0),
                                    )
                                    .truncate(),
                                );
                            },
                        );
                    } else if is_wall {
                        // 关闭状态栏时保留原有的目录标题
                        ui.allocate_ui_with_layout(
                            vec2(max_w, 26.0),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                ui.set_max_width(max_w);
                                ui.add(
                                    Label::new(
                                        RichText::new(format!("📁 {dir_name}"))
                                            .strong()
                                            .size(16.0)
                                            .color(pal.text),
                                    )
                                    .truncate(),
                                );
                            },
                        );
                    }
                });
            });
        });
    }

    /// qimgv 风格的图片墙视图选项：模式通过按钮菜单选择，缩略图大小保留为无文字滑块。
    fn draw_wall_view_options(&mut self, ui: &mut Ui) {
        let lang = self.lang;
        let (button_rect, button_response) =
            ui.allocate_exact_size(vec2(30.0, 26.0), Sense::click());
        if self.wall_view_menu_open || button_response.hovered() {
            ui.painter().rect_filled(button_rect, 5.0, self.pal.hover);
        }
        let icon_color = if self.wall_view_menu_open || button_response.hovered() {
            self.pal.text
        } else {
            self.pal.muted
        };
        let square = 5.5;
        let gap = 2.0;
        let icon_size = square * 2.0 + gap;
        let icon_min = button_rect.center() - vec2(icon_size, icon_size) * 0.5;
        for row in 0..2 {
            for col in 0..2 {
                let min = icon_min + vec2(col as f32 * (square + gap), row as f32 * (square + gap));
                ui.painter().rect_filled(
                    Rect::from_min_size(min, vec2(square, square)),
                    0.8,
                    icon_color,
                );
            }
        }
        if button_response.clicked() {
            // 视图选项、排序菜单和设置面板不能同时显示。
            self.sort_menu_open = false;
            self.sort_submenu = SortSubmenu::None;
            if self.panel == Panel::Settings {
                self.settings_ui.cancel();
            }
            self.panel = Panel::None;
            self.wall_view_menu_open = !self.wall_view_menu_open;
        }
        if self.wall_view_menu_open {
            Area::new(Id::new("wall_view_options"))
                .order(Order::Foreground)
                .fixed_pos(pos2(button_rect.left() - 178.0, button_rect.bottom() + 4.0))
                .show(ui.ctx(), |ui| {
                    Frame::popup(ui.style()).show(ui, |ui| {
                        ui.set_min_width(178.0);
                        ui.label(RichText::new(lang.tr(K::WallViewOptions)).color(self.pal.muted));
                        let options = [
                            (WallViewMode::Simple, K::WallViewSimple),
                            (WallViewMode::Extended, K::WallViewExtended),
                            (WallViewMode::ExtendedFolders, K::WallViewExtendedFolders),
                        ];
                        for (mode, key) in options {
                            if ui
                                .radio_value(&mut self.config.wall_view_mode, mode, lang.tr(key))
                                .clicked()
                            {
                                self.config.save();
                                ui.ctx().request_repaint();
                            }
                        }
                    });
                });
        }
    }

    /// 图片墙缩略图大小滑块：只显示滑块，不显示文字或数值。
    fn draw_wall_size_slider(&mut self, ui: &mut Ui) {
        let response = ui.add_sized(
                [110.0, 20.0],
                Slider::new(&mut self.config.wall_cell, 90.0..=320.0).show_value(false),
            );
        if response.clicked() || response.drag_started() {
            self.wall_view_menu_open = false;
        }
        let changed = response.changed();
        if changed {
            self.config.sanitize();
            self.config.save();
            ui.ctx().request_repaint();
        }
    }

    /// 全屏信息条文本
    fn fullscreen_info_text(&self) -> Option<String> {
        if self.view == View::Wall {
            let dir = self.gallery.dir.display().to_string();
            let n = self.gallery.len().to_string();
            return Some(
                self.lang
                    .tr_args(K::StatusWallShort, &[("dir", &dir), ("n", &n)]),
            );
        }
        if self.loading && self.loaded.is_none() {
            return Some(self.lang.tr(K::Loading).to_string());
        }
        self.image_info_line()
    }

    // ───────────────────────────── 排序菜单 ─────────────────────────────

    /// 应用排序菜单的选择并保存配置
    fn apply_sort_action(&mut self, action: SortMenuAction, ctx: &Context) {
        let mut settings = self.config.sort_settings();
        match action {
            SortMenuAction::Field(field) => {
                settings.mode = SortMode::from_field_direction(field, settings.mode.direction());
                self.sort_menu_open = false;
                self.sort_submenu = SortSubmenu::None;
            }
            SortMenuAction::Direction(direction) => {
                settings.mode = SortMode::from_field_direction(settings.mode.field(), direction);
            }
            SortMenuAction::Group(group) => {
                settings.group_by = group;
                self.sort_menu_open = false;
                self.sort_submenu = SortSubmenu::None;
            }
            SortMenuAction::Folder(order) => {
                settings.folder_order = order;
                self.sort_menu_open = false;
                self.sort_submenu = SortSubmenu::None;
            }
        }
        if settings != self.config.sort_settings() {
            self.config.sort_mode = settings.mode;
            self.config.group_by = settings.group_by;
            self.config.folder_order = settings.folder_order;
            self.config.save();
            self.gallery.set_sort_settings(settings);
        }
        ctx.request_repaint();
    }

    /// 绘制仅图标的排序按钮（嵌入标题行或单图视图右上角）
    fn draw_sort_button(&mut self, ui: &mut Ui) {
        let lang = self.lang;
        let pal = self.pal;
        let (rect, resp) = ui.allocate_exact_size(vec2(30.0, 26.0), Sense::click());
        let resp = resp
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(lang.tr(K::SortButton));

        let open = self.sort_menu_open;
        let painter = ui.painter();
        if open || resp.hovered() {
            painter.rect_filled(rect, 5.0, pal.hover);
        }
        // 排序图标：三条从长到短的横线
        let color = if open || resp.hovered() {
            pal.text
        } else {
            pal.muted
        };
        let cx = rect.center().x;
        let cy = rect.center().y;
        for (dy, len) in [(-5.0_f32, 14.0_f32), (0.0, 10.0), (5.0, 6.0)] {
            painter.line_segment(
                [pos2(cx - 7.0, cy + dy), pos2(cx - 7.0 + len, cy + dy)],
                Stroke::new(1.7_f32, color),
            );
        }

        self.sort_button_rect = rect;
        if resp.clicked() {
            self.wall_view_menu_open = false;
            if self.panel == Panel::Settings {
                self.settings_ui.cancel();
                self.panel = Panel::None;
            }
            self.sort_menu_open = !self.sort_menu_open;
            self.sort_submenu = SortSubmenu::None;
            ui.ctx().request_repaint();
        }
    }

    /// 绘制仅图标的设置按钮（与排序按钮成对出现在标题行 / 单图视图右上角）
    fn draw_settings_button(&mut self, ui: &mut Ui) {
        let lang = self.lang;
        let pal = self.pal;
        let (rect, resp) = ui.allocate_exact_size(vec2(30.0, 26.0), Sense::click());
        let resp = resp
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(lang.tr(K::HelpOtherPrefs));

        let open = self.panel == Panel::Settings;
        let painter = ui.painter();
        if open || resp.hovered() {
            painter.rect_filled(rect, 5.0, pal.hover);
        }
        // 齿轮图标：圆环 + 8 个齿 + 中心孔
        let color = if open || resp.hovered() {
            pal.text
        } else {
            pal.muted
        };
        let center = rect.center();
        let gear_stroke = Stroke::new(1.8_f32, color);
        for i in 0..8 {
            let angle = i as f32 * std::f32::consts::TAU / 8.0;
            let dir = vec2(angle.cos(), angle.sin());
            painter.line_segment(
                [center + dir * 5.6, center + dir * 8.4],
                Stroke::new(2.0_f32, color),
            );
        }
        painter.circle_stroke(center, 5.6, gear_stroke);
        painter.circle_stroke(center, 2.0, Stroke::new(1.5_f32, color));

        if resp.clicked() {
            self.wall_view_menu_open = false;
            self.sort_menu_open = false;
            self.sort_submenu = SortSubmenu::None;
            self.toggle_panel(Panel::Settings);
            ui.ctx().request_repaint();
        }
    }

    /// 绘制右上角排序菜单与二级菜单（分组依据 / 文件夹）
    fn render_sort_popup(&mut self, ctx: &Context) {
        if !self.sort_menu_open {
            return;
        }
        let lang = self.lang;
        let pal = self.pal;
        let mode = self.config.sort_mode;
        let cur_field = mode.field();
        let cur_dir = mode.direction();
        let cur_group = self.config.group_by;
        let cur_folder = self.config.folder_order;
        let screen = ctx.screen_rect();
        let anchor = self.sort_button_rect;

        const MENU_W: f32 = 300.0;
        const CONTENT_W: f32 = 288.0;
        const TITLE_H: f32 = 26.0;
        const ROW_H: f32 = 30.0;
        const DIR_H: f32 = 32.0;
        const SUB_ROW_H: f32 = 30.0;
        let x = (anchor.right() - MENU_W).clamp(
            screen.left() + 8.0,
            (screen.right() - MENU_W - 8.0).max(screen.left() + 8.0),
        );
        let y = (anchor.bottom() + 5.0).min((screen.bottom() - 160.0).max(screen.top() + 8.0));
        let max_scroll_h = (screen.bottom() - y - 20.0)
            .max(140.0)
            .min((screen.height() - 16.0).max(140.0));
        // `sort_menu_frame` 上下各有 6px 内边距，Area 的 default_size 是外框尺寸，
        // 因此需要把这 12px 加回去，否则内容刚好卡在临界值时会误触发滚动条。
        let menu_default_h = (max_scroll_h + 12.0).min(592.0);

        // 菜单配色（深色主题贴近截图中的深灰浮层）
        let is_light = pal.light;
        let hover_bg = if is_light {
            Color32::from_gray(229)
        } else {
            Color32::from_rgb(64, 64, 64)
        };
        let track_bg = if is_light {
            Color32::from_gray(232)
        } else {
            Color32::from_rgb(32, 32, 32)
        };
        let active_bg = if is_light {
            Color32::from_gray(214)
        } else {
            Color32::from_rgb(61, 61, 61)
        };
        let divider_color = if is_light {
            Color32::from_gray(218)
        } else {
            Color32::from_rgb(74, 74, 74)
        };
        let active_stroke = if is_light {
            Color32::from_gray(190)
        } else {
            Color32::from_rgb(92, 92, 92)
        };
        let normal_text = if is_light {
            pal.text
        } else {
            Color32::from_gray(236)
        };
        let muted_text = pal.muted;

        let open_sub = self.sort_submenu;
        let mut action: Option<SortMenuAction> = None;
        let mut toggle_sub: Option<SortSubmenu> = None;
        let mut group_row = Rect::NOTHING;
        let mut folder_row = Rect::NOTHING;

        let area = Area::new(Id::new("sort_menu"))
            .order(Order::Foreground)
            .fixed_pos(pos2(x, y))
            .default_size(vec2(MENU_W, menu_default_h))
            .show(ctx, |ui| {
                sort_menu_frame(&pal).show(ui, |ui| {
                    // 菜单行高已精确控制，清掉 egui 默认的 3px 行间距，
                    // 避免 9 个排序项累计后撑出纵向滚动条。
                    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                    ui.set_width(CONTENT_W);
                    ScrollArea::vertical()
                        .id_salt("sort_menu_scroll")
                        .max_height(max_scroll_h)
                        .auto_shrink([false, true])
                        .scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden)
                        .show(ui, |ui| {
                            // ScrollArea 会创建独立的子 Ui，需在这里再次清除默认行间距。
                            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                            ui.set_width(CONTENT_W);

                            // 标题：排序方式
                            ui.allocate_ui_with_layout(
                                vec2(CONTENT_W, TITLE_H),
                                Layout::left_to_right(Align::Center),
                                |ui| {
                                    ui.add_space(12.0);
                                    ui.label(
                                        RichText::new(lang.tr(K::SortMenuTitle))
                                            .size(SORT_MENU_FONT_SIZE)
                                            .color(muted_text),
                                    );
                                },
                            );

                            // 排序字段
                            for field in SORT_FIELDS {
                                let resp = sort_menu_row(
                                    ui,
                                    CONTENT_W,
                                    ROW_H,
                                    sort_field_label(lang, field),
                                    field == cur_field,
                                    None,
                                    false,
                                    &pal,
                                    hover_bg,
                                    normal_text,
                                    muted_text,
                                );
                                if resp.clicked() {
                                    action = Some(SortMenuAction::Field(field));
                                }
                            }

                            // 递增 / 递减
                            ui.add_space(3.0);
                            let (bar_rect, _) =
                                ui.allocate_exact_size(vec2(CONTENT_W, DIR_H), Sense::hover());
                            let track = Rect::from_min_max(
                                bar_rect.min + vec2(10.0, 2.0),
                                bar_rect.max - vec2(10.0, 2.0),
                            );
                            {
                                let painter = ui.painter();
                                painter.rect_filled(track, 7.0, track_bg);
                                painter.rect_stroke(
                                    track,
                                    7.0,
                                    Stroke::new(1.0_f32, divider_color),
                                );
                            }
                            let mid = track.center().x;
                            let asc_rect = Rect::from_min_max(track.min, pos2(mid, track.max.y));
                            let desc_rect = Rect::from_min_max(pos2(mid, track.min.y), track.max);
                            for (rect, direction, label) in [
                                (
                                    asc_rect,
                                    SortDirection::Ascending,
                                    lang.tr(K::SortAscending),
                                ),
                                (
                                    desc_rect,
                                    SortDirection::Descending,
                                    lang.tr(K::SortDescending),
                                ),
                            ] {
                                let resp = ui
                                    .interact(
                                        rect,
                                        ui.id().with((
                                            "sort_dir",
                                            direction == SortDirection::Descending,
                                        )),
                                        Sense::click(),
                                    )
                                    .on_hover_cursor(CursorIcon::PointingHand);
                                let active = direction == cur_dir;
                                let painter = ui.painter();
                                if active {
                                    painter.rect_filled(rect.shrink(1.5), 6.0, active_bg);
                                    painter.rect_stroke(
                                        rect.shrink(1.5),
                                        6.0,
                                        Stroke::new(1.0_f32, active_stroke),
                                    );
                                }
                                let color = if active {
                                    pal.text
                                } else if resp.hovered() {
                                    normal_text
                                } else {
                                    muted_text
                                };
                                painter.text(
                                    rect.center(),
                                    Align2::CENTER_CENTER,
                                    label,
                                    FontId::proportional(SORT_MENU_FONT_SIZE),
                                    color,
                                );
                                if resp.clicked() {
                                    action = Some(SortMenuAction::Direction(direction));
                                }
                            }

                            // 分隔线
                            ui.add_space(4.0);
                            let (divider_rect, _) =
                                ui.allocate_exact_size(vec2(CONTENT_W, 1.0), Sense::hover());
                            ui.painter().rect_filled(divider_rect, 0.0, divider_color);
                            ui.add_space(4.0);

                            // 分组依据（带二级菜单）
                            let group_value = group_by_label(lang, cur_group);
                            let resp = sort_menu_row(
                                ui,
                                CONTENT_W,
                                ROW_H,
                                lang.tr(K::SortGroupBy),
                                false,
                                Some(&group_value),
                                true,
                                &pal,
                                hover_bg,
                                normal_text,
                                muted_text,
                            );
                            group_row = resp.rect;
                            if resp.clicked() {
                                toggle_sub = Some(if open_sub == SortSubmenu::Group {
                                    SortSubmenu::None
                                } else {
                                    SortSubmenu::Group
                                });
                            }

                            // 文件夹位置（带二级菜单）
                            let folder_value = if cur_folder == FolderOrder::First {
                                lang.tr(K::SortFoldersFirst)
                            } else {
                                lang.tr(K::SortFoldersLast)
                            };
                            let resp = sort_menu_row(
                                ui,
                                CONTENT_W,
                                ROW_H,
                                lang.tr(K::SortFolders),
                                false,
                                Some(folder_value),
                                true,
                                &pal,
                                hover_bg,
                                normal_text,
                                muted_text,
                            );
                            folder_row = resp.rect;
                            if resp.clicked() {
                                toggle_sub = Some(if open_sub == SortSubmenu::Folder {
                                    SortSubmenu::None
                                } else {
                                    SortSubmenu::Folder
                                });
                            }
                        });
                });
            });
        let main_rect = area.response.rect;

        if let Some(sub) = toggle_sub {
            self.sort_submenu = sub;
        }
        let open_sub = self.sort_submenu;
        let mut submenu_rect = Rect::NOTHING;

        if open_sub != SortSubmenu::None {
            let row_rect = match open_sub {
                SortSubmenu::Group => group_row,
                SortSubmenu::Folder => folder_row,
                SortSubmenu::None => Rect::NOTHING,
            };
            let sub_w = 198.0_f32;
            let sub_content_w = sub_w - 12.0;
            let item_count = match open_sub {
                SortSubmenu::Group => SORT_GROUPS.len(),
                SortSubmenu::Folder => 2,
                SortSubmenu::None => 0,
            };
            let approx_h = item_count as f32 * SUB_ROW_H + 12.0;
            let mut sx = main_rect.right() - 6.0;
            if sx + sub_w > screen.right() - 8.0 {
                sx = main_rect.left() - sub_w + 6.0;
            }
            let sy = row_rect.top().max(screen.top() + 8.0);
            let sub_max_h = (screen.height() - 16.0).max(140.0);
            let sub_default_h = (approx_h + 12.0).min(sub_max_h + 12.0);
            let sub_area = Area::new(Id::new("sort_submenu"))
                .order(Order::Foreground)
                .fixed_pos(pos2(sx, sy))
                .default_size(vec2(sub_w, sub_default_h))
                .show(ctx, |ui| {
                    sort_menu_frame(&pal).show(ui, |ui| {
                        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                        ui.set_width(sub_content_w);
                        ScrollArea::vertical()
                            .id_salt("sort_submenu_scroll")
                            .max_height(sub_max_h)
                            .auto_shrink([false, true])
                            .scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden)
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                                ui.set_width(sub_content_w);
                                match open_sub {
                                    SortSubmenu::Group => {
                                        for group in SORT_GROUPS {
                                            let label = group_by_label(lang, group);
                                            let resp = sort_menu_row(
                                                ui,
                                                sub_content_w,
                                                SUB_ROW_H,
                                                &label,
                                                group == cur_group,
                                                None,
                                                false,
                                                &pal,
                                                hover_bg,
                                                normal_text,
                                                muted_text,
                                            );
                                            if resp.clicked() {
                                                action = Some(SortMenuAction::Group(group));
                                            }
                                        }
                                    }
                                    SortSubmenu::Folder => {
                                        for (order, label) in [
                                            (FolderOrder::First, lang.tr(K::SortFoldersFirst)),
                                            (FolderOrder::Last, lang.tr(K::SortFoldersLast)),
                                        ] {
                                            let resp = sort_menu_row(
                                                ui,
                                                sub_content_w,
                                                SUB_ROW_H,
                                                label,
                                                order == cur_folder,
                                                None,
                                                false,
                                                &pal,
                                                hover_bg,
                                                normal_text,
                                                muted_text,
                                            );
                                            if resp.clicked() {
                                                action = Some(SortMenuAction::Folder(order));
                                            }
                                        }
                                    }
                                    SortSubmenu::None => {}
                                }
                            });
                    });
                });
            submenu_rect = sub_area.response.rect;
        }

        let clicked_out = ctx.input(|i| {
            i.pointer.any_pressed()
                && i.pointer.interact_pos().is_some_and(|p| {
                    !main_rect.contains(p)
                        && !submenu_rect.contains(p)
                        && !self.sort_button_rect.contains(p)
                })
        });

        if let Some(act) = action {
            self.apply_sort_action(act, ctx);
        } else if clicked_out {
            self.sort_menu_open = false;
            self.sort_submenu = SortSubmenu::None;
        }
    }

    /// 跟踪图片墙滚动：记录方向，并在滚动停止后延迟启动预加载
    fn track_wall_scroll(&mut self, offset: Vec2, now: f64) {
        let delta = offset.y - self.wall_scroll_offset.y;
        if delta.abs() > 0.5 {
            self.wall_scroll_dir = if delta > 0.0 { 1.0 } else { -1.0 };
            self.wall_preload_at = now + PRELOAD_DELAY_SECS;
        }
        self.wall_scroll_offset = offset;
    }

    /// 渲染图片墙（默认视图）：响应式缩略图网格，支持分组标题、子文件夹卡片与资源管理器风格多选
    fn render_wall(&mut self, ui: &mut Ui, cc: &Context) {
        let lang = self.lang;
        let pal = self.pal;
        if self.gallery.files.is_empty() && self.gallery.folders.is_empty() {
            if !self.gallery.scanning() {
                self.wall_restore_offset = None;
            }
            self.wall_band = None;
            self.wall_image_hits.clear();
            ui.centered_and_justified(|ui| {
                if self.gallery.scanning() {
                    ui.spinner();
                    ui.label(lang.tr(K::Loading));
                } else {
                    ui.label(RichText::new(lang.tr(K::NoImages)).color(pal.muted));
                }
            });
            return;
        }

        #[derive(Clone)]
        enum WallSlot {
            Header {
                y: f32,
                label: String,
            },
            Card {
                y: f32,
                col: usize,
                wall_index: usize,
            },
        }

        let cell = self.config.wall_cell.clamp(90.0, 320.0);
        let show_names = self.config.wall_view_mode != WallViewMode::Simple;
        let show_folders = self.config.wall_view_mode == WallViewMode::ExtendedFolders;
        let label_h = if show_names { 20.0 } else { 0.0 };
        let gap = 12.0;
        let group_header_h = 30.0;
        let crop = self.config.crop_thumbnails;
        let px_size = thumb_pixel_size(cell, cc.pixels_per_point());
        let avail_w = ui.available_width().max(cell + gap);
        let cols = (((avail_w + gap) / (cell + gap)).floor() as usize).max(1);
        let grid_w = cols as f32 * (cell + gap) - gap;
        let items: Vec<WallEntry> = self
            .gallery
            .wall_items()
            .iter()
            .filter(|entry| show_folders || !entry.is_dir)
            .cloned()
            .collect();
        let wall_len = items.len();

        // 先计算所有分组标题与卡片的纵向位置，再懒加载可见缩略图
        let mut slots: Vec<WallSlot> = Vec::new();
        let mut y = gap;
        if self.gallery.active_group_by() != GroupBy::None && wall_len > 0 {
            let mut i = 0usize;
            while i < wall_len {
                let key = self.gallery.group_for(&items[i].path).unwrap_or_default();
                let mut end = i + 1;
                while end < wall_len
                    && self.gallery.group_for(&items[end].path).as_deref() == Some(key.as_str())
                {
                    end += 1;
                }
                slots.push(WallSlot::Header {
                    y,
                    label: group_label(lang, &key),
                });
                y += group_header_h;
                let group_len = end - i;
                for k in 0..group_len {
                    let row = k / cols;
                    let col = k % cols;
                    slots.push(WallSlot::Card {
                        y: y + row as f32 * (cell + label_h + gap),
                        col,
                        wall_index: i + k,
                    });
                }
                let rows = (group_len + cols - 1) / cols;
                y += rows as f32 * (cell + label_h + gap);
                i = end;
            }
        } else {
            let rows = (wall_len + cols - 1) / cols;
            for k in 0..wall_len {
                let row = k / cols;
                let col = k % cols;
                slots.push(WallSlot::Card {
                    y: y + row as f32 * (cell + label_h + gap),
                    col,
                    wall_index: k,
                });
            }
            y += rows as f32 * (cell + label_h + gap);
        }
        let total_h = y;

        let current = self.gallery.index;
        // 等后台扫描结果生成完整图片墙后再一次性设置滚动偏移，避免空列表阶段被钳制回 0。
        let restore_offset = if wall_len > 0 && !self.gallery.scanning() {
            self.wall_restore_offset.take()
        } else {
            None
        };
        let scroll_pending = self.wall_scroll_pending && restore_offset.is_none();
        let mut clicked: Option<usize> = None;
        let mut double_clicked = false;
        let mut hovered_index: Option<usize> = None;
        let mut folder_clicked: Option<PathBuf> = None;
        let mut drag_started: Option<(PathBuf, bool, Option<usize>)> = None;
        let mut drop_target: Option<PathBuf> = None;
        let mut card_click: Option<(PathBuf, Option<usize>, bool, bool, Modifiers)> = None;
        let drag_items: Option<Vec<MoveItem>> =
            self.internal_drag.as_ref().map(|d| d.items.clone());
        let drag_active = drag_items.is_some();
        let drag_pointer = cc.input(|i| i.pointer.latest_pos());
        let can_start_band = !drag_active
            && self.panel == Panel::None
            && !self.resize_open
            && self.confirm_delete.is_none()
            && !self.sort_menu_open;
        let mut band = self.wall_band.take();
        let mut band_selection: Option<HashSet<PathBuf>> = None;
        let modifiers = cc.input(|i| i.modifiers);
        let mut visible_idx: Vec<usize> = Vec::new();
        let mut preload_idx: Vec<usize> = Vec::new();
        let mut image_hits: Vec<WallImageHit> = Vec::new();
        let now = cc.input(|i| i.time);

        let mut scroll_area = ScrollArea::vertical()
            .id_salt(("wall", self.gallery.dir.clone()))
            .auto_shrink([false, false])
            .drag_to_scroll(false);
        if let Some(offset) = restore_offset {
            scroll_area = scroll_area.vertical_scroll_offset(offset);
            self.wall_scroll_pending = false;
        }
        let scroll_out = scroll_area.show(ui, |ui| {
                let (content_rect, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), total_h), Sense::hover());
                let x0 = content_rect.min.x + ((content_rect.width() - grid_w) / 2.0).max(0.0);
                let y0 = content_rect.min.y;
                let clip = ui.clip_rect();
                let preload_rect = clip.expand(PRELOAD_MARGIN_PX);

                let thumbs = &mut self.thumbs;
                for slot in &slots {
                    match slot {
                        WallSlot::Header { y, label } => {
                            let header_rect = Rect::from_min_size(
                                pos2(x0, y0 + *y),
                                vec2(grid_w, group_header_h),
                            );
                            if clip.intersects(header_rect) {
                                let painter = ui.painter();
                                let bar = Rect::from_min_size(
                                    pos2(header_rect.left() + 2.0, header_rect.center().y - 7.0),
                                    vec2(3.0, 14.0),
                                );
                                painter.rect_filled(bar, 1.5, pal.accent);
                                painter.text(
                                    pos2(header_rect.left() + 12.0, header_rect.center().y),
                                    Align2::LEFT_CENTER,
                                    label,
                                    FontId::proportional(14.5),
                                    pal.text,
                                );
                            }
                        }
                        WallSlot::Card { y, col, wall_index } => {
                            let Some(entry) = items.get(*wall_index) else {
                                continue;
                            };
                            let card_min = pos2(x0 + *col as f32 * (cell + gap), y0 + *y);
                            let card_rect =
                                Rect::from_min_size(card_min, vec2(cell, cell + label_h));
                            let selected = self.wall_selection.contains(&entry.path);
                            let is_current = !entry.is_dir && entry.image_index == Some(current);
                            if is_current && scroll_pending {
                                // 先滚动再跳过不可见项：目标图片可能正好在视口之外
                                ui.scroll_to_rect(card_rect, Some(Align::Center));
                            }
                            if !clip.intersects(card_rect) {
                                if preload_rect.intersects(card_rect) {
                                    if let Some(di) = entry.image_index {
                                        preload_idx.push(di);
                                    }
                                }
                                continue;
                            }
                            if let Some(di) = entry.image_index {
                                visible_idx.push(di);
                                if !entry.is_dir {
                                    image_hits.push(WallImageHit {
                                        rect: card_rect,
                                        path: entry.path.clone(),
                                        image_index: di,
                                    });
                                }
                            }
                            let is_drop_target = entry.is_dir
                                && drag_items.as_ref().is_some_and(|items| {
                                    drag_pointer
                                        .is_some_and(|p| clip.contains(p) && card_rect.contains(p))
                                        && file_ops::can_drop_any(items, &entry.path)
                                });
                            if is_drop_target {
                                drop_target = Some(entry.path.clone());
                            }

                            let resp = ui.interact(
                                card_rect,
                                Id::new(("wall_item", *wall_index)),
                                Sense::click_and_drag(),
                            );
                            if !entry.is_dir && resp.hovered() {
                                hovered_index = entry.image_index;
                            }
                            // 仅在按住左键（准备/开始拖拽）时显示抓取光标；
                            // 平时保持默认光标，按住拖动可在程序内移动或拖到资源管理器等应用
                            // 不要在普通点击/双击的按下阶段显示拖动光标；只有实际拖动时才显示。
                            if resp.dragged_by(PointerButton::Primary) {
                                ui.ctx().set_cursor_icon(CursorIcon::Grab);
                            }
                            if resp.drag_started_by(PointerButton::Primary) {
                                drag_started =
                                    Some((entry.path.clone(), entry.is_dir, entry.image_index));
                            }

                            let painter = ui.painter();
                            let img_box = Rect::from_min_size(card_min, Vec2::splat(cell));
                            painter.rect_filled(img_box, 6.0, pal.card);

                            if entry.is_dir {
                                paint_folder_tile(painter, img_box, &pal);
                            } else if let Some(tex) = thumbs.get_mut(&entry.path, px_size) {
                                let ts = tex.size_vec2();
                                if ts.x > 0.0 && ts.y > 0.0 {
                                    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                                    if crop {
                                        let s =
                                            (img_box.width() / ts.x).max(img_box.height() / ts.y);
                                        let dst = Rect::from_center_size(img_box.center(), ts * s);
                                        painter.with_clip_rect(img_box.intersect(clip)).image(
                                            tex.id(),
                                            dst,
                                            uv,
                                            Color32::WHITE,
                                        );
                                    } else {
                                        let inner = img_box.shrink(4.0);
                                        let s = (inner.width() / ts.x).min(inner.height() / ts.y);
                                        let dst = Rect::from_center_size(inner.center(), ts * s);
                                        painter.image(tex.id(), dst, uv, Color32::WHITE);
                                    }
                                }
                            } else {
                                painter.text(
                                    img_box.center(),
                                    Align2::CENTER_CENTER,
                                    "…",
                                    FontId::proportional(16.0),
                                    pal.muted,
                                );
                            }

                            // 选中/悬停/放置目标边框
                            if is_drop_target {
                                // 半透明强调色覆盖 + 加粗边框，提示松开即移动到此文件夹
                                let tint = Color32::from_rgba_unmultiplied(
                                    pal.accent.r(),
                                    pal.accent.g(),
                                    pal.accent.b(),
                                    60,
                                );
                                painter.rect_filled(img_box, 6.0, tint);
                                painter.rect_stroke(img_box, 6.0, Stroke::new(2.5_f32, pal.accent));
                            } else if selected {
                                let tint = Color32::from_rgba_unmultiplied(
                                    pal.accent.r(),
                                    pal.accent.g(),
                                    pal.accent.b(),
                                    38,
                                );
                                painter.rect_filled(img_box, 6.0, tint);
                                painter.rect_stroke(img_box, 6.0, Stroke::new(2.0_f32, pal.accent));
                            } else if resp.hovered() {
                                painter.rect_stroke(img_box, 6.0, Stroke::new(1.5_f32, pal.muted));
                            }

                            if show_names {
                                // 文件名（截断）
                                let name = entry
                                    .path
                                    .file_name()
                                    .map(|s| s.to_string_lossy().to_string())
                                    .unwrap_or_default();
                                let max_chars = ((cell / 7.5).floor() as usize).max(6);
                                let shown = truncate_name(&name, max_chars);
                                painter.text(
                                    pos2(img_box.center().x, img_box.max.y + label_h * 0.5),
                                    Align2::CENTER_CENTER,
                                    shown,
                                    FontId::proportional(12.0),
                                    if selected || resp.hovered() || is_drop_target {
                                        pal.text
                                    } else {
                                        pal.muted
                                    },
                                );
                            }

                            if !drag_active {
                                if resp.double_clicked() {
                                    card_click = Some((
                                        entry.path.clone(),
                                        entry.image_index,
                                        entry.is_dir,
                                        true,
                                        modifiers,
                                    ));
                                } else if resp.clicked() {
                                    card_click = Some((
                                        entry.path.clone(),
                                        entry.image_index,
                                        entry.is_dir,
                                        false,
                                        modifiers,
                                    ));
                                }
                            }
                        }
                    }
                }

                // 空白处：按住左键拖动框选，单击清空选区；Ctrl 拖动在原选区上追加
                let pointer_pos = cc.input(|i| i.pointer.latest_pos());
                let pointer_down = cc.input(|i| i.pointer.primary_down());
                let pointer_pressed =
                    cc.input(|i| i.pointer.button_pressed(PointerButton::Primary));
                let rel_card_rect = |y: f32, col: usize| {
                    Rect::from_min_size(
                        pos2(col as f32 * (cell + gap), y),
                        vec2(cell, cell + label_h),
                    )
                };
                if band.is_none() && pointer_pressed && can_start_band {
                    if let Some(p) = pointer_pos {
                        let scrollbar_w = ui.style().spacing.scroll.bar_width + 4.0;
                        if clip.contains(p) && p.x <= clip.right() - scrollbar_w {
                            let rel = pos2(p.x - content_rect.min.x, p.y - content_rect.min.y);
                            let over_card = slots.iter().any(|slot| match slot {
                                WallSlot::Card { y, col, .. } => {
                                    rel_card_rect(*y, *col).contains(rel)
                                }
                                WallSlot::Header { .. } => false,
                            });
                            if !over_card {
                                let additive = modifiers.command;
                                let base = if additive {
                                    self.wall_selection.clone()
                                } else {
                                    HashSet::new()
                                };
                                band = Some(WallBand { start: rel, base });
                            }
                        }
                    }
                }
                if let Some(b) = &band {
                    let rel = pointer_pos
                        .map(|p| pos2(p.x - content_rect.min.x, p.y - content_rect.min.y));
                    if pointer_down {
                        if let Some(rel) = rel {
                            let rect = Rect::from_two_pos(b.start, rel);
                            let moved = (rel - b.start).length_sq() >= 4.0;
                            let mut sel = b.base.clone();
                            if moved {
                                for slot in &slots {
                                    if let WallSlot::Card { y, col, wall_index } = slot {
                                        if rect.intersects(rel_card_rect(*y, *col)) {
                                            if let Some(entry) = items.get(*wall_index) {
                                                sel.insert(entry.path.clone());
                                            }
                                        }
                                    }
                                }
                                let screen_band = rect.translate(content_rect.min.to_vec2());
                                let painter = ui.painter().with_clip_rect(clip);
                                let fill = Color32::from_rgba_unmultiplied(
                                    pal.accent.r(),
                                    pal.accent.g(),
                                    pal.accent.b(),
                                    40,
                                );
                                painter.rect_filled(screen_band, 0.0, fill);
                                painter.rect_stroke(
                                    screen_band,
                                    0.0,
                                    Stroke::new(1.0_f32, pal.accent),
                                );
                            }
                            band_selection = Some(sel);
                        }
                    } else {
                        // 松开鼠标：应用最终选区并结束框选
                        let mut sel = b.base.clone();
                        if let Some(rel) = rel {
                            let rect = Rect::from_two_pos(b.start, rel);
                            if (rel - b.start).length_sq() >= 4.0 {
                                for slot in &slots {
                                    if let WallSlot::Card { y, col, wall_index } = slot {
                                        if rect.intersects(rel_card_rect(*y, *col)) {
                                            if let Some(entry) = items.get(*wall_index) {
                                                sel.insert(entry.path.clone());
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        band_selection = Some(sel);
                        band = None;
                    }
                }
            });
        self.wall_band = band;
        self.wall_image_hits = image_hits;
        if let Some(sel) = band_selection {
            if sel != self.wall_selection {
                self.wall_selection = sel;
                if self
                    .wall_selection_anchor
                    .as_ref()
                    .is_some_and(|anchor| !self.wall_selection.contains(anchor))
                {
                    self.wall_selection_anchor = None;
                }
                cc.request_repaint();
            }
        }
        if scroll_pending {
            self.wall_scroll_pending = false;
        }
        let scroll_off = scroll_out.state.offset;
        self.track_wall_scroll(scroll_off, now);
        // 拖拽刚在卡片上开始：选中项一起拖拽；未选中项则先只选中它再拖拽
        let mut started_drag = false;
        if let Some((path, is_dir, image_index)) = drag_started {
            let items: Vec<MoveItem> = if self.wall_selection.contains(&path) {
                self.selected_wall_items()
            } else {
                self.select_only_wall(&path);
                if let Some(di) = image_index {
                    self.gallery.goto(di);
                }
                vec![MoveItem {
                    path: path.clone(),
                    is_dir,
                }]
            };
            if !items.is_empty() {
                self.internal_drag = Some(InternalDrag { items });
                self.drag_drop_target = None;
                self.wall_band = None;
                started_drag = true;
            }
        }
        if drop_target.is_some() {
            self.drag_drop_target = drop_target;
        }

        // 卡片点击：资源管理器风格多选（Ctrl 增减、Shift 连选、空白拖动框选、Ctrl+A 全选）
        if !started_drag {
            if let Some((path, image_index, is_dir, is_double, mods)) = card_click {
                if is_double {
                    self.select_only_wall(&path);
                    if let Some(di) = image_index {
                        self.gallery.goto(di);
                    }
                    if is_dir {
                        folder_clicked = Some(path);
                    } else if let Some(di) = image_index {
                        clicked = Some(di);
                        double_clicked = true;
                    }
                } else if mods.shift {
                    self.select_wall_range(&path, mods.command);
                    if let Some(di) = image_index {
                        self.gallery.goto(di);
                    }
                } else if mods.command {
                    self.toggle_wall_selection(&path);
                    if let Some(di) = image_index {
                        self.gallery.goto(di);
                    }
                } else {
                    self.select_only_wall(&path);
                    if let Some(di) = image_index {
                        self.gallery.goto(di);
                    }
                }
                cc.request_repaint();
            }
        }

        // 双击子文件夹：进入该目录
        if let Some(dir) = folder_clicked {
            self.open_directory(dir);
            cc.request_repaint();
            return;
        }

        // 按滚动方向排序：向下滚动时优先加载下方即将进入视口的项，
        // 向上滚动时优先加载上方/靠前的项
        order_thumb_indices(&mut visible_idx, &mut preload_idx, self.wall_scroll_dir);
        preload_idx.truncate(PRELOAD_MAX_ITEMS);
        // 滚动刚停止后先只加载可见项；延迟结束后再加入视口外预加载项
        let preload_enabled = now >= self.wall_preload_at;
        let visible: Vec<PathBuf> = visible_idx
            .iter()
            .filter_map(|&i| self.gallery.at(i).cloned())
            .collect();
        let preload: Vec<PathBuf> = if preload_enabled {
            preload_idx
                .iter()
                .filter_map(|&i| self.gallery.at(i).cloned())
                .collect()
        } else {
            Vec::new()
        };
        self.thumb_wants.push(ThumbWant {
            size: px_size,
            visible,
            preload,
        });
        if !preload_enabled && !preload_idx.is_empty() && self.wall_preload_at.is_finite() {
            let wait = (self.wall_preload_at - now).max(0.0);
            cc.request_repaint_after(std::time::Duration::from_secs_f64(wait));
        }

        if let Some(i) = clicked {
            self.gallery.goto(i);
            if double_clicked {
                self.open_single(cc);
                self.set_fullscreen(true, cc);
            }
            cc.request_repaint();
        }
        // 鼠标经过图片卡片即开始预加载全屏图；双击打开时直接复用缓存
        let hover_path = if double_clicked {
            None
        } else {
            hovered_index.and_then(|i| self.gallery.at(i).cloned())
        };
        self.update_hover_prefetch(hover_path, cc);
    }

    /// 绘制应用内拖拽时跟随光标的半透明卡片（预览 + 文件名 + 目标提示）
    fn render_internal_drag_ghost(&mut self, ctx: &Context) {
        let Some(drag) = self.internal_drag.as_ref() else {
            return;
        };
        let Some(pointer) = ctx.input(|i| i.pointer.latest_pos()) else {
            return;
        };
        let items = drag.items.clone();
        let Some(first) = items.first() else {
            return;
        };
        let drag_path = first.path.clone();
        let is_dir = first.is_dir;
        let item_count = items.len();
        let multi = item_count > 1;
        let pal = self.pal;
        let lang = self.lang;
        let screen = ctx.screen_rect();
        let name = drag_path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| drag_path.display().to_string());
        let shown_name = if multi {
            let count = item_count.to_string();
            lang.tr_args(K::DragItemsCount, &[("n", &count)])
        } else {
            truncate_name(&name, 36)
        };
        let target_text = self.drag_drop_target.as_ref().map(|dir| {
            let target_name = dir
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| dir.display().to_string());
            lang.tr_args(K::DragMoveTo, &[("name", &target_name)])
        });
        // 预览缩略图：当前单图纹理，或图片墙已缓存的缩略图
        let preview: Option<(TextureId, Vec2)> = if is_dir {
            None
        } else if let Some(loaded) = self.loaded.as_ref().filter(|l| l.path == drag_path) {
            Some((
                loaded.texture.id(),
                vec2(loaded.width as f32, loaded.height as f32),
            ))
        } else {
            let px = thumb_pixel_size(
                self.config.wall_cell.clamp(90.0, 320.0),
                ctx.pixels_per_point(),
            );
            self.thumbs
                .get_mut(&drag_path, px)
                .map(|t| (t.id(), t.size_vec2()))
        };

        // 跟随光标并限制在窗口内
        let mut ghost_pos = pointer + vec2(18.0, 18.0);
        ghost_pos.x = ghost_pos
            .x
            .min(screen.max.x - 240.0)
            .max(screen.min.x + 4.0);
        ghost_pos.y = ghost_pos.y.min(screen.max.y - 64.0).max(screen.min.y + 4.0);

        Area::new(Id::new("internal_drag_ghost"))
            .order(Order::Tooltip)
            .fixed_pos(ghost_pos)
            .interactable(false)
            .show(ctx, |ui| {
                Frame::none()
                    .fill(pal.window)
                    .stroke(Stroke::new(
                        1.0_f32,
                        if target_text.is_some() {
                            pal.accent
                        } else {
                            pal.stroke
                        },
                    ))
                    .rounding(Rounding::same(8.0))
                    .shadow(Shadow {
                        offset: vec2(0.0, 4.0),
                        blur: 14.0,
                        spread: 0.0,
                        color: Color32::from_black_alpha(90),
                    })
                    .inner_margin(Margin::symmetric(10.0, 8.0))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (preview_rect, _) =
                                ui.allocate_exact_size(Vec2::splat(44.0), Sense::hover());
                            let painter = ui.painter();
                            if multi {
                                // 多选拖拽：在后面叠一张错位卡片示意一叠文件
                                let back = Rect::from_min_size(
                                    preview_rect.min + vec2(6.0, -5.0),
                                    preview_rect.size(),
                                );
                                painter.rect_filled(back, 4.0, pal.card);
                                painter.rect_stroke(back, 4.0, Stroke::new(1.0_f32, pal.stroke));
                            }
                            painter.rect_filled(preview_rect, 4.0, pal.card);
                            if let Some((tex_id, tex_size)) = preview {
                                if tex_size.x > 0.0 && tex_size.y > 0.0 {
                                    let s = (preview_rect.width() / tex_size.x)
                                        .min(preview_rect.height() / tex_size.y);
                                    let dst =
                                        Rect::from_center_size(preview_rect.center(), tex_size * s);
                                    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                                    painter.with_clip_rect(preview_rect).image(
                                        tex_id,
                                        dst,
                                        uv,
                                        Color32::WHITE,
                                    );
                                }
                            } else if is_dir {
                                paint_folder_tile(painter, preview_rect, &pal);
                            } else {
                                // 没有可用缩略图时画一个通用图片图标
                                let icon = preview_rect.shrink(9.0);
                                painter.rect_stroke(icon, 3.0, Stroke::new(1.5_f32, pal.muted));
                                painter.circle_filled(
                                    icon.left_top() + vec2(6.0, 6.0),
                                    2.0,
                                    pal.muted,
                                );
                                let ridge = vec![
                                    pos2(icon.left() + 2.0, icon.bottom() - 2.0),
                                    pos2(icon.center().x - 2.0, icon.center().y + 1.0),
                                    pos2(icon.center().x + 2.0, icon.center().y + 4.0),
                                    pos2(icon.right() - 2.0, icon.center().y - 1.0),
                                ];
                                painter.add(Shape::line(ridge, Stroke::new(1.5_f32, pal.muted)));
                            }
                            if multi {
                                // 数量角标
                                let badge_center =
                                    pos2(preview_rect.right() - 1.0, preview_rect.top() + 1.0);
                                painter.circle_filled(badge_center, 9.0, pal.accent);
                                painter.text(
                                    badge_center,
                                    Align2::CENTER_CENTER,
                                    item_count.to_string(),
                                    FontId::proportional(10.0),
                                    pal.accent_text,
                                );
                            }
                            ui.add_space(4.0);
                            ui.vertical(|ui| {
                                ui.label(
                                    RichText::new(shown_name)
                                        .color(pal.text)
                                        .size(13.0)
                                        .strong(),
                                );
                                if let Some(target) = &target_text {
                                    ui.label(RichText::new(target).color(pal.accent).size(11.5));
                                }
                            });
                        });
                    });
            });
    }

    /// 从资源管理器拖入文件悬停在窗口上时，显示整窗“松开打开”提示
    fn render_drop_overlay(&self, ctx: &Context) {
        // 自身拖出刚结束时 winit 可能补发 hovered_files，短暂忽略
        if self
            .drag_out_ended
            .is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(400))
        {
            return;
        }
        let hovering = ctx.input(|i| !i.raw.hovered_files.is_empty());
        if !hovering {
            return;
        }
        let screen = ctx.screen_rect();
        let painter = ctx.layer_painter(LayerId::new(Order::Foreground, Id::new("drop_overlay")));
        painter.rect_filled(screen, 0.0, Color32::from_black_alpha(150));
        painter.rect_stroke(
            screen.shrink(8.0),
            14.0,
            Stroke::new(3.0_f32, self.pal.accent),
        );
        painter.text(
            screen.center(),
            Align2::CENTER_CENTER,
            self.lang.tr(K::DropOpenHint),
            FontId::proportional(24.0),
            Color32::WHITE,
        );
    }

    /// 渲染面板窗口（EXIF、帮助、设置、快速复制/移动）
    fn render_panels(&mut self, ctx: &Context) {
        let lang = self.lang;
        let pal = self.pal;
        match self.panel {
            Panel::Exif => {
                let mut open = true;
                Window::new(lang.tr(K::ExifTitle))
                    .open(&mut open)
                    .resizable(true)
                    .default_size(vec2(420.0, 500.0))
                    .show(ctx, |ui| {
                        if let Some(loaded) = &self.loaded {
                            if let Some(exif) = &loaded.exif {
                                ScrollArea::vertical().show(ui, |ui| {
                                    for (key, value) in &exif.entries {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(
                                                RichText::new(format!("{key}:"))
                                                    .strong()
                                                    .color(pal.accent),
                                            );
                                            ui.label(value);
                                        });
                                    }
                                });
                            } else {
                                ui.label(lang.tr(K::ExifNone));
                            }
                        } else {
                            ui.label(lang.tr(K::ExifNone));
                        }
                    });
                if !open {
                    self.panel = Panel::None;
                }
            }
            Panel::Help => {
                let mut open = true;
                let b = |a: Action| shortcuts::action_binding(&self.config, a).display();
                Window::new(lang.tr(K::HelpTitle))
                    .open(&mut open)
                    .resizable(true)
                    .default_size(vec2(540.0, 640.0))
                    .show(ctx, |ui| {
                        ScrollArea::vertical().show(ui, |ui| {
                            ui.heading(lang.tr(K::HelpNavigation));
                            ui.label(lang.tr_args(
                                K::HelpNavImages,
                                &[("prev", &b(Action::Prev)), ("next", &b(Action::Next))],
                            ));
                            ui.label(lang.tr_args(
                                K::HelpNavFirstLast,
                                &[("first", &b(Action::First)), ("last", &b(Action::Last))],
                            ));
                            ui.separator();
                            ui.heading(lang.tr(K::HelpDisplay));
                            ui.label(
                                lang.tr_args(
                                    K::HelpDisplayFitCycle,
                                    &[("key", &b(Action::FitCycle))],
                                ),
                            );
                            ui.label(lang.tr(K::HelpDisplayFitKeys));
                            ui.label(lang.tr(K::HelpDisplayZoom));
                            ui.label(lang.tr(K::HelpDisplayPan));
                            ui.label(lang.tr_args(
                                K::HelpDisplayFullscreen,
                                &[("key", &b(Action::Fullscreen))],
                            ));
                            ui.separator();
                            ui.heading(lang.tr(K::HelpPlayback));
                            ui.label(lang.tr_args(
                                K::HelpPlaybackSlideshow,
                                &[("key", &b(Action::Slideshow))],
                            ));
                            ui.label(
                                lang.tr_args(
                                    K::HelpPlaybackShuffle,
                                    &[("key", &b(Action::Shuffle))],
                                ),
                            );
                            ui.separator();
                            ui.heading(lang.tr(K::HelpEditing));
                            ui.label(lang.tr(K::HelpEditingRotate));
                            ui.label(lang.tr(K::HelpEditingCrop));
                            ui.label(lang.tr(K::HelpEditingResize));
                            ui.label(lang.tr(K::HelpEditingSave));
                            ui.separator();
                            ui.heading(lang.tr(K::HelpViews));
                            ui.label(lang.tr(K::HelpViewsDefault));
                            ui.label(
                                lang.tr_args(
                                    K::HelpViewsToggle,
                                    &[("key", &b(Action::ToggleView))],
                                ),
                            );
                            ui.label(lang.tr(K::HelpViewsEsc));
                            ui.label(lang.tr(K::HelpViewsWallZoom));
                            ui.label(
                                lang.tr_args(K::HelpViewsSidebar, &[("key", &b(Action::Sidebar))]),
                            );
                            ui.label(lang.tr(K::HelpViewsClick));
                            ui.label(lang.tr(K::HelpViewsMultiSelect));
                            ui.label(lang.tr(K::HelpViewsDrag));
                            ui.separator();
                            ui.heading(lang.tr(K::HelpFiles));
                            ui.label(
                                lang.tr_args(K::HelpFilesCopy, &[("key", &b(Action::QuickCopy))]),
                            );
                            ui.label(
                                lang.tr_args(K::HelpFilesMove, &[("key", &b(Action::QuickMove))]),
                            );
                            ui.label(lang.tr(K::HelpFilesDelete));
                            ui.label(lang.tr(K::HelpFilesOpen));
                            ui.label(lang.tr(K::HelpFilesOpenDir));
                            ui.label(lang.tr(K::HelpFilesUp));
                            ui.separator();
                            ui.heading(lang.tr(K::HelpOther));
                            ui.label(lang.tr_args(K::HelpOtherExif, &[("key", &b(Action::Exif))]));
                            ui.label(lang.tr_args(K::HelpOtherHelp, &[("key", &b(Action::Help))]));
                            ui.label(
                                lang.tr_args(
                                    K::HelpOtherPrefs,
                                    &[("key", &b(Action::Preferences))],
                                ),
                            );
                            ui.label(lang.tr(K::HelpOtherEsc));
                        });
                    });
                if !open {
                    self.panel = Panel::None;
                }
            }
            Panel::Settings => {
                match settings::show(ctx, &mut self.settings_ui, self.lang, &self.pal) {
                    SettingsResult::Apply => self.apply_settings(ctx, false),
                    SettingsResult::Ok => self.apply_settings(ctx, true),
                    SettingsResult::Cancel => {
                        self.settings_ui.cancel();
                        self.panel = Panel::None;
                    }
                    SettingsResult::None => {}
                }
            }
            Panel::QuickCopy | Panel::QuickMove => {
                let is_copy = self.panel == Panel::QuickCopy;
                let title = lang.tr(if is_copy {
                    K::QuickCopyTitle
                } else {
                    K::QuickMoveTitle
                });
                let mut open = true;
                let mut chosen: Option<usize> = None;
                Window::new(title)
                    .open(&mut open)
                    .resizable(false)
                    .default_size(vec2(440.0, 360.0))
                    .show(ctx, |ui| {
                        for i in 0..9 {
                            match self.config.resolve_dest(i) {
                                Some(dest) => {
                                    let label = format!("{}. {}", i + 1, dest.display());
                                    let btn = Button::new(label)
                                        .min_size(vec2(ui.available_width().max(200.0), 26.0));
                                    if ui.add(btn).clicked() {
                                        chosen = Some(i);
                                    }
                                }
                                None => {
                                    let idx = (i + 1).to_string();
                                    ui.label(
                                        RichText::new(
                                            lang.tr_args(K::QuickUnconfigured, &[("i", &idx)]),
                                        )
                                        .color(pal.muted),
                                    );
                                }
                            }
                        }
                        ui.separator();
                        ui.label(
                            RichText::new(lang.tr(K::QuickHint))
                                .small()
                                .color(pal.muted),
                        );
                    });
                if let Some(i) = chosen {
                    self.pending_quick = Some((is_copy, i));
                }
                if !open {
                    self.panel = Panel::None;
                }
            }
            Panel::None => {}
        }
    }

    /// 应用首选项草稿：保存配置、更新语言/主题/排序/缓存，需要时重新解码当前图片
    fn apply_settings(&mut self, ctx: &Context, close: bool) {
        let old_params = self.load_params();
        let old_sort = self.gallery.current_settings();
        let old_texture_options = self.thumb_texture_options();
        let old_thumb_threads = self.config.thumb_threads;

        let mut new_config = self.settings_ui.draft.clone();
        new_config.sanitize();
        shortcuts::sanitize_config(&mut new_config);
        self.config = new_config;
        self.config.save();
        self.set_status(K::StatusSettingsSaved);

        self.lang = Lang::from_config(&self.config.language);
        self.pal = Palette::from_config(&self.config);
        theme::apply(ctx, &self.config);

        self.settings_ui.draft = self.config.clone();
        self.settings_ui.capture = None;
        self.settings_ui.error = None;

        self.thumbs.set_capacity(self.config.thumb_cache_size);
        if self.config.thumb_threads != old_thumb_threads {
            self.thumbs.set_thread_count(self.config.thumb_threads);
        }
        self.thumbs.set_disk_cache(self.config.thumb_disk_cache);
        if self.thumb_texture_options() != old_texture_options {
            // 采样选项属于纹理创建参数，清掉旧缩略图让它们按新选项重建
            self.thumbs.clear();
        }
        // 缩放/采样设置或语言主题变更后，预加载缓存也一并失效
        self.prefetcher.clear();
        self.hovered_prefetch = None;
        if old_sort != self.config.sort_settings() {
            self.gallery.set_sort_settings(self.config.sort_settings());
        }

        let new_params = self.load_params();
        if new_params != old_params {
            self.replace_loaded(None);
            if self.view == View::Gallery && !self.gallery.files.is_empty() {
                self.load_current(ctx);
            }
        }

        if close {
            self.settings_ui.open = false;
            self.settings_ui.capture = None;
            self.panel = Panel::None;
        }
        ctx.request_repaint();
    }
}

impl eframe::App for App {
    fn on_exit(&mut self) {
        self.save_session();
    }

    /// 全屏切换和窗口尺寸调整期间，Windows 可能短暂展示刚清空的渲染表面。
    /// 使用不透明清屏色，避免默认半透明清屏与桌面合成造成黑闪。
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        let color = if self.fullscreen {
            Color32::BLACK
        } else {
            self.pal.bg
        };
        color.to_normalized_gamma_f32()
    }

    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        // 所有退役纹理只在帧首（尚未绘制任何内容）且确认经过多次成功 queue.submit 后才 drop 句柄，
        // 杜绝同帧 set/draw + free 及 surface 错误跳帧后 pending_writes 引用已销毁纹理。
        self.frame_seq = self.frame_seq.wrapping_add(1);
        self.retired_textures.begin_frame(self.frame_seq);
        self.thumbs.flush_retired(self.frame_seq);
        self.prefetcher.flush_retired(self.frame_seq);
        let now_time = ctx.input(|i| i.time);
        let native_fs = ctx.input(|i| i.viewport().fullscreen).unwrap_or(false);

        // 窗口最大化/还原会改变图片墙可视区域。布局列数随宽度改变后，
        // 原滚动偏移可能不再包含当前选中项，因此重新将当前图片滚入视口。
        let screen_size = ctx.screen_rect().size();
        let pixels_per_point = ctx.pixels_per_point();
        let viewport_changed = self.cached_screen_size != Vec2::ZERO
            && ((screen_size - self.cached_screen_size).length_sq() > 1.0
                || (pixels_per_point - self.cached_pixels_per_point).abs() > 0.01);
        if viewport_changed {
            // 每次窗口尺寸变化（含全屏切换的连续 WM_SIZE）后延长一小段补帧窗口，
            // 确保 ResizeBuffers 重建交换链或丢帧后立刻有新画面覆盖黑缓冲。
            self.fullscreen_settle_until = self.fullscreen_settle_until.max(now_time + 0.3);
            if self.view == View::Wall && self.wall_restore_offset.is_none() {
                self.wall_scroll_pending = true;
            }
            ctx.request_repaint();
        }
        self.cached_screen_size = screen_size;
        self.cached_pixels_per_point = pixels_per_point;
        // 每帧由侧边栏 / 图片墙重新计算当前拖拽放置目标
        self.drag_drop_target = None;

        // 处理从资源管理器拖入窗口的文件/目录
        self.handle_dropped_files(ctx);

        // 处理输入事件
        self.handle_key_events(ctx);
        self.handle_scroll(ctx);
        #[cfg(windows)]
        if self.win_cursor.is_none() {
            self.win_cursor = crate::win_cursor::ClosedHandCursor::install(_frame);
        }

        // 图片墙双击图片：先切到全屏单图（在绘制图片墙之前切换，避免首帧画出旧视图）
        let opened_from_wall = self.handle_wall_image_double_click(ctx);
        if !opened_from_wall {
            self.handle_pointer(ctx);
        }

        // 执行待处理动作
        self.run_pending(ctx);

        // 定期检查当前目录的图片变动，自动刷新图片墙/单图视图
        let watch_now = ctx.input(|i| i.time);
        if watch_now >= self.dir_watch_at {
            self.dir_watch_at = watch_now + DIR_WATCH_INTERVAL_SECS;
            if !self.gallery.scanning() {
                self.gallery.rescan();
            }
        }
        self.poll_directory_changes(ctx);

        // 轮询加载结果
        self.poll_loader(ctx);
        // 轮询悬停预加载结果；若当前正在加载的图片刚好预加载完成，直接采用
        let prefetch_params = self.load_params();
        let loaded_path = self.loaded.as_ref().map(|l| l.path.clone());
        self.prefetcher
            .poll(ctx, prefetch_params, loaded_path.as_deref());
        self.adopt_prefetched_if_loading(ctx);

        // 首帧：若以单图视图启动（命令行传了图片文件），加载该图片
        if !self.startup_done {
            self.startup_done = true;
            if self.view == View::Gallery && !self.gallery.files.is_empty() {
                self.load_current(ctx);
            }
        }

        // 每帧轮询缩略图生成结果（图片墙使用）
        self.thumb_wants.clear();
        let opts = self.thumb_texture_options();
        self.thumbs.poll(ctx.clone(), opts);

        // 幻灯片模式
        let dt = ctx.input(|i| i.stable_dt);
        if self.slideshow
            && self.view == View::Gallery
            && !self.loading
            && self.panel == Panel::None
            && !self.resize_open
            && self.confirm_delete.is_none()
        {
            self.slideshow_timer += dt;
            if self.slideshow_timer >= self.config.slideshow_secs {
                self.slideshow_timer = 0.0;
                self.navigate(1, ctx, true);
            }
        }

        // 状态栏计时器
        if self.status_timer > 0.0 {
            self.status_timer -= dt;
            if self.status_timer <= 0.0 {
                self.status_message = None;
            }
        }

        let pal = self.pal;

        // 左侧目录树面板
        if self.show_sidebar && !self.fullscreen {
            let quick_dirs = self.config.quick_access_dirs();
            let mut result = crate::sidebar::SidebarResult::default();
            let drag_info: Option<Vec<MoveItem>> =
                self.internal_drag.as_ref().map(|d| d.items.clone());
            let dragging = drag_info.is_some();
            SidePanel::left("dir_tree")
                .resizable(true)
                .default_width(240.0)
                .frame(Frame::none().fill(pal.sidebar))
                .show(ctx, |ui| {
                    let current = self.gallery.dir.clone();
                    let drag = drag_info.as_deref();
                    result = crate::sidebar::render(
                        ui,
                        &mut self.sidebar_state,
                        &current,
                        &quick_dirs,
                        self.lang,
                        &pal,
                        drag,
                    );
                });
            if !dragging {
                if let Some(dir) = result.add_quick {
                    if self.config.add_quick_access(&dir) {
                        self.config.save();
                    }
                }
                if let Some(dir) = result.remove_quick {
                    if self.config.remove_quick_access(&dir) {
                        self.config.save();
                    }
                }
                if let Some(dir) = result.open {
                    self.open_directory(dir);
                }
            }
            if let Some(dir) = result.drop_target {
                self.drag_drop_target = Some(dir);
            }
        }

        // 渲染主视图
        let central_bg = if self.fullscreen { Color32::BLACK } else { pal.bg };
        self.image_viewport_rect = self.compute_image_viewport(ctx);
        CentralPanel::default()
            .frame(Frame::none().fill(central_bg))
            .show(ctx, |ui| {
                // 顶部信息栏（全屏时隐藏，由全屏信息条代替）
                if !self.fullscreen {
                    self.render_top_bar(ui);
                    ui.separator();
                }
                self.viewport_rect = ui.max_rect();
                self.image_viewport_rect = self.compute_image_viewport(ui.ctx());
                match self.view {
                    View::Gallery => {
                        // 翻图时保留上一张已经上传到 GPU 的纹理，直到新图准备好后再原子替换。
                        // 从图片墙打开且仍在解码时，优先画目标图的缩略图占位，避免黑底 spinner。
                        if self.load_error {
                            ui.centered_and_justified(|ui| {
                                ui.colored_label(self.pal.error, self.lang.tr(K::LoadFailed));
                            });
                        } else if self.loaded.is_some() {
                            self.render_image(ui);
                        } else if !self.render_placeholder_image(ui) {
                            ui.centered_and_justified(|ui| {
                                if self.loading || self.gallery.scanning() {
                                    ui.spinner();
                                    ui.label(self.lang.tr(K::Loading));
                                } else {
                                    ui.label(self.lang.tr(K::NoImages));
                                }
                            });
                        }
                    }
                    View::Wall => {
                        self.render_wall(ui, ctx);
                    }
                }
            });

        // 应用内拖拽：在窗口内松开则移动，移出窗口则转为系统原生拖出
        self.update_internal_drag(ctx);

        // 全屏时隐藏顶部信息栏及其按钮；退出全屏后由顶部信息栏重新绘制
        if self.fullscreen {
            self.sort_menu_open = false;
            self.sort_submenu = SortSubmenu::None;
            self.sort_button_rect = Rect::NOTHING;
        }

        // 排序下拉菜单（在按钮之后绘制，保证显示在最上层）
        self.render_sort_popup(ctx);

        // 把本帧各视图的缩略图请求提交给后台线程池：可见项优先，其次是延迟后的预加载项；
        // 没有视图在请求缩略图时取消尚未开始的任务
        if self.thumb_wants.is_empty() {
            self.thumbs.cancel_pending();
        } else {
            self.thumbs.set_wanted(&self.thumb_wants);
        }

        // 渲染面板窗口
        self.render_panels(ctx);

        // 删除确认框（模态）
        if let Some((permanent, paths)) = self.confirm_delete.clone() {
            let lang = self.lang;
            let screen = ctx.screen_rect();
            Area::new(Id::new("confirm_backdrop"))
                .order(Order::Middle)
                .fixed_pos(screen.min)
                .interactable(true)
                .show(ctx, |ui| {
                    let (rect, _) = ui.allocate_exact_size(screen.size(), Sense::click_and_drag());
                    ui.painter()
                        .rect_filled(rect, 0.0, Color32::from_black_alpha(130));
                });

            let msg = if paths.len() == 1 {
                let path = &paths[0];
                let name = path
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| path.display().to_string());
                if permanent {
                    lang.tr_args(K::ConfirmDeletePermanent, &[("name", &name)])
                } else {
                    lang.tr_args(K::ConfirmTrash, &[("name", &name)])
                }
            } else {
                let n = paths.len().to_string();
                if permanent {
                    lang.tr_args(K::ConfirmDeletePermanentMany, &[("n", &n)])
                } else {
                    lang.tr_args(K::ConfirmTrashMany, &[("n", &n)])
                }
            };
            let mut confirmed = false;
            let mut cancelled = false;
            Window::new(lang.tr(K::ConfirmDeleteTitle))
                .order(Order::Foreground)
                .collapsible(false)
                .resizable(false)
                .title_bar(true)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .fixed_size(vec2(440.0, 150.0))
                .show(ctx, |ui| {
                    ui.add_space(4.0);
                    ui.label(msg);
                    ui.add_space(12.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let yes_label = if permanent {
                            lang.tr(K::ConfirmDeleteYes)
                        } else {
                            lang.tr(K::ConfirmTrashYes)
                        };
                        let yes_btn =
                            Button::new(RichText::new(yes_label).strong().color(pal.accent_text))
                                .fill(pal.accent)
                                .min_size(vec2(120.0, 28.0));
                        if ui.add(yes_btn).clicked() {
                            confirmed = true;
                        }
                        let cancel_btn = Button::new(lang.tr(K::Cancel)).min_size(vec2(88.0, 28.0));
                        if ui.add(cancel_btn).clicked() {
                            cancelled = true;
                        }
                    });
                });
            if confirmed {
                self.confirm_delete = None;
                self.perform_delete(ctx, paths, permanent);
            } else if cancelled {
                self.confirm_delete = None;
            }
        }

        // 缩放对话框
        if self.resize_open {
            let mut open = true;
            let mut submit = false;
            let mut cancel = false;
            let resize_lang = self.lang;
            Window::new(resize_lang.tr(K::ResizeTitle))
                .open(&mut open)
                .resizable(false)
                .default_size(vec2(340.0, 170.0))
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(resize_lang.tr(K::ResizeWidth));
                        ui.text_edit_singleline(&mut self.resize_width);
                    });
                    ui.horizontal(|ui| {
                        ui.label(resize_lang.tr(K::ResizeHeight));
                        ui.text_edit_singleline(&mut self.resize_height);
                    });
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button(resize_lang.tr(K::Ok)).clicked() {
                            submit = true;
                        }
                        if ui.button(resize_lang.tr(K::Cancel)).clicked() {
                            cancel = true;
                        }
                    });
                });
            if submit {
                if let (Ok(w), Ok(h)) = (
                    self.resize_width.trim().parse::<u32>(),
                    self.resize_height.trim().parse::<u32>(),
                ) {
                    if w > 0 && h > 0 {
                        self.pending_resize = Some((w, h));
                    }
                }
                self.resize_open = false;
            }
            if cancel || !open {
                self.resize_open = false;
            }
        }

        // 全屏信息条（显示在全屏左上角）
        if self.fullscreen && self.config.fullscreen_info_bar {
            if let Some(text) = self.fullscreen_info_text() {
                let overlay = pal.overlay;
                let overlay_text = pal.overlay_text;
                // 信息条锚定全屏（视口）左上角，而非图片位置
                let anchor_pos = self.viewport_rect.left_top() + vec2(12.0, 12.0);
                Area::new(Id::new("fullscreen_info_bar"))
                    .order(Order::Foreground)
                    .fixed_pos(anchor_pos)
                    .interactable(false)
                    .show(ctx, |ui| {
                        Frame::none()
                            .fill(overlay)
                            .rounding(Rounding::same(6.0))
                            .inner_margin(Margin::symmetric(14.0, 6.0))
                            .show(ui, |ui| {
                                // 信息条内容单行显示：不换行、不截断，按文本自然宽度撑开
                                ui.add(
                                    Label::new(RichText::new(text).color(overlay_text).size(13.0))
                                        .extend(),
                                );
                            });
                    });
            }
        }

        // 拖拽中的半透明跟随卡片
        self.render_internal_drag_ghost(ctx);

        // 从资源管理器拖入文件悬停时的整窗提示（画在最上层）
        self.render_drop_overlay(ctx);

        // 拖出窗口：在帧末执行 OLE 拖拽（阻塞到松开鼠标），随后重置鼠标状态
        if let Some(paths) = self.pending_drag_out.take() {
            let outcome = crate::dragdrop::drag_paths(&paths);
            self.finish_drag_out(ctx, &paths, outcome);
        }

        // 同步原生窗口标题（设置变更/图片切换时才发送）
        let title = self.window_title();
        if title != self.last_title {
            self.last_title = title.clone();
            ctx.send_viewport_cmd(ViewportCommand::Title(title));
        }

        // 全屏切换过渡期持续提交完整画面：覆盖异步 WM_SIZE、DWM 合成切换以及
        // surface 错误重建导致的跳帧，避免屏幕停留在黑色/旧交换链缓冲上。稳定后自动恢复事件驱动重绘。
        if now_time < self.fullscreen_settle_until || native_fs != self.fullscreen {
            ctx.request_repaint();
        }

        // 请求重绘（幻灯片/状态栏动画/缩略图生成中需要）
        if self.slideshow || self.status_timer > 0.0 || self.loading || self.thumbs.has_inflight() {
            ctx.request_repaint();
        }
        if self.gallery.scanning() {
            ctx.request_repaint_after(std::time::Duration::from_millis(30));
        }
        // 安排下一次目录变动检查
        let watch_wait = (self.dir_watch_at - watch_now).max(0.0);
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(watch_wait));
    }
}

/// 排序字段的界面名称
fn sort_field_label(lang: Lang, field: SortField) -> &'static str {
    match field {
        SortField::Name => lang.tr(K::SortName),
        SortField::Modified => lang.tr(K::SortModified),
        SortField::Type => lang.tr(K::SortType),
        SortField::Size => lang.tr(K::SortSize),
        SortField::Created => lang.tr(K::SortCreated),
        SortField::Extension => lang.tr(K::SortExtension),
        SortField::Attributes => lang.tr(K::SortAttributes),
        SortField::Dimensions => lang.tr(K::SortDimensions),
        SortField::Duration => lang.tr(K::SortDuration),
    }
}

/// “分组依据”当前值文本
fn group_by_label(lang: Lang, group: GroupBy) -> String {
    match group {
        GroupBy::None => lang.tr(K::SortGroupNone).to_string(),
        GroupBy::Name => lang.tr(K::SortName).to_string(),
        GroupBy::Modified => lang.tr(K::SortModified).to_string(),
        GroupBy::Type => lang.tr(K::SortType).to_string(),
        GroupBy::Size => lang.tr(K::SortSize).to_string(),
        GroupBy::Created => lang.tr(K::SortCreated).to_string(),
        GroupBy::Extension => lang.tr(K::SortExtension).to_string(),
        GroupBy::Attributes => lang.tr(K::SortAttributes).to_string(),
        GroupBy::Dimensions => lang.tr(K::SortDimensions).to_string(),
        GroupBy::Duration => lang.tr(K::SortDuration).to_string(),
    }
}

/// 把画廊返回的分组键转换为当前语言的分组标题
fn group_label(lang: Lang, key: &str) -> String {
    match key {
        "date_today" => lang.tr(K::GroupDateToday).to_string(),
        "date_yesterday" => lang.tr(K::GroupDateYesterday).to_string(),
        "date_week" => lang.tr(K::GroupDateThisWeek).to_string(),
        "date_month" => lang.tr(K::GroupDateThisMonth).to_string(),
        "date_earlier" => lang.tr(K::GroupDateEarlier).to_string(),
        "size_0" => lang.tr(K::GroupSize0).to_string(),
        "size_1" => lang.tr(K::GroupSize1).to_string(),
        "size_2" => lang.tr(K::GroupSize2).to_string(),
        "size_3" => lang.tr(K::GroupSize3).to_string(),
        "size_4" => lang.tr(K::GroupSize4).to_string(),
        "attr_normal" => lang.tr(K::GroupAttrNormal).to_string(),
        "attr_readonly" => lang.tr(K::GroupAttrReadOnly).to_string(),
        "attr_hidden" => lang.tr(K::GroupAttrHidden).to_string(),
        "attr_system" => lang.tr(K::GroupAttrSystem).to_string(),
        "dim_unknown" => lang.tr(K::GroupDimUnknown).to_string(),
        "dim_lt1" => lang.tr(K::GroupDimLt1).to_string(),
        "dim_1_4" => lang.tr(K::GroupDim1to4).to_string(),
        "dim_4_16" => lang.tr(K::GroupDim4to16).to_string(),
        "dim_gt16" => lang.tr(K::GroupDimGt16).to_string(),
        "dur_static" => lang.tr(K::GroupDurStatic).to_string(),
        "dur_lt5" => lang.tr(K::GroupDurLt5).to_string(),
        "dur_5_30" => lang.tr(K::GroupDur5to30).to_string(),
        "dur_gt30" => lang.tr(K::GroupDurGt30).to_string(),
        "ext_none" => lang.tr(K::GroupOther).to_string(),
        "folder" => lang.tr(K::SortFolders).to_string(),
        k if k.starts_with('.') => k.to_string(),
        k => k.to_ascii_uppercase(),
    }
}

/// 排序浮层菜单的统一外框
fn sort_menu_frame(pal: &Palette) -> Frame {
    let (bg, border, shadow_alpha) = if pal.light {
        (Color32::from_gray(249), Color32::from_gray(206), 70)
    } else {
        (
            Color32::from_rgb(43, 43, 43),
            Color32::from_rgb(72, 72, 72),
            120,
        )
    };
    Frame::none()
        .fill(bg)
        .stroke(Stroke::new(1.0_f32, border))
        .rounding(Rounding::same(10.0))
        .shadow(Shadow {
            offset: vec2(0.0, 4.0),
            blur: 18.0,
            spread: 0.0,
            color: Color32::from_black_alpha(shadow_alpha),
        })
        .inner_margin(Margin::same(6.0))
}

/// 排序菜单中的一行（可带选中勾、右侧值和子菜单箭头）
#[allow(clippy::too_many_arguments)]
fn sort_menu_row(
    ui: &mut Ui,
    width: f32,
    height: f32,
    text: &str,
    selected: bool,
    right_text: Option<&str>,
    chevron: bool,
    pal: &Palette,
    hover_bg: Color32,
    normal_text: Color32,
    muted_text: Color32,
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    if resp.hovered() {
        ui.painter().rect_filled(rect, 6.0, hover_bg);
    }
    let painter = ui.painter();
    let cy = rect.center().y;
    if selected {
        let check = vec![
            pos2(rect.left() + 8.0, cy),
            pos2(rect.left() + 12.0, cy + 4.5),
            pos2(rect.left() + 20.0, cy - 5.0),
        ];
        painter.add(Shape::line(check, Stroke::new(2.0_f32, pal.accent)));
    }
    painter.text(
        pos2(rect.left() + 30.0, cy),
        Align2::LEFT_CENTER,
        text,
        FontId::proportional(SORT_MENU_FONT_SIZE),
        if selected { pal.text } else { normal_text },
    );
    let mut right_x = rect.right() - 10.0;
    if chevron {
        let cx = rect.right() - 13.0;
        let pts = vec![
            pos2(cx - 2.5, cy - 5.0),
            pos2(cx + 2.5, cy),
            pos2(cx - 2.5, cy + 5.0),
        ];
        painter.add(Shape::line(pts, Stroke::new(1.5_f32, muted_text)));
        right_x = rect.right() - 27.0;
    }
    if let Some(value) = right_text {
        painter.text(
            pos2(right_x, cy),
            Align2::RIGHT_CENTER,
            value,
            FontId::proportional(SORT_MENU_FONT_SIZE),
            muted_text,
        );
    }
    resp
}

/// 图片墙中的子文件夹卡片图标
fn paint_folder_tile(painter: &Painter, img_box: Rect, pal: &Palette) {
    let s = img_box.width().min(img_box.height());
    let w = (s * 0.46).clamp(46.0, 84.0);
    let h = w * 0.72;
    let body = Rect::from_center_size(img_box.center() + vec2(0.0, h * 0.08), vec2(w, h));
    let tab = Rect::from_min_size(
        pos2(body.left() + w * 0.08, body.top() - h * 0.16),
        vec2(w * 0.38, h * 0.20),
    );
    painter.rect_filled(tab, 2.5, pal.folder_stroke);
    painter.rect_filled(body, 4.0, pal.folder);
    painter.rect_stroke(body, 4.0, Stroke::new(1.0_f32, pal.folder_stroke));
    let shine = Rect::from_min_size(
        pos2(body.left() + w * 0.10, body.top() + h * 0.18),
        vec2(w * 0.55, 2.0),
    );
    painter.rect_filled(shine, 1.0, pal.folder_open);
}

/// 按滚动方向排列缩略图索引（索引升序对应画布中从上到下 / 从左到右，
/// 滚动偏移增大即向索引增大的方向移动）：
/// - 可见项：向滚动方向排序（向下滚动按索引升序，向上滚动按索引降序）；
/// - 预加载项：沿滚动方向从当前视口向外排列，先加载即将进入视口的项，再加载更远的项。
fn order_thumb_indices(visible: &mut Vec<usize>, preload: &mut Vec<usize>, dir: f32) {
    if dir < 0.0 {
        visible.reverse();
    }
    let (Some(&first), Some(&last)) = (visible.iter().min(), visible.iter().max()) else {
        if dir < 0.0 {
            preload.reverse();
        }
        return;
    };
    // preload 按索引升序收集：i > last 的升序即向下滚动时由近到远，
    // i < first 的降序即向上滚动时由近到远
    let below: Vec<usize> = preload.iter().copied().filter(|&i| i > last).collect();
    let above: Vec<usize> = preload
        .iter()
        .copied()
        .filter(|&i| i < first)
        .rev()
        .collect();
    let mut ordered = Vec::with_capacity(preload.len());
    if dir < 0.0 {
        ordered.extend(above);
        ordered.extend(below);
    } else {
        ordered.extend(below);
        ordered.extend(above);
    }
    *preload = ordered;
}

/// 在图片区域下方绘制棋盘格（仅绘制可见部分）
fn paint_checkerboard(
    painter: &Painter,
    visible: Rect,
    origin: Pos2,
    dark: Color32,
    light: Color32,
) {
    const CELL: f32 = 16.0;
    painter.rect_filled(visible, 0.0, dark);
    let start_col = ((visible.min.x - origin.x) / CELL).floor() as i64;
    let end_col = ((visible.max.x - origin.x) / CELL).ceil() as i64;
    let start_row = ((visible.min.y - origin.y) / CELL).floor() as i64;
    let end_row = ((visible.max.y - origin.y) / CELL).ceil() as i64;
    for row in start_row..end_row {
        for col in start_col..end_col {
            if (row + col) & 1 == 0 {
                continue;
            }
            let x = origin.x + col as f32 * CELL;
            let y = origin.y + row as f32 * CELL;
            let cell = Rect::from_min_size(pos2(x, y), Vec2::splat(CELL)).intersect(visible);
            if cell.is_positive() {
                painter.rect_filled(cell, 0.0, light);
            }
        }
    }
}

/// 截断过长文件名（保留字符数上限，超出用 … 结尾）
fn truncate_name(name: &str, max_chars: usize) -> String {
    let count = name.chars().count();
    if count <= max_chars {
        name.to_string()
    } else {
        let keep = max_chars.saturating_sub(1).max(1);
        let mut s: String = name.chars().take(keep).collect();
        s.push('…');
        s
    }
}

/// 解析初始路径：可以是文件或目录
fn resolve_initial_path(path: Option<&str>) -> (PathBuf, Option<PathBuf>) {
    if let Some(p) = path {
        let path = PathBuf::from(p);
        if path.is_file() {
            if let Some(parent) = path.parent() {
                return (parent.to_path_buf(), Some(path));
            }
        } else if path.is_dir() {
            return (path, None);
        }
    }
    // 默认使用图片目录
    let home = directories::UserDirs::new()
        .map(|u| u.picture_dir().unwrap_or(u.home_dir()).to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."));
    (home, None)
}

const RAW_NO_INPLACE_ERR: &str =
    "RAW 文件不支持原地编辑，请使用“另存为”导出为 PNG/JPEG/WebP";

/// 旋转图片文件
fn rotate_image_file(path: &Path, degrees: i32, jpeg_quality: u8) -> Result<(), String> {
    if crate::raw::is_raw_path(path) {
        return Err(RAW_NO_INPLACE_ERR.to_string());
    }
    let reader = image::ImageReader::open(path)
        .map_err(|e| e.to_string())?
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let img = reader.decode().map_err(|e| e.to_string())?;
    let rotated = match degrees {
        90 => img.rotate90(),
        -90 => img.rotate270(),
        180 => img.rotate180(),
        _ => img,
    };
    save_dynamic_image(&rotated, path, jpeg_quality)
}

/// 裁剪图片文件（rect 为像素坐标）
fn crop_image_file(path: &Path, crop_rect: Rect, jpeg_quality: u8) -> Result<(), String> {
    if crate::raw::is_raw_path(path) {
        return Err(RAW_NO_INPLACE_ERR.to_string());
    }
    let reader = image::ImageReader::open(path)
        .map_err(|e| e.to_string())?
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let img = reader.decode().map_err(|e| e.to_string())?;
    let x = crop_rect.min.x.max(0.0) as u32;
    let y = crop_rect.min.y.max(0.0) as u32;
    let width = (crop_rect.max.x - crop_rect.min.x).max(1.0) as u32;
    let height = (crop_rect.max.y - crop_rect.min.y).max(1.0) as u32;
    let cropped = image::imageops::crop_imm(&img, x, y, width, height).to_image();
    let cropped_dyn = image::DynamicImage::ImageRgba8(cropped);
    save_dynamic_image(&cropped_dyn, path, jpeg_quality)
}

/// 缩放图片文件（使用设置中的缩放滤波器）
fn resize_image_file(
    path: &Path,
    width: u32,
    height: u32,
    filter: crate::config::ScaleFilter,
    jpeg_quality: u8,
) -> Result<(), String> {
    if crate::raw::is_raw_path(path) {
        return Err(RAW_NO_INPLACE_ERR.to_string());
    }
    let reader = image::ImageReader::open(path)
        .map_err(|e| e.to_string())?
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let img = reader.decode().map_err(|e| e.to_string())?;
    let resized = image::imageops::resize(&img, width, height, crate::decode::image_filter(filter));
    let resized_dyn = image::DynamicImage::ImageRgba8(resized);
    save_dynamic_image(&resized_dyn, path, jpeg_quality)
}

/// 保存图片文件（原地覆盖或另存为）
fn save_image_file(src: &Path, dest: &Path, jpeg_quality: u8) -> Result<(), String> {
    if crate::raw::is_raw_path(src) {
        return Err(RAW_NO_INPLACE_ERR.to_string());
    }
    if crate::raw::is_raw_path(dest) {
        return Err("不能将图片保存为 RAW 格式，请另存为 PNG/JPEG/WebP".to_string());
    }
    let reader = image::ImageReader::open(src)
        .map_err(|e| e.to_string())?
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let img = reader.decode().map_err(|e| e.to_string())?;
    save_dynamic_image(&img, dest, jpeg_quality)
}

/// 将 RAW 文件解码后导出为普通格式（PNG/JPEG/WebP）
fn save_raw_export(
    src: &Path,
    dest: &Path,
    jpeg_quality: u8,
    filter: crate::config::ScaleFilter,
) -> Result<(), String> {
    if crate::raw::is_raw_path(dest) {
        return Err("不能将图片保存为 RAW 格式，请另存为 PNG/JPEG/WebP".to_string());
    }
    let (w, h, _, _, rgba) = crate::raw::decode_for_display(
        src,
        filter,
        None,
        crate::raw::RawDecodeParams::export(),
    )?;
    let img = image::RgbaImage::from_raw(w, h, rgba)
        .ok_or_else(|| "RAW 解码结果尺寸不匹配".to_string())?;
    save_dynamic_image(&image::DynamicImage::ImageRgba8(img), dest, jpeg_quality)
}

fn is_jpeg_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| {
            matches!(
                e.to_ascii_lowercase().as_str(),
                "jpg" | "jpeg" | "jpe" | "jfif"
            )
        })
        .unwrap_or(false)
}

/// 保存 DynamicImage 到文件（根据扩展名选择格式；JPEG 使用设置的质量）
fn save_dynamic_image(
    img: &image::DynamicImage,
    path: &Path,
    jpeg_quality: u8,
) -> Result<(), String> {
    if crate::raw::is_raw_path(path) {
        return Err("RAW 格式不支持写入，请另存为 PNG/JPEG/WebP".to_string());
    }
    if is_jpeg_path(path) {
        let mut file = std::fs::File::create(path).map_err(|e| e.to_string())?;
        let rgb = img.to_rgb8();
        let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(
            &mut file,
            jpeg_quality.clamp(1, 100),
        );
        encoder.encode_image(&rgb).map_err(|e| e.to_string())?;
        Ok(())
    } else {
        img.save(path).map_err(|e| e.to_string())
    }
}
