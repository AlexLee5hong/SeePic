//! Windows 原生文件拖拽支持。
//!
//! - **拖出**：图片墙里的图片/子文件夹卡片可直接拖到资源管理器、聊天软件等应用。
//!   使用 OLE `DoDragDrop` + Shell 数据对象（`CF_HDROP`），目标应用拿到的是真实文件路径。
//! - **拖入**：从资源管理器拖文件/目录进窗口由 eframe 的 `dropped_files` 提供，
//!   在 `app.rs` 的 `handle_dropped_files` 中处理。
//!
//! 非 Windows 平台拖出为空操作（拖入仍由 egui 处理）。

use std::path::PathBuf;

/// 一次拖出操作的结果。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DragOutcome {
    /// 拖放被某个目标接受（不是按 Esc 或拖到空白处取消）。
    pub dropped: bool,
    /// 目标选择的最终效果是「移动」，文件已被目标应用移走。
    pub moved: bool,
}

/// 把本地文件/文件夹作为 Windows 文件拖拽源拖出。
///
/// 阻塞直到用户松开鼠标或按 Esc 取消；非 Windows 平台为空操作。
pub fn drag_paths(paths: &[PathBuf]) -> DragOutcome {
    #[cfg(target_os = "windows")]
    {
        windows_impl::drag_paths(paths)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = paths;
        DragOutcome::default()
    }
}

#[cfg(target_os = "windows")]
mod windows_impl {
    use super::DragOutcome;
    use std::ffi::c_void;
    use std::path::{Path, PathBuf};
    use std::ptr::null_mut;

    use windows::core::{implement, BOOL, HRESULT, PCWSTR};
    use windows::Win32::Foundation::{
        DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, S_OK,
    };
    use windows::Win32::System::Com::{CoTaskMemFree, IBindCtx, IDataObject};
    use windows::Win32::System::Ole::{
        DoDragDrop, IDropSource, IDropSource_Impl, OleInitialize, OleUninitialize, DROPEFFECT,
        DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE, DROPEFFECT_NONE,
    };
    use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
    use windows::Win32::UI::Shell::Common::ITEMIDLIST;
    use windows::Win32::UI::Shell::{
        SHBindToParent, SHCreateDataObject, SHGetSpecialFolderLocation, SHParseDisplayName,
        CSIDL_DESKTOP, IShellFolder,
    };

    /// OLE 拖拽源：按住左键继续拖动，松开即放下，按 Esc 取消。
    #[implement(IDropSource)]
    struct FileDropSource;

    impl IDropSource_Impl for FileDropSource_Impl {
        fn QueryContinueDrag(
            &self,
            f_escape_pressed: BOOL,
            grf_key_state: MODIFIERKEYS_FLAGS,
        ) -> HRESULT {
            if f_escape_pressed.as_bool() {
                DRAGDROP_S_CANCEL
            } else if !grf_key_state.contains(MK_LBUTTON) {
                DRAGDROP_S_DROP
            } else {
                S_OK
            }
        }

        fn GiveFeedback(&self, _dw_effect: DROPEFFECT) -> HRESULT {
            DRAGDROP_S_USEDEFAULTCURSORS
        }
    }

    /// 持有 `SHParseDisplayName` / `SHGetSpecialFolderLocation` 分配的 PIDL，
    /// 离开作用域时统一用 `CoTaskMemFree` 释放。
    struct Pidls {
        folder: *mut ITEMIDLIST,
        items: Vec<*mut ITEMIDLIST>,
    }

    impl Drop for Pidls {
        fn drop(&mut self) {
            unsafe {
                for pidl in self.items.drain(..) {
                    if !pidl.is_null() {
                        CoTaskMemFree(Some(pidl as *const c_void));
                    }
                }
                if !self.folder.is_null() {
                    CoTaskMemFree(Some(self.folder as *const c_void));
                }
            }
        }
    }

    fn wide(path: &Path) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        path.as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    /// 解析路径为绝对 PIDL（调用方负责用 `Pidls` 释放）。
    unsafe fn parse_pidl(path: &Path) -> windows::core::Result<*mut ITEMIDLIST> {
        let w = wide(path);
        let mut pidl: *mut ITEMIDLIST = null_mut();
        SHParseDisplayName(
            PCWSTR::from_raw(w.as_ptr()),
            None::<&IBindCtx>,
            &mut pidl,
            0,
            None,
        )?;
        Ok(pidl)
    }

    /// 为一组条目构建 Shell 数据对象（对外提供 `CF_HDROP`）。
    ///
    /// 同目录条目以该目录作为父文件夹、末级子 PIDL 作为条目；不同目录时改用桌面根
    /// 作为父文件夹（此时 `SHParseDisplayName` 返回的绝对 PIDL 即相对桌面的子 PIDL）。
    unsafe fn build_data_object(
        paths: &[PathBuf],
    ) -> windows::core::Result<(IDataObject, Pidls)> {
        let parent = paths[0].parent().map(Path::to_path_buf);
        let same_parent = parent
            .as_ref()
            .is_some_and(|dir| paths.iter().all(|p| p.parent() == Some(dir.as_path())));
        let folder_pidl = if same_parent {
            parse_pidl(parent.as_ref().unwrap())?
        } else {
            SHGetSpecialFolderLocation(None, CSIDL_DESKTOP as i32)?
        };
        let mut guard = Pidls {
            folder: folder_pidl,
            items: Vec::with_capacity(paths.len()),
        };
        let mut children: Vec<*const ITEMIDLIST> = Vec::with_capacity(paths.len());
        for path in paths {
            let full = parse_pidl(path)?;
            guard.items.push(full);
            let child = if same_parent {
                let mut last: *mut ITEMIDLIST = null_mut();
                SHBindToParent::<IShellFolder>(full, Some(&mut last))?;
                last as *const ITEMIDLIST
            } else {
                full as *const ITEMIDLIST
            };
            if !child.is_null() {
                children.push(child);
            }
        }
        if children.is_empty() {
            return Err(windows::Win32::Foundation::E_INVALIDARG.into());
        }
        let data: IDataObject = SHCreateDataObject::<Option<&IDataObject>, IDataObject>(
            Some(folder_pidl as *const ITEMIDLIST),
            Some(&children),
            None,
        )?;
        Ok((data, guard))
    }

