use std::fs::{self, File};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{symlink, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use trigmark_apply::{apply, ApplyError, FailAt, FileStep, Payload, Request, Roots};
use trigmark_core::{Action, Plan, PlannedFile};

const BEFORE: &str = "73cb3858a687a8494ca3323053016282f3dad39d42cf62ca4e79dda2aac7d9ac";
const AFTER: &str = "98ea6e4f216f2fb4b69fff9b3a44842c38686ca685f3f55dc48c5d3fb1107be4";

static TEMPS: AtomicU64 = AtomicU64::new(0);

struct Fixture {
    root: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let n = TEMPS.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("trigmark-apply-{nanos}-{n}"));
        fs::create_dir_all(root.join("live")).unwrap();
        fs::create_dir_all(root.join("state")).unwrap();
        fs::create_dir_all(root.join("runtime")).unwrap();
        fs::create_dir_all(root.join("pacman")).unwrap();
        Self { root }
    }

    fn roots(&self) -> Roots {
        Roots {
            live: self.root.join("live"),
            state: self.root.join("state"),
            omarchy_lock: self.root.join("runtime/omarchy-update.lock"),
            pacman_lock: self.root.join("pacman/db.lck"),
        }
    }

    fn live(&self, path: &str) -> PathBuf {
        self.root.join("live").join(path)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn planned(
    path: &str,
    before: Option<&str>,
    after: Option<&str>,
    mode: Option<u32>,
    backup: Option<&str>,
) -> PlannedFile {
    PlannedFile::new(path, Action::TakeUpstream, before, after, mode, backup).unwrap()
}

fn one_plan(file: PlannedFile, prune: &[&str]) -> Plan {
    Plan::new(
        "txn-7",
        "2026-04-02T00:00:00Z",
        "4.5.0-3",
        vec![file],
        prune,
    )
    .unwrap()
}

fn payload<'a>(path: &'a str, bytes: &'a [u8]) -> Payload<'a> {
    Payload {
        path,
        bytes,
        volatile: false,
        allow_volatile: false,
        allow_symlink: false,
    }
}

fn write_live(path: &Path, bytes: &[u8], mode: u32) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, bytes).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

fn mode_of(path: &Path) -> u32 {
    fs::symlink_metadata(path).unwrap().permissions().mode() & 0o777
}

fn apply_one(
    fix: &Fixture,
    plan: &Plan,
    bytes: &[u8],
) -> Result<trigmark_apply::ApplyReport, ApplyError> {
    let files = [payload("config/hypr/monitors.lua", bytes)];
    apply(
        &fix.roots(),
        &Request {
            plan,
            files: &files,
            fail_at: None,
        },
    )
}

#[test]
fn a_file_is_backed_up_and_replaced_without_following_links() {
    let fix = Fixture::new();
    let path = "config/hypr/monitors.lua";
    write_live(&fix.live(path), b"x\n", 0o644);
    let plan = one_plan(
        planned(
            path,
            Some(BEFORE),
            Some(AFTER),
            Some(0o640),
            Some("backups/txn-7/config/hypr/monitors.lua"),
        ),
        &[],
    );
    let report = apply_one(&fix, &plan, b"hi\n").unwrap();
    assert_eq!(report.applied, [path]);
    assert!(report.pruned.is_empty());
    assert_eq!(fs::read(fix.live(path)).unwrap(), b"hi\n");
    assert_eq!(mode_of(&fix.live(path)), 0o640);
    let backup = fix
        .root
        .join("state/backups/txn-7/config/hypr/monitors.lua");
    assert_eq!(fs::read(backup).unwrap(), b"x\n");
    let manifest = fs::read_to_string(fix.root.join("state/backups/txn-7/manifest.json")).unwrap();
    assert!(manifest.contains("txn-7"));
    assert!(manifest.contains(BEFORE));
    assert!(manifest.contains(AFTER));
    assert!(!fix.roots().state.join("lock").exists());
    assert!(!fix.root.join("state/backups/txn-7/pending.json").exists());
    assert!(leftovers(&fix.roots().live).is_empty());
}

