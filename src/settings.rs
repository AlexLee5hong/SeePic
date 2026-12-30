//! 首选项窗口：参考 qimgv 的 Preferences 结构（左侧图标标签页 + 右侧分组内容 + 底部版本/取消·应用·确定）。
//!
//! 窗口只编辑 `SettingsUi::draft`（配置副本）：点击「确定」或「应用」才提交给 `App`，
//! 「取消」/标题栏关闭按钮直接丢弃草稿。

use crate::config::{
    Config, NavMode, RawDecodeMode, ScaleFilter, SortDirection, SortField, SortMode, ThemeMode,
};
use crate::i18n::{K, Lang};
use crate::shortcuts::{self, Action, Binding, Conflict, ACTIONS};
use crate::theme::Palette;
use eframe::egui::*;

/// 首选项标签页
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum PrefTab {
    #[default]
    General,
    FileTypes,
    Appearance,
    Scaling,
    Controls,
    Advanced,
    Raw,
    About,
}

impl PrefTab {
    const ALL: [PrefTab; 8] = [
        PrefTab::General,
        PrefTab::FileTypes,
        PrefTab::Appearance,
        PrefTab::Scaling,
        PrefTab::Controls,
        PrefTab::Advanced,
        PrefTab::Raw,
        PrefTab::About,
    ];

    fn label_key(self) -> K {
        match self {
            PrefTab::General => K::PrefGeneral,
            PrefTab::FileTypes => K::PrefFileTypes,
            PrefTab::Appearance => K::PrefAppearance,
            PrefTab::Scaling => K::PrefScaling,
            PrefTab::Controls => K::PrefControls,
            PrefTab::Advanced => K::PrefAdvanced,
            PrefTab::Raw => K::PrefRaw,
            PrefTab::About => K::PrefAbout,
        }
    }
}

/// 首选项窗口状态（由 App 持有）
pub struct SettingsUi {
    pub open: bool,
    /// 正在编辑的配置副本
    pub draft: Config,
    pub tab: PrefTab,
    /// 正在等待用户按键的快捷键动作
    pub capture: Option<Action>,
    /// 最近一次快捷键设置失败的本地化提示
    pub error: Option<String>,
    /// 文件关联：与 `gallery::IMAGE_EXTS` 对应的「设为默认」勾选（点击应用/确定才写入系统）
    pub assoc_checked: Vec<bool>,
    /// 文件关联：各格式当前实际的默认程序状态（与 `gallery::IMAGE_EXTS` 对应）
    pub assoc_states: Vec<crate::file_assoc::ExtAssocState>,
    /// 文件关联：有尚未提交到系统的勾选改动
    pub assoc_dirty: bool,
    /// 文件关联：最近一次应用后的提示文案
    pub assoc_notice: Option<String>,
    /// 本次打开首选项期间是否已自动打开过系统默认应用设置（避免重复弹窗）
    pub assoc_auto_opened: bool,
}

impl Default for SettingsUi {
    fn default() -> Self {
        let n = crate::gallery::IMAGE_EXTS.len();
        Self {
            open: false,
            draft: Config::default(),
            tab: PrefTab::General,
            capture: None,
            error: None,
            assoc_checked: vec![false; n],
            assoc_states: vec![crate::file_assoc::ExtAssocState::default(); n],
            assoc_dirty: false,
            assoc_notice: None,
            assoc_auto_opened: false,
        }
    }
}

impl SettingsUi {
    /// 打开窗口：从当前已应用配置复制一份草稿
    pub fn begin(&mut self, config: &Config) {
        self.open = true;
        self.draft = config.clone();
        self.tab = PrefTab::General;
        self.capture = None;
        self.error = None;
        self.assoc_dirty = false;
        self.assoc_notice = None;
        self.assoc_auto_opened = false;
        self.refresh_assoc_status();
    }

    /// 从系统重新读取实际默认关联状态；无未提交勾选改动时同步勾选框
    pub fn refresh_assoc_status(&mut self) {
        self.assoc_states = crate::file_assoc::query_associations();
        if !self.assoc_dirty {
            self.assoc_checked =
                self.assoc_states.iter().map(|s| s.is_default).collect();
        }
    }

    /// 放弃草稿并关闭
    pub fn cancel(&mut self) {
        self.open = false;
        self.capture = None;
        self.error = None;
    }
}

/// 窗口返回给 App 的动作
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SettingsResult {
    None,
    Apply,
    Ok,
    Cancel,
}

