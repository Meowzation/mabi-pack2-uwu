use crate::encryption;
use anyhow::{Context, Error};
use byteorder::{LittleEndian, ReadBytesExt};
use miniz_oxide::inflate::decompress_to_vec_zlib_with_limit;
use std::fs::File;
use std::io::{self, BufReader, Cursor, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// Longest entry name accepted when reading a pack, in UTF-16 units.
const MAX_NAME_UNITS: u32 = 4096;
/// Smallest possible entry record: name length, five u32 fields and the 16-byte key.
const MIN_ENTRY_SIZE: u64 = 4 + 5 * 4 + 16;

pub struct FileHeader {
    pub checksum: u32,
    pub version: u8,
    pub file_cnt: u32,
}

impl FileHeader {
    pub fn new<T>(reader: &mut T) -> Result<Self, std::io::Error>
    where
        T: Read,
    {
        Ok(FileHeader {
            checksum: reader.read_u32::<LittleEndian>()?,
            version: reader.read_u8()?,
            file_cnt: reader.read_u32::<LittleEndian>()?,
        })
    }
}

#[derive(Debug, Clone)]
pub struct FileEntry {
    pub name: String,
    pub checksum: u32,
    pub flags: u32, // 1: compressed; 2: is_encrypted; 4: head_encrypted; 8: ?
    pub offset: u32,
    pub original_size: u32, // decompressed size
    pub raw_size: u32,      // compressed size
    pub key: [u8; 16],
}

pub const FLAG_COMPRESSED: u32 = 1;
pub const FLAG_ALL_ENCRYPTED: u32 = 2;
pub const FLAG_HEAD_ENCRYPTED: u32 = 4;

fn invalid_data(msg: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg)
}

impl FileEntry {
    pub fn new<T>(reader: &mut T) -> Result<Self, std::io::Error>
    where
        T: Read,
    {
        let str_len = reader.read_u32::<LittleEndian>()?;
        if str_len == 0 || str_len > MAX_NAME_UNITS {
            return Err(invalid_data(format!(
                "entry name length {} is out of range",
                str_len
            )));
        }
        let mut raw = vec![0u8; str_len as usize * 2];
        reader.read_exact(&mut raw)?;
        let units: Vec<u16> = raw
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let fname = String::from_utf16(&units)
            .map_err(|_| invalid_data("entry name is not valid UTF-16".to_string()))?;

        let mut ent = FileEntry {
            name: fname,
            checksum: reader.read_u32::<LittleEndian>()?,
            flags: reader.read_u32::<LittleEndian>()?,
            offset: reader.read_u32::<LittleEndian>()?,
            original_size: reader.read_u32::<LittleEndian>()?,
            raw_size: reader.read_u32::<LittleEndian>()?,
            key: [0; 16],
        };
        reader.read_exact(&mut ent.key)?;
        Ok(ent)
    }
}

pub fn get_final_file_name(fname: &str) -> Result<String, Error> {
    let name = Path::new(fname)
        .file_name()
        .ok_or_else(|| Error::msg(format!("not a valid file path: {}", fname)))?;
    name.to_str()
        .map(|s| s.to_owned())
        .ok_or_else(|| Error::msg(format!("file name is not valid Unicode: {}", fname)))
}

pub fn require_salt(salt: Option<&str>) -> Result<&str, Error> {
    salt.ok_or_else(|| {
        Error::msg("No salt provided. Add salts to salt_keys.json or pass one with -s.")
    })
}

pub fn read_header_with_salt<T>(fname: &str, rd: &mut T, salt: Option<&str>) -> Result<FileHeader, Error>
where
    T: Read + Seek,
{
    let key = encryption::gen_header_key_with_salt(&fname, require_salt(salt)?);
    let offset = encryption::gen_header_offset(&fname);
    rd.seek(SeekFrom::Start(offset as u64))?;
    let mut dec_stream = encryption::Snow2Decoder::new(&key, rd);
    Ok(FileHeader::new(&mut dec_stream)?)
}

pub fn validate_header(hdr: &FileHeader) -> Result<(), Error> {
    if (hdr.version as u32).wrapping_add(hdr.file_cnt) != hdr.checksum {
        Err(Error::msg("header checksum wrong"))
    } else {
        Ok(())
    }
}

pub fn read_entries_with_salt<T>(
    fname: &str,
    header: &FileHeader,
    rd: &mut T,
    salt: Option<&str>,
) -> Result<Vec<FileEntry>, Error>
where
    T: Read + Seek,
{
    let key = encryption::gen_entries_key_with_salt(&fname, require_salt(salt)?);
    let offset_header = encryption::gen_header_offset(&fname);
    let offset_entry = encryption::gen_entries_offset(&fname);
    let table_start = (offset_header + offset_entry) as u64;

    // A corrupt header can claim billions of entries; refuse counts that cannot fit.
    let file_len = rd.seek(SeekFrom::End(0))?;
    if header.file_cnt as u64 * MIN_ENTRY_SIZE > file_len.saturating_sub(table_start) {
        return Err(Error::msg(format!(
            "entry count {} does not fit in a {} byte file",
            header.file_cnt, file_len
        )));
    }
    rd.seek(SeekFrom::Start(table_start))?;

    let mut dec_stream = encryption::Snow2Decoder::new(&key, rd);
    (0..header.file_cnt)
        .map(|_| FileEntry::new(&mut dec_stream).map_err(Error::new))
        .collect()
}

