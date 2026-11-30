//! A saved v1 URL is the only evidence of which scheme owned a host-only
//! account. Claim it before exposing any old data to an HTTP client.
use crate::Result;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};

pub(super) fn filename(account: &str) -> String {
    format!("{:x}", Sha256::digest(account.as_bytes()))
}

pub(crate) fn spaces(root: &Path, account: &str) -> PathBuf {
    root.join("spaces-v2").join(filename(account))
}

pub(super) fn token_file(root: &Path, account: &str) -> PathBuf {
    root.join("tokens-v2").join(filename(account))
}

fn exists(path: &Path) -> Result<bool> {
    path.try_exists()
        .map_err(|e| format!("{}: {e}", path.display()))
}

fn receipt(root: &Path, name: &str) -> PathBuf {
    // The receipt and the old encoded filename are on the same volume. Their
    // names compare the same way on both case-sensitive and case-insensitive disks.
    root.join("gateway-owners-v2").join("names").join(name)
}

fn owner(path: &Path) -> Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(value) if crate::gateway_identity(&value).as_deref() == Ok(value.as_str()) => {
            Ok(Some(value))
        }
        Ok(_) => Err(format!(
            "Invalid gateway ownership record at {}",
            path.display()
        )),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

// A lock and an atomic, immutable receipt prevent two profiles or processes
// from assigning the same old record to opposite transports. A process that
// exits halfway releases the lock; the same owner can finish on the next run.
pub(super) fn with_owner(
    root: &Path,
    name: &str,
    account: &str,
    adopt: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let claims = root.join("gateway-owners-v2");
    fs::create_dir_all(&claims).map_err(|e| e.to_string())?;
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(claims.join(".lock"))
        .map_err(|e| e.to_string())?;
    lock.lock().map_err(|e| e.to_string())?;
    let receipt = receipt(root, name);
    match owner(&receipt)? {
        Some(owner) if owner != account => return Ok(()),
        Some(_) => {}
        None => {
            write_private(&receipt, account.as_bytes(), false)?;
            if owner(&receipt)?.as_deref() != Some(account) {
                return Err(format!(
                    "Could not confirm gateway ownership at {}",
                    receipt.display()
                ));
            }
        }
    }
    adopt()
}

pub(super) fn write_private(path: &Path, bytes: &[u8], replace: bool) -> Result<()> {
    let dir = path.parent().ok_or("Missing parent directory")?;
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    // NamedTempFile is 0600. Publish only complete tokens, including when
    // pairing races with an upgrade importing an older credential.
    let mut temp = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
    temp.write_all(bytes)
        .and_then(|_| temp.as_file().sync_all())
        .map_err(|e| e.to_string())?;
    let wrote = if replace {
        temp.persist(path)
    } else {
        temp.persist_noclobber(path)
    };
    match wrote {
        Ok(_) => {
            fs::File::open(dir)
                .and_then(|d| d.sync_all())
                .map_err(|e| e.to_string())?;
        }
        Err(e) if !replace && e.error.kind() == ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e.error.to_string()),
    }
    Ok(())
}

fn adopt_token(from: &Path, to: &Path) -> Result<()> {
    if exists(to)? {
        return Ok(());
    }
    match fs::read_to_string(from) {
        Ok(token) if !token.trim().is_empty() => write_private(to, token.trim().as_bytes(), false),
        Ok(_) => Ok(()),
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::InvalidData) => Ok(()),
        Err(e) => Err(format!("{}: {e}", from.display())),
    }
}

fn link_replicas(root: &Path, old: &Path, account: &str) -> Result<()> {
    if !exists(old)? {
        return Ok(());
    }
    let to = spaces(root, account);
    let parent = to.parent().expect("gateway directory");
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    // Keep pending edits and locks in one physical replica, including if an
    // older client still has it open. The relative link survives iOS container moves.
    let relative = Path::new("..")
        .join("spaces")
        .join(old.file_name().ok_or("Missing legacy replica name")?);
    match std::os::unix::fs::symlink(relative, &to) {
        Ok(()) => fs::File::open(parent)
            .and_then(|d| d.sync_all())
            .map_err(|e| e.to_string()),
        Err(e) if e.kind() == ErrorKind::AlreadyExists => {
            let existing = fs::canonicalize(&to).map_err(|e| e.to_string())?;
            if existing == fs::canonicalize(old).map_err(|e| e.to_string())? {
                Ok(())
            } else {
                Err(format!(
                    "Two offline gateway folders exist. Preserve both before recovery: {} and {}",
                    old.display(),
                    to.display()
                ))
            }
        }
        Err(e) => Err(format!("{}: {e}", to.display())),
    }
}

