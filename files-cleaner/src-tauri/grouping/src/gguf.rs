//! Reads a model file's header before llama.cpp does, to turn away files the bundled
//! llama.cpp can't load safely.

use std::fs::File;
use std::io::{self, BufReader, Read, Seek};
use std::path::Path;

/// CVE-2026-133710: a crafted `hrm_text` file overflows the layer count check and writes past
/// `model.layers`. Fixed in llama.cpp b12556; the bundled one is b11429. Drop this when
/// llama-cpp-2 ships a release with b12556 or later.
const UNSAFE_ARCHITECTURES: &[&str] = &["hrm_text"];

const STRING: u32 = 8;
const ARRAY: u32 = 9;
/// Real keys are a few dozen bytes; this stops a corrupt length from allocating gigabytes.
const MAX_KEY: u64 = 64 * 1024;

/// Errors are worded for the user.
pub fn check_architecture(path: &Path) -> Result<(), String> {
    let architecture = File::open(path)
        .and_then(|file| architecture(&mut BufReader::new(file)))
        .map_err(|e| format!("it isn't a GGUF file this app can read ({e})"))?;
    match architecture {
        Some(name) if UNSAFE_ARCHITECTURES.contains(&name.as_str()) => Err(format!(
            "its architecture, {name}, has a known memory-safety bug in this app's llama.cpp"
        )),
        _ => Ok(()),
    }
}

/// `general.architecture`, from the key-value section that follows the GGUF header.
fn architecture(reader: &mut (impl Read + Seek)) -> io::Result<Option<String>> {
    let mut magic = [0; 4];
    reader.read_exact(&mut magic)?;
    if &magic != b"GGUF" {
        return Err(invalid("no GGUF signature"));
    }
    // Version 1 used 32-bit counts, and llama.cpp no longer loads it.
    if read_u32(reader)? < 2 {
        return Err(invalid("GGUF version 1"));
    }
    let _tensors = read_u64(reader)?;
    let pairs = read_u64(reader)?;
    for _ in 0..pairs {
        let len = read_u64(reader)?;
        if len > MAX_KEY {
            return Err(invalid("key too long"));
        }
        let mut key = vec![0; len as usize];
        reader.read_exact(&mut key)?;
        let kind = read_u32(reader)?;
        if key == b"general.architecture" {
            if kind != STRING {
                return Err(invalid("general.architecture isn't a string"));
            }
            let len = read_u64(reader)?;
            if len > MAX_KEY {
                return Err(invalid("architecture name too long"));
            }
            let mut name = vec![0; len as usize];
            reader.read_exact(&mut name)?;
            return Ok(Some(String::from_utf8_lossy(&name).into_owned()));
        }
        skip_value(reader, kind)?;
    }
    Ok(None)
}

fn skip_value(reader: &mut (impl Read + Seek), kind: u32) -> io::Result<()> {
    match kind {
        STRING => {
            let len = read_u64(reader)?;
            skip(reader, len)
        }
        ARRAY => {
            let element = read_u32(reader)?;
            let count = read_u64(reader)?;
            match fixed_size(element) {
                Some(size) => skip(
                    reader,
                    count
                        .checked_mul(size)
                        .ok_or_else(|| invalid("array too large"))?,
                ),
                None => (0..count).try_for_each(|_| skip_value(reader, element)),
            }
        }
        _ => {
            let size = fixed_size(kind).ok_or_else(|| invalid("unknown value type"))?;
            skip(reader, size)
        }
    }
}

fn fixed_size(kind: u32) -> Option<u64> {
    match kind {
        0 | 1 | 7 => Some(1),
        2 | 3 => Some(2),
        4..=6 => Some(4),
        10..=12 => Some(8),
        _ => None,
    }
}

fn skip(reader: &mut impl Seek, len: u64) -> io::Result<()> {
    let len = i64::try_from(len).map_err(|_| invalid("length too large"))?;
    reader.seek_relative(len)
}

fn read_u32(reader: &mut impl Read) -> io::Result<u32> {
    let mut bytes = [0; 4];
    reader.read_exact(&mut bytes)?;
    Ok(u32::from_le_bytes(bytes))
}