/// 绘制首选项窗口。`result` 为：
/// - `Apply`：应用草稿并保持窗口打开
/// - `Ok`：应用草稿并关闭
/// - `Cancel`：丢弃草稿并关闭
pub fn show(
    ctx: &Context,
    st: &mut SettingsUi,
    lang: Lang,
    pal: &Palette,
) -> SettingsResult {
    let mut result = SettingsResult::None;
    let mut open = st.open;
    if !open {
        return SettingsResult::Cancel;
    }

    let title = lang.tr(K::SettingsTitle);
    Window::new(title)
        .open(&mut open)
        .collapsible(false)
        .resizable(true)
        .default_size(vec2(900.0, 660.0))
        .min_size(vec2(740.0, 500.0))
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .show(ctx, |ui| {
            let footer_h = 40.0;
            let body_h = (ui.available_height() - footer_h).max(140.0);

            // ── 主体：左侧标签 + 右侧内容 ──
            ui.allocate_ui_with_layout(
                vec2(ui.available_width(), body_h),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.horizontal_top(|ui| {
                        let nav_h = ui.available_height();
                        ui.allocate_ui_with_layout(
                            vec2(182.0, nav_h),
                            Layout::top_down(Align::Min),
                            |ui| {
                                ui.add_space(4.0);
                                for tab in PrefTab::ALL {
                                    let selected = tab == st.tab;
                                    if nav_row(ui, lang.tr(tab.label_key()), tab, selected, pal)
                                        .clicked()
                                    {
                                        if st.tab != tab {
                                            st.tab = tab;
                                            st.capture = None;
                                            st.error = None;
                                            if tab == PrefTab::FileTypes {
                                                st.refresh_assoc_status();
                                            }
                                        }
                                    }
                                }
                            },
                        );
                        ui.separator();
                        let content_w = ui.available_width();
                        let content_h = ui.available_height();
                        ui.allocate_ui_with_layout(
                            vec2(content_w, content_h),
                            Layout::top_down(Align::Min),
                            |ui| {
                                ScrollArea::vertical()
                                    .id_salt(("pref_scroll", st.tab as u8))
                                    .auto_shrink([false, false])
                                    .show(ui, |ui| {
                                        ui.set_width((ui.available_width() - 10.0).max(200.0));
                                        ui.add_space(2.0);
                                        match st.tab {
                                            PrefTab::General => {
                                                general_page(ui, lang, pal, &mut st.draft)
                                            }
                                            PrefTab::FileTypes => {
                                                file_types_page(ui, lang, pal, st)
                                            }
                                            PrefTab::Appearance => {
                                                appearance_page(ui, lang, pal, &mut st.draft)
                                            }
                                            PrefTab::Scaling => {
                                                scaling_page(ui, lang, pal, &mut st.draft)
                                            }
                                            PrefTab::Controls => controls_page(
                                                ui,
                                                lang,
                                                pal,
                                                &mut st.draft,
                                                &mut st.capture,
                                                &mut st.error,
                                            ),
                                            PrefTab::Advanced => {
                                                advanced_page(ui, lang, pal, &mut st.draft)
                                            }
                                            PrefTab::Raw => {
                                                raw_page(ui, lang, pal, &mut st.draft)
                                            }
                                            PrefTab::About => about_page(ui, lang, pal),
                                        }
                                        ui.add_space(8.0);
                                    });
                            },
                        );
                    });
                },
            );

            // ── 底部：版本 + 按钮 ──
            ui.separator();
            ui.horizontal(|ui| {
                let version = lang.tr_args(
                    K::AboutVersion,
                    &[("version", env!("CARGO_PKG_VERSION"))],
                );
                ui.label(
                    RichText::new(version)
                        .small()
                        .color(pal.muted),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let btn_size = vec2(86.0, 28.0);
                    let ok = Button::new(
                        RichText::new(lang.tr(K::Ok))
                            .strong()
                            .color(pal.accent_text),
                    )
                    .fill(pal.accent)
                    .min_size(btn_size);
                    if ui.add(ok).clicked() {
                        apply_file_assoc(st);
                        result = SettingsResult::Ok;
                    }
                    let apply = Button::new(lang.tr(K::Apply)).min_size(btn_size);
                    if ui.add(apply).clicked() {
                        apply_file_assoc(st);
                        result = SettingsResult::Apply;
                    }
                    let cancel = Button::new(lang.tr(K::Cancel)).min_size(btn_size);
                    if ui.add(cancel).clicked() {
                        result = SettingsResult::Cancel;
                    }
                });
            });
        });

    if !open {
        // 标题栏 X：丢弃草稿
        st.cancel();
        return SettingsResult::Cancel;
    }
    if result == SettingsResult::Cancel {
        st.cancel();
    }
    result
}

// ───────────────────────────── 导航 ─────────────────────────────

#[derive(Clone, Copy)]
enum NavIcon {
    General,
    FileTypes,
    Appearance,
    Scaling,
    Controls,
    Advanced,
    Raw,
    About,
}

impl PrefTab {
    fn icon(self) -> NavIcon {
        match self {
            PrefTab::General => NavIcon::General,
            PrefTab::FileTypes => NavIcon::FileTypes,
            PrefTab::Appearance => NavIcon::Appearance,
            PrefTab::Scaling => NavIcon::Scaling,
            PrefTab::Controls => NavIcon::Controls,
            PrefTab::Advanced => NavIcon::Advanced,
            PrefTab::Raw => NavIcon::Raw,
            PrefTab::About => NavIcon::About,
        }
    }
}

