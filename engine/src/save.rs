//! The state the menu and the stages share, in memory, and its file instead of the memory card's.
//! `Default` is the new game.

use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::edition::Edition;
use crate::event::Tally;
use crate::human::item::{self, INFINITE, ItemKind, LOCKED};
use crate::item_select::LIMIT_99;
use crate::rand::Rand;
use crate::results::Next;
use crate::stage::{LAYOUT_NUM, Stage};
use crate::vol::{context, invalid};

/// The inventory's items.
pub const ITEMS: usize = 20;
/// Japan's.
pub const JP_ITEMS: usize = 19;
bitflags::bitflags! {
    /// The file keeps only `NO_BRIEFING` (Japan's `retry`), and its readers clear them.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Flags: u8 {
        /// `ItemSelect` without `Briefing` (a retry).
        const NO_BRIEFING = 1;
        /// The stage select picks the layout (a code).
        const LAYOUTS = 4;
        /// Japanese speech (a code).
        const VOICE_J = 8;
    }
}
/// The subdirectories of `SOUND\` and `ANIM\` by `Save::language`.
pub const LANGUAGE_DIRS: [&str; 3] = ["", r"FRENCH\", r"ITALIAN\"];

/// `language`'s of [`LANGUAGE_DIRS`]; the editions with one language have none.
pub fn language_dir(edition: Edition, language: usize) -> &'static str {
    edition.by_language(language, LANGUAGE_DIRS, "")
}
pub const RIKIMARU: usize = 0;
pub const AYAME: usize = 1;
/// The training's records, best first.
pub const RECORDS: usize = 5;
/// The time of an empty training record, seconds (59:59).
pub const EMPTY_RECORD: u32 = 3599;
/// The rank that gives the stage's bonus item.
pub const BEST_RANK: i16 = 4;
/// By `Stage`.
pub const BONUS_ITEMS: [ItemKind; Stage::ALL.len()] = [
    ItemKind::Shinsoku,
    ItemKind::Kaengeki,
    ItemKind::Goshinfuda,
    ItemKind::Rikimarukochan,
    ItemKind::Kawarimi,
    ItemKind::Hensin,
    ItemKind::Ninken,
    ItemKind::Manebue,
    ItemKind::Happou,
    ItemKind::Nemurigusuri,
    ItemKind::Costume,
];

/// A stage's tally as bytes (no civilians) at frame `time`; all zero — none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StageRecord {
    pub tally: Tally,
    pub time: u32,
}

/// A training's record; time 0 — none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TrainingRecord {
    pub time: u32,
    pub rank: i16,
    pub chara: usize,
}

/// Japan's stages.
pub const JP_STAGES: usize = 9;

/// Japan's best of a stage (yamijou's — written by ENDING's results): its points, not its tally; a
/// greater `score` replaces it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StageBest {
    pub stealth_score: i16,
    pub alert_score: u8,
    /// Frames, cut to `s16` as in the original.
    pub time: i16,
    pub detections: i16,
    pub civilian_kills: u8,
    pub score: i16,
}

impl Default for StageBest {
    /// Japan's new game's.
    fn default() -> Self {
        Self {
            stealth_score: 0,
            alert_score: 0,
            time: 0,
            detections: 15,
            civilian_kills: 0,
            score: 4,
        }
    }
}

