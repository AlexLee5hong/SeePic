// Windows 下使用 GUI 子系统，启动时不弹出控制台窗口。
#![windows_subsystem = "windows"]

mod app;
mod config;
mod decode;
mod dragdrop;
mod file_assoc;
mod file_ops;
mod gallery;
mod i18n;
mod loader;
mod raw;
mod settings;
mod shortcuts;
mod sidebar;
mod theme;
mod thumbs;
#[cfg(windows)]
mod win_cursor;

use eframe::egui;

/// 静态嵌入的中文界面字体（GB2312 常用字子集，由微软雅黑子集化而来，1.8MB）。
/// 使用 `FontData::from_static` 借用静态数据，避免运行时读盘 + 多份拷贝。
const CN_FONT_BYTES: &[u8] = include_bytes!("../assets/ui_font_gb.ttf");

/// 运行时窗口 / 任务栏图标（选中标识：01 瞳框 IRIS FRAME，256×256 RGBA）。
const APP_ICON_PNG: &[u8] = include_bytes!("../assets/seepic-256.png");

fn main() {
    install_panic_logger();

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
    // 供 wgpu surface 错误回调唤醒界面立即重绘（surface 重建后首帧若被跳过，必须立刻补画）。
    let egui_ctx_slot: std::sync::Arc<std::sync::OnceLock<egui::Context>> =
        std::sync::Arc::new(std::sync::OnceLock::new());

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

    let mut wgpu_options = eframe::egui_wgpu::WgpuConfiguration::default();
    // wgpu 默认枚举顺序是 Vulkan 优先于 DX12；Windows（尤其 AMD 核显驱动）的 Vulkan
    // 交换链在无边框全屏和尺寸重配时容易出现横向黑条/黑块。Windows 上固定走 DXGI/D3D12。
    #[cfg(target_os = "windows")]
    {
        wgpu_options.supported_backends = eframe::wgpu::Backends::DX12;
    }
    // 限制交换链排队帧数为 1，避免全屏切换后仍在展示队列里滞留的窗口态旧帧。
    wgpu_options.desired_maximum_frame_latency = Some(1);
    {
        let ctx_slot = egui_ctx_slot.clone();
        wgpu_options.on_surface_error = std::sync::Arc::new(move |err| {
            // get_current_texture 失败后 paint_and_update_textures 会直接返回、跳过本帧 queue.submit。
            // 通知延迟释放队列：不能假设上一帧的 write_texture 已提交。
            crate::loader::SURFACE_ERRORS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if err != eframe::wgpu::SurfaceError::OutOfMemory {
                eprintln!("wgpu surface error, recreating surface: {err}");
                // 立即重建交换链，并唤醒事件循环立刻补画，避免停留在未绘制的黑缓冲上。
                if let Some(ctx) = ctx_slot.get() {
                    ctx.request_repaint();
                }
                eframe::egui_wgpu::SurfaceErrorAction::RecreateSurface
            } else {
                eframe::egui_wgpu::SurfaceErrorAction::SkipFrame
            }
        });
    }

    let native_options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Wgpu,
        wgpu_options,
        ..Default::default()
    };

    let ctx_slot_for_creator = egui_ctx_slot.clone();
    let cc = eframe::run_native(
        "SeePic",
        native_options,
        Box::new(move |cc| {
            let _ = ctx_slot_for_creator.set(cc.egui_ctx.clone());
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

/// GUI 子系统下 stderr 不可见，且 release 配置了 panic = "abort"；
/// 把 panic 信息落盘到 %LOCALAPPDATA%\SeePic\seepic-panic.log，便于定位偶发崩溃原因。
fn install_panic_logger() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let dir = directories::ProjectDirs::from("", "", "SeePic")
            .map(|p| p.data_local_dir().to_path_buf())
            .or_else(|| std::env::temp_dir().into());
        if let Some(dir) = dir {
            let _ = std::fs::create_dir_all(&dir);
            let path = dir.join("seepic-panic.log");
            let needs_truncate = std::fs::metadata(&path)
                .map(|m| m.len() > 512 * 1024)
                .unwrap_or(false);
            let mut file = std::fs::OpenOptions::new();
            file.create(true).write(true);
            if needs_truncate {
                file.truncate(true);
            } else {
                file.append(true);
            }
            use std::io::Write;
            if let Ok(mut f) = file.open(&path) {
                let payload = info
                    .payload()
                    .downcast_ref::<&str>()
                    .copied()
                    .or_else(|| info.payload().downcast_ref::<String>().map(|s| s.as_str()))
                    .unwrap_or("<non-string panic>");
                let loc = info
                    .location()
                    .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
                    .unwrap_or_else(|| "unknown location".to_string());
                let ts = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                let _ = writeln!(f, "[{ts}] thread={} loc={loc}\n  {payload}", std::thread::current().name().unwrap_or("<unnamed>"));
            }
        }
        default_hook(info);
    }));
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
