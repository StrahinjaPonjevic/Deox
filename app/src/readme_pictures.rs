//! Renders the pictures the README shows, from a made-up user folder, so they can be made again
//! when the screens change: `docs/explorer.png`, `docs/cleanup.png` and the stills the intro
//! animation in `docs/intro` is made of. Needs a GPU adapter, so it runs only on request:
//!
//! ```powershell
//! $env:DEOX_README = 1; cargo test -p deox readme_pictures
//! ```

use super::*;
use deox_core::report::KeptCopy;
use deox_core::scan::{Index, IndexBuilder};
use egui_kittest::kittest::Queryable;
use egui_kittest::{wgpu::WgpuTestRenderer, Harness};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const ROOT: &str = r"C:\Users\Alex";
const SIZE: egui::Vec2 = egui::vec2(1100.0, 720.0);
/// Twice the pixels, so the pictures stay sharp on high-density screens.
const SCALE: f32 = 2.0;
const KB: u64 = 1 << 10;
const MB: u64 = 1 << 20;
const GB: u64 = 1 << 30;
const DAY: u64 = 86_400;

/// Numbers that vary like file sizes and ages do, the same on every run.
struct Dice(u64);

impl Dice {
    /// Between `low` and `high`, small values more often than large ones.
    fn between(&mut self, low: u64, high: u64) -> u64 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        let unit = (self.0 >> 11) as f64 / (1u64 << 53) as f64;
        (low as f64 * (high as f64 / low as f64).powf(unit)) as u64
    }
}

/// Many files of one kind: folder, file name with `#` for a number, count, size range, age range in days.
type Batch = (&'static str, &'static str, u32, (u64, u64), (u64, u64));

const BATCHES: &[Batch] = &[
    (r"Videos\Vacation 2025", "clip_#.mp4", 26, (150 * MB, 1800 * MB), (200, 420)),
    (r"Videos\Screen recordings", "recording_#.mp4", 20, (30 * MB, 700 * MB), (5, 300)),
    (r"Games\Starfall\Content\Paks", "pak#.pak", 14, (200 * MB, 3 * GB), (20, 60)),
    (r"Games\Starfall\Saved", "save#.sav", 12, (KB, 4 * MB), (1, 20)),
    (r"Pictures\Camera Roll", "IMG_2#.jpg", 420, (2 * MB, 9 * MB), (3, 700)),
    (r"Pictures\Wallpapers", "wallpaper_#.png", 60, (MB, 14 * MB), (30, 900)),
    (r"Music\Library", "track_#.mp3", 320, (3 * MB, 12 * MB), (60, 1500)),
    (r"Documents\Work", "report_#.pdf", 90, (100 * KB, 25 * MB), (2, 600)),
    (r"Documents\Work", "notes_#.docx", 70, (20 * KB, 3 * MB), (2, 600)),
    (r"Documents\Taxes", "statement_#.pdf", 36, (60 * KB, 2 * MB), (40, 1100)),
    (r"Projects\website\node_modules\react\cjs", "react_#.js", 40, (4 * KB, 900 * KB), (120, 130)),
    (r"Projects\website\node_modules\typescript\lib", "lib_#.js", 60, (20 * KB, 9 * MB), (120, 130)),
    (r"Projects\website\node_modules\esbuild\bin", "esbuild_#.exe", 3, (9 * MB, 11 * MB), (120, 130)),
    (r"Projects\website\node_modules\webpack\lib", "plugin_#.js", 120, (2 * KB, 300 * KB), (120, 130)),
    (r"Projects\website\src", "component_#.tsx", 45, (2 * KB, 40 * KB), (100, 140)),
    (r"Projects\engine\target\debug\deps", "libdep_#.rlib", 160, (200 * KB, 60 * MB), (90, 95)),
    (r"Projects\engine\target\debug\incremental", "query_#.bin", 200, (50 * KB, 8 * MB), (90, 95)),
    (r"Projects\engine\src", "module_#.rs", 50, (2 * KB, 90 * KB), (90, 100)),
    (r"AppData\Local\Temp", "tmp#.tmp", 60, (4 * KB, 90 * MB), (8, 300)),
    (r"AppData\Local\Google\Chrome\User Data\Default\Cache\Cache_Data", "f_00#", 90, (KB, 12 * MB), (8, 40)),
    (r"AppData\Local\npm-cache\_cacache\content-v2\sha512", "#", 80, (10 * KB, 18 * MB), (30, 200)),
    (r"AppData\Local\D3DSCache\starfall", "shader_#.bin", 40, (100 * KB, 40 * MB), (20, 60)),
    (r"AppData\Local\ClipStudio Video", "render_#.cache", 30, (5 * MB, 120 * MB), (400, 500)),
];

