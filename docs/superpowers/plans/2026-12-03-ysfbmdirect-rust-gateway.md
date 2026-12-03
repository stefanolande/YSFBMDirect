# YSFBMDirect Rust Gateway Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace the Python YSFBMDirect gateway with one static Rust binary that has the same features, the same config file and the fixes listed in the spec.

**Architecture:** A `Gateway` struct with no I/O holds all state. Its methods take a datagram (or a tick) and an `Instant`, and return the datagrams to send. `main.rs` is a thin tokio `current_thread` loop with `select!` on the two UDP sockets, a 100 ms interval and the signals. The `ysf` crate gives frames and core packets; the Brandmeister packets are an `ysf::Extension` in this crate.

**Tech Stack:** Rust 1.98 (edition 2024), `ysf` (git), `tokio`, `sha2`, `log`, `env_logger`. GitHub Actions with `cross` for the release binary.

**Spec:** `docs/superpowers/specs/2026-12-03-ysfbmdirect-rust-gateway-design.md` (read it before each task; this plan does not repeat its behaviour tables).

## Global Constraints

- Edition 2024, `rust-version = "1.98"`, `license = "GPL-3.0-or-later"`, package name `ysfbmdirect`, binary name `ysfbmdirect`.
- Dependencies, and nothing more: `ysf = { git = "https://github.com/stefanolande/ysf", tag = "v0.1.0", features = ["std"] }`, `tokio` (features `rt`, `net`, `time`, `macros`, `signal`), `sha2`, `log`, `env_logger`.
- Release profile: `opt-level = "z"`, `lto = true`, `codegen-units = 1`, `panic = "abort"`, `strip = true`.
- Release target: `arm-unknown-linux-musleabihf`; release asset name `ysfbmdirect-arm`.
- Constants: salt timeout 10 s, login retry wait 10 s, ping TTL 30 s, max unanswered pings 10, `YSFU` sent 2 times on logout, tail idle limit 1 s, tick 100 ms, receive buffer 1024 bytes, TG-change transmission = 16 header frames + 1 terminator.
- Keep: config file format, `/opt/YSFBMDirect`, `ysfbmdirect.service` name, log file `/var/log/pi-star/YSFBMDirect.log`, YSFHosts line `01234;YSF-BM;YSF-BM;127.0.0.1;42002;001`.
- No Claude/AI attribution in commits, PRs, code or docs. Docs and comments in ASD-STE100 Simplified Technical English.
- `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings` pass at the end of every task.

## Review Focus

- A config file with CRLF line endings, or trailing spaces after values, must parse the same as a clean file (pi-star users edit with many editors). Test in Task 1.
- A callsign longer than 10 bytes in the config gives a clear error, not a panic. Test in Task 1.
- An empty datagram, or one shorter than 4 bytes, from either side must not panic and is forwarded without change (Python skips empty ones; drop only empty). Test in Task 3.
- With `show_dgid_callsign`, a long source (`"91/IU4QTF-12"`) is cut to 10 bytes, not a panic. Test in Task 5.
- YSFGateway restarts and comes back from a new source port: `ToYsf` datagrams go to the new address. Checked in the Task 6 smoke test.

---

### Task 1: Crate skeleton and config reader

**Files:**
- Create: `Cargo.toml`, `src/main.rs` (stub), `src/config.rs`
- Modify: `.gitignore` (add `/target`)

**Interfaces:**
- Produces (in `src/config.rs`):
  ```rust
  pub struct Config {
      pub callsign: ysf::Callsign,
      pub bm_password: String,
      pub server: std::net::SocketAddr,   // server_ip + bm_port
      pub ysf_port: u16,
      pub default_tg: u32,
      pub default_dg_id: u8,              // the DG-ID that maps to default_tg
      pub back_to_default: std::time::Duration,   // 0 = off
      pub show_dgid_callsign: bool,
      pub silence_period: std::time::Duration,    // 0 = off
      pub dgid_to_tg: std::collections::BTreeMap<u8, u32>,
      pub log_level: log::LevelFilter,
  }
  pub fn parse(text: &str) -> Result<Config, String>;
  pub fn load(path: &std::path::Path) -> Result<Config, String>;
  ```
  Derive `Debug, Clone`. Error strings name the section and the key, for example `"[CONNECTION] bm_port: invalid number"`.

