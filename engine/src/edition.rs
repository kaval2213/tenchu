//! The disc's edition: known by `SYSTEM.CNF`'s boot EXE.

use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};

use crate::exe::{Addrs, addrs};
use crate::human::item::ItemKind;
use crate::stage::Stage;
use crate::vol::{context, invalid};

const SCREEN_W: i32 = 320;

/// USA Rev 1 has USA's EXE: it is `Us`, its own `OPEN06.STR` tells itself in the frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Edition {
    Eu,
    Us,
    Jp,
    Jp1,
}

/// SHA1 of each edition's boot EXE.
const BOOT_SHA1: [(&str, Edition); 4] = [
    ("75ac3571f243124eb08f539b210d9eae70ef15da", Edition::Eu),
    ("5159f3fd8d5ea15764e6a4915f3108d2e559860c", Edition::Us),
    ("8597b7668118de571b80f05ca11394b6305e14c5", Edition::Jp),
    ("3057b85a4110d6991651b358edb2c5fe4152792b", Edition::Jp1),
];

impl Edition {
    pub const ALL: [Edition; 4] = [Edition::Eu, Edition::Us, Edition::Jp, Edition::Jp1];

    /// Its name in the port's directories, e.g. `mods/eu/`.
    pub fn dir(self) -> &'static str {
        match self {
            Edition::Eu => "eu",
            Edition::Us => "us",
            Edition::Jp => "jp",
            Edition::Jp1 => "jp1",
        }
    }

    /// Japan or Japan Rev 1.
    pub fn japan(self) -> bool {
        matches!(self, Edition::Jp | Edition::Jp1)
    }

    pub fn video(self) -> Video {
        match self {
            Edition::Eu => Video::Pal,
            Edition::Us | Edition::Jp | Edition::Jp1 => Video::Ntsc,
        }
    }

    /// Of the save's language: only EU's disc has French and Italian.
    pub fn languages(self) -> usize {
        match self {
            Edition::Eu => 3,
            Edition::Us | Edition::Jp | Edition::Jp1 => 1,
        }
    }

    /// EU's of `eu` by `language`, the others' `other` whatever the language.
    pub fn by_language<T: Copy>(self, language: usize, eu: [T; 3], other: T) -> T {
        match self {
            Edition::Eu => eu[language],
            Edition::Us | Edition::Jp | Edition::Jp1 => other,
        }
    }

    /// The stages in the original's order: Japan's has neither `sekisho` nor `bukeya`.
    pub fn stages(self) -> &'static [Stage] {
        match self {
            Edition::Eu | Edition::Us => &Stage::ALL,
            Edition::Jp | Edition::Jp1 => &Stage::ALL[..9],
        }
    }

    /// `ItemKind`'s items in its order.
    pub fn items(self) -> &'static [ItemKind] {
        match self {
            Edition::Eu | Edition::Us => &ItemKind::ALL,
            Edition::Jp | Edition::Jp1 => &ItemKind::JP,
        }
    }

    /// Where its EXEs keep the tables the port reads.
    pub fn addrs(self) -> &'static Addrs {
        match self {
            Edition::Eu => &addrs::EU,
            Edition::Us => &addrs::US,
            Edition::Jp => &addrs::JP,
            Edition::Jp1 => &addrs::JP1,
        }
    }

    /// The edition of the disc tree at `dir`: the SHA1 of the EXE that `SYSTEM.CNF`'s `BOOT=`
    /// names; an unknown one is an error naming both.
    pub fn detect(dir: &Path) -> io::Result<Self> {
        let cnf_path = dir.join("SYSTEM.CNF");
        let cnf = std::fs::read(&cnf_path).map_err(|e| context(&cnf_path, e))?;
        let cnf = String::from_utf8_lossy(&cnf);
        let boot = boot(&cnf).ok_or_else(|| context(&cnf_path, invalid("no BOOT=")))?;
        let exe_path = boot
            .split('\\')
            .fold(dir.to_owned(), |p, part| p.join(part));
        let exe = std::fs::read(&exe_path).map_err(|e| context(&exe_path, e))?;
        let sha1 = hex(&Sha1::digest(&exe));
        (BOOT_SHA1.iter())
            .find(|(known, _)| *known == sha1)
            .map(|&(_, edition)| edition)
            .ok_or_else(|| invalid(format!("unknown edition: BOOT={boot}, SHA1 {sha1}")))
    }
}

