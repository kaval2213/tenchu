//! `TENCHU/DATA.VOL` (Japan's `TENCHU.VOL`): the game's file archive (`AFS_VOL_200`, big-endian),
//! looked up by the original's paths.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use crate::edition::Edition;

const MAGIC: &[u8] = b"AFS_VOL_200\0";
const HEADER: usize = 0x28;
const RECORD: usize = 0x24;
const RECORD_MAGIC: u16 = 0x4958; // "IX"
const FILE: u16 = 1;
const DIR: u16 = 2;
const NAME: std::ops::Range<usize> = 0x10..0x10 + 19;
/// Where all of the original's paths begin.
const ROOT: &str = r"K:\WORK\CDIMAGE\";

struct Entry {
    flags: u16,
    off: u32,
    size: u32,
    /// The root is `K:`, others `@<parent index>_<name>`.
    name: String,
}

pub struct Vol {
    file: File,
    path: PathBuf,
    entries: Vec<Entry>,
    /// The directory whose files stand in for the volume's at the same path, any case.
    mods: Option<PathBuf>,
    edition: Edition,
}

impl Vol {
    pub fn open(path: &Path, mods: Option<PathBuf>, edition: Edition) -> io::Result<Self> {
        let file = File::open(path).map_err(|e| context(path, e))?;
        let mut vol = Self {
            file,
            path: path.to_owned(),
            entries: Vec::new(),
            mods,
            edition,
        };
        vol.read_table().map_err(|e| context(path, e))?;
        Ok(vol)
    }

    /// Of the disc the volume is on.
    pub fn edition(&self) -> Edition {
        self.edition
    }

    /// Reads a file by the original's path after `ROOT`, e.g. `DEMO\start\warn.tim`: the one in
    /// `mods` if there is one, else the volume's.
    pub fn read(&mut self, path: &str) -> io::Result<Vec<u8>> {
        if let Some(file) = self.mods.as_deref().and_then(|mods| find_file(mods, path)) {
            return std::fs::read(&file).map_err(|e| context(&file, e));
        }
        let (off, size) = self.find(path).map(|e| (e.off, e.size)).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("{}: {path} not found", self.path.display()),
            )
        })?;
        let mut data = vec![0; size as usize];
        self.file
            .seek(SeekFrom::Start(off.into()))
            .and_then(|_| self.file.read_exact(&mut data))
            .map_err(|e| context(&self.path, e))?;
        Ok(data)
    }

    /// `parse` of the file at `path`, its error naming the path.
    pub fn parse<T>(
        &mut self,
        path: &str,
        parse: impl FnOnce(&[u8]) -> io::Result<T>,
    ) -> io::Result<T> {
        parse(&self.read(path)?).map_err(|e| invalid(format!("{path}: {e}")))
    }

    /// Each directory of the upper-cased path becomes `@<its index>_` before the next name.
    fn find(&self, path: &str) -> Option<&Entry> {
        let path = format!("{ROOT}{path}").to_ascii_uppercase();
        let (dirs, name) = path.rsplit_once('\\').unwrap_or(("", &path));
        let mut prefix = String::new();
        if !dirs.is_empty() {
            for dir in dirs.split('\\') {
                let index = self.index(&format!("{prefix}{dir}"), DIR)?;
                prefix = format!("@{index}_");
            }
        }
        self.index(&format!("{prefix}{name}"), FILE)
            .map(|i| &self.entries[i])
    }

    fn index(&self, name: &str, flags: u16) -> Option<usize> {
        self.entries
            .iter()
            .position(|e| (e.name == name) && (e.flags & flags != 0))
    }

    fn read_table(&mut self) -> io::Result<()> {
        let mut header = [0; HEADER];
        self.file.read_exact(&mut header)?;
        if !header.starts_with(MAGIC) {
            return Err(invalid("not an AFS_VOL_200 archive"));
        }
        let count = be32(&header[0x0c..]) as usize;
        let table = be32(&header[0x10..]);
        let mut records = vec![0; count * RECORD];
        self.file.seek(SeekFrom::Start(table.into()))?;
        self.file.read_exact(&mut records)?;
        self.entries = records
            .as_chunks::<RECORD>()
            .0
            .iter()
            .enumerate()
            .map(|(i, r)| {
                if u16::from_be_bytes([r[0], r[1]]) != RECORD_MAGIC {
                    return Err(invalid(format!("bad index record {i}")));
                }
                let name = &r[NAME];
                let len = name.iter().position(|&b| b == 0).unwrap_or(name.len());
                Ok(Entry {
                    flags: u16::from_be_bytes([r[2], r[3]]),
                    off: be32(&r[0x04..]),
                    size: be32(&r[0x0c..]),
                    name: String::from_utf8_lossy(&name[..len]).into_owned(),
                })
            })
            .collect::<io::Result<_>>()?;
        Ok(())
    }
}

