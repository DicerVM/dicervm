//! Reading a single file out of an image's layer tarballs, newest layer
//! first, honouring OCI whiteouts, opaque directories, symlinks and hard
//! links. This avoids having to mount the image to get a file such as the
//! kernel out of it.

use std::io::{self, BufRead, BufReader, Read, Write};

use anyhow::{Context, Result, bail};
use tar::EntryType;

const WHITEOUT_PREFIX: &str = ".wh.";
const OPAQUE_WHITEOUT: &str = ".wh..wh..opq";
/// Bound on symlink / hard link hops, as Linux's MAXSYMLINKS.
const MAX_LINK_HOPS: usize = 40;

/// Normalises a path inside an image to its relative form without leading
/// `/` or `./`, resolving `.` and `..` lexically (`..` at the root stays at
/// the root). The image root is the empty string.
pub fn normalize_path(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for comp in path.split('/') {
        match comp {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            c => parts.push(c),
        }
    }
    parts.join("/")
}

/// Splits a normalised path into its parent directory and base name.
fn split(path: &str) -> (&str, &str) {
    match path.rfind('/') {
        Some(i) => (&path[..i], &path[i + 1..]),
        None => ("", path),
    }
}

fn join(dir: &str, rest: &str) -> String {
    match (dir.is_empty(), rest.is_empty()) {
        (true, _) => rest.to_owned(),
        (_, true) => dir.to_owned(),
        _ => format!("{dir}/{rest}"),
    }
}

/// Whether `ancestor` is a strict ancestor directory of `path` (the root is
/// an ancestor of every non-root path).
fn is_ancestor(ancestor: &str, path: &str) -> bool {
    if ancestor.is_empty() {
        return !path.is_empty();
    }
    path.len() > ancestor.len()
        && path.starts_with(ancestor)
        && path.as_bytes()[ancestor.len()] == b'/'
}

/// Resolves the target of a symlink at `link_path` (normalised) pointing to
/// `link_target`, as the kernel would inside a chroot of the image.
pub fn resolve_symlink(link_path: &str, link_target: &str) -> String {
    if link_target.starts_with('/') {
        normalize_path(link_target)
    } else {
        let (dir, _) = split(link_path);
        normalize_path(&join(dir, link_target))
    }
}

/// What a single layer says about the path being looked for.
#[derive(Debug, PartialEq, Eq)]
pub enum LayerOutcome {
    /// The file is in this layer and was copied to the output. Carries its
    /// permission bits.
    Found { mode: u32 },
    /// The path (or one of its parent directories) is a link here: look up
    /// `path` instead, from the newest layer (`from_top`) or from this layer
    /// downwards (hard links refer to the same or a lower layer).
    Redirect { path: String, from_top: bool },
    /// The path is deleted, hidden by an opaque directory, or shadowed by a
    /// non-directory parent in this layer. Lower layers must not be read.
    Hidden,
    /// This layer does not mention the path: look in the next lower layer.
    Absent,
}

/// Wraps a layer blob in the right decompressor by sniffing its magic bytes
/// (gzip, zstd or plain tar), whatever media type the registry gave it.
pub fn decompress<'a, R: Read + 'a>(reader: R) -> io::Result<Box<dyn Read + 'a>> {
    let mut reader = BufReader::with_capacity(64 * 1024, reader);
    let magic = reader.fill_buf()?;
    if magic.starts_with(&[0x1f, 0x8b]) {
        Ok(Box::new(flate2::read::MultiGzDecoder::new(reader)))
    } else if magic.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]) {
        Ok(Box::new(zstd::stream::read::Decoder::with_buffer(reader)?))
    } else {
        Ok(Box::new(reader))
    }
}

