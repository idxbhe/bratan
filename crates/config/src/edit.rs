//! In-place edits of the config file for the settings panel: only the edited key's lines change, and
//! the file keeps its comments, order, line endings and encoding.
use std::fs::{self, File, TryLockError};
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The first line of a config file that Settings creates.
pub const HEADER: &str = "# Bratan config — edited by hand and by Settings (ctrl+comma)";

/// Which line of a repeated key wins: list keys (`font-family`) take the first, the rest the last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    First,
    Last,
}

/// Where a key's value in effect comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    Here { line: usize },
    Included { file: PathBuf, line: usize },
    Default,
}

/// The same rule as `parse::lines`: not a comment, and the text before `=` is the key.
fn is_key(line: &str, key: &str) -> bool {
    let t = line.trim();
    !t.starts_with('#') && t.split_once('=').is_some_and(|(k, _)| k.trim() == key)
}

/// `src` without a UTF-8 BOM, the BOM, and the file's line ending.
fn split_bom(src: &str) -> (&str, &str, &'static str) {
    let (bom, body) = match src.strip_prefix('\u{feff}') {
        Some(b) => ("\u{feff}", b),
        None => ("", src),
    };
    (bom, body, if src.contains("\r\n") { "\r\n" } else { "\n" })
}

/// Rewrite the winning `key = …` line to `key = value`, or append one.
pub fn set(src: &str, key: &str, value: &str, which: Which) -> String {
    let (bom, body, _) = split_bom(src);
    let mut lines: Vec<&str> = body.split_inclusive('\n').collect();
    let mut matches = (0..lines.len()).filter(|&i| is_key(lines[i], key));
    let hit = match which {
        Which::First => matches.next(),
        Which::Last => matches.next_back(),
    };
    let Some(i) = hit else {
        return append(src, key, value);
    };
    let old = lines[i];
    let ending = &old[old.trim_end_matches(['\r', '\n']).len()..];
    let line = format!("{key} = {value}{ending}");
    lines[i] = &line;
    let mut out = String::from(bom);
    out.extend(lines);
    out
}

/// Append a `key = value` line, whatever lines the key already has.
pub fn append(src: &str, key: &str, value: &str) -> String {
    let (_, body, nl) = split_bom(src);
    let mut out = String::from(src);
    if !body.is_empty() && !body.ends_with('\n') {
        out.push_str(nl);
    }
    out.push_str(&format!("{key} = {value}{nl}"));
    out
}

/// Remove every `key = …` line.
pub fn unset(src: &str, key: &str) -> String {
    let (bom, body, _) = split_bom(src);
    let mut out = String::from(bom);
    out.extend(body.split_inclusive('\n').filter(|l| !is_key(l, key)));
    out
}

/// Where each of `keys` gets its value, following `config-file` includes in load order.
pub fn origins(path: &Path, keys: &[(&str, Which)]) -> Vec<Origin> {
    let mut entries = Vec::new();
    if let Ok(src) = read(path) {
        entries = crate::collect(&src, path).entries;
    }
    let me = crate::canon(path);
    keys.iter()
        .map(|&(key, which)| {
            let mut m = entries.iter().filter(|e| e.key == key);
            let e = match which {
                Which::First => m.next(),
                Which::Last => m.next_back(),
            };
            match e {
                None => Origin::Default,
                Some(e) if crate::canon(&e.file) == me => Origin::Here { line: e.line },
                Some(e) => Origin::Included {
                    file: e.file.clone(),
                    line: e.line,
                },
            }
        })
        .collect()
}

#[derive(Clone, Copy, PartialEq)]
enum Encoding {
    Utf8,
    Utf16Le,
    Utf16Be,
}