fn nav_row(
    ui: &mut Ui,
    label: &str,
    tab: PrefTab,
    selected: bool,
    pal: &Palette,
) -> Response {
    let width = ui.available_width().max(120.0);
    let (rect, response) =
        ui.allocate_exact_size(vec2(width, 34.0), Sense::click());
    let hovered = response.hovered();
    let painter = ui.painter();
    if selected {
        painter.rect_filled(rect.shrink2(vec2(2.0, 1.0)), 4.0, pal.accent_soft);
        // 左侧强调条
        let bar = Rect::from_min_size(
            pos2(rect.min.x + 2.0, rect.min.y + 5.0),
            vec2(3.0, rect.height() - 10.0),
        );
        painter.rect_filled(bar, 1.5, pal.accent);
    } else if hovered {
        painter.rect_filled(rect.shrink2(vec2(2.0, 1.0)), 4.0, pal.hover);
    }

    let icon_center = pos2(rect.min.x + 24.0, rect.center().y);
    draw_nav_icon(painter, icon_center, tab.icon(), pal.text);

    painter.text(
        pos2(rect.min.x + 44.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(13.5),
        pal.text,
    );

    if hovered {
        response.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        response
    }
}

/// 用矢量图形绘制标签图标，不依赖字体中的符号字形。
fn draw_nav_icon(p: &Painter, c: Pos2, icon: NavIcon, color: Color32) {
    let s = Stroke::new(1.6_f32, color);
    match icon {
        NavIcon::General => {
            // 调节滑杆
            for (i, y) in [c.y - 5.0, c.y, c.y + 5.0].iter().enumerate() {
                p.line_segment([pos2(c.x - 7.0, *y), pos2(c.x + 7.0, *y)], s);
                let kx = c.x
                    + match i {
                        0 => -3.0,
                        1 => 3.0,
                        _ => -1.0,
                    };
                p.circle_filled(pos2(kx, *y), 2.0, color);
            }
        }
        NavIcon::FileTypes => {
            // 带折角的图片文件图标（纯矢量绘制）
            let outline = vec![
                pos2(c.x - 6.0, c.y - 8.0),
                pos2(c.x + 2.5, c.y - 8.0),
                pos2(c.x + 7.0, c.y - 3.5),
                pos2(c.x + 7.0, c.y + 8.0),
                pos2(c.x - 6.0, c.y + 8.0),
            ];
            p.add(Shape::closed_line(outline, s));
            p.line_segment([pos2(c.x + 2.5, c.y - 8.0), pos2(c.x + 2.5, c.y - 3.5)], s);
            p.line_segment([pos2(c.x + 2.5, c.y - 3.5), pos2(c.x + 7.0, c.y - 3.5)], s);
            p.circle_filled(pos2(c.x - 2.2, c.y - 0.6), 1.0, color);
            p.add(Shape::line(
                vec![
                    pos2(c.x - 3.5, c.y + 4.5),
                    pos2(c.x - 0.8, c.y + 1.2),
                    pos2(c.x + 1.2, c.y + 3.0),
                    pos2(c.x + 3.2, c.y + 1.2),
                ],
                s,
            ));
        }
        NavIcon::Appearance => {
            // 半明半暗圆（主题）
            p.circle_stroke(c, 7.0, s);
            let mut pts = vec![c];
            for i in 0..=12 {
                let a = -std::f32::consts::FRAC_PI_2
                    + std::f32::consts::PI * i as f32 / 12.0;
                pts.push(pos2(c.x + 6.5 * a.cos(), c.y + 6.5 * a.sin()));
            }
            p.add(Shape::convex_polygon(pts, color, Stroke::NONE));
        }
        NavIcon::Scaling => {
            // 放大镜
            let center = pos2(c.x - 1.5, c.y - 1.5);
            p.circle_stroke(center, 5.5, s);
            p.line_segment(
                [
                    pos2(center.x + 4.0, center.y + 4.0),
                    pos2(c.x + 7.0, c.y + 7.0),
                ],
                Stroke::new(2.0_f32, color),
            );
        }
        NavIcon::Controls => {
            // 键盘
            let r = Rect::from_center_size(c, vec2(17.0, 11.0));
            p.rect_stroke(r, 2.0, s);
            for i in 0..3 {
                let x = c.x - 5.0 + i as f32 * 5.0;
                p.line_segment([pos2(x, c.y - 2.0), pos2(x, c.y - 1.0)], s);
            }
            p.line_segment(
                [pos2(c.x - 4.0, c.y + 2.5), pos2(c.x + 4.0, c.y + 2.5)],
                s,
            );
        }
        NavIcon::Advanced => {
            // 齿轮
            p.circle_stroke(c, 4.0, s);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::TAU / 8.0;
                let (sin, cos) = a.sin_cos();
                p.line_segment(
                    [
                        pos2(c.x + cos * 5.5, c.y + sin * 5.5),
                        pos2(c.x + cos * 8.0, c.y + sin * 8.0),
                    ],
                    s,
                );
            }
        }
        NavIcon::Raw => {
            // 光圈（RAW 感光数据）
            p.circle_stroke(c, 7.5, s);
            for i in 0..6 {
                let a = i as f32 * std::f32::consts::TAU / 6.0 + 0.35;
                let a2 = a + 0.85;
                p.line_segment(
                    [
                        pos2(c.x + a.cos() * 7.0, c.y + a.sin() * 7.0),
                        pos2(c.x + a2.cos() * 7.0, c.y + a2.sin() * 7.0),
                    ],
                    s,
                );
            }
        }
        NavIcon::About => {
            // 信息
            p.circle_stroke(c, 7.5, s);
            p.circle_filled(pos2(c.x, c.y - 3.5), 1.2, color);
            p.line_segment([pos2(c.x, c.y - 1.0), pos2(c.x, c.y + 4.0)], s);
        }
    }
}

// ───────────────────────────── 通用控件 ─────────────────────────────

