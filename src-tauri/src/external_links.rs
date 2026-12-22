//! Open terminal hyperlinks in the system browser, allowing only http(s).

const MAX_URL_LEN: usize = 2048;

/// Accept only absolute http/https URLs with a plain host; reject control
/// characters, whitespace, quotes, and every other scheme (javascript:, file:).
pub(crate) fn is_safe_external_url(url: &str) -> bool {
    if url.is_empty() || url.len() > MAX_URL_LEN {
        return false;
    }
    if url.chars().any(|character| {
        character.is_control()
            || character.is_whitespace()
            || matches!(character, '"' | '\\' | '<' | '>')
    }) {
        return false;
    }
    let rest = if url
        .get(..8)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("https://"))
    {
        &url[8..]
    } else if url
        .get(..7)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("http://"))
    {
        &url[7..]
    } else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = authority.rsplit('@').next().unwrap_or("");
    let hostname = host.split(':').next().unwrap_or("");
    !hostname.is_empty()
        && hostname.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '.' | '-' | '_')
        })
}

fn browser_command(url: &str) -> Result<std::process::Command, String> {
    #[cfg(windows)]
    {
        let mut command = std::process::Command::new("rundll32");
        command.args(["url.dll,FileProtocolHandler", url]);
        Ok(command)
    }
    #[cfg(target_os = "macos")]
    {
        let mut command = std::process::Command::new("/usr/bin/open");
        command.arg(url);
        Ok(command)
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let mut command = std::process::Command::new("xdg-open");
        command.arg(url);
        Ok(command)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = url;
        Err("当前平台不支持打开外部链接".to_string())
    }
}

#[tauri::command]
pub async fn open_external_link(url: String) -> Result<(), String> {
    if !is_safe_external_url(&url) {
        return Err("只允许在系统浏览器中打开 http 或 https 链接".to_string());
    }
    let mut command = browser_command(&url)?;
    let mut child = command
        .spawn()
        .map_err(|error| format!("无法打开系统浏览器：{error}"))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::is_safe_external_url;

    #[test]
    fn http_and_https_urls_are_accepted() {
        assert!(is_safe_external_url("https://example.com/docs?q=1#top"));
        assert!(is_safe_external_url("http://localhost:3000/path"));
        assert!(is_safe_external_url("HTTPS://Example.COM/a"));
    }

    #[test]
    fn other_schemes_and_malformed_urls_are_rejected() {
        assert!(!is_safe_external_url("javascript:alert(1)"));
        assert!(!is_safe_external_url("file:///etc/passwd"));
        assert!(!is_safe_external_url("ftp://example.com/x"));
        assert!(!is_safe_external_url("https://"));
        assert!(!is_safe_external_url("https:///path"));
        assert!(!is_safe_external_url("https://exa mple.com"));
        assert!(!is_safe_external_url("https://example.com/\"onclick"));
        assert!(!is_safe_external_url(""));
        assert!(!is_safe_external_url("httpé://example.com"));
    }
}
