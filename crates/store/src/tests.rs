use super::*;
use crate::model::{EntriesFile, MetaFile};
use crate::snapshot::{read_bincode, write_bincode_atomic};
use pirsa_rank::ids::{app_item_id, file_item_id as item_id, path_key};

/// Ignored timing probe (Phase 2 measurement, 2026-12-24): times
/// extension classification + label lookup over representative
/// extensions. Re-run explicitly to re-check before precomputing:
/// `cargo test -p pirsa-store entry_classification_timing_probe --release -- --ignored --nocapture`
#[test]
#[ignore = "timing probe; run explicitly with --ignored"]
fn entry_classification_timing_probe() {
    use std::hint::black_box;
    use std::time::Instant;

    const EXTENSIONS: &[&str] = &[
        "pdf", "docx", "png", "rs", "mp4", "zip", "exe", "unknown", "txt", "md",
    ];
    let iterations = 1_000_000_u32;
    let start = Instant::now();
    let mut sink = 0_usize;
    for i in 0..iterations {
        let extension = EXTENSIONS[(i as usize) % EXTENSIONS.len()];
        sink += pirsa_core::file_category(false, Some(extension)) as usize;
        sink += pirsa_core::file_kind_label(false, Some(extension)).len();
    }
    let elapsed = start.elapsed();
    let calibrated = black_box(sink);
    eprintln!(
        "category+label: {iterations} iterations in {elapsed:?} ({:.1} ns each, sink={calibrated})",
        elapsed.as_nanos() as f64 / f64::from(iterations),
    );
}

fn temp_db() -> (tempfile::TempDir, Database) {
    let directory = tempfile::tempdir().unwrap();
    let db = reopen_with_retry(&directory.path().join("index"));
    ensure_schema(&db).unwrap();
    (directory, db)
}

fn entry(name: &str) -> std::sync::Arc<EntryMeta> {
    let path = PathBuf::from(format!("C:\\work\\{name}"));
    std::sync::Arc::new(EntryMeta {
        item_id: item_id(&path_key(&path)),
        display: path.to_string_lossy().into_owned(),
        name: name.to_owned(),
        is_dir: false,
        size: 0,
        mtime: 1,
        indexed_at: 3,
    })
}

#[test]
fn replace_entries_updates_index_and_metadata_together() {
    let (_directory, db) = temp_db();
    insert_entries(&db, &[entry("old.txt")]).unwrap();

    replace_entries(&db, &[entry("new.txt")], "fingerprint-2", true).unwrap();

    let entries = load_entries(&db).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].name, "new.txt");
    assert_eq!(
        get_meta(&db, META_FINGERPRINT).unwrap().as_deref(),
        Some("fingerprint-2")
    );
    assert_eq!(
        get_meta(&db, META_INDEX_COMPLETE).unwrap().as_deref(),
        Some("1")
    );
}

#[test]
fn incomplete_scan_is_not_marked_complete() {
    let (_directory, db) = temp_db();

    replace_entries(&db, &[entry("partial.txt")], "fp", false).unwrap();

    assert_eq!(
        get_meta(&db, META_INDEX_COMPLETE).unwrap().as_deref(),
        Some("0")
    );
}

#[test]
fn reopening_reads_snapshot_and_journal() {
    let directory = tempfile::tempdir().unwrap();
    let base = directory.path().join("index");
    let stats = UsageStats {
        launch_count: 7,
        first_seen: 1,
        last_used: 2,
    };

    {
        let db = open(&base).unwrap();
        ensure_schema(&db).unwrap();
        insert_entries(&db, &[entry("report.txt")]).unwrap();
        store_usage(&db, &[(ItemId::from("file:c:\\work\\report.txt"), stats)]).unwrap();
    }

    let db = open(&base).unwrap();
    let entries = load_entries(&db).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].name, "report.txt");
    assert_eq!(
        load_usage(&db)
            .unwrap()
            .get("file:c:\\work\\report.txt")
            .copied(),
        Some(stats)
    );
}

