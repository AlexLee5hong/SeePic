use crate::i18n::{Lang, K};
use crate::theme::Palette;
use egui::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const ROW_H: f32 = 22.0;
const INDENT: f32 = 16.0;

/// Windows 资源管理器风格的目录树状态。
#[derive(Default)]
pub struct SidebarState {
    /// 已展开的目录（按路径字符串索引）
    expanded: HashMap<String, bool>,
    /// 已扫描过子目录的目录，避免每帧重复读盘
    loaded: HashMap<String, Vec<PathBuf>>,
    /// 折叠节点是否包含子目录（按需探测一次，不必扫描整棵子树）
    has_children: HashMap<String, bool>,
    /// 树根节点（Windows 各盘符 / Unix 根目录）
    roots: Vec<PathBuf>,
    /// 上一次定位的目录，用于只在切换目录时重建展开状态
    last_path: Option<String>,
    /// 切换目录后，把当前目录滚动到可见区域
    scroll_pending: bool,
}

impl SidebarState {
    /// 目录变化时：刷新子节点缓存、展开从根到当前目录的路径、请求滚动定位。
    fn reveal(&mut self, current: &Path) {
        // 必须先初始化全部盘符，否则下面会把当前盘符当成唯一根节点
        self.ensure_roots();
        let key = path_key(current);
        if self.last_path.as_deref() == Some(key.as_str()) {
            return;
        }
        self.last_path = Some(key);
        self.loaded.clear();
        self.has_children.clear();
        self.scroll_pending = true;

        // Windows 资源管理器行为：自动展开祖先节点以露出当前目录
        for ancestor in current.ancestors() {
            self.expanded.insert(path_key(ancestor), true);
        }

        // 兼容盘符之外的路径（如 UNC 网络路径），按需补一个根节点
        let root = root_of(current);
        if !self.roots.iter().any(|r| same_path(r, &root)) {
            self.roots.push(root);
        }
    }

    fn ensure_roots(&mut self) {
        if self.roots.is_empty() {
            self.roots = detect_roots();
        }
    }

    fn roots(&mut self) -> Vec<PathBuf> {
        self.ensure_roots();
        self.roots.clone()
    }

    /// 目录内容变化后（拖拽移动文件/文件夹进出）丢弃该目录的缓存，下次展开时重新扫描。
    pub fn invalidate_dir(&mut self, dir: &Path) {
        let key = path_key(dir);
        self.loaded.remove(&key);
        self.has_children.remove(&key);
    }

    fn ensure_loaded(&mut self, dir: &Path) {
        let key = path_key(dir);
        if !self.loaded.contains_key(&key) {
            let children = list_subdirs(dir);
            self.has_children.insert(key.clone(), !children.is_empty());
            self.loaded.insert(key, children);
        }
    }

    /// 折叠行只需要知道「有没有子目录」：逐个探测到第一个即停止，
    /// 避免像以前那样对每个可见的折叠目录都扫描全部子项。
    fn has_children(&mut self, dir: &Path) -> bool {
        let key = path_key(dir);
        if let Some(&v) = self.has_children.get(&key) {
            return v;
        }
        if let Some(children) = self.loaded.get(&key) {
            return !children.is_empty();
        }
        let has = dir_has_subdir(dir);
        self.has_children.insert(key, has);
        has
    }
}

fn path_key(p: &Path) -> String {
    p.to_string_lossy()
        .trim_end_matches(|c| c == '\\' || c == '/')
        .to_string()
}

fn same_path(a: &Path, b: &Path) -> bool {
    path_key(a) == path_key(b)
}

fn root_of(path: &Path) -> PathBuf {
    path.ancestors().last().unwrap_or(path).to_path_buf()
}

/// 返回 Windows 驱动器类型：2=可移动, 3=本地固定, 4=网络映射, 5=光驱。
#[cfg(windows)]
fn drive_type(path: &Path) -> u32 {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    extern "system" {
        fn GetDriveTypeW(root: *const u16) -> u32;
    }
    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe { GetDriveTypeW(wide.as_ptr()) }
}