- [ ] **Step 1: Prerequisite — the `ysf` tag.** The `ysf` repo must have the tag `v0.1.0` on commit `ab40cebb9892b87ba579324c9c96f51741ee2020` (already on `origin/main`). Pushing a tag is outward-facing: ask the owner before you run `git -C ~/personal-projects/ysf tag -a v0.1.0 -m "v0.1.0" ab40ceb && git -C ~/personal-projects/ysf push origin v0.1.0`. If the owner says no, use `rev = "ab40cebb9892b87ba579324c9c96f51741ee2020"` in place of `tag`.

- [ ] **Step 2: Create `Cargo.toml`** with the values in Global Constraints, `src/main.rs` with `mod config; fn main() {}`, and add `/target` to `.gitignore`. Run `cargo build`. Expected: it compiles (warnings about unused code are OK in this task only).

- [ ] **Step 3: Write the failing tests** in `src/config.rs` (`#[cfg(test)] mod tests`):

```rust
const EXAMPLE: &str = include_str!("../YSFBMDirect.conf.example");
const ITALY: &str = include_str!("../YSFBMDirect.conf.example-italy");

#[test] fn example_parses() {
    let c = parse(EXAMPLE).unwrap();
    assert_eq!(c.callsign, ysf::Callsign::new("CALLSIGN").unwrap());
    assert_eq!(c.server, "80.211.95.98:42001".parse().unwrap());
    assert_eq!(c.ysf_port, 42002);
    assert_eq!((c.default_tg, c.default_dg_id), (91, 91));
    assert_eq!(c.back_to_default, Duration::from_secs(600));
    assert!(c.show_dgid_callsign);
    assert_eq!(c.silence_period, Duration::from_secs(30));
    assert_eq!(c.log_level, LevelFilter::Info);
}
#[test] fn italy_parses() {
    let c = parse(ITALY).unwrap();
    assert_eq!(c.dgid_to_tg.len(), 58);
    assert_eq!(c.dgid_to_tg[&1], 22201);
    assert_eq!((c.default_tg, c.default_dg_id), (2231, 31));
}
#[test] fn crlf_and_trailing_spaces() { /* EXAMPLE with "\n" → "  \r\n": same Config fields as example_parses */ }
#[test] fn equals_separator_and_semicolon_comment() { /* "bm_port = 42001" and "; comment" lines parse */ }
#[test] fn optional_keys_default() { /* remove show_dgid_callsign and tg_change_silence_period: false and 0 */ }
#[test] fn percent_percent_becomes_percent() { /* bm_password: a%%b → "a%b"; a%b stays "a%b" */ }
#[test] fn duplicate_tg_is_error() { /* 91: 91 and 92: 91 → Err containing "DGID-TO-TG" */ }
#[test] fn default_tg_not_mapped_is_error() { /* default_tg: 5 → Err containing "default_tg" */ }
#[test] fn missing_key_is_error() { /* no bm_port → Err containing "[CONNECTION] bm_port" */ }
#[test] fn dgid_above_127_is_error() { /* 128: 1234 → Err */ }
#[test] fn long_callsign_is_error() { /* callsign: ABCDEFGHIJK → Err containing "callsign" */ }
#[test] fn log_levels() { /* WARNING→Warn, warn→Warn, CRITICAL→Error, debug→Debug */ }
```

Write each commented test as real code that edits the `EXAMPLE` text with `replace` and asserts what the comment says.

- [ ] **Step 4: Run** `cargo test config`. Expected: FAIL (`parse` not defined).

- [ ] **Step 5: Implement `parse` and `load`.** Rules are in the spec section "Config": first `:` or `=` is the separator, keys trimmed and lower-cased, values trimmed (this also removes `\r`), full-line `#`/`;` comments, case-sensitive section names, `%%` → `%`. Keep the reader to one small function that returns `BTreeMap<String, Vec<(String, String)>>` (section → ordered pairs), then build `Config` from it.

- [ ] **Step 6: Run** `cargo test config`. Expected: all PASS. Run fmt and clippy.

- [ ] **Step 7: Commit**