fn group<R>(
    ui: &mut Ui,
    pal: &Palette,
    title: &str,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    Frame::none()
        .fill(pal.group)
        .stroke(Stroke::new(1.0_f32, pal.stroke))
        .rounding(Rounding::same(6.0))
        .inner_margin(Margin::symmetric(14.0, 10.0))
        .outer_margin(Margin::symmetric(2.0, 6.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical_centered(|ui| {
                ui.label(
                    RichText::new(title)
                        .strong()
                        .size(14.0)
                        .color(pal.text),
                );
            });
            ui.add_space(6.0);
            add(ui)
        })
        .inner
}

fn hint(ui: &mut Ui, pal: &Palette, text: &str) {
    ui.label(RichText::new(text).small().color(pal.muted));
}

fn combo<T: PartialEq + Copy>(
    ui: &mut Ui,
    id: &str,
    current: T,
    options: &[(T, &str)],
    width: f32,
) -> Option<T> {
    let selected = options
        .iter()
        .find(|(v, _)| *v == current)
        .map(|(_, s)| *s)
        .unwrap_or("");
    let mut chosen = None;
    ComboBox::from_id_salt(id)
        .selected_text(selected)
        .width(width)
        .show_ui(ui, |ui| {
            for &(value, label) in options {
                if ui.selectable_label(value == current, label).clicked() {
                    chosen = Some(value);
                }
            }
        });
    chosen
}

fn drag_value(
    ui: &mut Ui,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    speed: f64,
    suffix: &str,
) {
    ui.add(
        DragValue::new(value)
            .range(range)
            .speed(speed)
            .max_decimals(2)
            .suffix(suffix),
    );
}

// ───────────────────────────── 常规 ─────────────────────────────

fn general_page(ui: &mut Ui, lang: Lang, pal: &Palette, draft: &mut Config) {
    // 语言
    group(ui, pal, lang.tr(K::PrefGroupLanguage), |ui| {
        ui.horizontal(|ui| {
            ui.label(lang.tr(K::PrefLanguage));
            let system = Lang::system();
            let selected_text = match Lang::from_code(&draft.language) {
                Some(l) => l.native_name().to_string(),
                None => format!(
                    "{} ({})",
                    lang.tr(K::PrefLanguageSystem),
                    system.native_name()
                ),
            };
            let mut chosen: Option<String> = None;
            ComboBox::from_id_salt("pref_language")
                .selected_text(selected_text)
                .width(220.0)
                .show_ui(ui, |ui| {
                    let system_label = format!(
                        "{} ({})",
                        lang.tr(K::PrefLanguageSystem),
                        system.native_name()
                    );
                    if ui
                        .selectable_label(draft.language.is_empty(), system_label)
                        .clicked()
                    {
                        chosen = Some(String::new());
                    }
                    for l in crate::i18n::ALL_LANGS {
                        if ui
                            .selectable_label(
                                draft.language == l.code(),
                                l.native_name(),
                            )
                            .clicked()
                        {
                            chosen = Some(l.code().to_string());
                        }
                    }
                });
            if let Some(code) = chosen {
                draft.language = code;
            }
        });
        hint(ui, pal, lang.tr(K::PrefLanguageHint));
    });

    // 文件夹导航
    group(ui, pal, lang.tr(K::PrefGroupNavigation), |ui| {
        ui.label(lang.tr(K::PrefNavMode));
        ui.indent("nav_modes", |ui| {
            ui.radio_value(&mut draft.nav_mode, NavMode::Stop, lang.tr(K::PrefNavStop));
            ui.radio_value(&mut draft.nav_mode, NavMode::Loop, lang.tr(K::PrefNavLoop));
            ui.radio_value(
                &mut draft.nav_mode,
                NavMode::NextFolder,
                lang.tr(K::PrefNavNextFolder),
            );
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(lang.tr(K::PrefSortMode));
            let fields = [
                (SortField::Name, lang.tr(K::SortName)),
                (SortField::Modified, lang.tr(K::SortModified)),
                (SortField::Type, lang.tr(K::SortType)),
                (SortField::Size, lang.tr(K::SortSize)),
                (SortField::Created, lang.tr(K::SortCreated)),
                (SortField::Extension, lang.tr(K::SortExtension)),
                (SortField::Attributes, lang.tr(K::SortAttributes)),
                (SortField::Dimensions, lang.tr(K::SortDimensions)),
                (SortField::Duration, lang.tr(K::SortDuration)),
            ];
            if let Some(field) = combo(
                ui,
                "pref_sort_field",
                draft.sort_mode.field(),
                &fields,
                150.0,
            ) {
                draft.sort_mode = SortMode::from_field_direction(field, draft.sort_mode.direction());
            }
            let directions = [
                (SortDirection::Ascending, lang.tr(K::SortAscending)),
                (SortDirection::Descending, lang.tr(K::SortDescending)),
            ];
            if let Some(direction) = combo(
                ui,
                "pref_sort_direction",
                draft.sort_mode.direction(),
                &directions,
                110.0,
            ) {
                draft.sort_mode =
                    SortMode::from_field_direction(draft.sort_mode.field(), direction);
            }
        });
    });

    // 幻灯片
    group(ui, pal, lang.tr(K::PrefGroupSlideshow), |ui| {
        ui.checkbox(&mut draft.slideshow_loop, lang.tr(K::PrefLoopSlideshow));
        ui.horizontal(|ui| {
            ui.label(lang.tr(K::PrefSwitchInterval));
            drag_value(ui, &mut draft.slideshow_secs, 0.5..=3600.0, 0.5, " s");
        });
    });

    // 图片墙
    group(ui, pal, lang.tr(K::PrefGroupWall), |ui| {
        ui.checkbox(&mut draft.crop_thumbnails, lang.tr(K::PrefCropThumbs));
        ui.horizontal(|ui| {
            ui.label(lang.tr(K::PrefWallCell));
            drag_value(ui, &mut draft.wall_cell, 90.0..=320.0, 2.0, " px");
        });
        ui.horizontal(|ui| {
            ui.label(lang.tr(K::PrefWallScrollFactor));
            ui.add(Slider::new(&mut draft.wall_scroll_factor, 0.25..=4.0)
                .custom_formatter(|v, _| format!("{:.0}%", v * 100.0))
                .max_decimals(2));
        });
    });

    // 界面微调
    group(ui, pal, lang.tr(K::PrefGroupUiTweaks), |ui| {
        ui.checkbox(&mut draft.window_title_info, lang.tr(K::PrefWindowTitleInfo));
        ui.checkbox(
            &mut draft.fullscreen_info_bar,
            lang.tr(K::PrefFullscreenBar),
        );
        ui.checkbox(&mut draft.show_status_bar, lang.tr(K::PrefStatusBar));
    });

    // 快速复制/移动目标目录
    group(ui, pal, lang.tr(K::PrefGroupQuickDirs), |ui| {
        hint(ui, pal, lang.tr(K::PrefQuickDirsHint));
        ui.add_space(4.0);
        for i in 0..9 {
            ui.horizontal(|ui| {
                ui.label(format!("{}.", i + 1));
                let field_w = (ui.available_width() - 42.0).max(120.0);
                ui.add_sized(
                    [field_w, 22.0],
                    TextEdit::singleline(&mut draft.destinations[i]),
                );
                let browse = Button::new("…").min_size(vec2(28.0, 22.0));
                if ui
                    .add(browse)
                    .on_hover_text(lang.tr(K::PrefBrowseFolder))
                    .clicked()
                {
                    if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                        draft.destinations[i] = path_to_dest_string(&dir);
                    }
                }
            });
        }
    });
}

