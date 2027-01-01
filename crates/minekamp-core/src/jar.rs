//! Minimal read-only ZIP access for inspecting metadata inside mod JARs.
//!
//! Only the central directory and the specific metadata entries requested by
//! the mod scanner are read, so large mod archives are not loaded into memory.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use flate2::read::DeflateDecoder;

use crate::error::{CoreError, CoreResult};

const MAX_ENTRY_BYTES: u64 = 512 * 1024;
const MAX_CENTRAL_DIRECTORY_BYTES: u64 = 16 * 1024 * 1024;
const EOCD_SIGNATURE: [u8; 4] = [0x50, 0x4b, 0x05, 0x06];
const CENTRAL_SIGNATURE: u32 = 0x0201_4b50;
const LOCAL_SIGNATURE: u32 = 0x0403_4b50;

struct Entry {
    method: u16,
    compressed_size: u32,
    uncompressed_size: u32,
    local_header_offset: u32,
}

/// Reads the first entry whose name matches one of `candidates`.
pub(crate) fn read_first_entry(
    path: &Path,
    candidates: &[&str],
) -> CoreResult<Option<(String, Vec<u8>)>> {
    let mut file = File::open(path).map_err(|error| {
        CoreError::Mod(format!(
            "Could not open mod archive {}: {error}",
            path.display()
        ))
    })?;
    let length = file
        .metadata()
        .map_err(|error| CoreError::Mod(format!("Could not inspect {}: {error}", path.display())))?
        .len();
    if length < 22 {
        return Err(invalid("file is too small to be a JAR archive"));
    }

    let tail_length = length.min(22 + 65_535);
    file.seek(SeekFrom::End(-(tail_length as i64)))
        .map_err(|error| CoreError::Mod(format!("Could not read {}: {error}", path.display())))?;
    let mut tail = vec![0u8; tail_length as usize];
    file.read_exact(&mut tail)
        .map_err(|error| CoreError::Mod(format!("Could not read {}: {error}", path.display())))?;
    let eocd = find_eocd(&tail)
        .ok_or_else(|| invalid("ZIP end-of-central-directory record was not found"))?;

    let total_entries = read_u16(&tail, eocd + 10).unwrap_or(0) as usize;
    let central_size = read_u32(&tail, eocd + 12).unwrap_or(0);
    let central_offset = read_u32(&tail, eocd + 16).unwrap_or(0);
    if total_entries == 0xffff || central_offset == 0xffff_ffff || central_size == 0xffff_ffff {
        return Err(invalid("ZIP64 archives are not supported"));
    }
    if u64::from(central_size) > MAX_CENTRAL_DIRECTORY_BYTES {
        return Err(invalid("ZIP central directory is too large"));
    }
    if u64::from(central_offset) + u64::from(central_size) > length {
        return Err(invalid("ZIP central directory lies outside the file"));
    }

    file.seek(SeekFrom::Start(u64::from(central_offset)))
        .map_err(|error| {
            CoreError::Mod(format!("Could not seek in {}: {error}", path.display()))
        })?;
    let mut directory = vec![0u8; central_size as usize];
    file.read_exact(&mut directory)
        .map_err(|error| CoreError::Mod(format!("Could not read {}: {error}", path.display())))?;

    let mut offset = 0usize;
    let mut wanted: Option<(String, Entry)> = None;
    for _ in 0..total_entries {
        if offset + 46 > directory.len() {
            return Err(invalid("truncated ZIP central directory"));
        }
        if read_u32(&directory, offset) != Some(CENTRAL_SIGNATURE) {
            return Err(invalid("invalid ZIP central directory entry"));
        }
        let method = read_u16(&directory, offset + 10).unwrap_or(0);
        let compressed_size = read_u32(&directory, offset + 20).unwrap_or(0);
        let uncompressed_size = read_u32(&directory, offset + 24).unwrap_or(0);
        let name_length = read_u16(&directory, offset + 28).unwrap_or(0) as usize;
        let extra_length = read_u16(&directory, offset + 30).unwrap_or(0) as usize;
        let comment_length = read_u16(&directory, offset + 32).unwrap_or(0) as usize;
        let local_header_offset = read_u32(&directory, offset + 42).unwrap_or(0);
        let name_start = offset + 46;
        if name_start + name_length > directory.len() {
            return Err(invalid("truncated ZIP entry name"));
        }
        let name = String::from_utf8_lossy(&directory[name_start..name_start + name_length]);
        if candidates.iter().any(|candidate| *candidate == name) {
            wanted = Some((
                name.into_owned(),
                Entry {
                    method,
                    compressed_size,
                    uncompressed_size,
                    local_header_offset,
                },
            ));
            break;
        }
        offset = name_start + name_length + extra_length + comment_length;
    }

    let Some((name, entry)) = wanted else {
        return Ok(None);
    };
    let data = read_entry_data(&mut file, &entry)?;
    Ok(Some((name, data)))
}

