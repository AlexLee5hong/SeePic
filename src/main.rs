mod app;
mod config;
mod decode;
mod gallery;
mod loader;
mod sidebar;
mod thumbs;

use eframe::egui;

/// 静态嵌入的中文界面字体（GB2312 常用字子集，由微软雅黑子集化而来，1.8MB）。
/// 使用 `FontData::from_static` 借用静态数据，避免运行时读盘 + 多份拷贝。
const CN_FONT_BYTES: &[u8] = include_bytes!("../assets/ui_font_gb.ttf");

fn main() {
    // 命令行参数：第一个非开关参数视为要打开的图片/目录路径
    let mut initial_path: Option<String> = None;
    for arg in std::env::args().skip(1) {
        if !arg.starts_with('-') {
            initial_path = Some(arg);
            break;
        }
    }

    let mut app = app::App::new(initial_path);

    let viewport = egui::ViewportBuilder::default()
        .with_inner_size([1200.0, 760.0])
        .with_min_inner_size([640.0, 420.0])
        .with_title("SeePic - 图片浏览器");

    let native_options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    let cc = eframe::run_native(
        "SeePic",
        native_options,
        Box::new(move |cc| {
            setup_chinese_fonts(&cc.egui_ctx);
            // 暗色主题只需在启动时设置一次，避免每帧重建 Style
            cc.egui_ctx.set_visuals(egui::Visuals::dark());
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
