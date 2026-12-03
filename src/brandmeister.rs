//! Brandmeister "YSF Direct" packets, as an extension of the `ysf` network packets.
//!
//! Layouts come from the Python YSFBMDirect gateway. The tag is always at offset 0.

use sha2::{Digest, Sha256};
use ysf::{CALLSIGN_LEN, Callsign, Extension, Packet, ParseError, WriteError};

/// A Brandmeister packet that is not a core YSF packet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Brandmeister {
    /// `YSFL` + callsign (14 bytes), to BM.
    Login { callsign: Callsign },
    /// `YSFACK` of 20 bytes, from BM. The salt is bytes 16..20.
    AckSalt { salt: [u8; 4] },
    /// `YSFACK` of any other length, from BM.
    Ack,
    /// `YSFNAK`, from BM. The bytes after the tag are ignored.
    Nak,
    /// `YSFK` + callsign + sha256(salt ‖ password) (46 bytes), to BM.
    Challenge { callsign: Callsign, hash: [u8; 32] },
}

/// A YSF packet that can also be a Brandmeister packet.
pub type BmPacket<'a> = Packet<'a, Brandmeister>;

const LOGIN_LEN: usize = 4 + CALLSIGN_LEN;
const CHALLENGE_LEN: usize = LOGIN_LEN + 32;
const ACK_SALT_LEN: usize = 20;

impl Brandmeister {
    /// The answer to the login salt.
    pub fn challenge(callsign: Callsign, salt: [u8; 4], password: &str) -> Self {
        let mut h = Sha256::new();
        h.update(salt);
        h.update(password.as_bytes());
        Brandmeister::Challenge {
            callsign,
            hash: h.finalize().into(),
        }
    }
}

fn exact(buf: &[u8], len: usize) -> Result<(), ParseError> {
    match buf.len() {
        n if n < len => Err(ParseError::TooShort),
        n if n > len => Err(ParseError::BadLength),
        _ => Ok(()),
    }
}

fn callsign_at(buf: &[u8]) -> Callsign {
    let mut c = [0u8; CALLSIGN_LEN];
    c.copy_from_slice(&buf[4..LOGIN_LEN]);
    Callsign::from_bytes(c)
}

impl<'a> Extension<'a> for Brandmeister {
    fn parse(buf: &'a [u8]) -> Option<Result<Self, ParseError>> {
        if buf.starts_with(b"YSFACK") {
            return Some(Ok(match buf.len() {
                ACK_SALT_LEN => Brandmeister::AckSalt {
                    salt: buf[16..20].try_into().expect("fixed range"),
                },
                _ => Brandmeister::Ack,
            }));
        }
        if buf.starts_with(b"YSFNAK") {
            return Some(Ok(Brandmeister::Nak));
        }
        if buf.starts_with(b"YSFL") {
            return Some(exact(buf, LOGIN_LEN).map(|()| Brandmeister::Login {
                callsign: callsign_at(buf),
            }));
        }
        if buf.starts_with(b"YSFK") {
            return Some(exact(buf, CHALLENGE_LEN).map(|()| Brandmeister::Challenge {
                callsign: callsign_at(buf),
                hash: buf[LOGIN_LEN..].try_into().expect("checked length"),
            }));
        }
        None
    }

    fn write(&self, out: &mut [u8]) -> Result<usize, WriteError> {
        let mut put = |parts: &[&[u8]]| {
            let len: usize = parts.iter().map(|p| p.len()).sum();
            let mut dst = out.get_mut(..len).ok_or(WriteError::BufferTooSmall)?;
            for p in parts {
                dst[..p.len()].copy_from_slice(p);
                dst = &mut dst[p.len()..];
            }
            Ok(len)
        };
        match self {
            Brandmeister::Login { callsign } => put(&[b"YSFL", callsign.as_bytes()]),
            Brandmeister::AckSalt { salt } => put(&[b"YSFACK", &[b' '; 10], salt]),
            Brandmeister::Ack => put(&[b"YSFACK"]),
            Brandmeister::Nak => put(&[b"YSFNAK"]),
            Brandmeister::Challenge { callsign, hash } => {
                put(&[b"YSFK", callsign.as_bytes(), hash])
            }
        }
    }
}

/// Writes a packet to a new vector.
pub fn encode(p: &BmPacket) -> Vec<u8> {
    let mut buf = [0u8; 200];
    // All packets of this program are shorter than 200 bytes.
    let n = p.write(&mut buf).expect("packet fits in 200 bytes");
    buf[..n].to_vec()
}

/// The `YSFO` packet that selects a talk group (no padding, as BM expects).
pub fn set_group(callsign: Callsign, tg: u32) -> Vec<u8> {
    let text = format!("group={tg}");
    encode(&Packet::Options {
        callsign,
        text: text.as_bytes(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ysf::{Callsign, Packet};

    fn cs(s: &str) -> Callsign {
        Callsign::new(s).unwrap()
    }

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }

    #[test]
    fn login_bytes() {
        let p = Packet::Ext(Brandmeister::Login {
            callsign: cs("IS0EIR"),
        });
        assert_eq!(encode(&p), b"YSFLIS0EIR    ");
    }

    #[test]
    fn challenge_hash() {
        let p = Brandmeister::challenge(cs("IS0EIR"), [1, 2, 3, 4], "secret");
        let b = encode(&Packet::Ext(p));
        assert_eq!(b.len(), 46);
        assert_eq!(&b[..14], b"YSFKIS0EIR    ");
        assert_eq!(
            hex(&b[14..]),
            "307d90cdb5884533375959fba551782b1d36a4b4b0445d0104dc63a5ecdcf333"
        );
    }

    #[test]
    fn ack_with_salt() {
        let mut d = b"YSFACKIS0EIR    ".to_vec();
        d.extend([9, 8, 7, 6]);
        assert_eq!(
            BmPacket::parse(&d).unwrap(),
            Packet::Ext(Brandmeister::AckSalt { salt: [9, 8, 7, 6] })
        );
    }

    #[test]
    fn plain_ack() {
        assert_eq!(
            BmPacket::parse(b"YSFACK").unwrap(),
            Packet::Ext(Brandmeister::Ack)
        );
    }

    #[test]
    fn nak_ignores_tail() {
        assert_eq!(
            BmPacket::parse(b"YSFNAKxyz").unwrap(),
            Packet::Ext(Brandmeister::Nak)
        );
    }

    #[test]
    fn core_tags_pass_through() {
        assert!(matches!(
            BmPacket::parse(b"YSFPIS0EIR    ").unwrap(),
            Packet::Poll { .. }
        ));
    }

    #[test]
    fn tag_only_at_offset_0() {
        assert!(BmPacket::parse(b"XXXXYSFNAK").is_err());
    }

    #[test]
    fn bad_login_length_is_error() {
        assert!(BmPacket::parse(b"YSFLIS0EIR").is_err());
    }

    #[test]
    fn group_packet() {
        assert_eq!(set_group(cs("IS0EIR"), 2231), b"YSFOIS0EIR    group=2231");
    }

    #[test]
    fn ext_round_trip() {
        for p in [
            Brandmeister::Login {
                callsign: cs("IS0EIR"),
            },
            Brandmeister::challenge(cs("IS0EIR"), [1, 2, 3, 4], "secret"),
        ] {
            let b = encode(&Packet::Ext(p.clone()));
            assert_eq!(BmPacket::parse(&b).unwrap(), Packet::Ext(p));
        }
    }
}
