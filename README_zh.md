# SeePic

用 Rust 编写的轻量图片浏览器，功能设计参考 [qimgv](https://github.com/easymodo/qimgv)。打开文件夹默认显示图片墙，双击图片进入全屏单图视图。

**语言：** [English](README.md) · 中文

当前版本：**0.4.0**。

## 功能特性

- **qimgv 风格的首选项窗口**（`P`）—— 6 个标签页（常规、外观、缩放、控制、高级、关于），底部为 **确定 / 应用 / 取消**。所有选项都会持久化保存；旧版 `config.json` 保持兼容，缺失字段自动使用默认值。
- **多语言界面** —— 简体中文、English、Deutsch、Русский。可跟随系统语言或手动指定；面板、帮助、侧边栏、首选项、状态消息等全部界面文案在点击「应用」后立即切换，无法识别的语言回退到英语。
- **双视图** —— 自适应的图片墙（默认）与单图视图。`Enter` 在两者间切换，`Esc` 返回图片墙。
- **Windows 资源管理器风格的左侧目录树**（`[` 显示/隐藏）：盘符根节点常驻、展开/收起箭头、层级引导线，当前目录高亮并自动定位，顶部含「快速访问」（目录可点悬停 `+` 添加、悬停 `×` 移除）。子目录按需加载；把文件/文件夹拖到侧边栏目录上即可移动。
- **文件夹导航与排序** —— 可选择到达首/尾图片时的行为（停在边界、在当前文件夹循环、跳到上一个/下一个含图片的文件夹）。右上角新增**排序**菜单：可按名称、修改日期、类型、大小、创建日期、扩展名、属性、图像尺寸、时长排序，支持递增/递减、9 种分组依据，以及子文件夹排在文件前面/后面；子文件夹以卡片形式显示在图片墙中。
- **快速解码** —— JPEG 使用 zune-jpeg 的缩放解码（reduced IDCT），6000×4000 的照片只按实际显示尺寸解码。
- **智能缩略图（qimgv 风格）** —— 后台线程池并行生成缩略图，可见项优先、按滚动方向排序、滚动停止后延迟预加载视口外区域；缩略图保存到硬盘缓存（PNG，内嵌源文件修改时间与大小用于校验），再次打开目录直接读取而无需重新生成；内存中的纹理缓存仍按 LRU 限制上限。
- **缩放质量** —— 最近邻 / 双线性 / 双三次 / Lanczos3 重采样、平滑放大、mipmap 平滑缩小，以及相对或绝对缩放步长。
- **图片墙与缩略图** —— 缩略图可裁剪填满；图片墙缩略图尺寸可调（90–320 px）；缩略图纹理缓存数量可配置（32–1024）。
- **拖拽与程序内移动** —— 图片墙支持与 Windows 资源管理器一致的多选（`Ctrl` 增减、`Shift` 连选、`Ctrl+A` 全选、空白处拖动框选、单击空白取消选择）；可同时拖拽多张图片/多个文件夹到子文件夹卡片或左侧目录树/快速访问中直接移动（单图视图也可拖动当前图片），拖动时显示数量角标与缩略预览卡片并高亮目标文件夹；拖出窗口可一次拖出全部选中项到资源管理器等 Windows 应用（复制、移动或链接）；从资源管理器拖入文件或文件夹到窗口即可打开。移动不覆盖同名项目，跨磁盘自动复制后删除源文件，按 `Esc` 可取消拖拽。
- **外观** —— 深色/浅色主题、自定义强调色、80%–150% 界面缩放，透明图片下方可绘制棋盘格。
- **EXIF 信息面板**（`I`），状态栏显示图片原始分辨率。
- **快速复制 / 移动**（`C` / `M`）到 9 个可配置目标目录（首选项中提供文件夹选择器），按 `1`–`9` 选择。
- **图片编辑** —— 旋转、裁剪、缩放、保存 / 另存为；JPEG 保存质量可配置（1–100）。
- **幻灯片**（`0`，可选循环播放、切换间隔可配置）与随机播放（`Ctrl+0`）。
- **文件操作** —— 删除到回收站或永久删除（可分别设置删除前确认）、打开文件或所在目录、返回上级目录。
- **可自定义快捷键** —— 15 个动作（导航、视图、播放、面板、目录树、快速复制/移动）可在「控制」页重新绑定，录入按键时实时检测冲突与被固定功能占用的按键。
- **窗口与浮层微调** —— 原生窗口标题显示图片信息、全屏半透明信息条、顶部状态栏可开关。
- **自包含界面** —— 深色/浅色主题均使用自绘配色，静态嵌入 GB2312 中文字体子集（同时覆盖内置翻译所需的西里尔字母与拉丁扩展字形），运行时不依赖系统字体。
- **瞳框应用图标** —— 选定的墨底琥珀「瞳框」标识（`01 IRIS FRAME`）以多尺寸 Windows 图标（16–256 px）嵌入 `seepic.exe`，并在运行时设为窗口 / 任务栏图标。

## 支持的格式

`jpg`、`jpeg`、`jpe`、`jfif`、`png`、`apng`、`gif`、`bmp`、`dib`、`webp`、`tif`、`tiff`、`ico`、`hdr`。扩展名匹配不区分大小写。

同时支持各大相机厂商的 RAW 格式（基于 LibRaw 解码）：`cr2`、`cr3`、`crw`（佳能 Canon）、`nef`、`nrw`（尼康 Nikon）、`arw`、`srf`、`sr2`（索尼 Sony）、`raf`（富士 Fujifilm，含 X-Trans）、`orf`（奥林巴斯 Olympus / OM System）、`rw2`（松下 Panasonic）、`pef`（宾得 Pentax）、`srw`（三星 Samsung）、`rwl`（徕卡 Leica）、`dng`（Adobe / 理光 / 徕卡等通用 RAW）、`3fr`、`fff`（哈苏 Hasselblad）、`iiq`（飞思 Phase One）、`x3f`（适马 Sigma）、`mrw`（美能达 Minolta）、`erf`（爱普生 Epson）、`mef`（玛米亚 Mamiya）、`mos`（利图 Leaf）、`dcr`、`kdc`、`k25`（柯达 Kodak）。图片墙缩略图直接读取相机内嵌 JPEG 预览，单图视图执行完整 RAW 去马赛克与白平衡处理。RAW 文件不支持原地旋转/裁剪/缩放/覆盖保存，可通过“另存为”导出为 PNG/JPEG/WebP。

## 构建与运行

需要带 Cargo 的 Rust 工具链（edition 2021）。

Windows 构建会由 `build.rs` 嵌入 exe 图标：`windows-gnu` 使用 `windres`（MSYS2/MinGW），`windows-msvc` 使用 `rc.exe`（Windows SDK），需在 `PATH`（或 `WINDRES` / `RC` 环境变量）中可用。同时 `build.rs` 会通过 `cc` 编译 `third_party/libraw` 中内置的 LibRaw C++ 库，因此还需 C++ 编译器（`windows-gnu` 下为 `g++`，`windows-msvc` 下为 `cl.exe`）。LibRaw 采用 LGPL-2.1 或 CDDL-1.0 双许可（见 `third_party/libraw/LICENSE.LGPL` 与 `LICENSE.CDDL`）。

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

按 `P` 打开**首选项**；按 `H` 打开内置帮助面板，帮助内容会实时显示当前生效的快捷键。

下表中的默认快捷键均可在 **首选项 → 控制** 中重新绑定（上/下一张、第一/最后一张、图片墙与单图切换、全屏、适配模式循环、幻灯片、随机播放、EXIF、帮助、首选项、目录树、快速复制/移动）。以下固定按键不可分配给这些动作：`Esc`、`Tab`、`Backspace`、`Delete`、`F11`、不带修饰键的 `X` / `R` / `1`–`9`、`Ctrl+A`、`Ctrl+O` / `D` / `L` / `R` / `S`、`Ctrl+Shift+S`。

### 导航与视图

| 默认按键 | 功能 |
| --- | --- |
| `←` / `→` | 上一张 / 下一张（默认也可用滚轮） |
| `Home` / `End` | 第一张 / 最后一张 |
| `Enter` | 图片墙 ↔ 单图视图切换 |
| `Esc` | 返回图片墙 / 关闭面板 / 退出裁剪或全屏 |
| `Backspace` | 返回上级目录 |
| `[` | 显示 / 隐藏左侧目录树 |
| 单击缩略图 / 文件夹 | 选中该项（图片同时设为当前图片）；双击打开文件夹或进入全屏单图 |
| `Ctrl` + 单击 | 增加 / 移除单个选择项 |
| `Shift` + 单击 | 从上次点击项连续选择（`Ctrl+Shift` 在当前选区上追加） |
| `Ctrl` + `A` | 全选当前目录的图片与子文件夹 |
| 在空白处拖动 | 框选（按住 `Ctrl` 追加到原选区）；单击空白处取消选择 |
| 拖拽缩略图 / 文件夹 | 拖到子文件夹卡片或左侧目录上即可移动（多选时一起拖动；单图视图同样支持拖动当前图片）；拖出窗口可多选一起拖到资源管理器等应用；从资源管理器拖入文件/文件夹即可打开 |

### 显示

| 默认按键 | 功能 |
| --- | --- |
| `Space` | 循环切换适配模式 |
| `1` / `2` / `3` | 适应窗口 / 适应宽度 / 实际大小 |
| `Ctrl` + 滚轮 | 缩放（可在 首选项 → 控制 中与普通滚轮互换） |
| 右键拖动（全屏时也可左键拖动） | 平移图片 |
| `F` / `F11` / 双击 | 切换全屏 |
| `Ctrl` + 滚轮（图片墙） | 调整缩略图大小（90–320 px） |

### 播放

| 默认按键 | 功能 |
| --- | --- |
| `0` | 开关幻灯片（间隔与循环可配置） |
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

| 默认按键 | 功能 |
| --- | --- |
| `C` / `M` | 快速复制 / 移动面板，再按 `1`–`9` 选择目标 |
| `Delete` | 移到回收站（可设置确认） |
| `Shift` + `Delete` | 永久删除（可设置确认） |
| `Ctrl` + `O` | 打开文件 |
| `Ctrl` + `D` | 打开所在目录 |
| `I` / `H` / `P` | EXIF / 帮助 / 首选项窗口 |

## 首选项

按 `P` 打开 qimgv 风格的首选项窗口。修改的是配置草稿：**确定** 应用并关闭，**应用** 立即生效但保持窗口打开（方便预览语言、主题或界面缩放效果），**取消** / `Esc` / 标题栏关闭按钮丢弃草稿。

| 标签页 | 设置内容 |
| --- | --- |
| **常规** | 界面语言、到达文件夹边界时的行为、排序方式、幻灯片循环与间隔、裁剪缩略图、图片墙缩略图尺寸、窗口标题图片信息、全屏信息条、状态栏、9 个快速复制/移动目标目录 |
| **外观** | 深色/浅色主题、强调色、透明图片棋盘格、界面缩放（80%–150%） |
| **缩放** | 缩放滤波器、平滑放大、平滑缩小（mipmap）、缩放步长、相对/绝对步长 |
| **控制** | 鼠标滚轮行为、可重绑定快捷键表（按键录入、冲突提示、恢复默认快捷键） |
| **高级** | JPEG 保存质量（1–100）、移到回收站/永久删除前确认、缩略图内存缓存数量、硬盘缓存开关、生成线程数、恢复全部默认设置 |
| **关于** | 版本、许可证、项目链接 |

## 配置

设置以 JSON 保存在各平台配置目录，例如 Windows 为 `%APPDATA%\SeePic\config\config.json`，Linux 为 `~/.config/SeePic/config.json`。按 `P` 可在程序内编辑。

```json
{
  "destinations": [
    "C:\\WorkBuddy工作目录", "~", "~\\Desktop", "~\\Downloads",
    "~\\Pictures", "~\\Documents", "", "", ""
  ],
  "slideshow_secs": 3.0,
  "language": "",
  "nav_mode": "loop",
  "sort_mode": "name_asc",
  "group_by": "none",
  "folder_order": "first",
  "slideshow_loop": true,
  "crop_thumbnails": false,
  "wall_cell": 180.0,
  "window_title_info": true,
  "fullscreen_info_bar": true,
  "show_status_bar": true,
  "theme": "dark",
  "accent_color": [48, 140, 198],
  "checkerboard": true,
  "ui_scale": 1.0,
  "scale_filter": "bicubic",
  "smooth_upscaling": true,
  "mipmaps": true,
  "zoom_step": 0.1,
  "zoom_absolute": false,
  "wheel_zooms": false,
  "shortcuts": {},
  "jpeg_quality": 95,
  "confirm_trash": true,
  "confirm_delete": true,
  "thumb_cache_size": 240,
  "thumb_disk_cache": true,
  "thumb_threads": 4
}
```

- `destinations` —— 快速复制 / 移动的 9 个目标目录；`~` 和 `~/...`（或 `~\...`）会展开为用户主目录。
- `slideshow_secs` —— 幻灯片间隔，单位秒（0.5–3600）。
- `language` —— `""` 跟随系统语言，也可填 `zh-CN`、`en-US`、`de-DE`、`ru-RU`；无法识别的代码回退到系统语言。
- `nav_mode` —— 到达首/尾图片时的行为：`stop`（不操作）、`loop`（当前文件夹循环）、`next_folder`（跳到相邻的含图片文件夹）。
- `sort_mode` —— 排序字段与方向：`name_asc`、`name_desc`、`newest`、`oldest`、`largest`、`smallest`，以及 `type_asc` / `type_desc`、`created_asc` / `created_desc`、`extension_asc` / `extension_desc`、`attributes_asc` / `attributes_desc`、`dimensions_asc` / `dimensions_desc`、`duration_asc` / `duration_desc`。
- `group_by` —— 图片墙分组依据：`none`（不分组）或与排序字段同名的 `name`、`modified`、`type`、`size`、`created`、`extension`、`attributes`、`dimensions`、`duration`。
- `folder_order` —— 子文件夹位置：`first`（排在文件前面）或 `last`（排在文件后面）。
- `slideshow_loop`、`crop_thumbnails`、`wall_cell`（90–320）、`window_title_info`、`fullscreen_info_bar`、`show_status_bar` —— 常规界面行为。
- `theme`（`dark` / `light`）、`accent_color`（RGB）、`checkerboard`、`ui_scale`（0.8–1.5）。
- `scale_filter`（`nearest` / `bilinear` / `bicubic` / `lanczos3`）、`smooth_upscaling`、`mipmaps`、`zoom_step`（0.05–1.0）、`zoom_absolute`。
- `wheel_zooms` —— `false`：滚轮翻图、`Ctrl`+滚轮缩放；`true`：滚轮缩放、`Ctrl`+滚轮翻图。
- `shortcuts` —— 可选的快捷键覆盖表，键为稳定动作 id，例如 `{"next_image": "N", "toggle_sidebar": "Ctrl+B"}`；未列出的动作使用默认键，无法解析、占用固定键或相互冲突的覆盖项会在加载时自动丢弃。
- `jpeg_quality`（1–100）、`confirm_trash`、`confirm_delete`、`thumb_cache_size`（32–1024）、`thumb_disk_cache`（是否将缩略图保存到硬盘缓存）、`thumb_threads`（后台生成线程数，1–16）。

缩略图硬盘缓存位于平台的缓存目录，例如 Windows 的 `%LOCALAPPDATA%\SeePic\cache\thumbnails` 或 Linux 的 `~/.cache/seepic/thumbnails`。缓存键由源文件路径与缩略图尺寸档位组成，每个 PNG 内嵌源文件的修改时间与文件大小，源图被修改后会自动重新生成。该目录可随时手动删除。

旧版本写入的配置文件可以直接读取：缺失的字段使用默认值，越界的数值会被修正到合法范围。

## 项目结构

```text
src/main.rs      入口、命令行参数、嵌入字体、运行时窗口图标
build.rs          LibRaw 编译（cc）与 Windows 图标资源嵌入（windres / rc.exe）
src/app.rs       主界面、输入处理、编辑、各类面板、首选项集成
src/settings.rs  qimgv 风格首选项窗口（标签页、草稿编辑、快捷键录入）
src/i18n.rs      多语言文案（zh-CN / en-US / de-DE / ru-RU）与系统语言检测
src/shortcuts.rs 可重绑定快捷键：解析、显示、匹配、冲突检测
src/theme.rs     深色/浅色调色板、强调色与界面缩放
src/gallery.rs   目录扫描、排序、相邻文件夹查找、随机播放顺序
src/loader.rs    后台解码线程与纹理采样选项
src/decode.rs    缩放解码 JPEG、EXIF 方向处理、缩放滤波器、RAW 入口转发
src/raw.rs       相机 RAW 解码（LibRaw C ABI 封装）：主图去马赛克、内嵌预览缩略图、尺寸探测
src/thumbs.rs    缩略图线程池、调度、硬盘缓存与 LRU 纹理缓存
third_party/libraw/  内置 LibRaw 0.21.x 源码与 C ABI 桥接层（seepic_shim.cpp）
src/sidebar.rs   多语言侧边目录树
src/file_ops.rs  程序内文件/文件夹移动、同名冲突与跨磁盘回退
src/config.rs    JSON 配置持久化、默认值、范围修正与旧配置兼容
assets/          嵌入字体子集、瞳框图标（seepic.ico / .png / .svg / .rc）
test_images/     6 张测试用 PNG 图片
```

## 性能

0.4.0 版本内存占用大约减半：

| 场景 | 优化前 | v0.4.0 |
| --- | --- | --- |
| 小图目录 | 约 158 MB WS / 199 MB 私有 | 约 98 MB WS / 142 MB 私有 |
| 单张 6400×4000 JPEG | 约 294 MB WS / 327 MB 私有 | 约 123 MB WS / 158 MB 私有 |
| Release 可执行文件 | 9.2 MB | 约 8.0 MB |

主要手段：缩放解码 JPEG、直接在 RGBA 字节上处理 EXIF 方向、`Vec<u8>` 到 `Color32` 的零拷贝转换、240 条缓存的缩略图 LRU、静态嵌入字体、启动时一次性设置视觉样式。（以上内存数据为早期 egui + glow 后端实测值；当前已统一使用 WGPU 渲染后端。）

## 测试

```bash
cargo test
```

共 57 个单元测试，覆盖扩展名扫描、按名称/时间/大小/类型/扩展名/尺寸/时长排序、分组、文件夹排序、相邻文件夹查找、缩放解码档位与尺寸、alpha 处理、EXIF 方向、侧边栏盘符根节点、配置默认值/迁移/范围修正、语言识别与占位符、文件/文件夹移动、批量移动与冲突处理，以及快捷键解析/校验/冲突清理。

## 许可证

MIT
