use crate::common::{self, FileEntry};
use crate::encryption;
use anyhow::{Context, Error};
use byte_slice_cast::AsByteSlice;
use byteorder::{LittleEndian, WriteBytesExt};
use miniz_oxide::deflate::compress_to_vec_zlib;
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

/// Separator used for archive entry names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathStyle {
    /// The host's separator: `/` on macOS and Linux, `\` on Windows.
    Native,
    Slash,
    Backslash,
}

impl PathStyle {
    pub fn describe(&self) -> &'static str {
        match self {
            PathStyle::Native => "native separators",
            PathStyle::Slash => "'/' separators",
            PathStyle::Backslash => "'\\' separators",
        }
    }
}

pub struct PackOptions<'a> {
    pub compress_ext: Vec<&'a str>,
    pub salt: &'a str,
    pub path_style: PathStyle,
    /// Exact spelling (letter case) to use instead, keyed by `common::normalize_name`.
    /// Separators still follow `path_style`.
    pub renames: HashMap<String, String>,
}

pub struct PackFiles {
    pub root: PathBuf,
    /// Paths relative to `root`, in the order they are packed.
    pub files: Vec<PathBuf>,
    pub skipped_junk: Vec<PathBuf>,
}

pub struct PackSummary {
    pub files: usize,
    pub skipped_junk: usize,
}

/// Operating-system clutter that never belongs in a pack.
pub fn is_junk_file(file_name: &str) -> bool {
    file_name == ".DS_Store"
        || file_name.starts_with("._")
        || file_name.eq_ignore_ascii_case("Thumbs.db")
        || file_name.eq_ignore_ascii_case("desktop.ini")
}

fn need_compress(fname: &str, extra_ext_list: &[&str]) -> bool {
    [".txt", ".xml", ".dds", ".pmg", ".set", ".raw"]
        .iter()
        .chain(extra_ext_list.iter())
        .any(|ext| fname.ends_with(ext))
}

pub fn archive_name(rel_path: &Path, style: PathStyle) -> String {
    let join = |sep: &str| {
        rel_path
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(sep)
    };
    match style {
        PathStyle::Native => rel_path.to_string_lossy().into_owned(),
        PathStyle::Slash => join("/"),
        PathStyle::Backslash => join("\\"),
    }
}

/// Builds the entry for one file's contents (offset and checksum are set when written).
pub fn encode_entry(name: String, data: Vec<u8>, compress: bool) -> Result<(FileEntry, Vec<u8>), Error> {
    let original_size = u32::try_from(data.len())
        .map_err(|_| Error::msg(format!("{} is too large for a pack (over 4 GiB)", name)))?;
    let (raw, flags) = if compress {
        (compress_to_vec_zlib(&data, 5), common::FLAG_COMPRESSED)
    } else {
        (data, 0)
    };
    Ok((
        FileEntry {
            name,
            checksum: 0,
            flags,
            offset: 0,
            original_size,
            raw_size: raw.len() as u32,
            key: [0; 16],
        },
        raw,
    ))
}

pub(crate) fn write_header<T>(file_cnt: u32, key: &[u8], wr: &mut T) -> Result<(), Error>
where
    T: Write,
{
    const IT_VERSION: u8 = 2;
    let checksum = file_cnt.wrapping_add(IT_VERSION as u32);
    let mut enc_stm = encryption::Snow2Encoder::new(key, wr);
    enc_stm.write_u32::<LittleEndian>(checksum)?;
    enc_stm.write_u8(IT_VERSION)?;
    enc_stm.write_u32::<LittleEndian>(file_cnt)?;
    Ok(())
}

fn write_entries<T>(entries: &[FileEntry], key: &[u8], wr: &mut T) -> Result<(), Error>
where
    T: Write,
{
    let mut enc_stm = encryption::Snow2Encoder::new(key, wr);
    entries
        .iter()
        .map(|ent| -> Result<(), Error> {
            let u16_str: Vec<u16> = ent.name.encode_utf16().collect();
            enc_stm.write_u32::<LittleEndian>(u16_str.len() as u32)?;
            enc_stm.write_all(u16_str.as_byte_slice())?;
            enc_stm.write_u32::<LittleEndian>(ent.checksum)?;
            enc_stm.write_u32::<LittleEndian>(ent.flags)?;
            enc_stm.write_u32::<LittleEndian>(ent.offset)?;
            enc_stm.write_u32::<LittleEndian>(ent.original_size)?;
            enc_stm.write_u32::<LittleEndian>(ent.raw_size)?;
            enc_stm.write_all(&ent.key)?;
            Ok(())
        })
        .collect()
}