pub(super) fn can_recover(root: &Path, old: &str, account: &str) -> Result<bool> {
    let segment = crate::space::safe_dir_segment(old)?;
    if segment.len() > 255 {
        return Ok(false);
    }
    let token = format!("token-{segment}");
    let previous = root.join("spaces").join(&segment);
    let has_spaces = exists(&previous)?;
    let has_token = token.len() <= 255 && exists(&root.join(token))?;
    if !has_spaces && !has_token {
        return Ok(false);
    }
    match owner(&receipt(root, &segment))? {
        None => Ok(true),
        Some(owner) if owner != account => Ok(false),
        // Retry an interrupted adoption. Two independently edited replicas
        // are left intact and reported by link_replicas.
        Some(_) => Ok((has_spaces
            && fs::canonicalize(spaces(root, account)).ok() != fs::canonicalize(previous).ok())
            || (has_token && !exists(&token_file(root, account))?)),
    }
}

/// The earlier replica and this URL's own, when both exist apart: recovery
/// would stop at `link_replicas` to keep both copies, so the apps name the
/// two folders instead of offering it.
pub(super) fn recovery_conflict(root: &Path, old: &str, account: &str) -> Result<Option<(PathBuf, PathBuf)>> {
    if !can_recover(root, old, account)? {
        return Ok(None);
    }
    let previous = root.join("spaces").join(crate::space::safe_dir_segment(old)?);
    let to = spaces(root, account);
    // A dangling link counts too: `link_replicas` cannot replace it either.
    if !exists(&previous)? || to.symlink_metadata().is_err() {
        return Ok(None);
    }
    let same = fs::canonicalize(&to)
        .ok()
        .zip(fs::canonicalize(&previous).ok())
        .is_some_and(|(to, previous)| to == previous);
    Ok((!same).then_some((previous, to)))
}

pub(super) fn confirm_owner(root: &Path, old: &str, account: &str) -> Result<()> {
    let segment = crate::space::safe_dir_segment(old)?;
    if can_recover(root, old, account)? {
        with_owner(root, &segment, account, || Ok(()))?;
        if owner(&receipt(root, &segment))?.as_deref() == Some(account) {
            return Ok(());
        }
    }
    Err("There is no earlier device data available for this gateway.".into())
}

