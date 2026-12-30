//! Windows 文件类型关联：ProgId、`OpenWithProgids`、默认应用 Capabilities 注册与默认程序查询。
//!
//! - 所有注册均写入当前用户 `HKCU`（无需管理员权限），不会改动其他程序的默认关联。
//! - Windows 10/11 的 `UserChoice` 受系统保护（哈希校验 + 后台自动清除篡改项），不能通过注册表直接覆盖。
//!   因此勾选后先写入类关联与 `OpenWithProgids`；若目标格式已有其他程序的 `UserChoice`（或系统要求确认），
//!   则通过 `ms-settings:defaultapps?registeredAppUser=SeePic` 引导用户在系统「默认应用」页面一键确认。
//! - 当前默认程序通过 Shell `AssocQueryStringW`（`open` 谓词）查询，与资源管理器双击打开行为保持一致。
//!
//! 非 Windows 平台为空实现。

use crate::i18n::Lang;

/// 单个扩展名当前的默认打开方式状态（与 `gallery::IMAGE_EXTS` 顺序一致）
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExtAssocState {
    /// 当前默认程序是否为 SeePic
    pub is_default: bool,
    /// 当前默认程序的显示名称（为空表示未设默认，界面显示本地化占位文案）
    pub default_app: String,
}

/// 查询 `IMAGE_EXTS` 中所有格式当前的默认打开方式。
pub fn query_associations() -> Vec<ExtAssocState> {
    #[cfg(target_os = "windows")]
    {
        windows_impl::query_associations()
    }
    #[cfg(not(target_os = "windows"))]
    {
        crate::gallery::IMAGE_EXTS
            .iter()
            .map(|_| ExtAssocState::default())
            .collect()
    }
}

/// 应用默认关联设置：`selected_exts` 为希望用 SeePic 默认打开的小写扩展名（不含点）。
///
/// 同时会刷新 ProgId / 图标 / 打开命令 / Capabilities / Applications 注册，确保 SeePic 出现在
/// 系统「默认应用」设置页与「打开方式」候选列表中。
pub fn apply_associations(selected_exts: &[String], lang: Lang) {
    #[cfg(target_os = "windows")]
    {
        windows_impl::apply_associations(selected_exts, lang);
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (selected_exts, lang);
    }
}

/// 打开系统「默认应用」设置中 SeePic 的页面（非阻塞）。
pub fn open_system_default_apps() {
    #[cfg(target_os = "windows")]
    {
        windows_impl::open_system_default_apps();
    }
}

/// 文件类型的友好描述（同时用于 ProgId 说明和设置页「文件类型」列）
pub fn format_type_desc(ext: &str, lang: Lang) -> String {
    let fmt = match ext.to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" | "jpe" | "jfif" => "JPEG",
        "png" | "apng" => "PNG",
        "gif" => "GIF",
        "bmp" | "dib" => "BMP",
        "webp" => "WebP",
        "tif" | "tiff" => "TIFF",
        "ico" => "ICO",
        "hdr" => "HDR",
        "cr2" | "cr3" | "crw" => "Canon RAW",
        "nef" | "nrw" => "Nikon RAW",
        "arw" | "srf" | "sr2" => "Sony RAW",
        "raf" => "Fujifilm RAW",
        "orf" => "Olympus RAW",
        "rw2" => "Panasonic RAW",
        "pef" => "Pentax RAW",
        "srw" => "Samsung RAW",
        "rwl" => "Leica RAW",
        "x3f" => "Sigma RAW",
        "dng" => "DNG RAW",
        "iiq" => "Phase One RAW",
        "3fr" | "fff" => "Hasselblad RAW",
        "mrw" => "Minolta RAW",
        "erf" => "Epson RAW",
        "kdc" | "dcr" | "k25" => "Kodak RAW",
        "mef" => "Mamiya RAW",
        "mos" => "Leaf RAW",
        _ => "Image",
    };
    match lang {
        Lang::ZhCn => format!("{fmt} 图片"),
        Lang::EnUs => format!("{fmt} Image"),
        Lang::DeDe => format!("{fmt}-Bild"),
        Lang::RuRu => format!("Изображение {fmt}"),
    }
}