fn ceil_1024(v: u64) -> u64 {
    (v + 1023) & 0u64.wrapping_sub(1024)
}

fn pack_requirements_text() -> &'static str {
    "Packing requirements:\n  - Output filename must follow: <name>_<number>.it\n  - <name> must be a single name part (no extra underscores).\n  - <name> must start with a letter after 'd' (for example: e, f, g, ...).\n  - <number> must be 1 to 5 digits (0 to 99999).\n  - Input must be either a folder containing data/ directly, or a parent containing exactly one folder with data/.\n    Valid examples: data/sound/chick.wav or test/data/sound/chick.wav"
}

pub fn validate_output_name(output_fname: &str) -> Result<(), Error> {
    let final_name = common::get_final_file_name(output_fname)?;
    let lower = final_name.to_ascii_lowercase();

    if !lower.ends_with(".it") {
        return Err(Error::msg(format!(
            "Invalid output filename '{}'.\n{}",
            final_name,
            pack_requirements_text()
        )));
    }

    let stem = &final_name[..final_name.len() - 3];
    let underscore_idx = stem.rfind('_').ok_or_else(|| {
        Error::msg(format!(
            "Invalid output filename '{}'. Missing '_' separator before the number.\n{}",
            final_name,
            pack_requirements_text()
        ))
    })?;

    if stem[..underscore_idx].contains('_') {
        return Err(Error::msg(format!(
            "Invalid output filename '{}'. Only one name part is allowed before the numeric suffix.\n{}",
            final_name,
            pack_requirements_text()
        )));
    }

    let name_part = &stem[..underscore_idx];
    let number_part = &stem[underscore_idx + 1..];

    if name_part.is_empty() || number_part.is_empty() {
        return Err(Error::msg(format!(
            "Invalid output filename '{}'.\n{}",
            final_name,
            pack_requirements_text()
        )));
    }

    let first = name_part.chars().next().unwrap().to_ascii_lowercase();
    if !('e'..='z').contains(&first) {
        return Err(Error::msg(format!(
            "Invalid output filename '{}'. The name must start with a letter after 'd'.\n{}",
            final_name,
            pack_requirements_text()
        )));
    }

    if number_part.len() > 5 || !number_part.chars().all(|c| c.is_ascii_digit()) {
        return Err(Error::msg(format!(
            "Invalid output filename '{}'. The numeric suffix must be 1 to 5 digits.\n{}",
            final_name,
            pack_requirements_text()
        )));
    }

    Ok(())
}

pub fn resolve_pack_root(input_folder: &str) -> Result<PathBuf, Error> {
    let root = Path::new(input_folder);
    if !root.is_dir() {
        return Err(Error::msg(format!(
            "Input folder '{}' does not exist or is not a directory.\n{}",
            input_folder,
            pack_requirements_text()
        )));
    }

    if root.join("data").is_dir() {
        return Ok(root.to_path_buf());
    }

    let nested_roots: Vec<PathBuf> = std::fs::read_dir(root)?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_dir() && p.join("data").is_dir())
        .collect();

    if nested_roots.len() != 1 {
        return Err(Error::msg(format!(
            "Invalid input folder structure '{}'. Expected data/ directly or exactly one nested folder containing data/.\n{}",
            input_folder,
            pack_requirements_text()
        )));
    }

    Ok(nested_roots.into_iter().next().unwrap())
}

/// Lists the files a build folder would pack, skipping OS clutter such as .DS_Store.
pub fn collect_pack_files(input_folder: &str) -> Result<PackFiles, Error> {
    let root = resolve_pack_root(input_folder)?;
    let mut files = Vec::new();
    let mut skipped_junk = Vec::new();
    for entry in WalkDir::new(&root) {
        let entry = entry.context("traversing dir failed")?;
        if entry.file_type().is_dir() {
            continue;
        }
        let rel = entry
            .path()
            .strip_prefix(&root)
            .context("traversing dir failed")?
            .to_path_buf();
        if is_junk_file(&entry.file_name().to_string_lossy()) {
            skipped_junk.push(rel);
        } else {
            files.push(rel);
        }
    }
    Ok(PackFiles {
        root,
        files,
        skipped_junk,
    })
}

