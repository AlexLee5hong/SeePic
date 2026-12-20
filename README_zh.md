# SeePic

用 Rust 编写的轻量图片浏览器，功能设计参考 [qimgv](https://github.com/easymodo/qimgv)。打开文件夹默认显示图片墙，点击某张图片后切换到单图视图。

**语言：** [English](README.md) · 中文

当前版本：**0.4.0**。

## 功能特性

- **双视图** —— 自适应的图片墙（默认）与单图视图。`Enter` 在两者间切换，`Esc` 返回图片墙。
- **Windows 资源管理器风格的左侧目录树**（`[` 显示/隐藏）：盘符根节点常驻、展开/收起箭头、层级引导线，当前目录高亮并自动定位，顶部含「快速访问」。子目录按需加载。
- **快速解码** —— JPEG 使用 zune-jpeg 的缩放解码（reduced IDCT），6000×4000 的照片只按实际显示尺寸解码；缩略图使用 LRU 缓存。
- **EXIF 信息面板**（`I`），状态栏显示图片原始分辨率。
- **快速复制 / 移动**（`C` / `M`）到 9 个可配置目标目录，按 `1`–`9` 选择。
- **图片编辑** —— 旋转、裁剪、缩放、保存 / 另存为。
- **幻灯片**（`0`）与随机播放（`Ctrl+0`）。
- **文件操作** —— 删除到回收站或永久删除、打开文件或所在目录、返回上级目录。
- **暗色界面**，静态嵌入 GB2312 中文字体子集，运行时不依赖系统字体。

## 支持的格式

`jpg`、`jpeg`、`jpe`、`jfif`、`png`、`apng`、`gif`、`bmp`、`dib`、`webp`、`tif`、`tiff`、`ico`、`hdr`、`avif`、`qoi`、`tga`、`pnm`、`pbm`、`pgm`、`ppm`、`exr`、`ff`。扩展名匹配不区分大小写。

## 构建与运行

需要带 Cargo 的 Rust 工具链（edition 2021）。

```bash
cargo build --release
cargo test

# Windows
target\release\seepic.exe "C:\path\to\photos"

# macOS / Linux
./target/release/seepic ~/Pictures
```

第一个非选项参数作为要打开的路径：

- 传**文件** → 直接进入单图视图；
- 传**目录** → 进入该目录的图片墙；
- **不带参数** → 显示当前工作目录的图片墙。

## 快捷键

在程序内按 `H` 可打开内置帮助面板。

### 导航与视图

| 按键 | 功能 |
| --- | --- |
| `←` / `→` | 上一张 / 下一张（也可用滚轮） |
| `Home` / `End` | 第一张 / 最后一张 |
| `Enter` | 图片墙 ↔ 单图视图切换 |
| `Esc` | 返回图片墙 / 关闭面板 / 退出裁剪或全屏 |
| `Backspace` | 返回上级目录 |
| `[` | 显示 / 隐藏左侧目录树 |
| 点击缩略图 | 打开该图片 |

### 显示

| 按键 | 功能 |
| --- | --- |
| `Space` | 循环切换适配模式 |
| `1` / `2` / `3` | 适应窗口 / 适应宽度 / 实际大小 |
| `Ctrl` + 滚轮 | 缩放 |
| 右键拖动 | 平移图片 |
| `F` / `F11` / 双击 | 切换全屏 |
| `Ctrl` + 滚轮（图片墙） | 调整缩略图大小（90–320 px） |

### 播放

| 按键 | 功能 |
| --- | --- |
| `0` | 开关幻灯片（间隔可配置） |
| `Ctrl` + `0` | 开关随机播放 |

### 编辑（仅单图视图）

图片墙视图下编辑操作无效。

| 按键 | 功能 |
| --- | --- |
| `Ctrl` + `L` / `Ctrl` + `R` | 向左 / 向右旋转（写回文件） |
| `X` | 裁剪 —— 框选后松开鼠标 |
| `R` | 缩放到指定尺寸 |
| `Ctrl` + `S` / `Ctrl` + `Shift` + `S` | 保存 / 另存为 |

### 文件与面板

| 按键 | 功能 |
| --- | --- |
| `C` / `M` | 快速复制 / 移动面板，再按 `1`–`9` 选择目标 |
| `Delete` | 移到回收站 |
| `Shift` + `Delete` | 永久删除 |
| `Ctrl` + `O` | 打开文件 |
| `Ctrl` + `D` | 打开所在目录 |
| `I` / `H` / `P` | EXIF / 帮助 / 设置面板 |

## 配置

设置以 JSON 保存在各平台配置目录，例如 Windows 为 `%APPDATA%\SeePic\config.json`，Linux 为 `~/.config/SeePic/config.json`。按 `P` 可在程序内编辑。

```json
{
  "destinations": ["C:\\WorkBuddy工作目录", "~", "~/Desktop", "~/Downloads", "", "", "", "", ""],
  "slideshow_secs": 3.0,
  "panel_height": 120.0,
  "show_panel": false
}
```

- `destinations` —— 快速复制 / 移动的 9 个目标目录；`~` 和 `~/...` 会展开为用户主目录。
- `slideshow_secs` —— 幻灯片间隔，单位秒（0.5–60）。
- `panel_height` —— 缩略图面板高度，单位像素（60–300）。
- `show_panel` —— 启动时是否显示缩略图面板。

缩略图面板也可以在设置窗口里勾选显示。

## 项目结构

```text
src/main.rs      入口、命令行参数、暗色主题、嵌入字体
src/app.rs       主界面、输入处理、编辑、各类面板
src/gallery.rs   目录扫描、自然排序、随机播放顺序
src/loader.rs    后台解码线程
src/decode.rs    缩放解码 JPEG、EXIF 方向处理
src/thumbs.rs    缩略图生成与 LRU 缓存
src/sidebar.rs   目录树
src/config.rs    JSON 配置持久化
assets/          嵌入的中文字体子集
test_images/     6 张测试用 PNG 图片
```

## 性能

0.4.0 版本内存占用大约减半：

| 场景 | 优化前 | v0.4.0 |
| --- | --- | --- |
| 小图目录 | 约 158 MB WS / 199 MB 私有 | 约 98 MB WS / 142 MB 私有 |
| 单张 6400×4000 JPEG | 约 294 MB WS / 327 MB 私有 | 约 123 MB WS / 158 MB 私有 |
| Release 可执行文件 | 9.2 MB | 约 8.0 MB |

主要手段：缩放解码 JPEG、直接在 RGBA 字节上处理 EXIF 方向、`Vec<u8>` 到 `Color32` 的零拷贝转换、240 条缓存的缩略图 LRU、静态嵌入字体、启动时一次性设置视觉样式。在 AMD 平台上约 44 MB 私有内存是 OpenGL 驱动开销，属于 egui + glow 后端的实际下限。

## 测试

```bash
cargo test
```

共 7 个单元测试，覆盖扩展名扫描、自然排序、缩放档位选择、缩放后尺寸、alpha 处理、缩略图尺寸和 EXIF 方向。

## 许可证

MIT