/// The file has the fields the original's save has; a missing one is a new game's, an unknown one
/// is skipped.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Save {
    /// `RIKIMARU` or `AYAME`.
    pub chara: usize,
    /// Its name in the file; the number of older files (the index in EU's stage table) is read too.
    #[serde(deserialize_with = "stage_or_index")]
    pub stage: Stage,
    /// `< stage::LAYOUT_NUM`; `None` (`"random"` in the file) — the stage's load picks one and
    /// writes it here.
    #[serde(with = "layout")]
    pub layout: Option<usize>,
    /// The player's inventory at the stage's start.
    pub items: [u8; ITEMS],
    /// `limits` at the stage's start: what `quit_to_menu` gives back.
    pub items_backup: [u8; ITEMS],
    #[serde(rename = "retry", with = "retry")]
    pub flags: Flags,
    /// The last stage's.
    pub last: StageRecord,
    /// 0 — easy, 1 — hard.
    pub difficulty: u8,
    /// 0 — English, 1 — French, 2 — Italian.
    pub language: usize,
    /// After the results, the save screen.
    pub auto_save: bool,
    /// By the characters: the greatest `StageInfo::no` cleared; Japan's open stages are it + 1, at
    /// most 8.
    pub stages_cleared: [u8; 2],
    /// `[chara][stage][layout]`: the best by the rank's sum.
    pub records: [[[StageRecord; LAYOUT_NUM]; Stage::ALL.len()]; 2],
    /// By the characters: how many of each item `ItemSelect` gives at most; `LOCKED` — not opened.
    pub item_limits: [[u8; ITEMS]; 2],
    pub training: [TrainingRecord; RECORDS],
    /// Japan's, by its stage index.
    pub bests: [StageBest; JP_STAGES],
    /// MAIN's, not the original's save: the buttons held at the last presses of the item select and
    /// the pause, `[0]` — the newest.
    #[serde(skip)]
    pub cheat_history: [u16; 12],
    /// MAIN's, not the original's save: the costume the player put on, worn until MAIN is
    /// loaded again (`Game::dress`).
    #[serde(skip)]
    pub costume: Costume,
}

/// The costume worn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Costume {
    #[default]
    Off,
    /// `RIKIMAUA`, `AYAMEA`.
    On,
    /// The costume's limit `INFINITE` from the code: Ayame's `AYAMES`.
    Code,
}

impl Default for Save {
    fn default() -> Self {
        let mut limits = [LOCKED; ITEMS];
        for (i, n) in [
            (ItemKind::Kaginawa, INFINITE),
            (ItemKind::Shuriken, 6),
            (ItemKind::Makibisi, 6),
            (ItemKind::Kusuri, 2),
            (ItemKind::Fire, 1),
            (ItemKind::Smoke, 1),
            (ItemKind::Dokudango, 3),
            (ItemKind::Gosikimai, 5),
        ] {
            limits[i] = n;
        }
        Self {
            chara: RIKIMARU,
            stage: Stage::Akindo,
            layout: Some(0),
            items: [0; ITEMS],
            items_backup: [0; ITEMS],
            flags: Flags::empty(),
            last: StageRecord::default(),
            difficulty: 0,
            language: 0,
            auto_save: false,
            stages_cleared: [0; 2],
            records: Default::default(),
            item_limits: [limits; 2],
            training: Default::default(),
            bests: Default::default(),
            cheat_history: [0; 12],
            costume: Costume::Off,
        }
    }
}

impl Save {
    /// A new game of `edition`: Japan's is its boot's.
    pub fn new(edition: Edition) -> Self {
        let new = Self::default();
        if !edition.japan() {
            return new;
        }
        Self {
            layout: None,
            items_backup: new.item_limits[RIKIMARU],
            // Rank 4 — the worst grade.
            training: std::array::from_fn(|i| TrainingRecord {
                time: EMPTY_RECORD * edition.video().hz(),
                rank: 0,
                chara: i & 1,
            }),
            ..new
        }
    }

    /// The file at `path`; `None` — there is none.
    pub fn read(path: &Path) -> io::Result<Option<Self>> {
        let text = match std::fs::read_to_string(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            text => text.map_err(|e| context(path, e))?,
        };
        let save: Self =
            toml::from_str(&text).map_err(|e| context(path, invalid(e.to_string())))?;
        save.check().map_err(|e| context(path, invalid(e)))?;
        Ok(Some(save))
    }

    /// Into a file beside `path` renamed to it: a failed write leaves the old file whole.
    pub fn write(&self, path: &Path) -> io::Result<()> {
        let text = toml::to_string(self).map_err(|e| invalid(e.to_string()))?;
        let new = path.with_extension("toml.new");
        std::fs::write(&new, text).map_err(|e| context(&new, e))?;
        std::fs::rename(&new, path).map_err(|e| context(path, e))
    }

