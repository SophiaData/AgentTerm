use super::*;

fn should_skip_search_dir(name: &str) -> bool {
    matches!(
        name,
        ".git" | "node_modules" | "target" | "dist" | ".next" | ".venv" | ".trash" | "build"
    )
}

fn is_symlink_or_reparse(path: &Path) -> bool {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return true;
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_type().is_symlink() || meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}

pub(crate) fn search_project_files_in_dir(
    root: &Path,
    raw_query: &str,
) -> Result<Vec<String>, String> {
    let clean_root = strip_windows_verbatim(root);
    if !clean_root.is_dir() {
        return Err("项目目录不存在或不可访问".to_string());
    }
    let query = raw_query.trim().to_ascii_lowercase();
    let mut queue: VecDeque<(PathBuf, usize)> = VecDeque::new();
    queue.push_back((clean_root.clone(), 0));
    let mut scanned = 0usize;
    let mut candidates: Vec<(u8, String)> = Vec::new();

    while let Some((dir, depth)) = queue.pop_front() {
        if scanned >= MAX_FILE_SEARCH_SCAN {
            break;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut children: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .collect();
        children.sort();

        for path in children {
            if scanned >= MAX_FILE_SEARCH_SCAN {
                break;
            }
            scanned += 1;
            if is_symlink_or_reparse(&path) {
                continue;
            }
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if path.is_dir() {
                if depth < MAX_FILE_SEARCH_DEPTH && !should_skip_search_dir(name) {
                    queue.push_back((path, depth + 1));
                }
                continue;
            }
            if !path.is_file() {
                continue;
            }
            let Ok(rel) = path.strip_prefix(&clean_root) else {
                continue;
            };
            let rel_str = rel.to_string_lossy().replace('\\', "/");
            if query.is_empty() {
                candidates.push((1, rel_str));
                continue;
            }
            let rel_lower = rel_str.to_ascii_lowercase();
            let base_lower = name.to_ascii_lowercase();
            if base_lower.starts_with(&query) {
                candidates.push((0, rel_str));
            } else if rel_lower.contains(&query) {
                candidates.push((1, rel_str));
            }
        }
    }

    candidates.sort_by(|left, right| left.0.cmp(&right.0).then_with(|| left.1.cmp(&right.1)));
    Ok(candidates
        .into_iter()
        .take(MAX_FILE_SEARCH_RESULTS)
        .map(|(_, path)| path)
        .collect())
}

#[cfg(test)]
