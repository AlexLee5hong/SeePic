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
    let mut s = path
        .to_string_lossy()
        .replace(['/', '\\'], sep_str.as_str());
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

/// 拖拽源中的一个待移动项目（文件或文件夹）
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MoveItem {
    pub path: PathBuf,
    pub is_dir: bool,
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

/// 一组拖拽项目中是否至少有一个可以移动到 `dest_dir`。
/// 用于高亮放置目标：拖拽多个项目时，只要其中有可移动的项目就允许放下。
pub fn can_drop_any(items: &[MoveItem], dest_dir: &Path) -> bool {
    items
        .iter()
        .any(|item| is_valid_drop_target(&item.path, item.is_dir, dest_dir))
}

/// 批量移动的结果
#[derive(Debug, Default)]
pub struct MoveBatchOutcome {
    /// 成功移动的项目：(源路径, 移动后的路径)
    pub moved: Vec<(PathBuf, PathBuf)>,
    /// 移动失败的项目与原因（同目录项目会被跳过，不计入失败）
    pub failed: Vec<(PathBuf, MoveError)>,
    /// 因已在目标目录而跳过的项目数
    pub skipped: usize,
}

/// 批量移动项目到 `dest_dir`：逐个尝试，单个失败不影响其余项目。
/// 已在目标目录、目标自身或其子目录等无效项目会被跳过而不报错。
pub fn move_items_into(items: &[MoveItem], dest_dir: &Path) -> MoveBatchOutcome {
    let mut outcome = MoveBatchOutcome::default();
    for item in items {
        if !is_valid_drop_target(&item.path, item.is_dir, dest_dir) {
            outcome.skipped += 1;
            continue;
        }
        match move_path_into(&item.path, dest_dir) {
            Ok(dest) => outcome.moved.push((item.path.clone(), dest)),
            Err(MoveError::SameDirectory) => outcome.skipped += 1,
            Err(err) => outcome.failed.push((item.path.clone(), err)),
        }
    }
    outcome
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
    if let (Ok(src_canon), Ok(dest_canon)) = (fs::canonicalize(source), fs::canonicalize(dest_dir))
    {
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
        let dir =
            std::env::temp_dir().join(format!("seepic_file_ops_{tag}_{}", std::process::id()));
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
    fn move_items_moves_multiple_and_skips_conflicts() {
        let root = temp_dir("batch");
        let dest = root.join("dest");
        fs::create_dir_all(&dest).unwrap();
        let a = root.join("a.png");
        let b = root.join("b.png");
        let c = root.join("c.png");
        fs::write(&a, b"a").unwrap();
        fs::write(&b, b"b").unwrap();
        fs::write(&c, b"c").unwrap();
        fs::write(dest.join("b.png"), b"existing").unwrap();

        let items = vec![
            MoveItem {
                path: a.clone(),
                is_dir: false,
            },
            MoveItem {
                path: b.clone(),
                is_dir: false,
            },
            MoveItem {
                path: c.clone(),
                is_dir: false,
            },
        ];
        assert!(can_drop_any(&items, &dest));
        let outcome = move_items_into(&items, &dest);
        assert_eq!(outcome.moved.len(), 2);
        assert_eq!(outcome.moved[0], (a.clone(), dest.join("a.png")));
        assert_eq!(outcome.moved[1], (c.clone(), dest.join("c.png")));
        assert_eq!(outcome.failed.len(), 1);
        assert_eq!(outcome.failed[0].0, b);
        assert!(matches!(outcome.failed[0].1, MoveError::AlreadyExists));
        assert!(!a.exists());
        assert!(!c.exists());
        assert!(b.exists());
        // 已存在于目标目录的项被跳过，不算失败
        let same_dir_items = vec![MoveItem {
            path: dest.join("a.png"),
            is_dir: false,
        }];
        assert!(!can_drop_any(&same_dir_items, &dest));
        let outcome = move_items_into(&same_dir_items, &dest);
        assert!(outcome.moved.is_empty());
        assert!(outcome.failed.is_empty());
        assert_eq!(outcome.skipped, 1);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn drop_target_accepts_selection_when_any_item_can_move() {
        let root = temp_dir("batch_target");
        let folder = root.join("folder");
        let sub = folder.join("sub");
        let file = root.join("x.png");
        let dest = root.join("target");
        fs::create_dir_all(&sub).unwrap();
        fs::create_dir_all(&dest).unwrap();
        fs::write(&file, b"x").unwrap();

        // 只剩文件夹自身时不能放入其子目录
        let only_self = vec![MoveItem {
            path: folder.clone(),
            is_dir: true,
        }];
        assert!(!can_drop_any(&only_self, &sub));
        // 同时选中了可移动的文件时允许放下
        let mixed = vec![
            MoveItem {
                path: folder.clone(),
                is_dir: true,
            },
            MoveItem {
                path: file.clone(),
                is_dir: false,
            },
        ];
        assert!(can_drop_any(&mixed, &sub));
        assert!(can_drop_any(&mixed, &dest));
        // 批量移动时跳过无法放入的项目（文件夹自身），其余项目照常移动
        let outcome = move_items_into(&mixed, &sub);
        assert_eq!(outcome.moved.len(), 1);
        assert_eq!(outcome.moved[0].0, file);
        assert_eq!(outcome.skipped, 1);
        assert!(outcome.failed.is_empty());
        assert!(folder.is_dir());
        assert!(sub.join("x.png").is_file());
        // 全部已在目标目录时不可放下
        let in_dest = vec![MoveItem {
            path: dest.join("x.png"),
            is_dir: false,
        }];
        assert!(!can_drop_any(&in_dest, &dest));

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