/// Writes a pack from already-encoded entries. `names` must list the entry
/// names in the same order as `items`; it sizes the entry table up front.
/// The pack is written next to the target and renamed into place only once
/// complete, so a failure never leaves a half-written or truncated pack.
pub fn write_archive<I>(output_fname: &str, salt: &str, names: &[String], items: I) -> Result<(), Error>
where
    I: IntoIterator<Item = Result<(FileEntry, Vec<u8>), Error>>,
{
    let final_file_name = common::get_final_file_name(output_fname)?;
    let tmp_path = format!("{}.partial", output_fname);
    let result = write_archive_to(&tmp_path, &final_file_name, salt, names, items);
    match result {
        Ok(()) => fs::rename(&tmp_path, output_fname)
            .with_context(|| format!("moving the finished pack to {} failed", output_fname)),
        Err(e) => {
            let _ = fs::remove_file(&tmp_path);
            Err(e)
        }
    }
}

fn write_archive_to<I>(
    path: &str,
    final_file_name: &str,
    salt: &str,
    names: &[String],
    items: I,
) -> Result<(), Error>
where
    I: IntoIterator<Item = Result<(FileEntry, Vec<u8>), Error>>,
{
    let entries_size = names
        .iter()
        .map(|s| s.encode_utf16().count() * 2 + 40)
        .sum::<usize>();

    let header_off = encryption::gen_header_offset(final_file_name);
    let entries_off = encryption::gen_entries_offset(final_file_name);
    let header_key = encryption::gen_header_key_with_salt(final_file_name, salt);
    let entries_key = encryption::gen_entries_key_with_salt(final_file_name, salt);

    let fs = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(path)?;
    let mut stm = BufWriter::new(fs);

    let start_content_off = ceil_1024((header_off + entries_off + entries_size) as u64);
    let mut content_off = start_content_off;
    let mut entries = Vec::<FileEntry>::with_capacity(names.len());
    for item in items {
        let (mut ent, content) = item?;
        if entries.len() >= names.len() || ent.name != names[entries.len()] {
            return Err(Error::msg(format!(
                "internal error: entry {} does not match the planned name list",
                ent.name
            )));
        }
        stm.seek(SeekFrom::Start(content_off))?;
        stm.write_all(&content)?;
        ent.offset = ((content_off - start_content_off) / 1024) as u32;
        ent.checksum = common::entry_checksum(&ent);
        content_off = ceil_1024(content_off + ent.raw_size as u64);
        entries.push(ent);
    }
    if entries.len() != names.len() {
        return Err(Error::msg("internal error: fewer entries than planned names"));
    }

    stm.seek(SeekFrom::Start((header_off + entries_off) as u64))?;
    write_entries(&entries, &entries_key, &mut stm).context("writing entries failed")?;

    stm.seek(SeekFrom::Start(header_off as u64))?;
    write_header(entries.len() as u32, &header_key, &mut stm).context("writing header failed")?;

    let file = stm
        .into_inner()
        .map_err(|e| Error::msg(format!("flushing pack failed: {}", e)))?;
    file.sync_all()?;
    Ok(())
}

pub fn run_pack_with_options(
    input_folder: &str,
    output_fname: &str,
    opts: &PackOptions,
) -> Result<PackSummary, Error> {
    validate_output_name(output_fname)?;
    let files = collect_pack_files(input_folder)?;

    let names: Vec<String> = files
        .files
        .iter()
        .map(|rel| {
            let name = archive_name(rel, opts.path_style);
            match opts.renames.get(&common::normalize_name(&name)) {
                Some(exact) => archive_name(Path::new(&exact.replace('\\', "/")), opts.path_style),
                None => name,
            }
        })
        .collect();

    let root = &files.root;
    let items = files.files.iter().zip(names.iter()).map(|(rel, name)| {
        let mut data = vec![];
        File::open(root.join(rel))
            .and_then(|mut fp| fp.read_to_end(&mut data))
            .with_context(|| format!("packing {} failed", name))?;
        encode_entry(name.clone(), data, need_compress(name, &opts.compress_ext))
    });
    write_archive(output_fname, opts.salt, &names, items)?;

    Ok(PackSummary {
        files: names.len(),
        skipped_junk: files.skipped_junk.len(),
    })
}

/// Packs with native separators; used by the GUI.
pub fn run_pack_with_salt(
    input_folder: &str,
    output_fname: &str,
    compress_ext: Vec<&str>,
    salt: Option<&str>,
) -> Result<(), Error> {
    let opts = PackOptions {
        compress_ext,
        salt: common::require_salt(salt)?,
        path_style: PathStyle::Native,
        renames: HashMap::new(),
    };
    run_pack_with_options(input_folder, output_fname, &opts).map(|_| ())
}
