//! A DNS stub for the guest: queries over UDP and TCP are passed on, as raw
//! DNS messages, to a DNS-over-HTTPS server (RFC 8484, `POST` with
//! `application/dns-message`) reached through the proxy.

use anyhow::{Context, bail};
use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::client::conn::http1::SendRequest;
use hyper_util::rt::TokioIo;
use rustls::pki_types::ServerName;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, UdpSocket};
use tokio_rustls::TlsConnector;

use super::config::{DohUrl, join_host_port};
use super::upstream::Upstream;

const QUERY_TIMEOUT: Duration = Duration::from_secs(8);
/// Idle DoH connections kept for reuse.
const POOL_MAX: usize = 4;
const HEADER_LEN: usize = 12;

/// A DoH client that tunnels through the proxy.
pub struct Doh {
    up: Upstream,
    url: DohUrl,
    pool: Mutex<Vec<SendRequest<Full<Bytes>>>>,
}

impl Doh {
    pub fn new(up: Upstream, url: DohUrl) -> Self {
        Self {
            up,
            url,
            pool: Mutex::new(Vec::new()),
        }
    }

    async fn open(&self) -> anyhow::Result<SendRequest<Full<Bytes>>> {
        let tunnel = self
            .up
            .connect(&join_host_port(&self.url.host, self.url.port))
            .await?;
        let name = ServerName::try_from(self.url.host.clone())
            .with_context(|| format!("DoH host {:?}", self.url.host))?;
        let tls = TlsConnector::from(self.up.tls.clone())
            .connect(name, tunnel)
            .await
            .with_context(|| format!("TLS handshake with {}", self.url.host))?;
        let (sender, conn) = hyper::client::conn::http1::handshake(TokioIo::new(tls)).await?;
        tokio::spawn(async move {
            if let Err(e) = conn.await {
                tracing::debug!("proxy dns: DoH connection: {e}");
            }
        });
        Ok(sender)
    }

    fn pooled(&self) -> Option<SendRequest<Full<Bytes>>> {
        let mut pool = self.pool.lock().unwrap();
        while let Some(s) = pool.pop() {
            if !s.is_closed() {
                return Some(s);
            }
        }
        None
    }

    async fn send(
        &self,
        sender: &mut SendRequest<Full<Bytes>>,
        msg: &[u8],
    ) -> anyhow::Result<Vec<u8>> {
        sender.ready().await?;
        let host = if self.url.port == 443 {
            self.url.host.clone()
        } else {
            join_host_port(&self.url.host, self.url.port)
        };
        let req = hyper::Request::post(self.url.path.as_str())
            .header(hyper::header::HOST, host)
            .header(hyper::header::CONTENT_TYPE, "application/dns-message")
            .header(hyper::header::ACCEPT, "application/dns-message")
            .body(Full::new(Bytes::copy_from_slice(msg)))?;
        let resp = sender.send_request(req).await?;
        let status = resp.status();
        let body = resp.into_body().collect().await?.to_bytes();
        if !status.is_success() {
            bail!(
                "DoH server answered {status}: {}",
                String::from_utf8_lossy(&body[..body.len().min(200)])
            );
        }
        if body.len() < HEADER_LEN {
            bail!("DoH answer too short ({} bytes)", body.len());
        }
        Ok(body.to_vec())
    }

    /// Resolves one DNS message.
    pub async fn query(&self, msg: &[u8]) -> anyhow::Result<Vec<u8>> {
        tokio::time::timeout(QUERY_TIMEOUT, async {
            // A pooled connection may have gone stale: retry once on a new one.
            if let Some(mut s) = self.pooled()
                && let Ok(r) = self.send(&mut s, msg).await
            {
                self.put_back(s);
                return Ok(r);
            }
            let mut s = self.open().await?;
            let r = self.send(&mut s, msg).await?;
            self.put_back(s);
            Ok(r)
        })
        .await
        .context("DoH query timed out")?
    }

    fn put_back(&self, s: SendRequest<Full<Bytes>>) {
        let mut pool = self.pool.lock().unwrap();
        if pool.len() < POOL_MAX {
            pool.push(s);
        }
    }

    /// The answer to `msg`, or SERVFAIL when resolving failed.
    async fn answer(&self, msg: &[u8]) -> Option<Vec<u8>> {
        if msg.len() < HEADER_LEN {
            return None;
        }
        match self.query(msg).await {
            Ok(mut r) => {
                // Answer with the client's ID whatever the server did.
                r[0] = msg[0];
                r[1] = msg[1];
                Some(r)
            }
            Err(e) => {
                tracing::warn!("proxy dns: {e:#}");
                servfail(msg)
            }
        }
    }
}

/// Offset just past the question section, if the message is well formed.
pub fn question_end(msg: &[u8]) -> Option<usize> {
    if msg.len() < HEADER_LEN {
        return None;
    }
    let qd = u16::from_be_bytes([msg[4], msg[5]]);
    let mut i = HEADER_LEN;
    for _ in 0..qd {
        loop {
            let len = *msg.get(i)? as usize;
            if len == 0 {
                i += 1;
                break;
            }
            if len & 0xc0 == 0xc0 {
                i += 2;
                break;
            }
            i += 1 + len;
        }
        i += 4; // type, class
    }
    (i <= msg.len()).then_some(i)
}

/// `msg`'s header and question, with every other section emptied.
fn header_and_question(msg: &[u8]) -> Option<Vec<u8>> {
    let end = question_end(msg)?;
    let mut r = msg[..end].to_vec();
    r[6..12].fill(0);
    Some(r)
}

