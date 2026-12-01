//! Copies the disc tree into the data directory under its edition's name ([`Edition::dir`]).

use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::path::Path;

use crate::disc::{Disc, Entry};
use crate::edition::Edition;

/// Imports into `root/<edition>/` through `root/import.tmp`: an interrupted or rejected import
/// leaves the edition's directory as it was, a successful one replaces it. `progress` gets (bytes
/// copied, bytes total).
pub fn import(
    disc: &mut Disc,
    root: &Path,
    progress: &mut dyn FnMut(u64, u64),
) -> io::Result<Edition> {
    let tmp = root.join("import.tmp");
    if tmp.exists() {
        fs::remove_dir_all(&tmp)?;
    }
    let copied = copy_tree(disc, &tmp, progress).and_then(|()| Edition::detect(&tmp));
    if copied.is_err() {
        let _ = fs::remove_dir_all(&tmp);
    }
    let edition = copied?;
    let dest = root.join(edition.dir());
    if dest.exists() {
        fs::remove_dir_all(&dest)?;
    }
    fs::rename(&tmp, &dest)?;
    Ok(edition)
}

fn copy_tree(disc: &mut Disc, tmp: &Path, progress: &mut dyn FnMut(u64, u64)) -> io::Result<()> {
    let total = disc.files().iter().map(Entry::bytes).sum();
    let mut copied = 0;
    progress(copied, total);
    for entry in disc.files().to_vec() {
        let path = tmp.join(&entry.path);
        fs::create_dir_all(path.parent().expect("disc paths are relative"))?;
        let mut out = Counted {
            inner: BufWriter::new(File::create(&path)?),
            written: |n| {
                copied += n;
                progress(copied, total);
            },
        };
        disc.read_file(&entry, &mut out)?;
        out.inner.flush()?;
    }
    Ok(())
}

/// Reports each byte count written to `inner` to `written`.
struct Counted<W, F> {
    inner: W,
    written: F,
}

impl<W: Write, F: FnMut(u64)> Write for Counted<W, F> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let n = self.inner.write(data)?;
        (self.written)(n as u64);
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::tests::{data, no_data};
    use crate::disc::tests::{image, no_image};
    use std::path::PathBuf;

    fn tree(root: &Path) -> Vec<PathBuf> {
        let mut files = Vec::new();
        let mut dirs = vec![root.to_owned()];
        while let Some(dir) = dirs.pop() {
            for entry in fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    dirs.push(path);
                } else {
                    files.push(path.strip_prefix(root).unwrap().to_owned());
                }
            }
        }
        files.sort();
        files
    }

    fn scratch(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("tenchu-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        root
    }

    #[test]
    fn import_replaces_the_editions_dir_only() {
        if no_image() || no_data() {
            return;
        }
        let data = data();
        let dir = data.edition().dir();
        let other = Edition::ALL.iter().find(|e| e.dir() != dir).unwrap().dir();
        let root = scratch("import");
        fs::create_dir_all(root.join(dir)).unwrap();
        fs::write(root.join(dir).join("stale"), b"old").unwrap();
        fs::create_dir_all(root.join(other)).unwrap();
        let mut reports = Vec::new();
        let mut progress = |copied, total| reports.push((copied, total));
        let edition = import(&mut Disc::open(&image()).unwrap(), &root, &mut progress).unwrap();
        assert_eq!(edition, data.edition());
        let mut files = tree(&data.path(""));
        files.retain(|p| !["layout.xml", "license_data.dat"].contains(&p.to_str().unwrap()));
        assert_eq!(tree(&root.join(dir)), files);
        assert!(root.join(other).is_dir() && !root.join("import.tmp").exists());
        let total = reports[0].1;
        assert!(reports.is_sorted() && reports.iter().all(|r| r.1 == total));
        assert_eq!(
            (reports[0].0, *reports.last().unwrap()),
            (0, (total, total))
        );
        fs::remove_dir_all(&root).unwrap();
    }
}