/// Scans one (possibly compressed) layer tarball for `target` (a normalised,
/// non-empty path). When the file is found its contents are written to
/// `out`.
pub fn scan_layer<R: Read>(layer: R, target: &str, out: &mut dyn Write) -> Result<LayerOutcome> {
    let mut archive = tar::Archive::new(decompress(layer).context("reading layer")?);
    let mut hidden = false;

    for entry in archive.entries().context("reading layer tar")? {
        let mut entry = entry.context("reading layer tar entry")?;
        let raw_path = entry.path_bytes();
        let path = normalize_path(&String::from_utf8_lossy(&raw_path));
        drop(raw_path);
        if path.is_empty() {
            continue;
        }
        let (dir, base) = split(&path);

        if let Some(name) = base.strip_prefix(WHITEOUT_PREFIX) {
            // Whiteouts only apply to lower layers, so they are recorded and
            // acted on after this layer had a chance to provide the file.
            if base == OPAQUE_WHITEOUT {
                if is_ancestor(dir, target) {
                    hidden = true;
                }
            } else {
                let deleted = join(dir, name);
                if deleted == target || is_ancestor(&deleted, target) {
                    hidden = true;
                }
            }
            continue;
        }

        let kind = entry.header().entry_type();
        if path == target {
            match kind {
                EntryType::Regular | EntryType::Continuous | EntryType::GNUSparse => {
                    let mode = entry.header().mode().unwrap_or(0o644) & 0o7777;
                    io::copy(&mut entry, out).with_context(|| format!("copying /{target}"))?;
                    return Ok(LayerOutcome::Found { mode });
                }
                EntryType::Symlink => {
                    let link = link_name(&entry)?;
                    return Ok(LayerOutcome::Redirect {
                        path: resolve_symlink(&path, &link),
                        from_top: true,
                    });
                }
                EntryType::Link => {
                    let link = link_name(&entry)?;
                    return Ok(LayerOutcome::Redirect {
                        path: normalize_path(&link),
                        from_top: false,
                    });
                }
                EntryType::Directory => bail!("/{target} is a directory"),
                other => bail!("/{target} is not a regular file ({other:?})"),
            }
        }

        if is_ancestor(&path, target) {
            match kind {
                EntryType::Directory => {}
                EntryType::Symlink => {
                    let link = link_name(&entry)?;
                    let rest = &target[path.len() + 1..];
                    return Ok(LayerOutcome::Redirect {
                        path: normalize_path(&join(&resolve_symlink(&path, &link), rest)),
                        from_top: true,
                    });
                }
                // A file where a parent directory should be: the path cannot
                // exist in the merged filesystem.
                _ => return Ok(LayerOutcome::Hidden),
            }
        }
    }

    Ok(if hidden {
        LayerOutcome::Hidden
    } else {
        LayerOutcome::Absent
    })
}

fn link_name<R: Read>(entry: &tar::Entry<'_, R>) -> Result<String> {
    let link = entry
        .link_name_bytes()
        .context("link entry without a link name")?;
    Ok(String::from_utf8_lossy(&link).into_owned())
}

/// Error returned when the file is not in the image.
#[derive(Debug, thiserror::Error)]
#[error("{0} not found in image")]
pub struct NotFound(pub String);