/// 把选中的绝对路径压缩为 `~` 形式（位于用户主目录下时）
fn path_to_dest_string(dir: &std::path::Path) -> String {
    if let Some(home) = directories::UserDirs::new().map(|u| u.home_dir().to_path_buf()) {
        if let Ok(rel) = dir.strip_prefix(&home) {
            if rel.as_os_str().is_empty() {
                return "~".to_string();
            }
            return format!("~{}", rel.display());
        }
    }
    dir.display().to_string()
}

// ───────────────────────────── 文件关联 ─────────────────────────────

fn file_types_page(ui: &mut Ui, lang: Lang, pal: &Palette, st: &mut SettingsUi) {
    use crate::gallery::IMAGE_EXTS;
    group(ui, pal, lang.tr(K::PrefFileTypes), |ui| {
        ui.add(
            Label::new(
                RichText::new(lang.tr(K::AssocHint))
                    .small()
                    .color(pal.muted),
            )
            .wrap(),
        );
        ui.add_space(6.0);

        ui.horizontal_wrapped(|ui| {
            if ui.button(lang.tr(K::AssocSelectAll)).clicked() {
                st.assoc_checked.fill(true);
                st.assoc_dirty = true;
            }
            if ui.button(lang.tr(K::AssocSelectNone)).clicked() {
                st.assoc_checked.fill(false);
                st.assoc_dirty = true;
            }
            ui.separator();
            if ui.button(lang.tr(K::AssocOpenSystemSettings)).clicked() {
                crate::file_assoc::open_system_default_apps();
            }
            if ui.button(lang.tr(K::AssocRefresh)).clicked() {
                st.refresh_assoc_status();
                st.assoc_notice = None;
            }
        });
        ui.add_space(6.0);

        // 为 ui.horizontal 的列间距预留宽度，避免三列总宽超过可用宽度触发窗口每帧扩张
        let avail_w = ui.available_width().max(320.0);
        let col_spacing = ui.spacing().item_spacing.x * 2.0;
        let ext_w = 110.0_f32;
        let fmt_w = (avail_w * 0.26).clamp(110.0, 170.0);
        let status_w = (avail_w - ext_w - fmt_w - col_spacing).max(100.0);

        let text_cell = |ui: &mut Ui, width: f32, text: RichText| -> Response {
            ui.allocate_ui_with_layout(
                vec2(width, 22.0),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.set_min_width(width);
                    ui.set_max_width(width);
                    ui.add(Label::new(text).truncate())
                },
            )
            .inner
        };

        ui.horizontal(|ui| {
            text_cell(
                ui,
                ext_w,
                RichText::new(lang.tr(K::AssocColExtension))
                    .strong()
                    .color(pal.muted),
            );
            text_cell(
                ui,
                fmt_w,
                RichText::new(lang.tr(K::AssocColFormat))
                    .strong()
                    .color(pal.muted),
            );
            text_cell(
                ui,
                status_w,
                RichText::new(lang.tr(K::AssocColCurrentDefault))
                    .strong()
                    .color(pal.muted),
            );
        });
        ui.separator();

        for (i, ext) in IMAGE_EXTS.iter().enumerate() {
            let fmt_desc = crate::file_assoc::format_type_desc(ext, lang);
            let (is_def, app_name) = st
                .assoc_states
                .get(i)
                .map(|s| (s.is_default, s.default_app.clone()))
                .unwrap_or((false, String::new()));
            let status_text = if app_name.is_empty() {
                lang.tr(K::AssocNoDefault).to_string()
            } else {
                app_name.clone()
            };

            let mut toggled = false;
            ui.horizontal(|ui| {
                let resp = ui.allocate_ui_with_layout(
                    vec2(ext_w, 24.0),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.set_min_width(ext_w);
                        ui.set_max_width(ext_w);
                        ui.checkbox(&mut st.assoc_checked[i], format!(".{ext}"))
                    },
                );
                if resp.inner.changed() {
                    toggled = true;
                }
                text_cell(ui, fmt_w, RichText::new(fmt_desc).color(pal.text));
                let status_resp = text_cell(
                    ui,
                    status_w,
                    RichText::new(status_text)
                        .strong()
                        .color(if is_def { pal.accent } else { pal.muted }),
                );
                if !app_name.is_empty() {
                    let _ = status_resp.on_hover_text(&app_name);
                }
            });
            if toggled {
                st.assoc_dirty = true;
            }
        }

        if let Some(msg) = &st.assoc_notice {
            ui.add_space(6.0);
            ui.add(Label::new(RichText::new(msg).color(pal.accent)).wrap());
        }
        ui.add_space(4.0);
        ui.add(
            Label::new(
                RichText::new(lang.tr(K::AssocUserChoiceHint))
                    .small()
                    .color(pal.muted),
            )
            .wrap(),
        );
    });
}

