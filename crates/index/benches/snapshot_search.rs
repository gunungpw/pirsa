use std::collections::HashMap;
use std::hint::black_box;
use std::sync::Arc;

use criterion::{Criterion, criterion_group, criterion_main};
use pirsa_index::Snapshot;
use pirsa_rank::frecency::{FrecencyConfig, UsageStats};
use pirsa_store::EntryMeta;

const WORDS: [&str; 48] = [
    "alpha",
    "bravo",
    "charlie",
    "delta",
    "echo",
    "foxtrot",
    "golf",
    "hotel",
    "india",
    "juliet",
    "kilo",
    "lima",
    "mike",
    "november",
    "oscar",
    "papa",
    "quebec",
    "romeo",
    "sierra",
    "tango",
    "uniform",
    "victor",
    "whiskey",
    "xray",
    "yankee",
    "zulu",
    "annual",
    "report",
    "budget",
    "notes",
    "meeting",
    "project",
    "design",
    "review",
    "summary",
    "invoice",
    "contract",
    "letter",
    "photo",
    "backup",
    "archive",
    "draft",
    "final",
    "revised",
    "quarterly",
    "customer",
    "vendor",
    "internal",
];
const EXTENSIONS: [&str; 4] = ["txt", "md", "rs", "pdf"];

fn build_snapshot(entries: usize) -> Snapshot {
    let metas: Vec<Arc<EntryMeta>> = (0..entries)
        .map(|index| {
            let name = format!(
                "{} {} {}.{}",
                WORDS[index % WORDS.len()],
                WORDS[(index / 7) % WORDS.len()],
                index % 997,
                EXTENSIONS[index % EXTENSIONS.len()],
            );
            let display = format!("c:\\bench\\dir{}\\{name}", index % 200);
            Arc::new(EntryMeta {
                item_id: format!("file:{}", display.to_lowercase()).into(),
                display,
                name,
                is_dir: false,
                mtime: index as i64,
                size: 0,
                indexed_at: 0,
            })
        })
        .collect();
    Snapshot::new(metas)
}

fn bench_snapshot_search(criterion: &mut Criterion) {
    let snapshot = build_snapshot(50_000);
    let usage: HashMap<pirsa_rank::ids::ItemId, UsageStats> = HashMap::new();
    let config = FrecencyConfig::default();
    let now = 1_700_000_000;

    for (label, term) in [
        ("exact", "alpha"),
        ("common_token", "txt"),
        ("fuzzy", "alpa"),
        ("no_match", "zzzzqq"),
    ] {
        criterion.bench_function(&format!("snapshot_search/{label}"), |bench| {
            bench.iter(|| {
                black_box(
                    snapshot
                        .search_with_cancel(
                            black_box(term),
                            black_box(24),
                            &usage,
                            &config,
                            now,
                            None,
                        )
                        .unwrap_or_default(),
                )
            });
        });
    }
}

criterion_group!(benches, bench_snapshot_search);
criterion_main!(benches);
