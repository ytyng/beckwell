// Puts an image pasted or dropped into a chat tab in tmp and returns its path
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::ipc::{InvokeBody, Request};

// Formats that Claude Code's Read can read as images
const IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "gif", "webp"];
static COUNTER: AtomicU64 = AtomicU64::new(0);

// Lowercase extension. None if it is not an image
pub fn image_extension(path: &Path) -> Option<String> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    IMAGE_EXTENSIONS.contains(&extension.as_str()).then_some(extension)
}

fn attachments_dir() -> PathBuf {
    std::env::temp_dir().join("beckwell").join("attachments")
}

// Creates one level of the storage location with permissions only we can read. If it already
// exists, checks that it is not a symlink and that it is ours, and closes it if its permissions let
// others see it (so that, where temp_dir is shared, we don't use a directory someone else prepared
// first)
fn ensure_private_dir(dir: &Path) -> Result<(), String> {
    match std::fs::symlink_metadata(dir) {
        Ok(metadata) => {
            if !metadata.file_type().is_dir() {
                return Err(format!("{} is not a directory", dir.display()));
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::{MetadataExt, PermissionsExt};
                if metadata.uid() != unsafe { libc::geteuid() } {
                    return Err(format!("{} is owned by another user", dir.display()));
                }
                if metadata.mode() & 0o077 != 0 {
                    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
                        .map_err(|e| format!("Failed to restrict {}: {}", dir.display(), e))?;
                }
            }
            Ok(())
        }
        Err(_) => {
            #[cfg_attr(not(unix), allow(unused_mut))]
            let mut builder = std::fs::DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            builder.create(dir).map_err(|e| format!("Failed to create {}: {}", dir.display(), e))
        }
    }
}

// Checks the two levels under temp_dir (beckwell / attachments) in turn. A recursive create_dir_all
// cannot check the parents
fn ensure_dir(dir: &Path) -> Result<(), String> {
    let parent = dir.parent().ok_or_else(|| format!("{} has no parent", dir.display()))?;
    ensure_private_dir(parent)?;
    ensure_private_dir(dir)
}

// Names don't collide even if the same process creates several in the same millisecond. Existing
// names (symlinks included) are not opened; only creating a new file is allowed
fn create_file(dir: &Path, extension: &str) -> Result<(PathBuf, std::fs::File), String> {
    ensure_dir(dir)?;
    let millis = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let serial = COUNTER.fetch_add(1, Ordering::Relaxed);
    let path = dir.join(format!("{}-{}-{}.{}", millis, std::process::id(), serial, extension));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(&path).map_err(|e| format!("Failed to create {}: {}", path.display(), e))?;
    Ok((path, file))
}

fn write_image(dir: &Path, extension: &str, bytes: &[u8]) -> Result<String, String> {
    let (path, mut file) = create_file(dir, extension)?;
    file.write_all(bytes).map_err(|e| format!("Failed to write {}: {}", path.display(), e))?;
    Ok(path.to_string_lossy().into_owned())
}

fn save_bytes(dir: &Path, extension: &str, bytes: &[u8]) -> Result<String, String> {
    if !IMAGE_EXTENSIONS.contains(&extension) {
        return Err(format!("Unsupported image type: {}", extension));
    }
    if bytes.is_empty() {
        return Err("The image is empty".to_string());
    }
    write_image(dir, extension, bytes)
}

// A dropped file is not read in whole but streamed to the opened destination (so a large file
// doesn't use up memory)
fn copy_image(dir: &Path, source: &Path) -> Result<String, String> {
    let extension = image_extension(source).ok_or_else(|| format!("Not an image: {}", source.display()))?;
    let mut input = std::fs::File::open(source).map_err(|e| format!("Failed to read {}: {}", source.display(), e))?;
    let metadata = input.metadata().map_err(|e| format!("Failed to read {}: {}", source.display(), e))?;
    if !metadata.is_file() || metadata.len() == 0 {
        return Err(format!("{} is not a readable image file", source.display()));
    }
    let (path, mut file) = create_file(dir, &extension)?;
    std::io::copy(&mut input, &mut file).map_err(|e| format!("Failed to copy {}: {}", source.display(), e))?;
    Ok(path.to_string_lossy().into_owned())
}