```bash
git add Cargo.toml Cargo.lock .gitignore src/main.rs src/config.rs
git commit -m "feat: crate skeleton and config reader"
```

### Task 2: Brandmeister extension

**Files:**
- Create: `src/brandmeister.rs`
- Modify: `src/main.rs` (add `mod brandmeister;`)

**Interfaces:**
- Consumes: `ysf::{Callsign, Extension, Packet, ParseError, WriteError}`.
- Produces:
  ```rust
  #[derive(Debug, Clone, PartialEq, Eq)]
  pub enum Brandmeister {
      Login { callsign: Callsign },
      AckSalt { salt: [u8; 4] },
      Ack,
      Nak,
      Challenge { callsign: Callsign, hash: [u8; 32] },
  }
  impl Brandmeister { pub fn challenge(callsign: Callsign, salt: [u8; 4], password: &str) -> Self; }
  impl<'a> Extension<'a> for Brandmeister { … }
  pub type BmPacket<'a> = Packet<'a, Brandmeister>;
  pub fn encode(p: &BmPacket) -> Vec<u8>;            // write into a 200-byte buffer, truncate; panics never (all our packets fit)
  pub fn set_group(callsign: Callsign, tg: u32) -> Vec<u8>; // YSFO "group=<tg>", no padding
  ```

- [ ] **Step 1: Write the failing tests:**

```rust
fn cs(s: &str) -> Callsign { Callsign::new(s).unwrap() }

#[test] fn login_bytes() {
    assert_eq!(encode(&Packet::Ext(Brandmeister::Login { callsign: cs("IS0EIR") })), b"YSFLIS0EIR    ");
}
#[test] fn challenge_hash() {
    let p = Brandmeister::challenge(cs("IS0EIR"), [1, 2, 3, 4], "secret");
    let b = encode(&Packet::Ext(p));
    assert_eq!(b.len(), 46);
    assert_eq!(&b[..14], b"YSFKIS0EIR    ");
    assert_eq!(hex(&b[14..]), "307d90cdb5884533375959fba551782b1d36a4b4b0445d0104dc63a5ecdcf333");
}
#[test] fn ack_with_salt() {
    let mut d = b"YSFACKIS0EIR    ".to_vec(); d.extend([9, 8, 7, 6]);
    assert_eq!(BmPacket::parse(&d).unwrap(), Packet::Ext(Brandmeister::AckSalt { salt: [9, 8, 7, 6] }));
}
#[test] fn plain_ack() { assert_eq!(BmPacket::parse(b"YSFACK").unwrap(), Packet::Ext(Brandmeister::Ack)); }
#[test] fn nak_ignores_tail() { assert_eq!(BmPacket::parse(b"YSFNAKxyz").unwrap(), Packet::Ext(Brandmeister::Nak)); }
#[test] fn core_tags_pass_through() {
    assert!(matches!(BmPacket::parse(b"YSFPIS0EIR    ").unwrap(), Packet::Poll { .. }));
}
#[test] fn tag_only_at_offset_0() { assert!(BmPacket::parse(b"XXXXYSFNAK").is_err()); }
#[test] fn group_packet() { assert_eq!(set_group(cs("IS0EIR"), 2231), b"YSFOIS0EIR    group=2231"); }
#[test] fn ext_round_trip() { /* parse(encode(x)) == x for Login and Challenge */ }
```

`hex` is a 1-line test helper.

- [ ] **Step 2: Run** `cargo test brandmeister`. Expected: FAIL.

- [ ] **Step 3: Implement.** `parse` matches the prefix at offset 0 in this order: `YSFACK` (20 bytes → `AckSalt` with bytes 16..20, any other length → `Ack`), `YSFNAK`, `YSFL` (exactly 14 bytes, else `Some(Err(BadLength/TooShort))`), `YSFK` (exactly 46 bytes); else `None`. `challenge` uses `sha2::Sha256` on `salt ‖ password`.

- [ ] **Step 4: Run** `cargo test brandmeister`. Expected: PASS. fmt, clippy.

- [ ] **Step 5: Commit** `git add src/brandmeister.rs src/main.rs && git commit -m "feat: Brandmeister YSF Direct packets"`

### Task 3: Gateway — login, polls, forwarding, shutdown

**Files:**
- Create: `src/gateway.rs`
- Modify: `src/main.rs` (add `mod gateway;`)

