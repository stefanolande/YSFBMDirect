//! The gateway logic, with no I/O. Each method takes a datagram (or a tick) and
//! the current time, and returns the datagrams to send.

use crate::brandmeister::{BmPacket, Brandmeister, encode, set_group};
use crate::config::Config;
use log::{debug, error, info, warn};
use std::time::{Duration, Instant};

const SALT_TIMEOUT: Duration = Duration::from_secs(10);
const LOGIN_RETRY_WAIT: Duration = Duration::from_secs(10);
const PING_TTL: Duration = Duration::from_secs(30);
const MAX_UNANSWERED_PINGS: u32 = 10;
const LOGOUT_REPEAT: usize = 2;

/// A datagram to send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Out {
    /// To YSFGateway (the address of its last datagram).
    ToYsf(Vec<u8>),
    /// To Brandmeister.
    ToBm(Vec<u8>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Login {
    /// `since` is set after a failed login: a new login waits `LOGIN_RETRY_WAIT`.
    Disconnected {
        since: Option<Instant>,
    },
    WaitingSalt {
        since: Instant,
    },
    LoggedIn,
}

/// The gateway state.
pub struct Gateway {
    cfg: Config,
    login: Login,
    cur_dg_id: u8,
    cur_tg: u32,
    last_ping: Instant,
    pings_unanswered: u32,
}

impl Gateway {
    /// `now` is the start time.
    pub fn new(cfg: Config, now: Instant) -> Self {
        Gateway {
            cur_dg_id: cfg.default_dg_id,
            cur_tg: cfg.default_tg,
            cfg,
            login: Login::Disconnected { since: None },
            last_ping: now,
            pings_unanswered: 0,
        }
    }

    pub fn is_logged_in(&self) -> bool {
        self.login == Login::LoggedIn
    }

    /// A datagram from YSFGateway.
    pub fn on_ysf(&mut self, dgram: &[u8], now: Instant) -> Vec<Out> {
        if dgram.is_empty() {
            return vec![];
        }
        let raw = || Out::ToBm(dgram.to_vec());
        match BmPacket::parse(dgram) {
            Ok(BmPacket::Poll { .. }) => self.on_ysf_poll(now, raw()),
            Ok(BmPacket::Unlink { .. }) => {
                info!("YSFGateway unlinked");
                self.login = Login::Disconnected { since: None };
                vec![raw()]
            }
            Ok(BmPacket::Options { .. }) => vec![],
            Ok(_) => vec![raw()],
            Err(e) => {
                debug!("forwarding a datagram from YSFGateway that does not parse ({e})");
                vec![raw()]
            }
        }
    }

    fn on_ysf_poll(&mut self, now: Instant, poll: Out) -> Vec<Out> {
        match self.login {
            Login::LoggedIn => {
                self.pings_unanswered += 1;
                self.last_ping = now;
                if self.pings_unanswered > MAX_UNANSWERED_PINGS {
                    info!("logging in again due to a ping timeout");
                    self.login = Login::Disconnected { since: None };
                    return vec![];
                }
                vec![poll]
            }
            Login::Disconnected { since }
                if since.is_none_or(|t| now.duration_since(t) >= LOGIN_RETRY_WAIT) =>
            {
                info!("logging in to BM, TG {}", self.cur_tg);
                self.login = Login::WaitingSalt { since: now };
                let login = BmPacket::Ext(Brandmeister::Login {
                    callsign: self.cfg.callsign,
                });
                vec![Out::ToBm(encode(&login)), poll]
            }
            _ => vec![poll],
        }
    }

    /// A datagram from Brandmeister.
    pub fn on_bm(&mut self, dgram: &[u8], now: Instant) -> Vec<Out> {
        if dgram.is_empty() {
            return vec![];
        }
        let raw = || vec![Out::ToYsf(dgram.to_vec())];
        match BmPacket::parse(dgram) {
            Ok(BmPacket::Ext(Brandmeister::AckSalt { salt })) => {
                if !matches!(self.login, Login::WaitingSalt { .. }) {
                    return vec![];
                }
                info!("logged in to BM");
                self.login = Login::LoggedIn;
                self.pings_unanswered = 0;
                self.last_ping = now;
                let c = Brandmeister::challenge(self.cfg.callsign, salt, &self.cfg.bm_password);
                vec![
                    Out::ToBm(encode(&BmPacket::Ext(c))),
                    Out::ToBm(set_group(self.cfg.callsign, self.cur_tg)),
                ]
            }
            Ok(BmPacket::Ext(Brandmeister::Nak)) => {
                error!("Brandmeister returned an error (YSFNAK)");
                self.login = Login::Disconnected { since: Some(now) };
                vec![]
            }
            Ok(BmPacket::Ext(_)) => vec![],
            Ok(BmPacket::Poll { .. }) => {
                if self.login == Login::LoggedIn && self.pings_unanswered > 0 {
                    self.pings_unanswered -= 1;
                }
                raw()
            }
            Ok(_) => raw(),
            Err(e) => {
                debug!("forwarding a datagram from BM that does not parse ({e})");
                raw()
            }
        }
    }

    /// Called every 100 ms.
    pub fn on_tick(&mut self, now: Instant) -> Vec<Out> {
        match self.login {
            Login::WaitingSalt { since } if now.duration_since(since) > SALT_TIMEOUT => {
                warn!("no login salt from BM in {SALT_TIMEOUT:?}");
                self.login = Login::Disconnected { since: Some(now) };
                vec![]
            }
            Login::LoggedIn if now.duration_since(self.last_ping) > PING_TTL => {
                info!("logging out due to a ping timeout");
                self.login = Login::Disconnected { since: None };
                self.logout()
            }
            _ => vec![],
        }
    }

    /// Called on SIGINT or SIGTERM.
    pub fn on_shutdown(&mut self) -> Vec<Out> {
        if self.is_logged_in() {
            self.login = Login::Disconnected { since: None };
            self.logout()
        } else {
            vec![]
        }
    }

    fn logout(&self) -> Vec<Out> {
        let u = encode(&BmPacket::Unlink {
            callsign: self.cfg.callsign,
        });
        vec![Out::ToBm(u); LOGOUT_REPEAT]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brandmeister::{BmPacket, Brandmeister, encode};
    use crate::config::{self, Config};
    use std::sync::LazyLock;
    use std::time::{Duration, Instant};
    use ysf::{Callsign, Packet};

    static T0: LazyLock<Instant> = LazyLock::new(Instant::now);
    const POLL: &[u8] = b"YSFPN0CALL    ";
    const BM_POLL: &[u8] = b"YSFPBM        ";

    fn cfg() -> Config {
        let t = include_str!("../YSFBMDirect.conf.example")
            .replace("CALLSIGN", "IS0EIR")
            .replace("PASSWORD", "secret");
        config::parse(&t).unwrap()
    }

    fn at(s: f64) -> Instant {
        *T0 + Duration::from_secs_f64(s)
    }

    fn cs(s: &str) -> Callsign {
        Callsign::new(s).unwrap()
    }

    fn salt_ack() -> Vec<u8> {
        let mut d = b"YSFACKBM        ".to_vec();
        d.extend([1, 2, 3, 4]);
        d
    }

    fn unlink() -> Vec<u8> {
        encode(&BmPacket::Unlink {
            callsign: cs("IS0EIR"),
        })
    }

    fn logged_in() -> Gateway {
        let mut g = Gateway::new(cfg(), at(0.0));
        g.on_ysf(POLL, at(0.0));
        g.on_bm(&salt_ack(), at(0.0));
        assert!(g.is_logged_in());
        g
    }

    #[test]
    fn first_poll_sends_login_then_poll() {
        let mut g = Gateway::new(cfg(), at(0.0));
        assert_eq!(
            g.on_ysf(POLL, at(0.0)),
            vec![
                Out::ToBm(b"YSFLIS0EIR    ".to_vec()),
                Out::ToBm(POLL.to_vec())
            ]
        );
        assert!(!g.is_logged_in());
    }

    #[test]
    fn salt_sends_challenge_and_group() {
        let mut g = Gateway::new(cfg(), at(0.0));
        g.on_ysf(POLL, at(0.0));
        let challenge = encode(&Packet::Ext(Brandmeister::challenge(
            cs("IS0EIR"),
            [1, 2, 3, 4],
            "secret",
        )));
        assert_eq!(
            g.on_bm(&salt_ack(), at(0.5)),
            vec![
                Out::ToBm(challenge),
                Out::ToBm(b"YSFOIS0EIR    group=91".to_vec())
            ]
        );
        assert!(g.is_logged_in());
    }

    #[test]
    fn salt_ignored_when_not_waiting() {
        let mut g = Gateway::new(cfg(), at(0.0));
        assert_eq!(g.on_bm(&salt_ack(), at(0.0)), vec![]);
        assert!(!g.is_logged_in());
    }

    #[test]
    fn no_salt_in_10s_disconnects_and_waits_10s() {
        let mut g = Gateway::new(cfg(), at(0.0));
        g.on_ysf(POLL, at(0.0));
        assert_eq!(g.on_tick(at(9.9)), vec![]);
        assert_eq!(g.on_tick(at(10.1)), vec![]);
        assert_eq!(g.on_bm(&salt_ack(), at(10.2)), vec![]);
        assert_eq!(g.on_ysf(POLL, at(15.0)), vec![Out::ToBm(POLL.to_vec())]);
        assert_eq!(
            g.on_ysf(POLL, at(20.2)),
            vec![
                Out::ToBm(b"YSFLIS0EIR    ".to_vec()),
                Out::ToBm(POLL.to_vec())
            ]
        );
    }

    #[test]
    fn nak_disconnects() {
        let mut g = logged_in();
        assert_eq!(g.on_bm(b"YSFNAK", at(1.0)), vec![]);
        assert!(!g.is_logged_in());
        assert_eq!(g.on_ysf(POLL, at(5.0)), vec![Out::ToBm(POLL.to_vec())]);
        assert_eq!(
            g.on_ysf(POLL, at(11.0))[0],
            Out::ToBm(b"YSFLIS0EIR    ".to_vec())
        );
    }

    #[test]
    fn bm_poll_forwarded_to_ysf() {
        let mut g = logged_in();
        assert_eq!(
            g.on_bm(BM_POLL, at(1.0)),
            vec![Out::ToYsf(BM_POLL.to_vec())]
        );
    }

    #[test]
    fn eleven_unanswered_polls_relogin() {
        let mut g = logged_in();
        for i in 1..=10 {
            assert_eq!(g.on_ysf(POLL, at(i as f64)), vec![Out::ToBm(POLL.to_vec())]);
        }
        assert_eq!(g.on_ysf(POLL, at(11.0)), vec![]);
        assert!(!g.is_logged_in());
        assert_eq!(
            g.on_ysf(POLL, at(12.0))[0],
            Out::ToBm(b"YSFLIS0EIR    ".to_vec())
        );
    }

    #[test]
    fn answered_polls_keep_login() {
        let mut g = logged_in();
        for i in 1..=20 {
            g.on_ysf(POLL, at(i as f64));
            g.on_bm(BM_POLL, at(i as f64));
        }
        assert!(g.is_logged_in());
    }

    #[test]
    fn ping_ttl_logs_out() {
        let mut g = logged_in();
        assert_eq!(g.on_tick(at(29.9)), vec![]);
        assert_eq!(
            g.on_tick(at(30.1)),
            vec![Out::ToBm(unlink()), Out::ToBm(unlink())]
        );
        assert!(!g.is_logged_in());
    }

    #[test]
    fn no_logout_right_after_login() {
        let mut g = Gateway::new(cfg(), at(0.0));
        g.on_ysf(POLL, at(20.0));
        g.on_bm(&salt_ack(), at(20.0));
        assert_eq!(g.on_tick(at(30.0)), vec![]);
        assert!(g.is_logged_in());
    }

    #[test]
    fn ysfu_from_ysf_disconnects_and_forwards() {
        let mut g = logged_in();
        let u = b"YSFUN0CALL    ";
        assert_eq!(g.on_ysf(u, at(1.0)), vec![Out::ToBm(u.to_vec())]);
        assert!(!g.is_logged_in());
    }

    #[test]
    fn ysfo_from_ysf_dropped() {
        let mut g = logged_in();
        assert_eq!(g.on_ysf(b"YSFON0CALL    hello", at(1.0)), vec![]);
    }

    #[test]
    fn unparsable_forwarded_both_ways() {
        let mut g = logged_in();
        assert_eq!(
            g.on_ysf(b"YSFIxxxx", at(1.0)),
            vec![Out::ToBm(b"YSFIxxxx".to_vec())]
        );
        assert_eq!(
            g.on_bm(b"YSFD-short", at(1.0)),
            vec![Out::ToYsf(b"YSFD-short".to_vec())]
        );
        assert_eq!(g.on_bm(b"YS", at(1.0)), vec![Out::ToYsf(b"YS".to_vec())]);
        assert_eq!(
            g.on_bm(b"YSFPBM", at(1.0)),
            vec![Out::ToYsf(b"YSFPBM".to_vec())]
        );
    }

    #[test]
    fn empty_datagram_ignored() {
        let mut g = logged_in();
        assert_eq!(g.on_ysf(b"", at(1.0)), vec![]);
        assert_eq!(g.on_bm(b"", at(1.0)), vec![]);
    }

    #[test]
    fn plain_ack_ignored() {
        let mut g = logged_in();
        assert_eq!(g.on_bm(b"YSFACK", at(1.0)), vec![]);
    }

    #[test]
    fn shutdown_logs_out_only_when_logged_in() {
        let mut g = Gateway::new(cfg(), at(0.0));
        assert_eq!(g.on_shutdown(), vec![]);
        let mut g = logged_in();
        assert_eq!(
            g.on_shutdown(),
            vec![Out::ToBm(unlink()), Out::ToBm(unlink())]
        );
    }
}
