//! The pause: Start stops the stage until it is pressed again; a code heals the player meanwhile.

use crate::edition::Edition;
use crate::human::ai::rsin;
use crate::pad::{
    PAD_CIRCLE, PAD_CROSS, PAD_DOWN, PAD_L1, PAD_L2, PAD_LEFT, PAD_R1, PAD_R2, PAD_RIGHT,
    PAD_SELECT, PAD_SQUARE, PAD_START, PAD_TRIANGLE, PAD_UP, pressed,
};
use crate::rand::Rand;
use crate::tim::{Pixels, Tim};

/// The image of the "PAUSE" sign of `edition`.
pub fn image(edition: Edition) -> u16 {
    match edition.japan() {
        true => 51,
        false => 61,
    }
}

/// Japan's healing code: the presses since the pause began, all of them.
pub(crate) const HEAL_JP: [u16; 10] = [
    PAD_UP,
    PAD_UP,
    PAD_DOWN,
    PAD_DOWN,
    PAD_LEFT,
    PAD_RIGHT,
    PAD_LEFT,
    PAD_RIGHT,
    PAD_SQUARE,
    PAD_TRIANGLE,
];
/// Japan's pause keeps this many presses.
const PRESSES_JP: usize = 32;

/// What a code gives (the debug menu's is not ported).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cheat {
    Limit99,
    ItemsAdd,
    ItemsSecret,
    Quit,
    Costume,
    Heal,
}

/// The codes of the pause but `Quit` and of the stage select, with `held` held through: `first` and
/// then the seven of the edition, the newest press first.
pub(crate) const fn code(edition: Edition, held: u16, first: u16) -> [u16; 8] {
    let mut keys = match edition {
        Edition::Us => [
            first,
            PAD_TRIANGLE,
            PAD_SQUARE,
            PAD_SQUARE,
            PAD_DOWN,
            PAD_DOWN,
            PAD_LEFT,
            PAD_LEFT,
        ],
        Edition::Eu | Edition::Jp | Edition::Jp1 => [
            first,
            PAD_UP,
            PAD_RIGHT,
            PAD_RIGHT,
            PAD_TRIANGLE,
            PAD_TRIANGLE,
            PAD_SQUARE,
            PAD_SQUARE,
        ],
    };
    let mut i = 0;
    while i < keys.len() {
        keys[i] |= held;
        i += 1;
    }
    keys
}

/// The pause's codes in the original's order: the buttons held at each press, the newest first, as
/// the history holds them.
const CHEATS: [(Cheat, &[u16]); 6] = [
    (Cheat::Limit99, &code(Edition::Eu, PAD_R2, PAD_DOWN)),
    (Cheat::ItemsAdd, &code(Edition::Eu, PAD_L2, PAD_RIGHT)),
    (Cheat::ItemsSecret, &code(Edition::Eu, PAD_R1, PAD_LEFT)),
    (Cheat::Quit, &[PAD_START | PAD_SELECT]),
    (Cheat::Costume, &code(Edition::Eu, 0, PAD_RIGHT)),
    (Cheat::Heal, &code(Edition::Eu, 0, PAD_LEFT)),
];
const US_CHEATS: [(Cheat, &[u16]); 6] = [
    (Cheat::Limit99, &code(Edition::Us, PAD_L1, PAD_SQUARE)),
    (Cheat::ItemsAdd, &code(Edition::Us, PAD_L2, PAD_CROSS)),
    (Cheat::ItemsSecret, &code(Edition::Us, PAD_R1, PAD_CIRCLE)),
    (Cheat::Quit, &[PAD_START | PAD_SELECT]),
    (Cheat::Costume, &code(Edition::Us, 0, PAD_CIRCLE)),
    (Cheat::Heal, &code(Edition::Us, 0, PAD_SQUARE)),
];

/// What a frame of the pause comes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Frame {
    Paused,
    /// Start pressed and let go, or the healing code: the stage goes on.
    Resume,
    /// The healing code; Japan's pause goes on.
    Heal,
    /// Start and Select held together and nothing else: back to the menu.
    Quit,
}

/// The original waits 16 fields (NTSC: 20) after `SE_PAUSE_ON`: the frame from which the sound is
/// muted, `[PAL, NTSC]` ([`Video::of`](crate::edition::Video::of)).
pub const MUTE_FRAME: [i32; 2] = [8, 10];

#[derive(Debug)]
pub struct Pause {
    /// Frames of the pause, which the sign's shimmer follows.
    pub frame: i32,
    prev: u16,
    /// Start pressed: the pause ends when it is let go.
    leaving: bool,
    /// Whose codes heal and whose sign it is.
    edition: Edition,
    /// Japan's: the presses since the pause began, for its healing code.
    presses: Vec<u16>,
    /// Japan's red of the sign's bottom corners, `rand() % 255` each frame drawn.
    reds: [u8; 2],
}

