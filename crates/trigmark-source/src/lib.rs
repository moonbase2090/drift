mod bases;
mod catalog;
mod error;
mod inputs;
mod installed;
mod parse;
mod report;
mod resolve;

pub use bases::{
    base_path, ignored_path, read_base, read_ignored, read_reviewed_version, reviewed_version_path,
    trigmark_share, trigmark_state, BASES, IGNORED, REVIEWED_VERSION,
};
pub use catalog::{
    enumerate, is_backup_name, scan, BackupGroup, DirReader, Listing, SourcePaths, StdDirReader,
    Tracked,
};
pub use error::Error;
pub use inputs::{load_resolve_inputs, LoadedInputs};
pub use installed::{
    env_path, read_package, system_path, system_root, Check, InstalledPackage, ReadPaths, Template,
    Upgrade, DEFAULT_OMARCHY_PATH, PACKAGE_NAME,
};
pub use report::{build_file_diff, build_report, ScanPaths};
pub use resolve::{resolve_bases, BaseQuery, ResolvePaths, ResolvedBase};

pub fn crate_name() -> &'static str {
    env!("CARGO_PKG_NAME")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_its_name() {
        assert!(crate_name().starts_with("trigmark-"));
    }
}