#[test]
fn entries_and_usage_round_trip() {
    let (_directory, db) = temp_db();
    let rows = [entry("report.txt")];
    insert_entries(&db, &rows).unwrap();

    let loaded = load_entries(&db).unwrap();
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].name, "report.txt");

    let stats = UsageStats {
        launch_count: 3,
        first_seen: 10,
        last_used: 20,
    };
    store_usage(&db, &[(ItemId::from("file:c:\\work\\report.txt"), stats)]).unwrap();
    assert_eq!(
        load_usage(&db)
            .unwrap()
            .get("file:c:\\work\\report.txt")
            .copied(),
        Some(stats)
    );
}

#[test]
fn path_keys_normalize_case_and_separators() {
    let path = PathBuf::from("C:/Work/Reports/");

    assert_eq!(path_key(&path), "c:\\work\\reports");
    assert_eq!(item_id(&path_key(&path)), "file:c:\\work\\reports");
    assert_eq!(app_item_id("Notepad"), "app:Notepad");
}

#[test]
fn removing_a_directory_removes_descendants() {
    let (_directory, db) = temp_db();
    insert_entries(
        &db,
        &[
            entry("reports"),
            entry("reports\\one.txt"),
            entry("reports\\two.txt"),
            entry("notes.txt"),
        ],
    )
    .unwrap();

    let removed = remove_paths(&db, &[ItemId::from("file:c:\\work\\reports")]).unwrap();
    assert_eq!(removed.len(), 3);
    assert_eq!(load_entries(&db).unwrap().len(), 1);
}

#[test]
fn schema_bump_clears_entries_but_keeps_usage() {
    let (_directory, db) = temp_db();
    insert_entries(&db, &[entry("report.txt")]).unwrap();
    let stats = UsageStats {
        launch_count: 1,
        first_seen: 1,
        last_used: 1,
    };
    store_usage(&db, &[(ItemId::from("file:c:\\work\\report.txt"), stats)]).unwrap();
    set_meta(&db, META_SCHEMA_VERSION, "1").unwrap();

    ensure_schema(&db).unwrap();

    assert!(load_entries(&db).unwrap().is_empty());
    assert_eq!(load_usage(&db).unwrap().len(), 1);
}