pub fn entry_checksum(ent: &FileEntry) -> u32 {
    let key_sum = ent.key.iter().fold(0u32, |s, v| s.wrapping_add(*v as u32));
    ent.flags
        .wrapping_add(ent.offset)
        .wrapping_add(ent.original_size)
        .wrapping_add(ent.raw_size)
        .wrapping_add(key_sum)
}

pub fn validate_entries(entries: &[FileEntry]) -> Result<(), Error> {
    for ent in entries {
        if entry_checksum(ent) != ent.checksum {
            return Err(Error::msg(format!(
                "entry checksum wrong, file name: {}",
                ent.name
            )));
        }
    }
    Ok(())
}

/// Case- and separator-insensitive form of an archive path, for comparisons.
pub fn normalize_name(name: &str) -> String {
    name.replace('\\', "/").to_lowercase()
}

/// Turns an archive entry name into a relative path, refusing anything that
/// could be written outside the output folder.
pub fn safe_relative_path(name: &str) -> Result<PathBuf, Error> {
    let unsafe_path = || Error::msg(format!("unsafe path in pack, refusing to extract: {:?}", name));
    if name.starts_with('/') || name.starts_with('\\') {
        return Err(unsafe_path());
    }
    let mut out = PathBuf::new();
    for part in name.split(|c| c == '/' || c == '\\') {
        match part {
            "" | "." => continue,
            ".." => return Err(unsafe_path()),
            p if p.contains(':') || p.contains('\0') => return Err(unsafe_path()),
            p => out.push(p),
        }
    }
    if out.as_os_str().is_empty() {
        return Err(unsafe_path());
    }
    Ok(out)
}

/// An opened, decrypted pack: header and entry table checked, contents read on demand.
pub struct OpenPack {
    rd: BufReader<File>,
    pub entries: Vec<FileEntry>,
    content_start: u64,
    file_len: u64,
}

impl OpenPack {
    pub fn open(fname: &str, salt: Option<&str>) -> Result<Self, Error> {
        let fp = File::open(fname).with_context(|| format!("opening {} failed", fname))?;
        let file_len = fp.metadata()?.len();
        let mut rd = BufReader::new(fp);
        let final_file_name = get_final_file_name(fname)?;
        let header = read_header_with_salt(&final_file_name, &mut rd, salt)
            .context("reading header failed")?;
        validate_header(&header)?;
        if header.version != 2 {
            return Err(Error::msg(format!(
                "header version {} not supported",
                header.version
            )));
        }

        let entries = read_entries_with_salt(&final_file_name, &header, &mut rd, salt)
            .context("reading entries failed")?;
        validate_entries(&entries)?;

        let cur_pos = rd.seek(SeekFrom::Current(0))?;
        let content_start = (cur_pos + 1023) & 0u64.wrapping_sub(1024);
        Ok(OpenPack {
            rd,
            entries,
            content_start,
            file_len,
        })
    }

    /// Reads, decrypts and decompresses one entry's contents.
    pub fn read_entry(&mut self, idx: usize) -> Result<Vec<u8>, Error> {
        let ent = &self.entries[idx];
        let start = self.content_start + ent.offset as u64 * 1024;
        if start + ent.raw_size as u64 > self.file_len {
            return Err(Error::msg(format!(
                "{} points past the end of the pack",
                ent.name
            )));
        }

        self.rd.seek(SeekFrom::Start(start))?;
        let mut content = vec![0u8; ent.raw_size as usize];
        let fkey = encryption::gen_file_key(&ent.name, &ent.key);

        if (ent.flags & FLAG_ALL_ENCRYPTED) != 0 {
            let mut dec_stm = encryption::Snow2Decoder::new(&fkey, &mut self.rd);
            dec_stm.read_exact(&mut content)?;
        } else {
            self.rd.read_exact(&mut content)?;
        }

        if (ent.flags & FLAG_HEAD_ENCRYPTED) != 0 {
            let mut rd = Cursor::new(&content);
            let mut dec_stm = encryption::Snow2Decoder::new(&fkey, &mut rd);
            let mut content2 = [0u8; 1024];
            let dec_len = std::cmp::min(content.len(), 1024);
            dec_stm.read_exact(&mut content2[..dec_len])?;
            content[..dec_len].copy_from_slice(&content2[..dec_len]);
        }

        if (ent.flags & FLAG_COMPRESSED) != 0 {
            // The limit stops a corrupt or hostile entry from inflating without bound.
            let v = decompress_to_vec_zlib_with_limit(&content, ent.original_size as usize)
                .map_err(|e| Error::msg(format!("decompress failed: {:?}", e.status)))?;
            if v.len() != ent.original_size as usize {
                return Err(Error::msg("original size not match"));
            }
            Ok(v)
        } else {
            Ok(content)
        }
    }
}
