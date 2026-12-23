# SeePic 项目开发记忆

## 项目概况

- SeePic 是使用 Rust 重写的 qimgv 风格 Windows 图片浏览器。
- 工作目录：`C:\Users\liwuh\SeePic`。
- 技术栈：Rust 2021、eframe/egui 0.29、image 0.25、zune-jpeg、serde/serde_json、kamadak-exif、trash、rfd、directories、bytemuck。
- 主要模块：
  - `src/main.rs`：程序入口、窗口图标、字体和启动参数。
  - `src/app.rs`：主界面、图片查看、图片墙、输入和面板交互。
  - `src/config.rs`：配置结构、默认值、加载保存和 sanitize。
  - `src/settings.rs`：设置窗口。
  - `src/i18n.rs`：中文、英文、德文、俄文翻译。
  - `src/gallery.rs`：目录扫描、排序、分组和图片索引。
  - `src/loader.rs` / `src/decode.rs`：后台解码、缩放、EXIF 方向处理和纹理生成。
  - `src/thumbs.rs`：缩略图后台生成和 LRU 缓存。
  - `src/sidebar.rs`：Windows 资源管理器风格目录树。
  - `src/theme.rs`：主题和调色板。
  - `src/shortcuts.rs`：快捷键配置和冲突处理。

## 构建和发行

- 开发检查：`cargo check`
- 测试：`cargo test --offline`
- 发行编译：`cargo build --release`
- 发行程序：`target\release\seepic.exe`
- Windows 图标由 `build.rs` 和 `assets/seepic.rc` 嵌入；资源依赖 `windres` 或 Windows SDK 的 `rc.exe`。
- 发行编译前如果 exe 被占用，需要先关闭正在运行的 `seepic.exe` 进程，再重新构建。
- 用户要求“编译发行”时，除了执行 `cargo build --release`，还要把生成的 `target\release\seepic.exe` 替换到固定路径 `C:\tool\seepic.exe`。
- 不需要搜索或替换其他发行目录中的同名 exe；不要只报告 `target\release\seepic.exe`。

## 交互和配置约定

- 默认视图是图片墙 `View::Wall`；命令行直接传入图片时打开单图。
- 图片墙使用 `wall_cell` 控制缩略图尺寸，Ctrl+滚轮调整尺寸。
- `wall_scroll_factor` 控制图片墙普通滚轮滚动幅度，范围 0.25–4.0，默认 1.0；应乘在 egui 已计算的 `smooth_scroll_delta` 上，不能用 `raw_scroll_delta` 覆盖，否则触控板和高精度鼠标会出现跳动。
- 设置页修改配置时编辑 `SettingsUi::draft`，点击“应用”或“确定”后才提交到 `App`；新配置字段必须加入 `Config::default` 和 `Config::sanitize`。
- 新设置项需要同时加入 `src/settings.rs` 和 `src/i18n.rs` 的所有语言匹配项。
- 普通滚轮在单图视图用于翻图或缩放，图片墙中用于滚动；处理后注意清理输入事件，避免重复传递。
- 图片墙点击只选中，双击打开单图；Esc 从单图返回图片墙并保留选中项。

## 性能和图像处理

- JPEG 使用 zune-jpeg 的 reduced-IDCT 选择合适解码档位；显示上限当前为 8192 边。
- 非 JPEG 大图使用 CatmullRom 缩小。
- 主图和缩略图纹理使用线性过滤和 mipmap；调整采样设置后需要清理纹理缓存。
- 缩略图尺寸为 256px，缓存默认上限 240 张；后台任务完成后通过 `request_repaint` 刷新。
- 不要在每帧复制完整图片文件列表；优先使用引用和可视区请求。
- 中文字体使用 `assets/ui_font_gb.ttf` 的静态子集字体，避免运行时加载完整微软雅黑造成较大内存开销。

## 目录树注意事项

- Windows 根节点只显示本地盘；网络盘只有当前目录位于其中时才动态补入。
- 目录树必须按正常父子顺序单遍渲染，不能把所有根节点和子树分两遍绘制，否则会造成父子错位。
- 初始化根节点时要先确保所有本地盘符已检测，再执行当前目录 reveal，避免只出现 C 盘。
- 三角展开图标用矢量图形绘制，不依赖嵌入字体中的 ▾/▸ 字形。

## 变更和验证

- 修改 Rust 代码后至少执行 `cargo check`；用户明确要求编译发行时执行 `cargo build --release`。
- 用户没有明确要求测试时，不额外添加或运行测试；但构建错误必须修复或明确报告。
- `.workbuddy/` 和 `.openidea/` 是本地工作数据，已被 `.gitignore` 忽略。
- `target/` 是构建输出，不纳入版本控制。
- 详细历史工作日志位于 `.workbuddy/memory/`，本文件是后续开发和发行操作的优先记忆入口。
