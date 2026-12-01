//! The game data directory: imported from the owner's disc or checked in a folder they pick.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread::{self, JoinHandle};

use engine::data::Data;
use engine::disc::Disc;
use engine::edition::Edition;
use sdl3::dialog::{DialogError, DialogFileFilter, show_open_file_dialog, show_open_folder_dialog};
use sdl3::video::Window;

use crate::settings::{self, Settings};

const IMAGE_FILTER: DialogFileFilter = DialogFileFilter {
    name: "Tenchu disc image",
    pattern: "cue;ccd;bin;img;chd",
};

pub struct DataDir {
    pub path: PathBuf,
    /// The game's files at `path`.
    pub opened: Option<Data>,
    /// Why the last import or check failed.
    pub error: Option<String>,
    pub job: Option<Job>,
    /// `data` in the user's preference directory: each imported edition's disc tree in its
    /// [`Edition::dir`].
    root: PathBuf,
    /// `mods` beside `root`: under it, each edition's files standing in for its volume's.
    mods: PathBuf,
    /// `saves` beside `root`: each edition's save file.
    saves: PathBuf,
    /// `opened` came about since the game was last loaded.
    fresh: bool,
}

pub enum Job {
    Choosing(Receiver<Result<Vec<PathBuf>, DialogError>>, Pick),
    Checking(PathBuf, JoinHandle<std::io::Result<Data>>),
    Importing(Arc<Progress>, JoinHandle<Result<(PathBuf, Data), String>>),
}

#[derive(Clone, Copy)]
pub enum Pick {
    Folder,
    Image,
}

/// Bytes copied of all.
#[derive(Default)]
pub struct Progress {
    pub done: AtomicU64,
    pub total: AtomicU64,
}

impl DataDir {
    /// `TENCHU_DATA`, else the settings' folder, else the settings' edition in `data` of the user's
    /// preference directory `pref` (by default, the first imported); or `image`, imported anew, its
    /// edition then played.
    pub fn open(image: Option<PathBuf>, settings: &Settings, pref: &Path) -> Self {
        let root = pref.join("data");
        let mut data = Self {
            path: PathBuf::new(),
            opened: None,
            error: None,
            job: None,
            root,
            mods: pref.join("mods"),
            saves: pref.join("saves"),
            fresh: false,
        };
        let edition = (settings.data.edition)
            .or_else(|| data.imported().first().copied())
            .unwrap_or(Edition::Eu);
        data.path = match (std::env::var_os("TENCHU_DATA"), &settings.data.path) {
            (Some(path), _) => PathBuf::from(path),
            (None, Some(path)) => path.clone(),
            (None, None) => data.root.join(edition.dir()),
        };
        match image {
            Some(image) => data.import(image),
            None if data.path.exists() => {
                let opened = Data::open(&data.path).map_err(|error| error.to_string());
                data.take(data.path.clone(), opened);
            }
            None => {}
        }
        data
    }

    /// The opened data: the game runs only on it.
    pub fn opened(&self) -> &Data {
        self.opened.as_ref().expect("the game runs on opened data")
    }

    /// The editions in `root`.
    pub fn imported(&self) -> Vec<Edition> {
        (Edition::ALL.into_iter())
            .filter(|edition| self.root.join(edition.dir()).is_dir())
            .collect()
    }

    /// The save file of the opened data's edition.
    pub fn save_path(&self) -> PathBuf {
        (self.saves).join(format!("{}.toml", self.opened().edition().dir()))
    }

    /// `opened` at `dir` becomes the game's; false if it did not open.
    fn take(&mut self, dir: PathBuf, opened: Result<Data, String>) -> bool {
        match opened {
            Ok(data) => {
                self.path = dir;
                self.opened = Some(data.with_mods(&self.mods));
                self.fresh = true;
                true
            }
            Err(error) => {
                self.error = Some(error);
                false
            }
        }
    }

    /// Checks `edition` in `root`; `poll` plays it.
    pub fn select(&mut self, edition: Edition) {
        self.check(self.root.join(edition.dir()));
    }

    fn check(&mut self, dir: PathBuf) {
        self.error = None;
        let path = dir.clone();
        self.job = Some(Job::Checking(dir, thread::spawn(move || Data::open(&path))));
    }

    /// Opens the dialog of `pick`; its choice is checked or imported by `poll`.
    pub fn pick(&mut self, pick: Pick, window: &Window) {
        let (send, receive) = mpsc::channel();
        let callback: sdl3::dialog::DialogCallback = Box::new(move |chosen, _| {
            let _ = send.send(chosen);
        });
        match pick {
            Pick::Folder => show_open_folder_dialog(None::<PathBuf>, false, window, callback),
            Pick::Image => {
                if let Err(error) =
                    show_open_file_dialog(&[IMAGE_FILTER], None::<PathBuf>, false, window, callback)
                {
                    self.error = Some(error.to_string());
                    return;
                }
            }
        }
        self.job = Some(Job::Choosing(receive, pick));
    }

