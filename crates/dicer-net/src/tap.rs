//! Persistent TAP devices through the TUN driver's ioctls.
//!
//! Netlink cannot create TUN/TAP devices (the kernel rejects
//! `RTM_NEWLINK` for kind `tun`), so this does what `ip tuntap add` does:
//! open `/dev/net/tun`, `TUNSETIFF`, then make the device persistent and
//! owned by root. Deleting goes through netlink (`RTM_DELLINK` works for
//! persistent TUN devices).

use std::fs::{File, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;

use nix::libc;

use crate::naming::IFNAMSIZ_MAX;

const IFF_TAP: libc::c_short = 0x0002;
const IFF_NO_PI: libc::c_short = 0x1000;
/// Firecracker opens its TAP with `IFF_VNET_HDR`; matching it here keeps the
/// device's features the same when Firecracker attaches.
const IFF_VNET_HDR: libc::c_short = 0x4000;

#[repr(C)]
struct IfReq {
    name: [libc::c_char; libc::IFNAMSIZ],
    flags: libc::c_short,
    // `struct ifreq` is 40 bytes on Linux; the union is 24.
    _pad: [u8; 22],
}

nix::ioctl_write_ptr_bad!(
    tunsetiff,
    nix::request_code_write!(b'T', 202, std::mem::size_of::<libc::c_int>()),
    IfReq
);
nix::ioctl_write_int_bad!(
    tunsetpersist,
    nix::request_code_write!(b'T', 203, std::mem::size_of::<libc::c_int>())
);
nix::ioctl_write_int_bad!(
    tunsetowner,
    nix::request_code_write!(b'T', 204, std::mem::size_of::<libc::c_int>())
);

/// `open("/dev/net/tun")` + `TUNSETIFF` with Firecracker's flags.
fn tunsetiff_like_firecracker(name: &str) -> io::Result<File> {
    if name.is_empty() || name.len() > IFNAMSIZ_MAX || name.contains(['/', ' ', ':']) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("invalid interface name {name:?}"),
        ));
    }
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/net/tun")?;
    let mut req = IfReq {
        name: [0; libc::IFNAMSIZ],
        flags: IFF_TAP | IFF_NO_PI | IFF_VNET_HDR,
        _pad: [0; 22],
    };
    for (dst, src) in req.name.iter_mut().zip(name.bytes()) {
        *dst = src as libc::c_char;
    }
    // SAFETY: `file` is an open /dev/net/tun descriptor and `req` is a valid,
    // NUL-terminated `struct ifreq` that outlives the call.
    unsafe { tunsetiff(file.as_raw_fd(), &req) }.map_err(io::Error::from)?;
    Ok(file)
}

/// Creates (or re-opens) the persistent, single-queue TAP device `name`,
/// owned by uid 0, in the calling thread's network namespace. Idempotent.
pub fn create_persistent_tap(name: &str) -> io::Result<()> {
    let file = tunsetiff_like_firecracker(name)?;
    let fd = file.as_raw_fd();
    // SAFETY: `fd` is a /dev/net/tun descriptor attached to the TAP.
    unsafe {
        tunsetowner(fd, 0).map_err(io::Error::from)?;
        tunsetpersist(fd, 1).map_err(io::Error::from)?;
    }
    Ok(())
}

/// Attaches to the TAP `name` in the calling thread's network namespace the
/// way Firecracker does, to check that a VMM started there would accept it.
/// Fails with EINVAL when `name` is not a TAP with matching flags, e.g. the
/// host-side veth of an isolated VM. Detaches when the file is dropped.
pub fn attach_like_firecracker(name: &str) -> io::Result<File> {
    tunsetiff_like_firecracker(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ifreq_layout_matches_the_kernel() {
        assert_eq!(std::mem::size_of::<IfReq>(), 40);
        assert_eq!(std::mem::offset_of!(IfReq, flags), 16);
    }

    #[test]
    fn rejects_bad_names_before_any_syscall() {
        for bad in ["", "sixteen-chars-xx", "a/b", "a b"] {
            assert_eq!(
                create_persistent_tap(bad).unwrap_err().kind(),
                io::ErrorKind::InvalidInput
            );
        }
    }
}
