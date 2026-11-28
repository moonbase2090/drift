use trigmark_apply::snapshot_templates;
use trigmark_source::{env_path, read_package, ReadPaths};

pub fn parse(args: &[String]) -> Result<(), String> {
    if args.len() == 1 && args[0] == "--pre" {
        Ok(())
    } else {
        Err("usage: trigmark snapshot --pre".to_string())
    }
}

pub fn run() -> Result<(), String> {
    let paths = crate::scan::paths_from_env();
    let registry = crate::scan::load_registry(&paths)?;
    let root = env_path(&["TRIGMARK_PACMAN_ROOT"]).unwrap_or_else(trigmark_source::system_root);
    let package = ReadPaths::new(root, &paths.source.package.omarchy_path);
    let installed = read_package(&package).map_err(|error| error.to_string())?;
    let snapshots = env_path(&["TRIGMARK_SNAPSHOT_DIR", "DRIFT_SNAPSHOT_DIR"])
        .unwrap_or_else(|| trigmark_source::system_path("/var/lib/trigmark/snapshots"));
    snapshot_templates(
        &registry,
        &paths.source.package.omarchy_path,
        &snapshots,
        &installed.version,
    )
    .map(|_| ())
    .map_err(|error| error.to_string())
}
