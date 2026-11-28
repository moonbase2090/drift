use std::fs;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Path, PathBuf};

use tempfile::TempDir;

use crate::error::Error;
use crate::tree::check_rel;

#[derive(Debug)]
enum Node {
    Bytes { bytes: Vec<u8>, mode: Option<u32> },
    Link { target: String },
}

#[derive(Debug, Default)]
pub struct RootBuilder {
    files: Vec<(PathBuf, Node)>,
}

impl RootBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn file(
        &mut self,
        path: impl Into<PathBuf>,
        bytes: impl AsRef<[u8]>,
    ) -> Result<&mut Self, Error> {
        self.insert(
            path,
            Node::Bytes {
                bytes: bytes.as_ref().to_vec(),
                mode: None,
            },
        )
    }

    pub fn file_with_mode(
        &mut self,
        path: impl Into<PathBuf>,
        bytes: impl AsRef<[u8]>,
        mode: u32,
    ) -> Result<&mut Self, Error> {
        self.insert(
            path,
            Node::Bytes {
                bytes: bytes.as_ref().to_vec(),
                mode: Some(mode),
            },
        )
    }

    pub fn link(
        &mut self,
        path: impl Into<PathBuf>,
        target: impl Into<String>,
    ) -> Result<&mut Self, Error> {
        self.insert(
            path,
            Node::Link {
                target: target.into(),
            },
        )
    }

    fn insert(&mut self, path: impl Into<PathBuf>, node: Node) -> Result<&mut Self, Error> {
        let path = path.into();
        check_rel(&path)?;
        if self.files.iter().any(|(existing, _)| existing == &path) {
            return Err(Error::message(&path, "duplicate fixture path"));
        }
        self.files.push((path, node));
        Ok(self)
    }

    pub fn materialize(&self) -> Result<MaterializedRoot, Error> {
        let dir = TempDir::new().map_err(|source| Error::io("root", source))?;
        for (path, node) in &self.files {
            let dest = dir.path().join(path);
            if !dest.starts_with(dir.path()) {
                return Err(Error::message(&dest, "path is outside the tree"));
            }
            let parent = dest
                .parent()
                .ok_or_else(|| Error::message(&dest, "path is outside the tree"))?;
            crate::tree::ensure_real_dir(dir.path(), parent)?;
            if crate::tree::is_symlink(&dest)? {
                return Err(Error::message(&dest, "refusing to follow a symlink"));
            }
            match node {
                Node::Bytes { bytes, mode } => {
                    fs::write(&dest, bytes).map_err(|source| Error::io(&dest, source))?;
                    if let Some(mode) = mode {
                        fs::set_permissions(&dest, fs::Permissions::from_mode(*mode))
                            .map_err(|source| Error::io(&dest, source))?;
                    }
                }
                Node::Link { target } => {
                    symlink(target, &dest).map_err(|source| Error::io(&dest, source))?;
                }
            }
        }
        Ok(MaterializedRoot { dir })
    }
}

pub struct MaterializedRoot {
    dir: TempDir,
}

impl MaterializedRoot {
    pub fn path(&self) -> &Path {
        self.dir.path()
    }

    pub fn put(&self, rel: &str, bytes: &[u8]) -> Result<(), Error> {
        let rel = Path::new(rel);
        check_rel(rel)?;
        let dest = self.dir.path().join(rel);
        let parent = dest
            .parent()
            .ok_or_else(|| Error::message(&dest, "path is outside the tree"))?;
        crate::tree::ensure_real_dir(self.dir.path(), parent)?;
        if crate::tree::is_symlink(&dest)? {
            return Err(Error::message(&dest, "refusing to follow a symlink"));
        }
        fs::write(&dest, bytes).map_err(|source| Error::io(&dest, source))
    }

    pub fn point_link(&self, rel: &str, target: &str) -> Result<(), Error> {
        check_rel(Path::new(rel))?;
        check_rel(Path::new(target))?;
        let dst = self.dir.path().join(rel);
        let parent = dst
            .parent()
            .ok_or_else(|| Error::message(&dst, "missing parent"))?;
        crate::tree::ensure_real_dir(self.dir.path(), parent)?;
        let staging = tempfile::tempdir_in(parent).map_err(|err| Error::io(parent, err))?;
        let link = staging.path().join("link");
        symlink(self.dir.path().join(target), &link).map_err(|err| Error::io(&link, err))?;
        fs::rename(&link, &dst).map_err(|err| Error::io(&dst, err))
    }

