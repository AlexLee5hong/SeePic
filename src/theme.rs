//! 主题与调色板：根据配置生成自定义绘制所需的颜色，并应用到 egui 视觉样式。

use crate::config::{Config, ThemeMode};
use egui::{Color32, Context, Stroke, Visuals};

/// 全局调色板（自定义绘制的面板、缩略图墙、侧边栏等使用）
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub light: bool,
    /// 中央视图背景
    pub bg: Color32,
    /// 浮动窗口背景
    pub window: Color32,
    /// 状态栏 / 缩略图面板背景
    pub panel: Color32,
    /// 左侧目录树背景
    pub sidebar: Color32,
    /// 设置页分组框背景
    pub group: Color32,
    /// 边框 / 分隔线
    pub stroke: Color32,
    /// 主要文字
    pub text: Color32,
    /// 次要文字
    pub muted: Color32,
    /// 装饰线、占位符
    pub faint: Color32,
    pub accent: Color32,
    /// 强调色上的文字
    pub accent_text: Color32,
    /// 强调色混合后的选中背景（侧边栏行、选中项）
    pub accent_soft: Color32,
    /// 悬停背景
    pub hover: Color32,
    /// 图片墙缩略图卡片背景
    pub card: Color32,
    /// 全屏信息条背景
    pub overlay: Color32,
    pub overlay_text: Color32,
    pub folder: Color32,
    pub folder_open: Color32,
    pub folder_stroke: Color32,
    pub error: Color32,
    pub checker_dark: Color32,
    pub checker_light: Color32,
}

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

fn luminance(c: Color32) -> f32 {
    (0.2126 * c.r() as f32 + 0.7152 * c.g() as f32 + 0.0722 * c.b() as f32) / 255.0
}

impl Palette {
    pub fn from_config(config: &Config) -> Self {
        let light = config.theme == ThemeMode::Light;
        let accent = Color32::from_rgb(
            config.accent_color[0],
            config.accent_color[1],
            config.accent_color[2],
        );
        let accent_text = contrast_text(accent);

        if light {
            let sidebar = Color32::from_gray(238);
            let mut pal = Self {
                light,
                bg: Color32::from_gray(244),
                window: Color32::from_gray(247),
                panel: Color32::from_gray(232),
                sidebar,
                group: Color32::from_gray(252),
                stroke: Color32::from_gray(203),
                text: Color32::from_gray(28),
                muted: Color32::from_gray(105),
                faint: Color32::from_gray(185),
                accent,
                accent_text,
                accent_soft: Color32::BLACK,
                hover: Color32::from_gray(219),
                card: Color32::from_gray(228),
                overlay: Color32::from_black_alpha(175),
                overlay_text: Color32::from_gray(245),
                folder: Color32::from_rgb(236, 178, 66),
                folder_open: Color32::from_rgb(255, 200, 90),
                folder_stroke: Color32::from_rgb(160, 115, 40),
                error: Color32::from_rgb(185, 40, 40),
                checker_dark: Color32::from_gray(205),
                checker_light: Color32::from_gray(238),
            };
            pal.accent_soft = mix(sidebar, accent, 0.30);
            pal
        } else {
            let sidebar = Color32::from_gray(35);
            let mut pal = Self {
                light,
                bg: Color32::from_gray(27),
                window: Color32::from_gray(33),
                panel: Color32::from_gray(30),
                sidebar,
                group: Color32::from_gray(40),
                stroke: Color32::from_gray(64),
                text: Color32::from_gray(235),
                muted: Color32::from_gray(158),
                faint: Color32::from_gray(72),
                accent,
                accent_text,
                accent_soft: Color32::BLACK,
                hover: Color32::from_gray(58),
                card: Color32::from_gray(33),
                overlay: Color32::from_black_alpha(185),
                overlay_text: Color32::from_gray(240),
                folder: Color32::from_rgb(226, 172, 62),
                folder_open: Color32::from_rgb(255, 192, 82),
                folder_stroke: Color32::from_rgb(150, 110, 40),
                error: Color32::from_rgb(255, 115, 115),
                checker_dark: Color32::from_gray(58),
                checker_light: Color32::from_gray(82),
            };
            pal.accent_soft = mix(sidebar, accent, 0.38);
            pal
        }
    }

}

/// 根据背景亮度选择深色或浅色文字
pub fn contrast_text(bg: Color32) -> Color32 {
    if luminance(bg) > 0.58 {
        Color32::from_gray(18)
    } else {
        Color32::from_gray(246)
    }
}

/// 把主题与界面缩放应用到 egui 上下文（启动时与点击“应用/确定”后调用）
pub fn apply(ctx: &Context, config: &Config) {
    let pal = Palette::from_config(config);
    let mut v = if pal.light {
        Visuals::light()
    } else {
        Visuals::dark()
    };

    v.dark_mode = !pal.light;
    v.panel_fill = pal.bg;
    v.window_fill = pal.window;
    v.window_stroke = Stroke::new(1.0_f32, pal.stroke);
    v.hyperlink_color = pal.accent;
    v.error_fg_color = pal.error;
    v.selection.bg_fill = pal.accent;
    v.selection.stroke = Stroke::new(1.0_f32, pal.accent_text);

    if pal.light {
        v.faint_bg_color = Color32::from_gray(236);
        v.extreme_bg_color = Color32::WHITE;
        v.code_bg_color = Color32::from_gray(232);
        v.warn_fg_color = Color32::from_rgb(165, 105, 0);
        v.widgets.noninteractive.bg_fill = pal.window;
        v.widgets.noninteractive.weak_bg_fill = pal.window;
        v.widgets.inactive.bg_fill = Color32::from_gray(226);
        v.widgets.inactive.weak_bg_fill = Color32::from_gray(226);
        v.widgets.hovered.bg_fill = Color32::from_gray(214);
        v.widgets.hovered.weak_bg_fill = Color32::from_gray(217);
        v.widgets.active.bg_fill = Color32::from_gray(200);
    } else {
        v.faint_bg_color = Color32::from_gray(35);
        v.extreme_bg_color = Color32::from_gray(18);
        v.code_bg_color = Color32::from_gray(35);
        v.warn_fg_color = Color32::from_rgb(255, 190, 80);
        v.widgets.noninteractive.bg_fill = pal.window;
        v.widgets.noninteractive.weak_bg_fill = pal.window;
        v.widgets.inactive.bg_fill = Color32::from_gray(52);
        v.widgets.inactive.weak_bg_fill = Color32::from_gray(52);
        v.widgets.hovered.bg_fill = Color32::from_gray(68);
        v.widgets.hovered.weak_bg_fill = Color32::from_gray(62);
        v.widgets.active.bg_fill = Color32::from_gray(76);
    }

    v.widgets.noninteractive.fg_stroke.color = pal.text;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, pal.stroke);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, pal.accent);
    v.widgets.active.bg_stroke = Stroke::new(1.5_f32, pal.accent);
    v.widgets.open.bg_stroke = Stroke::new(1.0_f32, pal.accent);

    ctx.set_visuals(v);
    ctx.set_zoom_factor(config.ui_scale.clamp(0.8, 1.5));
}
