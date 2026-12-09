//! The few pieces of WebSocket (RFC 6455) the phone page needs, on plain bytes: the handshake's
//! accept key (SHA-1 and base64, written here: no crate in the tree has them), and frames.
//!
//! Only what a browser sends is taken: masked, unfragmented text frames, pings and a close.
//! Binary or fragmented messages, unmasked frames and anything longer than the caller's limit
//! end the connection with the matching close code.

/// SHA-1 of `data` (FIPS 180-4).
pub fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x6745_2301, 0xEFCD_AB89, 0x98BA_DCFE, 0x1032_5476, 0xC3D2_E1F0];
    let mut msg = data.to_vec();
    let bits = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend(bits.to_be_bytes());
    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 80];
        for (i, word) in chunk.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | (!b & d), 0x5A82_7999),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            let t = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(*wi);
            (e, d, c, b, a) = (d, c, b.rotate_left(30), a, t);
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e]) {
            *x = x.wrapping_add(y);
        }
    }
    let mut out = [0u8; 20];
    for (o, x) in out.as_chunks_mut::<4>().0.iter_mut().zip(h) {
        o.copy_from_slice(&x.to_be_bytes());
    }
    out
}

/// Standard base64 with padding.
pub fn base64(data: &[u8]) -> String {
    base64_with(data, b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/", true)
}

/// URL-safe base64 without padding (for the token).
pub fn base64_url(data: &[u8]) -> String {
    base64_with(data, b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_", false)
}

fn base64_with(data: &[u8], abc: &[u8; 64], pad: bool) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [chunk[0], chunk.get(1).copied().unwrap_or(0), chunk.get(2).copied().unwrap_or(0)];
        let n = u32::from(b[0]) << 16 | u32::from(b[1]) << 8 | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(abc[((n >> (18 - 6 * i)) & 63) as usize]));
            } else if pad {
                out.push('=');
            }
        }
    }
    out
}

/// The `Sec-WebSocket-Accept` answer to a `Sec-WebSocket-Key`.
pub fn accept_key(key: &str) -> String {
    base64(&sha1(format!("{}258EAFA5-E914-47DA-95CA-C5AB0DC85B11", key.trim()).as_bytes()))
}

/// A frame from the browser.
#[derive(Debug, PartialEq, Eq)]
pub enum Frame {
    Text(String),
    Ping(Vec<u8>),
    Pong,
    Close,
    /// Not taken: the connection ends with this close code.
    Bad(u16),
}

/// Takes the first whole frame off `buf`, if one is there; payloads past `max` bytes are refused.
pub fn parse(buf: &mut Vec<u8>, max: usize) -> Option<Frame> {
    let (&b0, &b1) = (buf.first()?, buf.get(1)?);
    let (fin, rsv, op) = (b0 & 0x80 != 0, b0 & 0x70, b0 & 0x0f);
    if rsv != 0 {
        return Some(Frame::Bad(1002));
    }
    if b1 & 0x80 == 0 {
        // A client must mask.
        return Some(Frame::Bad(1002));
    }
    let (len, at) = match b1 & 0x7f {
        126 => (u64::from(u16::from_be_bytes([*buf.get(2)?, *buf.get(3)?])), 4),
        127 => {
            let b: [u8; 8] = buf.get(2..10)?.try_into().ok()?;
            (u64::from_be_bytes(b), 10)
        }
        n => (u64::from(n), 2),
    };
    if !fin {
        return Some(Frame::Bad(1003));
    }
    let control = op & 0x08 != 0;
    if (control && len > 125) || len > max as u64 {
        return Some(Frame::Bad(1009));
    }
    let len = len as usize;
    let mask: [u8; 4] = buf.get(at..at + 4)?.try_into().ok()?;
    let body = buf.get(at + 4..at + 4 + len)?;
    let payload: Vec<u8> = body.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]).collect();
    buf.drain(..at + 4 + len);
    Some(match op {
        0x1 => match String::from_utf8(payload) {
            Ok(s) => Frame::Text(s),
            Err(_) => Frame::Bad(1007),
        },
        0x8 => Frame::Close,
        0x9 => Frame::Ping(payload),
        0xA => Frame::Pong,
        _ => Frame::Bad(1003),
    })
}