#[cfg(windows)]
fn is_local_drive(path: &Path) -> bool {
    matches!(drive_type(path), 2 | 3) // REMOVABLE | FIXED
}

fn detect_roots() -> Vec<PathBuf> {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetLogicalDrives() -> u32;
        }
        // 直接读取逻辑驱动器位掩码，避免逐个盘符 exists()：
        // 在某些机器上探测不存在的软驱 A:/B: 会阻塞数百毫秒，拖慢首帧。
        let mask = unsafe { GetLogicalDrives() };
        let mut roots: Vec<PathBuf> = (0..26u32)
            .filter(|i| mask & (1 << i) != 0)
            .map(|i| PathBuf::from(format!("{}:\\", (b'A' + i as u8) as char)))
            .filter(|p| is_local_drive(p))
            .collect();
        if roots.is_empty() {
            roots.push(PathBuf::from("C:\\"));
        }
        roots
    }
    #[cfg(not(windows))]
    {
        vec![PathBuf::from("/")]
    }
}

/// 判断目录是否至少有一个非隐藏子目录：找到第一个就返回，避免扫描整目录。
fn dir_has_subdir(dir: &Path) -> bool {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return false;
    };
    for entry in rd.flatten() {
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            return true;
        }
    }
    false
}

fn list_subdirs(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter(|e| {
                    !e.file_name().to_string_lossy().starts_with('.')
                        && e.file_type().map(|t| t.is_dir()).unwrap_or(false)
                })
                .map(|e| e.path())
                .collect()
        })
        .unwrap_or_default()
}

/// 侧边栏一帧内产生的动作
#[derive(Default)]
pub struct SidebarResult {
    /// 点击目录行 → 打开该目录
    pub open: Option<PathBuf>,
    /// 点击悬停加号 → 把该目录加入快速访问
    pub add_quick: Option<PathBuf>,
    /// 点击悬停叉号 → 把该目录移出快速访问
    pub remove_quick: Option<PathBuf>,
    /// 应用内拖拽时，鼠标悬停且可作为放置目标的目录
    pub drop_target: Option<PathBuf>,
}

/// 顶部「快速访问」：主目录 / 桌面 / 下载 / 图片 + 用户手动添加的目录。
/// 第三项表示该条目是否可由用户移除（内置目录不可移除）。
fn quick_access(lang: Lang, extra: &[PathBuf]) -> Vec<(String, PathBuf, bool)> {
    let mut out: Vec<(String, PathBuf, bool)> = Vec::new();
    if let Some(dirs) = directories::UserDirs::new() {
        let mut add = |label: &str, p: Option<&Path>| {
            if let Some(p) = p {
                if p.is_dir() && !out.iter().any(|(_, q, _)| q == p) {
                    out.push((label.to_string(), p.to_path_buf(), false));
                }
            }
        };
        add(lang.tr(K::SidebarHome), Some(dirs.home_dir()));
        add(lang.tr(K::SidebarDesktop), dirs.desktop_dir());
        add(lang.tr(K::SidebarDownloads), dirs.download_dir());
        add(lang.tr(K::SidebarPictures), dirs.picture_dir());
    }
    for p in extra {
        if p.is_dir() && !out.iter().any(|(_, q, _)| same_path(q, p)) {
            out.push((display_name(p, lang), p.clone(), true));
        }
    }
    out
}

fn section_title(ui: &mut Ui, text: &str, pal: &Palette) {
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.add_space(10.0);
        ui.label(RichText::new(text).small().strong().color(pal.muted));
    });
    ui.add_space(2.0);
}