    pub fn drag_paths(paths: &[PathBuf]) -> DragOutcome {
        if paths.is_empty() {
            return DragOutcome::default();
        }
        // Shell 解析名称需要绝对路径；相对路径（如命令行传入相对目录）补上当前目录
        let paths: Vec<PathBuf> = paths
            .iter()
            .map(|p| {
                if p.is_absolute() {
                    p.clone()
                } else {
                    std::env::current_dir()
                        .map(|cwd| cwd.join(p))
                        .unwrap_or_else(|_| p.clone())
                }
            })
            .collect();
        // winit 已在主线程调用过 OleInitialize；这里配对增减引用计数。
        // 失败时（例如线程已用其他模型初始化）仍继续尝试，由 DoDragDrop 决定结果。
        let ole_initialized = unsafe { OleInitialize(None) }.is_ok();
        let outcome = unsafe { run_drag(&paths) };
        if ole_initialized {
            unsafe { OleUninitialize() };
        }
        outcome
    }

    unsafe fn run_drag(paths: &[PathBuf]) -> DragOutcome {
        // 保持 PIDL 存活到拖放结束（数据对象可能在拖放过程中按需读取 PIDL）
        let Ok((data_object, _pidls)) = build_data_object(paths) else {
            return DragOutcome::default();
        };
        let source: IDropSource = FileDropSource.into();
        let mut effect = DROPEFFECT_NONE;
        let _ = DoDragDrop(
            &data_object,
            &source,
            DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK,
            &mut effect,
        );
        DragOutcome {
            dropped: effect != DROPEFFECT_NONE,
            moved: effect.contains(DROPEFFECT_MOVE),
        }
    }

    /// 测试辅助：构建数据对象并用 `CF_HDROP` 读回路径，验证 PIDL 与数据对象正确。
    #[cfg(test)]
    pub fn hdrop_paths(paths: &[PathBuf]) -> windows::core::Result<Vec<PathBuf>> {
        use std::os::windows::ffi::OsStringExt;
        use windows::Win32::Foundation::GlobalFree;
        use windows::Win32::System::Com::{
            DVASPECT_CONTENT, FORMATETC, STGMEDIUM, TYMED_HGLOBAL,
        };
        use windows::Win32::System::Ole::CF_HDROP;
        use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};

        unsafe {
            let (data, _pidls) = build_data_object(paths)?;
            let format = FORMATETC {
                cfFormat: CF_HDROP.0,
                ptd: null_mut(),
                dwAspect: DVASPECT_CONTENT.0,
                lindex: -1,
                tymed: TYMED_HGLOBAL.0 as u32,
            };
            let medium: STGMEDIUM = data.GetData(&format)?;
            let hdrop = HDROP(medium.u.hGlobal.0);
            let count = DragQueryFileW(hdrop, u32::MAX, None);
            let mut result = Vec::with_capacity(count as usize);
            for i in 0..count {
                let len = DragQueryFileW(hdrop, i, None) as usize;
                let mut buf = vec![0u16; len + 1];
                DragQueryFileW(hdrop, i, Some(&mut buf));
                result.push(PathBuf::from(std::ffi::OsString::from_wide(&buf[..len])));
            }
            let _ = GlobalFree(Some(medium.u.hGlobal));
            Ok(result)
        }
    }
}

#[cfg(all(test, target_os = "windows"))]
mod tests {
    use super::*;

    #[test]
    fn data_object_exposes_hdrop_paths() {
        let dir = std::env::temp_dir().join(format!(
            "seepic-drag-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a 图片.png");
        let b = dir.join("b.txt");
        std::fs::write(&a, b"x").unwrap();
        std::fs::write(&b, b"y").unwrap();

        use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};

        let ole = unsafe { OleInitialize(None) }.is_ok();
        let paths = windows_impl::hdrop_paths(&[a.clone(), b.clone()]).unwrap();
        assert_eq!(paths, vec![a.clone(), b.clone()]);
        // 混合目录走桌面根路径也要正确
        let other = std::env::temp_dir().join(format!(
            "seepic-drag-test-other-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&other).unwrap();
        let c = other.join("c.jpg");
        std::fs::write(&c, b"z").unwrap();
        let paths = windows_impl::hdrop_paths(&[a.clone(), c.clone()]).unwrap();
        assert_eq!(paths, vec![a, c]);
        if ole {
            unsafe { OleUninitialize() };
        }

        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&other);
    }

    #[test]
    fn empty_input_is_noop() {
        assert_eq!(drag_paths(&[]), DragOutcome::default());
    }
}