/// 应用文件关联草稿到系统注册表；对受 UserChoice 保护未立即生效的类型给出提示并打开系统设置
fn apply_file_assoc(st: &mut SettingsUi) {
    if !st.assoc_dirty {
        return;
    }
    let notice_lang = Lang::from_config(&st.draft.language);
    let selected: Vec<String> = crate::gallery::IMAGE_EXTS
        .iter()
        .zip(st.assoc_checked.iter())
        .filter_map(|(ext, &checked)| checked.then(|| (*ext).to_string()))
        .collect();
    crate::file_assoc::apply_associations(&selected, notice_lang);
    st.assoc_states = crate::file_assoc::query_associations();

    let mut pending: Vec<String> = Vec::new();
    for (i, ext) in crate::gallery::IMAGE_EXTS.iter().enumerate() {
        let checked = st.assoc_checked.get(i).copied().unwrap_or(false);
        let is_def = st
            .assoc_states
            .get(i)
            .map(|s| s.is_default)
            .unwrap_or(false);
        if checked != is_def {
            pending.push(format!(".{ext}"));
        }
    }
    if pending.is_empty() {
        st.assoc_notice = Some(notice_lang.tr(K::AssocAppliedOk).to_string());
    } else {
        let list = pending.join(", ");
        st.assoc_notice = Some(
            notice_lang.tr_args(K::AssocNeedSystemConfirm, &[("list", &list)]),
        );
        if !st.assoc_auto_opened {
            st.assoc_auto_opened = true;
            crate::file_assoc::open_system_default_apps();
        }
    }
    st.assoc_dirty = false;
}

// ───────────────────────────── 外观 ─────────────────────────────

fn appearance_page(ui: &mut Ui, lang: Lang, pal: &Palette, draft: &mut Config) {
    group(ui, pal, lang.tr(K::PrefGroupColors), |ui| {
        ui.horizontal(|ui| {
            ui.label(lang.tr(K::PrefTheme));
            ui.radio_value(&mut draft.theme, ThemeMode::Dark, lang.tr(K::PrefThemeDark));
            ui.radio_value(
                &mut draft.theme,
                ThemeMode::Light,
                lang.tr(K::PrefThemeLight),
            );
        });
        ui.horizontal(|ui| {
            ui.label(lang.tr(K::PrefAccent));
            ui.color_edit_button_srgb(&mut draft.accent_color);
        });
    });

    group(ui, pal, lang.tr(K::PrefGroupWindowTweaks), |ui| {
        ui.checkbox(&mut draft.checkerboard, lang.tr(K::PrefCheckerboard));
        ui.horizontal(|ui| {
            ui.label(lang.tr(K::PrefUiScale));
            ui.add(
                Slider::new(&mut draft.ui_scale, 0.8..=1.5)
                    .custom_formatter(|v, _| format!("{:.0}%", v * 100.0))
                    .max_decimals(2),
            );
        });
    });
}

// ───────────────────────────── 缩放 ─────────────────────────────

fn scaling_page(ui: &mut Ui, lang: Lang, pal: &Palette, draft: &mut Config) {
    group(ui, pal, lang.tr(K::PrefGroupScaling), |ui| {
        ui.horizontal(|ui| {
            ui.label(lang.tr(K::PrefScaleFilter));
            let options = [
                (ScaleFilter::Nearest, lang.tr(K::PrefFilterNearest)),
                (ScaleFilter::Bilinear, lang.tr(K::PrefFilterBilinear)),
                (ScaleFilter::Bicubic, lang.tr(K::PrefFilterBicubic)),
                (ScaleFilter::Lanczos3, lang.tr(K::PrefFilterLanczos)),
            ];
            if let Some(v) = combo(ui, "pref_filter", draft.scale_filter, &options, 200.0) {
                draft.scale_filter = v;
            }
        });
        ui.checkbox(&mut draft.smooth_upscaling, lang.tr(K::PrefSmoothUpscale));
        ui.checkbox(&mut draft.mipmaps, lang.tr(K::PrefMipmaps));
        hint(ui, pal, lang.tr(K::PrefScalingHint));
    });

    group(ui, pal, lang.tr(K::PrefGroupZoom), |ui| {
        ui.horizontal(|ui| {
            ui.label(lang.tr(K::PrefZoomStep));
            drag_value(ui, &mut draft.zoom_step, 0.05..=1.0, 0.01, "");
        });
        ui.checkbox(&mut draft.zoom_absolute, lang.tr(K::PrefZoomAbsolute));
        hint(ui, pal, lang.tr(K::PrefZoomHint));
    });
}

