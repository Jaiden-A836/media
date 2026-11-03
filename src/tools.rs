//! Discovery of optional external media tools.

use std::path::PathBuf;

pub fn find_tool(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let names = if cfg!(windows) {
        vec![format!("{name}.exe"), name.to_string()]
    } else {
        vec![name.to_string()]
    };
    for dir in std::env::split_paths(&path) {
        for candidate in &names {
            let path = dir.join(candidate);
            if path.is_file() {
                return Some(path);
            }
        }
    }
    None
}

pub fn ffmpeg() -> Option<PathBuf> {
    find_tool("ffmpeg")
}

pub fn ffprobe() -> Option<PathBuf> {
    find_tool("ffprobe")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_tool_is_absent() {
        assert!(find_tool("media-tool-that-does-not-exist").is_none());
    }
}
