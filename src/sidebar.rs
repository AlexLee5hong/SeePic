use egui::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// 目录树状态（按路径字符串索引）
#[derive(Default)]
pub struct SidebarState {
    /// 已展开的目录
    expanded: HashMap<String, bool>,
    /// 已加载过子目录的目录（避免重复扫描磁盘）
    loaded: HashMap<String, Vec<PathBuf>>,
}

impl SidebarState {
    fn ensure_loaded(&mut self, dir: &Path) {
        let key = dir.to_string_lossy().to_string();
        if !self.loaded.contains_key(&key) {
            let mut children = list_subdirs(dir);
            children.sort_by(|a, b| {
                a.file_name()
                    .unwrap_or_default()
                    .cmp(b.file_name().unwrap_or_default())
            });
            self.loaded.insert(key, children);
        }
    }
}

fn list_subdirs(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .filter(|p| {
                    !p.file_name()
                        .map(|n| n.to_string_lossy().starts_with('.'))
                        .unwrap_or(false)
                })
                .collect()
        })
        .unwrap_or_default()
}

/// 渲染左侧目录树：顶部为当前路径 + 上级按钮，下方为当前目录的子目录树
/// 返回被点击要打开的目录
pub fn render(ui: &mut Ui, state: &mut SidebarState, current: &Path) -> Option<PathBuf> {
    let mut opened: Option<PathBuf> = None;

    // ── 顶部导航：上级按钮 ──
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.add_space(4.0);
        match current.parent() {
            Some(parent) => {
                if ui.small_button("⬆ 上级").clicked() {
                    opened = Some(parent.to_path_buf());
                }
            }
            None => {
                ui.add_enabled(false, egui::Button::new("⬆ 上级"));
            }
        }
    });

    // 当前路径（灰色小字，过长截断）
    ui.add_space(2.0);
    ui.horizontal(|ui| {
        ui.add_space(6.0);
        ui.add(
            Label::new(
                RichText::new(current.to_string_lossy().to_string())
                    .small()
                    .color(Color32::from_gray(150)),
            )
            .truncate(),
        );
    });
    ui.add_space(2.0);
    ui.separator();

    // ── 子目录树 ──
    ScrollArea::vertical()
        .id_salt("dir_tree")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            state.ensure_loaded(current);
            let key = current.to_string_lossy().to_string();
            let children = state.loaded.get(&key).cloned().unwrap_or_default();
            if children.is_empty() {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    ui.label(RichText::new("（无子目录）").small().color(Color32::GRAY));
                });
            } else {
                for child in children {
                    render_node(ui, state, &child, 0, &mut opened);
                }
            }
        });

    opened
}

/// 渲染一个目录节点（22px 行，可展开/点击进入）
fn render_node(
    ui: &mut Ui,
    state: &mut SidebarState,
    dir: &Path,
    depth: u32,
    opened: &mut Option<PathBuf>,
) {
    let key = dir.to_string_lossy().to_string();
    let dir_name = dir
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| key.clone());
    let is_expanded = state.expanded.get(&key).copied().unwrap_or(false);
    let has_children = state
        .loaded
        .get(&key)
        .map(|v| !v.is_empty())
        .unwrap_or(true);

    // 分配整行并推进光标
    let (rect, response) = ui.allocate_exact_size(
        vec2(ui.available_width(), 22.0),
        Sense::click(),
    );
    let indent = 4.0 + depth as f32 * 14.0;

    if response.hovered() {
        ui.painter()
            .rect_filled(rect, 2.0, Color32::from_gray(55));
    }

    // 箭头（可点击区域 16px）
    let arrow_rect = Rect::from_min_size(rect.min + vec2(indent, 0.0), vec2(16.0, rect.height()));
    let arrow = if has_children {
        if is_expanded { "▼" } else { "▶" }
    } else {
        " "
    };
    ui.painter().text(
        arrow_rect.center(),
        Align2::CENTER_CENTER,
        arrow,
        FontId::proportional(10.0),
        Color32::from_gray(180),
    );

    // 文件夹名
    ui.painter().text(
        pos2(rect.min.x + indent + 18.0, rect.center().y),
        Align2::LEFT_CENTER,
        format!("📁 {dir_name}"),
        FontId::proportional(13.0),
        if response.hovered() {
            Color32::WHITE
        } else {
            Color32::from_gray(220)
        },
    );

    // 点击：箭头 = 展开/收起；其余 = 进入目录
    if response.clicked() {
        let pos = response.interact_pointer_pos().unwrap_or_default();
        if arrow_rect.contains(pos) && has_children {
            let entry = state.expanded.entry(key.clone()).or_insert(false);
            *entry = !*entry;
        } else {
            *opened = Some(dir.to_path_buf());
        }
    }

    // 展开的子节点
    if is_expanded {
        state.ensure_loaded(dir);
        let sub = state.loaded.get(&key).cloned().unwrap_or_default();
        for c in sub {
            render_node(ui, state, &c, depth + 1, opened);
        }
    }
}