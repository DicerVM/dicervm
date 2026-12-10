//! Finding the destination hostname in the first bytes a client sends: the
//! SNI of a TLS ClientHello, or the `Host` header of an HTTP/1 request.

use super::config::valid_host;

/// The outcome of looking at a connection's first bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sniff {
    /// The client names this host.
    Host(String),
    /// The bytes so far are a prefix of something that may name a host.
    NeedMore,
    /// No hostname will be found (another protocol, or no SNI / `Host`).
    NoHost,
}

/// Give up looking once this much has been read.
pub const MAX_SNIFF: usize = 16 * 1024;

pub fn sniff(buf: &[u8]) -> Sniff {
    if buf.is_empty() {
        return Sniff::NeedMore;
    }
    if buf[0] == 0x16 {
        return tls_sni(buf);
    }
    if looks_like_http(buf) {
        return http_host(buf);
    }
    Sniff::NoHost
}

fn clean(host: &str) -> Sniff {
    let h = host.trim().trim_end_matches('.').to_ascii_lowercase();
    if valid_host(&h) {
        Sniff::Host(h)
    } else {
        Sniff::NoHost
    }
}

/// A big-endian cursor that reports running out of input.
struct Cur<'a> {
    b: &'a [u8],
}

impl<'a> Cur<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        if self.b.len() < n {
            return None;
        }
        let (a, rest) = self.b.split_at(n);
        self.b = rest;
        Some(a)
    }
    fn u8(&mut self) -> Option<usize> {
        self.take(1).map(|b| b[0] as usize)
    }
    fn u16(&mut self) -> Option<usize> {
        self.take(2)
            .map(|b| u16::from_be_bytes([b[0], b[1]]) as usize)
    }
    fn u24(&mut self) -> Option<usize> {
        self.take(3)
            .map(|b| ((b[0] as usize) << 16) | ((b[1] as usize) << 8) | b[2] as usize)
    }
}

/// The server_name of a ClientHello in the first TLS record.
pub fn tls_sni(buf: &[u8]) -> Sniff {
    let mut rec = Cur { b: buf };
    let Some(header) = rec.take(5) else {
        return Sniff::NeedMore;
    };
    if header[0] != 0x16 || header[1] != 3 {
        return Sniff::NoHost;
    }
    let len = u16::from_be_bytes([header[3], header[4]]) as usize;
    let Some(body) = rec.take(len) else {
        return Sniff::NeedMore;
    };
    let mut c = Cur { b: body };
    let parse = |c: &mut Cur| -> Option<Option<String>> {
        if c.u8()? != 1 {
            return Some(None); // not a ClientHello
        }
        let hs_len = c.u24()?;
        // A ClientHello split over records is not handled: treat what is in
        // this record as all there is.
        let mut h = Cur {
            b: c.take(hs_len.min(c.b.len()))?,
        };
        h.take(2 + 32)?; // version, random
        let n = h.u8()?;
        h.take(n)?; // session id
        let n = h.u16()?;
        h.take(n)?; // cipher suites
        let n = h.u8()?;
        h.take(n)?; // compression methods
        let ext_len = h.u16()?;
        let mut ext = Cur {
            b: h.take(ext_len)?,
        };
        while !ext.b.is_empty() {
            let typ = ext.u16()?;
            let len = ext.u16()?;
            let data = ext.take(len)?;
            if typ != 0 {
                continue;
            }
            let mut sni = Cur { b: data };
            let list_len = sni.u16()?;
            let mut list = Cur {
                b: sni.take(list_len)?,
            };
            while !list.b.is_empty() {
                let name_type = list.u8()?;
                let n = list.u16()?;
                let name = list.take(n)?;
                if name_type == 0 {
                    return Some(std::str::from_utf8(name).ok().map(str::to_string));
                }
            }
        }
        Some(None)
    };
    match parse(&mut c) {
        Some(Some(name)) => clean(&name),
        _ => Sniff::NoHost,
    }
}

fn looks_like_http(buf: &[u8]) -> bool {
    let n = buf
        .iter()
        .take(8)
        .take_while(|b| b.is_ascii_uppercase())
        .count();
    if n == 0 {
        return false;
    }
    // A short prefix of a method name: wait for more.
    n == buf.len() || (n < buf.len() && buf[n] == b' ')
}

