//! The owner-only folder beside the settings that git ignores
//! (`server.toml.connections-private/`), where connections keep what must
//! not be committed: Google grants, Telegram names.
use crate::config::ConfigStore;
use serde::Serialize;
use std::io::Write;
use std::path::{Path, PathBuf};

/// The file `name` in the private folder, when the settings have a file.
pub(super) fn path(store: &ConfigStore, name: &str) -> Option<PathBuf> {
    let settings = store.path()?;
    let mut private = settings.file_name()?.to_os_string();
    private.push(".connections-private");
    Some(settings.parent().unwrap_or(Path::new(".")).join(private).join(name))
}

/// Write `value` as JSON to `path` in the private folder, all at once: the
/// folder is made owner-only and ignored by git first.
pub(super) fn write(path: &Path, value: &impl Serialize) -> std::io::Result<()> {
    let dir = path.parent().expect("private directory");
    let mut mkdir = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        mkdir.mode(0o700);
    }
    mkdir.recursive(true).create(dir)?;
    std::fs::write(dir.join(".gitignore"), "*\n")?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer(&mut tmp, value)?;
    tmp.flush()?;
    tmp.as_file().sync_all()?;
    tmp.persist(path)?;
    Ok(())
}