#[cfg(target_os = "windows")]
mod windows_impl {
    use super::{format_type_desc, ExtAssocState};
    use crate::gallery::IMAGE_EXTS;
    use crate::i18n::{K, Lang};
    use std::path::Path;
    use windows::core::{IUnknown, PCWSTR, PWSTR};
    use windows::Win32::Foundation::{ERROR_SUCCESS, HINSTANCE};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegDeleteValueW, RegOpenKeyExW,
        RegQueryValueExW, RegSetValueExW, HKEY, HKEY_CLASSES_ROOT, HKEY_CURRENT_USER,
        KEY_QUERY_VALUE, KEY_SET_VALUE, REG_EXPAND_SZ, REG_OPTION_NON_VOLATILE, REG_SAM_FLAGS,
        REG_SZ, REG_VALUE_TYPE,
    };
    use windows::Win32::UI::Shell::{
        AssocQueryStringW, ShellExecuteW, IApplicationAssociationRegistrationUI,
        ASSOCF_INIT_IGNOREUNKNOWN, ASSOCSTR_EXECUTABLE, ASSOCSTR_FRIENDLYAPPNAME,
        ApplicationAssociationRegistrationUI, SHCNE_ASSOCCHANGED, SHChangeNotify, SHCNF_IDLIST,
    };
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    /// `HKCU\Software\RegisteredApplications` 中的注册值名
    const APP_REG_NAME: &str = "SeePic";
    /// `Capabilities` 子键路径（相对于 `HKCU\Software` 或完整 `Software` 下路径）
    const CAPABILITIES_REL: &str = r"Software\SeePic\Capabilities";
    const CAPABILITIES_KEY: &str = r"Software\SeePic\Capabilities";
    const EXE_CLASS_KEY: &str = r"Software\Classes\Applications\seepic.exe";

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn pcwstr(w: &[u16]) -> PCWSTR {
        PCWSTR::from_raw(w.as_ptr())
    }

    /// RAII COM 单元初始化：仅在本次 `CoInitializeEx` 成功（含 `S_FALSE`）时配对 `CoUninitialize`。
    struct ComApartment(bool);

    impl ComApartment {
        fn new() -> Self {
            let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            Self(hr.0 >= 0)
        }
    }

    impl Drop for ComApartment {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }

    fn create_key(root: HKEY, subkey: &str) -> Option<HKEY> {
        let w = wide(subkey);
        let mut hkey = HKEY(std::ptr::null_mut());
        let err = unsafe {
            RegCreateKeyExW(
                root,
                pcwstr(&w),
                None,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_QUERY_VALUE | KEY_SET_VALUE,
                None,
                &mut hkey,
                None,
            )
        };
        if err.0 == ERROR_SUCCESS.0 {
            Some(hkey)
        } else {
            None
        }
    }

    fn open_key(root: HKEY, subkey: &str, access: REG_SAM_FLAGS) -> Option<HKEY> {
        let w = wide(subkey);
        let mut hkey = HKEY(std::ptr::null_mut());
        let err = unsafe { RegOpenKeyExW(root, pcwstr(&w), Some(0), access, &mut hkey) };
        if err.0 == ERROR_SUCCESS.0 {
            Some(hkey)
        } else {
            None
        }
    }

    fn value_name_pc(value_name: Option<&str>) -> (Vec<u16>, PCWSTR) {
        match value_name {
            Some(n) => {
                let w = wide(n);
                let p = pcwstr(&w);
                (w, p)
            }
            None => (Vec::new(), PCWSTR::null()),
        }
    }

    fn set_string_value(
        root: HKEY,
        subkey: &str,
        value_name: Option<&str>,
        value: &str,
    ) -> bool {
        let Some(hkey) = create_key(root, subkey) else {
            return false;
        };
        let (_vn_buf, vn_pc) = value_name_pc(value_name);
        let w_val = wide(value);
        let bytes: &[u8] = bytemuck::cast_slice(&w_val);
        let err = unsafe { RegSetValueExW(hkey, vn_pc, None, REG_SZ, Some(bytes)) };
        unsafe {
            let _ = RegCloseKey(hkey);
        }
        err.0 == ERROR_SUCCESS.0
    }

    fn delete_value(root: HKEY, subkey: &str, value_name: Option<&str>) {
        let Some(hkey) = open_key(root, subkey, KEY_SET_VALUE) else {
            return;
        };
        let (_vn_buf, vn_pc) = value_name_pc(value_name);
        unsafe {
            let _ = RegDeleteValueW(hkey, vn_pc);
            let _ = RegCloseKey(hkey);
        }
    }

    fn query_string_value(
        root: HKEY,
        subkey: &str,
        value_name: Option<&str>,
    ) -> Option<String> {
        let hkey = open_key(root, subkey, KEY_QUERY_VALUE)?;
        let (_vn_buf, vn_pc) = value_name_pc(value_name);
        let mut ty = REG_VALUE_TYPE(0);
        let mut cb: u32 = 0;
        let err1 = unsafe {
            RegQueryValueExW(hkey, vn_pc, None, Some(&mut ty), None, Some(&mut cb))
        };
        if err1.0 != ERROR_SUCCESS.0
            || (ty.0 != REG_SZ.0 && ty.0 != REG_EXPAND_SZ.0)
            || cb < 2
        {
            unsafe {
                let _ = RegCloseKey(hkey);
            }
            return None;
        }
        let mut buf = vec![0u16; (cb as usize / 2) + 2];
        let err2 = unsafe {
            RegQueryValueExW(
                hkey,
                vn_pc,
                None,
                None,
                Some(buf.as_mut_ptr() as *mut u8),
                Some(&mut cb),
            )
        };
        unsafe {
            let _ = RegCloseKey(hkey);
        }
        if err2.0 != ERROR_SUCCESS.0 {
            return None;
        }
        let units = (cb as usize / 2).min(buf.len());
        let slice = &buf[..units];
        let end = slice.iter().position(|&c| c == 0).unwrap_or(units);
        let s = String::from_utf16_lossy(&slice[..end]);
        let trimmed = s.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    }

    fn prog_id_is_seepic(prog_id: &str) -> bool {
        let lower = prog_id.trim().to_ascii_lowercase();
        lower.starts_with("seepic.") || lower == r"applications\seepic.exe"
    }

    fn is_named_exe(path: &str, expected_file_name: &str) -> bool {
        Path::new(path)
            .file_name()
            .and_then(|s| s.to_str())
            .map(|n| n.eq_ignore_ascii_case(expected_file_name))
            .unwrap_or(false)
    }

    #[repr(C)]
    struct OsVersionInfoW {
        dw_os_version_info_size: u32,
        dw_major_version: u32,
        dw_minor_version: u32,
        dw_build_number: u32,
        dw_platform_id: u32,
        sz_csd_version: [u16; 128],
    }

    /// Windows 11（build >= 22000）对无 `UserChoice` 的格式强制走「选取应用」提示
    fn is_win11_or_later() -> bool {
        #[link(name = "ntdll")]
        extern "system" {
            fn RtlGetVersion(info: *mut OsVersionInfoW) -> i32;
        }
        let mut info = OsVersionInfoW {
            dw_os_version_info_size: std::mem::size_of::<OsVersionInfoW>() as u32,
            dw_major_version: 0,
            dw_minor_version: 0,
            dw_build_number: 0,
            dw_platform_id: 0,
            sz_csd_version: [0u16; 128],
        };
        let status = unsafe { RtlGetVersion(&mut info) };
        if status == 0 {
            info.dw_major_version > 10
                || (info.dw_major_version == 10 && info.dw_build_number >= 22000)
        } else {
            true
        }
    }

    fn exe_stem(path: &str) -> String {
        Path::new(path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(path)
            .trim()
            .to_string()
    }

    /// 通过 `AssocQueryStringW` 查询当前 `open` 动词对应的属性（可执行文件路径或友好名称）
    fn assoc_open_str(ext_dot: &str, str_kind: windows::Win32::UI::Shell::ASSOCSTR) -> Option<String> {
        for use_verb in [true, false] {
            let ext_w = wide(ext_dot);
            let verb_w = wide("open");
            let extra = if use_verb {
                pcwstr(&verb_w)
            } else {
                PCWSTR::null()
            };
            let mut buf = [0u16; 1024];
            let mut len: u32 = buf.len() as u32;
            let hr = unsafe {
                AssocQueryStringW(
                    ASSOCF_INIT_IGNOREUNKNOWN,
                    str_kind,
                    pcwstr(&ext_w),
                    extra,
                    Some(PWSTR::from_raw(buf.as_mut_ptr())),
                    &mut len,
                )
            };
            if hr.0 < 0 {
                continue;
            }
            let count = (len as usize).min(buf.len());
            let end = buf[..count].iter().position(|&c| c == 0).unwrap_or(count);
            let s = String::from_utf16_lossy(&buf[..end]);
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
        None
    }

    fn friendly_name_from_progid(prog_id: &str) -> String {
        if let Some(s) =
            query_string_value(HKEY_CLASSES_ROOT, prog_id, Some("FriendlyAppName"))
        {
            return s;
        }
        if let Some(cmd) = query_string_value(
            HKEY_CLASSES_ROOT,
            &format!(r"{prog_id}\shell\open\command"),
            None,
        ) {
            let trimmed = cmd.trim_start();
            let token = if let Some(rest) = trimmed.strip_prefix('"') {
                let end = rest.find('"').unwrap_or(rest.len());
                rest[..end].to_string()
            } else {
                trimmed.split_whitespace().next().unwrap_or("").to_string()
            };
            let stem = exe_stem(&token);
            if !stem.is_empty() && !stem.eq_ignore_ascii_case("rundll32") {
                return stem;
            }
        }
        if let Some(s) = query_string_value(HKEY_CLASSES_ROOT, prog_id, None) {
            return s;
        }
        let bytes = prog_id.as_bytes();
        let has_prefix = bytes
            .get(..13)
            .map(|b| b.eq_ignore_ascii_case(b"Applications\\"))
            .unwrap_or(false);
        let mut cleaned = if has_prefix {
            prog_id[13..].to_string()
        } else {
            prog_id.to_string()
        };
        if cleaned.to_ascii_lowercase().ends_with(".exe") {
            cleaned.truncate(cleaned.len() - 4);
        }
        cleaned
    }

    fn user_choice_progid(ext_dot: &str) -> Option<String> {
        query_string_value(
            HKEY_CURRENT_USER,
            &format!(
                r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\{ext_dot}\UserChoice"
            ),
            Some("ProgId"),
        )
    }

    pub fn query_associations() -> Vec<ExtAssocState> {
        let win11_plus = is_win11_or_later();
        IMAGE_EXTS
            .iter()
            .map(|ext| {
                let ext_dot = format!(".{ext}");
                // 首选 UserChoice：Windows 10/11 双击文件时的权威默认程序来源
                if let Some(pid) = user_choice_progid(&ext_dot) {
                    if prog_id_is_seepic(&pid) {
                        return ExtAssocState {
                            is_default: true,
                            default_app: "SeePic".to_string(),
                        };
                    }
                    let name = assoc_open_str(&ext_dot, ASSOCSTR_FRIENDLYAPPNAME)
                        .unwrap_or_else(|| friendly_name_from_progid(&pid));
                    return ExtAssocState {
                        is_default: false,
                        default_app: name,
                    };
                }

                // 无 UserChoice：Windows 11 会弹「选取应用」让用户选择；Windows 10 使用类默认关联
                if !win11_plus {
                    if let Some(exec) = assoc_open_str(&ext_dot, ASSOCSTR_EXECUTABLE) {
                        if is_named_exe(&exec, "seepic.exe") {
                            return ExtAssocState {
                                is_default: true,
                                default_app: "SeePic".to_string(),
                            };
                        }
                    }
                    if let Some(exec) = assoc_open_str(&ext_dot, ASSOCSTR_EXECUTABLE) {
                        if !is_named_exe(&exec, "OpenWith.exe") {
                            let name = assoc_open_str(&ext_dot, ASSOCSTR_FRIENDLYAPPNAME)
                                .unwrap_or_else(|| exe_stem(&exec));
                            return ExtAssocState {
                                is_default: false,
                                default_app: name,
                            };
                        }
                    }
                }
                ExtAssocState::default()
            })
            .collect()
    }

    fn register_progid(progid: &str, desc: &str, icon: &str, command: &str) {
        let base = format!(r"Software\Classes\{progid}");
        let _ = set_string_value(HKEY_CURRENT_USER, &base, None, desc);
        let _ = set_string_value(
            HKEY_CURRENT_USER,
            &format!(r"{base}\DefaultIcon"),
            None,
            icon,
        );
        let _ = set_string_value(
            HKEY_CURRENT_USER,
            &format!(r"{base}\shell\open\command"),
            None,
            command,
        );
        let _ = set_string_value(HKEY_CURRENT_USER, &format!(r"{base}\shell"), None, "open");
    }

    pub fn apply_associations(selected_exts: &[String], lang: Lang) {
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        let exe_str = exe.to_string_lossy().into_owned();
        let command = format!("\"{exe_str}\" \"%1\"");
        let icon = format!("\"{exe_str}\",0");

        // 1. 注册所有支持格式的 ProgId（供默认关联、Capabilities 与 OpenWithProgids 引用）
        for &ext in IMAGE_EXTS {
            let progid = format!("SeePic.{ext}");
            register_progid(&progid, &format_type_desc(ext, lang), &icon, &command);
        }

        // 2. 注册 Applications\seepic.exe（确保「打开方式」对话框与菜单显示友好名称与图标）
        let _ = set_string_value(HKEY_CURRENT_USER, EXE_CLASS_KEY, None, "SeePic");
        let _ = set_string_value(
            HKEY_CURRENT_USER,
            EXE_CLASS_KEY,
            Some("FriendlyAppName"),
            "SeePic",
        );
        let _ = set_string_value(
            HKEY_CURRENT_USER,
            &format!(r"{EXE_CLASS_KEY}\DefaultIcon"),
            None,
            &icon,
        );
        let _ = set_string_value(
            HKEY_CURRENT_USER,
            &format!(r"{EXE_CLASS_KEY}\shell\open\command"),
            None,
            &command,
        );
        for &ext in IMAGE_EXTS {
            let _ = set_string_value(
                HKEY_CURRENT_USER,
                &format!(r"{EXE_CLASS_KEY}\SupportedTypes"),
                Some(&format!(".{ext}")),
                "",
            );
        }

        // 3. 注册默认应用 Capabilities 与 RegisteredApplications（出现在系统「默认应用」列表中）
        let _ = set_string_value(
            HKEY_CURRENT_USER,
            CAPABILITIES_KEY,
            Some("ApplicationName"),
            "SeePic",
        );
        let _ = set_string_value(
            HKEY_CURRENT_USER,
            CAPABILITIES_KEY,
            Some("ApplicationDescription"),
            lang.tr(K::AssocAppDescription),
        );
        let _ = set_string_value(
            HKEY_CURRENT_USER,
            CAPABILITIES_KEY,
            Some("ApplicationIcon"),
            &icon,
        );
        for &ext in IMAGE_EXTS {
            let _ = set_string_value(
                HKEY_CURRENT_USER,
                &format!(r"{CAPABILITIES_KEY}\FileAssociations"),
                Some(&format!(".{ext}")),
                &format!("SeePic.{ext}"),
            );
        }
        let _ = set_string_value(
            HKEY_CURRENT_USER,
            r"Software\RegisteredApplications",
            Some(APP_REG_NAME),
            CAPABILITIES_REL,
        );

        // 4. 按勾选状态写入类关联与 OpenWithProgids；仅对 SeePic 自身的默认项做解除操作
        for &ext in IMAGE_EXTS {
            let want = selected_exts.iter().any(|s| s.eq_ignore_ascii_case(ext));
            let ext_dot = format!(".{ext}");
            let ext_key = format!(r"Software\Classes\{ext_dot}");
            let progid = format!("SeePic.{ext}");
            let open_with_key = format!(r"{ext_key}\OpenWithProgids");
            let user_choice_key = format!(
                r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\{ext_dot}\UserChoice"
            );
            if want {
                let _ = set_string_value(
                    HKEY_CURRENT_USER,
                    &open_with_key,
                    Some(&progid),
                    "",
                );
                let _ = set_string_value(HKEY_CURRENT_USER, &ext_key, None, &progid);
            } else {
                delete_value(HKEY_CURRENT_USER, &open_with_key, Some(&progid));
                let cur_default = query_string_value(HKEY_CURRENT_USER, &ext_key, None);
                if cur_default
                    .as_deref()
                    .map(|s| s.eq_ignore_ascii_case(&progid))
                    .unwrap_or(false)
                {
                    delete_value(HKEY_CURRENT_USER, &ext_key, None);
                }
                if let Some(uc_pid) =
                    query_string_value(HKEY_CURRENT_USER, &user_choice_key, Some("ProgId"))
                {
                    if prog_id_is_seepic(&uc_pid) {
                        let w = wide(&user_choice_key);
                        unsafe {
                            let _ = RegDeleteTreeW(HKEY_CURRENT_USER, pcwstr(&w));
                        }
                    }
                }
            }
        }

        // 5. 通知 Shell 刷新关联与图标缓存
        unsafe {
            SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
        }
    }

    unsafe fn shell_open_uri(uri: &str) -> bool {
        let op = wide("open");
        let target = wide(uri);
        let h: HINSTANCE = unsafe {
            ShellExecuteW(
                None,
                pcwstr(&op),
                pcwstr(&target),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        h.0 as isize > 32
    }

    pub fn open_system_default_apps() {
        // Windows 11（2023-04 更新起）支持按 HKCU\Software\RegisteredApplications 的值名直达 SeePic 页面；
        // ShellExecute 启动 URI 后立即返回，无需后台线程。
        if unsafe {
            shell_open_uri("ms-settings:defaultapps?registeredAppUser=SeePic")
        } {
            return;
        }
        // 回退：通过系统关联 UI COM 接口打开，再不行则打开默认应用设置主页
        std::thread::spawn(|| {
            unsafe {
                let _com = ComApartment::new();
                let ui_obj: windows::core::Result<IApplicationAssociationRegistrationUI> =
                    CoCreateInstance(
                        &ApplicationAssociationRegistrationUI,
                        None::<&IUnknown>,
                        CLSCTX_ALL,
                    );
                let launched = ui_obj
                    .ok()
                    .map(|ui| {
                        let name = wide(APP_REG_NAME);
                        ui.LaunchAdvancedAssociationUI(pcwstr(&name)).is_ok()
                    })
                    .unwrap_or(false);
                if !launched {
                    let _ = shell_open_uri("ms-settings:defaultapps");
                }
            }
        });
    }
}