**Interfaces:**
- Consumes: `Config` (Task 1), `BmPacket`, `Brandmeister`, `encode`, `set_group` (Task 2).
- Produces:
  ```rust
  #[derive(Debug, Clone, PartialEq, Eq)]
  pub enum Out { ToYsf(Vec<u8>), ToBm(Vec<u8>) }
  pub struct Gateway { … }
  impl Gateway {
      pub fn new(cfg: Config, now: Instant) -> Self;
      pub fn on_ysf(&mut self, dgram: &[u8], now: Instant) -> Vec<Out>;
      pub fn on_bm(&mut self, dgram: &[u8], now: Instant) -> Vec<Out>;
      pub fn on_tick(&mut self, now: Instant) -> Vec<Out>;
      pub fn on_shutdown(&mut self) -> Vec<Out>;
      pub fn is_logged_in(&self) -> bool;   // for tests and logs
  }
  ```
  State and rules: spec section "Gateway state machine". In this task `YSFD` from YSFGateway is forwarded to BM without the DG-ID logic, and `YSFD` from BM is forwarded without the DG-ID rewrite (Task 5 adds both).

- [ ] **Step 1: Write test helpers** in `gateway.rs` tests: `fn cfg() -> Config` (= `config::parse` of the example text with callsign `IS0EIR`, password `secret`, DGID-TO-TG `91: 91`, `92: 92`), `fn t0() -> Instant`, `fn at(s: f64) -> Instant`, `const POLL: &[u8] = b"YSFPN0CALL    ";`, `fn salt_ack() -> Vec<u8>` (`YSFACK` + 10 bytes + `[1,2,3,4]`), `fn logged_in() -> Gateway` (new → POLL → salt_ack).

- [ ] **Step 2: Write the failing tests:**

```rust
#[test] fn first_poll_sends_login_then_poll() {
    let mut g = Gateway::new(cfg(), t0());
    assert_eq!(g.on_ysf(POLL, at(0.0)), vec![Out::ToBm(b"YSFLIS0EIR    ".to_vec()), Out::ToBm(POLL.to_vec())]);
}
#[test] fn salt_sends_challenge_and_group() {
    // after POLL: on_bm(salt_ack) == [ToBm(46-byte YSFK…), ToBm(b"YSFOIS0EIR    group=91")], is_logged_in()
}
#[test] fn no_salt_in_10s_disconnects_and_waits_10s() {
    // POLL at 0; on_tick(10.1) → Disconnected; POLL at 15 → only ToBm(POLL) (no YSFL); POLL at 20.2 → YSFL again
}
#[test] fn nak_disconnects() { /* logged_in(); on_bm(b"YSFNAK") == []; !is_logged_in() */ }
#[test] fn relogin_sends_current_tg() { /* needs Task 5 — add it there */ }
#[test] fn bm_poll_forwarded_to_ysf() { /* logged_in(); on_bm(b"YSFPBM        ") == [ToYsf(same)] */ }
#[test] fn eleven_unanswered_polls_relogin() {
    // logged_in(); 10 POLLs → each forwarded; 11th → [] and !is_logged_in(); next POLL (retry wait not set) → YSFL
}
#[test] fn ping_ttl_logs_out() { /* logged_in() at 0; on_tick(30.1) == [ToBm(YSFU…), ToBm(YSFU…)]; !is_logged_in() */ }
#[test] fn no_logout_right_after_login() { /* logged_in() at 0; on_tick(10.0) == [] (Python bug) */ }
#[test] fn ysfu_from_ysf_disconnects_and_forwards() { }
#[test] fn ysfo_from_ysf_dropped() { }
#[test] fn unparsable_forwarded_both_ways() {
    // on_ysf(b"YSFIxxxx") == [ToBm(b"YSFIxxxx")]; on_bm(b"YSFD-short") == [ToYsf(b"YSFD-short")]; on_bm(b"YS") == [ToYsf(b"YS")]
}
#[test] fn empty_datagram_ignored() { /* on_ysf(b"") == [] and on_bm(b"") == [] */ }
#[test] fn shutdown_logs_out_only_when_logged_in() { /* new: on_shutdown()==[]; logged_in(): 2× YSFU */ }
```

