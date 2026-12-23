use crate::common::{self, OpenPack};
use anyhow::{Context, Error};
use regex::Regex;
use std::fs;
use std::path::{Path, PathBuf};

fn write_file(root_dir: &str, rel_path: &Path, content: Vec<u8>) -> Result<(), Error> {
    let fname = Path::new(root_dir).join(rel_path);
    let par = fname.parent().ok_or(Error::msg(format!(
        "unrecognized path: {}",
        fname.to_string_lossy().to_owned()
    )))?;
    fs::create_dir_all(par)?;
    fs::write(fname, &content)?;
    Ok(())
}

fn make_regex(strs: Vec<&str>) -> Result<Vec<Regex>, Error> {
    strs.into_iter()
        .map(|s| {
            Regex::new(&s)
                .map_err(|e| Error::msg("Invalid regex:".to_string() + s + ", " + &e.to_string()))
        })
        .collect()
}

/// Extract with an optional salt, returning how many entries were actually extracted.
/// The count respects the provided filters (0 means no entries matched).
pub fn run_extract_with_salt(
    fname: &str,
    output_folder: &str,
    filters: Vec<&str>,
    salt: Option<&str>,
) -> Result<usize, Error> {
    let mut pack = OpenPack::open(fname, salt)?;
    let filters = make_regex(filters)?;

    // Check every selected path before writing anything, so a pack with a
    // hostile path is refused as a whole instead of half-extracted.
    let mut targets: Vec<(usize, PathBuf)> = Vec::new();
    for (idx, ent) in pack.entries.iter().enumerate() {
        if filters.is_empty() || filters.iter().any(|re| re.find(&ent.name).is_some()) {
            targets.push((idx, common::safe_relative_path(&ent.name)?));
        }
    }

    for (idx, rel_path) in &targets {
        let content = pack
            .read_entry(*idx)
            .with_context(|| format!("extracting {} failed", pack.entries[*idx].name))?;
        write_file(output_folder, rel_path, content)?;
    }
    Ok(targets.len())
}