/// Writes to a freshly-created journal file can transiently fail with
/// access-denied on Windows while AV/indexing holds it; retry briefly.
fn retry_write(path: &Path, bytes: &[u8]) {
    for _ in 0..200 {
        if fs::write(path, bytes).is_ok() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    fs::write(path, bytes).unwrap();
}

/// Reopening right after modifying journal files can transiently fail
/// with access-denied on Windows (AV scanning the touched file).
fn reopen_with_retry(path: &Path) -> Database {
    for _ in 0..200 {
        if let Ok(db) = open(path) {
            return db;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    panic!("could not reopen store");
}

fn retry_append(path: &Path, bytes: &[u8]) {
    use std::io::Write as _;
    for _ in 0..200 {
        let attempt = (|| -> std::io::Result<()> {
            let mut file = OpenOptions::new().append(true).open(path)?;
            file.write_all(bytes)
        })();
        if attempt.is_ok() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    panic!("could not append to journal file");
}

#[test]
fn corrupt_snapshot_is_discarded_and_index_marked_incomplete() {
    let (directory, db) = temp_db();
    replace_entries(&db, &[entry("report.txt")], "fp", true).unwrap();
    let store_dir = db.directory.clone();
    drop(db);

    let entries_path = fs::read_dir(&store_dir)
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .find(|path| {
            path.file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with("entries-"))
        })
        .expect("persisted entries snapshot");
    let mut bytes = fs::read(&entries_path).unwrap();
    bytes[0] = 0;
    retry_write(&entries_path, &bytes);

    let db = reopen_with_retry(&directory.path().join("index"));
    assert!(load_entries(&db).unwrap().is_empty());
    assert_eq!(
        get_meta(&db, META_INDEX_COMPLETE).unwrap().as_deref(),
        Some("0")
    );
}

#[test]
fn structurally_corrupt_snapshot_does_not_block_open() {
    let (directory, db) = temp_db();
    replace_entries(&db, &[entry("report.txt")], "fp", true).unwrap();
    let store_dir = db.directory.clone();
    drop(db);

    let entries_path = fs::read_dir(&store_dir)
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .find(|path| {
            path.file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with("entries-"))
        })
        .expect("persisted entries snapshot");
    retry_write(&entries_path, b"PR");

    let db = reopen_with_retry(&directory.path().join("index"));
    assert!(load_entries(&db).unwrap().is_empty());
    assert_eq!(
        get_meta(&db, META_INDEX_COMPLETE).unwrap().as_deref(),
        Some("0")
    );
}

#[test]
fn corrupt_meta_still_salvages_the_usage_snapshot() {
    let (directory, db) = temp_db();
    let stats = UsageStats {
        launch_count: 4,
        first_seen: 10,
        last_used: 20,
    };
    let item = app_item_id("salvaged-app");
    // Persist a snapshot that contains the usage row, then break meta.bin
    // so it can no longer be decoded at all.
    replace_entries(&db, &[entry("report.txt")], "fp", true).unwrap();
    store_usage(&db, &[(item.clone(), stats)]).unwrap();
    replace_entries(&db, &[entry("report.txt")], "fp", true).unwrap();
    let store_dir = db.directory.clone();
    drop(db);

    retry_write(&store_dir.join("meta.bin"), b"PR");

    let db = reopen_with_retry(&directory.path().join("index"));
    let usage = load_usage(&db).unwrap();
    assert_eq!(usage.get(&item), Some(&stats));
}

#[test]
fn generation_mismatched_entries_snapshot_is_discarded() {
    let (directory, db) = temp_db();
    replace_entries(&db, &[entry("report.txt")], "fp", true).unwrap();
    let store_dir = db.directory.clone();
    drop(db);

    let entries_path = fs::read_dir(&store_dir)
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .find(|path| {
            path.file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with("entries-"))
        })
        .expect("persisted entries snapshot");
    let mut file: EntriesFile = read_bincode(&entries_path).unwrap().unwrap();
    file.generation += 1000;
    let encoded = bincode::serde::encode_to_vec(&file, bincode::config::standard()).unwrap();
    retry_write(&entries_path, &encoded);

    let db = reopen_with_retry(&directory.path().join("index"));
    assert!(load_entries(&db).unwrap().is_empty());
    assert_eq!(
        get_meta(&db, META_INDEX_COMPLETE).unwrap().as_deref(),
        Some("0")
    );
}

#[test]
fn format_migration_persists_a_consistent_generation() {
    let (directory, db) = temp_db();
    let stats = UsageStats {
        launch_count: 3,
        first_seen: 10,
        last_used: 20,
    };
    store_usage(&db, &[(ItemId::from("app:Notepad"), stats)]).unwrap();
    // Force a compaction so the usage row reaches the snapshot file, which is
    // what a format migration is allowed to preserve.
    replace_entries(&db, &[entry("report.txt")], "fp", true).unwrap();
    let store_dir = db.directory.clone();
    drop(db);

    let meta_path = store_dir.join("meta.bin");
    let mut meta = read_bincode::<MetaFile>(&meta_path).unwrap().unwrap();
    meta.format = 2;
    write_bincode_atomic(&meta_path, &meta).unwrap();

    let db = reopen_with_retry(&directory.path().join("index"));
    assert_eq!(
        load_usage(&db).unwrap().get("app:Notepad").copied(),
        Some(stats)
    );

    let persisted = read_bincode::<MetaFile>(&meta_path).unwrap().unwrap();
    assert_ne!(persisted.format, 2);
    for name in ["entries", "usage", "journal"] {
        assert!(
            store_dir
                .join(format!("{name}-{}.bin", persisted.generation))
                .exists(),
            "{name} snapshot for the migrated generation should exist"
        );
    }
    drop(db);

    // The cleanup that runs on the next open must keep the new generation.
    let db = reopen_with_retry(&directory.path().join("index"));
    assert_eq!(
        load_usage(&db).unwrap().get("app:Notepad").copied(),
        Some(stats)
    );
}

#[test]
fn torn_journal_tail_is_ignored_and_valid_records_keep_loading() {
    let (directory, db) = temp_db();
    insert_entries(&db, &[entry("report.txt")]).unwrap();
    let store_dir = db.directory.clone();
    drop(db);

    let journal_path = fs::read_dir(&store_dir)
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with("journal-"))
        })
        .max_by_key(|path| path.metadata().map_or(0, |meta| meta.len()))
        .expect("journal file");
    retry_append(&journal_path, b"garbage-tail-not-a-frame");

    let db = reopen_with_retry(&directory.path().join("index"));
    assert_eq!(load_entries(&db).unwrap().len(), 1);
}

