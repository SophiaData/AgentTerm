use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use crate::managed_tasks::paths_overlap;
use crate::task_acceptance::{no_link, relative_path};

pub(super) fn verify_files(root: &Path, expected: &BTreeSet<String>) -> Result<(), String> {
    if expected.is_empty() {
        return Err("候选文件清单为空。".to_string());
    }
    if expected.len() > 96 {
        return Err("候选文件数量超过上限。".to_string());
    }
    let paths: Vec<&str> = expected.iter().map(String::as_str).collect();
    for path in &paths {
        if !relative_path(path) {
            return Err("候选路径无效。".to_string());
        }
    }
    for i in 0..paths.len() {
        for j in (i + 1)..paths.len() {
            let left = paths[i].to_lowercase();
            let right = paths[j].to_lowercase();
            if left == right || paths_overlap(&left, &right) {
                return Err("候选路径存在别名或前缀冲突。".to_string());
            }
        }
    }

    no_link(root, true).map_err(|_| "候选根目录无效或包含链接。".to_string())?;
    let mut found = BTreeSet::new();
    let mut stack = vec![root.to_path_buf()];
    let mut seen = 0usize;
    while let Some(dir) = stack.pop() {
        let entries = fs::read_dir(&dir).map_err(|_| "无法读取候选目录。".to_string())?;
        for entry in entries {
            seen += 1;
            if seen > 4096 {
                return Err("候选目录条目超过 4096 个。".to_string());
            }
            let entry = entry.map_err(|_| "无法读取候选条目。".to_string())?;
            let path = entry.path();
            let file_type = entry
                .file_type()
                .map_err(|_| "无法识别候选条目类型。".to_string())?;
            let is_dir = file_type.is_dir();
            no_link(&path, is_dir).map_err(|_| "候选条目包含链接。".to_string())?;
            let relative = path
                .strip_prefix(root)
                .map_err(|_| "候选路径越界。".to_string())?
                .to_str()
                .ok_or_else(|| "候选路径不是有效文本。".to_string())?
                .replace('\\', "/");
            if is_dir {
                let prefix = format!("{relative}/");
                if !paths.iter().any(|candidate| candidate.starts_with(&prefix)) {
                    return Err("存在未批准的候选目录。".to_string());
                }
                stack.push(path);
            } else if file_type.is_file() {
                if !expected.contains(&relative) {
                    return Err("存在未批准的候选文件。".to_string());
                }
                if !found.insert(relative) {
                    return Err("候选文件重复。".to_string());
                }
            } else {
                return Err("候选目录包含非普通文件。".to_string());
            }
        }
    }
    if &found == expected {
        Ok(())
    } else {
        Err("候选文件与批准清单不一致。".to_string())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::fs;
    use std::path::Path;

    use super::verify_files;

    fn set(paths: &[&str]) -> BTreeSet<String> {
        paths.iter().map(|s| (*s).to_string()).collect()
    }

    fn fixture(files: &[&str], dirs: &[&str]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for name in dirs {
            fs::create_dir_all(dir.path().join(*name)).unwrap();
        }
        for name in files {
            let path = dir.path().join(*name);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            fs::write(path, b"x").unwrap();
        }
        dir
    }

    #[test]
    fn accepts_exact_manifest() {
        let dir = fixture(&["a/b.txt", "c.txt"], &[]);
        assert!(verify_files(dir.path(), &set(&["a/b.txt", "c.txt"])).is_ok());
    }

    #[test]
    fn rejects_unknown_file() {
        let dir = fixture(&["a/b.txt", "c.txt", "unknown.txt"], &[]);
        assert!(verify_files(dir.path(), &set(&["a/b.txt", "c.txt"])).is_err());
    }

    #[test]
    fn rejects_extra_empty_directory() {
        let dir = fixture(&["c.txt"], &["extra"]);
        assert!(verify_files(dir.path(), &set(&["c.txt"])).is_err());
    }

    #[test]
    fn rejects_missing_file() {
        let dir = fixture(&["c.txt"], &[]);
        assert!(verify_files(dir.path(), &set(&["c.txt", "missing.txt"])).is_err());
    }

    #[test]
    fn rejects_conflicts_before_traversal() {
        let expected = set(&["a/b.txt", "A/b.txt", "a"]);
        assert!(verify_files(Path::new("missing-root"), &expected).is_err());
    }
}
