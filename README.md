# SeePic

A fast, lightweight image viewer written in Rust, inspired by [qimgv](https://github.com/easymodo/qimgv). It opens a folder as a thumbnail wall and switches to a single-image view when you pick a photo.

**Language:** English · [中文](README_zh.md)

Current version: **0.4.0**.

## Features

- **Two views** — a responsive thumbnail wall (default) and a single-image view. `Enter` toggles between them, `Esc` returns to the wall.
- **Windows Explorer-style directory tree** in the left sidebar (`[`): fixed drive roots, expand/collapse arrows, hierarchy guide lines, current folder highlighted and auto-revealed, plus Quick Access shortcuts. Subfolders are loaded lazily.
- **Fast decoding** — JPEGs are decoded at reduced resolution with zune-jpeg's scaled IDCT, so a 6000×4000 photo is only decoded at the size you actually see. Thumbnails are LRU-cached.
- **EXIF panel** (`I`) and original resolution in the status bar.
- **Quick copy / move** (`C` / `M`) into any of nine configurable destination folders, selected with `1`–`9`.
- **Editing** — rotate, crop, resize, save and save as.
- **Slideshow** (`0`) and shuffle (`Ctrl+0`).
- **File actions** — delete to the Recycle Bin or permanently, open file / containing folder, go to parent directory.
- **Dark UI** with a statically embedded GB2312 Chinese font subset; no system font dependency at runtime.

## Supported formats

`jpg`, `jpeg`, `jpe`, `jfif`, `png`, `apng`, `gif`, `bmp`, `dib`, `webp`, `tif`, `tiff`, `ico`, `hdr`, `avif`, `qoi`, `tga`, `pnm`, `pbm`, `pgm`, `ppm`, `exr`, `ff`. Extension matching is case-insensitive.

## Build and run

Requires a Rust toolchain with Cargo (edition 2021).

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

Press `H` inside the app to open the built-in help panel.

### Navigation and views

| Key | Action |
| --- | --- |
| `←` / `→` | Previous / next image (mouse wheel works too) |
| `Home` / `End` | First / last image |
| `Enter` | Toggle thumbnail wall ↔ single image |
| `Esc` | Return to wall / close panel / exit crop or fullscreen |
| `Backspace` | Go to parent directory |
| `[` | Show / hide the directory tree |
| Click a thumbnail | Open that image |

### Display

| Key | Action |
| --- | --- |
| `Space` | Cycle through fit modes |
| `1` / `2` / `3` | Fit to window / fit to width / actual size |
| `Ctrl` + wheel | Zoom in / out |
| Right-drag | Pan the image |
| `F` / `F11` / double-click | Toggle fullscreen |
| `Ctrl` + wheel (wall) | Resize wall thumbnails (90–320 px) |

### Playback

| Key | Action |
| --- | --- |
| `0` | Toggle slideshow (interval configurable) |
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

| Key | Action |
| --- | --- |
| `C` / `M` | Quick copy / quick move panel; then press `1`–`9` |
| `Delete` | Move to Recycle Bin |
| `Shift` + `Delete` | Delete permanently |
| `Ctrl` + `O` | Open a file |
| `Ctrl` + `D` | Open the containing folder |
| `I` / `H` / `P` | EXIF / help / settings panel |

## Configuration

Settings are stored as JSON in the platform config directory — for example `%APPDATA%\SeePic\config.json` on Windows or `~/.config/SeePic/config.json` on Linux. Press `P` to edit them in the app.

```json
{
  "destinations": ["C:\\WorkBuddy工作目录", "~", "~/Desktop", "~/Downloads", "", "", "", "", ""],
  "slideshow_secs": 3.0,
  "panel_height": 120.0,
  "show_panel": false
}
```

- `destinations` — nine folders for quick copy/move. `~` and `~/...` expand to the home directory.
- `slideshow_secs` — slide interval in seconds (0.5–60).
- `panel_height` — thumbnail strip height in pixels (60–300).
- `show_panel` — show the thumbnail strip at startup.

The thumbnail strip can also be toggled from the settings window.

## Project layout

```text
src/main.rs      Entry point, CLI argument, dark theme, embedded font
src/app.rs       Main UI, input handling, editing, panels
src/gallery.rs   Directory scan, natural sort, shuffle order
src/loader.rs    Background decoding thread
src/decode.rs    Scaled JPEG decode and EXIF orientation
src/thumbs.rs    Thumbnail generation and LRU cache
src/sidebar.rs   Directory tree
src/config.rs    JSON config persistence
assets/          Embedded Chinese font subset
test_images/     Six sample PNG images
```

## Performance

Version 0.4.0 roughly halved memory use:

| Scenario | Before | v0.4.0 |
| --- | --- | --- |
| Small folder | ~158 MB WS / ~199 MB private | ~98 MB WS / ~142 MB private |
| Single 6400×4000 JPEG | ~294 MB WS / ~327 MB private | ~123 MB WS / ~158 MB private |
| Release binary | 9.2 MB | ~8.0 MB |

The gains come from scaled JPEG decoding, EXIF orientation applied directly to RGBA bytes, zero-copy byte-to-`Color32` conversion, a 240-entry thumbnail LRU, static font embedding, and one-time visual setup. On AMD systems roughly 44 MB of private memory is OpenGL driver overhead — effectively the floor for the egui + glow backend.

## Tests

```bash
cargo test
```

Seven unit tests cover extension scanning, natural sorting, decode scale selection, scaled dimensions, alpha handling, thumbnail sizing and EXIF orientation.

## License

MIT