// A pasted image. The content is the raw body and the format is the x-extension header (no detour
// through base64 in JSON).
// Synchronous commands run on the main thread and freeze the screen, so mark it async to run it on
// another thread
#[tauri::command(async)]
pub fn save_attachment(request: Request<'_>) -> Result<String, String> {
    let extension = request
        .headers()
        .get("x-extension")
        .and_then(|value| value.to_str().ok())
        .ok_or("Missing x-extension header")?
        .to_ascii_lowercase();
    let bytes = match request.body() {
        InvokeBody::Raw(bytes) => bytes,
        InvokeBody::Json(_) => return Err("Expected a binary body".to_string()),
    };
    save_bytes(&attachments_dir(), &extension, bytes)
}

// A dropped image file. Copies it to tmp and returns that path (on another thread so copying a
// large file doesn't freeze the screen)
#[tauri::command(async)]
pub fn import_attachment(path: String) -> Result<String, String> {
    copy_image(&attachments_dir(), Path::new(&path))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("beckwell-attachments-{}-{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn image_extension_is_lowercased_and_limited_to_images() {
        assert_eq!(image_extension(Path::new("/a/b.PNG")), Some("png".to_string()));
        assert_eq!(image_extension(Path::new("/a/b.jpeg")), Some("jpeg".to_string()));
        assert_eq!(image_extension(Path::new("/a/b.txt")), None);
        assert_eq!(image_extension(Path::new("/a/noext")), None);
    }

    #[test]
    fn save_bytes_writes_a_unique_file_in_the_directory() {
        // Arrange
        let dir = fixture("save");

        // Act
        let first = save_bytes(&dir, "png", b"abc").unwrap();
        let second = save_bytes(&dir, "png", b"def").unwrap();

        // Assert
        assert_ne!(first, second);
        assert!(Path::new(&first).starts_with(&dir));
        assert!(first.ends_with(".png"));
        assert_eq!(std::fs::read(&first).unwrap(), b"abc");
        assert_eq!(std::fs::read(&second).unwrap(), b"def");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_bytes_rejects_unknown_types_and_empty_data() {
        let dir = fixture("reject");
        assert!(save_bytes(&dir, "svg", b"<svg/>").is_err());
        assert!(save_bytes(&dir, "png", b"").is_err());
        assert!(!dir.exists());
    }

    #[cfg(unix)]
    #[test]
    fn directories_and_files_are_created_private() {
        use std::os::unix::fs::PermissionsExt;
        // Arrange
        let root = fixture("private");
        let dir = root.join("attachments");

        // Act
        let path = save_bytes(&dir, "png", b"abc").unwrap();

        // Assert
        assert_eq!(std::fs::metadata(&root).unwrap().permissions().mode() & 0o777, 0o700);
        assert_eq!(std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn existing_directories_are_closed_to_others_and_symlinks_are_rejected() {
        use std::os::unix::fs::PermissionsExt;
        // Arrange: the parent already exists with permissions that let others see it
        let root = fixture("existing");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o755)).unwrap();

        // Act
        save_bytes(&root.join("attachments"), "png", b"abc").unwrap();

        // Assert: it is closed to permissions for us only
        assert_eq!(std::fs::metadata(&root).unwrap().permissions().mode() & 0o777, 0o700);
        // Not used if the parent, or the storage location itself, is a symlink
        let elsewhere = fixture("existing-target");
        std::fs::create_dir_all(&elsewhere).unwrap();
        let linked_parent = fixture("existing-link");
        std::os::unix::fs::symlink(&elsewhere, &linked_parent).unwrap();
        assert!(save_bytes(&linked_parent.join("attachments"), "png", b"abc").is_err());
        std::os::unix::fs::symlink(&elsewhere, root.join("linked")).unwrap();
        assert!(save_bytes(&root.join("linked"), "png", b"abc").is_err());
        let _ = std::fs::remove_file(&linked_parent);
        let _ = std::fs::remove_dir_all(&elsewhere);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn copy_image_copies_only_images() {
        // Arrange
        let dir = fixture("copy");
        std::fs::create_dir_all(&dir).unwrap();
        let image = dir.join("source.JPG");
        std::fs::write(&image, b"jpg").unwrap();
        let text = dir.join("source.txt");
        std::fs::write(&text, b"txt").unwrap();
        let empty = dir.join("empty.png");
        std::fs::write(&empty, b"").unwrap();
        let target = dir.join("out");

        // Act
        let copied = copy_image(&target, &image).unwrap();

        // Assert
        assert!(copied.ends_with(".jpg"));
        assert_eq!(std::fs::read(&copied).unwrap(), b"jpg");
        assert!(copy_image(&target, &text).is_err());
        assert!(copy_image(&target, &empty).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