fn decode(bytes: Option<&[u8]>) -> Result<(String, Encoding)> {
    let Some(bytes) = bytes else {
        return Ok((format!("{HEADER}\n"), Encoding::Utf8));
    };
    let utf16 = |be: bool| {
        if !bytes.len().is_multiple_of(2) {
            return Err(Error::new(
                ErrorKind::InvalidData,
                "the UTF-16 config file has a stray byte at the end",
            ));
        }
        let units = bytes[2..].as_chunks::<2>().0.iter().map(|&c| {
            if be {
                u16::from_be_bytes(c)
            } else {
                u16::from_le_bytes(c)
            }
        });
        char::decode_utf16(units)
            .collect::<std::result::Result<String, _>>()
            .map_err(|e| Error::new(ErrorKind::InvalidData, e))
    };
    match bytes {
        [0xFF, 0xFE, ..] => Ok((utf16(false)?, Encoding::Utf16Le)),
        [0xFE, 0xFF, ..] => Ok((utf16(true)?, Encoding::Utf16Be)),
        _ => String::from_utf8(bytes.to_vec())
            .map(|s| (s, Encoding::Utf8))
            .map_err(|_| Error::new(ErrorKind::InvalidData, "the config file is not valid UTF-8")),
    }
}

fn read_bytes(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(b) => Ok(Some(b)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// The file's text. A missing file reads as just the header; a UTF-8 BOM stays as `\u{feff}`.
pub fn read(path: &Path) -> Result<String> {
    decode(read_bytes(path)?.as_deref()).map(|(s, _)| s)
}

// The config itself is replaced by rename. Keep the lock file in place so
// writers waiting on an open handle and new writers always lock the same file.
fn lock_writer(path: &Path) -> Result<File> {
    let mut name = path.as_os_str().to_owned();
    name.push(".bratan.lock");
    let file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(name)?;
    // Settings saves on the UI thread. Don't block it indefinitely on another process.
    let start = Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(TryLockError::Error(e)) => return Err(e),
            Err(TryLockError::WouldBlock) if start.elapsed() < Duration::from_millis(500) => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(TryLockError::WouldBlock) => {
                return Err(Error::new(
                    ErrorKind::WouldBlock,
                    "another window is saving the config file. Please try again",
                ));
            }
        }
    }
}

/// Read the file fresh, apply `edit`, and replace the file atomically in its own encoding.
pub fn write(path: &Path, edit: impl FnOnce(&str) -> String) -> Result<()> {
    try_write(path, |src| Ok((edit(src), ())))
}

/// Plan an edit under the writer lock. On failure leave the original file untouched.
pub(crate) fn try_write<T>(
    path: &Path,
    edit: impl FnOnce(&str) -> Result<(String, T)>,
) -> Result<T> {
    // Write through a symlinked config (dotfiles) rather than replacing the link with a file.
    let resolved = fs::canonicalize(path).ok();
    let path = resolved.as_deref().unwrap_or(path);
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        fs::create_dir_all(dir)?;
    }
    let _lock = lock_writer(path)?;
    // A rename replaces a read-only file on NTFS, so check first.
    if fs::metadata(path).is_ok_and(|m| m.permissions().readonly()) {
        return Err(Error::new(
            ErrorKind::PermissionDenied,
            "the config file is read-only",
        ));
    }
    let original = read_bytes(path)?;
    let (src, enc) = decode(original.as_deref())?;
    let (text, result) = edit(&src)?;
    let bytes: Vec<u8> = match enc {
        Encoding::Utf8 => text.into_bytes(),
        Encoding::Utf16Le => [0xFF, 0xFE]
            .into_iter()
            .chain(text.encode_utf16().flat_map(u16::to_le_bytes))
            .collect(),
        Encoding::Utf16Be => [0xFE, 0xFF]
            .into_iter()
            .chain(text.encode_utf16().flat_map(u16::to_be_bytes))
            .collect(),
    };
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    // `rename` is MoveFileExW(MOVEFILE_REPLACE_EXISTING) on Windows.
    let r = fs::write(&tmp, &bytes).and_then(|()| {
        // External editors don't take our lock. Check as late as possible.
        if read_bytes(path)? != original {
            return Err(Error::other(
                "the config file changed while saving. Please try again",
            ));
        }
        fs::rename(&tmp, path)
    });
    if r.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    r.map(|()| result)
}
