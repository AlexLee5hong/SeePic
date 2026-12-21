//! 应用内文件/文件夹移动操作（拖拽移动等）。
//!
//! 与 Windows 资源管理器一致：把项目移动到目标文件夹；目标中已有同名项目时
//! 不覆盖而是报错；不能移动到自身或子目录；跨磁盘移动时先复制再删除源项目。

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// 移动操作失败的原因
#[derive(Debug)]
pub enum MoveError {
    /// 目标目录不存在（或不是目录）
    DestinationMissing,
    /// 源与目标位于同一目录，无需移动
    SameDirectory,
    /// 不能把文件夹移动到它自身或其子目录
    IntoItself,
    /// 目标目录中已存在同名项目
    AlreadyExists,
    /// 其它文件系统错误
    Io(String),
}

/// 规范化路径键：统一分隔符、去掉末尾分隔符，Windows 下忽略大小写。
fn path_key(path: &Path) -> String {
    let sep = std::path::MAIN_SEPARATOR;
    let sep_str = sep.to_string();
    let mut s = path.to_string_lossy().replace(['/', '\\'], sep_str.as_str());
    // 保留根路径（"C:\"、"/"）末尾的分隔符
    let is_root = s == "/" || (s.len() == 3 && s.as_bytes()[1] == b':');
    while s.len() > 1 && s.ends_with(sep) && !is_root {
        s.pop();
    }
    #[cfg(windows)]
    {
        s = s.to_lowercase();
    }
    s
}

fn paths_same(a: &Path, b: &Path) -> bool {
    path_key(a) == path_key(b)
}

/// `child` 是否等于 `ancestor` 或位于其内部。
fn is_within(child: &Path, ancestor: &Path) -> bool {
    let child = path_key(child);
    let ancestor = path_key(ancestor);
    if child == ancestor {
        return true;
    }
    let sep = std::path::MAIN_SEPARATOR;
    let prefix = if ancestor.ends_with(sep) {
        ancestor
    } else {
        format!("{ancestor}{sep}")
    };
    child.starts_with(&prefix)
}

/// 判断 `dest_dir` 是否可以作为 `source` 的拖拽放置目标（不访问磁盘）。
///
/// 无效情形：放到原目录（没有变化）、放到自身、把文件夹放进自己的子目录。
pub fn is_valid_drop_target(source: &Path, source_is_dir: bool, dest_dir: &Path) -> bool {
    let Some(parent) = source.parent() else {
        return false;
    };
    if paths_same(parent, dest_dir) || paths_same(source, dest_dir) {
        return false;
    }
    if source_is_dir && is_within(dest_dir, source) {
        return false;
    }
    true
}

/// 把 `source`（文件或文件夹）移动到 `dest_dir`，返回移动后的完整路径。
pub fn move_path_into(source: &Path, dest_dir: &Path) -> Result<PathBuf, MoveError> {
    let dest_is_dir = fs::metadata(dest_dir).map(|m| m.is_dir()).unwrap_or(false);
    if !dest_is_dir {
        return Err(MoveError::DestinationMissing);
    }
    let source_meta = fs::symlink_metadata(source).map_err(|e| MoveError::Io(e.to_string()))?;
    let source_is_dir = source_meta.is_dir();
    if source.parent().is_some_and(|p| paths_same(p, dest_dir)) {
        return Err(MoveError::SameDirectory);
    }
    if paths_same(source, dest_dir) || (source_is_dir && is_within(dest_dir, source)) {
        return Err(MoveError::IntoItself);
    }
    // 符号链接 / 目录联接等别名路径也用真实路径再检查一次
    if let (Ok(src_canon), Ok(dest_canon)) = (fs::canonicalize(source), fs::canonicalize(dest_dir)) {
        if src_canon
            .parent()
            .is_some_and(|p| paths_same(p, &dest_canon))
        {
            return Err(MoveError::SameDirectory);
        }
        if source_is_dir && is_within(&dest_canon, &src_canon) {
            return Err(MoveError::IntoItself);
        }
    }
    let Some(name) = source.file_name() else {
        return Err(MoveError::Io("invalid source path".to_string()));
    };
    let dest = dest_dir.join(name);
    if fs::symlink_metadata(&dest).is_ok() {
        return Err(MoveError::AlreadyExists);
    }
    match fs::rename(source, &dest) {
        Ok(()) => Ok(dest),
        Err(err) if is_cross_device(&err) => {
            // 跨磁盘：复制到目标后在源位置删除
            if let Err(copy_err) = copy_path(source, &dest, source_is_dir) {
                let _ = if source_is_dir {
                    fs::remove_dir_all(&dest)
                } else {
                    fs::remove_file(&dest)
                };
                return Err(MoveError::Io(copy_err.to_string()));
            }
            let removed = if source_is_dir {
                fs::remove_dir_all(source)
            } else {
                fs::remove_file(source)
            };
            if let Err(err) = removed {
                let _ = if source_is_dir {
                    fs::remove_dir_all(&dest)
                } else {
                    fs::remove_file(&dest)
                };
                return Err(MoveError::Io(err.to_string()));
            }
            Ok(dest)
        }
        Err(err) => Err(MoveError::Io(err.to_string())),
    }
}

