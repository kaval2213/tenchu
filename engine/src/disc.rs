//! Discs (raw MODE2/2352 images, CHD or a CD drive) and their ISO9660 file tree with CD-XA streams.

use chd::Chd;
use chd::metadata::{KnownMetadata, MetadataTag};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::tim::le32;
use crate::vol::{context, invalid};

const RAW_SECTOR: usize = 2352;
/// User data of a Form1 sector.
const SECTOR: usize = 2048;
/// The primary volume descriptor's sector.
const PVD_LBA: u32 = 16;
/// CHD CD frame: raw sector and 96 bytes of subcode.
const CHD_FRAME: u32 = 2448;
const SYNC: [u8; 12] = [
    0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0,
];
/// User data of a Form1 sector: after sync, header and subheader.
const FORM1_DATA: std::ops::Range<usize> = 24..24 + SECTOR;
/// Form2 stream sector as a file of 2336-byte sectors stores it: subheader, data and EDC, after sync and header.
const FORM2_DATA: std::ops::Range<usize> = 16..RAW_SECTOR;
/// A stream sector as the import writes it: subheader, data, EDC.
pub(crate) const STREAM_SECTOR: usize = FORM2_DATA.end - FORM2_DATA.start;
/// The subheader's submode bit of an XA audio sector.
pub(crate) const SUBMODE_AUDIO: u8 = 4;
const XA_FORM2: u16 = 0x1000;
const XA_INTERLEAVED: u16 = 0x2000;
const DIRECTORY: u8 = 0x02;

/// A file of the disc tree.
#[derive(Debug, Clone)]
pub struct Entry {
    /// Path from the root without the `;1` version, e.g. `TENCHU/DATA.VOL`.
    pub path: String,
    lba: u32,
    sectors: u32,
    /// Byte size of a plain file (streams always fill whole sectors).
    size: u32,
    /// XA stream: copied as 2336-byte sectors.
    pub stream: bool,
}

impl Entry {
    /// Byte count `Disc::read_file` writes.
    pub fn bytes(&self) -> u64 {
        if self.stream {
            u64::from(self.sectors) * FORM2_DATA.len() as u64
        } else {
            self.size.into()
        }
    }
}

pub struct Disc {
    image: Image,
    image_path: PathBuf,
    files: Vec<Entry>,
}

impl Disc {
    /// Opens `.cue` (its first `FILE`), `.ccd` (the `.img` beside it), a raw `.bin`/`.img`, a
    /// `.chd` or a CD drive (Linux: `/dev/sr0`).
    pub fn open(path: &Path) -> io::Result<Self> {
        let image_path = image_path(path).map_err(|e| context(path, e))?;
        let image = Image::open(&image_path).map_err(|e| context(&image_path, e))?;
        let mut disc = Self {
            image,
            image_path,
            files: Vec::new(),
        };
        disc.read_tree().map_err(|e| context(&disc.image_path, e))?;
        Ok(disc)
    }

    pub fn files(&self) -> &[Entry] {
        &self.files
    }

    pub fn file(&self, path: &str) -> Option<&Entry> {
        self.files.iter().find(|entry| entry.path == path)
    }

    /// Writes the file contents: plain files as their data, streams as 2336-byte sectors.
    pub fn read_file(&mut self, entry: &Entry, out: &mut impl Write) -> io::Result<()> {
        let mut sector = [0; RAW_SECTOR];
        let mut left = entry.size as usize;
        for lba in entry.lba..entry.lba + entry.sectors {
            self.image
                .read_sector(lba, &mut sector)
                .map_err(|e| context(&self.image_path, e))?;
            if entry.stream {
                out.write_all(&sector[FORM2_DATA])?;
            } else {
                let data = &sector[FORM1_DATA];
                let n = left.min(data.len());
                out.write_all(&data[..n])?;
                left -= n;
            }
        }
        Ok(())
    }

    fn read_tree(&mut self) -> io::Result<()> {
        let mut sector = [0; RAW_SECTOR];
        self.image.read_sector(PVD_LBA, &mut sector)?;
        if sector[..12] != SYNC {
            return Err(not_mode2());
        }
        let pvd = &sector[FORM1_DATA];
        if &pvd[..6] != b"\x01CD001" {
            return Err(invalid(format!(
                "no ISO9660 volume descriptor in sector {PVD_LBA}"
            )));
        }
        let root =
            Record::parse(&pvd[156..190]).ok_or_else(|| invalid("bad root directory record"))?;
        self.read_dir(&root, "")
    }

