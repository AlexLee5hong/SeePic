// Windows 下使用 GUI 子系统，启动时不弹出控制台窗口。
#![windows_subsystem = "windows"]

mod app;
mod config;
mod decode;
mod dragdrop;
mod file_ops;
mod gallery;
mod i18n;
mod loader;
mod settings;
mod shortcuts;
mod sidebar;
mod theme;
mod thumbs;

use eframe::egui;

/// 静态嵌入的中文界面字体（GB2312 常用字子集，由微软雅黑子集化而来，1.8MB）。
/// 使用 `FontData::from_static` 借用静态数据，避免运行时读盘 + 多份拷贝。
const CN_FONT_BYTES: &[u8] = include_bytes!("../assets/ui_font_gb.ttf");

/// 运行时窗口 / 任务栏图标（选中标识：01 瞳框 IRIS FRAME，256×256 RGBA）。
const APP_ICON_PNG: &[u8] = include_bytes!("../assets/seepic-256.png");

fn main() {
    // 命令行参数：第一个非开关参数视为要打开的图片/目录路径
    let mut initial_path: Option<String> = None;
    for arg in std::env::args().skip(1) {
        if !arg.starts_with('-') {
            initial_path = Some(arg);
            break;
        }
    }

    let app = app::App::new(initial_path);
    let title = app.window_title();

    // 默认最大化。注意不要再设置 with_inner_size：eframe 会在窗口创建后
    // 按该尺寸再次请求调整大小，在 Windows 上会把已最大化的窗口还原。
    let mut viewport = egui::ViewportBuilder::default()
        .with_min_inner_size([640.0, 420.0])
        .with_maximized(true)
        .with_title(&title);

    // 窗口与任务栏图标：优先使用嵌入的「瞳框」标识；PNG 损坏时保持默认图标。
    if let Ok(icon) = eframe::icon_data::from_png_bytes(APP_ICON_PNG) {
        viewport = viewport.with_icon(icon);
    }

    let native_options = eframe::NativeOptions {
        viewport,
        // WGPU 不复用 OpenGL 的窗口表面状态，规避 Windows 全屏切换后
        // 部分显卡驱动在鼠标触发重绘时出现的横向黑斑。
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };

    let cc = eframe::run_native(
        "SeePic",
        native_options,
        Box::new(move |cc| {
            setup_chinese_fonts(&cc.egui_ctx);
            // 应用配置中的主题、强调色与界面缩放（之后在首选项点击“应用/确定”时重新应用）
            theme::apply(&cc.egui_ctx, app.config());
            Ok(Box::new(app))
        }),
    );

    if let Err(e) = cc {
        eprintln!("运行失败: {e}");
        std::process::exit(1);
    }
}

/// 注册内置中文字体（静态子集），找不到字形时回退到 egui 默认字体
fn setup_chinese_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "chinese".to_owned(),
        egui::FontData::from_static(CN_FONT_BYTES),
    );
    fonts
        .families
        .entry(egui::FontFamily::Proportional)
        .or_default()
        .insert(0, "chinese".to_owned());
    fonts
        .families
        .entry(egui::FontFamily::Monospace)
        .or_default()
        .insert(0, "chinese".to_owned());
    ctx.set_fonts(fonts);
}