Write the commented tests as real code with these exact values. Remove the `relogin_sends_current_tg` stub here; Task 5 owns it.

- [ ] **Step 3: Run** `cargo test gateway`. Expected: FAIL.

- [ ] **Step 4: Implement** the login state (`Disconnected { since: Option<Instant> }`, `WaitingSalt { since }`, `LoggedIn`), the poll counter, `on_tick` (salt timeout, ping TTL), `on_shutdown`, and raw forwarding per the spec. Forward the original bytes; do not re-encode packets that are not changed.

- [ ] **Step 5: Run** `cargo test`. Expected: PASS. fmt, clippy.

- [ ] **Step 6: Commit** `git commit -m "feat: gateway login, polls and forwarding"` (add `src/gateway.rs src/main.rs`).

### Task 4: TG-change transmission

**Files:**
- Modify: `src/gateway.rs`

**Interfaces:**
- Produces: `pub fn tg_change_tx(callsign: Callsign, tg: u32, dg_id: u8) -> Vec<Vec<u8>>` (17 datagrams of 155 bytes).

- [ ] **Step 1: Write the failing test:**

```rust
#[test] fn tg_change_tx_frames() {
    let pkts = tg_change_tx(Callsign::new("IS0EIR").unwrap(), 2231, 31);
    assert_eq!(pkts.len(), 17);
    for (i, p) in pkts.iter().enumerate() {
        assert_eq!(p.len(), 155);
        let Packet::<NoExtension>::Data { gateway, source, dest, counter, end, frame } = Packet::parse(p).unwrap() else { panic!() };
        assert_eq!((gateway.trimmed(), source.trimmed(), dest.trimmed()), (&b"IS0EIR"[..], &b"IS0EIR"[..], &b"ALL"[..]));
        assert_eq!((counter as usize, end), (i, i == 16));
        assert!(frame.has_sync());
        let f = frame.fich().unwrap();
        assert_eq!((f.dg_id(), f.dt(), f.cm()), (31, Dt::VdMode2, Cm::Group1));
        assert_eq!(f.fi(), if i == 16 { Fi::Terminator } else { Fi::Header });
        let h = payload::read_header(&frame).unwrap();
        assert_eq!((h.dest.trimmed(), h.source.trimmed()), (&b"ALL"[..], &b"TG2231"[..]));
        assert_eq!((h.downlink.trimmed(), h.uplink.trimmed()), (&b"TG2231"[..], &b"TG2231"[..]));
    }
}
```

- [ ] **Step 2: Run** `cargo test tg_change_tx`. Expected: FAIL.

- [ ] **Step 3: Implement.** Set FI, DT, CM, FN = 0 and DG-ID as above. For CS, FT, MR, BN, BT, VoIP: read how G4KLX builds a header frame in YSFClients `b709e418f21000ebbad0b9599ff0158a7b216137` (`YSFGateway/WiresX.cpp`, `createReply`/`sendHeader`-style code) or use a capture from the owner. Write the source of the values in a comment.

- [ ] **Step 4: Run** `cargo test`. Expected: PASS. fmt, clippy.

- [ ] **Step 5: Commit** `git commit -m "feat: TG-change transmission built with ysf"`

### Task 5: Gateway — DG-ID to TG, drop tail, back to default, DG-ID in callsign

**Files:**
- Modify: `src/gateway.rs`

**Interfaces:**
- Consumes: `tg_change_tx` (Task 4), the Task 3 `Gateway`.
- Rules: spec sections "DG-ID and TG change", "Timer", and the `YSFD` line of "From Brandmeister".

- [ ] **Step 1: Write a test helper** `fn ysfd(dg_id: u8, dt: Dt, fn_: u8, end: bool) -> Vec<u8>`: a 155-byte `Packet::<NoExtension>::Data` with gateway/source `N0CALL`, dest `ALL`, a `Frame::new()` with that FICH. For the BM side, `fn bm_vd2_fn1(source: &str) -> Vec<u8>` (VD mode 2, FN 1, source field = `source`).

- [ ] **Step 2: Write the failing tests:**