#[test]
fn a_stale_file_refuses_the_whole_plan_before_anything_is_written() {
    let fix = Fixture::new();
    let first = "config/hypr/monitors.lua";
    let second = "config/hypr/looknfeel.lua";
    write_live(&fix.live(first), b"x\n", 0o640);
    write_live(&fix.live(second), b"x\n", 0o644);
    let plan = Plan::new(
        "txn-7",
        "2026-04-02T00:00:00Z",
        "4.5.0-3",
        vec![
            planned(first, Some(BEFORE), Some(AFTER), Some(0o600), None),
            planned(second, Some(AFTER), Some(BEFORE), Some(0o644), None),
        ],
        &[],
    )
    .unwrap();
    let files = [payload(first, b"hi\n"), payload(second, b"x\n")];
    let error = apply(
        &fix.roots(),
        &Request {
            plan: &plan,
            files: &files,
            fail_at: None,
        },
    )
    .unwrap_err();
    assert!(error.message.contains("stale hash"), "{}", error.message);
    assert!(error.applied.is_empty(), "{:?}", error.applied);
    assert_eq!(error.unapplied.len(), 2);
    assert!(error
        .unapplied
        .iter()
        .all(|file| file.reason.contains("stale hash")));
    assert_eq!(fs::read(fix.live(first)).unwrap(), b"x\n");
    assert_eq!(fs::read(fix.live(second)).unwrap(), b"x\n");
    assert!(!fix.root.join("state/backups/txn-7").exists());
}

#[test]
fn a_later_failure_restores_files_already_replaced() {
    let fix = Fixture::new();
    let first = "config/hypr/monitors.lua";
    let second = "config/hypr/looknfeel.lua";
    write_live(&fix.live(first), b"x\n", 0o640);
    write_live(&fix.live(second), b"x\n", 0o644);
    let plan = Plan::new(
        "txn-7",
        "2026-04-02T00:00:00Z",
        "4.5.0-3",
        vec![
            planned(first, Some(BEFORE), Some(AFTER), Some(0o600), None),
            planned(second, Some(BEFORE), Some(BEFORE), Some(0o644), None),
        ],
        &[],
    )
    .unwrap();
    let files = [payload(first, b"hi\n"), payload(second, b"x\n")];
    let error = apply(
        &fix.roots(),
        &Request {
            plan: &plan,
            files: &files,
            fail_at: Some(FailAt::File {
                index: 1,
                step: FileStep::Temp,
            }),
        },
    )
    .unwrap_err();
    assert!(error.message.contains("temp"), "{}", error.message);
    assert!(error.applied.is_empty(), "{:?}", error.applied);
    assert_eq!(error.unapplied.len(), 2);
    assert_eq!(error.unapplied[0].path, first);
    assert_eq!(error.unapplied[0].reason, "rolled back");
    assert_eq!(error.unapplied[1].path, second);
    assert!(error.unapplied[1].reason.contains("temp"));
    assert_eq!(fs::read(fix.live(first)).unwrap(), b"x\n");
    assert_eq!(mode_of(&fix.live(first)), 0o640);
    assert_eq!(fs::read(fix.live(second)).unwrap(), b"x\n");
    let backup = fix.root.join("state/backups/txn-7").join(first);
    assert_eq!(fs::read(&backup).unwrap(), b"x\n");
    let pending = fs::read_to_string(fix.root.join("state/backups/txn-7/pending.json")).unwrap();
    assert!(pending.contains(first));
    assert!(pending.contains(second));
    assert!(!fix.root.join("state/backups/txn-7/manifest.json").exists());
}

#[test]
fn a_wrong_after_hash_writes_nothing() {
    let fix = Fixture::new();
    let path = "config/hypr/monitors.lua";
    write_live(&fix.live(path), b"x\n", 0o644);
    let plan = one_plan(
        planned(path, Some(BEFORE), Some(BEFORE), Some(0o644), None),
        &[],
    );
    let error = apply_one(&fix, &plan, b"hi\n").unwrap_err();
    assert!(error.message.contains("SHA-256"), "{}", error.message);
    assert!(error.applied.is_empty());
    assert_eq!(error.unapplied[0].path, path);
    assert_eq!(fs::read(fix.live(path)).unwrap(), b"x\n");
}

