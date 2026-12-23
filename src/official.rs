//! Package-folder tools: compare custom packs with the official `data_*.it` packs.
//!
//! Salts: a replacement does not need the salt of the pack it replaces (Uiscias
//! packs every mod with one salt and they work). Differences are reported as
//! information only.
//!
//! Load order is inferred, not confirmed: packs appear to load in file-name
//! order with later packs overriding earlier ones. That is why custom pack
//! names must start after "d" (after "data_"). Every "wins" or "effective"
//! statement here relies on that ordering.

use crate::common::{normalize_name, safe_relative_path, OpenPack};
use crate::pack::{self, PathStyle};
use crate::salt_discovery::{self, SaltMatch};
use anyhow::{Context, Error};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

/// True for the game's own packs: `data_<digits>.it`.
pub fn is_official_pack_name(file_name: &str) -> bool {
    let lower = file_name.to_ascii_lowercase();
    lower
        .strip_prefix("data_")
        .and_then(|r| r.strip_suffix(".it"))
        .map_or(false, |d| !d.is_empty() && d.chars().all(|c| c.is_ascii_digit()))
}

/// The .it files in a folder (or the single file given), in inferred load order.
pub fn sorted_pack_files(input: &str) -> Vec<String> {
    let path = Path::new(input);
    if !path.is_dir() {
        return vec![input.to_string()];
    }
    let mut files: Vec<(String, String)> = std::fs::read_dir(path)
        .map(|rd| {
            rd.flatten()
                .filter_map(|e| {
                    let name = e.file_name().to_str()?.to_string();
                    if name.to_ascii_lowercase().ends_with(".it") {
                        Some((name.to_ascii_lowercase(), e.path().to_string_lossy().into_owned()))
                    } else {
                        None
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    files.sort();
    files.into_iter().map(|(_, p)| p).collect()
}

fn file_name_of(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string())
}

pub struct ScannedPack {
    pub path: String,
    pub file_name: String,
    pub official: bool,
    pub salt: SaltMatch,
    pub names: Vec<String>,
}

pub struct Scan {
    pub packs: Vec<ScannedPack>,
    /// Packs that could not be opened: (file name, reason).
    pub failures: Vec<(String, String)>,
}

pub fn scan(paths: &[String], salts: &[String]) -> Scan {
    let mut packs = Vec::new();
    let mut failures = Vec::new();
    for path in paths {
        let file_name = file_name_of(path);
        let opened = salt_discovery::discover_and_open(path, salts)
            .map(|(salt, p)| (salt, p.entries.into_iter().map(|e| e.name).collect::<Vec<_>>()));
        match opened {
            Ok((salt, names)) => packs.push(ScannedPack {
                path: path.clone(),
                official: is_official_pack_name(&file_name),
                file_name,
                salt,
                names,
            }),
            Err(e) => failures.push((file_name, format!("{}", e))),
        }
    }
    Scan { packs, failures }
}

/// The separator style shared by every name, or None if they mix both.
pub fn style_of<'a, I: IntoIterator<Item = &'a String>>(names: I) -> Option<PathStyle> {
    let (mut slash, mut back) = (false, false);
    for n in names {
        slash |= n.contains('/');
        back |= n.contains('\\');
    }
    match (slash, back) {
        (true, false) => Some(PathStyle::Slash),
        (false, true) => Some(PathStyle::Backslash),
        _ => None,
    }
}

/// normalized name -> (pack index, exact name) for the official pack that
/// provides each file, keeping the last one in load order.
pub fn official_index(packs: &[ScannedPack]) -> HashMap<String, (usize, String)> {
    let mut idx = HashMap::new();
    for (i, p) in packs.iter().enumerate() {
        if !p.official {
            continue;
        }
        for n in &p.names {
            idx.insert(normalize_name(n), (i, n.clone()));
        }
    }
    idx
}

/// How a set of archive names lines up with the official packs.
#[derive(Default)]
pub struct OfficialComparison {
    /// official pack index -> how many of our files it provides
    pub per_pack: BTreeMap<usize, usize>,
    pub new_files: Vec<String>,
    /// official pack index -> files whose salt differs from ours
    pub salt_mismatch: BTreeMap<usize, usize>,
    /// (ours, official) where only the separators differ
    pub separator_mismatch: Vec<(String, String)>,
    /// (ours, official) where only letter case differs
    pub case_mismatch: Vec<(String, String)>,
}

pub fn compare_with_official(
    names: &[String],
    our_salt: &str,
    packs: &[ScannedPack],
    idx: &HashMap<String, (usize, String)>,
) -> OfficialComparison {
    let mut c = OfficialComparison::default();
    let mut seen = HashSet::new();
    for n in names {
        let norm = normalize_name(n);
        if !seen.insert(norm.clone()) {
            continue;
        }
        match idx.get(&norm) {
            None => c.new_files.push(n.clone()),
            Some((pi, exact)) => {
                *c.per_pack.entry(*pi).or_default() += 1;
                if packs[*pi].salt.salt != our_salt {
                    *c.salt_mismatch.entry(*pi).or_default() += 1;
                }
                if n != exact {
                    let sep_differs = n.chars().zip(exact.chars()).any(|(a, b)| {
                        (a == '/' && b == '\\') || (a == '\\' && b == '/')
                    });
                    if sep_differs {
                        c.separator_mismatch.push((n.clone(), exact.clone()));
                    } else {
                        c.case_mismatch.push((n.clone(), exact.clone()));
                    }
                }
            }
        }
    }
    c
}

fn pack_counts(packs: &[ScannedPack], counts: &BTreeMap<usize, usize>) -> String {
    counts
        .iter()
        .map(|(i, n)| format!("{} ({})", packs[*i].file_name, n))
        .collect::<Vec<_>>()
        .join(", ")
}

fn official_scan(package_dir: &str, salts: &[String]) -> Result<Scan, Error> {
    let paths: Vec<String> = sorted_pack_files(package_dir)
        .into_iter()
        .filter(|p| is_official_pack_name(&file_name_of(p)))
        .collect();
    if paths.is_empty() {
        return Err(Error::msg(format!("No official data_*.it packs found in {}", package_dir)));
    }
    let s = scan(&paths, salts);
    if s.packs.is_empty() {
        return Err(Error::msg(format!(
            "None of the {} official packs in {} could be opened with the salts in salt_keys.json",
            paths.len(),
            package_dir
        )));
    }
    Ok(s)
}

fn failures_note(failures: &[(String, String)]) -> Option<String> {
    if failures.is_empty() {
        return None;
    }
    let names: Vec<&str> = failures.iter().take(5).map(|(n, _)| n.as_str()).collect();
    Some(format!(
        "Could not open {} official packs (skipped): {}{}",
        failures.len(),
        names.join(", "),
        if failures.len() > 5 { ", ..." } else { "" }
    ))
}

pub struct MatchPlan {
    pub salt: SaltMatch,
    /// normalized name -> exact official name
    pub renames: HashMap<String, String>,
    pub report: Vec<String>,
}

/// Works out the salt and exact spelling for a mod from the official packs
/// holding the files it replaces. Separators are left to the caller: official
/// packs store '/', while packs made on Windows (most working mods) store '\'.
pub fn plan_match(our_names: &[String], package_dir: &str, salts: &[String]) -> Result<MatchPlan, Error> {
    let s = official_scan(package_dir, salts)?;
    let idx = official_index(&s.packs);

    let mut matched: Vec<(String, usize, String)> = Vec::new();
    let mut new_files = 0usize;
    for n in our_names {
        match idx.get(&normalize_name(n)) {
            Some((pi, exact)) => matched.push((n.clone(), *pi, exact.clone())),
            None => new_files += 1,
        }
    }
    if matched.is_empty() {
        return Err(Error::msg(format!(
            "None of the {} files exist in the official packs in {}. For new files, choose the salt with -s or --salt-from.",
            our_names.len(),
            package_dir
        )));
    }

    // Group by salt; use the salt that covers the most files.
    let mut by_salt: BTreeMap<String, Vec<&(String, usize, String)>> = BTreeMap::new();
    for m in &matched {
        by_salt
            .entry(salt_discovery::fingerprint(&s.packs[m.1].salt.salt))
            .or_default()
            .push(m);
    }
    let mut groups: Vec<_> = by_salt.into_values().collect();
    groups.sort_by_key(|g| std::cmp::Reverse(g.len()));
    let salt = s.packs[groups[0][0].1].salt.clone();

    let mut per_pack: BTreeMap<usize, usize> = BTreeMap::new();
    for m in &matched {
        *per_pack.entry(m.1).or_default() += 1;
    }
    let renames: HashMap<String, String> = matched
        .iter()
        .map(|(n, _, exact)| (normalize_name(n), exact.replace('\\', "/")))
        .collect();
    let respelled = matched
        .iter()
        .filter(|(n, _, exact)| n.replace('\\', "/") != exact.replace('\\', "/"))
        .count();

    let mut report = vec![
        format!(
            "Matched {} of {} files in official packs: {}",
            matched.len(),
            our_names.len(),
            pack_counts(&s.packs, &per_pack)
        ),
        format!("Salt: {} (from those packs)", salt.label()),
    ];
    if groups.len() > 1 {
        let others: Vec<String> = groups[1..]
            .iter()
            .map(|g| {
                let mut packs: Vec<&str> = g.iter().map(|m| s.packs[m.1].file_name.as_str()).collect();
                packs.dedup();
                format!("{} files from {} ({})", g.len(), packs.join(", "), s.packs[g[0].1].salt.label())
            })
            .collect();
        report.push(format!(
            "Note: the replaced files come from packs with {} different salts; using the most common one. Others: {}",
            groups.len(),
            others.join("; ")
        ));
    }
    if respelled > 0 {
        report.push(format!("Using the official letter case for {} files", respelled));
    }
    if new_files > 0 {
        report.push(format!("{} files are not in any official pack (new files)", new_files));
    }
    if let Some(note) = failures_note(&s.failures) {
        report.push(note);
    }
    Ok(MatchPlan { salt, renames, report })
}

/// Salt and separator style of an existing pack, for `pack --salt-from`.
pub fn salt_from(pack_path: &str, salts: &[String]) -> Result<(SaltMatch, Option<PathStyle>), Error> {
    let salt = salt_discovery::discover_salt(pack_path, salts)
        .with_context(|| format!("cannot open {} with the salts in salt_keys.json", pack_path))?;
    let p = OpenPack::open(pack_path, Some(&salt.salt))?;
    let names: Vec<String> = p.entries.into_iter().map(|e| e.name).collect();
    Ok((salt, style_of(names.iter())))
}

pub struct Conflict {
    pub name: String,
    pub others: Vec<String>,
    pub winner: String,
}

pub struct CustomPackReport {
    pub pack: usize,
    pub comparison: OfficialComparison,
    pub conflicts: Vec<Conflict>,
}

pub fn override_report(packs: &[ScannedPack]) -> Vec<CustomPackReport> {
    let idx = official_index(packs);
    let mut owners: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, p) in packs.iter().enumerate() {
        let mut seen = HashSet::new();
        for n in &p.names {
            let norm = normalize_name(n);
            if seen.insert(norm.clone()) {
                owners.entry(norm).or_default().push(i);
            }
        }
    }

    let mut reports = Vec::new();
    for (ci, cp) in packs.iter().enumerate().filter(|(_, p)| !p.official) {
        let comparison = compare_with_official(&cp.names, &cp.salt.salt, packs, &idx);
        let mut conflicts = Vec::new();
        let mut seen = HashSet::new();
        for n in &cp.names {
            let norm = normalize_name(n);
            if !seen.insert(norm.clone()) {
                continue;
            }
            let os = &owners[&norm];
            let others: Vec<String> = os
                .iter()
                .filter(|&&i| i != ci && !packs[i].official)
                .map(|&i| packs[i].file_name.clone())
                .collect();
            if !others.is_empty() {
                conflicts.push(Conflict {
                    name: n.clone(),
                    others,
                    winner: packs[*os.last().unwrap()].file_name.clone(),
                });
            }
        }
        reports.push(CustomPackReport {
            pack: ci,
            comparison,
            conflicts,
        });
    }
    reports
}

pub fn run_overrides(package_dir: &str, salts: &[String], details: bool) -> Result<(), Error> {
    let paths = sorted_pack_files(package_dir);
    if paths.is_empty() {
        return Err(Error::msg(format!("No .it files found in {}", package_dir)));
    }
    let s = scan(&paths, salts);
    let official = s.packs.iter().filter(|p| p.official).count();
    println!(
        "{} packs opened: {} official, {} custom (load order inferred from file names)",
        s.packs.len(),
        official,
        s.packs.len() - official
    );
    if official == 0 {
        println!("No official data_*.it packs here, so only collisions between custom packs can be checked.");
    }

    for r in override_report(&s.packs) {
        let cp = &s.packs[r.pack];
        let c = &r.comparison;
        println!("\n== {} ({}, {} files) ==", cp.file_name, cp.salt.label(), cp.names.len());
        let overridden: usize = c.per_pack.values().sum();
        if overridden > 0 {
            println!("  Replaces {} official files: {}", overridden, pack_counts(&s.packs, &c.per_pack));
        }
        if official > 0 && !c.new_files.is_empty() {
            println!("  {} new files not in any official pack", c.new_files.len());
        }
        if overridden > 0 {
            let replaced_packs = c.per_pack.len();
            let differing = c.salt_mismatch.len();
            if differing == 0 {
                println!("  Salt: same as all {} replaced official packs", replaced_packs);
            } else {
                let mut salts: Vec<String> = c
                    .salt_mismatch
                    .keys()
                    .map(|pi| s.packs[*pi].salt.label())
                    .collect();
                salts.sort();
                salts.dedup();
                println!(
                    "  Salt: differs from {} of {} replaced official packs (they use {})",
                    differing,
                    replaced_packs,
                    salts.join(", ")
                );
            }
            if let Some(style) = style_of(cp.names.iter()) {
                let note = match (c.separator_mismatch.is_empty(), style) {
                    (true, _) => "",
                    (false, PathStyle::Backslash) => " (official files use '/')",
                    (false, _) => " (official files use '\\')",
                };
                println!("  Paths: {}{}", style.describe(), note);
            }
        }
        if !c.case_mismatch.is_empty() {
            println!("  Note: {} paths differ from the official files only in letter case", c.case_mismatch.len());
        }
        if official > 0 && !s.packs.iter().any(|p| p.official && p.salt.salt == cp.salt.salt) {
            println!("  WARNING: no current official pack uses this salt; the game may no longer accept it");
        }
        if !r.conflicts.is_empty() {
            println!("  {} files are also in other custom packs:", r.conflicts.len());
            for k in &r.conflicts {
                println!("    {}: also in {}; {} loads last", k.name, k.others.join(", "), k.winner);
            }
        }
        if details && overridden > 0 {
            let idx = official_index(&s.packs);
            println!("  Replaced files:");
            for n in &cp.names {
                if let Some((pi, _)) = idx.get(&normalize_name(n)) {
                    println!("    {}  <- {}", n, s.packs[*pi].file_name);
                }
            }
        }
    }
    if s.packs.iter().all(|p| p.official) {
        println!("\nNo custom packs found.");
    }
    if !s.failures.is_empty() {
        println!("\nCould not open {} packs:", s.failures.len());
        for (n, e) in &s.failures {
            println!("  {}: {}", n, e);
        }
    }
    Ok(())
}

struct Checks {
    fails: usize,
    warns: usize,
}

impl Checks {
    fn pass(&mut self, msg: String) {
        println!("PASS  {}", msg);
    }
    fn fail(&mut self, msg: String) {
        self.fails += 1;
        println!("FAIL  {}", msg);
    }
    fn warn(&mut self, msg: String) {
        self.warns += 1;
        println!("WARN  {}", msg);
    }
    fn info(&mut self, msg: String) {
        println!("INFO  {}", msg);
    }
}

fn sample(items: &[String]) -> String {
    let mut s = items.iter().take(5).cloned().collect::<Vec<_>>().join(", ");
    if items.len() > 5 {
        s.push_str(&format!(", ... ({} total)", items.len()));
    }
    s
}

/// Checks a finished pack. Returns Ok(true) when nothing failed.
pub fn run_verify(
    pack_path: &str,
    build: Option<&str>,
    package_dir: Option<&str>,
    salts: &[String],
) -> Result<bool, Error> {
    let found = salt_discovery::discover_salt(pack_path, salts)
        .with_context(|| format!("cannot open {} with the salts in salt_keys.json", pack_path))?;
    let mut p = OpenPack::open(pack_path, Some(&found.salt))?;
    let names: Vec<String> = p.entries.iter().map(|e| e.name.clone()).collect();
    println!("Verifying {} ({}, {} files)", pack_path, found.label(), names.len());
    let mut ck = Checks { fails: 0, warns: 0 };

    match pack::validate_output_name(pack_path) {
        Ok(()) => ck.pass("file name follows <name>_<number>.it and starts after 'd'".into()),
        Err(_) => ck.fail("file name does not follow <name>_<number>.it starting with a letter after 'd'".into()),
    }

    if names.is_empty() {
        ck.fail("pack is empty".into());
    }
    let bad_paths: Vec<String> = names
        .iter()
        .filter(|n| safe_relative_path(n).is_err() || !normalize_name(n).starts_with("data/"))
        .cloned()
        .collect();
    if bad_paths.is_empty() {
        ck.pass("every path is safe and starts with data/".into());
    } else {
        ck.fail(format!("paths that are unsafe or outside data/: {}", sample(&bad_paths)));
    }

    let mut seen = HashSet::new();
    let dups: Vec<String> = names.iter().filter(|n| !seen.insert(normalize_name(n))).cloned().collect();
    if !dups.is_empty() {
        ck.fail(format!("the same file is stored more than once: {}", sample(&dups)));
    }

    let junk: Vec<String> = names
        .iter()
        .filter(|n| pack::is_junk_file(n.rsplit(|c| c == '/' || c == '\\').next().unwrap_or(n)))
        .cloned()
        .collect();
    if !junk.is_empty() {
        ck.warn(format!("contains OS clutter files: {}", sample(&junk)));
    }

    match style_of(names.iter()) {
        Some(style) => ck.pass(format!("all paths use {}", style.describe())),
        None if names.iter().any(|n| n.contains('/') || n.contains('\\')) => {
            ck.warn("paths mix '/' and '\\' separators".into())
        }
        None => {}
    }

    let mut contents: HashMap<String, Vec<u8>> = HashMap::new();
    let mut unreadable = Vec::new();
    for i in 0..p.entries.len() {
        match p.read_entry(i) {
            Ok(data) => {
                contents.insert(normalize_name(&p.entries[i].name), data);
            }
            Err(e) => unreadable.push(format!("{} ({})", p.entries[i].name, e)),
        }
    }
    if unreadable.is_empty() {
        ck.pass(format!("all {} files decrypt and decompress", names.len()));
    } else {
        ck.fail(format!("unreadable files: {}", sample(&unreadable)));
    }

    if let Some(build) = build {
        let files = pack::collect_pack_files(build)?;
        let mut build_map: BTreeMap<String, (String, std::path::PathBuf)> = BTreeMap::new();
        for rel in &files.files {
            let name = pack::archive_name(rel, PathStyle::Slash);
            build_map.insert(normalize_name(&name), (name, files.root.join(rel)));
        }
        let pack_set: HashSet<String> = names.iter().map(|n| normalize_name(n)).collect();
        let missing: Vec<String> = build_map
            .iter()
            .filter(|(k, _)| !pack_set.contains(*k))
            .map(|(_, v)| v.0.clone())
            .collect();
        let extra: Vec<String> = names
            .iter()
            .filter(|n| !build_map.contains_key(&normalize_name(n)))
            .cloned()
            .collect();
        let mut differ = Vec::new();
        for (k, (name, path)) in &build_map {
            if let Some(data) = contents.get(k) {
                let on_disk = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
                if &on_disk != data {
                    differ.push(name.clone());
                }
            }
        }
        if missing.is_empty() && extra.is_empty() && differ.is_empty() {
            ck.pass(format!("matches the build folder byte for byte ({} files)", build_map.len()));
        } else {
            if !missing.is_empty() {
                ck.fail(format!("in the build folder but not the pack: {}", sample(&missing)));
            }
            if !extra.is_empty() {
                ck.fail(format!("in the pack but not the build folder: {}", sample(&extra)));
            }
            if !differ.is_empty() {
                ck.fail(format!("contents differ from the build folder: {}", sample(&differ)));
            }
        }
        if !files.skipped_junk.is_empty() {
            ck.info(format!(
                "build folder has {} OS clutter files, which pack skips",
                files.skipped_junk.len()
            ));
        }
    }

    if let Some(dir) = package_dir {
        let s = official_scan(dir, salts)?;
        let idx = official_index(&s.packs);
        let c = compare_with_official(&names, &found.salt, &s.packs, &idx);
        if c.per_pack.is_empty() {
            ck.info("no files replace official files; salt and separators cannot be checked against them".into());
        } else {
            if c.salt_mismatch.is_empty() {
                ck.info(format!(
                    "same salt as the official packs it replaces: {}",
                    pack_counts(&s.packs, &c.per_pack)
                ));
            } else {
                ck.info(format!(
                    "salt differs from {} of {} official packs it replaces; that is normal (working mod sets use one salt for every pack)",
                    c.salt_mismatch.len(),
                    c.per_pack.len()
                ));
            }
            if !c.separator_mismatch.is_empty() {
                let (ours, theirs) = &c.separator_mismatch[0];
                ck.info(format!(
                    "{} paths use different separators than the official files (e.g. {} vs {}); packs made on Windows normally use '\\'",
                    c.separator_mismatch.len(),
                    ours,
                    theirs
                ));
            }
            if !c.case_mismatch.is_empty() {
                let (ours, theirs) = &c.case_mismatch[0];
                ck.warn(format!(
                    "{} paths differ from the official files only in letter case (e.g. {} vs {})",
                    c.case_mismatch.len(),
                    ours,
                    theirs
                ));
            }
        }
        if !c.new_files.is_empty() {
            ck.info(format!("{} files are not in any official pack (new files)", c.new_files.len()));
        }
        if !s.packs.iter().any(|p| p.salt.salt == found.salt) {
            ck.warn(format!(
                "no current official pack uses {}; it may be a salt the game no longer accepts",
                found.label()
            ));
        }
        if let Some(note) = failures_note(&s.failures) {
            ck.warn(note);
        }
    }

    println!(
        "Result: {} ({} failed, {} warnings). In-game behavior still needs an in-game test.",
        if ck.fails == 0 { "PASS" } else { "FAIL" },
        ck.fails,
        ck.warns
    );
    Ok(ck.fails == 0)
}