    fn read_dir(&mut self, dir: &Record, prefix: &str) -> io::Result<()> {
        let mut sector = [0; RAW_SECTOR];
        for lba in dir.lba..dir.lba + dir.size.div_ceil(SECTOR as u32) {
            self.image.read_sector(lba, &mut sector)?;
            let mut data = &sector[FORM1_DATA];
            // Records never cross a sector boundary; a zero length pads the rest of the sector.
            while let Some(record) = data
                .first()
                .and_then(|&len| data.get(..usize::from(len)))
                .filter(|r| !r.is_empty())
            {
                data = &data[record.len()..];
                let record = Record::parse(record)
                    .ok_or_else(|| invalid(format!("bad directory record in sector {lba}")))?;
                if record.name.is_empty() {
                    continue;
                }
                let path = format!("{prefix}{}", record.name);
                if record.flags & DIRECTORY != 0 {
                    self.read_dir(&record, &format!("{path}/"))?;
                } else {
                    let stream = record.xa_attributes & (XA_FORM2 | XA_INTERLEAVED) != 0;
                    self.files.push(Entry {
                        path,
                        lba: record.lba,
                        sectors: record.size.div_ceil(SECTOR as u32),
                        size: record.size,
                        stream,
                    });
                }
            }
        }
        Ok(())
    }
}

enum Image {
    Raw(File),
    Chd(Box<ChdImage>),
    #[cfg(target_os = "linux")]
    Drive(File),
}

struct ChdImage {
    chd: Chd<File>,
    frames_per_hunk: u32,
    hunk: Vec<u8>,
    compressed: Vec<u8>,
    loaded: Option<u32>,
}

impl Image {
    /// A CHD is recognised by its magic, whatever the extension.
    fn open(path: &Path) -> io::Result<Self> {
        let mut file = File::open(path)?;
        #[cfg(target_os = "linux")]
        if std::os::unix::fs::FileTypeExt::is_block_device(&file.metadata()?.file_type()) {
            return Ok(Self::Drive(file));
        }
        let mut magic = [0; 8];
        let is_chd = file.read_exact(&mut magic).is_ok() && (&magic == b"MComprHD");
        file.rewind()?;
        if is_chd {
            return Ok(Self::Chd(Box::new(ChdImage::open(file)?)));
        }
        let len = file.metadata()?.len();
        if (len % RAW_SECTOR as u64 != 0) || (len < u64::from(PVD_LBA + 1) * RAW_SECTOR as u64) {
            return Err(not_mode2());
        }
        Ok(Self::Raw(file))
    }

    fn read_sector(&mut self, lba: u32, sector: &mut [u8; RAW_SECTOR]) -> io::Result<()> {
        match self {
            Self::Raw(file) => {
                file.seek(SeekFrom::Start(u64::from(lba) * RAW_SECTOR as u64))?;
                file.read_exact(sector)
            }
            Self::Chd(image) => image.read_sector(lba, sector),
            #[cfg(target_os = "linux")]
            Self::Drive(drive) => linux_drive::read_sector(drive, lba, sector),
        }
    }
}

impl ChdImage {
    fn open(file: File) -> io::Result<Self> {
        let mut chd = Chd::open(file, None)?;
        // Only the first track is read, as with a raw image; it must hold raw MODE2 sectors.
        let track = chd
            .metadata_refs()
            .find(|meta| {
                meta.as_ref()
                    .map_or(true, |m| KnownMetadata::is_cdrom(m.metatag()))
            })
            .transpose()?
            .ok_or_else(|| invalid("not a CD image: no CD track metadata in the CHD"))?
            .read(chd.inner())?;
        let header = chd.header();
        if (header.unit_bytes() != CHD_FRAME)
            || (header.hunk_size() % CHD_FRAME != 0)
            || !String::from_utf8_lossy(&track.value).contains("TYPE:MODE2_RAW ")
        {
            return Err(not_mode2());
        }
        Ok(Self {
            frames_per_hunk: header.hunk_size() / CHD_FRAME,
            hunk: chd.get_hunksized_buffer(),
            compressed: Vec::new(),
            loaded: None,
            chd,
        })
    }

