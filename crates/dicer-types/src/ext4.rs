//! Reading an ext4 superblock, shared by the daemon (growing root disks) and
//! the guest agent (growing the mounted root filesystem).

use std::io::{self, Read, Seek, SeekFrom};

/// Byte offset of the superblock on the device.
pub const SUPERBLOCK_OFFSET: u64 = 1024;
/// Bytes of the superblock [`parse_superblock`] needs.
pub const SUPERBLOCK_LEN: usize = 1024;
/// `s_magic` (also `statfs(2)`'s `f_type` for ext2/3/4).
pub const MAGIC: u16 = 0xEF53;

const INCOMPAT_64BIT: u32 = 0x80;

/// Size of an ext2/3/4 filesystem, from its superblock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Geometry {
    pub blocks: u64,
    pub block_size: u64,
}

impl Geometry {
    pub fn bytes(&self) -> u64 {
        self.blocks * self.block_size
    }
}

fn u16_at(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}

fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

/// Parses the superblock (the [`SUPERBLOCK_LEN`] bytes at
/// [`SUPERBLOCK_OFFSET`]). `None` when it is not ext2/3/4.
pub fn parse_superblock(sb: &[u8]) -> Option<Geometry> {
    if sb.len() < SUPERBLOCK_LEN || u16_at(sb, 0x38) != MAGIC {
        return None;
    }
    let log = u32_at(sb, 0x18);
    if log > 6 {
        return None;
    }
    let mut blocks = u64::from(u32_at(sb, 0x04));
    if u32_at(sb, 0x60) & INCOMPAT_64BIT != 0 {
        blocks |= u64::from(u32_at(sb, 0x150)) << 32;
    }
    Some(Geometry {
        blocks,
        block_size: 1024 << log,
    })
}

/// Reads the ext2/3/4 geometry of a device or image file. `Ok(None)` when it
/// holds some other filesystem.
pub fn read_geometry<R: Read + Seek>(dev: &mut R) -> io::Result<Option<Geometry>> {
    let mut sb = [0u8; SUPERBLOCK_LEN];
    dev.seek(SeekFrom::Start(SUPERBLOCK_OFFSET))?;
    match dev.read_exact(&mut sb) {
        Ok(()) => Ok(parse_superblock(&sb)),
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => Ok(None),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sb(blocks_lo: u32, log: u32, incompat: u32, blocks_hi: u32) -> Vec<u8> {
        let mut b = vec![0u8; SUPERBLOCK_LEN];
        b[0x04..0x08].copy_from_slice(&blocks_lo.to_le_bytes());
        b[0x18..0x1c].copy_from_slice(&log.to_le_bytes());
        b[0x38..0x3a].copy_from_slice(&MAGIC.to_le_bytes());
        b[0x60..0x64].copy_from_slice(&incompat.to_le_bytes());
        b[0x150..0x154].copy_from_slice(&blocks_hi.to_le_bytes());
        b
    }

    #[test]
    fn geometry() {
        let g = parse_superblock(&sb(2_621_440, 2, 0, 7)).unwrap();
        assert_eq!(g.block_size, 4096);
        assert_eq!(g.bytes(), 10 << 30);
        let g = parse_superblock(&sb(0, 2, INCOMPAT_64BIT, 1)).unwrap();
        assert_eq!(g.blocks, 1 << 32);
        assert!(parse_superblock(&[0u8; SUPERBLOCK_LEN]).is_none());
        assert!(parse_superblock(&sb(1, 2, 0, 0)[..100]).is_none());
    }

    #[test]
    fn read_from_image() {
        let mut img = vec![0u8; 1024];
        img.extend(sb(256, 0, 0, 0));
        let g = read_geometry(&mut io::Cursor::new(img)).unwrap().unwrap();
        assert_eq!(g.bytes(), 256 << 10);
        assert_eq!(
            read_geometry(&mut io::Cursor::new(vec![0u8; 10])).unwrap(),
            None
        );
    }
}