/// A server frame (unmasked): `op` 0x1 text, 0x8 close, 0xA pong.
pub fn frame(op: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = vec![0x80 | (op & 0x0f)];
    let len = payload.len();
    if len < 126 {
        out.push(len as u8);
    } else if let Ok(l) = u16::try_from(len) {
        out.push(126);
        out.extend(l.to_be_bytes());
    } else {
        out.push(127);
        out.extend((len as u64).to_be_bytes());
    }
    out.extend_from_slice(payload);
    out
}

/// A masked client frame, for tests.
#[cfg(test)]
pub fn client_frame(op: u8, payload: &[u8], mask: [u8; 4]) -> Vec<u8> {
    let mut out = frame(op, payload);
    let at = out.len() - payload.len();
    out[1] |= 0x80;
    let body: Vec<u8> = payload.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]).collect();
    out.truncate(at);
    out.extend(mask);
    out.extend(body);
    out
}

/// A server frame read back, for tests: (opcode, payload).
#[cfg(test)]
pub fn parse_server(buf: &mut Vec<u8>) -> Option<(u8, Vec<u8>)> {
    let (&b0, &b1) = (buf.first()?, buf.get(1)?);
    let (len, at) = match b1 & 0x7f {
        126 => (usize::from(u16::from_be_bytes([*buf.get(2)?, *buf.get(3)?])), 4),
        127 => (usize::try_from(u64::from_be_bytes(buf.get(2..10)?.try_into().ok()?)).ok()?, 10),
        n => (usize::from(n), 2),
    };
    let body = buf.get(at..at + len)?.to_vec();
    buf.drain(..at + len);
    Some((b0 & 0x0f, body))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }

    #[test]
    fn sha1_matches_the_standards_vectors() {
        assert_eq!(hex(&sha1(b"")), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
        assert_eq!(hex(&sha1(b"abc")), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(hex(&sha1(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq")), "84983e441c3bd26ebaae4aa1f95129e5e54670f1");
        assert_eq!(hex(&sha1(&[b'a'; 1_000_000])), "34aa973cd4c4daa4f61eeb2bdbad27316534016f");
    }

    #[test]
    fn base64_and_the_rfc_handshake_example() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64_url(&[0xfb, 0xff]), "-_8");
        // RFC 6455, section 1.3.
        assert_eq!(accept_key("dGhlIHNhbXBsZSBub25jZQ=="), "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");
    }

    #[test]
    fn frames_are_taken_whole_and_only_as_browsers_send_them() {
        let mut b = client_frame(1, b"Hello", [0x37, 0xfa, 0x21, 0x3d]);
        // RFC 6455, section 5.7: a masked "Hello".
        assert_eq!(b, [0x81, 0x85, 0x37, 0xfa, 0x21, 0x3d, 0x7f, 0x9f, 0x4d, 0x51, 0x58]);
        b.extend(client_frame(9, b"p", [1, 2, 3, 4]));
        let tail = b.pop().unwrap();
        assert_eq!(parse(&mut b, 64), Some(Frame::Text("Hello".into())));
        assert_eq!(parse(&mut b, 64), None, "half a frame waits");
        b.push(tail);
        assert_eq!(parse(&mut b, 64), Some(Frame::Ping(b"p".to_vec())));
        assert!(b.is_empty());
        let long = "x".repeat(300);
        let mut b = client_frame(1, long.as_bytes(), [9, 9, 9, 9]);
        assert_eq!(parse(&mut b.clone(), 1024), Some(Frame::Text(long)));
        assert_eq!(parse(&mut b, 100), Some(Frame::Bad(1009)), "too long");
        assert_eq!(parse(&mut frame(1, b"hi"), 64), Some(Frame::Bad(1002)), "unmasked");
        assert_eq!(parse(&mut client_frame(2, b"hi", [1, 1, 1, 1]), 64), Some(Frame::Bad(1003)), "binary");
        let mut frag = client_frame(1, b"hi", [1, 1, 1, 1]);
        frag[0] &= 0x7f;
        assert_eq!(parse(&mut frag, 64), Some(Frame::Bad(1003)), "fragmented");
        assert_eq!(parse(&mut client_frame(1, &[0xff, 0xfe], [0, 0, 0, 0]), 64), Some(Frame::Bad(1007)));
        let mut big = frame(1, &vec![b'a'; 70_000]);
        assert_eq!(parse_server(&mut big).map(|f| f.1.len()), Some(70_000));
    }
}
