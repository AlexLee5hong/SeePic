# SeePic

A fast, lightweight image viewer written in Rust, inspired by [qimgv](https://github.com/easymodo/qimgv). It opens a folder as a thumbnail wall and switches to a fullscreen single-image view when you double-click a photo.

**Language:** English · [中文](README_zh.md)

Current version: **0.4.0**.

## Features

- **qimgv-style Preferences** (`P`) — six tabs (General, Appearance, Scaling & zoom, Controls, Advanced, About) with a draft-based **OK / Apply / Cancel** footer. Every option is persisted; old `config.json` files keep working and missing fields fall back to defaults.
- **Multi-language UI** — 简体中文, English, Deutsch, Русский. Follow the system language or pin one in Preferences; the whole interface (panels, help, sidebar, preferences, status messages) updates immediately on Apply, with English as fallback.
- **Two views** — a responsive thumbnail wall (default) and a single-image view. `Enter` toggles between them, `Esc` returns to the wall.
- **Windows Explorer-style directory tree** in the left sidebar (`[`): fixed drive roots, expand/collapse arrows, hierarchy guide lines, current folder highlighted and auto-revealed, plus Quick Access shortcuts (folders can be added with `+` and removed with `×`). Subfolders are loaded lazily; drag a file or folder onto a sidebar folder to move it.
- **Folder navigation & sorting** — choose what happens at the first/last image (stop, loop in the current folder, or jump to the next/previous folder that contains images). A **Sort** menu in the top-right corner sorts by name, date modified, type, size, date created, extension, attributes, dimensions, or duration, with ascending/descending order, nine grouping modes, and folders before/after files; subfolders appear as cards on the thumbnail wall.
- **Fast decoding** — JPEGs are decoded at reduced resolution with zune-jpeg's scaled IDCT, so a 6000×4000 photo is only decoded at the size you actually see.
- **Smart thumbnails (qimgv-style)** — a background worker pool generates thumbnails in parallel with visible items first, scroll-direction aware ordering and delayed off-screen preloading; thumbnails are saved to a disk cache (PNG with source mtime/size validation) so reopening a folder loads them directly instead of regenerating, and the in-memory texture cache is LRU-bounded.
- **Scaling & zoom quality** — nearest-neighbor / bilinear / bicubic / Lanczos3 resampling, smooth upscaling, mipmaps for smooth downscaling, and relative or absolute zoom steps.
- **Thumbnail wall** — crop thumbnails to fill; adjustable wall thumbnail size (90–320 px); configurable thumbnail texture cache (32–1024 entries).
- **Drag & drop** — the wall supports Windows Explorer-style multi-selection (`Ctrl`+click to toggle, `Shift`+click for a range, `Ctrl+A` to select all, drag on empty space to marquee-select, click empty space to clear); drag one or many selected images/subfolders onto a folder card or a sidebar folder (also works with the current image in single-image view) to move them inside the app, with a count badge, floating preview, and target highlighting; drag the selection out of the window into Explorer or any other Windows app (copy, move, or link); drop files or folders from Explorer onto the window to open them. Moving never overwrites existing items, works across drives (copy then delete), and can be cancelled with `Esc`.
- **Appearance** — dark or light theme, custom accent color, 80–150% interface scale, and a checkerboard background behind transparent images.
- **EXIF panel** (`I`) and original resolution in the status bar.
- **Quick copy / move** (`C` / `M`) into any of nine configurable destination folders (with a folder picker in Preferences), selected with `1`–`9`.
- **Editing** — rotate, crop, resize, save and save as; JPEG save quality is configurable (1–100).
- **Slideshow** (`0`, optional looping, configurable interval) and shuffle (`Ctrl+0`).
- **File actions** — delete to the Recycle Bin or permanently (each can require confirmation), open file / containing folder, go to parent directory.
- **Rebindable shortcuts** — 15 navigation, view, playback, panel, sidebar, and quick copy/move actions can be remapped under Controls with live key capture and conflict / reserved-key checks.
- **Window & overlay tweaks** — image info in the native window title, semi-transparent fullscreen info bar, and a toggleable top status bar.
- **Self-contained UI** — dark/light custom-drawn chrome with a statically embedded GB2312 Chinese font subset that also covers the Cyrillic and Latin-Extended glyphs used by the bundled translations; no system font dependency at runtime.
- **Iris Frame app icon** — the selected ink-and-amber eye badge (`01 瞳框`) is embedded in `seepic.exe` as a multi-size Windows icon (16–256 px) and set as the runtime window / taskbar icon.

## Supported formats

`jpg`, `jpeg`, `jpe`, `jfif`, `png`, `apng`, `gif`, `bmp`, `dib`, `webp`, `tif`, `tiff`, `ico`, `hdr`. Extension matching is case-insensitive.

Camera RAW formats (decoded with LibRaw) are also supported: `cr2`, `cr3`, `crw` (Canon), `nef`, `nrw` (Nikon), `arw`, `srf`, `sr2` (Sony), `raf` (Fujifilm), `orf` (Olympus / OM System), `rw2` (Panasonic), `pef` (Pentax), `srw` (Samsung), `rwl` (Leica), `dng` (Adobe / Ricoh / Leica etc.), `3fr`, `fff` (Hasselblad), `iiq` (Phase One), `x3f` (Sigma), `mrw` (Minolta), `erf` (Epson), `mef` (Mamiya), `mos` (Leaf), `dcr`, `kdc`, `k25` (Kodak). Thumbnails use the camera's embedded JPEG preview for fast wall browsing. In single-image view, the RAW page of Preferences lets you choose the FastStone-style viewing mode: **Embedded preview** (default, fastest — decodes the camera JPEG preview and falls back to half-size when the preview is tiny or missing), **Half size** (fast binned decode), or **Full size** (full demosaic), with camera/auto white balance, high-quality color (slower) and brightness options. RAW files are read-only for in-place rotate/crop/resize/save, and can be exported to PNG/JPEG/WebP via **Save As**.

## Build and run

Requires a Rust toolchain with Cargo (edition 2021).

On Windows the executable icon is embedded during the build by `build.rs`: `windres` (MSYS2/MinGW, for `windows-gnu`) or `rc.exe` (Windows SDK, for `windows-msvc`) must be available on `PATH`, or pointed to by `WINDRES` / `RC`. `build.rs` also compiles the bundled LibRaw C++ library (in `third_party/libraw`) via `cc`, so a C++ compiler (`g++` on `windows-gnu`, `cl.exe` on `windows-msvc`) is required. LibRaw is dual-licensed under LGPL-2.1 or CDDL-1.0 (see `third_party/libraw/LICENSE.LGPL` and `LICENSE.CDDL`).

```bash
cargo build --release
cargo test

# Windows
target\release\seepic.exe "C:\path\to\photos"

# macOS / Linux
./target/release/seepic ~/Pictures
```

The first non-option argument is the path to open:

- a **file** starts in single-image view;
- a **directory** starts on the thumbnail wall;
- with **no argument**, the wall shows the current working directory.

## Keyboard shortcuts

Press `P` to open **Preferences**; `H` opens the built-in help panel, which always shows the currently active bindings.

The defaults below can be remapped in **Preferences → Controls** (next/previous/first/last image, toggle wall/single view, toggle fullscreen, cycle fit modes, slideshow, shuffle, EXIF, help, preferences, sidebar, quick copy/move). Fixed keys cannot be assigned to those actions: `Esc`, `Tab`, `Backspace`, `Delete`, `F11`, plain `X` / `R`, plain `1`–`9`, `Ctrl+A`, `Ctrl+O` / `D` / `L` / `R` / `S`, and `Ctrl+Shift+S`.

### Navigation and views

| Default key | Action |
| --- | --- |
| `←` / `→` | Previous / next image (mouse wheel works too by default) |
| `Home` / `End` | First / last image |
| `Enter` | Toggle thumbnail wall ↔ single image |
| `Esc` | Return to wall / close panel / exit crop or fullscreen |
| `Backspace` | Go to parent directory |
| `[` | Show / hide the directory tree |
| Click a thumbnail / folder | Select it (images also become the current image); double-click to open a folder or enter fullscreen single view |
| `Ctrl` + click | Add / remove one item from the selection |
| `Shift` + click | Select a contiguous range from the last clicked item (`Ctrl+Shift` adds to the current selection) |
| `Ctrl` + `A` | Select all images and subfolders in the current folder |
| Drag on empty space | Marquee-select (`Ctrl` adds to the existing selection); click empty space to clear the selection |
| Drag thumbnails / folders | Drop onto a folder card or sidebar folder to move them (all selected items move together; single-image view supports dragging the current image too); drag out of the window to Explorer or another app; drop files or folders onto the window to open |

### Display

| Default key | Action |
| --- | --- |
| `Space` | Cycle through fit modes |
| `1` / `2` / `3` | Fit to window / fit to width / actual size |
| `Ctrl` + wheel | Zoom in / out (swap with plain wheel in Preferences → Controls) |
| Right-drag (or left-drag in fullscreen) | Pan the image |
| `F` / `F11` / double-click | Toggle fullscreen |
| `Ctrl` + wheel (wall) | Resize wall thumbnails (90–320 px) |

### Playback

| Default key | Action |
| --- | --- |
| `0` | Toggle slideshow (interval and looping are configurable) |
| `Ctrl` + `0` | Toggle shuffle order |

### Editing (single-image view only)

Editing keys are ignored on the thumbnail wall.

| Key | Action |
| --- | --- |
| `Ctrl` + `L` / `Ctrl` + `R` | Rotate left / right (writes the file) |
| `X` | Crop — drag a rectangle, then release |
| `R` | Resize to explicit dimensions |
| `Ctrl` + `S` / `Ctrl` + `Shift` + `S` | Save / Save as |

### Files and panels

| Default key | Action |
| --- | --- |
| `C` / `M` | Quick copy / quick move panel; then press `1`–`9` |
| `Delete` | Move to Recycle Bin (optional confirmation) |
| `Shift` + `Delete` | Delete permanently (optional confirmation) |
| `Ctrl` + `O` | Open a file |
| `Ctrl` + `D` | Open the containing folder |
| `I` / `H` / `P` | EXIF / help / Preferences window |

## Preferences

`P` opens a qimgv-style Preferences window. Changes edit a draft copy of the configuration: **OK** applies and closes, **Apply** applies immediately and keeps the window open (so you can preview a language, theme, or scale change), and **Cancel** / `Esc` / the title-bar close button discards the draft.

| Tab | Settings |
| --- | --- |
| **General** | Interface language, behavior at folder ends, sorting mode, slideshow loop/interval, crop thumbnails, wall cell size, window title info, fullscreen info bar, status bar, nine quick copy/move folders |
| **Appearance** | Dark/light theme, accent color, checkerboard for transparent images, interface scale (80–150%) |
| **Scaling & zoom** | Scaling filter, smooth upscaling, mipmaps, zoom step, relative vs. absolute zoom |
| **Controls** | Mouse wheel behavior, rebindable shortcut table with key capture, conflict messages, reset shortcuts |
| **Advanced** | JPEG save quality (1–100), confirmation before moving to Recycle Bin / permanent delete, thumbnail memory cache capacity, disk cache toggle, worker thread count, reset all settings |
| **About** | Version, license, project link |

## Configuration

Settings are stored as JSON in the platform config directory — for example `%APPDATA%\SeePic\config\config.json` on Windows or `~/.config/SeePic/config.json` on Linux. Press `P` to edit them in the app.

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

- `destinations` — nine folders for quick copy/move. `~` and `~/...` (or `~\...`) expand to the home directory.
- `slideshow_secs` — slide interval in seconds (0.5–3600).
- `language` — `""` follows the system language, or `zh-CN`, `en-US`, `de-DE`, `ru-RU`; unknown codes fall back to the system language.
- `nav_mode` — `stop`, `loop`, or `next_folder` at the first/last image.
- `sort_mode` — sort field and direction: `name_asc`, `name_desc`, `newest`, `oldest`, `largest`, `smallest`, plus `type_asc` / `type_desc`, `created_asc` / `created_desc`, `extension_asc` / `extension_desc`, `attributes_asc` / `attributes_desc`, `dimensions_asc` / `dimensions_desc`, `duration_asc` / `duration_desc`.
- `group_by` — wall grouping: `none` or `name`, `modified`, `type`, `size`, `created`, `extension`, `attributes`, `dimensions`, `duration`.
- `folder_order` — subfolder placement: `first` (before files) or `last` (after files).
- `slideshow_loop`, `crop_thumbnails`, `wall_cell` (90–320), `window_title_info`, `fullscreen_info_bar`, `show_status_bar` — general UI behavior.
- `theme` (`dark` / `light`), `accent_color` (RGB), `checkerboard`, `ui_scale` (0.8–1.5).
- `scale_filter` (`nearest` / `bilinear` / `bicubic` / `lanczos3`), `smooth_upscaling`, `mipmaps`, `zoom_step` (0.05–1.0), `zoom_absolute`.
- `wheel_zooms` — `false`: wheel navigates, `Ctrl`+wheel zooms; `true`: wheel zooms, `Ctrl`+wheel navigates.
- `shortcuts` — optional overrides keyed by stable action id, e.g. `{"next_image": "N", "toggle_sidebar": "Ctrl+B"}`. Unlisted actions use their defaults; invalid, reserved, or conflicting overrides are discarded on load.
- `jpeg_quality` (1–100), `confirm_trash`, `confirm_delete`, `thumb_cache_size` (32–1024), `thumb_disk_cache` (save thumbnails to the disk cache), `thumb_threads` (1–16 background workers).

The thumbnail disk cache lives in the platform cache directory, e.g. `%LOCALAPPDATA%\SeePic\cache\thumbnails` on Windows or `~/.cache/seepic/thumbnails` on Linux. Cache entries are keyed by source path and thumbnail size bucket; the source modification time and file size are embedded in each PNG so edited images are regenerated automatically. The folder can be deleted at any time.

Older config files written by previous versions are read as-is: missing fields get their defaults, and out-of-range values are clamped.

## Project layout

```text
src/main.rs       Entry point, CLI argument, embedded font, runtime window icon
build.rs          LibRaw (cc) build, Windows .ico resource embedding (windres / rc.exe)
src/app.rs        Main UI, input handling, editing, panels, Preferences integration
src/settings.rs   qimgv-style Preferences window (tabs, draft editing, shortcut capture)
src/i18n.rs       Interface translations (zh-CN / en-US / de-DE / ru-RU) and system language detection
src/shortcuts.rs  Rebindable shortcuts: parsing, display, matching, conflict checks
src/theme.rs      Dark/light palettes, accent color and interface scale
src/gallery.rs    Directory scan, sorting, sibling-folder navigation, shuffle order
src/loader.rs     Background decoding thread and texture sampling options
src/decode.rs     Scaled JPEG decode, EXIF orientation, scaling filters, RAW entry dispatch
src/raw.rs        Camera RAW decoding via LibRaw C ABI: demosaic, embedded-preview thumbnails, probing
src/thumbs.rs     Thumbnail worker pool, scheduling, disk cache and LRU texture cache
third_party/libraw/  Bundled LibRaw 0.22.x sources and C ABI bridge (seepic_shim.cpp)
src/sidebar.rs    Localized directory tree
src/file_ops.rs   In-app file/folder move, conflict checks and cross-drive fallback
src/config.rs     JSON config persistence, defaults, clamping and migration
assets/           Embedded font subset and Iris Frame icon (seepic.ico / .png / .svg / .rc)
test_images/      Six sample PNG images
```

## Performance

Version 0.4.0 roughly halved memory use:

| Scenario | Before | v0.4.0 |
| --- | --- | --- |
| Small folder | ~158 MB WS / ~199 MB private | ~98 MB WS / ~142 MB private |
| Single 6400×4000 JPEG | ~294 MB WS / ~327 MB private | ~123 MB WS / ~158 MB private |
| Release binary | 9.2 MB | ~8.0 MB |

The gains come from scaled JPEG decoding, EXIF orientation applied directly to RGBA bytes, zero-copy byte-to-`Color32` conversion, a 240-entry thumbnail LRU, static font embedding, and one-time visual setup. (The memory figures above were measured on the earlier egui + glow backend; the app now uses the WGPU renderer exclusively.)

## Tests

```bash
cargo test
```

Fifty-seven unit tests cover extension scanning, sorting by name/time/size/type/extension/dimensions/duration, grouping, folder ordering, sibling-folder lookup, decode scale selection and dimensions, alpha handling, EXIF orientation, sidebar roots, config defaults/migration/clamping, language detection/placeholders, file/folder moves, batch moves and conflict handling, and shortcut parsing/validation/conflict cleanup.

## License

MIT