/// A SERVFAIL response to the query `q`.
pub fn servfail(q: &[u8]) -> Option<Vec<u8>> {
    let mut r = header_and_question(q)?;
    r[2] |= 0x80; // QR
    r[3] = (r[3] & 0xf0) | 2; // RCODE SERVFAIL
    r[3] |= 0x80; // RA
    Some(r)
}

/// The largest UDP answer the client accepts: 512 bytes, or what its EDNS
/// OPT record says.
pub fn udp_limit(q: &[u8]) -> usize {
    let opt = (|| {
        let end = question_end(q)?;
        let ar = u16::from_be_bytes([q[10], q[11]]);
        let (an, ns) = (
            u16::from_be_bytes([q[6], q[7]]),
            u16::from_be_bytes([q[8], q[9]]),
        );
        if ar == 0 || an != 0 || ns != 0 {
            return None;
        }
        // OPT: root name (0), type 41, then the UDP payload size as class.
        let rr = q.get(end..end + 5)?;
        (rr[0] == 0 && rr[1] == 0 && rr[2] == 41)
            .then(|| u16::from_be_bytes([rr[3], rr[4]]) as usize)
    })();
    opt.map(|n| n.clamp(512, 4096)).unwrap_or(512)
}

/// Fits `resp` into `limit` bytes for UDP, by sending only the header and
/// question with TC set when it is too big (the client retries over TCP).
pub fn truncate_for_udp(resp: Vec<u8>, limit: usize) -> Vec<u8> {
    if resp.len() <= limit {
        return resp;
    }
    match header_and_question(&resp) {
        Some(mut r) => {
            r[2] |= 0x02; // TC
            r
        }
        None => resp[..HEADER_LEN.min(resp.len())].to_vec(),
    }
}

pub async fn serve_udp(sock: UdpSocket, doh: Arc<Doh>) {
    let sock = Arc::new(sock);
    let mut buf = vec![0u8; 4096];
    loop {
        let (n, peer): (usize, SocketAddr) = match sock.recv_from(&mut buf).await {
            Ok(v) => v,
            Err(e) => {
                tracing::warn!("proxy dns: udp recv: {e}");
                tokio::time::sleep(Duration::from_millis(50)).await;
                continue;
            }
        };
        let q = buf[..n].to_vec();
        let (sock, doh) = (sock.clone(), doh.clone());
        tokio::spawn(async move {
            if let Some(r) = doh.answer(&q).await {
                let r = truncate_for_udp(r, udp_limit(&q));
                let _ = sock.send_to(&r, peer).await;
            }
        });
    }
}

pub async fn serve_tcp(listener: TcpListener, doh: Arc<Doh>) {
    loop {
        let (mut s, _) = match listener.accept().await {
            Ok(v) => v,
            Err(e) => {
                tracing::warn!("proxy dns: tcp accept: {e}");
                tokio::time::sleep(Duration::from_millis(50)).await;
                continue;
            }
        };
        let doh = doh.clone();
        tokio::spawn(async move {
            loop {
                let len = match tokio::time::timeout(Duration::from_secs(30), s.read_u16()).await {
                    Ok(Ok(n)) => n as usize,
                    _ => return,
                };
                let mut q = vec![0u8; len];
                if s.read_exact(&mut q).await.is_err() {
                    return;
                }
                let Some(r) = doh.answer(&q).await else {
                    return;
                };
                let mut out = Vec::with_capacity(r.len() + 2);
                out.extend_from_slice(&(r.len() as u16).to_be_bytes());
                out.extend_from_slice(&r);
                if s.write_all(&out).await.is_err() {
                    return;
                }
            }
        });
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A query for `name` type A, with an EDNS OPT record when `edns` is set.
    pub fn query(id: u16, name: &str, edns: Option<u16>) -> Vec<u8> {
        let mut q = id.to_be_bytes().to_vec();
        q.extend_from_slice(&[0x01, 0x00, 0, 1, 0, 0, 0, 0, 0, 0]);
        for label in name.split('.') {
            q.push(label.len() as u8);
            q.extend_from_slice(label.as_bytes());
        }
        q.extend_from_slice(&[0, 0, 1, 0, 1]);
        if let Some(size) = edns {
            q[11] = 1;
            q.extend_from_slice(&[0, 0, 41]);
            q.extend_from_slice(&size.to_be_bytes());
            q.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
        }
        q
    }

    #[test]
    fn questions_and_limits() {
        let q = query(7, "example.com", None);
        assert_eq!(question_end(&q), Some(q.len()));
        assert_eq!(udp_limit(&q), 512);
        let e = query(7, "example.com", Some(1232));
        assert_eq!(question_end(&e), Some(q.len()));
        assert_eq!(udp_limit(&e), 1232);
        assert_eq!(udp_limit(&query(1, "a", Some(65000))), 4096);
        assert_eq!(question_end(&q[..q.len() - 1]), None);
        assert_eq!(question_end(&[0; 5]), None);
    }

    #[test]
    fn servfail_and_truncation() {
        let q = query(0xbeef, "example.com", Some(1232));
        let f = servfail(&q).unwrap();
        assert_eq!(&f[..2], &[0xbe, 0xef]);
        assert_eq!(f[2] & 0x80, 0x80);
        assert_eq!(f[3] & 0x0f, 2);
        assert_eq!(&f[4..6], &[0, 1]);
        assert_eq!(&f[6..12], &[0; 6]);
        assert_eq!(f.len(), question_end(&q).unwrap());

        let mut big = q.clone();
        big[2] |= 0x80;
        big[7] = 40;
        big.extend(std::iter::repeat_n(0u8, 600));
        let t = truncate_for_udp(big.clone(), 512);
        assert_eq!(t[2] & 0x02, 0x02);
        assert_eq!(t.len(), question_end(&q).unwrap());
        assert_eq!(truncate_for_udp(big.clone(), 4096), big);
    }
}