    /// Imports the disc in the drive or the image at `source` into `root`, over its edition's
    /// directory.
    pub fn import(&mut self, source: PathBuf) {
        let progress = Arc::new(Progress::default());
        let shared = progress.clone();
        let root = self.root.clone();
        self.error = None;
        self.job = Some(Job::Importing(
            progress,
            thread::spawn(move || {
                let mut disc = Disc::open(&source).map_err(|error| error.to_string())?;
                let edition = engine::import(&mut disc, &root, &mut |done, total| {
                    shared.done.store(done, Ordering::Relaxed);
                    shared.total.store(total, Ordering::Relaxed);
                })
                .map_err(|error| {
                    format!(
                        "importing {} into {}: {error}",
                        source.display(),
                        root.display()
                    )
                })?;
                let dir = root.join(edition.dir());
                let data = Data::open(&dir).map_err(|error| error.to_string())?;
                Ok((dir, data))
            }),
        ));
    }

    /// Advances the dialog, the check or the import, a checked folder going into `settings`; true
    /// when the game is to be loaded from `path` anew.
    pub fn poll(&mut self, settings: &mut Settings) -> bool {
        self.job = match self.job.take() {
            Some(Job::Choosing(receive, pick)) => match receive.try_recv() {
                Err(TryRecvError::Empty) => Some(Job::Choosing(receive, pick)),
                Err(TryRecvError::Disconnected) => {
                    unreachable!("SDL calls the dialog callback once")
                }
                Ok(Err(DialogError::Canceled)) => None,
                Ok(Err(error)) => {
                    self.error = Some(error.to_string());
                    None
                }
                Ok(Ok(mut chosen)) => {
                    let chosen = chosen.swap_remove(0);
                    match pick {
                        Pick::Folder => {
                            self.check(chosen);
                            self.job.take()
                        }
                        Pick::Image => {
                            self.import(chosen);
                            self.job.take()
                        }
                    }
                }
            },
            Some(Job::Checking(dir, job)) if job.is_finished() => {
                let opened = crate::joined(job).map_err(|e| format!("{}: {e}", dir.display()));
                self.play(dir, opened, settings);
                None
            }
            Some(Job::Importing(_, job)) if job.is_finished() => {
                match crate::joined(job) {
                    Ok((dir, data)) => self.play(dir, Ok(data), settings),
                    Err(error) => self.error = Some(error),
                }
                None
            }
            job => job,
        };
        std::mem::take(&mut self.fresh)
    }

    /// `take`, and `settings` remember it: an imported edition by its name, any other folder by its
    /// path.
    fn play(&mut self, dir: PathBuf, opened: Result<Data, String>, settings: &mut Settings) {
        if !self.take(dir, opened) {
            return;
        }
        let edition = self.opened().edition();
        if self.path == self.root.join(edition.dir()) {
            settings.data = settings::Data {
                path: None,
                edition: Some(edition),
            };
        } else {
            settings.data.path = Some(self.path.clone());
        }
    }
}

/// How the menu names `edition`.
pub fn name(edition: Edition) -> &'static str {
    match edition {
        Edition::Eu => "Europe",
        Edition::Us => "USA",
        Edition::Jp => "Japan",
        Edition::Jp1 => "Japan Rev 1",
    }
}

/// The layout before editions: the disc tree right in `data`, the save in `save.toml`; both become
/// Europe's, the only edition then.
pub fn migrate(pref: &Path) -> io::Result<()> {
    let saves = pref.join("saves");
    fs::create_dir_all(&saves)?;
    let (old_save, save) = (pref.join("save.toml"), saves.join("eu.toml"));
    if old_save.exists() && !save.exists() {
        fs::rename(old_save, save)?;
    }
    let data = pref.join("data");
    if data.join("SYSTEM.CNF").exists() {
        let old = pref.join("data.old");
        fs::rename(&data, &old)?;
        fs::create_dir(&data)?;
        fs::rename(&old, data.join(Edition::Eu.dir()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_old_layout_becomes_europes() {
        let pref = std::env::temp_dir().join(format!("tenchu-migrate-{}", std::process::id()));
        let _ = fs::remove_dir_all(&pref);
        fs::create_dir_all(pref.join("data/TENCHU")).unwrap();
        fs::write(pref.join("data/SYSTEM.CNF"), "BOOT").unwrap();
        fs::write(pref.join("save.toml"), "stage = 1").unwrap();
        migrate(&pref).unwrap();
        migrate(&pref).unwrap();
        let read = |path: &str| fs::read_to_string(pref.join(path)).unwrap();
        assert_eq!(
            (read("data/eu/SYSTEM.CNF"), read("saves/eu.toml")),
            ("BOOT".into(), "stage = 1".into())
        );
        assert!(pref.join("data/eu/TENCHU").is_dir() && !pref.join("save.toml").exists());
        fs::remove_dir_all(&pref).unwrap();
    }
}
