use crate::config::Config;
use crate::gallery::Gallery;
use crate::loader::{ImageLoader, Loaded};
use crate::sidebar::SidebarState;
use crate::thumbs::ThumbCache;
use egui::*;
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

/// 应用主状态
pub struct App {
    gallery: Gallery,
    config: Config,
    loader: ImageLoader,
    thumbs: ThumbCache,
    sidebar_state: SidebarState,
    /// 目录树根目录
    /// 侧边栏是否可见
    show_sidebar: bool,
    loaded: Option<Loaded>,
    loading: bool,
    load_error: Option<String>,

    // 视图状态
    fit_mode: FitMode,
    zoom: f32,
    pan: Vec2,
    fullscreen: bool,
    slideshow: bool,
    slideshow_timer: f32,
    show_panel: bool,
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
    /// 中央面板的实际显示区域（用于居中/裁剪坐标换算）
    viewport_rect: Rect,
    /// 图片墙单个缩略图尺寸（Ctrl+滚轮调整）
    wall_cell: f32,
    /// 启动时是否已完成首帧初始化加载
    startup_done: bool,
}

impl App {
    pub fn new(initial_path: Option<String>) -> Self {
        let config = Config::load();
        let show_panel = config.show_panel;
        let (dir, file) = resolve_initial_path(initial_path.as_deref());
        let mut gallery = Gallery::new(dir);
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

        Self {
            gallery,
            config,
            loader: ImageLoader::new(),
            thumbs: ThumbCache::new(),
            sidebar_state: SidebarState::default(),
            show_sidebar: true,
            loaded: None,
            loading: false,
            load_error: None,
            fit_mode: FitMode::Window,
            zoom: 1.0,
            pan: Vec2::ZERO,
            fullscreen: false,
            slideshow: false,
            slideshow_timer: 0.0,
            show_panel,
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
            viewport_rect: Rect::from_min_max(pos2(0.0, 0.0), pos2(800.0, 600.0)),
            wall_cell: 180.0,
            startup_done: false,
        }
    }

    /// 加载当前图片
    fn load_current(&mut self, cc: &Context) {
        let path = match self.gallery.current() {
            Some(p) => p.clone(),
            None => {
                self.loaded = None;
                self.loading = false;
                self.load_error = None;
                return;
            }
        };
        self.loading = true;
        self.load_error = None;
        self.loader.request(path, cc.clone());
        // 重置视图状态
        self.zoom = 1.0;
        self.pan = Vec2::ZERO;
        self.fit_mode = FitMode::Window;
        self.crop_start = None;
        self.crop_current = None;
    }