/// The TV system an edition is built for: the logic's rate and the screen's lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Video {
    Pal,
    Ntsc,
}

impl Video {
    /// The value of this system.
    pub fn pick<T>(self, pal: T, ntsc: T) -> T {
        match self {
            Video::Pal => pal,
            Video::Ntsc => ntsc,
        }
    }

    /// [`Video::pick`] of a named pair `[pal, ntsc]`.
    pub fn of<T>(self, [pal, ntsc]: [T; 2]) -> T {
        self.pick(pal, ntsc)
    }

    /// Ticks of the logic a second, a tick each two fields.
    pub fn hz(self) -> u32 {
        self.pick(25, 30)
    }

    /// Fields a second.
    pub fn fields_hz(self) -> u32 {
        2 * self.hz()
    }

    pub fn lines(self) -> u16 {
        self.pick(256, 240)
    }

    /// From the screen's middle, where sprites are placed, to its top or bottom edge.
    pub fn half_lines(self) -> i32 {
        i32::from(self.lines()) / 2
    }

    /// A point `x, y` from the screen's top left (a sprite at the offset 0), from its middle.
    pub fn from_top_left(self, at: glam::IVec2) -> glam::IVec2 {
        at - glam::IVec2::new(SCREEN_W / 2, self.half_lines())
    }

    /// A frame of the game's data (motions, the characters' tables), at 30 a second, at
    /// [`Video::hz`].
    pub fn retime(self, frame: i16) -> i16 {
        (i32::from(frame) * self.hz() as i32 / 30) as i16
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The boot EXE's path from the root, e.g. `SLES_013.74` of `BOOT = cdrom:\SLES_013.74;1`.
fn boot(cnf: &str) -> Option<&str> {
    let value = cnf.lines().find_map(|line| {
        let (key, value) = line.split_once('=')?;
        (key.trim().eq_ignore_ascii_case("BOOT")).then_some(value.trim())
    })?;
    let path = value.split_once(':').map_or(value, |(_, path)| path);
    let path = path.split_once(';').map_or(path, |(path, _)| path);
    Some(path.trim_start_matches('\\'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ntsc_keeps_the_data_frames() {
        assert_eq!([7, 30, 31].map(|f| Video::Ntsc.retime(f)), [7, 30, 31]);
        assert_eq!([7, 30, 31].map(|f| Video::Pal.retime(f)), [5, 25, 25]);
    }

    #[test]
    fn japans_items_have_no_costume_and_sleep_first() {
        let nos = [
            ItemKind::Nemurigusuri,
            ItemKind::Gosikimai,
            ItemKind::Gun,
            ItemKind::TheWorld,
        ]
        .map(|k| [k.no(Edition::Eu), k.no(Edition::Jp)]);
        assert_eq!(nos, [[9, 8], [8, 9], [20, 19], [24, 23]]);
        assert!(!Edition::Jp1.items().contains(&ItemKind::Costume));
        assert_eq!(ItemKind::by_no(Edition::Jp, 19), Some(ItemKind::Gun));
        assert_eq!(ItemKind::by_no(Edition::Jp, 24), None);
        assert!(ItemKind::Dokudango.basic(Edition::Jp));
        assert!(!ItemKind::Nemurigusuri.basic(Edition::Jp));
    }

    #[test]
    fn a_foreign_exe_names_boot_and_sha1() {
        let dir = std::env::temp_dir().join(format!("tenchu-edition-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("SYSTEM.CNF"),
            "BOOT = cdrom:\\SLUS_000.01;1\r\nTCB=4\r\n",
        )
        .unwrap();
        std::fs::write(dir.join("SLUS_000.01"), b"").unwrap();
        let error = Edition::detect(&dir).unwrap_err().to_string();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(
            error,
            "unknown edition: BOOT=SLUS_000.01, SHA1 da39a3ee5e6b4b0d3255bfef95601890afd80709"
        );
    }
}