    pub fn discard_file(&self, rel: &str) -> Result<(), Error> {
        let rel = Path::new(rel);
        check_rel(rel)?;
        let mut parent = self.dir.path().to_path_buf();
        for component in rel.parent().unwrap_or_else(|| Path::new("")).components() {
            parent.push(component);
            let metadata =
                fs::symlink_metadata(&parent).map_err(|source| Error::io(&parent, source))?;
            if metadata.file_type().is_symlink() || !metadata.is_dir() {
                return Err(Error::message(&parent, "parent is not a real directory"));
            }
        }
        let dest = self.dir.path().join(rel);
        fs::remove_file(&dest).map_err(|source| Error::io(&dest, source))
    }

    pub fn overwrite(&self, rel: &str, bytes: impl AsRef<[u8]>) -> Result<(), Error> {
        check_rel(Path::new(rel))?;
        let dest = self.dir.path().join(rel);
        fs::write(&dest, bytes).map_err(|source| Error::io(&dest, source))
    }
}

impl std::fmt::Debug for MaterializedRoot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MaterializedRoot")
            .field("path", &self.dir.path())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dynamic_files_create_parents_and_cannot_write_or_remove_through_links() {
        let outside = tempfile::tempdir().unwrap();
        let victim = outside.path().join("victim");
        fs::write(&victim, b"outside").unwrap();
        let root = RootBuilder::new()
            .link("link", outside.path().to_str().unwrap())
            .unwrap()
            .link("file-link", victim.to_str().unwrap())
            .unwrap()
            .materialize()
            .unwrap();
        root.put("nested/deeper/file", b"first").unwrap();
        root.put("nested/deeper/file", b"second").unwrap();
        assert_eq!(
            fs::read(root.path().join("nested/deeper/file")).unwrap(),
            b"second"
        );
        root.discard_file("nested/deeper/file").unwrap();
        assert!(!root.path().join("nested/deeper/file").exists());
        for path in ["../escape", "/absolute", "link/victim"] {
            assert!(root.put(path, b"bad").is_err(), "{path}");
            assert!(root.discard_file(path).is_err(), "{path}");
        }
        assert!(root.put("link", b"bad").is_err());
        assert!(root.put("file-link", b"bad").is_err());
        root.discard_file("link").unwrap();
        root.discard_file("file-link").unwrap();
        assert_eq!(fs::read(victim).unwrap(), b"outside");
    }

    #[test]
    fn overwrite_replaces_an_existing_file_and_rejects_escape() {
        let tree = RootBuilder::new()
            .file("a/b", b"one\n")
            .unwrap()
            .materialize()
            .unwrap();
        tree.overwrite("a/b", b"two\n").unwrap();
        assert_eq!(fs::read(tree.path().join("a/b")).unwrap(), b"two\n");
        assert!(tree.overwrite("../escape", b"x").is_err());
        assert!(tree.overwrite("a/missing/deeper", b"x").is_err());
        assert!(!tree.path().join("escape").exists());
    }

    #[test]
    fn writes_bytes_under_the_root_and_rejects_escape() {
        let tree = RootBuilder::new()
            .file("var/lib/pacman/local/pkg/desc", b"name\n")
            .unwrap()
            .materialize()
            .unwrap();
        let got = fs::read(tree.path().join("var/lib/pacman/local/pkg/desc")).unwrap();
        assert_eq!(got, b"name\n");
        assert!(RootBuilder::new().file("../x", b"z").is_err());
        assert!(RootBuilder::new().file("/abs", b"z").is_err());
        assert!(RootBuilder::new()
            .file("a", b"1")
            .unwrap()
            .file("a", b"2")
            .is_err());
        let linked = RootBuilder::new()
            .link("home/.config/hypr/a.lua", "../elsewhere/a.lua")
            .unwrap()
            .file_with_mode("home/.config/secret", b"no\n", 0)
            .unwrap()
            .materialize()
            .unwrap();
        assert_eq!(
            fs::read_link(linked.path().join("home/.config/hypr/a.lua")).unwrap(),
            std::path::PathBuf::from("../elsewhere/a.lua")
        );
        assert!(fs::read(linked.path().join("home/.config/secret")).is_err());
    }

    #[test]
    fn a_link_ancestor_cannot_escape_the_root() {
        let outside = tempfile::tempdir().unwrap();
        let victim = outside.path().join("victim");
        fs::write(&victim, b"original").unwrap();
        let target = outside
            .path()
            .to_str()
            .expect("temporary path is utf-8")
            .to_string();
        let error = RootBuilder::new()
            .link("a", target)
            .unwrap()
            .file("a/victim", b"overwritten")
            .unwrap()
            .materialize()
            .unwrap_err();
        assert!(
            error.to_string().contains("refusing to follow a symlink"),
            "{error}"
        );
        assert_eq!(fs::read(&victim).unwrap(), b"original");
    }
}
