//! Framing for the `/vm/{h}/shell` WebSocket: `[type:u8][len:u32 BE][payload]`.

pub const DATA: u8 = 0x01;
pub const WINDOW_SIZE: u8 = 0x02;
pub const SHUTDOWN: u8 = 0x03;
pub const HEARTBEAT: u8 = 0x04;
pub const SESSION_CLOSE: u8 = 0x05;
/// DicerVM extension, sent only in command mode (`cmd=` on the shell URL):
/// the command's exit code as an `i32` BE, just before [`SESSION_CLOSE`].
pub const EXIT: u8 = 0x06;

pub const HEADER_LEN: usize = 5;

pub fn encode(kind: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(HEADER_LEN + payload.len());
    out.push(kind);
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    out.extend_from_slice(payload);
    out
}

/// Decode every frame in one WebSocket message.
pub fn decode(mut buf: &[u8]) -> Result<Vec<(u8, &[u8])>, &'static str> {
    let mut frames = Vec::new();
    while !buf.is_empty() {
        if buf.len() < HEADER_LEN {
            return Err("short frame header");
        }
        let kind = buf[0];
        let len = u32::from_be_bytes([buf[1], buf[2], buf[3], buf[4]]) as usize;
        let rest = &buf[HEADER_LEN..];
        if rest.len() < len {
            return Err("short frame payload");
        }
        frames.push((kind, &rest[..len]));
        buf = &rest[len..];
    }
    Ok(frames)
}

/// Parse a WINDOW_SIZE payload into `(cols, rows)`.
pub fn window_size(payload: &[u8]) -> Option<(u32, u32)> {
    if payload.len() < 8 {
        return None;
    }
    let cols = u32::from_be_bytes(payload[0..4].try_into().ok()?);
    let rows = u32::from_be_bytes(payload[4..8].try_into().ok()?);
    Some((cols, rows))
}

/// Parse an EXIT payload.
pub fn exit_code(payload: &[u8]) -> Option<i32> {
    Some(i32::from_be_bytes(payload.get(..4)?.try_into().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let mut msg = encode(DATA, b"ls\n");
        msg.extend(encode(WINDOW_SIZE, &[0, 0, 0, 80, 0, 0, 0, 24]));
        let frames = decode(&msg).unwrap();
        assert_eq!(frames[0], (DATA, &b"ls\n"[..]));
        assert_eq!(window_size(frames[1].1), Some((80, 24)));
    }
}