/// `rename` 是否因源与目标位于不同卷/磁盘而失败。
fn is_cross_device(err: &io::Error) -> bool {
    #[cfg(windows)]
    {
        // ERROR_NOT_SAME_DEVICE
        err.raw_os_error() == Some(17)
    }
    #[cfg(not(windows))]
    {
        // EXDEV
        err.raw_os_error() == Some(18)
    }
}

/// 递归复制文件或目录（用于跨磁盘移动）。
fn copy_path(source: &Path, dest: &Path, is_dir: bool) -> io::Result<()> {
    if !is_dir {
        fs::copy(source, dest)?;
        return Ok(());
    }
    fs::create_dir(dest)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let child_dest = dest.join(entry.file_name());
        if file_type.is_dir() {
            copy_path(&entry.path(), &child_dest, true)?;
        } else {
            fs::copy(entry.path(), &child_dest)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "seepic_file_ops_{tag}_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn moves_file_into_subdirectory() {
        let root = temp_dir("move_file");
        let dest = root.join("dest");
        fs::create_dir_all(&dest).unwrap();
        let src = root.join("a.png");
        fs::write(&src, b"data").unwrap();

        assert!(is_valid_drop_target(&src, false, &dest));
        let moved = move_path_into(&src, &dest).unwrap();
        assert_eq!(moved, dest.join("a.png"));
        assert!(!src.exists());
        assert_eq!(fs::read(&moved).unwrap(), b"data");

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn moves_folder_with_contents_into_another_folder() {
        let root = temp_dir("move_folder");
        let src = root.join("album");
        let dest = root.join("target");
        fs::create_dir_all(src.join("nested")).unwrap();
        fs::create_dir_all(&dest).unwrap();
        fs::write(src.join("nested").join("b.png"), b"img").unwrap();

        let moved = move_path_into(&src, &dest).unwrap();
        assert_eq!(moved, dest.join("album"));
        assert!(!src.exists());
        assert_eq!(
            fs::read(dest.join("album").join("nested").join("b.png")).unwrap(),
            b"img"
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn refuses_conflict_same_directory_and_descendant() {
        let root = temp_dir("invalid");
        let src = root.join("album");
        let sub = src.join("sub");
        let dest = root.join("target");
        fs::create_dir_all(&sub).unwrap();
        fs::create_dir_all(&dest).unwrap();
        fs::write(dest.join("album"), b"x").unwrap();

        // 同名冲突不覆盖
        assert!(matches!(
            move_path_into(&src, &dest),
            Err(MoveError::AlreadyExists)
        ));
        assert!(src.is_dir());
        // 同目录
        assert!(matches!(
            move_path_into(&src, &root),
            Err(MoveError::SameDirectory)
        ));
        // 自身 / 子目录
        assert!(!is_valid_drop_target(&src, true, &sub));
        assert!(matches!(
            move_path_into(&src, &sub),
            Err(MoveError::IntoItself)
        ));
        assert!(!is_valid_drop_target(&src, true, &src));
        // 目标不存在由实际移动时检查
        let missing = root.join("missing");
        assert!(matches!(
            move_path_into(&src, &missing),
            Err(MoveError::DestinationMissing)
        ));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn copy_path_copies_tree() {
        let root = temp_dir("copy");
        let src = root.join("src");
        let dst = root.join("dst");
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::write(src.join("a.txt"), b"a").unwrap();
        fs::write(src.join("sub").join("b.txt"), b"b").unwrap();

        copy_path(&src, &dst, true).unwrap();
        assert_eq!(fs::read(dst.join("a.txt")).unwrap(), b"a");
        assert_eq!(fs::read(dst.join("sub").join("b.txt")).unwrap(), b"b");

        let _ = fs::remove_dir_all(&root);
    }
}