/// 渲染左侧目录树：快速访问 + 此电脑（完整层级树）。
/// `drag` 为正在拖拽的项目列表，用于高亮可放置目标并抑制点击。
#[allow(clippy::too_many_arguments)]
pub fn render(
    ui: &mut Ui,
    state: &mut SidebarState,
    current: &Path,
    extra_quick: &[PathBuf],
    lang: Lang,
    pal: &Palette,
    drag: Option<&[crate::file_ops::MoveItem]>,
) -> SidebarResult {
    state.reveal(current);
    let mut result = SidebarResult::default();

    let quick_items = quick_access(lang, extra_quick);
    section_title(ui, lang.tr(K::SidebarQuickAccess), pal);
    for (label, path, removable) in &quick_items {
        render_quick_row(
            ui,
            label,
            path,
            *removable,
            current,
            lang,
            drag,
            &mut result,
            pal,
        );
    }
    // 树节点悬停时：若目录已在快速访问中则不显示加号
    let quick_paths: Vec<PathBuf> = quick_items.iter().map(|(_, p, _)| p.clone()).collect();

    section_title(ui, lang.tr(K::SidebarThisPc), pal);
    ui.separator();

    let roots = state.roots();
    // 正常树顺序：根节点行紧接自己的子树。当前盘符排最后，
    // 这样其他盘符（如 D:）不会被当前盘符长长的子树挤到看不见。
    let current_root = root_of(current);
    let mut ordered: Vec<PathBuf> = roots
        .iter()
        .filter(|r| !same_path(r, &current_root))
        .cloned()
        .collect();
    ordered.push(current_root);

    ScrollArea::vertical()
        .id_salt("dir_tree_win")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            for root in &ordered {
                render_node(
                    ui,
                    state,
                    root,
                    0,
                    current,
                    &quick_paths,
                    drag,
                    &mut result,
                    lang,
                    pal,
                );
            }
        });

    // 定位请求只生效一次，之后允许用户自由滚动
    state.scroll_pending = false;
    result
}

#[allow(clippy::too_many_arguments)]
fn render_quick_row(
    ui: &mut Ui,
    label: &str,
    path: &Path,
    removable: bool,
    current: &Path,
    lang: Lang,
    drag: Option<&[crate::file_ops::MoveItem]>,
    result: &mut SidebarResult,
    pal: &Palette,
) {
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
    let selected = same_path(path, current);
    let drop_target = is_drop_target(ui, rect, path, drag);

    // 用户手动添加的条目悬停时在行尾显示「×」移除按钮
    let remove_rect =
        Rect::from_center_size(pos2(rect.max.x - 15.0, rect.center().y), vec2(16.0, 16.0));
    let remove_response = if removable {
        Some(
            ui.interact(
                remove_rect,
                ui.id().with(("sidebar_quick_remove", path)),
                Sense::click(),
            )
            .on_hover_text(lang.tr(K::SidebarRemoveQuickAccess)),
        )
    } else {
        None
    };
    let remove_hovered = remove_response
        .as_ref()
        .is_some_and(|r| r.hovered() || r.clicked());
    let row_hovered = response.hovered() || remove_hovered;
    paint_row_bg(ui, rect, row_hovered, selected, pal);
    if drop_target {
        paint_drop_highlight(ui, rect, pal);
        result.drop_target = Some(path.to_path_buf());
    }

    let x = rect.min.x + 12.0;
    draw_folder_icon(
        ui.painter(),
        pos2(x + 6.0, rect.center().y),
        drop_target,
        selected,
        pal,
    );
    let text_pos = pos2(x + 22.0, rect.center().y);
    if removable {
        // 右侧预留移除按钮位置，避免长目录名覆盖按钮
        let text_clip = Rect::from_min_max(
            pos2(rect.min.x, rect.min.y),
            pos2(rect.max.x - 26.0, rect.max.y),
        );
        ui.painter().with_clip_rect(text_clip).text(
            text_pos,
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(13.0),
            text_color(selected, row_hovered, pal),
        );
    } else {
        ui.painter().text(
            text_pos,
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(13.0),
            text_color(selected, row_hovered, pal),
        );
    }

    if removable && row_hovered {
        draw_remove_button(
            ui,
            remove_rect,
            remove_response.as_ref().is_some_and(|r| r.hovered()),
            pal,
        );
    }

    let remove_clicked = drag.is_none() && remove_response.as_ref().is_some_and(|r| r.clicked());
    if remove_clicked {
        result.remove_quick = Some(path.to_path_buf());
    } else if drag.is_none() && response.clicked() {
        result.open = Some(path.to_path_buf());
    }
}