```rust
#[test] fn dgid_change_sends_group_and_drops_frame() {
    // logged_in() at 0; on_ysf(ysfd(92, VdMode2, 0, false), at(1.0)) == [ToBm(set_group(IS0EIR, 92))]
}
#[test] fn whole_tg_change_transmission_dropped_then_ack_after_end() {
    // after the change frame: 50 frames ysfd(92,…,false) at 1.1, 1.2, … → each == []
    // ysfd(92,…,true) → 17 ToYsf, equal to tg_change_tx(IS0EIR, 92, 92)
    // next frame ysfd(92,…,false) at +0.1 → [ToBm(that frame)]
}
#[test] fn lost_end_frame_ack_after_1s_idle() {
    // change at 1.0, one dropped frame at 1.1; on_tick(2.0) == []; on_tick(2.2) == 17 ToYsf
}
#[test] fn change_frame_with_end_acks_at_once() { /* ysfd(92,…,true) → [ToBm(group), 17× ToYsf] */ }
#[test] fn silence_period_blocks_change() {
    // frame dg 91 at 1.0 (forwarded); frame dg 92 at 10.0 → [ToBm(frame)] (forwarded, no group); dg 92 at 41.0 → group change
}
#[test] fn unmapped_dgid_forwarded() { /* ysfd(50,…) → [ToBm(frame)] */ }
#[test] fn wiresx_data_dropped() { /* ysfd(0, DataFrMode,…) and ysfd(127, DataFrMode,…) → [] ; ysfd(0, VdMode2,…) forwarded */ }
#[test] fn no_change_when_logged_out() { /* new gateway, ysfd(92,…) → [ToBm(frame)] */ }
#[test] fn bad_fich_forwarded() { /* frame with zero FICH bytes → [ToBm(frame)] */ }
#[test] fn back_to_default() {
    // change to 92 at 1.0 (+end); on_tick(1.0 + 600.0) == []; on_tick(601.2) == [ToBm(set_group(91)), 17× tg_change_tx(_, 91, 91)]
}
#[test] fn back_to_default_off_when_zero() { /* back_to_default_time: 0 → never */ }
#[test] fn relogin_sends_current_tg() {
    // change to 92; on_bm(b"YSFNAK"); POLL at +10.1 → YSFL; salt_ack → [YSFK, set_group(92)]
}
#[test] fn show_dgid_rewrites_source_dch() {
    // logged_in(); g.on_bm(&bm_vd2_fn1("IS0EIR"), _) → one ToYsf; parse it: payload::read_vd2_dch == Some(*b"91/IS0EIR ")
}
#[test] fn show_dgid_cuts_to_10_bytes() { /* source "IU4QTF-12" → b"91/IU4QTF-" */ }
#[test] fn show_dgid_other_frames_unchanged() { /* FN 0 VD2 frame and a VD1 frame → ToYsf with the same bytes */ }
#[test] fn show_dgid_off() { /* show_dgid_callsign: false → same bytes */ }
```

Write the commented tests as real code with these exact values.

- [ ] **Step 3: Run** `cargo test gateway`. Expected: the new tests FAIL.

- [ ] **Step 4: Implement** `drop_tail: Option<Instant>` (time of the last dropped frame), the six steps of the spec, the tail and back-to-default checks in `on_tick`, and the BM-side DCH rewrite. Also make the salt handler send `set_group(cur_tg)`.

- [ ] **Step 5: Run** `cargo test`. Expected: all PASS. fmt, clippy.

- [ ] **Step 6: Commit** `git commit -m "feat: DG-ID to TG switching, back to default, DG-ID in callsign"`

### Task 6: Main loop

**Files:**
- Modify: `src/main.rs`

**Interfaces:**
- Consumes: `config::load`, `Gateway`, `Out`.

- [ ] **Step 1: Implement `main`** per the spec section "Main loop": `#[tokio::main(flavor = "current_thread")]`; config path = `std::env::args().nth(1)` or `YSFBMDirect.conf`; config error → `eprintln!` + `std::process::exit(1)`; `env_logger::Builder::new().filter_level(cfg.log_level).init()`; BM socket bind `0.0.0.0:0` + `connect(cfg.server)`; YSF socket bind `0.0.0.0:ysf_port`; `ysf_addr: Option<SocketAddr>` = source of the last YSF datagram; `tokio::time::interval(100 ms)` with `MissedTickBehavior::Skip`; `tokio::signal::unix::signal` for SIGINT and SIGTERM → send `on_shutdown()` output, then return. Every recv/send error: `log::warn!` and continue. Log every `Out` at debug level.

