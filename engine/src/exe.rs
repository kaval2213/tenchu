//! PS-X EXE images: the game's tables are read from their data by RAM address.

use std::io;
use std::path::Path;

use crate::tim::{le16, le32};
use crate::vol::{context, invalid};

pub mod addrs;
pub use addrs::Addrs;

use crate::edition::Edition;

const HEADER: usize = 0x800;

pub struct Exe {
    /// `t_addr`: where the text (code and data) is loaded.
    base: u32,
    text: Vec<u8>,
    edition: Edition,
}

impl Exe {
    pub fn parse(mut data: Vec<u8>, edition: Edition) -> io::Result<Self> {
        if !data.starts_with(b"PS-X EXE") {
            return Err(invalid("not a PS-X EXE"));
        }
        let base = crate::tim::le32(&data, 0x18)?;
        let size = crate::tim::le32(&data, 0x1c)? as usize;
        if data.len() < HEADER + size {
            return Err(invalid("truncated PS-X EXE"));
        }
        data.truncate(HEADER + size);
        data.drain(..HEADER);
        Ok(Self {
            base,
            text: data,
            edition,
        })
    }

    /// The file at `path`; an error names it.
    pub fn read(path: &Path, edition: Edition) -> io::Result<Self> {
        std::fs::read(path)
            .and_then(|data| Self::parse(data, edition))
            .map_err(|e| context(path, e))
    }

    pub fn edition(&self) -> Edition {
        self.edition
    }

    /// Where its edition keeps the tables.
    pub fn addrs(&self) -> &'static Addrs {
        self.edition.addrs()
    }

    /// `n` bytes at the RAM address `addr`.
    pub fn bytes(&self, addr: u32, n: usize) -> io::Result<&[u8]> {
        addr.checked_sub(self.base)
            .and_then(|at| self.text.get(at as usize..at as usize + n))
            .ok_or_else(|| invalid(format!("address {addr:#010x} outside the EXE")))
    }

    pub fn u16(&self, addr: u32) -> io::Result<u16> {
        le16(self.bytes(addr, 2)?, 0)
    }

    pub fn i16(&self, addr: u32) -> io::Result<i16> {
        Ok(self.u16(addr)? as i16)
    }

    /// `N` consecutive `i16` from `addr`.
    pub fn i16s<const N: usize>(&self, addr: u32) -> io::Result<[i16; N]> {
        let b = self.bytes(addr, 2 * N)?;
        Ok(std::array::from_fn(|i| {
            i16::from_le_bytes([b[2 * i], b[2 * i + 1]])
        }))
    }

    /// The rows of a table at `at`, `stride` bytes apart, up to its end: the first one `row` gives
    /// `None` for.
    pub fn rows<T>(
        &self,
        at: u32,
        stride: u32,
        mut row: impl FnMut(u32) -> io::Result<Option<T>>,
    ) -> io::Result<Vec<T>> {
        let mut rows = Vec::new();
        for at in (at..).step_by(stride as usize) {
            match row(at)? {
                Some(r) => rows.push(r),
                None => return Ok(rows),
            }
        }
        unreachable!("bytes fails past the EXE")
    }

    pub fn u32(&self, addr: u32) -> io::Result<u32> {
        le32(self.bytes(addr, 4)?, 0)
    }

    /// The NUL-terminated ASCII string at `addr`.
    pub fn str(&self, addr: u32) -> io::Result<String> {
        String::from_utf8(self.cstr(addr)?)
            .map_err(|_| invalid(format!("string at {addr:#010x} is not ASCII")))
    }

    /// The bytes of the NUL-terminated string at `addr`.
    pub fn cstr(&self, addr: u32) -> io::Result<Vec<u8>> {
        let mut text = Vec::new();
        for at in addr.. {
            match self.bytes(at, 1)?[0] {
                0 => break,
                c => text.push(c),
            }
        }
        Ok(text)
    }
}

/// The address of the table `name` an edition may lack ([`Addrs`]): an error if it does.
pub fn table(at: Option<u32>, name: &str) -> io::Result<u32> {
    at.ok_or_else(|| invalid(format!("{name}: not in this edition")))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn main_exe() -> Exe {
        crate::data::tests::data()
            .exe(crate::data::Module::Main)
            .unwrap()
    }

    #[test]
    fn reads_by_ram_address() {
        if crate::data::tests::no_data() {
            return;
        }
        let exe = main_exe();
        let (start, main, end) = match exe.edition() {
            Edition::Eu => (0x8001_1000, 0x8001_60b4, 0x8009_7000),
            Edition::Us => (0x8001_1000, 0x8001_58dc, 0x8009_6000),
            Edition::Jp => (0x8001_0100, 0x8001_3c20, 0x8008_c100),
            Edition::Jp1 => (0x8001_0100, 0x8001_3bd0, 0x8008_c100),
        };
        // `main` starts with `addiu sp, sp, -N`.
        assert_eq!(exe.u16(main + 2).unwrap(), 0x27bd);
        assert!(exe.bytes(start - 1, 1).is_err());
        assert!(exe.bytes(start, 1).is_ok());
        assert!(exe.bytes(end - 1, 2).is_err());
    }
}
