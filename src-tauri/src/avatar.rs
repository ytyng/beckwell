// The target's avatar (targets[].avatar). An http(s) URL or the path of a local image file
// (CYBERNEURA-DEV-1146)
//
// The file is read without taking a path from the frontend. The frontend passes only the target's
// name, and the paths read are limited to the ones written in config.yaml (we don't create a way
// for the WebView to read arbitrary files).
// The image read is returned as a data URL. Enabling the asset protocol would, depending on the
// scope settings, let the WebView read widely, so it is not used.
use base64::Engine;
use std::io::Read;
use std::path::PathBuf;

// Files larger than this are not read (enough for an icon, and it keeps a huge file pointed at by
// mistake out of the WebView)
pub const MAX_AVATAR_BYTES: u64 = 2 * 1024 * 1024;

// Extensions and MIME types. SVG is left out because it can contain scripts
const IMAGE_TYPES: &[(&str, &str)] = &[
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("gif", "image/gif"),
    ("webp", "image/webp"),
];

#[derive(Debug, Clone, PartialEq)]
pub enum Avatar {
    Url(String),
    File(PathBuf),
}

fn mime_for(path: &std::path::Path) -> Option<&'static str> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    IMAGE_TYPES.iter().find(|(e, _)| *e == extension).map(|(_, mime)| *mime)
}

// Interprets the value in config.yaml. label is the location of the setting shown in errors
// (targets.<name>.avatar)
pub fn parse(label: &str, value: &str) -> Result<Avatar, String> {
    let value = value.trim();
    if value.is_empty() {
        return Err(format!("{}: is empty", label));
    }
    let lower = value.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        // It goes straight into an img src, so values containing whitespace or control characters
        // are refused (safe as an attribute value, but wrong as a URL)
        if value.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(format!("{}: the URL must not contain spaces: {}", label, value));
        }
        return Ok(Avatar::Url(value.to_string()));
    }
    if value.contains("://") {
        return Err(format!("{}: only http(s) URLs or local file paths are allowed: {}", label, value));
    }
    let path = PathBuf::from(crate::target::expand_home(value));
    if !path.is_absolute() {
        return Err(format!("{}: use an absolute path or ~/...: {}", label, value));
    }
    if mime_for(&path).is_none() {
        return Err(format!("{}: the file must be png, jpg, gif or webp: {}", label, value));
    }
    Ok(Avatar::File(path))
}

// The string to put in an img src. A URL as is, a file as a data URL
pub fn image_source(avatar: &Avatar) -> Result<String, String> {
    match avatar {
        Avatar::Url(url) => Ok(url.clone()),
        Avatar::File(path) => {
            let mime = mime_for(path).ok_or_else(|| format!("Unsupported avatar file: {}", path.display()))?;
            let file = std::fs::File::open(path)
                .map_err(|e| format!("Failed to open the avatar {}: {}", path.display(), e))?;
            let metadata = file
                .metadata()
                .map_err(|e| format!("Failed to read the avatar {}: {}", path.display(), e))?;
            if !metadata.is_file() {
                return Err(format!("The avatar is not a file: {}", path.display()));
            }
            if metadata.len() > MAX_AVATAR_BYTES {
                return Err(format!(
                    "The avatar is larger than {} bytes: {}",
                    MAX_AVATAR_BYTES,
                    path.display()
                ));
            }
            // Also stop a file that grows after it is opened at the limit
            let mut bytes = Vec::new();
            file.take(MAX_AVATAR_BYTES + 1)
                .read_to_end(&mut bytes)
                .map_err(|e| format!("Failed to read the avatar {}: {}", path.display(), e))?;
            if bytes.len() as u64 > MAX_AVATAR_BYTES {
                return Err(format!(
                    "The avatar is larger than {} bytes: {}",
                    MAX_AVATAR_BYTES,
                    path.display()
                ));
            }
            Ok(format!(
                "data:{};base64,{}",
                mime,
                base64::engine::general_purpose::STANDARD.encode(&bytes)
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_urls_and_absolute_image_paths() {
        assert_eq!(
            parse("a", " https://example.com/york.png ").unwrap(),
            Avatar::Url("https://example.com/york.png".into())
        );
        assert_eq!(parse("a", "HTTP://example.com/x").unwrap(), Avatar::Url("HTTP://example.com/x".into()));
        let absolute = if cfg!(windows) { r"C:\icons\York.PNG" } else { "/icons/York.PNG" };
        assert_eq!(parse("a", absolute).unwrap(), Avatar::File(PathBuf::from(absolute)));
        match parse("a", "~/icons/york.webp").unwrap() {
            Avatar::File(path) => assert!(path.is_absolute() && path.ends_with("icons/york.webp")),
            other => panic!("unexpected {:?}", other),
        }
    }

    #[test]
    fn rejects_other_schemes_relative_paths_and_non_images() {
        for value in [
            "",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "icons/york.png",
            "/etc/passwd",
            "/icons/york.svg",
            "https://example.com/a b.png",
        ] {
            assert!(parse("targets.york.avatar", value).is_err(), "{:?} should be rejected", value);
        }
    }

    #[test]
    fn reads_a_file_as_a_data_url_and_refuses_large_files() {
        let dir = std::env::temp_dir().join(format!("beckwell-avatar-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();

        let small = dir.join("a.png");
        std::fs::write(&small, [0x89, b'P', b'N', b'G']).unwrap();
        assert_eq!(image_source(&Avatar::File(small)).unwrap(), "data:image/png;base64,iVBORw==");

        let large = dir.join("b.jpg");
        std::fs::write(&large, vec![0u8; MAX_AVATAR_BYTES as usize + 1]).unwrap();
        assert!(image_source(&Avatar::File(large)).is_err());

        assert!(image_source(&Avatar::File(dir.join("missing.png"))).is_err());
        assert_eq!(
            image_source(&Avatar::Url("https://example.com/y.png".into())).unwrap(),
            "https://example.com/y.png"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