impl Pause {
    /// From the buttons of the tick that paused; Japan's draws its sign at once, before the tick's
    /// mechanisms.
    pub fn new(held: u16, edition: Edition, rand: &mut Rand) -> Self {
        let mut pause = Self {
            frame: 0,
            prev: held,
            leaving: false,
            edition,
            presses: Vec::new(),
            reds: [0; 2],
        };
        if edition.japan() {
            pause.draw_jp(rand);
        }
        pause
    }

    /// A frame of the pause (a tick) with the buttons `cur`; `history` — the presses for the codes,
    /// `rand` — what Japan's sign takes.
    pub fn frame(&mut self, cur: u16, history: &mut [u16; 12], rand: &mut Rand) -> Frame {
        if self.leaving {
            return match cur & PAD_START {
                0 => Frame::Resume,
                _ => Frame::Paused,
            };
        }
        let pressed = pressed(cur, &mut self.prev);
        if cur == (PAD_START | PAD_SELECT) {
            return Frame::Quit;
        }
        if self.edition.japan() {
            return self.frame_jp(pressed, rand);
        }
        if (pressed != 0) && (cheat(self.edition, cur, history) == Some(Cheat::Heal)) {
            return Frame::Heal;
        }
        if pressed & PAD_START != 0 {
            self.leaving = true;
            return Frame::Paused;
        }
        self.frame += 1;
        Frame::Paused
    }

    /// Japan's: Start goes first, then the press is kept; the healing code is the presses since the
    /// pause began.
    fn frame_jp(&mut self, pressed: u16, rand: &mut Rand) -> Frame {
        if pressed & PAD_START != 0 {
            self.leaving = true;
            return Frame::Paused;
        }
        let mut frame = Frame::Paused;
        if (pressed != 0) && (self.presses.len() < PRESSES_JP) {
            self.presses.push(pressed);
            if self.presses == HEAL_JP {
                frame = Frame::Heal;
            }
        }
        self.draw_jp(rand);
        frame
    }

    fn draw_jp(&mut self, rand: &mut Rand) {
        self.reds = [(); 2].map(|_| (rand.rand() % 255) as u8);
    }

    /// The sign's colours at its corners, top left, top right, bottom left, bottom right; 0x80 is
    /// the image as it is. EU's and USA's grey shimmers by the frame, Japan's is bright above and
    /// flickers red below.
    pub fn colors(&self) -> [[u8; 3]; 4] {
        if self.edition.japan() {
            let [r2, r3] = self.reds;
            return [[255; 3], [255; 3], [r2, 20, 0], [r3, 50, 0]];
        }
        let c = |units: i32| [(rsin(units) * 125 / 4096 + 128) as u8; 3];
        let (above, below) = (c(self.frame * 68 + 512), c(self.frame * 68));
        [above, above, below, below]
    }
}

/// The sign's top left from the middle of the screen (160, 120): EU's and USA's in the middle, as
/// the original places `image` by its VRAM width, Japan's at (246, 20).
pub fn sign_at(image: &Tim, edition: Edition) -> [i32; 2] {
    if edition.japan() {
        return [246 - 160, 20 - 120];
    }
    let bits = match image.pixels {
        Pixels::Indexed { bits, .. } => usize::from(bits),
        Pixels::Direct(_) => 16,
    };
    let pw = (image.width * bits / 16) as i32;
    [-pw * 2, -(image.height as i32) / 2]
}

/// A press of `edition` with `buttons` held: they go to `history`; the code they complete clears
/// it.
pub fn cheat(edition: Edition, buttons: u16, history: &mut [u16; 12]) -> Option<Cheat> {
    complete(cheats(edition), buttons, history)
}

/// The pause's codes of `edition`.
pub(crate) fn cheats(edition: Edition) -> &'static [(Cheat, &'static [u16])] {
    match edition {
        Edition::Us => &US_CHEATS,
        Edition::Eu | Edition::Jp | Edition::Jp1 => &CHEATS,
    }
}