/// Looks for `path` in a stack of `layer_count` layers, where `open(0)` opens
/// the **newest** layer and `open(layer_count - 1)` the base layer, and
/// writes the file's contents to `out`. Returns the file's permission bits.
///
/// `out` may receive partial data when an error is returned.
pub fn find_in_layers<F, R>(
    layer_count: usize,
    mut open: F,
    path: &str,
    out: &mut dyn Write,
) -> Result<u32>
where
    F: FnMut(usize) -> Result<R>,
    R: Read,
{
    let mut target = normalize_path(path);
    let mut layer = 0;
    let mut hops = 0;
    loop {
        if target.is_empty() {
            bail!("{path} resolves to the image root, which is a directory");
        }
        if layer >= layer_count {
            return Err(NotFound(format!("/{target}")).into());
        }
        let reader = open(layer).with_context(|| format!("opening layer {layer}"))?;
        match scan_layer(reader, &target, out).with_context(|| format!("scanning layer {layer}"))? {
            LayerOutcome::Found { mode } => return Ok(mode),
            LayerOutcome::Redirect {
                path: next,
                from_top,
            } => {
                hops += 1;
                if hops > MAX_LINK_HOPS {
                    bail!("too many levels of links resolving {path}");
                }
                target = next;
                if from_top {
                    layer = 0;
                }
            }
            LayerOutcome::Hidden => return Err(NotFound(format!("/{target}")).into()),
            LayerOutcome::Absent => layer += 1,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    enum E<'a> {
        Dir(&'a str),
        File(&'a str, &'a [u8]),
        Sym(&'a str, &'a str),
        Hard(&'a str, &'a str),
    }

    fn layer(entries: &[E<'_>]) -> Vec<u8> {
        let mut b = tar::Builder::new(Vec::new());
        for e in entries {
            let mut h = tar::Header::new_gnu();
            match e {
                E::Dir(p) => {
                    h.set_entry_type(EntryType::Directory);
                    h.set_mode(0o755);
                    h.set_size(0);
                    b.append_data(&mut h, p, io::empty()).unwrap();
                }
                E::File(p, data) => {
                    h.set_entry_type(EntryType::Regular);
                    h.set_mode(0o640);
                    h.set_size(data.len() as u64);
                    b.append_data(&mut h, p, *data).unwrap();
                }
                E::Sym(p, t) => {
                    h.set_entry_type(EntryType::Symlink);
                    h.set_size(0);
                    b.append_link(&mut h, p, t).unwrap();
                }
                E::Hard(p, t) => {
                    h.set_entry_type(EntryType::Link);
                    h.set_size(0);
                    b.append_link(&mut h, p, t).unwrap();
                }
            }
        }
        b.into_inner().unwrap()
    }

    fn gzip(data: Vec<u8>) -> Vec<u8> {
        let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        e.write_all(&data).unwrap();
        e.finish().unwrap()
    }

    fn zst(data: Vec<u8>) -> Vec<u8> {
        zstd::encode_all(&data[..], 1).unwrap()
    }

    /// `layers` is given base layer first, as in a manifest.
    fn find(layers: &[Vec<u8>], path: &str) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        let n = layers.len();
        find_in_layers(n, |i| Ok(&layers[n - 1 - i][..]), path, &mut out)?;
        Ok(out)
    }

    fn not_found(r: Result<Vec<u8>>) -> bool {
        matches!(r, Err(e) if e.downcast_ref::<NotFound>().is_some())
    }

    #[test]
    fn paths() {
        assert_eq!(normalize_path("/boot/vmlinux"), "boot/vmlinux");
        assert_eq!(normalize_path("./boot//./vmlinux/"), "boot/vmlinux");
        assert_eq!(normalize_path("../../a/../b"), "b");
        assert_eq!(normalize_path("/"), "");
        assert_eq!(
            resolve_symlink("boot/vmlinux", "vmlinux-6.1"),
            "boot/vmlinux-6.1"
        );
        assert_eq!(
            resolve_symlink("etc/os-release", "../usr/lib/os-release"),
            "usr/lib/os-release"
        );
        assert_eq!(resolve_symlink("lib", "/usr/lib"), "usr/lib");
        assert_eq!(resolve_symlink("a/b", "../../../../x"), "x");
        assert!(is_ancestor("", "a"));
        assert!(is_ancestor("a", "a/b"));
        assert!(!is_ancestor("a", "ab/c"));
        assert!(!is_ancestor("a/b", "a/b"));
    }

    #[test]
    fn finds_in_base_layer_with_any_compression() {
        let tar = layer(&[E::Dir("boot/"), E::File("boot/vmlinux", b"kernel")]);
        for blob in [tar.clone(), gzip(tar.clone()), zst(tar.clone())] {
            assert_eq!(find(&[blob], "/boot/vmlinux").unwrap(), b"kernel");
        }
    }

    #[test]
    fn dot_slash_entries_and_mode() {
        let l = layer(&[E::File("./boot/vmlinux", b"k")]);
        let mut out = Vec::new();
        let mode = find_in_layers(1, |_| Ok(&l[..]), "boot/vmlinux", &mut out).unwrap();
        assert_eq!(mode, 0o640);
        assert_eq!(out, b"k");
    }

    #[test]
    fn newer_layer_wins() {
        let base = layer(&[E::File("boot/vmlinux", b"old")]);
        let top = layer(&[E::File("boot/vmlinux", b"new")]);
        assert_eq!(find(&[base, top], "/boot/vmlinux").unwrap(), b"new");
    }

    #[test]
    fn falls_through_unrelated_layers() {
        let base = layer(&[E::File("boot/vmlinux", b"k")]);
        let top = layer(&[E::File("etc/hosts", b"h"), E::File("boot/other", b"o")]);
        assert_eq!(find(&[base, top], "/boot/vmlinux").unwrap(), b"k");
    }

    #[test]
    fn whiteout_deletes() {
        let base = layer(&[E::File("boot/vmlinux", b"k")]);
        let top = layer(&[E::File("boot/.wh.vmlinux", b"")]);
        assert!(not_found(find(&[base, top], "/boot/vmlinux")));
    }

    #[test]
    fn whiteout_of_parent_dir_deletes() {
        let base = layer(&[E::File("boot/vmlinux", b"k")]);
        let top = layer(&[E::File(".wh.boot", b"")]);
        assert!(not_found(find(&[base, top], "/boot/vmlinux")));
    }

    #[test]
    fn whiteout_then_recreate_in_newer_layer() {
        let base = layer(&[E::File("boot/vmlinux", b"old")]);
        let mid = layer(&[E::File("boot/.wh.vmlinux", b"")]);
        let top = layer(&[E::File("boot/vmlinux", b"new")]);
        assert_eq!(find(&[base, mid, top], "/boot/vmlinux").unwrap(), b"new");
    }

    #[test]
    fn whiteout_in_same_layer_as_file_keeps_file() {
        let base = layer(&[E::File("boot/vmlinux", b"old")]);
        let top = layer(&[
            E::File("boot/.wh.vmlinux", b""),
            E::File("boot/vmlinux", b"new"),
        ]);
        assert_eq!(find(&[base, top], "/boot/vmlinux").unwrap(), b"new");
    }

    #[test]
    fn opaque_dir_hides_lower_layers() {
        let base = layer(&[E::File("boot/vmlinux", b"k")]);
        let top = layer(&[
            E::Dir("boot/"),
            E::File("boot/.wh..wh..opq", b""),
            E::File("boot/x", b"x"),
        ]);
        assert!(not_found(find(&[base.clone(), top], "/boot/vmlinux")));
        // An opaque marker in an unrelated directory does not hide it.
        let other = layer(&[E::File("etc/.wh..wh..opq", b"")]);
        assert_eq!(find(&[base, other], "/boot/vmlinux").unwrap(), b"k");
    }

    #[test]
    fn opaque_dir_keeps_files_from_its_own_layer() {
        let base = layer(&[E::File("boot/vmlinux", b"old")]);
        let top = layer(&[
            E::File("boot/.wh..wh..opq", b""),
            E::File("boot/vmlinux", b"new"),
        ]);
        assert_eq!(find(&[base, top], "/boot/vmlinux").unwrap(), b"new");
    }

    #[test]
    fn symlink_to_file_in_lower_layer() {
        let base = layer(&[E::File("boot/vmlinux-6.1", b"k61")]);
        let top = layer(&[E::Sym("boot/vmlinux", "vmlinux-6.1")]);
        assert_eq!(find(&[base, top], "/boot/vmlinux").unwrap(), b"k61");
    }

    #[test]
    fn symlink_resolves_from_top_layer() {
        // The link target is overridden in a layer newer than the link.
        let base = layer(&[E::Sym("boot/vmlinux", "/boot/real")]);
        let top = layer(&[E::File("boot/real", b"top")]);
        assert_eq!(find(&[base, top], "/boot/vmlinux").unwrap(), b"top");
    }

    #[test]
    fn symlinked_parent_directory() {
        // Merged-/usr layout: /lib -> usr/lib.
        let base = layer(&[
            E::Sym("lib", "usr/lib"),
            E::File("usr/lib/modules/m", b"mod"),
        ]);
        assert_eq!(find(&[base], "/lib/modules/m").unwrap(), b"mod");
    }

    #[test]
    fn absolute_and_dotdot_symlinks() {
        let base = layer(&[
            E::File("usr/lib/os-release", b"ID=x"),
            E::Sym("etc/os-release", "../usr/lib/os-release"),
            E::Sym("abs", "/etc/os-release"),
        ]);
        assert_eq!(
            find(std::slice::from_ref(&base), "/etc/os-release").unwrap(),
            b"ID=x"
        );
        assert_eq!(find(&[base], "/abs").unwrap(), b"ID=x");
    }

    #[test]
    fn hard_link() {
        let base = layer(&[
            E::File("boot/vmlinux-6.1", b"k"),
            E::Hard("boot/vmlinux", "boot/vmlinux-6.1"),
        ]);
        assert_eq!(find(&[base], "/boot/vmlinux").unwrap(), b"k");
    }

    #[test]
    fn symlink_loop_errors() {
        let base = layer(&[E::Sym("a", "b"), E::Sym("b", "a")]);
        let err = find(&[base], "/a").unwrap_err();
        assert!(format!("{err:#}").contains("too many levels"), "{err:#}");
    }

    #[test]
    fn file_as_parent_hides() {
        let base = layer(&[E::File("boot/vmlinux", b"k")]);
        let top = layer(&[E::File("boot", b"not a dir")]);
        assert!(not_found(find(&[base, top], "/boot/vmlinux")));
    }

    #[test]
    fn directory_and_missing() {
        let base = layer(&[E::Dir("boot/")]);
        assert!(
            format!(
                "{:#}",
                find(std::slice::from_ref(&base), "/boot").unwrap_err()
            )
            .contains("directory")
        );
        assert!(not_found(find(std::slice::from_ref(&base), "/nope")));
        assert!(find(&[base], "/").is_err());
    }
}