- [ ] **Step 2: Smoke test.** Make a test config in the scratch dir with `server_ip: 127.0.0.1`, `bm_port: 42101`, `ysf_port: 42102`, `loglevel: DEBUG`. Start a fake BM with `nc -ul 42101`. Run `cargo run -- <conf>`. Send a poll: `printf 'YSFPN0CALL    ' | nc -u -w1 127.0.0.1 42102`. Expected: `nc` prints `YSFLIS0EIR    YSFPN0CALL    `. Send the poll again from another source port (a new `nc`), then type `YSFPBM        ` in the fake BM: the gateway logs a `ToYsf` to the new port. Press Ctrl-C on the gateway while not logged in: it exits with code 0. Write the result in the commit message body.

- [ ] **Step 3: Check the size:** `cargo build --release && ls -l target/release/ysfbmdirect`. Write the size in the commit message.

- [ ] **Step 4: Commit** `git commit -m "feat: tokio main loop"`

### Task 7: Release, install, service, docs; remove Python

**Files:**
- Create: `.github/workflows/ci.yml`, `.github/workflows/release.yml`
- Modify: `install.sh`, `ysfbmdirect.service`, `README.md`
- Delete: `YSFBMDirect.py`, `utils.py`, `ysfd_protocol.py`, `ysf/`, `requirements.txt`

- [ ] **Step 1: Tag the Python version** on the commit before Task 1: `git tag python-final 76f834b`. Do not push tags or branches; the owner pushes.

- [ ] **Step 2: CI workflow** (push, PR): `dtolnay/rust-toolchain@stable` with rustfmt and clippy; `cargo fmt --check`; `cargo clippy --all-targets -- -D warnings`; `cargo test`.

- [ ] **Step 3: Release workflow** (on tags `v*`): install `cross` (`cargo install cross --locked`), `cross build --release --target arm-unknown-linux-musleabihf`, copy `target/arm-unknown-linux-musleabihf/release/ysfbmdirect` to `ysfbmdirect-arm`, attach with `softprops/action-gh-release@v2` (permission `contents: write`).

- [ ] **Step 4: Service file:** only change `ExecStart=/opt/YSFBMDirect/ysfbmdirect`.

- [ ] **Step 5: `install.sh`** per the spec section "Release and install": download to `mktemp -d` the binary from `https://github.com/stefanolande/YSFBMDirect/releases/latest/download/ysfbmdirect-arm` and the example config and service file from `https://raw.githubusercontent.com/stefanolande/YSFBMDirect/master/…`; `curl -fsSL` and exit on any failure before you touch `/opt`; stop the service if `systemctl cat ysfbmdirect.service` succeeds; keep an existing `/opt/YSFBMDirect/YSFBMDirect.conf` (copy it to the temp dir) and skip the questions; else ask callsign and password and offer the editor, as today; `rm -rf /opt/YSFBMDirect`, recreate it with the binary (`chmod 755`), config and service file; then systemd and the YSFHosts entry as today. Run `bash -n install.sh` and `shellcheck install.sh` if it is installed. Expected: no errors.

- [ ] **Step 6: README:** remove Python and `git clone` from "Manual Installation"; manual install = download the release binary + example config + service file. Add an "Upgrade" section: run the same install command again; the config is kept. Add a "Build from source" section (`cargo build --release`, and `cross build --release --target arm-unknown-linux-musleabihf`). Keep all other sections.

- [ ] **Step 7: Delete the Python files** listed above. Run `cargo test`, fmt, clippy. Expected: PASS.

- [ ] **Step 8: Commit** `git commit -m "build: release binary, installer and service for the Rust gateway; remove Python"`

- [ ] **Step 9: Owner manual test** (not for an agent): push, tag `v0.1.0` in this repo, install on pi-star, and check with a real radio: login, TG change by DG-ID with the `TG<tg>` display, back to default, the DG-ID in the caller name, and the upgrade with an existing config. If the `TG<tg>` display fails, pace the 17 packets at 100 ms (spec, "TG-change transmission").
