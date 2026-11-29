use super::{bare_io, TrigmarkLock};
use std::ffi::CString;
use std::fs;
use std::io::{self, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::symlink;
use std::path::Path;

const MARKER: &str = ".trigmark-migration-link";

fn kind(path: &Path) -> io::Result<Option<fs::FileType>> {
    match fs::symlink_metadata(path) {
        Ok(meta) => Ok(Some(meta.file_type())),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

fn pending(new: &Path) -> Result<bool, String> {
    let old = new.with_file_name("drift");
    let existing = kind(&old).map_err(|err| err.to_string())?;
    let target = kind(new).map_err(|err| err.to_string())?;
    let Some(existing) = existing else {
        return Ok(target.is_some_and(|entry| entry.is_dir())
            && fs::read_link(new.join(MARKER)).is_ok_and(|path| path == Path::new("trigmark")));
    };
    if existing.is_symlink()
        && fs::read_link(&old).is_ok_and(|path| path == Path::new("trigmark") || path == new)
        && target.is_some_and(|entry| entry.is_dir())
    {
        return Ok(false);
    }
    if target.is_some() {
        return Err(format!(
            "Both {} and {} exist. Move one aside before migrating.",
            old.display(),
            new.display()
        ));
    }
    if !existing.is_dir() {
        return Err(format!("Expected a directory at {}", old.display()));
    }
    Ok(true)
}

fn rename_directory(old: &Path, new: &Path) -> io::Result<()> {
    let from = CString::new(old.as_os_str().as_bytes())?;
    let to = CString::new(new.as_os_str().as_bytes())?;
    let rc = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            from.as_ptr(),
            libc::AT_FDCWD,
            to.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    if rc == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

pub fn migrate_dirs(
    state: &Path,
    config: &Path,
    data: &Path,
    dry_run: bool,
    out: &mut dyn Write,
) -> Result<bool, String> {
    let mut dirs = Vec::new();
    for path in [state, config, data] {
        if !dirs.contains(&path) && pending(path)? {
            dirs.push(path);
        }
    }
    for path in &dirs {
        writeln!(
            out,
            "Rename {} to {} and leave a drift link.",
            path.with_file_name("drift").display(),
            path.display()
        )
        .map_err(|e| e.to_string())?;
    }
    if dirs.is_empty() || dry_run {
        return Ok(!dirs.is_empty());
    }
    let legacy_state = state.with_file_name("drift");
    let lock_dir =
        if dirs.contains(&state) && kind(&legacy_state).map_err(|e| e.to_string())?.is_some() {
            &legacy_state
        } else {
            state
        };
    let mut lock = TrigmarkLock::take(lock_dir).map_err(|e| e.to_string())?;
    for new in dirs {
        if !pending(new)? {
            continue;
        }
        let old = new.with_file_name("drift");
        if kind(&old).map_err(|e| e.to_string())?.is_some() {
            let marker = old.join(MARKER);
            if !fs::read_link(&marker).is_ok_and(|path| path == Path::new("trigmark")) {
                symlink("trigmark", &marker).map_err(|err| bare_io(&marker, err).to_string())?;
            }
            rename_directory(&old, new).map_err(|err| bare_io(new, err).to_string())?;
            if new == state {
                lock.path = new.join("lock");
            }
        }
        symlink("trigmark", &old).map_err(|err| bare_io(&old, err).to_string())?;
        fs::remove_file(new.join(MARKER)).map_err(|err| bare_io(new, err).to_string())?;
    }
    Ok(true)
}