#[test]
fn corrupt_journal_record_stops_replay_at_the_bad_record() {
    let (directory, db) = temp_db();
    insert_entries(&db, &[entry("report.txt")]).unwrap();
    let store_dir = db.directory.clone();
    drop(db);

    let journal_path = fs::read_dir(&store_dir)
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with("journal-"))
        })
        .max_by_key(|path| path.metadata().map_or(0, |meta| meta.len()))
        .expect("journal file");
    let mut bytes = fs::read(&journal_path).unwrap();
    // Offset 10 sits inside the first record's payload (after the
    // 4-byte length and 4-byte checksum header): checksum mismatch.
    bytes[10] ^= 0xFF;
    retry_write(&journal_path, &bytes);

    let db = reopen_with_retry(&directory.path().join("index"));
    assert!(load_entries(&db).unwrap().is_empty());
}

#[test]
fn older_format_meta_discards_entries_and_forces_rescan() {
    let (directory, db) = temp_db();
    insert_entries(&db, &[entry("report.txt")]).unwrap();
    let store_dir = db.directory.clone();
    drop(db);

    // Simulate a pre-migration (format v2) meta file: same layout,
    // old format number. The mismatch branch must discard the index
    // and mark it incomplete instead of trusting it.
    let mut meta = read_bincode::<MetaFile>(&store_dir.join("meta.bin"))
        .unwrap()
        .expect("persisted meta");
    meta.format = 2;
    let bytes = bincode::serde::encode_to_vec(&meta, bincode::config::standard()).unwrap();
    retry_write(&store_dir.join("meta.bin"), &bytes);

    let db = reopen_with_retry(&directory.path().join("index"));
    assert!(load_entries(&db).unwrap().is_empty());
    assert_eq!(
        get_meta(&db, META_INDEX_COMPLETE).unwrap().as_deref(),
        Some("0")
    );
}

#[test]
fn second_open_while_locked_fails() {
    let (directory, db) = temp_db();
    assert!(open(&directory.path().join("index")).is_err());
    drop(db);
    assert!(open(&directory.path().join("index")).is_ok());
}

fn usage(launch_count: u32) -> UsageStats {
    UsageStats {
        launch_count,
        first_seen: 10,
        last_used: 20,
    }
}