    /// The fields that index the game's tables.
    fn check(&self) -> Result<(), &'static str> {
        let charas = self.item_limits.len();
        if self.chara >= charas {
            return Err("chara: no such character");
        }
        if (self.training.iter()).any(|r| r.chara >= charas) {
            return Err("training: no such character");
        }
        if self.layout.is_some_and(|l| l >= LAYOUT_NUM) {
            return Err("layout: no such layout");
        }
        if self.language >= LANGUAGE_DIRS.len() {
            return Err("language: no such language");
        }
        Ok(())
    }

    /// The stage's results before their screen: the stage's `tally` at frame `time` is `last` and,
    /// if its sum beats it, the layout's record (Japan's — its `bests`, written by the screen:
    /// yamijou's by ENDING's); the training's goes among its records too — at the place returned,
    /// if it made it in; `time` — of `edition`'s ticks.
    pub fn record(&mut self, edition: Edition, tally: &Tally, time: u32) -> Option<usize> {
        let hz = edition.video().hz();
        let byte = |v: i16| i16::from(v as u8);
        let last = StageRecord {
            tally: Tally {
                stealth_kills: byte(tally.stealth_kills),
                detections: byte(tally.detections),
                alert_kills: byte(tally.alert_kills),
                civilian_kills: byte(tally.civilian_kills),
                bosses: byte(tally.bosses),
                enemies: byte(tally.enemies),
                civilians: 0,
            },
            time,
        };
        self.last = last;
        if edition.japan() && (self.stage != Stage::Tanren) {
            let rank = last.tally.rank_in(edition, self.stage);
            let best = &mut self.bests[self.stage.index(edition)];
            if best.score < rank.sum {
                *best = StageBest {
                    stealth_score: rank.stealth,
                    alert_score: rank.alert as u8,
                    time: time as i16,
                    detections: last.tally.detections,
                    civilian_kills: last.tally.civilian_kills as u8,
                    score: rank.sum,
                };
            }
        }
        let rank = last.tally.rank_in(edition, self.stage);
        let layout = self.layout.expect("the stage's load picked the layout");
        let saved = &mut self.records[self.chara][self.stage as usize][layout];
        if rank.sum > saved.tally.rank_in(edition, self.stage).sum {
            *saved = last;
        }
        if self.stage != Stage::Tanren {
            return None;
        }
        let japan = edition.japan();
        let records = &mut self.training;
        if !japan {
            for record in records.iter_mut().filter(|r| r.time == 0) {
                *record = TrainingRecord {
                    time: EMPTY_RECORD * hz,
                    ..TrainingRecord::default()
                };
            }
        }
        // Japan's goes before an equal time too, kept in whole seconds up to 59:59.
        let pos = records.iter().position(|r| {
            (r.rank < rank.rank)
                || ((r.rank == rank.rank) && ((time < r.time) || (japan && (time == r.time))))
        })?;
        records.copy_within(pos..RECORDS - 1, pos + 1);
        records[pos] = TrainingRecord {
            time: match japan {
                true => time.min(EMPTY_RECORD * hz) / hz * hz,
                false => time,
            },
            rank: rank.rank,
            chara: self.chara,
        };
        Some(pos)
    }

    /// The stage's results after their screen (the training's too), before the auto save: the
    /// reward by the rank of `last`, the items left in the `player`'s inventory added to the
    /// limits. `rand` — the game's.
    pub fn after_results(&mut self, edition: Edition, player: &[u8; item::KINDS], rand: &mut Rand) {
        let rank = self.last.tally.rank_in(edition, self.stage).rank;
        if self.stage == Stage::Tanren {
            if rank == BEST_RANK {
                let bonus = BONUS_ITEMS[self.stage as usize];
                let chara = self.limits_chara(edition);
                for v in [
                    &mut self.item_limits[chara][bonus],
                    &mut self.items_backup[bonus],
                ] {
                    if *v == LOCKED {
                        *v = 1;
                    }
                }
            }
            return;
        }
        self.items_reward(edition, rank, rand);
        let cleared = &mut self.stages_cleared[self.chara];
        *cleared = (*cleared).max(self.stage.info(edition).no);
        let chara = self.limits_chara(edition);
        let limits = &mut self.item_limits[chara];
        for &i in &edition.items()[ItemKind::Shuriken.no(edition)..item_num(edition)] {
            let n = player[i];
            if n == INFINITE {
                limits[i] = n;
            } else if n != 0 {
                if limits[i] == LOCKED {
                    limits[i] = 0;
                }
                limits[i] = limits[i].wrapping_add(n).min(LIMIT_99);
            }
            self.items[i] = 0;
        }
        self.backup_item_limits(edition);
    }

    /// Yamijou's results, which have no screen (ENDING's own come after its movies): recorded, then
    /// after them × — ENDING with the stage and the layout as they were.
    pub fn after_last_stage(
        &mut self,
        edition: Edition,
        tally: &Tally,
        time: u32,
        player: &[u8; item::KINDS],
        rand: &mut Rand,
    ) {
        self.record(edition, tally, time);
        self.after_results(edition, player, rand);
        self.after_pick(edition, Next::Next);
    }

    /// ENDING's results after their screen, before the auto save: Japan's reward by the rank of
    /// `last` once more (EU's — nothing). `rand` — the game's: Japan's BIOS `rand` goes on.
    pub fn after_ending(&mut self, edition: Edition, rand: &mut Rand) {
        if edition.japan() {
            let rank = self.last.tally.rank_in(edition, self.stage).rank;
            self.items_reward(edition, rank, rand);
        }
    }

    /// The results' `pick` after the auto save: × the next stage (after yamijou — ENDING, the stage
    /// stays), Start the same without the briefing, △ the menu; the training's — only the menu.
    pub fn after_pick(&mut self, edition: Edition, pick: Next) {
        if self.stage == Stage::Tanren {
            if pick == Next::Menu {
                self.menu();
            }
            return;
        }
        match pick {
            Next::Next => {
                self.flags.remove(Flags::NO_BRIEFING);
                if let Some(next) = self.stage.next(edition) {
                    self.stage = next;
                    // Japan's results keep the layout the stage's load picked.
                    if !edition.japan() {
                        self.layout = None;
                    }
                }
            }
            Next::Retry => self.flags.insert(Flags::NO_BRIEFING),
            Next::Menu => self.menu(),
        }
    }

    /// `GameOver`'s pick: the continue (`Next::Retry`) — the same without the briefing, else the
    /// menu.
    pub fn after_game_over(&mut self, edition: Edition, pick: Next) {
        self.backup_item_limits(edition);
        if pick == Next::Retry {
            self.flags.insert(Flags::NO_BRIEFING);
        } else {
            self.menu();
        }
    }

    /// The limits as at the stage's start.
    pub fn quit_to_menu(&mut self, edition: Edition) {
        *self.limits_mut(edition) = self.items_backup;
        self.menu();
    }

    pub fn backup_item_limits(&mut self, edition: Edition) {
        self.items_backup = *self.limits(edition);
    }

    /// The character's `item_limits`; Japan's one set of limits is `RIKIMARU`'s.
    pub fn limits(&self, edition: Edition) -> &[u8; ITEMS] {
        &self.item_limits[self.limits_chara(edition)]
    }

    pub fn limits_mut(&mut self, edition: Edition) -> &mut [u8; ITEMS] {
        &mut self.item_limits[self.limits_chara(edition)]
    }

    fn limits_chara(&self, edition: Edition) -> usize {
        if edition.japan() {
            RIKIMARU
        } else {
            self.chara
        }
    }

    /// To the menu: the next stage with its briefing; then akindo, until the menu picks the stage.
    fn menu(&mut self) {
        self.flags.remove(Flags::NO_BRIEFING);
        self.stage = Stage::Akindo;
        self.layout = None;
    }

    /// By `rank`: more of the items, some of them at random, and the stage's bonus item opened at
    /// the best.
    fn items_reward(&mut self, edition: Edition, rank: i16, rand: &mut Rand) {
        let japan = edition.japan();
        let chara = self.limits_chara(edition);
        let limits = &mut self.item_limits[chara];
        let kinds = &edition.items()[..item_num(edition)];
        // Japan's rewards the items before `Kawarimi` as basic.
        let basic = |k: ItemKind| match japan {
            true => k.no(edition) < ItemKind::Kawarimi.no(edition),
            false => k.basic(edition),
        };
        // `n` more of item `k`: a basic one opens empty first, the others only if opened.
        let mut add = |k: ItemKind, n: u8| {
            if basic(k) && (limits[k] == LOCKED) {
                limits[k] = 0;
            } else if limits[k] == LOCKED {
                return false;
            }
            limits[k] = limits[k].wrapping_add(n);
            true
        };
        let grade = BEST_RANK - rank;
        if grade <= 2 {
            for &k in &kinds[ItemKind::Shuriken.no(edition)..] {
                add(k, if grade == 0 { 2 } else { 1 });
            }
        }
        let mut random = match grade {
            1 | 3 => 5,
            4 => 3,
            _ => 0,
        };
        let end = if japan {
            JP_ITEMS
        } else {
            ItemKind::Costume.no(edition)
        };
        while random != 0 {
            let no = rand.range(ItemKind::Shuriken.no(edition) as i32, end as i32);
            if add(kinds[no as usize], 1) {
                random -= 1;
            }
        }
        let bonus = &mut limits[BONUS_ITEMS[self.stage as usize]];
        if (grade == 0) && (*bonus == LOCKED) {
            *bonus = 1;
        }
        if !japan && (limits[ItemKind::Costume] != LOCKED) {
            limits[ItemKind::Costume] = 1;
        }
    }
}