/// A press with `buttons` held goes to `history`; the first of `codes` it completes clears it.
pub(crate) fn complete<T: Copy>(
    codes: &[(T, &[u16])],
    buttons: u16,
    history: &mut [u16; 12],
) -> Option<T> {
    history.rotate_right(1);
    history[0] = buttons;
    let &(code, _) = codes.iter().find(|(_, keys)| history.starts_with(keys))?;
    history.rotate_right(1);
    history[0] = 0;
    Some(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(pause: &mut Pause, buttons: &[u16], history: &mut [u16; 12]) -> Vec<Frame> {
        let rand = &mut Rand::default();
        (buttons.iter())
            .map(|&b| pause.frame(b, history, rand))
            .collect()
    }

    /// Start held from the tick that paused does nothing; a new press ends the pause once it is let
    /// go.
    #[test]
    fn start_pressed_again_and_let_go_resumes() {
        let mut history = [0; 12];
        let mut pause = Pause::new(PAD_START, Edition::Eu, &mut Rand::default());
        let frames = press(
            &mut pause,
            &[PAD_START, 0, PAD_START, PAD_START, 0],
            &mut history,
        );
        use Frame::*;
        assert_eq!(frames, [Paused, Paused, Paused, Paused, Resume]);
        assert_eq!(pause.frame, 2);
    }

    #[test]
    fn the_code_heals_and_start_with_select_quits() {
        let mut history = [0; 12];
        let mut pause = Pause::new(PAD_START, Edition::Eu, &mut Rand::default());
        let code = [
            PAD_SQUARE,
            PAD_SQUARE,
            PAD_TRIANGLE,
            PAD_TRIANGLE,
            PAD_RIGHT,
            PAD_RIGHT,
            PAD_UP,
            PAD_LEFT,
        ];
        let frames: Vec<_> = (code.iter())
            .flat_map(|&b| press(&mut pause, &[b, 0], &mut history))
            .collect();
        assert_eq!(frames.iter().filter(|&&f| f == Frame::Heal).count(), 1);
        assert_eq!(frames[14], Frame::Heal);
        assert_eq!(history[0], 0);
        let mut pause = Pause::new(0, Edition::Eu, &mut Rand::default());
        assert_eq!(
            pause.frame(PAD_START | PAD_SELECT, &mut history, &mut Rand::default()),
            Frame::Quit
        );
    }

    /// USA's codes end in their own seven presses: the EU healing code does nothing there.
    #[test]
    fn usa_heals_by_its_own_code() {
        let eu = [
            PAD_SQUARE,
            PAD_SQUARE,
            PAD_TRIANGLE,
            PAD_TRIANGLE,
            PAD_RIGHT,
            PAD_RIGHT,
            PAD_UP,
            PAD_LEFT,
        ];
        let us = [
            PAD_LEFT,
            PAD_LEFT,
            PAD_DOWN,
            PAD_DOWN,
            PAD_SQUARE,
            PAD_SQUARE,
            PAD_TRIANGLE,
            PAD_SQUARE,
        ];
        let cheats = |presses: &[u16]| {
            let mut history = [0; 12];
            let found = presses
                .iter()
                .filter_map(|&b| cheat(Edition::Us, b, &mut history));
            found.collect::<Vec<_>>()
        };
        assert_eq!(cheats(&us), [Cheat::Heal]);
        assert_eq!(cheats(&eu), []);
    }

    /// `rsin(t · 68) · 125 / 4096 + 128` below, an eighth of a turn on above: from 128 below at
    /// frame 0 to 253 at frame 15, a quarter turn on.
    #[test]
    fn the_sign_shimmers() {
        let mut pause = Pause::new(0, Edition::Eu, &mut Rand::default());
        let grey = |[above, _, below, _]: [[u8; 3]; 4]| [above[0], below[0]];
        assert_eq!(grey(pause.colors()), [216, 128]);
        pause.frame = 15;
        assert_eq!(grey(pause.colors()), [216, 253]);
    }

    /// Japan's code is the pause's own presses from its start and heals without ending it; a press
    /// before it spoils it. The EU code does nothing there. Each frame drawn, the sign's bottom
    /// takes two `rand`s.
    #[test]
    fn japan_heals_by_the_presses_since_the_pause_began_and_stays() {
        let mut rand = Rand::default();
        let mut history = [0; 12];
        let mut pause = Pause::new(PAD_START, Edition::Jp, &mut rand);
        let mut expected = Rand::default();
        let reds = |r: &mut Rand| [(); 2].map(|_| (r.rand() % 255) as u8);
        let [r2, r3] = reds(&mut expected);
        assert_eq!(pause.colors()[2..], [[r2, 20, 0], [r3, 50, 0]]);
        let mut frames = Vec::new();
        for &b in [0].iter().chain(&HEAL_JP) {
            frames.push(pause.frame(b, &mut history, &mut rand));
            frames.push(pause.frame(0, &mut history, &mut rand));
        }
        assert_eq!(frames.iter().filter(|&&f| f == Frame::Heal).count(), 1);
        assert_eq!(frames[frames.len() - 2], Frame::Heal);
        for _ in &frames {
            reds(&mut expected);
        }
        assert_eq!(rand.seed, expected.seed);
        assert_eq!(
            pause.frame(PAD_START, &mut history, &mut rand),
            Frame::Paused
        );
        assert_eq!(pause.frame(0, &mut history, &mut rand), Frame::Resume);

        let mut pause = Pause::new(0, Edition::Jp, &mut rand);
        let presses = [PAD_CROSS].iter().chain(&HEAL_JP);
        let spoilt = presses
            .flat_map(|&b| [b, 0])
            .map(|b| pause.frame(b, &mut history, &mut rand));
        assert!(spoilt.into_iter().all(|f| f == Frame::Paused));
    }
}
