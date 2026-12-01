//! The game data directory as the import writes it (the disc's tree): its edition and where its
//! files are.

use std::io;
use std::path::{Path, PathBuf};

use crate::edition::Edition;
use crate::exe::Exe;
use crate::vol::Vol;

/// The EXE of a module of the original.
#[derive(Clone, Copy, Debug)]
pub enum Module {
    Run,
    Menu,
    Main,
}

#[derive(Clone, Debug)]
pub struct Data {
    dir: PathBuf,
    edition: Edition,
    /// The edition's directory under the mods' one, its files standing in for the volume's
    /// ([`Vol`]).
    mods: Option<PathBuf>,
}

impl Data {
    /// The disc tree at `dir`, of the edition it is ([`Edition::detect`]).
    pub fn open(dir: &Path) -> io::Result<Self> {
        Ok(Self {
            dir: dir.to_owned(),
            edition: Edition::detect(dir)?,
            mods: None,
        })
    }

    /// The files of `mods/<edition>/` read before the volume's.
    pub fn with_mods(self, mods: &Path) -> Self {
        Self {
            mods: Some(mods.join(self.edition.dir())),
            ..self
        }
    }

    pub fn edition(&self) -> Edition {
        self.edition
    }

    /// The file at `path` from the disc's root, its parts split by `\` or `/`.
    pub fn path(&self, path: &str) -> PathBuf {
        (path.split(['\\', '/'])).fold(self.dir.clone(), |p, part| p.join(part))
    }

    /// The file `name` of the directory `dir` from the root, e.g. `TENCHU/XA`; Japan's disc has
    /// them all in its root.
    fn file(&self, dir: &str, name: &str) -> PathBuf {
        match self.edition.japan() {
            true => self.dir.join(name),
            false => self.path(dir).join(name),
        }
    }

    pub fn vol(&self) -> io::Result<Vol> {
        let name = match self.edition.japan() {
            true => "TENCHU.VOL",
            false => "DATA.VOL",
        };
        Vol::open(&self.file("TENCHU", name), self.mods.clone(), self.edition)
    }

    /// Japan's menu is in its boot EXE, `SLPS_012.72`; its MAIN is `GAME.EXE`.
    pub fn exe_path(&self, module: Module) -> PathBuf {
        self.file(
            "TENCHU",
            match (self.edition.japan(), module) {
                (false, Module::Run) => "RUN.EXE",
                (false, Module::Menu) => "MENU.EXE",
                (false, Module::Main) => "MAIN.EXE",
                (true, Module::Run | Module::Menu) => "SLPS_012.72",
                (true, Module::Main) => "GAME.EXE",
            },
        )
    }

    pub fn exe(&self, module: Module) -> io::Result<Exe> {
        Exe::read(&self.exe_path(module), self.edition)
    }

    /// The movie `name`, e.g. `SME.STR`.
    pub fn movie(&self, name: &str) -> PathBuf {
        self.file("TENCHU/MOVIE", name)
    }

    /// The XA file `name` of the music, e.g. `MUSIC.XA`.
    pub fn xa(&self, name: &str) -> PathBuf {
        self.file("TENCHU/XA", name)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Without `TENCHU_DATA` a test of the game's files passes untested.
    pub(crate) fn no_data() -> bool {
        let absent = std::env::var_os("TENCHU_DATA").is_none();
        if absent {
            eprintln!("skipped: set TENCHU_DATA");
        }
        absent
    }

    pub(crate) fn data() -> Data {
        let dir = std::env::var_os("TENCHU_DATA").expect("the test checks no_data() first");
        Data::open(Path::new(&dir)).unwrap_or_else(|e| panic!("TENCHU_DATA: {e}"))
    }

    pub(crate) fn edition() -> crate::edition::Edition {
        static EDITION: std::sync::OnceLock<crate::edition::Edition> = std::sync::OnceLock::new();
        *EDITION.get_or_init(|| data().edition())
    }

    pub(crate) fn video() -> crate::edition::Video {
        data().edition().video()
    }
}