fn read_entry_data(file: &mut File, entry: &Entry) -> CoreResult<Vec<u8>> {
    if u64::from(entry.uncompressed_size) > MAX_ENTRY_BYTES {
        return Err(invalid("metadata entry is too large"));
    }
    file.seek(SeekFrom::Start(u64::from(entry.local_header_offset)))
        .map_err(|error| CoreError::Mod(format!("Could not seek in JAR: {error}")))?;
    let mut header = [0u8; 30];
    file.read_exact(&mut header)
        .map_err(|error| CoreError::Mod(format!("Could not read ZIP local header: {error}")))?;
    if read_u32(&header, 0) != Some(LOCAL_SIGNATURE) {
        return Err(invalid("invalid ZIP local file header"));
    }
    let name_length = u64::from(read_u16(&header, 26).unwrap_or(0));
    let extra_length = u64::from(read_u16(&header, 28).unwrap_or(0));
    let data_offset = u64::from(entry.local_header_offset) + 30 + name_length + extra_length;
    file.seek(SeekFrom::Start(data_offset))
        .map_err(|error| CoreError::Mod(format!("Could not seek in JAR: {error}")))?;

    let compressed_length = u64::from(entry.compressed_size);
    if compressed_length > MAX_ENTRY_BYTES * 2 {
        return Err(invalid("compressed metadata entry is too large"));
    }
    let mut compressed = vec![0u8; compressed_length as usize];
    file.read_exact(&mut compressed)
        .map_err(|error| CoreError::Mod(format!("Could not read ZIP entry data: {error}")))?;

    match entry.method {
        0 => {
            if compressed.len() as u64 > MAX_ENTRY_BYTES {
                return Err(invalid("metadata entry is too large"));
            }
            Ok(compressed)
        }
        8 => {
            let decoder = DeflateDecoder::new(&compressed[..]);
            let mut limited = decoder.take(MAX_ENTRY_BYTES + 1);
            let mut data = Vec::new();
            limited.read_to_end(&mut data).map_err(|error| {
                CoreError::Mod(format!("Could not decompress ZIP entry: {error}"))
            })?;
            if data.len() as u64 > MAX_ENTRY_BYTES {
                return Err(invalid("metadata entry is too large"));
            }
            Ok(data)
        }
        other => Err(invalid(&format!(
            "unsupported ZIP compression method {other}"
        ))),
    }
}

fn find_eocd(tail: &[u8]) -> Option<usize> {
    if tail.len() < 4 {
        return None;
    }
    (0..=tail.len() - 4)
        .rev()
        .find(|&index| tail[index..index + 4] == EOCD_SIGNATURE)
}

fn read_u16(bytes: &[u8], offset: usize) -> Option<u16> {
    let slice = bytes.get(offset..offset + 2)?;
    Some(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    let slice = bytes.get(offset..offset + 4)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn invalid(message: &str) -> CoreError {
    CoreError::Mod(format!("Invalid mod JAR: {message}."))
}
