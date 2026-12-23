use crate::common::{self, OpenPack};
use anyhow::{Context, Error};
use serde::Deserialize;
use std::fs::File;
use std::io::{BufReader, Cursor, Read};
use std::sync::OnceLock;

/// JSON format for salt_keys.json
#[derive(Deserialize)]
struct SaltKeyConfig {
    #[serde(default)]
    salt_keys: Vec<String>,
}

/// A salt that opened a pack. Print `label()`, never `salt`.
#[derive(Clone, Debug)]
pub struct SaltMatch {
    pub salt: String,
    /// Position in salt_keys.json, if the salt came from there.
    pub index: Option<usize>,
}

impl SaltMatch {
    pub fn label(&self) -> String {
        salt_label(&self.salt, self.index)
    }
}

/// Short, stable fingerprint so two packs' salts can be compared without
/// printing either salt (FNV-1a, first 32 bits).
pub fn fingerprint(salt: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in salt.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{:08x}", (h >> 32) as u32)
}

pub fn salt_label(salt: &str, index: Option<usize>) -> String {
    match index {
        Some(i) => format!("salt #{} (fp {})", i + 1, fingerprint(salt)),
        None => format!("custom salt (fp {})", fingerprint(salt)),
    }
}

/// Label for a salt value, numbered by its position in salt_keys.json.
pub fn describe_salt(salt: &str) -> String {
    let index = get_json_salts().iter().position(|s| s == salt);
    salt_label(salt, index)
}

fn cached_json_salts() -> &'static Result<Vec<String>, String> {
    static SALTS: OnceLock<Result<Vec<String>, String>> = OnceLock::new();
    SALTS.get_or_init(|| load_salt_keys_from_json().map_err(|e| format!("{:?}", e)))
}

/// Salts loaded from salt_keys.json, or empty vec if the file is missing/invalid.
pub fn get_json_salts() -> Vec<String> {
    match cached_json_salts() {
        Ok(v) => v.clone(),
        Err(e) => {
            println!("ERROR loading salts: {}", e);
            Vec::new()
        }
    }
}

/// Load salts from salt_keys.json (returns an error if missing/invalid).
fn load_salt_keys_from_json() -> Result<Vec<String>, Error> {
    let mut candidate_paths = vec![std::path::PathBuf::from("salt_keys.json")];
    if let Ok(exe_path) = std::env::current_exe() {
        if let Some(parent) = exe_path.parent() {
            candidate_paths.push(parent.join("salt_keys.json"));

            // Cargo dev environment fallback (target/release/../..)
            if let Some(grandparent) = parent.parent().and_then(|p| p.parent()) {
                candidate_paths.push(grandparent.join("salt_keys.json"));
            }
        }
    }

    let file_path = candidate_paths
        .iter()
        .find(|p| p.exists())
        .cloned()
        .ok_or_else(|| {
            Error::msg(format!(
                "salt_keys.json not found in any of the following locations: {:?}",
                candidate_paths
            ))
        })?;

    let file = File::open(&file_path).context(format!("opening {:?} failed", file_path))?;
    let reader = BufReader::new(file);
    let cfg: SaltKeyConfig =
        serde_json::from_reader(reader).context("parsing salt_keys.json failed")?;
    Ok(cfg.salt_keys)
}

/// True if the salt opens the pack: header and every entry checksum must
/// validate, which makes a wrong salt passing by accident very unlikely.
pub fn try_salt(fname: &str, salt_to_try: &str) -> bool {
    OpenPack::open(fname, Some(salt_to_try)).is_ok()
}

/// Reads the start of a pack once and returns the indexes of the salts whose
/// header checksum validates. Avoids reopening the file per salt, which is
/// slow on network shares.
fn header_candidates(fname: &str, salt_candidates: &[String]) -> Result<Vec<usize>, Error> {
    let final_name = common::get_final_file_name(fname)?;
    let mut head = Vec::with_capacity(1024);
    File::open(fname)
        .with_context(|| format!("opening {} failed", fname))?
        .take(1024)
        .read_to_end(&mut head)?;
    Ok(salt_candidates
        .iter()
        .enumerate()
        .filter(|(_, salt)| {
            let mut cur = Cursor::new(&head);
            common::read_header_with_salt(&final_name, &mut cur, Some(salt.as_str()))
                .map(|h| h.version == 2 && common::validate_header(&h).is_ok())
                .unwrap_or(false)
        })
        .map(|(i, _)| i)
        .collect())
}

/// Finds which candidate salt opens a pack and returns the opened pack.
/// `index` in the result is the position in `salt_candidates`.
pub fn discover_and_open(fname: &str, salt_candidates: &[String]) -> Result<(SaltMatch, OpenPack), Error> {
    for i in header_candidates(fname, salt_candidates)? {
        if let Ok(pack) = OpenPack::open(fname, Some(&salt_candidates[i])) {
            return Ok((
                SaltMatch {
                    salt: salt_candidates[i].clone(),
                    index: Some(i),
                },
                pack,
            ));
        }
    }
    Err(Error::msg(
        "No matching salt found. The file may be corrupted, renamed, or use an unknown salt.",
    ))
}

/// Finds which candidate salt opens a pack. `index` in the result is the
/// position in `salt_candidates`.
pub fn discover_salt(fname: &str, salt_candidates: &[String]) -> Result<SaltMatch, Error> {
    discover_and_open(fname, salt_candidates).map(|(m, _)| m)
}

/// Tries salts from salt_keys.json, then any extra custom salts.
pub fn discover_salt_with_defaults(fname: &str, custom_salts: Vec<String>) -> Result<SaltMatch, Error> {
    let json_salts = get_json_salts();
    let json_len = json_salts.len();
    let mut all_salts = json_salts;
    all_salts.extend(custom_salts);
    let mut found = discover_salt(fname, &all_salts)?;
    if found.index.map_or(false, |i| i >= json_len) {
        found.index = None;
    }
    Ok(found)
}

/// Salts exposed to the GUI packer for manual selection (only JSON salts).
pub fn get_salts_for_gui() -> Result<Vec<String>, String> {
    cached_json_salts().clone()
}