/// Single files: path, size, age in days.
const SINGLES: &[(&str, u64, u64)] = &[
    (r"Downloads\ubuntu-24.04-desktop-amd64.iso", 5_900 * MB, 410),
    (r"Downloads\vm-backup.vhdx", 9_400 * MB, 380),
    (r"Downloads\photo-editor-setup.exe", 420 * MB, 260),
    (r"Downloads\holiday-photos.zip", 2_100 * MB, 220),
    (r"Downloads\holiday-photos (1).zip", 2_100 * MB, 219),
    (r"Downloads\invoice-march.pdf", 300 * KB, 30),
    (r"Documents\Work\report_12 (1).pdf", 18 * MB, 90),
    (r"Pictures\Wallpapers\wallpaper_3 - Copy.png", 11 * MB, 400),
];

/// The made-up user folder, with the time of each file counted back from `now`.
fn index(now: SystemTime) -> Index {
    let root = Path::new(ROOT);
    let mut builder = IndexBuilder::new(root);
    let mut dice = Dice(7);
    for &(folder, name, count, (small, large), (new, old)) in BATCHES {
        for n in 0..count {
            let size = dice.between(small, large);
            let age = dice.between(new, old);
            let path = root.join(folder).join(name.replace('#', &n.to_string()));
            builder.file(&path, size, Some(now - Duration::from_secs(age * DAY)));
        }
    }
    for &(path, size, age) in SINGLES {
        builder.file(&root.join(path), size, Some(now - Duration::from_secs(age * DAY)));
    }
    for folder in [r"Projects\engine\assets\unused", r"Documents\Old exports\2023", r"Games\Starfall\Mods"] {
        builder.dir(&root.join(folder));
    }
    builder.finish()
}

/// What the rules would suggest in that folder, named and explained as the real ones are.
fn findings(index: &Index) -> Vec<Finding> {
    let root = Path::new(ROOT);
    let files: Vec<(PathBuf, u64, Option<SystemTime>)> =
        index.files.iter().map(|f| (index.file_path(f), f.size, f.modified)).collect();
    let item = |path: PathBuf, size, modified, category, confidence, rule: &str, reason: &str| Finding {
        path,
        size,
        modified,
        category,
        confidence,
        rule: rule.into(),
        reason: reason.into(),
        uninstall: None,
        kept: None,
    };
    let mut found = Vec::new();
    let each_file = [
        (r"AppData\Local\Temp", Category::Temp, "User temporary files", "Temporary files that applications leave behind; not touched for over a week."),
        (r"AppData\Local\Google\Chrome\User Data\Default\Cache", Category::AppCache, "Browser cache", "Cached web content of a browser profile; pages are downloaded again."),
        (r"AppData\Local\npm-cache", Category::AppCache, "Package manager caches", "Downloaded packages; fetched again on the next install or build (needs internet)."),
        (r"AppData\Local\D3DSCache", Category::AppCache, "DirectX shader cache", "Compiled shaders; games and drivers rebuild them on next launch."),
    ];
    for (folder, category, rule, reason) in each_file {
        for (path, size, modified) in files.iter().filter(|f| f.0.starts_with(root.join(folder))) {
            found.push(item(path.clone(), *size, *modified, category, Confidence::Safe, rule, reason));
        }
    }
    let total = |folder: &Path| files.iter().filter(|f| f.0.starts_with(folder)).map(|f| f.1).sum::<u64>();
    let whole = [
        (r"Projects\website\node_modules", Category::DevArtifact, "Node.js dependencies", "Installed dependencies of an inactive project; `npm install` restores them."),
        (r"Projects\engine\target", Category::DevArtifact, "Rust and Maven build output", "Build output of an inactive Rust or Maven project; the next build recreates it."),
        (r"AppData\Local\ClipStudio Video", Category::OrphanedAppData, "Orphaned app data", "No matching installed program or running process found; nothing inside changed in 400 days. Check before removing — it may hold saves or settings, and portable apps may still use it."),
    ];
    for (folder, category, rule, reason) in whole {
        let path = root.join(folder);
        found.push(item(path.clone(), total(&path), None, category, Confidence::Review, rule, reason));
    }
    let single = |path: &str| files.iter().find(|f| f.0 == root.join(path)).cloned().unwrap();
    let old = [
        (r"Downloads\vm-backup.vhdx", "Old virtual disks", "A virtual disk, not changed in over six months. It can hold a whole virtual machine and every file in it."),
        (r"Downloads\ubuntu-24.04-desktop-amd64.iso", "Old archives and disc images", "A large archive or disc image, not changed in over six months. Check that you still need it."),
        (r"Downloads\photo-editor-setup.exe", "Old installers in Downloads", "A large program or installer, not changed in over six months. An installed program keeps working without its installer."),
    ];
    for (path, rule, reason) in old {
        let (path, size, modified) = single(path);
        found.push(item(path, size, modified, Category::OldLarge, Confidence::Review, rule, reason));
    }
    let copies = [
        (r"Downloads\holiday-photos (1).zip", r"Downloads\holiday-photos.zip"),
        (r"Documents\Work\report_12 (1).pdf", r"Documents\Work\report_12.pdf"),
        (r"Pictures\Wallpapers\wallpaper_3 - Copy.png", r"Pictures\Wallpapers\wallpaper_3.png"),
    ];
    for (copy, original) in copies {
        let (path, size, modified) = single(copy);
        let kept = Some(KeptCopy { path: root.join(original), modified: None, protected: false });
        let reason = "Same content as the copy that stays.";
        found.push(Finding { kept, ..item(path, size, modified, Category::Duplicate, Confidence::Review, "Duplicate files", reason) });
    }
    for folder in [r"Projects\engine\assets\unused", r"Documents\Old exports"] {
        let reason = "Holds no files, at most other empty folders. Some programs expect a folder to be there, so check where it is first.";
        found.push(item(root.join(folder), 0, None, Category::EmptyFolder, Confidence::Review, "Empty folders", reason));
    }
    found
}