#[test]
fn failed_journal_append_rolls_back_every_mutation() {
    let directory = tempfile::tempdir().unwrap();
    let db_path = directory.path().join("index");
    let db = reopen_with_retry(&db_path);
    ensure_schema(&db).unwrap();
    insert_entries(&db, &[entry("keep.txt")]).unwrap();
    let keep_usage = ItemId::from("app:keep");
    let keep_stats = usage(2);
    store_usage(&db, &[(keep_usage.clone(), keep_stats)]).unwrap();
    set_meta(&db, "probe", "original").unwrap();

    let (baseline_journal_len, baseline_file_len) = {
        let state = db.state.lock().unwrap();
        (
            state.journal_len,
            fs::metadata(&state.journal_path).unwrap().len(),
        )
    };
    let assert_unchanged = |db: &Database| {
        let entries = load_entries(db).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "keep.txt");
        assert_eq!(
            load_usage(db).unwrap().get(&keep_usage).copied(),
            Some(keep_stats)
        );
        assert_eq!(get_meta(db, "probe").unwrap().as_deref(), Some("original"));
        let state = db.state.lock().unwrap();
        assert_eq!(state.journal_len, baseline_journal_len);
        assert_eq!(
            fs::metadata(&state.journal_path).unwrap().len(),
            baseline_file_len
        );
    };

    db.arm_fault(Fault::AppendAfterWrite);
    assert!(insert_entries(&db, &[entry("ghost.txt")]).is_err());
    assert_unchanged(&db);

    db.arm_fault(Fault::AppendAfterWrite);
    assert!(remove_paths(&db, &[ItemId::from("file:c:\\work\\keep.txt")]).is_err());
    assert_unchanged(&db);

    db.arm_fault(Fault::AppendAfterWrite);
    assert!(store_usage(&db, &[(ItemId::from("app:ghost"), usage(5))]).is_err());
    assert_unchanged(&db);

    db.arm_fault(Fault::AppendAfterWrite);
    assert!(remove_usage(&db, std::slice::from_ref(&keep_usage)).is_err());
    assert_unchanged(&db);

    db.arm_fault(Fault::AppendAfterWrite);
    assert!(clear_usage(&db).is_err());
    assert_unchanged(&db);

    db.arm_fault(Fault::AppendAfterWrite);
    assert!(set_meta(&db, "probe", "ghost").is_err());
    assert_unchanged(&db);

    // After the failed append + rollback the journal must still accept and
    // replay a later successful record.
    insert_entries(&db, &[entry("after.txt")]).unwrap();
    drop(db);

    let reopened = reopen_with_retry(&db_path);
    let mut names: Vec<String> = load_entries(&reopened)
        .unwrap()
        .into_iter()
        .map(|entry| entry.name.clone())
        .collect();
    names.sort();
    assert_eq!(names, ["after.txt", "keep.txt"]);
    assert_eq!(
        load_usage(&reopened).unwrap().get(&keep_usage).copied(),
        Some(keep_stats)
    );
    assert_eq!(
        get_meta(&reopened, "probe").unwrap().as_deref(),
        Some("original")
    );
}

#[test]
fn compaction_failure_keeps_each_mutation_committed_and_replayable() {
    let directory = tempfile::tempdir().unwrap();
    let db_path = directory.path().join("index");
    let db = reopen_with_retry(&db_path);
    ensure_schema(&db).unwrap();
    insert_entries(&db, &[entry("keep.txt")]).unwrap();
    let keep_usage = ItemId::from("app:keep");
    store_usage(&db, &[(keep_usage.clone(), usage(2))]).unwrap();
    set_meta(&db, "probe", "v1").unwrap();
    let generation = db.state.lock().unwrap().generation;

    let assert_old_generation = |db: &Database| {
        assert_eq!(db.state.lock().unwrap().generation, generation);
        assert!(
            !db.directory
                .join(format!("entries-{}.bin", generation + 1))
                .exists(),
            "a failed compaction must not leave new-generation files behind"
        );
        assert!(!db.directory.join("meta.tmp").exists());
    };

    db.force_next_compaction();
    db.arm_fault(Fault::CompactBeforeMeta);
    insert_entries(&db, &[entry("new.txt")]).unwrap();
    assert_old_generation(&db);
    assert_eq!(load_entries(&db).unwrap().len(), 2);

    db.force_next_compaction();
    db.arm_fault(Fault::CompactBeforeMeta);
    store_usage(&db, &[(ItemId::from("app:new"), usage(1))]).unwrap();
    assert_old_generation(&db);

    db.force_next_compaction();
    db.arm_fault(Fault::CompactBeforeMeta);
    remove_usage(&db, std::slice::from_ref(&keep_usage)).unwrap();
    assert_old_generation(&db);

    db.force_next_compaction();
    db.arm_fault(Fault::CompactBeforeMeta);
    set_meta(&db, "probe", "v2").unwrap();
    assert_old_generation(&db);

    db.force_next_compaction();
    db.arm_fault(Fault::CompactBeforeMeta);
    remove_paths(&db, &[ItemId::from("file:c:\\work\\keep.txt")]).unwrap();
    assert_old_generation(&db);

    db.force_next_compaction();
    db.arm_fault(Fault::CompactBeforeMeta);
    clear_usage(&db).unwrap();
    assert_old_generation(&db);
    drop(db);

    let reopened = reopen_with_retry(&db_path);
    let names: Vec<String> = load_entries(&reopened)
        .unwrap()
        .into_iter()
        .map(|entry| entry.name.clone())
        .collect();
    assert_eq!(names, ["new.txt"]);
    assert!(load_usage(&reopened).unwrap().is_empty());
    assert_eq!(get_meta(&reopened, "probe").unwrap().as_deref(), Some("v2"));
}