/// The `Host` header of an HTTP/1 request, without its port.
pub fn http_host(buf: &[u8]) -> Sniff {
    let mut lines = buf.split(|b| *b == b'\n');
    let Some(_request_line) = lines.next() else {
        return Sniff::NeedMore;
    };
    let complete = buf.iter().filter(|b| **b == b'\n').count();
    for (i, line) in lines.enumerate() {
        if i + 1 >= complete {
            break; // not terminated yet
        }
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.is_empty() {
            return Sniff::NoHost; // end of headers
        }
        let Ok(line) = std::str::from_utf8(line) else {
            continue;
        };
        if let Some((name, value)) = line.split_once(':')
            && name.trim().eq_ignore_ascii_case("host")
        {
            let value = value.trim();
            let host = if let Some(rest) = value.strip_prefix('[') {
                rest.split(']').next().unwrap_or("")
            } else {
                value.split(':').next().unwrap_or("")
            };
            return clean(host);
        }
    }
    if buf.len() >= MAX_SNIFF {
        Sniff::NoHost
    } else {
        Sniff::NeedMore
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A minimal TLS 1.2-style ClientHello record carrying `sni`.
    pub fn client_hello(sni: Option<&str>) -> Vec<u8> {
        let mut ext = Vec::new();
        // An unrelated extension first (supported_groups).
        ext.extend_from_slice(&[0x00, 0x0a, 0x00, 0x04, 0x00, 0x02, 0x00, 0x1d]);
        if let Some(name) = sni {
            let n = name.len() as u16;
            ext.extend_from_slice(&[0x00, 0x00]);
            ext.extend_from_slice(&(n + 5).to_be_bytes());
            ext.extend_from_slice(&(n + 3).to_be_bytes());
            ext.push(0);
            ext.extend_from_slice(&n.to_be_bytes());
            ext.extend_from_slice(name.as_bytes());
        }
        let mut hello = vec![0x03, 0x03];
        hello.extend_from_slice(&[7; 32]);
        hello.push(32);
        hello.extend_from_slice(&[9; 32]);
        hello.extend_from_slice(&[0x00, 0x02, 0x13, 0x01]);
        hello.extend_from_slice(&[0x01, 0x00]);
        hello.extend_from_slice(&(ext.len() as u16).to_be_bytes());
        hello.extend_from_slice(&ext);
        let mut hs = vec![1];
        hs.extend_from_slice(&(hello.len() as u32).to_be_bytes()[1..]);
        hs.extend_from_slice(&hello);
        let mut rec = vec![0x16, 0x03, 0x01];
        rec.extend_from_slice(&(hs.len() as u16).to_be_bytes());
        rec.extend_from_slice(&hs);
        rec
    }

    #[test]
    fn sni_from_client_hello() {
        let rec = client_hello(Some("Example.COM"));
        assert_eq!(sniff(&rec), Sniff::Host("example.com".into()));
        // Every strict prefix needs more.
        for n in 0..rec.len() {
            assert_eq!(sniff(&rec[..n]), Sniff::NeedMore, "prefix {n}");
        }
        assert_eq!(sniff(&client_hello(None)), Sniff::NoHost);
        let mut bad = client_hello(Some("a b"));
        assert_eq!(sniff(&bad), Sniff::NoHost);
        bad[5] = 2; // ServerHello
        assert_eq!(sniff(&bad), Sniff::NoHost);
    }

    #[test]
    fn host_from_http() {
        let req = b"GET /x HTTP/1.1\r\nUser-Agent: t\r\nhOsT: Archive.Ubuntu.com:8080\r\n\r\n";
        assert_eq!(sniff(req), Sniff::Host("archive.ubuntu.com".into()));
        assert_eq!(
            sniff(b"GET / HTTP/1.1\r\nHost: [fd00::1]:80\r\n\r\n"),
            Sniff::Host("fd00::1".into())
        );
        assert_eq!(sniff(b"GE"), Sniff::NeedMore);
        assert_eq!(sniff(b"GET / HTTP/1.1\r\nHost: exa"), Sniff::NeedMore);
        assert_eq!(sniff(b"GET / HTTP/1.1\r\nAccept: */*\r\n"), Sniff::NeedMore);
        assert_eq!(sniff(b"GET / HTTP/1.0\r\n\r\n"), Sniff::NoHost);
        assert_eq!(sniff(b"SSH-2.0-OpenSSH_9.6\r\n"), Sniff::NoHost);
        assert_eq!(sniff(b"\x00\x01binary"), Sniff::NoHost);
        assert_eq!(
            sniff(b"GET / HTTP/1.1\r\nHost: a\r\nb\r\n\r\n"),
            Sniff::Host("a".into())
        );
    }
}