    /// 轮询加载结果
    fn poll_loader(&mut self, cc: &Context) {
        match self.loader.poll() {
            Some(loaded) => {
                if self.view != View::Gallery || self.gallery.current() != Some(&loaded.path) {
                    return;
                }
                self.loaded = Some(loaded);
                self.loading = false;
                self.load_error = None;
                cc.request_repaint();
            }
            None => {
                // 有请求但没拿到结果：检查是否加载失败（loader 内部已打印日志）
                if self.loading {
                    // 若请求已发出且无新图，尝试检测失败
                    if self.loader.failed() {
                        self.loading = false;
                        self.load_error = Some("图片加载失败（格式不支持或文件损坏）".to_string());
                        cc.request_repaint();
                    }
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

    /// 设置状态消息
    fn set_status(&mut self, msg: String) {
        self.status_message = Some(msg);
        self.status_timer = 3.0;
    }

    /// 打开目录（默认进入图片墙视图）
    fn open_directory(&mut self, dir: PathBuf, _cc: &Context) {
        self.gallery = Gallery::new(dir);
        self.slideshow = false;
        self.view = View::Wall;
        self.loaded = None;
        self.loading = false;
        self.load_error = None;
        self.edit_mode = EditMode::None;
        self.crop_start = None;
        self.crop_current = None;
    }

    /// 打开单图视图（当前选中项）；图片未变化时保留已加载内容
    fn open_single(&mut self, cc: &Context) {
        self.view = View::Gallery;
        let need_load = match &self.loaded {
            Some(l) => Some(&l.path) != self.gallery.current(),
            None => true,
        };
        if need_load {
            self.load_current(cc);
        }
    }

    /// 执行待处理动作
    fn run_pending(&mut self, cc: &Context) {
        if let Some(delta) = self.pending_nav.take() {
            match delta {
                1 => self.gallery.next(),
                -1 => self.gallery.prev(),
                _ => {}
            }
            if self.view == View::Gallery {
                self.load_current(cc);
            }
        }
        if self.pending_first {
            self.pending_first = false;
            self.gallery.first();
            if self.view == View::Gallery {
                self.load_current(cc);
            }
        }
        if self.pending_last {
            self.pending_last = false;
            self.gallery.last();
            if self.view == View::Gallery {
                self.load_current(cc);
            }
        }
        if self.pending_shuffle {
            self.pending_shuffle = false;
            self.gallery.toggle_shuffle();
            if self.view == View::Gallery {
                self.load_current(cc);
            }
        }
        if let Some(deg) = self.pending_rotate.take() {
            if self.view != View::Gallery {
                // 图片墙视图下忽略编辑操作
            } else if let Some(loaded) = &self.loaded {
                let path = loaded.path.clone();
                match rotate_image_file(&path, deg) {
                    Ok(()) => {
                        self.set_status(format!("已旋转 {deg}°"));
                        self.load_current(cc);
                    }
                    Err(e) => self.set_status(format!("旋转失败: {e}")),
                }
            }
        }
        if self.pending_delete_trash {
            self.pending_delete_trash = false;
            self.delete_current(cc, false);
        }
        if self.pending_delete_perm {
            self.pending_delete_perm = false;
            self.delete_current(cc, true);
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
                if let Some(loaded) = &self.loaded {
                    let path = loaded.path.clone();
                    match resize_image_file(&path, w, h) {
                        Ok(()) => {
                            self.set_status(format!("已缩放到 {w}x{h}"));
                            self.load_current(cc);
                        }
                        Err(e) => self.set_status(format!("缩放失败: {e}")),
                    }
                }
            }
        }
        if let Some(rect) = self.pending_crop.take() {
            if self.view == View::Gallery {
                if let Some(loaded) = &self.loaded {
                    let path = loaded.path.clone();
                    match crop_image_file(&path, rect) {
                        Ok(()) => {
                            self.set_status("已裁剪".to_string());
                            self.load_current(cc);
                        }
                        Err(e) => self.set_status(format!("裁剪失败: {e}")),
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
            self.open_directory(dir, cc);
        }
        if self.pending_up_dir {
            self.pending_up_dir = false;
            if let Some(parent) = self.gallery.dir.parent() {
                let dir = parent.to_path_buf();
                self.open_directory(dir, cc);
            }
        }
        if self.pending_toggle_sidebar {
            self.pending_toggle_sidebar = false;
            self.show_sidebar = !self.show_sidebar;
        }
    }

    /// 删除当前图片（图片墙视图按选中缩略图，单图视图按已加载图片）
    fn delete_to_trash(&mut self, cc: &Context) {
        self.delete_current(cc, false);
    }

    /// 永久删除
    fn delete_permanent(&mut self, cc: &Context) {
        self.delete_current(cc, true);
    }

    fn delete_current(&mut self, cc: &Context, permanent: bool) {
        let path = match self.view {
            View::Wall => match self.gallery.current() {
                Some(p) => p.clone(),
                None => return,
            },
            View::Gallery => match &self.loaded {
                Some(l) => l.path.clone(),
                None => return,
            },
        };
        let result: Result<(), String> = if permanent {
            std::fs::remove_file(&path).map_err(|e| e.to_string())
        } else {
            trash::delete(&path).map_err(|e| e.to_string())
        };
        match result {
            Ok(()) => {
                self.set_status(
                    if permanent {
                        "已永久删除"
                    } else {
                        "已移到回收站"
                    }
                    .to_string(),
                );
                if let Some(real) = self.gallery.real_index() {
                    self.gallery.remove_file(real);
                }
                self.gallery.rescan();
                let removed_loaded = self
                    .loaded
                    .as_ref()
                    .map(|l| l.path == path)
                    .unwrap_or(false);
                if removed_loaded {
                    self.loaded = None;
                    self.loading = false;
                }
                if self.view == View::Gallery {
                    self.load_current(cc);
                }
            }
            Err(e) => self.set_status(format!("删除失败: {e}")),
        }
    }

    /// 保存图片（原地覆盖）
    fn save_image(&mut self, cc: &Context) {
        if let Some(loaded) = &self.loaded {
            let path = loaded.path.clone();
            match save_image_file(&path, &path) {
                Ok(()) => {
                    self.set_status("已保存".to_string());
                    self.load_current(cc);
                }
                Err(e) => self.set_status(format!("保存失败: {e}")),
            }
        }
    }

    /// 另存为
    fn save_as(&mut self) {
        if let Some(loaded) = &self.loaded {
            let path = loaded.path.clone();
            let default_name = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("image")
                .to_string();
            if let Some(save_path) = rfd::FileDialog::new()
                .set_file_name(format!("{default_name}.png"))
                .add_filter("PNG", &["png"])
                .add_filter("JPEG", &["jpg", "jpeg"])
                .add_filter("WebP", &["webp"])
                .save_file()
            {
                match save_image_file(&path, &save_path) {
                    Ok(()) => self.set_status(format!("已另存为 {}", save_path.display())),
                    Err(e) => self.set_status(format!("另存为失败: {e}")),
                }
            }
        }
    }

    /// 快速复制到目标目录
    fn quick_copy(&mut self, dest_index: usize) {
        if let Some(loaded) = &self.loaded {
            let path = loaded.path.clone();
            match self.config.resolve_dest(dest_index) {
                Some(dest_dir) => {
                    if !dest_dir.is_dir() {
                        self.set_status("目标目录不存在".to_string());
                        return;
                    }
                    let file_name = path.file_name().unwrap_or_default();
                    let dest_path = dest_dir.join(file_name);
                    match std::fs::copy(&path, &dest_path) {
                        Ok(_) => self.set_status(format!("已复制到 {}", dest_path.display())),
                        Err(e) => self.set_status(format!("复制失败: {e}")),
                    }
                }
                None => self.set_status("未配置目标目录".to_string()),
            }
        }
    }

    /// 快速移动到目标目录
    fn quick_move(&mut self, dest_index: usize, cc: &Context) {
        if let Some(loaded) = &self.loaded {
            let path = loaded.path.clone();
            match self.config.resolve_dest(dest_index) {
                Some(dest_dir) => {
                    if !dest_dir.is_dir() {
                        self.set_status("目标目录不存在".to_string());
                        return;
                    }
                    let file_name = path.file_name().unwrap_or_default();
                    let dest_path = dest_dir.join(file_name);
                    match std::fs::rename(&path, &dest_path) {
                        Ok(()) => {
                            self.set_status(format!("已移动到 {}", dest_path.display()));
                            self.gallery.rescan();
                            self.load_current(cc);
                        }
                        Err(e) => self.set_status(format!("移动失败: {e}")),
                    }
                }
                None => self.set_status("未配置目标目录".to_string()),
            }
        }
    }

    /// 打开所在目录
    fn open_containing_dir(&mut self) {
        if let Some(loaded) = &self.loaded {
            let dir = loaded.path.parent().unwrap_or(Path::new("."));
            if let Err(e) = open::that(dir) {
                self.set_status(format!("打开目录失败: {e}"));
            }
        }
    }

    /// 打开文件对话框
    fn open_file_dialog(&mut self, cc: &Context) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("Images", crate::gallery::IMAGE_EXTS)
            .pick_file()
        {
            if let Some(parent) = path.parent() {
                self.gallery = Gallery::new(parent.to_path_buf());
                if let Some(pos) = self.gallery.files.iter().position(|p| p == &path) {
                    self.gallery.index = pos;
                }
                self.view = View::Gallery;
                self.load_current(cc);
            }
        }
    }

    /// 处理键盘事件
    fn handle_key_events(&mut self, ctx: &Context) {
        if ctx.wants_keyboard_input() || self.resize_open {
            if ctx.input(|i| i.key_pressed(Key::Escape)) {
                self.resize_open = false;
                self.panel = Panel::None;
            }
            return;
        }
        for event in ctx.input(|i| i.events.clone()) {
            if let Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } = event
            {
                let ctrl = modifiers.command;
                let shift = modifiers.shift;
                match key {
                    Key::ArrowRight => self.pending_nav = Some(1),
                    Key::ArrowLeft => self.pending_nav = Some(-1),
                    Key::Home => self.pending_first = true,
                    Key::End => self.pending_last = true,
                    Key::Tab => {
                        self.show_panel = !self.show_panel;
                        self.config.show_panel = self.show_panel;
                        self.config.save();
                    }
                    Key::Space => {
                        let next = match self.fit_mode {
                            FitMode::Window => FitMode::Width,
                            FitMode::Width => FitMode::Actual,
                            FitMode::Actual => FitMode::Window,
                        };
                        self.set_fit_mode(next);
                    }
                    // 快速复制/移动面板打开时，数字键优先用于选择目标目录
                    Key::Num1 if !ctrl && !shift && self.panel == Panel::QuickCopy => {
                        self.pending_quick = Some((true, 0))
                    }
                    Key::Num2 if !ctrl && !shift && self.panel == Panel::QuickCopy => {
                        self.pending_quick = Some((true, 1))
                    }
                    Key::Num3 if !ctrl && !shift && self.panel == Panel::QuickCopy => {
                        self.pending_quick = Some((true, 2))
                    }
                    Key::Num4 if !ctrl && !shift && self.panel == Panel::QuickCopy => {
                        self.pending_quick = Some((true, 3))
                    }
                    Key::Num5 if !ctrl && !shift && self.panel == Panel::QuickCopy => {
                        self.pending_quick = Some((true, 4))
                    }
                    Key::Num6 if !ctrl && !shift && self.panel == Panel::QuickCopy => {
                        self.pending_quick = Some((true, 5))
                    }
                    Key::Num7 if !ctrl && !shift && self.panel == Panel::QuickCopy => {
                        self.pending_quick = Some((true, 6))
                    }
                    Key::Num8 if !ctrl && !shift && self.panel == Panel::QuickCopy => {
                        self.pending_quick = Some((true, 7))
                    }
                    Key::Num9 if !ctrl && !shift && self.panel == Panel::QuickCopy => {
                        self.pending_quick = Some((true, 8))
                    }
                    Key::Num1 if !ctrl && !shift && self.panel == Panel::QuickMove => {
                        self.pending_quick = Some((false, 0))
                    }
                    Key::Num2 if !ctrl && !shift && self.panel == Panel::QuickMove => {
                        self.pending_quick = Some((false, 1))
                    }
                    Key::Num3 if !ctrl && !shift && self.panel == Panel::QuickMove => {
                        self.pending_quick = Some((false, 2))
                    }
                    Key::Num4 if !ctrl && !shift && self.panel == Panel::QuickMove => {
                        self.pending_quick = Some((false, 3))
                    }
                    Key::Num5 if !ctrl && !shift && self.panel == Panel::QuickMove => {
                        self.pending_quick = Some((false, 4))
                    }
                    Key::Num6 if !ctrl && !shift && self.panel == Panel::QuickMove => {
                        self.pending_quick = Some((false, 5))
                    }
                    Key::Num7 if !ctrl && !shift && self.panel == Panel::QuickMove => {
                        self.pending_quick = Some((false, 6))
                    }
                    Key::Num8 if !ctrl && !shift && self.panel == Panel::QuickMove => {
                        self.pending_quick = Some((false, 7))
                    }
                    Key::Num9 if !ctrl && !shift && self.panel == Panel::QuickMove => {
                        self.pending_quick = Some((false, 8))
                    }
                    Key::Num1 => self.set_fit_mode(FitMode::Window),
                    Key::Num2 => self.set_fit_mode(FitMode::Width),
                    Key::Num3 => self.set_fit_mode(FitMode::Actual),
                    Key::F | Key::F11 => self.fullscreen = !self.fullscreen,
                    Key::Num0 => {
                        if ctrl {
                            self.pending_shuffle = true;
                        } else {
                            self.slideshow = !self.slideshow;
                            self.slideshow_timer = 0.0;
                        }
                    }
                    Key::I => self.panel = toggle_panel(self.panel, Panel::Exif),
                    Key::H => self.panel = toggle_panel(self.panel, Panel::Help),
                    Key::P => self.panel = toggle_panel(self.panel, Panel::Settings),
                    Key::C if !ctrl => self.panel = toggle_panel(self.panel, Panel::QuickCopy),
                    Key::M if !ctrl => self.panel = toggle_panel(self.panel, Panel::QuickMove),
                    Key::Enter => {
                        if self.view == View::Wall {
                            if !self.gallery.files.is_empty() {
                                self.open_single(ctx);
                            }
                        } else {
                            self.view = View::Wall;
                        }
                    }
                    Key::Backspace => self.pending_up_dir = true,
                    Key::OpenBracket => self.pending_toggle_sidebar = true,
                    Key::Delete => {
                        if shift {
                            self.pending_delete_perm = true;
                        } else {
                            self.pending_delete_trash = true;
                        }
                    }
                    Key::S if ctrl && shift => self.pending_save_as = true,
                    Key::S if ctrl => self.pending_save = true,
                    Key::O if ctrl => self.pending_open_file = true,
                    Key::D if ctrl => self.pending_open_dir = true,
                    Key::L if ctrl => self.pending_rotate = Some(-90),
                    Key::R if ctrl => self.pending_rotate = Some(90),
                    Key::X => {
                        self.edit_mode = if self.edit_mode == EditMode::Crop {
                            EditMode::None
                        } else {
                            EditMode::Crop
                        };
                        self.crop_start = None;
                        self.crop_current = None;
                    }
                    Key::R if !ctrl => self.resize_open = true,
                    Key::Escape => {
                        if self.panel != Panel::None {
                            self.panel = Panel::None;
                        } else if self.edit_mode != EditMode::None {
                            self.edit_mode = EditMode::None;
                            self.crop_start = None;
                            self.crop_current = None;
                        } else if self.fullscreen {
                            self.fullscreen = false;
                        } else if self.view == View::Gallery {
                            self.view = View::Wall;
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    /// 处理滚轮：单图视图下 Ctrl+滚轮缩放 / 普通滚轮翻图；图片墙下 Ctrl+滚轮调整缩略图大小
    fn handle_scroll(&mut self, ctx: &Context) {
        if self.panel != Panel::None
            || self.resize_open
            || !ctx.input(|i| {
                i.pointer
                    .hover_pos()
                    .is_some_and(|p| self.viewport_rect.contains(p))
            })
        {
            return;
        }
        let scroll = ctx.input(|i| i.raw_scroll_delta.y);
        let ctrl = ctx.input(|i| i.modifiers.command);
        if self.view == View::Wall {
            if scroll != 0.0 && ctrl {
                let step = if scroll > 0.0 { 12.0 } else { -12.0 };
                self.wall_cell = (self.wall_cell + step).clamp(90.0, 320.0);
            }
            return;
        }
        if scroll != 0.0 {
            if ctrl {
                let factor = if scroll > 0.0 { 1.1 } else { 1.0 / 1.1 };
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
                let new_scale = (old_scale * factor).clamp(0.05, 20.0);
                if let Some(pointer) = ctx.input(|i| i.pointer.hover_pos()) {
                    let offset = pointer - self.viewport_rect.center();
                    self.pan = offset - (offset - self.pan) * (new_scale / old_scale.max(0.0001));
                }
                self.zoom = new_scale;
                self.fit_mode = FitMode::Actual;
            } else {
                // 上滚 = 上一张，下滚 = 下一张
                if scroll > 0.0 {
                    self.pending_nav = Some(-1);
                } else {
                    self.pending_nav = Some(1);
                }
            }
        }
    }

    /// 处理鼠标：右键平移、双击全屏、裁剪框选
    fn handle_pointer(&mut self, ctx: &Context) {
        if self.view != View::Gallery
            || self.panel != Panel::None
            || self.resize_open
            || !ctx.input(|i| {
                i.pointer
                    .hover_pos()
                    .is_some_and(|p| self.viewport_rect.contains(p))
            })
        {
            return;
        }
        // 右键平移
        if ctx.input(|i| i.pointer.secondary_down()) {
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
        // 双击切换全屏
        if ctx.input(|i| i.pointer.button_double_clicked(PointerButton::Primary)) {
            self.fullscreen = !self.fullscreen;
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

    /// 渲染图片
    fn render_image(&self, ui: &mut Ui) {
        if let Some(loaded) = &self.loaded {
            let viewport = self.viewport_rect;
            let img_size = Vec2::new(loaded.width as f32, loaded.height as f32);
            let scale = self.compute_scale(viewport.size(), img_size);
            let scaled_size = img_size * scale;

            // 在中央面板中居中显示
            let center = viewport.center() + self.pan;
            let img_rect = Rect::from_center_size(center, scaled_size);

            // 绘制图片
            let painter = ui.painter();
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            painter.image(loaded.texture.id(), img_rect, uv, Color32::WHITE);

            // 绘制裁剪框
            if self.edit_mode == EditMode::Crop {
                if let (Some(start), Some(end)) = (self.crop_start, self.crop_current) {
                    let crop_rect = Rect::from_two_pos(start, end);
                    painter.rect_stroke(crop_rect, 0.0, Stroke::new(2.0_f32, Color32::YELLOW));
                }
            }
        }
    }

    /// 渲染底部状态栏
    fn render_status_bar(&self, ui: &mut Ui) {
        let mut text = String::new();
        if let Some(msg) = &self.status_message {
            text = msg.clone();
        } else if self.view == View::Wall {
            text = format!(
                "{} | 共 {} 张图片 | 点击缩略图查看 · Enter 切换单图/图片墙 · [ 显示/隐藏目录树",
                self.gallery.dir.display(),
                self.gallery.len()
            );
        } else if let Some(loaded) = &self.loaded {
            let file_name = loaded
                .path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("?");
            text = format!(
                "{} | {}x{} | {}/{} | {:.0}%{}",
                file_name,
                loaded.orig_width,
                loaded.orig_height,
                self.gallery.index + 1,
                self.gallery.len(),
                self.compute_scale(
                    self.viewport_rect.size(),
                    vec2(loaded.width as f32, loaded.height as f32)
                )
                .x * loaded.width as f32
                    / loaded.orig_width.max(1) as f32
                    * 100.0,
                if loaded.width < loaded.orig_width {
                    "（预览纹理）"
                } else {
                    ""
                }
            );
        }

        ui.horizontal(|ui| {
            ui.add_space(8.0);
            ui.label(RichText::new(text).color(Color32::GRAY).size(12.0));
        });
    }

    /// 渲染缩略图面板
    fn render_panel(&mut self, ui: &mut Ui, cc: &Context) {
        // 渲染缩略图（水平滚动）：只请求/解码可视区内的缩略图，避免整目录一次性解码
        let thumb_size = self.config.panel_height - 8.0;
        let current_index = self.gallery.index;
        let mut goto_index: Option<usize> = None;
        let mut visible_rect = None;
        ScrollArea::horizontal().show(ui, |ui| {
            ui.horizontal(|ui| {
                for i in 0..self.gallery.len() {
                    let Some(file) = self.gallery.at(i) else {
                        continue;
                    };
                    let thumb_rect =
                        Rect::from_min_size(ui.next_widget_position(), Vec2::splat(thumb_size));
                    let clip = ui.clip_rect();
                    if visible_rect.is_none() {
                        visible_rect = Some(clip);
                    }
                    if i == current_index && self.loading {
                        ui.scroll_to_rect(thumb_rect, Some(Align::Center));
                    }
                    if clip.intersects(thumb_rect) {
                        self.thumbs.request(file);
                        if let Some(tex) = self.thumbs.get_mut(file) {
                            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                            let size = tex.size_vec2();
                            let scale =
                                (thumb_rect.width() / size.x).min(thumb_rect.height() / size.y);
                            let image_rect =
                                Rect::from_center_size(thumb_rect.center(), size * scale);
                            ui.painter().image(tex.id(), image_rect, uv, Color32::WHITE);
                        } else {
                            ui.painter()
                                .rect_filled(thumb_rect, 0.0, Color32::from_gray(50));
                        }

                        // 高亮当前图片
                        if i == current_index {
                            ui.painter().rect_stroke(
                                thumb_rect,
                                0.0,
                                Stroke::new(2.0_f32, Color32::YELLOW),
                            );
                        }

                        // 点击跳转
                        let response =
                            ui.interact(thumb_rect, Id::new(("thumb", i)), Sense::click());
                        if response.clicked() {
                            goto_index = Some(i);
                        }
                    }

                    ui.allocate_ui(vec2(thumb_size + 4.0, thumb_size), |_ui| {});
                }
            });
        });
        self.thumbs.poll(cc.clone());
        if let Some(i) = goto_index {
            self.gallery.goto(i);
            self.load_current(cc);
        }
    }

    /// 渲染图片墙（默认视图）：响应式缩略图网格，滚动浏览，点击进入单图视图
    fn render_wall(&mut self, ui: &mut Ui, cc: &Context) {
        if self.gallery.files.is_empty() {
            ui.centered_and_justified(|ui| {
                ui.label(RichText::new("此目录没有图片").color(Color32::GRAY));
            });
            return;
        }

        // 顶部信息条
        let dir_name = self
            .gallery
            .dir
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| self.gallery.dir.to_string_lossy().to_string());
        ui.horizontal(|ui| {
            ui.add_space(4.0);
            ui.label(RichText::new(format!("📁 {dir_name}")).strong().size(16.0));
            ui.add_space(8.0);
            ui.label(
                RichText::new(format!(
                    "{} 张图片 · 点击缩略图查看 · Enter 单图/图片墙切换 · Ctrl+滚轮调整大小",
                    self.gallery.len()
                ))
                .small()
                .color(Color32::GRAY),
            );
        });
        ui.separator();

        let cell = self.wall_cell.clamp(90.0, 320.0);
        let label_h = 20.0;
        let gap = 12.0;
        let avail_w = ui.available_width().max(cell + gap);
        let cols = (((avail_w + gap) / (cell + gap)).floor() as usize).max(1);
        let rows = (self.gallery.files.len() + cols - 1) / cols;
        let total_h = rows as f32 * (cell + label_h + gap) + gap;
        let current = self.gallery.index;
        let mut clicked: Option<usize> = None;

        ScrollArea::vertical()
            .id_salt(("wall", self.gallery.dir.clone()))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let (content_rect, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), total_h), Sense::hover());
                let grid_w = cols as f32 * (cell + gap) - gap;
                let x0 = content_rect.min.x + ((content_rect.width() - grid_w) / 2.0).max(0.0);
                let y0 = content_rect.min.y + gap;
                let clip = ui.clip_rect();

                // 不克隆文件列表：直接借用 self.gallery.files，仅延迟处理点击
                for i in 0..self.gallery.len() {
                    let Some(file) = self.gallery.at(i) else {
                        continue;
                    };
                    let row = i / cols;
                    let col = i % cols;
                    let card_min = pos2(
                        x0 + col as f32 * (cell + gap),
                        y0 + row as f32 * (cell + label_h + gap),
                    );
                    let card_rect = Rect::from_min_size(card_min, vec2(cell, cell + label_h));
                    if !clip.intersects(card_rect) {
                        continue;
                    }

                    self.thumbs.request(file);
                    let resp = ui.interact(card_rect, Id::new(("wall_item", i)), Sense::click());

                    let painter = ui.painter();
                    let img_box = Rect::from_min_size(card_min, Vec2::splat(cell));
                    painter.rect_filled(img_box, 6.0, Color32::from_gray(30));

                    if let Some(tex) = self.thumbs.get_mut(file) {
                        let ts = tex.size_vec2();
                        let inner = img_box.shrink(4.0);
                        if ts.x > 0.0 && ts.y > 0.0 {
                            let s = (inner.width() / ts.x).min(inner.height() / ts.y);
                            let img_rect = Rect::from_center_size(inner.center(), ts * s);
                            painter.image(
                                tex.id(),
                                img_rect,
                                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                                Color32::WHITE,
                            );
                        }
                    } else {
                        painter.text(
                            img_box.center(),
                            Align2::CENTER_CENTER,
                            "…",
                            FontId::proportional(16.0),
                            Color32::from_gray(90),
                        );
                    }

                    // 选中/悬停边框
                    if i == current {
                        painter.rect_stroke(
                            img_box,
                            6.0,
                            Stroke::new(2.0_f32, Color32::from_rgb(255, 165, 0)),
                        );
                    } else if resp.hovered() {
                        painter.rect_stroke(
                            img_box,
                            6.0,
                            Stroke::new(1.5_f32, Color32::from_gray(120)),
                        );
                    }

                    // 文件名（截断）
                    let name = file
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
                        if i == current || resp.hovered() {
                            Color32::WHITE
                        } else {
                            Color32::from_gray(170)
                        },
                    );

                    if resp.clicked() {
                        clicked = Some(i);
                    }
                }
            });

        if let Some(i) = clicked {
            self.gallery.goto(i);
            self.open_single(cc);
        }
    }

    /// 渲染面板窗口（EXIF、帮助、设置、快速复制/移动）
    fn render_panels(&mut self, ctx: &Context) {
        match self.panel {
            Panel::Exif => {
                let mut open = self.panel == Panel::Exif;
                Window::new("EXIF 信息")
                    .open(&mut open)
                    .resizable(true)
                    .default_size(vec2(420.0, 500.0))
                    .show(ctx, |ui| {
                        if let Some(loaded) = &self.loaded {
                            if let Some(exif) = &loaded.exif {
                                ScrollArea::vertical().show(ui, |ui| {
                                    for (key, value) in &exif.entries {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(format!("{key}:"))
                                                    .strong()
                                                    .color(Color32::LIGHT_BLUE),
                                            );
                                            ui.label(value);
                                        });
                                    }
                                });
                            } else {
                                ui.label("此图片没有 EXIF 信息");
                            }
                        }
                    });
                if !open {
                    self.panel = Panel::None;
                }
            }
            Panel::Help => {
                let mut open = self.panel == Panel::Help;
                Window::new("帮助 - 快捷键")
                    .open(&mut open)
                    .resizable(true)
                    .default_size(vec2(520.0, 620.0))
                    .show(ctx, |ui| {
                        ui.heading("导航");
                        ui.label("← / → ：上一张 / 下一张（也可用滚轮）");
                        ui.label("Home / End ：第一张 / 最后一张");
                        ui.separator();
                        ui.heading("显示");
                        ui.label("Space ：循环切换适配模式");
                        ui.label("1 / 2 / 3 ：窗口 / 宽度 / 实际大小");
                        ui.label("Ctrl+滚轮 ：缩放");
                        ui.label("右键拖动 ：平移");
                        ui.label("F / F11 / 双击 ：全屏");
                        ui.label("Tab ：缩略图面板");
                        ui.separator();
                        ui.heading("播放");
                        ui.label("0 ：幻灯片模式");
                        ui.label("Ctrl+0 ：随机播放");
                        ui.separator();
                        ui.heading("编辑");
                        ui.label("Ctrl+L / Ctrl+R ：向左 / 向右旋转");
                        ui.label("X ：裁剪（框选后松开）");
                        ui.label("R ：缩放到指定尺寸");
                        ui.label("Ctrl+S / Ctrl+Shift+S ：保存 / 另存为");
                        ui.separator();
                        ui.heading("视图");
                        ui.label("默认显示图片墙（缩略图网格）");
                        ui.label("Enter ：图片墙 ↔ 单图视图");
                        ui.label("Esc ：从单图返回图片墙");
                        ui.label("Ctrl+滚轮（图片墙）：调整缩略图大小");
                        ui.label("[ ：显示/隐藏左侧目录树");
                        ui.label("点击缩略图：打开单图");
                        ui.separator();
                        ui.heading("文件");
                        ui.label("C ：快速复制面板（1-9 选择目标）");
                        ui.label("M ：快速移动面板（1-9 选择目标）");
                        ui.label("Delete ：移到回收站");
                        ui.label("Shift+Delete ：永久删除");
                        ui.label("Ctrl+O ：打开文件");
                        ui.label("Ctrl+D ：打开所在目录");
                        ui.label("Backspace ：返回上级目录");
                        ui.separator();
                        ui.heading("其他");
                        ui.label("I ：EXIF 信息");
                        ui.label("H ：帮助");
                        ui.label("P ：设置");
                        ui.label("Esc ：关闭面板 / 退出裁剪 / 退出全屏");
                    });
                if !open {
                    self.panel = Panel::None;
                }
            }
            Panel::Settings => {
                let mut open = self.panel == Panel::Settings;
                Window::new("设置")
                    .open(&mut open)
                    .resizable(true)
                    .default_size(vec2(480.0, 420.0))
                    .show(ctx, |ui| {
                        ui.heading("常规");
                        ui.separator();
                        ui.horizontal(|ui| {
                            ui.label("幻灯片间隔（秒）：");
                            ui.add(
                                DragValue::new(&mut self.config.slideshow_secs)
                                    .range(0.5..=60.0)
                                    .speed(0.5),
                            );
                        });
                        ui.horizontal(|ui| {
                            ui.label("缩略图面板高度：");
                            ui.add(
                                DragValue::new(&mut self.config.panel_height)
                                    .range(60.0..=300.0)
                                    .speed(5.0),
                            );
                        });
                        if ui
                            .checkbox(&mut self.config.show_panel, "显示缩略图面板")
                            .changed()
                        {
                            self.show_panel = self.config.show_panel;
                            self.config.save();
                        }
                        ui.separator();
                        ui.heading("快速复制/移动目标目录");
                        ui.label("支持 ~ 表示用户主目录");
                        let mut changed = false;
                        for i in 0..9 {
                            ui.horizontal(|ui| {
                                ui.label(format!("{}:", i + 1));
                                let mut dest = self.config.destinations[i].clone();
                                if ui.text_edit_singleline(&mut dest).changed() {
                                    self.config.destinations[i] = dest.clone();
                                    changed = true;
                                }
                            });
                        }
                        if changed || ui.button("保存配置").clicked() {
                            self.config.save();
                            self.set_status("配置已保存".to_string());
                        }
                    });
                if !open {
                    self.panel = Panel::None;
                }
            }
            Panel::QuickCopy | Panel::QuickMove => {
                let is_copy = self.panel == Panel::QuickCopy;
                let title = if is_copy {
                    "快速复制（点击或按 1-9）"
                } else {
                    "快速移动（点击或按 1-9）"
                };
                let mut open = true;
                Window::new(title)
                    .open(&mut open)
                    .resizable(false)
                    .default_size(vec2(420.0, 320.0))
                    .show(ctx, |ui| {
                        for i in 0..9 {
                            match self.config.resolve_dest(i) {
                                Some(dest) => {
                                    let label = format!("{}. {}", i + 1, dest.display());
                                    if ui.button(label).clicked() {
                                        self.pending_quick = Some((is_copy, i));
                                    }
                                }
                                None => {
                                    ui.label(format!("{}. （未配置）", i + 1));
                                }
                            }
                        }
                        ui.separator();
                        ui.label("在设置（P）中配置目标目录");
                    });
                if !open {
                    self.panel = Panel::None;
                }
            }
            Panel::None => {}
        }
    }
}

fn toggle_panel(current: Panel, target: Panel) -> Panel {
    if current == target {
        Panel::None
    } else {
        target
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        // 缓存屏幕尺寸
        self.cached_screen_size = ctx.screen_rect().size();

        // 处理输入事件
        self.handle_key_events(ctx);
        self.handle_scroll(ctx);
        self.handle_pointer(ctx);

        // 执行待处理动作
        self.run_pending(ctx);

        // 轮询加载结果
        self.poll_loader(ctx);

        // 首帧：若以单图视图启动（命令行传了图片文件），加载该图片
        if !self.startup_done {
            self.startup_done = true;
            if self.view == View::Gallery && !self.gallery.files.is_empty() {
                self.load_current(ctx);
            }
        }

        // 每帧轮询缩略图生成结果（图片墙/面板共用）
        self.thumbs.poll(ctx.clone());

        // 幻灯片模式
        let dt = ctx.input(|i| i.stable_dt);
        if self.slideshow
            && self.view == View::Gallery
            && !self.loading
            && self.panel == Panel::None
            && !self.resize_open
        {
            self.slideshow_timer += dt;
            if self.slideshow_timer >= self.config.slideshow_secs {
                self.slideshow_timer = 0.0;
                self.pending_nav = Some(1);
            }
        }

        // 状态栏计时器
        if self.status_timer > 0.0 {
            self.status_timer -= dt;
            if self.status_timer <= 0.0 {
                self.status_message = None;
            }
        }

        // 左侧目录树面板
        if self.show_sidebar {
            SidePanel::left("dir_tree")
                .resizable(true)
                .default_width(240.0)
                .frame(Frame::none().fill(Color32::from_gray(35)))
                .show(ctx, |ui| {
                    let current = self.gallery.dir.clone();
                    if let Some(dir) = crate::sidebar::render(ui, &mut self.sidebar_state, &current)
                    {
                        self.open_directory(dir, ctx);
                    }
                });
        }

        // 底部面板必须先于中央面板布局，否则中央图片会被状态栏/缩略图覆盖。
        TopBottomPanel::bottom("status_bar")
            .exact_height(24.0)
            .frame(Frame::none().fill(Color32::from_gray(30)))
            .show(ctx, |ui| {
                self.render_status_bar(ui);
            });

        if self.show_panel {
            TopBottomPanel::bottom("thumb_panel")
                .exact_height(self.config.panel_height)
                .frame(Frame::none().fill(Color32::from_gray(30)))
                .show(ctx, |ui| {
                    self.render_panel(ui, ctx);
                });
        }

        // 渲染主视图
        CentralPanel::default().show(ctx, |ui| {
            self.viewport_rect = ui.max_rect();
            match self.view {
                View::Gallery => {
                    if self.loading {
                        ui.centered_and_justified(|ui| {
                            ui.spinner();
                            ui.label("加载中...");
                        });
                    } else if let Some(err) = &self.load_error {
                        ui.centered_and_justified(|ui| {
                            ui.colored_label(Color32::RED, format!("加载失败: {err}"));
                        });
                    } else if self.loaded.is_none() {
                        ui.centered_and_justified(|ui| {
                            ui.label("此目录没有图片");
                        });
                    } else {
                        self.render_image(ui);
                    }
                }
                View::Wall => {
                    self.render_wall(ui, ctx);
                }
            }
        });

        // 渲染面板窗口
        self.render_panels(ctx);

        // 缩放对话框
        if self.resize_open {
            let mut open = true;
            Window::new("缩放到指定尺寸")
                .open(&mut open)
                .resizable(false)
                .default_size(vec2(320.0, 160.0))
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("宽度：");
                        ui.text_edit_singleline(&mut self.resize_width);
                    });
                    ui.horizontal(|ui| {
                        ui.label("高度：");
                        ui.text_edit_singleline(&mut self.resize_height);
                    });
                    ui.add_space(8.0);
                    if ui.button("确定").clicked() {
                        if let (Ok(w), Ok(h)) = (
                            self.resize_width.parse::<u32>(),
                            self.resize_height.parse::<u32>(),
                        ) {
                            if w > 0 && h > 0 {
                                self.pending_resize = Some((w, h));
                            }
                        }
                        self.resize_open = false;
                    }
                    if ui.button("取消").clicked() {
                        self.resize_open = false;
                    }
                });
            if !open {
                self.resize_open = false;
            }
        }

        // 请求重绘（幻灯片/状态栏动画/缩略图生成中需要）
        if self.slideshow || self.status_timer > 0.0 || self.loading || self.thumbs.has_inflight() {
            ctx.request_repaint();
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

/// 旋转图片文件
fn rotate_image_file(path: &Path, degrees: i32) -> Result<(), String> {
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
    save_dynamic_image(&rotated, path)
}

/// 裁剪图片文件（rect 为像素坐标）
fn crop_image_file(path: &Path, crop_rect: Rect) -> Result<(), String> {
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
    save_dynamic_image(&cropped_dyn, path)
}

/// 缩放图片文件
fn resize_image_file(path: &Path, width: u32, height: u32) -> Result<(), String> {
    let reader = image::ImageReader::open(path)
        .map_err(|e| e.to_string())?
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let img = reader.decode().map_err(|e| e.to_string())?;
    let resized =
        image::imageops::resize(&img, width, height, image::imageops::FilterType::Lanczos3);
    let resized_dyn = image::DynamicImage::ImageRgba8(resized);
    save_dynamic_image(&resized_dyn, path)
}

/// 保存图片文件（原地覆盖或另存为）
fn save_image_file(src: &Path, dest: &Path) -> Result<(), String> {
    let reader = image::ImageReader::open(src)
        .map_err(|e| e.to_string())?
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let img = reader.decode().map_err(|e| e.to_string())?;
    save_dynamic_image(&img, dest)
}

/// 保存 DynamicImage 到文件（根据扩展名选择格式）
fn save_dynamic_image(img: &image::DynamicImage, path: &Path) -> Result<(), String> {
    img.save(path).map_err(|e| e.to_string())
}