fn harness(make: impl FnOnce(&mut DeoxApp) + 'static) -> Harness<'static, DeoxApp> {
    Harness::builder()
        .with_size(SIZE)
        .with_pixels_per_point(SCALE)
        .with_step_dt(0.05)
        .with_max_steps(80)
        .with_context_setup(configure_theme)
        .with_render_cursor(false)
        .renderer(WgpuTestRenderer::new())
        .build_eframe(|cc| {
            let mut app = DeoxApp::new(cc.egui_ctx.clone());
            app.root = ROOT.into();
            make(&mut app);
            app
        })
}

/// Saves what the window shows at `path`.
fn save(harness: &mut Harness<'_, DeoxApp>, path: &Path) {
    // Long enough for the bars that fill in after a scan to settle.
    for _ in 0..40 {
        harness.step();
    }
    harness.run();
    harness.render().expect("render").save(path).unwrap();
}

#[test]
fn readme_pictures() {
    if std::env::var_os("DEOX_README").is_none() {
        return;
    }
    let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs");
    let now = SystemTime::now();
    // The stills the intro animation is made of, in `docs/intro`, with the fonts it shares with the app.
    let intro = docs.join(r"intro\public");
    std::fs::create_dir_all(intro.join("fonts")).unwrap();
    for font in ["Lato-Light.ttf", "JetBrainsMono.ttf"] {
        let bundled = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/fonts").join(font);
        std::fs::copy(bundled, intro.join("fonts").join(font)).unwrap();
    }

    for (n, part) in [0.1, 0.25, 0.4, 0.55, 0.7, 0.85].into_iter().enumerate() {
        save(&mut scanning(now, part), &intro.join(format!("scan_{}.png", n + 1)));
    }

    let mut results = harness(move |app| {
        let index = index(now);
        let findings = findings(&index);
        let tree = FolderTree::build(&index, &findings);
        let files = index.files.len() as u64;
        app.set_results(findings, files, 0, Some(Scanned { index, tree }));
    });
    save(&mut results, &docs.join("explorer.png"));
    std::fs::copy(docs.join("explorer.png"), intro.join("explorer.png")).unwrap();

    results.get_by_label_contains("Videos, ").click();
    save(&mut results, &intro.join("videos.png"));

    results.get_by_label_contains("Cleanup (").click();
    results.state_mut().collapsed.extend([Category::Temp, Category::AppCache]);
    results.state_mut().rebuild_rows();
    save(&mut results, &docs.join("cleanup.png"));
    std::fs::copy(docs.join("cleanup.png"), intro.join("cleanup.png")).unwrap();

    results.get_by_label("Move to Recycle Bin…").click();
    save(&mut results, &intro.join("confirm.png"));
}

/// The scan screen when `part` of the made-up folder is read, in the order it is listed.
fn scanning(now: SystemTime, part: f64) -> Harness<'static, DeoxApp> {
    harness(move |app| {
        let index = index(now);
        let shown = (index.files.len() as f64 * part) as usize;
        let mut live = LiveTree::new(Path::new(ROOT));
        for file in &index.files[..shown] {
            live.add(&index.file_path(file), file.size);
        }
        app.phase = Phase::Scanning;
        app.scan_root = ROOT.into();
        app.status = "Step 1 of 4: scanning files…".into();
        app.files_seen = shown as u64;
        app.bytes_seen = index.files[..shown].iter().map(|f| f.size).sum();
        app.scan_folder = index.dir_path(index.files[shown].dir).display().to_string();
        app.live_tree = Some(Arc::new(Mutex::new(live)));
        app.scan_view = View::Map;
    })
}