/// The file at the volume path `path` under `dir`, each part matched in any case.
fn find_file(dir: &Path, path: &str) -> Option<PathBuf> {
    let file = path.split('\\').try_fold(dir.to_owned(), |dir, part| {
        (std::fs::read_dir(dir).ok()?.flatten())
            .map(|entry| entry.path())
            .find(|p| {
                p.file_name()
                    .is_some_and(|name| name.eq_ignore_ascii_case(part))
            })
    })?;
    file.is_file().then_some(file)
}

fn be32(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

pub(crate) fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

pub(crate) fn context(path: &Path, error: io::Error) -> io::Error {
    io::Error::new(error.kind(), format!("{}: {error}", path.display()))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn vol() -> Vol {
        crate::data::tests::data().vol().unwrap()
    }

    /// Paths of all files, as the original's paths after [`ROOT`].
    pub(crate) fn files(vol: &Vol) -> Vec<String> {
        vol.entries
            .iter()
            .filter(|e| e.flags == FILE)
            .map(|e| full_path(vol, e).strip_prefix(ROOT).unwrap().to_owned())
            .collect()
    }

    fn full_path(vol: &Vol, entry: &Entry) -> String {
        match entry.name.strip_prefix('@') {
            None => entry.name.clone(),
            Some(rest) => {
                let (parent, name) = rest.split_once('_').unwrap();
                let parent = &vol.entries[parent.parse::<usize>().unwrap()];
                format!("{}\\{name}", full_path(vol, parent))
            }
        }
    }

    #[test]
    fn every_file_found_by_its_path() {
        if crate::data::tests::no_data() {
            return;
        }
        let vol = vol();
        let count = |flags| vol.entries.iter().filter(|e| e.flags == flags).count();
        let expected = match vol.edition() {
            crate::edition::Edition::Eu => (581, 31),
            crate::edition::Edition::Us => (516, 29),
            crate::edition::Edition::Jp | crate::edition::Edition::Jp1 => (319, 19),
        };
        assert_eq!((count(FILE), count(DIR)), expected);
        let entries = vol.entries.iter().filter(|e| e.flags == FILE);
        for (path, entry) in files(&vol).into_iter().zip(entries) {
            assert!(
                vol.find(&path)
                    .is_some_and(|found| std::ptr::eq(found, entry)),
                "{path}"
            );
        }
    }

    #[test]
    fn files_are_contiguous() {
        if crate::data::tests::no_data() {
            return;
        }
        let mut vol = vol();
        let table = vol.file.seek(SeekFrom::End(0)).unwrap() - (vol.entries.len() * RECORD) as u64;
        let mut next = HEADER as u64;
        for entry in vol.entries.iter().filter(|e| e.flags == FILE) {
            assert_eq!(u64::from(entry.off), next, "{}", entry.name);
            next += u64::from(entry.size);
        }
        assert_eq!(next, table);
    }

    #[test]
    fn reads_case_insensitively() {
        if crate::data::tests::no_data() {
            return;
        }
        let mut vol = vol();
        let upper = vol.read(r"DEMO\LOADING.TIM").unwrap();
        assert_eq!(vol.read(r"demo\loading.tim").unwrap(), upper);
        assert_eq!(upper[..4], [0x10, 0, 0, 0], "TIM id");
    }

    #[test]
    fn missing_file_names_path() {
        if crate::data::tests::no_data() {
            return;
        }
        let error = vol().read(r"DEMO\NONE.TIM").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        assert!(error.to_string().contains(r"DEMO\NONE.TIM"), "{error}");
    }

    #[test]
    fn mods_stand_in_for_the_volume_in_any_case() {
        if crate::data::tests::no_data() {
            return;
        }
        let data = crate::data::tests::data();
        let mods = std::env::temp_dir().join(format!("tenchu-mods-{}", std::process::id()));
        let dir = mods.join(data.edition().dir()).join("demo");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("Loading.Tim"), b"mod").unwrap();
        let mut vol = data.with_mods(&mods).vol().unwrap();
        assert_eq!(vol.read(r"DEMO\loading.tim").unwrap(), b"mod");
        let card = r"DEMO\load_ten.tim";
        assert_eq!(vol.read(card).unwrap(), self::vol().read(card).unwrap());
        std::fs::remove_dir_all(&mods).unwrap();
    }
}
