//! Host side of Firecracker's vsock: a Unix socket speaking a small handshake.
//!
//! Host → guest: connect to the VM's vsock UDS, send `CONNECT <port>\n`, read
//! `OK <host_port>\n`, then the stream is connected to the guest's listener.
//! Guest → host: Firecracker connects to `<uds>_<port>`, where the host listens.

use anyhow::{Context, bail};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::UnixStream,
};

/// Connect to a port inside the guest.
pub async fn connect(uds: &Path, port: u32) -> anyhow::Result<UnixStream> {
    let mut stream = UnixStream::connect(uds)
        .await
        .with_context(|| format!("connect {}", uds.display()))?;
    stream
        .write_all(format!("CONNECT {port}\n").as_bytes())
        .await?;
    // Read the reply one byte at a time so nothing after the newline is consumed.
    let mut line = Vec::with_capacity(16);
    let mut reader = BufReader::with_capacity(1, &mut stream);
    tokio::time::timeout(Duration::from_secs(2), reader.read_until(b'\n', &mut line))
        .await
        .context("vsock handshake timed out")??;
    let reply = String::from_utf8_lossy(&line);
    if !reply.starts_with("OK ") {
        bail!("vsock CONNECT {port} refused: {:?}", reply.trim());
    }
    Ok(stream)
}

/// Path where the host must listen for guest-initiated connections to `port`.
pub fn listen_path(uds: &Path, port: u32) -> PathBuf {
    let mut s = uds.as_os_str().to_owned();
    s.push(format!("_{port}"));
    PathBuf::from(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[tokio::test]
    async fn handshake() {
        let dir = tempfile::tempdir().unwrap();
        let uds = dir.path().join("v.sock");
        let listener = tokio::net::UnixListener::bind(&uds).unwrap();
        tokio::spawn(async move {
            let (mut s, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 13];
            s.read_exact(&mut buf).await.unwrap();
            assert_eq!(&buf, b"CONNECT 1024\n");
            s.write_all(b"OK 1073741824\nhello").await.unwrap();
        });
        let mut s = connect(&uds, 1024).await.unwrap();
        let mut rest = String::new();
        s.read_to_string(&mut rest).await.unwrap();
        assert_eq!(rest, "hello");
    }

    #[test]
    fn listen_paths() {
        assert_eq!(
            listen_path(Path::new("/run/v.sock"), 1025),
            PathBuf::from("/run/v.sock_1025")
        );
    }
}