fn item_num(edition: Edition) -> usize {
    if edition.japan() { JP_ITEMS } else { ITEMS }
}

fn stage_or_index<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Stage, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum File {
        Index(usize),
        Name(Stage),
    }
    match File::deserialize(d)? {
        File::Index(i) => (Stage::ALL.get(i).copied())
            .ok_or_else(|| serde::de::Error::custom("stage: no such stage")),
        File::Name(stage) => Ok(stage),
    }
}

/// `Save::flags` in the file: `retry`, [`Flags::NO_BRIEFING`]; the others are cleared when it is
/// read.
mod retry {
    use serde::{Deserialize, Deserializer, Serializer};

    use super::Flags;

    pub fn serialize<S: Serializer>(flags: &Flags, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_bool(flags.contains(Flags::NO_BRIEFING))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Flags, D::Error> {
        Ok(match bool::deserialize(d)? {
            true => Flags::NO_BRIEFING,
            false => Flags::empty(),
        })
    }
}

/// `Save::layout` in the file: the number, or `"random"`; 255 of older files is read too.
mod layout {
    use serde::de::Error;
    use serde::{Deserialize, Deserializer, Serializer};

    use crate::stage::LAYOUT_RANDOM;

    const RANDOM: &str = "random";

    pub fn serialize<S: Serializer>(layout: &Option<usize>, s: S) -> Result<S::Ok, S::Error> {
        match layout {
            Some(n) => s.serialize_u64(*n as u64),
            None => s.serialize_str(RANDOM),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<usize>, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Layout {
            No(usize),
            Name(String),
        }
        match Layout::deserialize(d)? {
            Layout::No(LAYOUT_RANDOM) => Ok(None),
            Layout::No(n) => Ok(Some(n)),
            Layout::Name(name) if name == RANDOM => Ok(None),
            Layout::Name(name) => Err(D::Error::custom(format!(
                "layout: {name:?} is not {RANDOM:?}"
            ))),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Of `stage` in `layout` with the hook and a shuriken.
    pub(crate) fn save(stage: Stage, layout: usize) -> Save {
        let mut items = [0; ITEMS];
        items[ItemKind::Kaginawa] = INFINITE;
        items[ItemKind::Shuriken] = 1;
        Save {
            stage,
            layout: Some(layout),
            items,
            ..Save::default()
        }
    }

    fn tally(stealth_kills: i16, detections: i16) -> Tally {
        Tally {
            stealth_kills,
            detections,
            enemies: 10,
            ..Tally::default()
        }
    }

    /// A new game's limits; rank 4 on akindo (`grade` 0): two more of each opened, the basic ones
    /// (to the jirai) opened, shinsoku with one; rank 1 (`grade` 3): five more at random — locked
    /// others are drawn again; rank 2: one more of each opened.
    #[test]
    fn items_reward_is_by_the_rank() {
        let new = Save::default().item_limits[RIKIMARU];
        let reward = |rank, seed| {
            let mut s = Save::default();
            s.items_reward(Edition::Eu, rank, &mut Rand { seed });
            s.item_limits[RIKIMARU]
        };
        let best = reward(4, 0);
        assert_eq!(best[..10], [INFINITE, 8, 8, 4, 3, 3, 2, 5, 7, LOCKED]);
        assert_eq!(best[ItemKind::Shinsoku], 1);
        assert_eq!((best.iter()).filter(|&&n| n == LOCKED).count(), ITEMS - 10);
        // Seed 1 draws 9, 17, 16 (locked others: drawn again), then 2, 2, …
        let random = reward(1, 1);
        let opened = |l: [u8; ITEMS]| -> u32 {
            (l[..ItemKind::Nemurigusuri as usize].iter())
                .map(|&n| u32::from(if n == LOCKED { 0 } else { n }))
                .sum()
        };
        assert_eq!(opened(random) - opened(new), 5);
        assert_eq!(
            random[ItemKind::Nemurigusuri as usize..],
            new[ItemKind::Nemurigusuri as usize..]
        );
        assert_eq!(random[ItemKind::Makibisi], new[ItemKind::Makibisi] + 2);
        let good = reward(2, 0);
        assert_eq!(good[..10], [INFINITE, 7, 7, 3, 2, 2, 1, 4, 6, LOCKED]);
    }

    /// The best sum stays the layout's record; the leftovers of the inventory go to the limits,
    /// capped at 99, the inventory empties but the hook; Start retries without the briefing.
    #[test]
    fn the_results_keep_the_best_and_the_leftovers() {
        let mut s = save(Stage::Akindo, 1);
        s.record(Edition::Eu, &tally(5, 0), 100);
        s.record(Edition::Eu, &tally(1, 3), 50);
        assert_eq!(s.last.time, 50);
        assert_eq!(s.records[RIKIMARU][0][1].time, 100);
        let mut player = [0; item::KINDS];
        player[ItemKind::Shuriken] = 98;
        player[ItemKind::Jirai] = 2;
        player[ItemKind::Kawarimi] = 1;
        s.after_results(Edition::Eu, &player, &mut Rand::default());
        s.after_pick(Edition::Eu, Next::Retry);
        let limits = s.item_limits[RIKIMARU];
        assert_eq!(limits[ItemKind::Shuriken], 99);
        assert_eq!(limits[ItemKind::Jirai], 3);
        assert_eq!(limits[ItemKind::Kawarimi], 1);
        assert_eq!(s.items_backup, limits);
        assert_eq!(s.items[1..], [0; ITEMS - 1]);
        assert_eq!(s.items[ItemKind::Kaginawa], INFINITE);
        assert_eq!(s.stages_cleared[RIKIMARU], 1);
        assert_eq!(
            (s.flags, s.stage, s.layout),
            (Flags::NO_BRIEFING, Stage::Akindo, Some(1))
        );
        s.after_results(Edition::Eu, &player, &mut Rand::default());
        s.after_pick(Edition::Eu, Next::Next);
        assert_eq!(
            (s.flags, s.stage, s.layout),
            (Flags::empty(), Stage::Jouka, None)
        );
    }

    /// △ on the results after a retry: the menu's next stage starts with its briefing.
    #[test]
    fn the_results_menu_brings_the_briefing_back() {
        let mut s = save(Stage::Temple, 1);
        s.after_pick(Edition::Eu, Next::Retry);
        s.after_results(Edition::Eu, &[0; item::KINDS], &mut Rand::default());
        s.after_pick(Edition::Eu, Next::Menu);
        assert_eq!(
            (s.flags, s.stage, s.layout),
            (Flags::empty(), Stage::Akindo, None)
        );
    }

    /// After yamijou × goes to ENDING with the stage and the layout as they were.
    #[test]
    fn the_last_stage_stays_for_the_ending() {
        let yamijou = Stage::Yamijou;
        let mut s = save(yamijou, 2);
        s.flags = Flags::NO_BRIEFING;
        s.after_pick(Edition::Eu, Next::Next);
        assert_eq!(
            (s.flags, s.stage, s.layout),
            (Flags::empty(), yamijou, Some(2))
        );
    }

    /// Yamijou's results without a screen: its time is the last, it is cleared, the reward and the
    /// leftovers go to the limits (rank 4: two more); the stage and the layout stay for ENDING.
    #[test]
    fn the_last_stage_s_results_go_to_the_ending() {
        let yamijou = Stage::Yamijou;
        let mut s = save(yamijou, 2);
        let mut player = [0; item::KINDS];
        player[ItemKind::Jirai] = 2;
        s.after_last_stage(
            Edition::Eu,
            &tally(5, 0),
            100,
            &player,
            &mut Rand::default(),
        );
        assert_eq!(s.last.time, 100);
        assert_eq!(s.stages_cleared[RIKIMARU], yamijou.info(Edition::Eu).no);
        assert_eq!(s.item_limits[RIKIMARU][ItemKind::Jirai], 2 + 2);
        assert_eq!(
            (s.flags, s.stage, s.layout),
            (Flags::empty(), yamijou, Some(2))
        );
    }

    fn file(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("tenchu-save-{name}-{}.toml", std::process::id()))
    }

    /// What is written reads back the same, but MAIN's own fields and the flags other than the
    /// retry.
    #[test]
    fn the_file_reads_back_what_was_written() {
        let mut s = save(Stage::Jouka2, 2);
        s.record(Edition::Eu, &tally(5, 1), 1234);
        s.after_results(Edition::Eu, &[2; item::KINDS], &mut Rand::default());
        s.after_pick(Edition::Eu, Next::Retry);
        s.training[1] = TrainingRecord {
            time: 300,
            rank: 3,
            chara: AYAME,
        };
        (s.chara, s.language, s.auto_save) = (AYAME, 2, true);
        s.cheat_history[0] = 7;
        s.costume = Costume::On;
        s.flags.insert(Flags::LAYOUTS);
        let path = file("round");
        s.write(&path).unwrap();
        assert!(
            std::fs::read_to_string(&path)
                .unwrap()
                .contains("stage = \"jouka2\"")
        );
        let read = Save::read(&path).unwrap().unwrap();
        std::fs::remove_file(&path).unwrap();
        (s.cheat_history[0], s.costume, s.flags) = (0, Costume::Off, Flags::NO_BRIEFING);
        assert_eq!(read, s);
    }

    /// An empty file is a new game, an unknown field is skipped, no file is none; a stage out of
    /// the table is an error naming the file.
    #[test]
    fn the_file_is_read_leniently_but_its_indices_checked() {
        let path = file("lenient");
        std::fs::write(&path, "").unwrap();
        assert_eq!(Save::read(&path).unwrap(), Some(Save::default()));
        std::fs::write(&path, "stage = 3\nmagic = 1\n[last]\ntime = 9\n").unwrap();
        let read = Save::read(&path).unwrap().unwrap();
        assert_eq!((read.stage, read.last.time), (Stage::Temple, 9));
        std::fs::write(&path, "stage = \"cave\"\n").unwrap();
        assert_eq!(Save::read(&path).unwrap().unwrap().stage, Stage::Cave);
        std::fs::write(&path, "stage = 11\n").unwrap();
        let error = Save::read(&path).unwrap_err();
        assert!(
            error.to_string().contains(&*path.to_string_lossy()),
            "{error}"
        );
        std::fs::remove_file(&path).unwrap();
        assert_eq!(Save::read(&path).unwrap(), None);
    }

    /// A file of the numbers before: `layout = 255` is the random one, `flags` is skipped; the
    /// random one is written by its name.
    #[test]
    fn an_old_file_reads_the_same() {
        let path = file("old");
        std::fs::write(&path, "layout = 255\nflags = 12\n").unwrap();
        let read = Save::read(&path).unwrap().unwrap();
        assert_eq!(
            read,
            Save {
                layout: None,
                ..Save::default()
            }
        );
        read.write(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("layout = \"random\""), "{text}");
        assert_eq!(Save::read(&path).unwrap().unwrap(), read);
        std::fs::remove_file(&path).unwrap();
    }

    /// Japan's new game goes through the file: its records and bests are its boot's.
    #[test]
    fn japan_s_new_game_reads_back() {
        let s = Save::new(Edition::Jp);
        assert_eq!(
            (s.layout, s.training[1].chara, s.training[4].time),
            (None, AYAME, 3599 * 30)
        );
        assert_eq!((s.bests[8].detections, s.bests[8].score), (15, 4));
        let path = file("japan");
        s.write(&path).unwrap();
        let read = Save::read(&path).unwrap().unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(read, s);
    }

    /// Quitting to the menu gives the limits of the stage's start back.
    #[test]
    fn quitting_to_the_menu_gives_the_limits_back() {
        let mut s = save(Stage::Temple, 0);
        s.backup_item_limits(Edition::Eu);
        let start = s.item_limits[RIKIMARU];
        s.item_limits[RIKIMARU][ItemKind::Shuriken] = 50;
        s.flags = Flags::NO_BRIEFING;
        s.quit_to_menu(Edition::Eu);
        assert_eq!(s.item_limits[RIKIMARU], start);
        assert_eq!(
            (s.flags, s.stage, s.layout),
            (Flags::empty(), Stage::Akindo, None)
        );
    }

    /// Japan without enemies or detections on jouka: 400, its best kept until beaten; the best
    /// grade rewards the shared limits — the basic ones to the gosikimai opened, kaengeki with one,
    /// no costume; the leftovers go to them too, Ayame's stay; the next stage keeps the layout.
    #[test]
    fn japan_s_results_reward_the_shared_limits() {
        let jp = Edition::Jp;
        let mut s = Save {
            chara: AYAME,
            stage: Stage::Jouka,
            layout: Some(2),
            ..Save::new(jp)
        };
        let new = s.item_limits[RIKIMARU];
        s.record(jp, &Tally::default(), 600);
        s.record(jp, &tally(0, 1), 700);
        let best = s.bests[Stage::Jouka.index(jp)];
        assert_eq!((best.score, best.detections, best.time), (400, 0, 600));
        let mut player = [0; item::KINDS];
        player[ItemKind::Kawarimi] = 1;
        s.last.tally = Tally::default();
        s.after_results(jp, &player, &mut Rand::default());
        let limits = s.item_limits[RIKIMARU];
        let kinds = [
            ItemKind::Shuriken,
            ItemKind::Nemurigusuri,
            ItemKind::Gosikimai,
            ItemKind::Kawarimi,
            ItemKind::Hensin,
            ItemKind::Kaengeki,
            ItemKind::Costume,
        ];
        assert_eq!(
            kinds.map(|k| limits[k]),
            [
                new[ItemKind::Shuriken] + 2,
                2,
                new[ItemKind::Gosikimai] + 2,
                1,
                LOCKED,
                1,
                LOCKED
            ]
        );
        assert_eq!(s.item_limits[AYAME], new);
        assert_eq!(s.items_backup, limits);
        assert_eq!(s.stages_cleared, [0, Stage::Jouka.info(jp).no]);
        s.after_pick(jp, Next::Next);
        assert_eq!((s.stage, s.layout), (Stage::Cave, Some(2)));
    }

    /// Japan's yamijou at the best grade: its best written, manebue opened; ENDING's results reward
    /// the shared limits once more but leave the backup as yamijou's end left it; the stage and the
    /// layout stay. EU's reward nothing.
    #[test]
    fn japan_s_ending_rewards_once_more() {
        let jp = Edition::Jp;
        let mut s = Save {
            stage: Stage::Yamijou,
            layout: Some(1),
            ..Save::new(jp)
        };
        s.after_last_stage(
            jp,
            &Tally::default(),
            600,
            &[0; item::KINDS],
            &mut Rand::default(),
        );
        assert_eq!(s.bests[Stage::Yamijou.index(jp)].score, 400);
        let limits = s.item_limits[RIKIMARU];
        assert_eq!((limits[ItemKind::Manebue], s.items_backup), (1, limits));
        s.after_ending(jp, &mut Rand::default());
        let after = s.item_limits[RIKIMARU];
        let kinds = [ItemKind::Shuriken, ItemKind::Manebue, ItemKind::Costume];
        assert_eq!(
            kinds.map(|k| after[k]),
            [limits[ItemKind::Shuriken] + 2, 3, LOCKED]
        );
        assert_eq!(
            (s.items_backup, s.stage, s.layout),
            (limits, Stage::Yamijou, Some(1))
        );
        let mut eu = save(Stage::Yamijou, 0);
        let before = eu.clone();
        eu.after_ending(Edition::Eu, &mut Rand::default());
        assert_eq!(eu, before);
    }
}
