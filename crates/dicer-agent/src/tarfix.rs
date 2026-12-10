//! Normalises tar streams written by Go's `archive/tar` with a non-zero size on
//! directory entries (the SlicerVM Go SDK sets `Size: info.Size()` for
//! directories). Go readers ignore that size for directories; the `tar` crate
//! honours it and loses alignment. This reader zeroes the size of directory
//! headers (and fixes their checksum) as the stream passes through.

use std::io::{self, Read};

const BLOCK: usize = 512;

pub struct DirSizeFix<R> {
    inner: R,
    block: [u8; BLOCK],
    pos: usize,
    len: usize,
    /// Data blocks still to pass through untouched before the next header.
    data_blocks: u64,
}

impl<R: Read> DirSizeFix<R> {
    pub fn new(inner: R) -> Self {
        Self {
            inner,
            block: [0; BLOCK],
            pos: 0,
            len: 0,
            data_blocks: 0,
        }
    }

    fn fill(&mut self) -> io::Result<bool> {
        let mut n = 0;
        while n < BLOCK {
            match self.inner.read(&mut self.block[n..])? {
                0 => break,
                k => n += k,
            }
        }
        self.pos = 0;
        self.len = n;
        if n < BLOCK {
            return Ok(n > 0);
        }
        if self.data_blocks > 0 {
            self.data_blocks -= 1;
        } else if self.block.iter().any(|&b| b != 0) {
            self.fix_header();
        }
        Ok(true)
    }

    fn fix_header(&mut self) {
        let size = parse_size(&self.block[124..136]);
        let typeflag = self.block[156];
        if typeflag == b'5' && size > 0 {
            self.block[124..136].copy_from_slice(b"00000000000\0");
            let sum: u32 = self
                .block
                .iter()
                .enumerate()
                .map(|(i, &b)| {
                    if (148..156).contains(&i) {
                        32
                    } else {
                        b as u32
                    }
                })
                .sum();
            let field = format!("{sum:06o}\0 ");
            self.block[148..156].copy_from_slice(field.as_bytes());
            return;
        }
        // Types without a data section.
        let has_data = !matches!(typeflag, b'1' | b'2' | b'3' | b'4' | b'5' | b'6');
        if has_data {
            self.data_blocks = size.div_ceil(BLOCK as u64);
        }
    }
}

/// Octal (or GNU base-256) size field.
fn parse_size(f: &[u8]) -> u64 {
    if f[0] & 0x80 != 0 {
        return f[1..].iter().fold(0u64, |acc, &b| (acc << 8) | b as u64);
    }
    let s: String = f
        .iter()
        .take_while(|&&b| b != 0 && b != b' ')
        .map(|&b| b as char)
        .collect();
    u64::from_str_radix(s.trim(), 8).unwrap_or(0)
}

impl<R: Read> Read for DirSizeFix<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.pos == self.len && !self.fill()? {
            return Ok(0);
        }
        let n = buf.len().min(self.len - self.pos);
        buf[..n].copy_from_slice(&self.block[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A ustar header like Go writes for a directory with Size set.
    fn header(name: &str, typeflag: u8, size: u64) -> [u8; BLOCK] {
        let mut h = tar::Header::new_ustar();
        h.set_path(name).unwrap();
        h.set_entry_type(tar::EntryType::new(typeflag));
        h.set_size(size);
        h.set_mode(0o755);
        h.set_cksum();
        *h.as_bytes()
    }

    #[test]
    fn directory_with_size_is_readable() {
        let mut raw = Vec::new();
        raw.extend_from_slice(&header("a.txt", b'0', 1));
        let mut data = [0u8; BLOCK];
        data[0] = b'A';
        raw.extend_from_slice(&data);
        raw.extend_from_slice(&header("sub", b'5', 60)); // Go: Size = 60, no data
        raw.extend_from_slice(&header("sub/b.txt", b'0', 1));
        data[0] = b'B';
        raw.extend_from_slice(&data);
        raw.extend_from_slice(&[0u8; BLOCK * 2]);

        let mut names = Vec::new();
        let mut ar = tar::Archive::new(DirSizeFix::new(&raw[..]));
        for e in ar.entries().unwrap() {
            let e = e.unwrap();
            names.push(e.path().unwrap().to_string_lossy().into_owned());
        }
        assert_eq!(names, ["a.txt", "sub", "sub/b.txt"]);
    }
}