pub(super) fn migrate_files(root: &Path, margin: &Path, old: &str, account: &str) -> Result<()> {
    let segment = crate::space::safe_dir_segment(old)?;
    // Legacy Apple filenames were percent-encoded ASCII in a single component.
    // Longer names could never have been created on these filesystems.
    if segment.len() > 255 {
        return Ok(());
    }
    let replicas = root.join("spaces").join(&segment);
    let old_name = format!("token-{segment}");
    let local = root.join(&old_name);
    let to = token_file(root, account);
    let can_have_token = old_name.len() <= 255;
    let has_token = can_have_token && exists(&local)?;
    if exists(&replicas)? || has_token {
        with_owner(root, &segment, account, || {
            link_replicas(root, &replicas, account)?;
            if has_token {
                adopt_token(&local, &to)?;
            }
            Ok(())
        })?;
    }
    if can_have_token {
        let old_margin = margin.join(&old_name);
        if exists(&old_margin)? {
            // Claim the shared Margin fallback even if Osom already has the
            // pairing. Another profile must not adopt it for a different URL.
            with_owner(margin, &segment, account, || adopt_token(&old_margin, &to))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encode;

    #[test]
    fn legacy_claims_follow_the_filesystems_case_sensitivity() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let upper = "box/Family";
        let lower = "box/family";
        let path = |old: &str| root.join("spaces").join(encode(old));
        fs::create_dir_all(path(upper)).unwrap();
        let distinct = match fs::create_dir(path(lower)) {
            Ok(()) => true,
            Err(e) if e.kind() == ErrorKind::AlreadyExists => false,
            Err(e) => panic!("{e}"),
        };
        let margin = root.join("margin");
        migrate_files(root, &margin, upper, "https://box/Family").unwrap();
        migrate_files(root, &margin, lower, "https://box/family").unwrap();
        assert!(spaces(root, "https://box/Family").exists());
        assert_eq!(spaces(root, "https://box/family").exists(), distinct);
    }

    #[test]
    fn only_the_recorded_transport_inherits_pairing_index_and_pending_edits() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("osom");
        let margin = dir.path().join("margin");
        let old = "HOME.test:443";
        let https = "https://home.test";
        let http = "http://home.test:443";
        let replica = root.join("spaces").join(encode(old));
        fs::create_dir_all(replica.join("family/outbox")).unwrap();
        fs::write(replica.join("index.json"), b"old index").unwrap();
        fs::write(replica.join("family/outbox/edit"), b"offline edit").unwrap();
        fs::write(
            root.join(format!("token-{}", encode(old))),
            b"previous pairing",
        )
        .unwrap();

        migrate_files(&root, &margin, old, https).unwrap();
        migrate_files(&root, &margin, old, http).unwrap();
        assert_eq!(
            fs::read(token_file(&root, https)).unwrap(),
            b"previous pairing"
        );
        assert!(!token_file(&root, http).exists());
        assert!(!spaces(&root, http).exists());
        let adopted = spaces(&root, https);
        assert_eq!(fs::read(adopted.join("index.json")).unwrap(), b"old index");
        assert_eq!(
            fs::read(adopted.join("family/outbox/edit")).unwrap(),
            b"offline edit"
        );
        fs::write(adopted.join("family/outbox/edit"), b"still the same outbox").unwrap();
        assert_eq!(
            fs::read(replica.join("family/outbox/edit")).unwrap(),
            b"still the same outbox"
        );

        write_private(&token_file(&root, https), b"new pairing", true).unwrap();
        migrate_files(&root, &margin, old, https).unwrap();
        assert_eq!(fs::read(token_file(&root, https)).unwrap(), b"new pairing");

        let alternate = root.join("spaces").join("other");
        fs::create_dir_all(&alternate).unwrap();
        let next = spaces(&root, "http://other");
        fs::create_dir_all(&next).unwrap();
        fs::write(next.join("new-edit"), b"local").unwrap();
        assert!(migrate_files(&root, &margin, "other", "http://other").is_err());
        assert!(alternate.exists());
        assert_eq!(fs::read(next.join("new-edit")).unwrap(), b"local");
    }

    #[test]
    fn recovery_is_not_offered_over_a_replica_the_new_url_already_has() {
        let dir = tempfile::tempdir().unwrap();
        let (root, margin) = (dir.path().join("osom"), dir.path().join("margin"));
        let (old, account) = ("box", "https://box");
        let earlier = root.join("spaces").join(encode(old));
        fs::create_dir_all(earlier.join("family/outbox")).unwrap();
        assert!(can_recover(&root, old, account).unwrap());
        assert_eq!(recovery_conflict(&root, old, account).unwrap(), None, "nothing in the way yet");

        // Pairing again first gives the URL its own replica.
        let own = spaces(&root, account);
        fs::create_dir_all(&own).unwrap();
        fs::write(own.join("index.json"), b"[]").unwrap();
        assert_eq!(recovery_conflict(&root, old, account).unwrap(), Some((earlier.clone(), own.clone())));
        assert!(migrate_files(&root, &margin, old, account).is_err(), "recovery keeps both copies");

        // Once the URL's replica is the earlier one, there is nothing to report.
        fs::remove_dir_all(&own).unwrap();
        migrate_files(&root, &margin, old, account).unwrap();
        assert_eq!(recovery_conflict(&root, old, account).unwrap(), None);
    }

    #[test]
    fn competing_claims_and_retries_keep_one_owner_across_profiles() {
        let dir = tempfile::tempdir().unwrap();
        let margin = dir.path().join("margin");
        fs::create_dir(&margin).unwrap();
        fs::write(margin.join("token-box"), b"fixture").unwrap();
        let roots = [dir.path().join("one"), dir.path().join("two")];
        let accounts = ["http://box", "https://box"];
        std::thread::scope(|scope| {
            for (root, account) in roots.iter().zip(accounts) {
                let margin = &margin;
                scope.spawn(move || migrate_files(root, margin, "box", account).unwrap());
            }
        });
        let mut claimed = 0;
        for (root, account) in roots.iter().zip(accounts) {
            migrate_files(root, &margin, "box", account).unwrap();
            if token_file(root, account).exists() {
                claimed += 1;
            }
        }
        assert_eq!(claimed, 1);

        fs::write(margin.join("token-duplicate"), b"shared").unwrap();
        fs::create_dir_all(&roots[0]).unwrap();
        fs::write(roots[0].join("token-duplicate"), b"local").unwrap();
        migrate_files(&roots[0], &margin, "duplicate", "https://duplicate").unwrap();
        migrate_files(&roots[1], &margin, "duplicate", "http://duplicate").unwrap();
        assert!(!token_file(&roots[1], "http://duplicate").exists());
        assert_eq!(
            fs::read(token_file(&roots[0], "https://duplicate")).unwrap(),
            b"local"
        );

        let root = dir.path().join("interrupted");
        assert!(with_owner(&root, "name", "http://name", || Err("interrupted".into())).is_err());
        with_owner(&root, "name", "https://name", || {
            panic!("reassigned a partial migration")
        })
        .unwrap();
        with_owner(&root, "name", "http://name", || Ok(())).unwrap();
    }
}