// ───────────────────────────── 控制 ─────────────────────────────

fn controls_page(
    ui: &mut Ui,
    lang: Lang,
    pal: &Palette,
    draft: &mut Config,
    capture: &mut Option<Action>,
    error: &mut Option<String>,
) {
    group(ui, pal, lang.tr(K::PrefGroupMouse), |ui| {
        ui.label(lang.tr(K::PrefWheelBehavior));
        ui.radio_value(
            &mut draft.wheel_zooms,
            false,
            lang.tr(K::PrefWheelNavigate),
        );
        ui.radio_value(
            &mut draft.wheel_zooms,
            true,
            lang.tr(K::PrefWheelZoom),
        );
    });

    group(ui, pal, lang.tr(K::PrefGroupShortcuts), |ui| {
        hint(ui, pal, lang.tr(K::PrefShortcutCapturingHint));
        ui.add_space(4.0);
        const ACTION_W: f32 = 270.0;
        const KEY_W: f32 = 150.0;
        let cell = |ui: &mut Ui, width: f32, height: f32, text: RichText| {
            ui.allocate_ui_with_layout(
                vec2(width, height),
                Layout::left_to_right(Align::Center),
                |ui| {
                    // allocate_ui_with_layout 只按实际内容收缩，需显式撑满列宽才能对齐
                    ui.set_min_width(width);
                    ui.set_max_width(width);
                    ui.add(Label::new(text).truncate());
                },
            );
        };
        ui.horizontal(|ui| {
            cell(
                ui,
                ACTION_W,
                20.0,
                RichText::new(lang.tr(K::PrefShortcutAction)).strong(),
            );
            cell(
                ui,
                KEY_W,
                20.0,
                RichText::new(lang.tr(K::PrefShortcutKey)).strong(),
            );
        });
        ui.separator();

        let mut toggle_action: Option<Action> = None;
        let mut cancel_capture = false;
        for &action in ACTIONS {
            ui.horizontal(|ui| {
                cell(
                    ui,
                    ACTION_W,
                    22.0,
                    RichText::new(lang.tr(action.label_key())),
                );
                if *capture == Some(action) {
                    cell(
                        ui,
                        KEY_W,
                        22.0,
                        RichText::new(lang.tr(K::PrefPressKey))
                            .italics()
                            .color(pal.accent),
                    );
                    if ui.button(lang.tr(K::Cancel)).clicked() {
                        cancel_capture = true;
                    }
                } else {
                    let binding = shortcuts::action_binding(draft, action);
                    cell(
                        ui,
                        KEY_W,
                        22.0,
                        RichText::new(binding.display())
                            .strong()
                            .color(pal.text),
                    );
                    if ui.button(lang.tr(K::PrefEdit)).clicked() {
                        toggle_action = Some(action);
                    }
                }
            });
            // 录入失败的原因直接显示在正在录入的这一行下方，避免被长列表挤出视野
            if *capture == Some(action) {
                if let Some(err) = error.as_ref() {
                    ui.horizontal(|ui| {
                        ui.add_space(4.0);
                        ui.colored_label(pal.error, err);
                    });
                }
            }
            // 若该动作正在录入按键而用户还没按，允许单独点击其他动作的编辑按钮
        }
        if cancel_capture {
            *capture = None;
            *error = None;
        }
        if let Some(a) = toggle_action {
            *capture = Some(a);
            *error = None;
            ui.memory_mut(|m| m.stop_text_input());
        }
        ui.add_space(4.0);
        if ui.button(lang.tr(K::PrefResetDefaults)).clicked() {
            draft.shortcuts.clear();
            *capture = None;
            *error = None;
        }
    });
}

// ───────────────────────────── 高级 ─────────────────────────────

fn advanced_page(ui: &mut Ui, lang: Lang, pal: &Palette, draft: &mut Config) {
    group(ui, pal, lang.tr(K::PrefGroupEditing), |ui| {
        ui.horizontal(|ui| {
            ui.label(lang.tr(K::PrefJpegQuality));
            ui.add(
                DragValue::new(&mut draft.jpeg_quality)
                    .range(1..=100)
                    .speed(1.0),
            );
        });
        hint(ui, pal, lang.tr(K::PrefJpegHint));
    });

    group(ui, pal, lang.tr(K::PrefGroupFileOps), |ui| {
        ui.checkbox(&mut draft.confirm_trash, lang.tr(K::PrefConfirmTrash));
        ui.checkbox(&mut draft.confirm_delete, lang.tr(K::PrefConfirmDelete));
    });

    group(ui, pal, lang.tr(K::PrefGroupPerformance), |ui| {
        ui.horizontal(|ui| {
            ui.label(lang.tr(K::PrefThumbCache));
            ui.add(
                DragValue::new(&mut draft.thumb_cache_size)
                    .range(32..=1024)
                    .speed(8.0),
            );
        });
        hint(ui, pal, lang.tr(K::PrefThumbCacheHint));
        ui.checkbox(
            &mut draft.thumb_disk_cache,
            lang.tr(K::PrefThumbDiskCache),
        );
        hint(ui, pal, lang.tr(K::PrefThumbDiskCacheHint));
        ui.horizontal(|ui| {
            ui.label(lang.tr(K::PrefThumbThreads));
            ui.add(
                DragValue::new(&mut draft.thumb_threads)
                    .range(1..=16)
                    .speed(1.0),
            );
        });
        hint(ui, pal, lang.tr(K::PrefThumbThreadsHint));
    });

    group(ui, pal, lang.tr(K::PrefAdvanced), |ui| {
        hint(ui, pal, lang.tr(K::PrefResetHint));
        ui.add_space(4.0);
        if ui.button(lang.tr(K::PrefResetAll)).clicked() {
            *draft = Config::default();
        }
    });
}