    fn read_sector(&mut self, lba: u32, sector: &mut [u8; RAW_SECTOR]) -> io::Result<()> {
        let hunk = lba / self.frames_per_hunk;
        if self.loaded != Some(hunk) {
            self.loaded = None;
            self.chd
                .hunk(hunk)?
                .read_hunk_in(&mut self.compressed, &mut self.hunk)?;
            self.loaded = Some(hunk);
        }
        let at = ((lba % self.frames_per_hunk) * CHD_FRAME) as usize;
        sector.copy_from_slice(&self.hunk[at..at + RAW_SECTOR]);
        Ok(())
    }
}

/// CD drives the user can import from.
pub fn drives() -> Vec<PathBuf> {
    #[cfg(target_os = "linux")]
    return linux_drive::drives();
    #[cfg(not(target_os = "linux"))]
    Vec::new()
}

#[cfg(target_os = "linux")]
mod linux_drive {
    use super::RAW_SECTOR;
    use std::ffi::{c_int, c_ulong};
    use std::fs::File;
    use std::io;
    use std::os::fd::AsRawFd;
    use std::path::PathBuf;

    /// `<linux/cdrom.h>`: reads the whole 2352-byte sector of any mode at the `cdrom_msf` start
    /// address placed at the beginning of the buffer.
    const CDROMREADRAW: c_ulong = 0x5314;
    /// MSF addresses count from the 2-second pregap of 75 frames per second.
    const PREGAP: u32 = 150;

    unsafe extern "C" {
        fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
    }

    pub(super) fn read_sector(
        drive: &File,
        lba: u32,
        sector: &mut [u8; RAW_SECTOR],
    ) -> io::Result<()> {
        let msf = lba + PREGAP;
        sector[..3].copy_from_slice(&[(msf / 4500) as u8, (msf / 75 % 60) as u8, (msf % 75) as u8]);
        // SAFETY: the buffer holds the `cdrom_msf` the kernel reads and the 2352 bytes it writes
        // back.
        if unsafe { ioctl(drive.as_raw_fd(), CDROMREADRAW, sector.as_mut_ptr()) } < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    pub(super) fn drives() -> Vec<PathBuf> {
        let mut drives: Vec<PathBuf> = std::fs::read_dir("/dev")
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .and_then(|name| name.strip_prefix("sr"))
                    .is_some_and(|n| (!n.is_empty()) && n.bytes().all(|b| b.is_ascii_digit()))
            })
            .collect();
        drives.sort();
        drives
    }
}

/// ISO9660 directory record fields the tree needs.
struct Record {
    lba: u32,
    size: u32,
    flags: u8,
    /// Empty for the `.` and `..` entries.
    name: String,
    xa_attributes: u16,
}

impl Record {
    fn parse(record: &[u8]) -> Option<Self> {
        let u32_at = |at: usize| le32(record, at).ok();
        let name_len = usize::from(*record.get(32)?);
        let name = record.get(33..33 + name_len)?;
        let name = if matches!(name, [0] | [1]) {
            String::new()
        } else {
            let name = String::from_utf8_lossy(name);
            name.split(';').next().unwrap_or_default().to_owned()
        };
        // CD-XA system use area: after the name padded to an even offset; attributes are big-endian
        // at bytes 4..5.
        let system_use = 33 + name_len + (1 - name_len % 2);
        let xa_attributes = record
            .get(system_use + 4..system_use + 8)
            .filter(|xa| &xa[2..] == b"XA")
            .map_or(0, |xa| u16::from_be_bytes([xa[0], xa[1]]));
        Some(Self {
            lba: u32_at(2)?,
            size: u32_at(10)?,
            flags: *record.get(25)?,
            name,
            xa_attributes,
        })
    }
}

fn image_path(path: &Path) -> io::Result<PathBuf> {
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    match extension.as_deref() {
        Some("cue") => {
            let cue = std::fs::read_to_string(path)?;
            let file = cue
                .lines()
                .find_map(|line| cue_file(line.trim()))
                .ok_or_else(|| invalid("no FILE line in the .cue"))?;
            Ok(path.parent().unwrap_or(Path::new("")).join(file))
        }
        Some("ccd") => Ok(path.with_extension("img")),
        _ => Ok(path.to_owned()),
    }
}