#[test]
fn symlink_targets_and_volatile_files_are_refused_without_an_override() {
    let fix = Fixture::new();
    let outside = fix.root.join("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("victim"), b"original").unwrap();
    fs::create_dir_all(fix.live("config/hypr")).unwrap();
    symlink(outside.join("victim"), fix.live("config/hypr/monitors.lua")).unwrap();
    let path = "config/hypr/monitors.lua";
    let plan = one_plan(planned(path, None, Some(AFTER), Some(0o644), None), &[]);
    let error = apply_one(&fix, &plan, b"hi\n").unwrap_err();
    assert!(
        error.message.contains("refusing to follow a symlink"),
        "{}",
        error.message
    );
    assert_eq!(
        error.describe(),
        "refusing to follow a symlink: config/hypr/monitors.lua"
    );
    assert_eq!(fs::read(outside.join("victim")).unwrap(), b"original");
    assert!(fix
        .live(path)
        .symlink_metadata()
        .unwrap()
        .file_type()
        .is_symlink());

    let regular = Fixture::new();
    let file = "config/hypr/monitors.lua";
    write_live(&regular.live(file), b"x\n", 0o644);
    let plan = one_plan(
        planned(file, Some(BEFORE), Some(AFTER), Some(0o644), None),
        &[],
    );
    let files = [Payload {
        volatile: true,
        ..payload(file, b"hi\n")
    }];
    let error = apply(
        &regular.roots(),
        &Request {
            plan: &plan,
            files: &files,
            fail_at: None,
        },
    )
    .unwrap_err();
    assert!(error.message.contains("volatile"), "{}", error.message);
    assert_eq!(
        error.describe(),
        "refusing to write a volatile file: config/hypr/monitors.lua"
    );
    assert_eq!(fs::read(regular.live(file)).unwrap(), b"x\n");
}

#[test]
fn an_override_replaces_a_symlink_node_and_a_volatile_file() {
    let fix = Fixture::new();
    let outside = fix.root.join("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("victim"), b"original").unwrap();
    symlink(&outside, fix.root.join("linked")).unwrap();
    symlink(fix.root.join("linked"), fix.live("config")).unwrap();
    let path = "config/victim";
    let plan = one_plan(planned(path, None, Some(AFTER), Some(0o644), None), &[]);
    let files = [payload(path, b"hi\n")];
    let error = apply(
        &fix.roots(),
        &Request {
            plan: &plan,
            files: &files,
            fail_at: None,
        },
    )
    .unwrap_err();
    assert!(
        error.message.contains("refusing to follow a symlink"),
        "{}",
        error.message
    );
    assert_eq!(fs::read(outside.join("victim")).unwrap(), b"original");

    let leaf = Fixture::new();
    fs::create_dir_all(leaf.live("config/hypr")).unwrap();
    symlink(outside.join("victim"), leaf.live(path)).unwrap();
    let plan = one_plan(planned(path, None, Some(AFTER), Some(0o644), None), &[]);
    let files = [Payload {
        allow_symlink: true,
        ..payload(path, b"hi\n")
    }];
    apply(
        &leaf.roots(),
        &Request {
            plan: &plan,
            files: &files,
            fail_at: None,
        },
    )
    .unwrap();
    assert!(!leaf
        .live(path)
        .symlink_metadata()
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(fs::read(leaf.live(path)).unwrap(), b"hi\n");
    assert_eq!(fs::read(outside.join("victim")).unwrap(), b"original");

    let volatile = Fixture::new();
    write_live(&volatile.live(path), b"x\n", 0o644);
    let plan = one_plan(
        planned(path, Some(BEFORE), Some(AFTER), Some(0o644), None),
        &[],
    );
    let files = [Payload {
        volatile: true,
        allow_volatile: true,
        ..payload(path, b"hi\n")
    }];
    apply(
        &volatile.roots(),
        &Request {
            plan: &plan,
            files: &files,
            fail_at: None,
        },
    )
    .unwrap();
    assert_eq!(fs::read(volatile.live(path)).unwrap(), b"hi\n");
}

#[test]
fn an_unlocked_persistent_update_lock_allows_apply_and_preserves_the_backup() {
    let fix = Fixture::new();
    let path = "config/hypr/monitors.lua";
    write_live(&fix.live(path), b"x\n", 0o644);
    let lock = fix.roots().omarchy_lock;
    fs::write(&lock, b"previous updater contents\n").unwrap();
    let plan = one_plan(
        planned(path, Some(BEFORE), Some(AFTER), Some(0o644), None),
        &[],
    );
    apply_one(&fix, &plan, b"hi\n").unwrap();
    assert_eq!(fs::read(fix.live(path)).unwrap(), b"hi\n");
    assert_eq!(
        fs::read(fix.root.join("state/backups/txn-7").join(path)).unwrap(),
        b"x\n"
    );
    assert_eq!(fs::read(&lock).unwrap(), b"previous updater contents\n");
}

#[test]
fn an_invalid_update_lock_refuses_without_touching_the_file() {
    let fix = Fixture::new();
    let path = "config/hypr/monitors.lua";
    write_live(&fix.live(path), b"x\n", 0o644);
    fs::create_dir(fix.roots().omarchy_lock).unwrap();
    let plan = one_plan(
        planned(path, Some(BEFORE), Some(AFTER), Some(0o644), None),
        &[],
    );
    let error = apply_one(&fix, &plan, b"hi\n").unwrap_err();
    assert!(error.message.contains("not a regular file"));
    assert!(error.applied.is_empty());
    assert_eq!(fs::read(fix.live(path)).unwrap(), b"x\n");
    assert!(!fix.root.join("state/backups").exists());
}

#[test]
fn foreign_locks_and_our_lock_refuse_the_write() {
    let path = "config/hypr/monitors.lua";
    let cases = [
        ("runtime/omarchy-update.lock", "omarchy update lock"),
        ("pacman/db.lck", "pacman database lock"),
        ("state/lock", "trigmark lock is held"),
    ];
    for (lock, phrase) in cases {
        let fix = Fixture::new();
        write_live(&fix.live(path), b"x\n", 0o644);
        let lock_path = fix.root.join(lock);
        if let Some(parent) = lock_path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        let lock_file = File::create(&lock_path).unwrap();
        if lock == "runtime/omarchy-update.lock" {
            assert_eq!(
                unsafe { libc::flock(lock_file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) },
                0
            );
        }
        let plan = one_plan(
            planned(path, Some(BEFORE), Some(AFTER), Some(0o644), None),
            &[],
        );
        let error = apply_one(&fix, &plan, b"hi\n").unwrap_err();
        assert!(error.message.contains(phrase), "{}", error.message);
        if lock != "state/lock" {
            assert!(
                error.message.contains(&lock_path.display().to_string()),
                "{}",
                error.message
            );
        }
        assert!(error.describe().ends_with(path), "{}", error.describe());
        assert!(error.applied.is_empty());
        assert_eq!(error.unapplied[0].path, path);
        assert_eq!(fs::read(fix.live(path)).unwrap(), b"x\n");
    }
}

#[test]
fn each_step_before_rename_leaves_the_original() {
    let steps = [
        (FileStep::Backup, "backup"),
        (FileStep::Temp, "temp"),
        (FileStep::Sync, "sync"),
        (FileStep::Rename, "rename"),
    ];
    for (step, name) in steps {
        let fix = Fixture::new();
        let path = "config/hypr/monitors.lua";
        write_live(&fix.live(path), b"x\n", 0o644);
        let plan = one_plan(
            planned(path, Some(BEFORE), Some(AFTER), Some(0o644), None),
            &[],
        );
        let files = [payload(path, b"hi\n")];
        let error = apply(
            &fix.roots(),
            &Request {
                plan: &plan,
                files: &files,
                fail_at: Some(FailAt::File { index: 0, step }),
            },
        )
        .unwrap_err();
        assert!(error.message.contains(name), "{}", error.message);
        assert!(error.applied.is_empty());
        assert_eq!(error.unapplied[0].path, path);
        assert_eq!(fs::read(fix.live(path)).unwrap(), b"x\n");
        assert!(leftovers(&fix.roots().live).is_empty(), "{name}");
    }
}

#[test]
fn a_manifest_failure_restores_the_original_and_reports_the_file() {
    let fix = Fixture::new();
    let path = "config/hypr/monitors.lua";
    write_live(&fix.live(path), b"x\n", 0o640);
    let plan = one_plan(
        planned(path, Some(BEFORE), Some(AFTER), Some(0o644), None),
        &[],
    );
    let files = [payload(path, b"hi\n")];
    let error = apply(
        &fix.roots(),
        &Request {
            plan: &plan,
            files: &files,
            fail_at: Some(FailAt::Manifest),
        },
    )
    .unwrap_err();
    assert!(error.message.contains("manifest"), "{}", error.message);
    assert!(error.applied.is_empty());
    assert_eq!(error.unapplied[0].path, path);
    assert_eq!(fs::read(fix.live(path)).unwrap(), b"x\n");
    assert_eq!(mode_of(&fix.live(path)), 0o640);
    let backup = fix
        .root
        .join("state/backups/txn-7/config/hypr/monitors.lua");
    assert_eq!(fs::read(backup).unwrap(), b"x\n");
    assert!(!fix.root.join("state/backups/txn-7/manifest.json").exists());
    assert!(fix.root.join("state/backups/txn-7/pending.json").is_file());

    let created = Fixture::new();
    let plan = one_plan(planned(path, None, Some(AFTER), Some(0o644), None), &[]);
    let error = apply(
        &created.roots(),
        &Request {
            plan: &plan,
            files: &files,
            fail_at: Some(FailAt::Manifest),
        },
    )
    .unwrap_err();
    assert!(error.applied.is_empty());
    assert_eq!(error.unapplied[0].path, path);
    assert!(!created.live(path).exists());
}

#[test]
fn a_manifest_failure_restores_an_overridden_symlink() {
    let fix = Fixture::new();
    let outside = fix.root.join("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("victim"), b"original").unwrap();
    let path = "a";
    symlink(outside.join("victim"), fix.live(path)).unwrap();
    let plan = one_plan(planned(path, None, Some(AFTER), Some(0o644), None), &[]);
    let files = [Payload {
        allow_symlink: true,
        ..payload(path, b"hi\n")
    }];
    let error = apply(
        &fix.roots(),
        &Request {
            plan: &plan,
            files: &files,
            fail_at: Some(FailAt::Manifest),
        },
    )
    .unwrap_err();
    assert!(error.message.contains("manifest"), "{}", error.message);
    assert!(error.applied.is_empty(), "{:?}", error.applied);
    assert_eq!(error.unapplied[0].path, path);
    let meta = fs::symlink_metadata(fix.live(path)).unwrap();
    assert!(meta.file_type().is_symlink());
    assert_eq!(
        fs::read_link(fix.live(path)).unwrap(),
        outside.join("victim")
    );
    assert_eq!(fs::read(outside.join("victim")).unwrap(), b"original");
    let backup = fix.root.join("state/backups/txn-7/a");
    assert!(!backup.symlink_metadata().unwrap().file_type().is_symlink());
    assert_eq!(
        fs::read(&backup).unwrap(),
        outside.join("victim").as_os_str().as_bytes()
    );
    let nodes = fs::read_to_string(fix.root.join("state/backups/txn-7/nodes.json")).unwrap();
    assert!(nodes.contains("symlink"), "{nodes}");
    assert!(!fix.root.join("state/backups/txn-7/manifest.json").exists());
}

#[test]
fn a_real_manifest_failure_reports_the_file_and_keeps_the_original() {
    let fix = Fixture::new();
    let path = "config/hypr/monitors.lua";
    write_live(&fix.live(path), b"x\n", 0o644);
    let manifest = fix.root.join("state/backups/txn-7/manifest.json");
    fs::create_dir_all(&manifest).unwrap();
    let inode = fs::symlink_metadata(fix.live(path)).unwrap().ino();
    let plan = one_plan(
        planned(path, Some(BEFORE), Some(AFTER), Some(0o644), None),
        &[],
    );
    let error = apply_one(&fix, &plan, b"hi\n").unwrap_err();
    assert!(
        error.message.contains("transaction already exists"),
        "{}",
        error.message
    );
    assert!(error.applied.is_empty());
    assert_eq!(error.unapplied[0].path, path);
    assert!(!error.unapplied[0].reason.is_empty());
    assert_eq!(fs::read(fix.live(path)).unwrap(), b"x\n");
    assert_eq!(fs::symlink_metadata(fix.live(path)).unwrap().ino(), inode);
    assert!(manifest.symlink_metadata().unwrap().is_dir());
}

#[test]
fn keep_mine_leaves_the_live_file_untouched() {
    let fix = Fixture::new();
    let path = "config/hypr/monitors.lua";
    write_live(&fix.live(path), b"x\n", 0o640);
    let before = fs::symlink_metadata(fix.live(path)).unwrap();
    let plan = Plan::new(
        "txn-7",
        "2026-04-02T00:00:00Z",
        "4.5.0-3",
        vec![PlannedFile::new(
            path,
            Action::KeepMine,
            Some(BEFORE),
            Some(BEFORE),
            Some(0o600),
            None,
        )
        .unwrap()],
        &[],
    )
    .unwrap();
    let report = apply_one(&fix, &plan, b"x\n").unwrap();
    assert_eq!(report.applied, [path]);
    let after = fs::symlink_metadata(fix.live(path)).unwrap();
    assert_eq!(after.ino(), before.ino());
    assert_eq!(after.modified().unwrap(), before.modified().unwrap());
    assert_eq!(after.permissions().mode(), before.permissions().mode());
    assert_eq!(fs::read(fix.live(path)).unwrap(), b"x\n");
    assert!(leftovers(&fix.roots().live).is_empty());
    let manifest = fs::read_to_string(fix.root.join("state/backups/txn-7/manifest.json")).unwrap();
    assert!(manifest.contains("keep mine"));
    assert!(!fix
        .root
        .join("state/backups/txn-7/config/hypr/monitors.lua")
        .exists());
}

#[test]
fn a_reused_transaction_keeps_the_original_backup() {
    let fix = Fixture::new();
    let path = "config/hypr/monitors.lua";
    write_live(&fix.live(path), b"x\n", 0o644);
    let first = one_plan(
        planned(path, Some(BEFORE), Some(AFTER), Some(0o644), None),
        &[],
    );
    apply_one(&fix, &first, b"hi\n").unwrap();
    let backup = fix
        .root
        .join("state/backups/txn-7/config/hypr/monitors.lua");
    let original = fs::read(&backup).unwrap();
    let manifest = fs::read(fix.root.join("state/backups/txn-7/manifest.json")).unwrap();
    assert_eq!(original, b"x\n");

    let second = one_plan(
        planned(path, Some(AFTER), Some(BEFORE), Some(0o644), None),
        &[],
    );
    let error = apply_one(&fix, &second, b"x\n").unwrap_err();
    assert!(
        error.message.contains("transaction already exists"),
        "{}",
        error.message
    );
    assert!(error.applied.is_empty());
    assert_eq!(error.unapplied[0].path, path);
    assert_eq!(fs::read(&backup).unwrap(), original);
    assert_eq!(
        fs::read(fix.root.join("state/backups/txn-7/manifest.json")).unwrap(),
        manifest
    );
    assert_eq!(fs::read(fix.live(path)).unwrap(), b"hi\n");

    let interrupted = Fixture::new();
    write_live(&interrupted.live(path), b"x\n", 0o644);
    let plan = one_plan(
        planned(path, Some(BEFORE), Some(AFTER), Some(0o644), None),
        &[],
    );
    let files = [payload(path, b"hi\n")];
    let error = apply(
        &interrupted.roots(),
        &Request {
            plan: &plan,
            files: &files,
            fail_at: Some(FailAt::File {
                index: 0,
                step: FileStep::Rename,
            }),
        },
    )
    .unwrap_err();
    assert!(error.message.contains("rename"), "{}", error.message);
    let backup = interrupted
        .root
        .join("state/backups/txn-7/config/hypr/monitors.lua");
    assert_eq!(fs::read(&backup).unwrap(), b"x\n");
    assert_eq!(fs::read(interrupted.live(path)).unwrap(), b"x\n");
    let error = apply_one(&interrupted, &plan, b"hi\n").unwrap_err();
    assert!(
        error.message.contains("transaction already exists"),
        "{}",
        error.message
    );
    assert!(!error.unapplied.is_empty());
    assert_eq!(fs::read(&backup).unwrap(), b"x\n");
    assert_eq!(fs::read(interrupted.live(path)).unwrap(), b"x\n");
}

#[test]
fn the_101st_transaction_prunes_the_oldest_listed_on_the_plan() {
    let fix = Fixture::new();
    for n in 1..=100 {
        let id = format!("old-{n:03}");
        let dir = fix.root.join("state/backups").join(&id);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("marker"), &id).unwrap();
        let time = format!("2026-01-01T00:00:{n:05}");
        fs::write(dir.join("manifest.json"), format!(r#"{{"time":"{time}"}}"#)).unwrap();
    }
    let path = "config/hypr/monitors.lua";
    write_live(&fix.live(path), b"x\n", 0o644);
    let wrong = one_plan(
        planned(path, Some(BEFORE), Some(AFTER), Some(0o644), None),
        &["old-002"],
    );
    let error = apply_one(&fix, &wrong, b"hi\n").unwrap_err();
    assert!(error.message.contains("prune list"), "{}", error.message);
    assert_eq!(fs::read(fix.live(path)).unwrap(), b"x\n");
    assert!(fix.root.join("state/backups/old-001/marker").is_file());

    let plan = one_plan(
        planned(path, Some(BEFORE), Some(AFTER), Some(0o644), None),
        &["old-001"],
    );
    let report = apply_one(&fix, &plan, b"hi\n").unwrap();
    assert_eq!(report.pruned, ["old-001"]);
    assert!(!fix.root.join("state/backups/old-001").exists());
    assert!(fix.root.join("state/backups/old-002/marker").is_file());
    assert!(fix.root.join("state/backups/txn-7/manifest.json").is_file());
    let mut ids = Vec::new();
    for entry in fs::read_dir(fix.root.join("state/backups")).unwrap() {
        ids.push(entry.unwrap().file_name().to_string_lossy().into_owned());
    }
    assert_eq!(ids.len(), 100, "{ids:?}");
}

#[test]
fn an_absent_file_is_created_and_an_existing_mode_is_kept() {
    let fix = Fixture::new();
    let path = "config/hypr/monitors.lua";
    let plan = one_plan(planned(path, None, Some(AFTER), Some(0o640), None), &[]);
    apply_one(&fix, &plan, b"hi\n").unwrap();
    assert_eq!(fs::read(fix.live(path)).unwrap(), b"hi\n");
    assert_eq!(mode_of(&fix.live(path)), 0o640);

    let kept = Fixture::new();
    write_live(&kept.live(path), b"x\n", 0o600);
    let plan = one_plan(planned(path, Some(BEFORE), Some(AFTER), None, None), &[]);
    apply_one(&kept, &plan, b"hi\n").unwrap();
    assert_eq!(mode_of(&kept.live(path)), 0o600);
    assert_eq!(fs::read(kept.live(path)).unwrap(), b"hi\n");
}

#[test]
fn reserved_metadata_destinations_are_refused_before_any_live_change() {
    let names = ["manifest.json", "pending.json", "nodes.json"];
    for name in names {
        let explicit = format!("backups/txn/{name}");
        refuse_reserved("config/hypr/a.lua", Some(&explicit));
        refuse_reserved(name, None);
    }

    let nested = Fixture::new();
    let path = "config/manifest.json";
    write_live(&nested.live(path), b"x\n", 0o644);
    let plan = Plan::new(
        "txn",
        "2026-04-02T00:00:00Z",
        "4.5.0-3",
        vec![planned(path, Some(BEFORE), Some(AFTER), Some(0o644), None)],
        &[],
    )
    .unwrap();
    let files = [payload(path, b"hi\n")];
    apply(
        &nested.roots(),
        &Request {
            plan: &plan,
            files: &files,
            fail_at: None,
        },
    )
    .unwrap();
    assert_eq!(fs::read(nested.live(path)).unwrap(), b"hi\n");
    assert_eq!(
        fs::read(nested.root.join("state/backups/txn/config/manifest.json")).unwrap(),
        b"x\n"
    );
    let manifest = fs::read(nested.root.join("state/backups/txn/manifest.json")).unwrap();
    assert_ne!(manifest, b"x\n");
    assert!(String::from_utf8(manifest).unwrap().contains("txn"));

    let kept = Fixture::new();
    write_live(&kept.live("manifest.json"), b"x\n", 0o640);
    let before = fs::symlink_metadata(kept.live("manifest.json")).unwrap();
    let plan = Plan::new(
        "txn",
        "2026-04-02T00:00:00Z",
        "4.5.0-3",
        vec![PlannedFile::new(
            "manifest.json",
            Action::KeepMine,
            Some(BEFORE),
            Some(BEFORE),
            Some(0o600),
            None,
        )
        .unwrap()],
        &[],
    )
    .unwrap();
    let files = [payload("manifest.json", b"x\n")];
    apply(
        &kept.roots(),
        &Request {
            plan: &plan,
            files: &files,
            fail_at: None,
        },
    )
    .unwrap();
    let after = fs::symlink_metadata(kept.live("manifest.json")).unwrap();
    assert_eq!(after.ino(), before.ino());
    assert_eq!(fs::read(kept.live("manifest.json")).unwrap(), b"x\n");
    assert_eq!(mode_of(&kept.live("manifest.json")), 0o640);
    let manifest = fs::read(kept.root.join("state/backups/txn/manifest.json")).unwrap();
    assert_ne!(manifest, b"x\n");
}

fn refuse_reserved(live: &str, backup: Option<&str>) {
    let fix = Fixture::new();
    write_live(&fix.live(live), b"x\n", 0o640);
    let before = fs::symlink_metadata(fix.live(live)).unwrap();
    let plan = Plan::new(
        "txn",
        "2026-04-02T00:00:00Z",
        "4.5.0-3",
        vec![planned(
            live,
            Some(BEFORE),
            Some(AFTER),
            Some(0o644),
            backup,
        )],
        &[],
    )
    .unwrap();
    let files = [payload(live, b"hi\n")];
    let error = apply(
        &fix.roots(),
        &Request {
            plan: &plan,
            files: &files,
            fail_at: None,
        },
    )
    .unwrap_err();
    assert!(
        error.message.contains("collides with transaction metadata"),
        "{live} {backup:?}: {}",
        error.message
    );
    assert!(error.applied.is_empty(), "{live} {backup:?}");
    assert_eq!(error.unapplied[0].path, live);
    let after = fs::symlink_metadata(fix.live(live)).unwrap();
    assert_eq!(after.ino(), before.ino());
    assert_eq!(after.permissions().mode(), before.permissions().mode());
    assert_eq!(fs::read(fix.live(live)).unwrap(), b"x\n");
    assert!(
        !fix.root.join("state/backups").exists(),
        "{live} {backup:?}"
    );
    assert!(!fix.roots().state.join("lock").exists());
}

fn leftovers(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(".trigmark-"))
            {
                found.push(path.clone());
            }
            if path.is_dir() {
                pending.push(path);
            }
        }
    }
    found
}

#[test]
fn describe_names_each_file_with_its_own_reason() {
    let error = ApplyError {
        message: "io error at /home/u/.config/a: Permission denied".to_string(),
        applied: Vec::new(),
        unapplied: vec![
            trigmark_apply::Unapplied {
                path: ".config/a".to_string(),
                reason: "io error at /home/u/.config/a: Permission denied".to_string(),
            },
            trigmark_apply::Unapplied {
                path: ".config/b".to_string(),
                reason: "not applied".to_string(),
            },
        ],
    };
    assert_eq!(
        error.describe(),
        "io error at /home/u/.config/a: Permission denied (.config/a: io error at /home/u/.config/a: Permission denied; .config/b: not applied)"
    );
    let bare = ApplyError {
        message: "there is nothing to apply".to_string(),
        applied: Vec::new(),
        unapplied: Vec::new(),
    };
    assert_eq!(bare.describe(), "there is nothing to apply");
    let same = ApplyError {
        message: "stale".to_string(),
        applied: Vec::new(),
        unapplied: vec![
            trigmark_apply::Unapplied {
                path: "a".to_string(),
                reason: "stale".to_string(),
            },
            trigmark_apply::Unapplied {
                path: "b".to_string(),
                reason: "stale".to_string(),
            },
        ],
    };
    assert_eq!(same.describe(), "stale: a, b");
}
