// Minimal C ABI bridge between SeePic (Rust) and the vendored LibRaw C++ library.
//
// All struct-layout knowledge stays on the C++ side; Rust only sees plain
// scalars, opaque pointers and NUL-terminated strings.  Every entry point
// catches C++ exceptions so nothing unwinds across the FFI boundary.

#include "libraw/libraw.h"

#include <cstddef>
#include <cstring>

namespace {

libraw_data_t *as_raw(void *h) { return static_cast<libraw_data_t *>(h); }
libraw_processed_image_t *as_img(void *p) {
  return static_cast<libraw_processed_image_t *>(p);
}

const char *safe_str(const char *s) { return s ? s : ""; }

} // namespace

extern "C" {

// ── lifecycle ────────────────────────────────────────────────────────────

void *seepic_raw_new(void) {
  try {
    return libraw_init(0);
  } catch (...) {
    return nullptr;
  }
}

void seepic_raw_free(void *h) {
  if (!h)
    return;
  try {
    libraw_close(as_raw(h));
  } catch (...) {
  }
}

#ifdef _WIN32
int seepic_raw_open_wpath(void *h, const unsigned short *path) {
  try {
    return libraw_open_wfile(as_raw(h), reinterpret_cast<const wchar_t *>(path));
  } catch (...) {
    return -1;
  }
}
#else
int seepic_raw_open_path(void *h, const char *path) {
  try {
    return libraw_open_file(as_raw(h), path);
  } catch (...) {
    return -1;
  }
}
#endif

const char *seepic_raw_strerror(int code) {
  try {
    return safe_str(libraw_strerror(code));
  } catch (...) {
    return "";
  }
}

// ── processing ───────────────────────────────────────────────────────────

// Configure processing params for RAW display / export:
//   half_size:    1 = 2x2 binned half-resolution decode (no demosaic), 0 = full
//   high_quality: 1 = slower high-quality demosaic (Bayer DHT / X-Trans 3-pass)
//   auto_wb:      1 = automatic white balance
//   camera_wb:    1 = use camera white balance when available
//   brightness:   output brightness multiplier (1.0 = neutral)
int seepic_raw_configure(void *h, int half_size, int high_quality, int auto_wb,
                         int camera_wb, float brightness) {
  try {
    libraw_data_t *lr = as_raw(h);
    if (!lr)
      return -1;
    libraw_output_params_t &p = lr->params;
    p.use_camera_wb = camera_wb ? 1 : 0;
    p.use_auto_wb = auto_wb ? 1 : 0;
    p.output_color = 1; // sRGB
    p.output_bps = 8;
    // 默认快速档：Bayer 用 AHD（3），X-Trans 用单遍插值（2）；
    // 高质量档：Bayer 用 DHT（11），X-Trans 用三遍插值（3）。
    if (lr->idata.filters == 9)
      p.user_qual = high_quality ? 3 : 2;
    else
      p.user_qual = high_quality ? 11 : 3;
    p.user_flip = -1;   // use camera orientation
    p.half_size = half_size ? 1 : 0;
    p.no_auto_bright = 0;
    if (!(brightness >= 0.25f && brightness <= 8.0f))
      brightness = 1.0f;
    p.bright = brightness;
    p.highlight = 0;
    return 0;
  } catch (...) {
    return -1;
  }
}

// Fast half-size decode, used when a RAW has no usable embedded preview.
int seepic_raw_configure_fast(void *h) {
  return seepic_raw_configure(h, 1, 0, 0, 1, 1.0f);
}

int seepic_raw_unpack(void *h) {
  try {
    return libraw_unpack(as_raw(h));
  } catch (...) {
    return -1;
  }
}

int seepic_raw_process(void *h) {
  try {
    return libraw_dcraw_process(as_raw(h));
  } catch (...) {
    return -1;
  }
}

void *seepic_raw_make_mem_image(void *h, int *errcode) {
  try {
    return libraw_dcraw_make_mem_image(as_raw(h), errcode);
  } catch (...) {
    if (errcode)
      *errcode = -1;
    return nullptr;
  }
}

void *seepic_raw_make_mem_thumb(void *h, int *errcode) {
  try {
    return libraw_dcraw_make_mem_thumb(as_raw(h), errcode);
  } catch (...) {
    if (errcode)
      *errcode = -1;
    return nullptr;
  }
}

void seepic_raw_free_mem(void *img) {
  if (!img)
    return;
  try {
    libraw_dcraw_clear_mem(as_img(img));
  } catch (...) {
  }
}

// ── processed image accessors ────────────────────────────────────────────

int seepic_raw_img_type(void *img) {
  return img ? static_cast<int>(as_img(img)->type) : 0;
}
int seepic_raw_img_width(void *img) {
  return img ? static_cast<int>(as_img(img)->width) : 0;
}
int seepic_raw_img_height(void *img) {
  return img ? static_cast<int>(as_img(img)->height) : 0;
}
int seepic_raw_img_colors(void *img) {
  return img ? static_cast<int>(as_img(img)->colors) : 0;
}
int seepic_raw_img_bits(void *img) {
  return img ? static_cast<int>(as_img(img)->bits) : 0;
}
int seepic_raw_img_data_size(void *img) {
  return img ? static_cast<int>(as_img(img)->data_size) : 0;
}
const unsigned char *seepic_raw_img_data(void *img) {
  return img ? as_img(img)->data : nullptr;
}

// ── raw handle info ──────────────────────────────────────────────────────

// Oriented full-image dimensions (valid after open/identify).
int seepic_raw_iwidth(void *h) {
  libraw_data_t *lr = as_raw(h);
  return lr ? static_cast<int>(lr->sizes.iwidth) : 0;
}
int seepic_raw_iheight(void *h) {
  libraw_data_t *lr = as_raw(h);
  return lr ? static_cast<int>(lr->sizes.iheight) : 0;
}
// Internal LibRaw/dcraw flip code (0..7; bit 2 = swap axes). Convert to EXIF
// orientation with the table "12435867" before applying to preview pixels.
int seepic_raw_flip(void *h) {
  libraw_data_t *lr = as_raw(h);
  return lr ? lr->sizes.flip : 0;
}

// ── embedded thumbnail list ──────────────────────────────────────────────

int seepic_raw_thumb_count(void *h) {
  libraw_data_t *lr = as_raw(h);
  if (!lr)
    return 0;
  int n = lr->thumbs_list.thumbcount;
  if (n < 0)
    return 0;
  if (n > LIBRAW_THUMBNAIL_MAXCOUNT)
    n = LIBRAW_THUMBNAIL_MAXCOUNT;
  return n;
}

static libraw_thumbnail_item_t *thumb_item(void *h, int i) {
  libraw_data_t *lr = as_raw(h);
  if (!lr || i < 0 || i >= seepic_raw_thumb_count(h))
    return nullptr;
  return &lr->thumbs_list.thumblist[i];
}

int seepic_raw_thumb_item_width(void *h, int i) {
  libraw_thumbnail_item_t *it = thumb_item(h, i);
  return it ? static_cast<int>(it->twidth) : 0;
}
int seepic_raw_thumb_item_height(void *h, int i) {
  libraw_thumbnail_item_t *it = thumb_item(h, i);
  return it ? static_cast<int>(it->theight) : 0;
}
int seepic_raw_thumb_item_flip(void *h, int i) {
  libraw_thumbnail_item_t *it = thumb_item(h, i);
  return it ? static_cast<int>(it->tflip) : 0;
}
int seepic_raw_thumb_item_is_jpeg(void *h, int i) {
  libraw_thumbnail_item_t *it = thumb_item(h, i);
  return it && it->tformat == LIBRAW_INTERNAL_THUMBNAIL_JPEG ? 1 : 0;
}

int seepic_raw_unpack_thumb_ex(void *h, int i) {
  try {
    return libraw_unpack_thumb_ex(as_raw(h), i);
  } catch (...) {
    return -1;
  }
}

// ── cancellation ─────────────────────────────────────────────────────────

// Trampoline for LibRaw's progress callback: reads a Rust-side atomic int flag
// (0 = keep going, non-zero = cancel) and reports it back to LibRaw.
static int seepic_progress_trampoline(void *data, enum LibRaw_progress, int,
                                      int) {
  const volatile int *flag = static_cast<const volatile int *>(data);
  return (flag && *flag) ? 1 : 0;
}

// Install (or clear, when flag == nullptr) the progress callback used by
// LibRaw's RUN_CALLBACK sites (stage boundaries, AHD tiles, ...).
void seepic_raw_set_progress_flag(void *h, const volatile int *flag) {
  libraw_data_t *lr = as_raw(h);
  if (!lr)
    return;
  LibRaw *ip = static_cast<LibRaw *>(lr->parent_class);
  if (!ip)
    return;
  if (flag)
    ip->set_progress_handler(seepic_progress_trampoline, const_cast<int *>(flag));
  else
    ip->set_progress_handler(nullptr, nullptr);
}

// Fast cancel flag checked by LibRaw's `checkCancel()` in decoder row loops.
// Safe to call from the watchdog thread while the worker is decoding.
void seepic_raw_set_cancel_flag(void *h) {
  libraw_data_t *lr = as_raw(h);
  if (!lr)
    return;
  LibRaw *ip = static_cast<LibRaw *>(lr->parent_class);
  if (ip)
    ip->setCancelFlag();
}

// ── camera metadata (available right after open, without unpack) ─────────

const char *seepic_raw_make(void *h) {
  libraw_data_t *lr = as_raw(h);
  return lr ? safe_str(lr->idata.make) : "";
}
const char *seepic_raw_model(void *h) {
  libraw_data_t *lr = as_raw(h);
  return lr ? safe_str(lr->idata.model) : "";
}
const char *seepic_raw_normalized_make(void *h) {
  libraw_data_t *lr = as_raw(h);
  return lr ? safe_str(lr->idata.normalized_make) : "";
}
const char *seepic_raw_normalized_model(void *h) {
  libraw_data_t *lr = as_raw(h);
  return lr ? safe_str(lr->idata.normalized_model) : "";
}
const char *seepic_raw_software(void *h) {
  libraw_data_t *lr = as_raw(h);
  return lr ? safe_str(lr->idata.software) : "";
}
const char *seepic_raw_lens_make(void *h) {
  libraw_data_t *lr = as_raw(h);
  return lr ? safe_str(lr->lens.LensMake) : "";
}
const char *seepic_raw_lens_model(void *h) {
  libraw_data_t *lr = as_raw(h);
  return lr ? safe_str(lr->lens.Lens) : "";
}
double seepic_raw_iso(void *h) {
  libraw_data_t *lr = as_raw(h);
  return lr ? static_cast<double>(lr->other.iso_speed) : 0.0;
}
double seepic_raw_shutter(void *h) {
  libraw_data_t *lr = as_raw(h);
  return lr ? static_cast<double>(lr->other.shutter) : 0.0;
}
double seepic_raw_aperture(void *h) {
  libraw_data_t *lr = as_raw(h);
  return lr ? static_cast<double>(lr->other.aperture) : 0.0;
}
double seepic_raw_focal_len(void *h) {
  libraw_data_t *lr = as_raw(h);
  return lr ? static_cast<double>(lr->other.focal_len) : 0.0;
}

} // extern "C"
