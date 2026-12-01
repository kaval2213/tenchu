//! Raw pad bits, as the screens read them from the pad.

pub const PAD_L2: u16 = 0x1;
pub const PAD_R2: u16 = 0x2;
pub const PAD_L1: u16 = 0x4;
pub const PAD_R1: u16 = 0x8;
pub const PAD_TRIANGLE: u16 = 0x10;
pub const PAD_CIRCLE: u16 = 0x20;
pub const PAD_CROSS: u16 = 0x40;
pub const PAD_SQUARE: u16 = 0x80;
pub const PAD_SELECT: u16 = 0x100;
pub const PAD_START: u16 = 0x800;
pub const PAD_UP: u16 = 0x1000;
pub const PAD_RIGHT: u16 = 0x2000;
pub const PAD_DOWN: u16 = 0x4000;
pub const PAD_LEFT: u16 = 0x8000;
/// Start or any face button.
pub const PAD_OPEN: u16 = PAD_START | 0xf0;

/// The buttons down in `cur` but not in `prev`; `prev` becomes `cur`.
pub fn pressed(cur: u16, prev: &mut u16) -> u16 {
    let pressed = cur & (cur ^ *prev);
    *prev = cur;
    pressed
}