// ───────────────────────────── RAW ─────────────────────────────

fn raw_page(ui: &mut Ui, lang: Lang, pal: &Palette, draft: &mut Config) {
    group(ui, pal, lang.tr(K::PrefGroupRaw), |ui| {
        ui.horizontal(|ui| {
            ui.label(lang.tr(K::PrefRawDecodeMode));
            let options = [
                (
                    RawDecodeMode::Embedded,
                    lang.tr(K::PrefRawModeEmbedded),
                ),
                (RawDecodeMode::HalfSize, lang.tr(K::PrefRawModeHalf)),
                (RawDecodeMode::FullSize, lang.tr(K::PrefRawModeFull)),
            ];
            if let Some(mode) = combo(
                ui,
                "raw_decode_mode",
                draft.raw_decode_mode,
                &options,
                260.0,
            ) {
                draft.raw_decode_mode = mode;
            }
        });
        hint(ui, pal, lang.tr(K::PrefRawModeHint));

        ui.add_space(6.0);
        ui.checkbox(&mut draft.raw_camera_wb, lang.tr(K::PrefRawCameraWb));
        ui.checkbox(&mut draft.raw_auto_wb, lang.tr(K::PrefRawAutoWb));
        ui.checkbox(
            &mut draft.raw_high_quality,
            lang.tr(K::PrefRawHighQuality),
        );
        ui.horizontal(|ui| {
            ui.label(lang.tr(K::PrefRawBrightness));
            drag_value(ui, &mut draft.raw_brightness, 0.25..=4.0, 0.05, "");
        });
        hint(ui, pal, lang.tr(K::PrefRawHint));
    });
}

// ───────────────────────────── 关于 ─────────────────────────────

fn about_page(ui: &mut Ui, lang: Lang, pal: &Palette) {
    group(ui, pal, lang.tr(K::AboutHeading), |ui| {
        ui.label(RichText::new(lang.tr(K::AboutDesc)).color(pal.text));
        ui.add_space(6.0);
        ui.label(
            RichText::new(lang.tr_args(
                K::AboutVersion,
                &[("version", env!("CARGO_PKG_VERSION"))],
            ))
            .strong(),
        );
        ui.label(lang.tr(K::AboutLicense));
        ui.label(lang.tr(K::AboutBuiltWith));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(lang.tr(K::AboutInspired));
            if ui.link(lang.tr(K::AboutQimgvLink)).clicked() {
                let _ = open::that("https://github.com/easymodo/qimgv");
            }
        });
    });
}

// ───────────────────── 快捷键录入（由 App 的按键处理调用） ─────────────────────

/// 处理录入中的快捷键事件。
///
/// 返回 `true` 表示事件已被录入流程消费（调用方应停止处理其他快捷键）。
/// 按下 Esc 取消录入；非法/冲突按键会把本地化错误写入 `st.error`。
pub fn handle_capture_key(
    ctx: &Context,
    st: &mut SettingsUi,
    lang: Lang,
) -> bool {
    let Some(action) = st.capture else {
        return false;
    };
    // 录入期间接管键盘：取消文本框/按钮焦点，避免按键同时被界面控件处理
    ctx.memory_mut(|m| m.stop_text_input());
    let events = ctx.input(|i| i.events.clone());
    for event in &events {
        if let Event::Key {
            key,
            pressed: true,
            repeat: false,
            modifiers,
            ..
        } = event
        {
            if *key == Key::Escape {
                st.capture = None;
                st.error = None;
            } else {
                let binding = Binding::from_event(*key, *modifiers);
                match shortcuts::validate(&st.draft, action, &binding) {
                    Ok(()) => {
                        shortcuts::set_binding(&mut st.draft, action, &binding);
                        st.capture = None;
                        st.error = None;
                    }
                    Err(Conflict::Reserved) => {
                        st.error = Some(lang.tr(K::PrefShortcutReserved).to_string());
                    }
                    Err(Conflict::Action(other)) => {
                        st.error = Some(lang.tr_args(
                            K::PrefShortcutConflict,
                            &[("action", lang.tr(other.label_key()))],
                        ));
                    }
                }
            }
            break;
        }
    }
    // 吞掉本帧全部键盘事件（包括按键释放），录入状态下不触发后台快捷键或控件
    ctx.input_mut(|i| i.events.retain(|e| !matches!(e, Event::Key { .. })));
    true
}