fn read_u64(reader: &mut impl Read) -> io::Result<u64> {
    let mut bytes = [0; 8];
    reader.read_exact(&mut bytes)?;
    Ok(u64::from_le_bytes(bytes))
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    fn string(out: &mut Vec<u8>, text: &str) {
        out.extend((text.len() as u64).to_le_bytes());
        out.extend(text.as_bytes());
    }

    fn header(version: u32, pairs: u64) -> Vec<u8> {
        let mut out = b"GGUF".to_vec();
        out.extend(version.to_le_bytes());
        out.extend(0u64.to_le_bytes());
        out.extend(pairs.to_le_bytes());
        out
    }

    fn string_pair(out: &mut Vec<u8>, key: &str, value: &str) {
        string(out, key);
        out.extend(STRING.to_le_bytes());
        string(out, value);
    }

    fn read(bytes: Vec<u8>) -> io::Result<Option<String>> {
        architecture(&mut Cursor::new(bytes))
    }

    #[test]
    fn finds_the_architecture_behind_every_kind_of_value() {
        let mut file = header(3, 6);
        string(&mut file, "general.alignment");
        file.extend(4u32.to_le_bytes());
        file.extend(32u32.to_le_bytes());
        string(&mut file, "general.flag");
        file.extend(7u32.to_le_bytes());
        file.push(1);
        string(&mut file, "general.weight");
        file.extend(12u32.to_le_bytes());
        file.extend(1.5f64.to_le_bytes());
        string_pair(&mut file, "general.name", "Qwen");
        string(&mut file, "tokenizer.ggml.tokens");
        file.extend(ARRAY.to_le_bytes());
        file.extend(STRING.to_le_bytes());
        file.extend(2u64.to_le_bytes());
        string(&mut file, "a");
        string(&mut file, "bc");
        string_pair(&mut file, "general.architecture", "qwen2");

        assert_eq!(read(file).unwrap().as_deref(), Some("qwen2"));
    }

    #[test]
    fn skips_fixed_size_and_nested_arrays() {
        let mut file = header(3, 3);
        string(&mut file, "scores");
        file.extend(ARRAY.to_le_bytes());
        file.extend(6u32.to_le_bytes());
        file.extend(3u64.to_le_bytes());
        file.extend([0; 12]);
        string(&mut file, "nested");
        file.extend(ARRAY.to_le_bytes());
        file.extend(ARRAY.to_le_bytes());
        file.extend(1u64.to_le_bytes());
        file.extend(0u32.to_le_bytes());
        file.extend(2u64.to_le_bytes());
        file.extend([9, 9]);
        string_pair(&mut file, "general.architecture", "llama");

        assert_eq!(read(file).unwrap().as_deref(), Some("llama"));
    }

    #[test]
    fn a_file_without_the_key_has_no_architecture() {
        let mut file = header(3, 1);
        string_pair(&mut file, "general.name", "x");

        assert_eq!(read(file).unwrap(), None);
    }

    #[test]
    fn refuses_what_isnt_a_readable_gguf() {
        assert!(read(b"GGML....".to_vec()).is_err());
        assert!(read(header(1, 0)).is_err());

        let mut truncated = header(3, 2);
        string_pair(&mut truncated, "general.name", "x");
        assert!(read(truncated).is_err());

        let mut unknown = header(3, 1);
        string(&mut unknown, "general.odd");
        unknown.extend(13u32.to_le_bytes());
        assert!(read(unknown).is_err());

        let mut huge_key = header(3, 1);
        huge_key.extend(u64::MAX.to_le_bytes());
        assert!(read(huge_key).is_err());

        let mut wrong_type = header(3, 1);
        string(&mut wrong_type, "general.architecture");
        wrong_type.extend(4u32.to_le_bytes());
        wrong_type.extend(0u32.to_le_bytes());
        assert!(read(wrong_type).is_err());
    }

    #[test]
    fn turns_away_hrm_text_only() {
        let folder = tempfile::tempdir().unwrap();
        let write = |name: &str, architecture: &str| {
            let mut file = header(3, 1);
            string_pair(&mut file, "general.architecture", architecture);
            let path = folder.path().join(name);
            std::fs::write(&path, file).unwrap();
            path
        };

        let error = check_architecture(&write("bad.gguf", "hrm_text")).unwrap_err();
        assert!(error.contains("hrm_text"), "{error}");
        assert_eq!(check_architecture(&write("good.gguf", "qwen3")), Ok(()));
    }
}
