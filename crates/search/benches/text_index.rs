use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use pirsa_search::TextIndex;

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

fn generated_name(index: usize) -> String {
    format!(
        "{} {} {} {}.{}",
        WORDS[index % WORDS.len()],
        WORDS[(index / 7) % WORDS.len()],
        WORDS[(index / 13) % WORDS.len()],
        index % 997,
        EXTENSIONS[index % EXTENSIONS.len()],
    )
}

fn build_index(entries: usize) -> TextIndex {
    let mut index = TextIndex::new();
    for slot in 0..entries {
        index.insert(slot as u32, &generated_name(slot));
    }
    index
}

fn bench_text_index(criterion: &mut Criterion) {
    let index = build_index(20_000);

    criterion.bench_function("text_index/exact", |bench| {
        bench.iter(|| black_box(index.search(black_box("alpha"), black_box(100))));
    });
    criterion.bench_function("text_index/prefix", |bench| {
        bench.iter(|| black_box(index.search(black_box("alp"), black_box(100))));
    });
    criterion.bench_function("text_index/fuzzy_deletion", |bench| {
        bench.iter(|| black_box(index.search(black_box("alpa"), black_box(100))));
    });
    criterion.bench_function("text_index/fuzzy_transposed", |bench| {
        bench.iter(|| black_box(index.search(black_box("ahlpa"), black_box(100))));
    });
    criterion.bench_function("text_index/common_token", |bench| {
        bench.iter(|| black_box(index.search(black_box("txt"), black_box(2_400))));
    });
    criterion.bench_function("text_index/multiword", |bench| {
        bench.iter(|| black_box(index.search(black_box("alpha bravo"), black_box(100))));
    });
}

criterion_group!(benches, bench_text_index);
criterion_main!(benches);