/// File name of a cue `FILE "name" BINARY` (or unquoted) line.
fn cue_file(line: &str) -> Option<&str> {
    let (keyword, rest) = line.split_once(char::is_whitespace)?;
    if !keyword.eq_ignore_ascii_case("FILE") {
        return None;
    }
    let rest = rest.trim_start();
    match rest.strip_prefix('"') {
        Some(quoted) => quoted.split_once('"').map(|(name, _)| name),
        None => rest.split_whitespace().next(),
    }
}

/// The next stream sector of `r`; `None` — at the end of it.
pub(crate) fn next_sector(r: &mut impl Read) -> io::Result<Option<[u8; STREAM_SECTOR]>> {
    let mut sector = [0; STREAM_SECTOR];
    match r.read_exact(&mut sector) {
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => Ok(None),
        read => read.map(|()| Some(sector)),
    }
}

fn not_mode2() -> io::Error {
    invalid("not a MODE2/2352 disc image (an .iso with 2048-byte sectors cannot hold XA streams)")
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Without `TENCHU_IMAGE` a test of the disc image passes untested.
    pub(crate) fn no_image() -> bool {
        let absent = std::env::var_os("TENCHU_IMAGE").is_none();
        if absent {
            eprintln!("skipped: set TENCHU_IMAGE");
        }
        absent
    }

    pub(crate) fn image() -> PathBuf {
        std::env::var_os("TENCHU_IMAGE")
            .expect("the test checks no_image() first")
            .into()
    }

    fn read(disc: &mut Disc, entry: &Entry) -> Vec<u8> {
        let mut data = Vec::new();
        disc.read_file(entry, &mut data).unwrap();
        data
    }

    #[test]
    fn only_movies_and_music_are_streams() {
        if no_image() {
            return;
        }
        let disc = Disc::open(&image()).unwrap();
        assert!(disc.files.iter().any(|e| e.stream));
        for entry in &disc.files {
            let movie_or_music = [".STR", ".XA"].iter().any(|ext| entry.path.ends_with(ext));
            assert_eq!(entry.stream, movie_or_music, "{}", entry.path);
        }
    }

    #[test]
    fn files_match_the_data() {
        if no_image() || crate::data::tests::no_data() {
            return;
        }
        let data = crate::data::tests::data();
        let mut disc = Disc::open(&image()).unwrap();
        let vol = disc.files.iter().find(|e| e.path.ends_with(".VOL"));
        let stream = disc.files.iter().find(|e| e.stream);
        for entry in [vol, stream].map(|e| e.expect("on every disc").clone()) {
            assert!(
                read(&mut disc, &entry) == std::fs::read(data.path(&entry.path)).unwrap(),
                "{} differs from TENCHU_DATA",
                entry.path
            );
        }
    }

    #[test]
    fn cue_opens_same_image() {
        if no_image() {
            return;
        }
        let cue = image();
        let read_cnf = |path: &Path| {
            let mut disc = Disc::open(path).unwrap();
            let entry = disc.file("SYSTEM.CNF").expect("on every disc").clone();
            read(&mut disc, &entry)
        };
        assert_eq!(read_cnf(&cue), read_cnf(&cue.with_extension("bin")));
    }

    #[test]
    fn rejects_non_raw_image() {
        let path = std::env::temp_dir().join(format!("tenchu-cnf-{}", std::process::id()));
        std::fs::write(&path, b"BOOT = cdrom:\\SLES_013.74;1\r\n").unwrap();
        let opened = Disc::open(&path);
        std::fs::remove_file(&path).unwrap();
        let Err(error) = opened else {
            panic!("SYSTEM.CNF opened as a disc image");
        };
        assert!(error.to_string().contains("not a MODE2/2352"), "{error}");
    }

    #[test]
    fn cue_file_names() {
        assert_eq!(cue_file(r#"FILE "a b.bin" BINARY"#), Some("a b.bin"));
        assert_eq!(cue_file("file a.bin BINARY"), Some("a.bin"));
        assert_eq!(cue_file("TRACK 01 MODE2/2352"), None);
    }
}
