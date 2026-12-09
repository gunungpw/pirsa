use std::hint::black_box;
use std::path::PathBuf;
use std::sync::Arc;

use criterion::{Criterion, criterion_group, criterion_main};
use pirsa_config::CompiledScope;
use pirsa_config::search_scope::SearchScope;

fn build_tree() -> PathBuf {
    let root = std::env::temp_dir().join(format!("pirsa-bench-walker-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for dir_index in 0..20 {
        let dir = root.join(format!("dir{dir_index}"));
        std::fs::create_dir_all(&dir).expect("create bench dir");
        for file_index in 0..250 {
            std::fs::write(dir.join(format!("file-{file_index}.txt")), b"x")
                .expect("write bench file");
        }
    }
    root
}

fn bench_walker(criterion: &mut Criterion) {
    let root = build_tree();
    // The temp tree lives under %LOCALAPPDATA%, which the default scope
    // excludes; use an empty exclusion list so the walk actually walks.
    let scope = Arc::new(CompiledScope::new(&SearchScope {
        exclude: Vec::new(),
        skip_dotfiles: false,
        ..SearchScope::default()
    }));

    let mut sanity_count = 0_u64;
    pirsa_fs::walk(std::slice::from_ref(&root), &scope, |_| {
        sanity_count += 1;
    });
    assert_eq!(
        sanity_count, 5_020,
        "bench tree walk should visit every entry"
    );

    criterion.bench_function("walker/walk_5k_files", |bench| {
        bench.iter(|| {
            let mut count = 0_u64;
            pirsa_fs::walk(std::slice::from_ref(&root), &scope, |_| {
                count += 1;
            });
            black_box(count)
        });
    });

    let _ = std::fs::remove_dir_all(&root);
}

criterion_group!(benches, bench_walker);
criterion_main!(benches);