#[test]
fn replace_entries_and_ensure_schema_roll_back_on_persist_failure() {
    let directory = tempfile::tempdir().unwrap();
    let db_path = directory.path().join("index");
    let db = reopen_with_retry(&db_path);
    ensure_schema(&db).unwrap();
    insert_entries(&db, &[entry("keep.txt")]).unwrap();
    let keep_usage = ItemId::from("app:keep");
    store_usage(&db, &[(keep_usage.clone(), usage(2))]).unwrap();
    let generation = db.state.lock().unwrap().generation;

    db.arm_fault(Fault::CompactBeforeMeta);
    assert!(replace_entries(&db, &[entry("replacement.txt")], "fp2", true,).is_err());
    let entries = load_entries(&db).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].name, "keep.txt");
    assert_eq!(get_meta(&db, "fingerprint").unwrap(), None);
    assert_eq!(
        load_usage(&db).unwrap().get(&keep_usage).copied(),
        Some(usage(2))
    );
    assert_eq!(db.state.lock().unwrap().generation, generation);
    assert!(
        !db.directory
            .join(format!("entries-{}.bin", generation + 1))
            .exists()
    );

    set_meta(&db, META_SCHEMA_VERSION, "1").unwrap();
    db.arm_fault(Fault::CompactBeforeMeta);
    assert!(ensure_schema(&db).is_err());
    assert_eq!(load_entries(&db).unwrap()[0].name, "keep.txt");
    assert_eq!(
        get_meta(&db, META_SCHEMA_VERSION).unwrap().as_deref(),
        Some("1")
    );
    assert_eq!(
        get_meta(&db, META_INDEX_COMPLETE).unwrap().as_deref(),
        Some("0")
    );
    assert_eq!(db.state.lock().unwrap().generation, generation);
    drop(db);

    let reopened = reopen_with_retry(&db_path);
    assert_eq!(load_entries(&reopened).unwrap()[0].name, "keep.txt");
    assert_eq!(
        load_usage(&reopened).unwrap().get(&keep_usage).copied(),
        Some(usage(2))
    );
    assert_eq!(
        get_meta(&reopened, META_SCHEMA_VERSION).unwrap().as_deref(),
        Some("1")
    );
}

#[test]
fn item_id_encoding_matches_plain_string() {
    // ItemId serializes as a plain str, so rows written by older builds
    // (String keys) still decode, and vice versa.
    let stats = UsageStats {
        launch_count: 3,
        first_seen: 10,
        last_used: 20,
    };
    let rows = vec![(ItemId::from("file:c:\\work\\report.txt"), stats)];
    let encoded = bincode::serde::encode_to_vec(&rows, bincode::config::standard()).unwrap();

    let decoded: Vec<(String, UsageStats)> =
        bincode::serde::decode_from_slice(&encoded, bincode::config::standard())
            .unwrap()
            .0;
    assert_eq!(
        decoded,
        vec![("file:c:\\work\\report.txt".to_owned(), stats)]
    );
}
