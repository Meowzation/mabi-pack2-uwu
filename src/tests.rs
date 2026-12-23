//! End-to-end tests: pack, list, extract and the safety checks around them.
//! They use a made-up salt; real salts from salt_keys.json never go in tests.

use crate::common::{self, FileEntry, OpenPack};
use crate::encryption;
use crate::extract;
use crate::pack::{self, PackOptions, PathStyle};
use crate::salt_discovery;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::{Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

pub(crate) const SALT: &str = "not-a-real-salt";
pub(crate) const OTHER_SALT: &str = "another-fake-salt";

pub(crate) struct TempDir(pub PathBuf);

impl TempDir {
    pub(crate) fn new(tag: &str) -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let p = std::env::temp_dir().join(format!(
            "mabi-pack2-test-{}-{}-{}",
            tag,
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        TempDir(p)
    }

    pub(crate) fn path(&self, rel: &str) -> PathBuf {
        self.0.join(rel)
    }

    pub(crate) fn s(&self, rel: &str) -> String {
        self.path(rel).to_string_lossy().into_owned()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(crate) fn write_tree(root: &Path, files: &[(&str, &[u8])]) {
    for (rel, data) in files {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, data).unwrap();
    }
}

/// Writes a pack with arbitrary entry names, bypassing the build-folder rules.
pub(crate) fn make_pack(path: &Path, salt: &str, items: &[(&str, &[u8], bool)]) {
    let names: Vec<String> = items.iter().map(|(n, _, _)| n.to_string()).collect();
    let entries = items
        .iter()
        .map(|(n, d, c)| pack::encode_entry(n.to_string(), d.to_vec(), *c));
    pack::write_archive(&path.to_string_lossy(), salt, &names, entries).unwrap();
}

fn opts(style: PathStyle) -> PackOptions<'static> {
    PackOptions {
        compress_ext: vec![],
        salt: SALT,
        path_style: style,
        renames: HashMap::new(),
    }
}

fn read_all(pack_path: &str, salt: &str) -> BTreeMap<String, Vec<u8>> {
    let mut p = OpenPack::open(pack_path, Some(salt)).unwrap();
    (0..p.entries.len())
        .map(|i| (p.entries[i].name.clone(), p.read_entry(i).unwrap()))
        .collect()
}

fn sample_tree(root: &Path) -> Vec<(&'static str, Vec<u8>)> {
    let wav: Vec<u8> = (0..3000u32).map(|i| (i * 31 % 251) as u8).collect();
    let xml = "<effect name=\"x\">\r\n".repeat(200).into_bytes();
    let files = vec![
        ("data/sound/chick.wav", wav),
        ("data/gfx/fx/effect/test.xml", xml),
        ("data/deep/a/b/c/note.txt", b"hello".to_vec()),
    ];
    let with_wrapper: Vec<(String, &[u8])> = files
        .iter()
        .map(|(n, d)| (format!("mymod/{}", n), d.as_slice()))
        .collect();
    let refs: Vec<(&str, &[u8])> = with_wrapper.iter().map(|(n, d)| (n.as_str(), *d)).collect();
    write_tree(root, &refs);
    files
}

#[test]
fn pack_list_extract_round_trip() {
    let t = TempDir::new("roundtrip");
    let files = sample_tree(&t.path("build"));
    write_tree(&t.path("build"), &[("mymod/data/.DS_Store", b"junk"), ("mymod/data/sound/._chick.wav", b"junk")]);

    let out = t.s("etest_1.it");
    let summary = pack::run_pack_with_options(&t.s("build"), &out, &opts(PathStyle::Slash)).unwrap();
    assert_eq!(summary.files, 3);
    assert_eq!(summary.skipped_junk, 2);

    let packed = read_all(&out, SALT);
    let expected: BTreeMap<String, Vec<u8>> =
        files.iter().map(|(n, d)| (n.to_string(), d.clone())).collect();
    assert_eq!(packed, expected, "wrapper folder is not stored and junk is skipped");

    let p = OpenPack::open(&out, Some(SALT)).unwrap();
    for ent in &p.entries {
        let compressed = ent.flags & common::FLAG_COMPRESSED != 0;
        assert_eq!(compressed, !ent.name.ends_with(".wav"), "{}", ent.name);
    }

    let n = extract::run_extract_with_salt(&out, &t.s("x"), vec![], Some(SALT)).unwrap();
    assert_eq!(n, 3);
    for (name, data) in &files {
        assert_eq!(&fs::read(t.path("x").join(name)).unwrap(), data);
    }

    let n = extract::run_extract_with_salt(&out, &t.s("x2"), vec!["(?i)\\.WAV$"], Some(SALT)).unwrap();
    assert_eq!(n, 1);
}

#[test]
fn data_folder_can_be_the_input_root() {
    let t = TempDir::new("root");
    write_tree(&t.path("build"), &[("data/a.txt", b"a")]);
    let out = t.s("eroot_1.it");
    pack::run_pack_with_options(&t.s("build"), &out, &opts(PathStyle::Slash)).unwrap();
    assert_eq!(read_all(&out, SALT).keys().collect::<Vec<_>>(), vec!["data/a.txt"]);
}

#[test]
fn input_folder_rules() {
    let t = TempDir::new("rules");
    write_tree(&t.path("two"), &[("a/data/x.txt", b"x"), ("b/data/y.txt", b"y")]);
    write_tree(&t.path("none"), &[("a/x.txt", b"x")]);
    assert!(pack::resolve_pack_root(&t.s("two")).is_err());
    assert!(pack::resolve_pack_root(&t.s("none")).is_err());
    assert!(pack::resolve_pack_root(&t.s("missing")).is_err());
}

#[test]
fn output_name_rules() {
    for ok in ["eapple_1.it", "zoom_711.it", "uppercut_0.it", "zzkibeezoom_69.it", "Eapple_12345.IT"] {
        assert!(pack::validate_output_name(ok).is_ok(), "{}", ok);
    }
    for bad in ["apple_1.it", "dapple_1.it", "e_chick_1.it", "eapple_123456.it", "eapple.it", "eapple_1.zip", "eapple_x.it"] {
        assert!(pack::validate_output_name(bad).is_err(), "{}", bad);
    }
}

#[test]
fn backslash_style_round_trips() {
    let t = TempDir::new("backslash");
    let files = sample_tree(&t.path("build"));
    let out = t.s("eback_1.it");
    pack::run_pack_with_options(&t.s("build"), &out, &opts(PathStyle::Backslash)).unwrap();
    let names: Vec<String> = read_all(&out, SALT).into_keys().collect();
    assert!(names.iter().all(|n| n.contains('\\') && !n.contains('/')), "{:?}", names);

    extract::run_extract_with_salt(&out, &t.s("x"), vec![], Some(SALT)).unwrap();
    for (name, data) in &files {
        assert_eq!(&fs::read(t.path("x").join(name)).unwrap(), data);
    }
}

#[test]
fn renames_set_letter_case_and_separators_follow_the_style() {
    let t = TempDir::new("renames");
    write_tree(&t.path("build"), &[("data/Gfx/Effect.XML", b"<a/>")]);
    for (style, expected, out) in [
        (PathStyle::Slash, "data/gfx/effect.xml", "eren_1.it"),
        (PathStyle::Backslash, "data\\gfx\\effect.xml", "eren_2.it"),
    ] {
        let mut o = opts(style);
        o.renames.insert("data/gfx/effect.xml".into(), "data/gfx/effect.xml".into());
        pack::run_pack_with_options(&t.s("build"), &t.s(out), &o).unwrap();
        assert_eq!(read_all(&t.s(out), SALT).keys().collect::<Vec<_>>(), vec![expected]);
    }
}

#[test]
fn salt_discovery_finds_the_right_salt() {
    let t = TempDir::new("salt");
    let out = t.path("esalt_1.it");
    make_pack(&out, OTHER_SALT, &[("data/a.txt", b"a", true)]);
    let out = out.to_string_lossy();
    assert!(OpenPack::open(&out, Some(SALT)).is_err());
    let found =
        salt_discovery::discover_salt(&out, &[SALT.to_string(), OTHER_SALT.to_string()]).unwrap();
    assert_eq!(found.salt, OTHER_SALT);
    assert_eq!(found.index, Some(1));
    assert!(found.label().starts_with("salt #2 (fp "));
    assert!(!found.label().contains(OTHER_SALT));
    assert!(salt_discovery::discover_salt(&out, &[SALT.to_string()]).is_err());
}

#[test]
fn renamed_pack_does_not_open() {
    let t = TempDir::new("renamed");
    make_pack(&t.path("eone_1.it"), SALT, &[("data/a.txt", b"a", true)]);
    fs::rename(t.path("eone_1.it"), t.path("eone_2.it")).unwrap();
    assert!(OpenPack::open(&t.s("eone_2.it"), Some(SALT)).is_err());
}

#[test]
fn safe_relative_path_rules() {
    for ok in ["data/a.txt", "data\\gfx\\a.dds", "data//a.txt", "./data/a.txt"] {
        assert!(common::safe_relative_path(ok).is_ok(), "{}", ok);
    }
    for bad in [
        "../a.txt",
        "data/../../a.txt",
        "data\\..\\..\\a.txt",
        "/etc/passwd",
        "\\Windows\\a.dll",
        "C:\\Windows\\a.dll",
        "data/a.txt:stream",
        "",
        "./",
    ] {
        assert!(common::safe_relative_path(bad).is_err(), "{:?}", bad);
    }
}

#[test]
fn extract_refuses_packs_with_unsafe_paths() {
    let t = TempDir::new("zipslip");
    let evil = t.path("eevil_1.it");
    make_pack(&evil, SALT, &[("data/ok.txt", b"fine", false), ("data/../../escape.txt", b"bad", false)]);
    fs::create_dir_all(t.path("out/inner")).unwrap();
    let res = extract::run_extract_with_salt(&evil.to_string_lossy(), &t.s("out/inner"), vec![], Some(SALT));
    assert!(res.is_err());
    assert!(!t.path("escape.txt").exists());
    assert!(!t.path("out/escape.txt").exists());
    assert!(!t.path("out/inner/data/ok.txt").exists(), "nothing is written from a refused pack");

    // A filter that skips the unsafe entry still extracts the safe one.
    let n = extract::run_extract_with_salt(&evil.to_string_lossy(), &t.s("out/inner"), vec!["ok\\.txt$"], Some(SALT)).unwrap();
    assert_eq!(n, 1);
    assert!(t.path("out/inner/data/ok.txt").exists());
}

#[test]
fn garbage_and_truncated_packs_fail_cleanly() {
    let t = TempDir::new("garbage");
    let junk: Vec<u8> = (0..8192u32).map(|i| (i.wrapping_mul(2654435761) >> 13) as u8).collect();
    fs::write(t.path("ejunk_1.it"), &junk).unwrap();
    assert!(OpenPack::open(&t.s("ejunk_1.it"), Some(SALT)).is_err());
    fs::write(t.path("eempty_1.it"), b"").unwrap();
    assert!(OpenPack::open(&t.s("eempty_1.it"), Some(SALT)).is_err());

    let big: Vec<u8> = (0..50_000u32).map(|i| (i * 7 % 256) as u8).collect();
    make_pack(&t.path("etrunc_1.it"), SALT, &[("data/a.bin", &big, false), ("data/b.bin", &big, false)]);
    let full = fs::read(t.path("etrunc_1.it")).unwrap();
    for cut in [10usize, 200, 2000, full.len() / 2, full.len() - 100] {
        fs::write(t.path("etrunc_1.it"), &full[..cut]).unwrap();
        let ok = match OpenPack::open(&t.s("etrunc_1.it"), Some(SALT)) {
            Err(_) => false,
            Ok(mut p) => (0..p.entries.len()).all(|i| p.read_entry(i).is_ok()),
        };
        assert!(!ok, "a pack cut to {} bytes must not read cleanly", cut);
    }
}

fn forged_pack(path: &Path, ent: FileEntry, content: Vec<u8>) {
    let names = vec![ent.name.clone()];
    pack::write_archive(&path.to_string_lossy(), SALT, &names, vec![Ok((ent, content))]).unwrap();
}

#[test]
fn forged_sizes_are_refused_without_huge_allocations() {
    let t = TempDir::new("forged");
    // Claims a 4 GiB body that is not there.
    let (mut ent, content) = pack::encode_entry("data/a.bin".into(), vec![1; 10], false).unwrap();
    ent.raw_size = u32::MAX;
    forged_pack(&t.path("eforge_1.it"), ent, content);
    let mut p = OpenPack::open(&t.s("eforge_1.it"), Some(SALT)).unwrap();
    assert!(p.read_entry(0).is_err());

    // Decompresses to far more than its stated size.
    let (mut ent, content) = pack::encode_entry("data/b.xml".into(), vec![b'a'; 1_000_000], true).unwrap();
    ent.original_size = 100;
    forged_pack(&t.path("eforge_2.it"), ent, content);
    let mut p = OpenPack::open(&t.s("eforge_2.it"), Some(SALT)).unwrap();
    assert!(p.read_entry(0).is_err());
}

#[test]
fn forged_entry_count_is_refused() {
    let t = TempDir::new("count");
    let path = t.path("ecount_1.it");
    let name = "ecount_1.it";
    let mut f = fs::File::create(&path).unwrap();
    f.set_len(4096).unwrap();
    f.seek(SeekFrom::Start(encryption::gen_header_offset(name) as u64)).unwrap();
    let key = encryption::gen_header_key_with_salt(name, SALT);
    pack::write_header(0x7fff_ffff, &key, &mut f).unwrap();
    drop(f);
    let err = OpenPack::open(&path.to_string_lossy(), Some(SALT)).err().expect("must fail");
    assert!(format!("{:#}", err).contains("does not fit"), "{:#}", err);
}

#[test]
fn failed_pack_keeps_the_previous_output() {
    let t = TempDir::new("atomic");
    make_pack(&t.path("ekeep_1.it"), SALT, &[("data/a.txt", b"old", false)]);
    let before = fs::read(t.path("ekeep_1.it")).unwrap();
    let names = vec!["data/a.txt".to_string()];
    let items = vec![Err(anyhow::Error::msg("read failed"))];
    assert!(pack::write_archive(&t.s("ekeep_1.it"), SALT, &names, items).is_err());
    assert_eq!(fs::read(t.path("ekeep_1.it")).unwrap(), before);
    assert!(!t.path("ekeep_1.it.partial").exists());
}

// ---- official-pack tools (pack --match-official / --salt-from, verify, overrides) ----

use crate::official;

/// data_00001 and data_00003 use SALT with '/' paths (00003 has a newer copy
/// of a.xml); data_00002 uses OTHER_SALT with '\' paths and mixed case.
fn fake_package(t: &TempDir) -> String {
    fs::create_dir_all(t.path("package")).unwrap();
    make_pack(&t.path("package/data_00001.it"), SALT, &[("data/gfx/a.xml", b"old a", true), ("data/sound/s.wav", b"s", false)]);
    make_pack(&t.path("package/data_00002.it"), OTHER_SALT, &[("data\\Effect\\B.xml", b"b", true)]);
    make_pack(&t.path("package/data_00003.it"), SALT, &[("data/gfx/a.xml", b"new a", true)]);
    t.s("package")
}

fn salts() -> Vec<String> {
    vec![SALT.to_string(), OTHER_SALT.to_string()]
}

#[test]
fn official_names_and_load_order() {
    assert!(official::is_official_pack_name("data_01531.it"));
    assert!(official::is_official_pack_name("DATA_00000.IT"));
    for n in ["data_.it", "data_12a.it", "zzkibeezoom_69.it", "data_1.it.bak", "mydata_1.it"] {
        assert!(!official::is_official_pack_name(n), "{}", n);
    }
    let t = TempDir::new("order");
    for n in ["zoom_711.it", "data_00002.it", "Eapple_1.it", "data_00001.it", "notes.txt"] {
        fs::write(t.path(n), b"").unwrap();
    }
    let names: Vec<String> = official::sorted_pack_files(&t.s(""))
        .iter()
        .map(|p| Path::new(p).file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, vec!["data_00001.it", "data_00002.it", "Eapple_1.it", "zoom_711.it"]);
}

#[test]
fn match_official_copies_salt_and_slash_style() {
    let t = TempDir::new("match1");
    let pkg = fake_package(&t);
    let plan = official::plan_match(&["data/gfx/a.xml".into(), "data/gfx/new.dds".into()], &pkg, &salts()).unwrap();
    assert_eq!(plan.salt.salt, SALT);
    let report = plan.report.join("\n");
    assert!(report.contains("data_00003.it (1)"), "later pack wins: {}", report);
    assert!(report.contains("1 files are not in any official pack"), "{}", report);
    assert!(!report.contains(SALT));
}

#[test]
fn match_official_copies_backslashes_and_exact_case() {
    let t = TempDir::new("match2");
    let pkg = fake_package(&t);
    write_tree(&t.path("build"), &[("data/effect/b.xml", b"mine"), ("data/effect/extra.xml", b"x")]);
    let files = pack::collect_pack_files(&t.s("build")).unwrap();
    let names: Vec<String> = files
        .files
        .iter()
        .map(|r| common::normalize_name(&pack::archive_name(r, PathStyle::Slash)))
        .collect();
    let plan = official::plan_match(&names, &pkg, &salts()).unwrap();
    assert_eq!(plan.salt.salt, OTHER_SALT);

    let o = PackOptions { compress_ext: vec![], salt: &plan.salt.salt, path_style: PathStyle::Backslash, renames: plan.renames };
    let out = t.s("ematch_1.it");
    pack::run_pack_with_options(&t.s("build"), &out, &o).unwrap();
    let got: Vec<String> = read_all(&out, OTHER_SALT).into_keys().collect();
    assert_eq!(got, vec!["data\\Effect\\B.xml", "data\\effect\\extra.xml"]);
    assert!(official::run_verify(&out, Some(&t.s("build")), Some(&pkg), &salts()).unwrap());
}

#[test]
fn match_official_uses_the_most_common_salt_and_refuses_unknown_files() {
    let t = TempDir::new("match3");
    let pkg = fake_package(&t);
    let names = vec!["data/gfx/a.xml".into(), "data/sound/s.wav".into(), "data/effect/b.xml".into()];
    let plan = official::plan_match(&names, &pkg, &salts()).unwrap();
    assert_eq!(plan.salt.salt, SALT, "2 of 3 files come from SALT packs");
    let report = plan.report.join("\n");
    assert!(report.contains("2 different salts") && report.contains("data_00002.it"), "{}", report);
    assert!(!report.contains(SALT) && !report.contains(OTHER_SALT));

    assert!(official::plan_match(&["data/brand/new.txt".into()], &pkg, &salts()).is_err());
    assert!(official::plan_match(&["data/gfx/a.xml".into()], &t.s("nowhere"), &salts()).is_err());
}

#[test]
fn salt_from_reads_salt_and_style() {
    let t = TempDir::new("saltfrom");
    let pkg = fake_package(&t);
    let (s, style) = official::salt_from(&format!("{}/data_00002.it", pkg), &salts()).unwrap();
    assert_eq!(s.salt, OTHER_SALT);
    assert_eq!(style, Some(PathStyle::Backslash));
}

#[test]
fn verify_warns_on_salt_and_separators_but_fails_on_changed_bytes() {
    let t = TempDir::new("verify");
    let pkg = fake_package(&t);
    write_tree(&t.path("build"), &[("data/gfx/a.xml", b"mine")]);

    let good = t.s("egood_1.it");
    pack::run_pack_with_options(&t.s("build"), &good, &opts(PathStyle::Slash)).unwrap();
    assert!(official::run_verify(&good, Some(&t.s("build")), Some(&pkg), &salts()).unwrap());

    // A different salt or separators than the official pack is a warning, not a failure:
    // working mods commonly differ in both.
    let other_salt = t.path("ewrong_1.it");
    make_pack(&other_salt, OTHER_SALT, &[("data/gfx/a.xml", b"mine", true)]);
    assert!(official::run_verify(&other_salt.to_string_lossy(), None, Some(&pkg), &salts()).unwrap());
    let backslash = t.path("esep_1.it");
    make_pack(&backslash, SALT, &[("data\\gfx\\a.xml", b"mine", true)]);
    assert!(official::run_verify(&backslash.to_string_lossy(), None, Some(&pkg), &salts()).unwrap());

    // Build folder changed after packing.
    fs::write(t.path("build/data/gfx/a.xml"), b"edited").unwrap();
    assert!(!official::run_verify(&good, Some(&t.s("build")), None, &salts()).unwrap());
    // A file added to the build but not packed.
    fs::write(t.path("build/data/gfx/a.xml"), b"mine").unwrap();
    write_tree(&t.path("build"), &[("data/gfx/b.xml", b"b")]);
    assert!(!official::run_verify(&good, Some(&t.s("build")), None, &salts()).unwrap());
    // Unsafe paths still fail.
    let evil = t.path("eevil_1.it");
    make_pack(&evil, SALT, &[("data/../x.txt", b"x", false)]);
    assert!(!official::run_verify(&evil.to_string_lossy(), None, None, &salts()).unwrap());
}

#[test]
fn overrides_report_flags_salt_mismatch_and_collisions() {
    let t = TempDir::new("overrides");
    let pkg = fake_package(&t);
    // Replaces a.xml with the wrong salt and adds a new file.
    make_pack(&t.path("package/eone_1.it"), OTHER_SALT, &[("data/gfx/a.xml", b"m", true), ("data/new.txt", b"n", true)]);
    // Also replaces a.xml (right salt) and loads after eone.
    make_pack(&t.path("package/ztwo_1.it"), SALT, &[("data/gfx/a.xml", b"z", true)]);

    let s = official::scan(&official::sorted_pack_files(&pkg), &salts());
    assert!(s.failures.is_empty());
    let reports = official::override_report(&s.packs);
    assert_eq!(reports.len(), 2);

    let one = reports.iter().find(|r| s.packs[r.pack].file_name == "eone_1.it").unwrap();
    assert_eq!(one.comparison.per_pack.values().sum::<usize>(), 1);
    assert_eq!(one.comparison.new_files, vec!["data/new.txt"]);
    assert_eq!(one.comparison.salt_mismatch.len(), 1, "wrong salt is flagged");
    assert_eq!(one.conflicts.len(), 1);
    assert_eq!(one.conflicts[0].winner, "ztwo_1.it");

    let two = reports.iter().find(|r| s.packs[r.pack].file_name == "ztwo_1.it").unwrap();
    assert!(two.comparison.salt_mismatch.is_empty());
    assert_eq!(two.conflicts[0].others, vec!["eone_1.it"]);

    official::run_overrides(&pkg, &salts(), true).unwrap();
}

#[test]
fn extract_in_load_order_keeps_the_newest_official_copy() {
    let t = TempDir::new("loadorder");
    let pkg = fake_package(&t);
    make_pack(&t.path("package/emod_1.it"), SALT, &[("data/sound/s.wav", b"modded", false)]);
    let out = t.s("x");
    let official_only: Vec<String> = official::sorted_pack_files(&pkg)
        .into_iter()
        .filter(|p| official::is_official_pack_name(&Path::new(p).file_name().unwrap().to_string_lossy()))
        .collect();
    for p in &official_only {
        let found = salt_discovery::discover_salt(p, &salts()).unwrap();
        extract::run_extract_with_salt(p, &out, vec![], Some(&found.salt)).unwrap();
    }
    assert_eq!(fs::read(t.path("x/data/gfx/a.xml")).unwrap(), b"new a");
    assert_eq!(fs::read(t.path("x/data/sound/s.wav")).unwrap(), b"s", "custom pack was skipped");
}