/// 渲染一个树节点（本体行 + 递归子树）。
#[allow(clippy::too_many_arguments)]
fn render_node(
    ui: &mut Ui,
    state: &mut SidebarState,
    dir: &Path,
    depth: u32,
    current: &Path,
    quick_paths: &[PathBuf],
    drag: Option<&[crate::file_ops::MoveItem]>,
    result: &mut SidebarResult,
    lang: Lang,
    pal: &Palette,
) {
    let (children, is_expanded) = render_tree_row(
        ui,
        state,
        dir,
        depth,
        current,
        quick_paths,
        drag,
        result,
        lang,
        pal,
    );
    if is_expanded {
        for child in children {
            render_node(
                ui,
                state,
                &child,
                depth + 1,
                current,
                quick_paths,
                drag,
                result,
                lang,
                pal,
            );
        }
    }
}

/// 只渲染节点本体行（22px，箭头展开/收起，名称进入目录），返回子节点与展开状态。
#[allow(clippy::too_many_arguments)]
fn render_tree_row(
    ui: &mut Ui,
    state: &mut SidebarState,
    dir: &Path,
    depth: u32,
    current: &Path,
    quick_paths: &[PathBuf],
    drag: Option<&[crate::file_ops::MoveItem]>,
    result: &mut SidebarResult,
    lang: Lang,
    pal: &Palette,
) -> (Vec<PathBuf>, bool) {
    let key = path_key(dir);
    let is_expanded = state.expanded.get(&key).copied().unwrap_or(false);
    let (children, has_children) = if is_expanded {
        state.ensure_loaded(dir);
        let children = state.loaded.get(&key).cloned().unwrap_or_default();
        let has_children = !children.is_empty();
        (children, has_children)
    } else {
        (Vec::new(), state.has_children(dir))
    };
    let selected = same_path(dir, current);
    let in_quick = quick_paths.iter().any(|q| same_path(q, dir));

    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
    let drop_target = is_drop_target(ui, rect, dir, drag);

    // 悬停时在行尾显示「+」按钮；已在快速访问中的目录不显示
    let plus_rect =
        Rect::from_center_size(pos2(rect.max.x - 15.0, rect.center().y), vec2(16.0, 16.0));
    let plus_response = if in_quick {
        None
    } else {
        Some(
            ui.interact(
                plus_rect,
                ui.id().with(("sidebar_quick_add", &key)),
                Sense::click(),
            )
            .on_hover_text(lang.tr(K::SidebarAddQuickAccess)),
        )
    };
    let row_hovered = response.hovered()
        || plus_response
            .as_ref()
            .map_or(false, |r| r.hovered() || r.clicked());
    paint_row_bg(ui, rect, row_hovered, selected, pal);
    if drop_target {
        paint_drop_highlight(ui, rect, pal);
        result.drop_target = Some(dir.to_path_buf());
    }

    // 层级引导线（类似 Windows 树的竖向连线）
    let line_x0 = rect.min.x + 4.0;
    for level in 0..depth {
        let lx = line_x0 + level as f32 * INDENT + 7.0;
        ui.painter().line_segment(
            [pos2(lx, rect.min.y), pos2(lx, rect.max.y)],
            Stroke::new(1.0_f32, pal.faint),
        );
    }

    let base_x = line_x0 + depth as f32 * INDENT;

    // 展开 / 收起三角：用矢量绘制，避免嵌入字体缺少该字形而显示成方框
    let arrow_rect = Rect::from_min_size(pos2(base_x, rect.center().y - 7.0), vec2(14.0, 14.0));
    if has_children {
        draw_triangle(ui.painter(), arrow_rect.center(), is_expanded, pal.muted);
    }

    draw_folder_icon(
        ui.painter(),
        pos2(base_x + 26.0, rect.center().y),
        drop_target || (is_expanded && has_children),
        selected,
        pal,
    );
    let label = display_name(dir, lang);
    let text_x = base_x + 40.0;
    if in_quick {
        ui.painter().text(
            pos2(text_x, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(13.0),
            text_color(selected, row_hovered, pal),
        );
    } else {
        // 右侧预留加号位置，避免长目录名被加号覆盖
        let text_clip = Rect::from_min_max(
            pos2(rect.min.x, rect.min.y),
            pos2(rect.max.x - 26.0, rect.max.y),
        );
        ui.painter().with_clip_rect(text_clip).text(
            pos2(text_x, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(13.0),
            text_color(selected, row_hovered, pal),
        );
        if row_hovered {
            draw_plus_button(
                ui,
                plus_rect,
                plus_response.as_ref().map_or(false, |r| r.hovered()),
                pal,
            );
        }
    }

    let plus_clicked = drag.is_none() && plus_response.as_ref().map_or(false, |r| r.clicked());
    if plus_clicked {
        result.add_quick = Some(dir.to_path_buf());
    } else if drag.is_none() && response.clicked() {
        let pos = response.interact_pointer_pos().unwrap_or_default();
        if arrow_rect.contains(pos) && has_children {
            let entry = state.expanded.entry(key.clone()).or_insert(false);
            *entry = !*entry;
        } else {
            result.open = Some(dir.to_path_buf());
            if has_children && !is_expanded {
                state.expanded.insert(key.clone(), true);
            }
        }
    }

    if selected && state.scroll_pending {
        response.scroll_to_me(Some(Align::Center));
        state.scroll_pending = false;
    }

    (children, is_expanded)
}

/// 手绘「×」移除按钮（圆形底 + 交叉线），避免字体缺字形。
fn draw_remove_button(ui: &Ui, rect: Rect, hovered: bool, pal: &Palette) {
    let center = rect.center();
    let bg = if hovered {
        pal.error
    } else {
        pal.error.gamma_multiply(0.82)
    };
    let painter = ui.painter();
    painter.circle_filled(center, 6.5, bg);
    let arm = 2.8;
    let stroke = Stroke::new(1.6_f32, pal.accent_text);
    painter.line_segment(
        [
            pos2(center.x - arm, center.y - arm),
            pos2(center.x + arm, center.y + arm),
        ],
        stroke,
    );
    painter.line_segment(
        [
            pos2(center.x + arm, center.y - arm),
            pos2(center.x - arm, center.y + arm),
        ],
        stroke,
    );
    if hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
}

/// 手绘「+」按钮（圆形底 + 两条线），避免字体缺字形。
fn draw_plus_button(ui: &Ui, rect: Rect, hovered: bool, pal: &Palette) {
    let center = rect.center();
    let bg = if hovered {
        pal.accent
    } else {
        pal.accent.gamma_multiply(0.82)
    };
    let painter = ui.painter();
    painter.circle_filled(center, 6.5, bg);
    let arm = 3.2;
    let stroke = Stroke::new(1.6_f32, pal.accent_text);
    painter.line_segment(
        [
            pos2(center.x - arm, center.y),
            pos2(center.x + arm, center.y),
        ],
        stroke,
    );
    painter.line_segment(
        [
            pos2(center.x, center.y - arm),
            pos2(center.x, center.y + arm),
        ],
        stroke,
    );
    if hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
}

/// 用多边形画三角，不依赖字体字形。
fn draw_triangle(painter: &Painter, center: Pos2, expanded: bool, color: Color32) {
    let s = 4.0;
    let points = if expanded {
        vec![
            pos2(center.x - s, center.y - s * 0.5),
            pos2(center.x + s, center.y - s * 0.5),
            pos2(center.x, center.y + s * 0.6),
        ]
    } else {
        vec![
            pos2(center.x - s * 0.6, center.y - s),
            pos2(center.x + s * 0.8, center.y),
            pos2(center.x - s * 0.6, center.y + s),
        ]
    };
    painter.add(Shape::convex_polygon(points, color, Stroke::NONE));
}

fn is_drop_target(
    ui: &Ui,
    rect: Rect,
    path: &Path,
    drag: Option<&[crate::file_ops::MoveItem]>,
) -> bool {
    let Some(items) = drag else {
        return false;
    };
    let hovered = ui.ctx().input(|i| {
        i.pointer.latest_pos().is_some_and(|p| {
            // 目录树在 ScrollArea 中滚动后，滚出视口的行仍保留在视口上方/下方的坐标，
            // 必须同时限制在当前 Ui 的裁剪区域内，否则会误命中快速访问等其它区域的指针。
            ui.clip_rect().contains(p) && rect.contains(p)
        })
    });
    hovered && crate::file_ops::can_drop_any(items, path)
}

fn paint_drop_highlight(ui: &Ui, rect: Rect, pal: &Palette) {
    let r = rect.shrink(1.0);
    ui.painter().rect_filled(r, 2.0, pal.accent_soft);
    ui.painter()
        .rect_stroke(r, 2.0, Stroke::new(1.5_f32, pal.accent));
}

fn paint_row_bg(ui: &Ui, rect: Rect, hovered: bool, selected: bool, pal: &Palette) {
    let color = if selected {
        pal.accent_soft
    } else if hovered {
        pal.hover
    } else {
        return;
    };
    ui.painter().rect_filled(rect.shrink(1.0), 2.0, color);
}

fn text_color(_selected: bool, _hovered: bool, pal: &Palette) -> Color32 {
    pal.text
}

/// 手绘文件夹图标，避免 emoji 在不同平台样式不一致。
fn draw_folder_icon(painter: &Painter, center: Pos2, open: bool, _selected: bool, pal: &Palette) {
    let w = 13.0;
    let h = 10.0;
    let left = center.x - w / 2.0;
    let top = center.y - h / 2.0 + 1.0;
    let fill = if open { pal.folder_open } else { pal.folder };
    let tab = Rect::from_min_size(pos2(left, top), vec2(w * 0.55, 3.0));
    let body = Rect::from_min_size(pos2(left, top + 2.5), vec2(w, h - 2.5));
    painter.rect_filled(tab, 1.0, fill);
    painter.rect_filled(body, 1.0, fill);
    painter.rect_stroke(body, 1.0_f32, Stroke::new(0.6_f32, pal.folder_stroke));
}

fn display_name(dir: &Path, lang: Lang) -> String {
    if let Some(name) = dir.file_name() {
        return name.to_string_lossy().to_string();
    }
    let s = dir.to_string_lossy();
    #[cfg(windows)]
    if s.len() == 3 && s.as_bytes()[1] == b':' {
        let letter = s.chars().next().unwrap_or('C').to_string();
        let key = if drive_type(dir) == 4 {
            K::SidebarNetwork
        } else {
            K::SidebarLocalDisk
        };
        return lang.tr_args(key, &[("letter", letter.as_str())]);
    }
    if s == "/" {
        lang.tr(K::SidebarRoot).to_string()
    } else {
        s.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 回归测试：从 C: 下的目录启动时，根节点列表仍应包含所有盘符（如 D:），
    /// 不能只保留当前目录所在的盘符。
    #[test]
    fn reveal_keeps_all_drive_roots() {
        let mut state = SidebarState::default();
        state.reveal(Path::new("C:\\Users\\liwuh\\Downloads"));
        let roots = state.roots();
        #[cfg(windows)]
        {
            assert!(roots.iter().any(|p| same_path(p, Path::new("C:\\"))));
            if Path::new("D:\\").exists() {
                assert!(
                    roots.iter().any(|p| same_path(p, Path::new("D:\\"))),
                    "roots = {roots:?}"
                );
            }
        }
        #[cfg(not(windows))]
        assert_eq!(roots.len(), 1);
    }
}
