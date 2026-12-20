//! With `--features bundled`, embeds zstd-compressed helper binaries (aria2c, ffmpeg, ffprobe)
//! from `$RESHUB_BUNDLE_DIR` (default: `bundle/<target>`), prepared by `scripts/fetch-bundle.sh`.
//! Without the feature this is a no-op.
use std::{env, fs, path::PathBuf};

const NAMES: [&str; 3] = ["aria2c", "ffmpeg", "ffprobe"];

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=RESHUB_BUNDLE_DIR");
    let out = PathBuf::from(env::var("OUT_DIR").unwrap()).join("bundled.rs");
    if env::var_os("CARGO_FEATURE_BUNDLED").is_none() {
        fs::write(&out, "pub const FILES: &[(&str, &[u8])] = &[];\npub const VERSION: &str = \"\";\n").unwrap();
        return;
    }
    let target = env::var("TARGET").unwrap();
    let windows = target.contains("windows");
    let dir = env::var_os("RESHUB_BUNDLE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("bundle").join(&target));
    println!("cargo:rerun-if-changed={}", dir.display());

    let mut entries = String::new();
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325; // FNV-1a over names + compressed bytes
    let mut found = 0;
    for name in NAMES {
        let file = if windows { format!("{name}.exe") } else { name.to_string() };
        let src = dir.join(format!("{file}.zst"));
        println!("cargo:rerun-if-changed={}", src.display());
        let Ok(bytes) = fs::read(&src) else {
            println!("cargo:warning=bundled: {} not found, {name} will not be embedded", src.display());
            continue;
        };
        for b in file.as_bytes().iter().chain(bytes.iter()) {
            hash ^= *b as u64;
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        // absolute, but not canonicalize(): on Windows that yields \\?\ verbatim paths
        let abs = if src.is_absolute() {
            src.clone()
        } else {
            env::current_dir().unwrap().join(&src)
        };
        entries.push_str(&format!("    ({file:?}, include_bytes!({:?})),\n", abs.display().to_string()));
        found += 1;
    }
    if found == 0 {
        panic!(
            "feature 'bundled' enabled but no *.zst files in {} (run scripts/fetch-bundle.sh)",
            dir.display()
        );
    }
    fs::write(
        &out,
        format!("pub const FILES: &[(&str, &[u8])] = &[\n{entries}];\npub const VERSION: &str = \"{hash:016x}\";\n"),
    )
    .unwrap();
}
