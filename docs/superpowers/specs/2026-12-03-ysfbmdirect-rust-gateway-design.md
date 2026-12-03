# YSFBMDirect gateway in Rust — design

Status: draft, 2026-12-03. Builder check done; the owner chose to drop the whole TG-change transmission.
Date: 2026-12-03

## Intent and why

YSFBMDirect is a bridge between YSFGateway (pi-star) and Brandmeister "YSF Direct". The owner rewrites it in Rust for two reasons:

1. **Learning Rust.**
2. **A smaller and easier install on pi-star.** Today the install needs Python 3 and a git clone. After the rewrite, `install.sh` downloads one static binary.

The YSF coding and the core network packets come from the owner's `ysf` crate (github.com/stefanolande/ysf, local `~/personal-projects/ysf`). Its design is in `docs/superpowers/specs/2026-12-03-ysf-rust-library-design.md`.

## Goals

- Port the current behaviour (listed in "Behaviour" below) to one Rust binary.
- Fix the known Python bugs and add the robustness fixes that the new structure gives for free (see "Changes from the Python gateway").
- Keep the config file format, so that current users keep their `YSFBMDirect.conf`.
- Keep the service name, the install directory (`/opt/YSFBMDirect`), the log file and the YSFHosts entry.
- One release binary for all pi-star hardware.

## Non-goals

- New features (other than the free improvements in this document).
- Support for platforms other than pi-star. The binary builds on desktop for development, but no release is made for it.
- A YSF reflector or a multi-client gateway. There is one YSFGateway client.
- Wires-X, APRS, GPS.

## Anti-goals (failure even if it works)

- A current user must edit the config file after the upgrade.
- Logic that only real sockets and real time can test.
- Shared mutable state between tasks (`Arc<Mutex<…>>`, globals).

## Constraints

- **Library:** `ysf` as a git dependency, pinned to a tag (`v0.1.1`; it adds the `YsfPacket` alias for `Packet<NoExtension>`), with the `std` feature. The crate needs Rust 1.98, edition 2024.
- **Licence:** the repo is GPL-3.0. `ysf` is GPL-2.0-or-later, so it is compatible. `Cargo.toml` says `license = "GPL-3.0-or-later"`.
- **Runtime:** tokio, `current_thread` runtime. One task with `select!` on the two UDP sockets, a timer and the signals. (Owner decision.)
- **Brandmeister packets** are an `Extension` of `ysf::Packet` in this crate, not in the library. (Owner decision.)
- **Target:** `arm-unknown-linux-musleabihf` (ARMv6, static). It runs on all Raspberry Pi models that pi-star supports (ARMv6 code runs on ARMv7 and on 64-bit kernels with 32-bit support).
- **Small binary:** release profile with `opt-level = "z"`, `lto = true`, `codegen-units = 1`, `panic = "abort"`, `strip = true`. Dependencies: `ysf`, `tokio` (features `rt`, `net`, `time`, `macros`, `signal`), `sha2`, `log`, `env_logger`. Nothing more.
- No Claude/AI attribution in commits, PRs or files.

## Approaches

The main choice was where the gateway logic lives in relation to the sockets.

- **A. Logic core with no I/O, plus a thin tokio loop.** A `Gateway` struct holds all the state. Its methods take a datagram (or a tick) and the current time, and return the datagrams to send. `main` only does the I/O. Every behaviour has a fast unit test with fake times. Cost: approximately 30 lines for the output type. **Chosen by the owner.**
- **B. Logic in the `select!` arms.** Each arm parses and calls `send` directly. This is the shortest code and the closest to the Python code. But only real sockets and real time can test the timers (silence period, ping timeout, back-to-default), so in practice there are no tests.
- *Dropped:* one actor per socket with channels. It brings back the threads of the Python design and gives no benefit for two sockets.

## Design

### Files

```
Cargo.toml, Cargo.lock
src/main.rs        config path, logger, sockets, select! loop, signals
src/config.rs      INI reader + Config struct + validation
src/brandmeister.rs  the Brandmeister Extension (YSFL, YSFACK, YSFNAK, YSFK)
src/gateway.rs     Gateway state machine (no I/O)
install.sh, ysfbmdirect.service, YSFBMDirect.conf.example*, README.md
.github/workflows/ci.yml, .github/workflows/release.yml
```

Remove `YSFBMDirect.py`, `utils.py`, `ysfd_protocol.py`, `ysf/`, `requirements.txt` in the same change. Before the change, put the tag `python-final` on the current `master`. Add `/target` to `.gitignore`. Commit `Cargo.lock`.

### Config (`config.rs`)

A hand-written INI reader (approximately 40 lines). It must read what Python `configparser` reads in the two example files:

- `[SECTION]` headers. Section names are case-sensitive (as in Python).
- `key: value` and `key = value`. The first `:` or `=` is the separator. Keys are trimmed and lower-cased. Values are trimmed.
- Full-line comments that start with `#` or `;`. No inline comments (Python's default does not have them either).
- Blank lines.
- DG-ID keys such as `01` are parsed as integers (`01` → 1).
- `%%` in a value becomes `%` (Python `configparser` interpolation). A single `%` is kept as it is (Python gives an error). *My call:* a password with `%%` that works today keeps working.

Keys (same as today):

| Section | Key | Type | Required |
|---|---|---|---|
| `CONNECTION` | `callsign` | `ysf::Callsign` (ASCII, max 10) | yes |
| `CONNECTION` | `bm_password` | string | yes |
| `CONNECTION` | `server_ip` | IP address | yes |
| `CONNECTION` | `bm_port` | u16 | yes |
| `CONNECTION` | `ysf_port` | u16 | yes |
| `TG` | `default_tg` | u32 | yes |
| `TG` | `back_to_default_time` | minutes, u64; 0 = off | yes |
| `TG` | `show_dgid_callsign` | `true`/`false`, any case | no, default false |
| `TG` | `tg_change_silence_period` | seconds, u64; 0 = off | no, default 0 |
| `DGID-TO-TG` | `<dgid>: <tg>` | u8 (0..=127) → u32 | yes, at least one |
| `LOG` | `loglevel` | `DEBUG`/`INFO`/`WARNING`/`WARN`/`ERROR`/`CRITICAL`, any case | yes |

Validation (the program writes one clear error and exits with code 1):
- A missing required key, or a value that does not parse. The message names the section and the key.
- The same TG on two DG-IDs (as today).
- `default_tg` is not in `DGID-TO-TG`. (Python crashes with `KeyError`.)
- A DG-ID above 127 (the FICH field has 7 bits).

The config path is the first command-line argument. With no argument, it is `YSFBMDirect.conf` in the working directory (as today; the service sets `WorkingDirectory=/opt/YSFBMDirect`).

`CRITICAL` maps to `error`, `WARNING` to `warn`. The log format of `env_logger` (timestamp, level, message) goes to stderr. systemd appends it to `/var/log/pi-star/YSFBMDirect.log`, as today.

### Brandmeister extension (`brandmeister.rs`)

```rust
pub enum Brandmeister {
    Login { callsign: Callsign },                  // "YSFL" + callsign = 14 bytes, to BM
    AckSalt { salt: [u8; 4] },                     // "YSFACK", 20 bytes, salt = bytes 16..20, from BM
    Ack,                                           // "YSFACK", any other length, from BM
    Nak,                                           // "YSFNAK", from BM; bytes after the tag are ignored
    Challenge { callsign: Callsign, hash: [u8; 32] }, // "YSFK" + callsign + sha256(salt ‖ password) = 46 bytes, to BM
}
impl Extension<'_> for Brandmeister { … }
impl Brandmeister { pub fn challenge(callsign, salt, password) -> Self }
pub type BmPacket<'a> = ysf::Packet<'a, Brandmeister>;
```

- `parse` looks only at the tag at offset 0: `YSFACK`, `YSFNAK`, `YSFL`, `YSFK`. For any other tag it returns `None`, and the core types (`YSFP`, `YSFU`, `YSFD`, `YSFO`) are tried.
- The TG command is the core `Packet::Options` with the text `group=<tg>` and no padding (`write`, not `write_padded`), as the Python gateway sends it.
- Logout is the core `Packet::Unlink`.
- Bytes 6..16 of the 20-byte `YSFACK` are not used (probably the callsign). Do not give them a field.

### Gateway state machine (`gateway.rs`)

```rust
pub enum Out { ToYsf(Vec<u8>), ToBm(Vec<u8>) }

pub struct Gateway { /* config + state below */ }

impl Gateway {
    pub fn new(cfg: Config, now: Instant) -> Self; // `now` is the start time for back-to-default
    pub fn on_ysf(&mut self, dgram: &[u8], now: Instant) -> Vec<Out>;
    pub fn on_bm(&mut self, dgram: &[u8], now: Instant) -> Vec<Out>;
    pub fn on_tick(&mut self, now: Instant) -> Vec<Out>;
    pub fn on_shutdown(&mut self) -> Vec<Out>;
}
```

`main` keeps the YSFGateway address (the source of the last datagram from the YSF socket) and sends `ToYsf` datagrams there. Before the first YSF datagram there is no address, and `main` drops `ToYsf` datagrams. (Python would crash.)

State:
- `login`: `Disconnected { since: Option<Instant> }` | `WaitingSalt { since }` | `LoggedIn`.
- `cur_dg_id: u8`, `cur_tg: u32` (start: the default TG and its DG-ID).
- `last_rx: Option<Instant>`: time of the last YSFD from YSFGateway (local radio traffic).
- `last_ping: Instant`, `pings_unanswered: u32`.
- `drop_tail: Option<DropTail { last_frame: Instant }>`: set during a TG change. `last_frame` is the time of the last dropped frame.

Constants (same values as Python): salt timeout 10 s, ping TTL 30 s, max unanswered pings 10, logout sends `YSFU` 2 times. Tail idle limit 1 s (new). Tick period 100 ms.

#### From YSFGateway (`on_ysf`)

Parse with `BmPacket::parse`. If the parse fails (unknown tag, bad length), forward the original bytes to BM without change and log at debug level. This is the Python behaviour; it keeps the gateway working if a packet has a length that the library does not expect. *My call.*

- **`YSFP`:**
  - `LoggedIn`: `pings_unanswered += 1`, `last_ping = now`. If `pings_unanswered > 10`: log "logging in again due to a ping timeout", go to `Disconnected { since: None }`, and send nothing (as Python).
  - Otherwise (`Disconnected` and not in the retry wait, see below): send `YSFL`, go to `WaitingSalt { since: now }`.
  - In all cases except the `> 10` case, forward the original bytes to BM (Python forwards the poll after the login).
- **`YSFU`:** go to `Disconnected { since: None }`, forward the bytes to BM.
- **`YSFO`:** drop (as Python).
- **`YSFD`:** see "DG-ID and TG change".

#### From Brandmeister (`on_bm`)

- **`YSFACK` with salt**, in `WaitingSalt`: send `YSFK` (challenge), then `YSFO group=<cur_tg>`. Go to `LoggedIn`, `pings_unanswered = 0`, `last_ping = now`. In other states: ignore.
- **`YSFACK`** (plain): ignore.
- **`YSFNAK`:** log an error, go to `Disconnected { since: Some(now) }`. Do not forward.
- **`YSFP`:** if `LoggedIn` and `pings_unanswered > 0`, decrement. Forward to YSFGateway.
- **`YSFD`:** if `show_dgid_callsign` is on, and the FICH decodes, and `dch_content(dt, fn) == DchContent::Source` (VD mode 2, FN 1): write `"<cur_dg_id>/<source>"` (source = packet bytes 14..24, trimmed; the text cut to 10 bytes) with `payload::write_vd2_dch`, then write the packet again. Forward to YSFGateway.
- Other packets and parse failures: forward the original bytes to YSFGateway without change (Python behaviour), debug log. *My call:* if BM sends a poll reply with an unexpected length, it still reaches YSFGateway. Only a parsed `YSFP` decrements `pings_unanswered`.

#### DG-ID and TG change (`YSFD` from YSFGateway)

1. If `drop_tail` is set: drop the frame and set `last_frame = now`. If the frame has `end = true`, finish the TG change (step 5) now.
2. Decode the FICH. If it does not decode: set `last_rx = now` and forward the frame.
3. If `dt == Dt::DataFrMode` and DG-ID is 0 or 127: drop (Wires-X data; as Python).
4. If DG-ID ≠ `cur_dg_id`, and DG-ID is in the map, and `LoggedIn`, and (`last_rx` is `None` or `now - last_rx > silence period`):
   - log "changing TG to <tg> mapped from DG-ID <dg>",
   - send `YSFO group=<tg>` to BM, set `cur_dg_id`, `cur_tg`,
   - set `drop_tail = { last_frame: now }`, do not forward this frame.
   - If this frame has `end = true`, do step 5 at once.
5. Finish the TG change: clear `drop_tail`, send the TG-change transmission to YSFGateway, set `last_rx = now`.
6. Otherwise: set `last_rx = now` and forward the original bytes to BM.

`on_tick` also does step 5 when no frame arrived for 1 s (`now - last_frame > 1 s`). This covers a lost `end` frame.

**Owner decision:** the whole transmission that changes the TG is dropped, however long it is. Nothing from it goes to BM. A DG-ID change is a command, not speech: the user keys up, releases, sees `TG<tg>`, then talks. Reasons: it agrees with the README; a radio left on the wrong DG-ID by mistake loses one transmission and does not talk to a new TG without the user knowing; no clipped half-sentences on the new TG. The `TG<tg>` transmission always comes after the radio stops sending.

A dropped YSFD with a FICH that does not decode, or a non-YSFD packet, does not end `drop_tail`. Only step 1 handles YSFD packets while `drop_tail` is set.

#### TG-change transmission

It shows `TG<tg>` as the caller on the radio. It replaces the Python `send_tg_change_tx`.

- 16 header frames, then 1 terminator frame. 17 `YSFD` packets of 155 bytes, all built with `ysf::Packet::Data`.
- The 17 packets go out in one burst (one `Vec<Out>`), as Python sends its 16 frames today, and the `TG nnn` display works with that. *My call.* If the radio test shows a problem, pace them at one frame each 100 ms with a queue that `on_tick` empties.
- Network fields: gateway = own callsign, source = own callsign, dest = `ALL`. Counter 0, 1, 2, …; `end = true` only on the terminator.
- Frame: `Frame::new()` (sync), FICH set and encoded, payload with `payload::write_header(csd1, csd2)`. `csd1 = "ALL       " + "TG<tg>    "`, `csd2 = "TG<tg>    " + "TG<tg>    "` (each 10 bytes, space padded; same as Python).
- FICH: FI = Header (terminator: FI = Terminator), DT = VD mode 2, CM = Group1, FN = 0, DG-ID = the DG-ID of the new TG. Copy the other fields (CS, FT, MR, BN, BT, VoIP) from a header frame that a real Yaesu radio sends through MMDVMHost (a capture), or from G4KLX code that builds headers.

#### Timer (`on_tick`, every 100 ms)

- `drop_tail` and no frame for 1 s → step 5 above.
- `WaitingSalt` for more than 10 s → log a warning, go to `Disconnected { since: Some(now) }`.
- Back to default: `LoggedIn`, `cur_dg_id ≠ default DG-ID`, `back_to_default_time > 0`, and no YSFD from YSFGateway for that time (`last_rx`, or the start time if `None`) → log, send `YSFO group=<default_tg>`, set the default DG-ID and TG, send the TG-change transmission **for the default TG** (Python sends the DG-ID by mistake).
- Ping TTL: `LoggedIn` and `now - last_ping > 30 s` → log, send `YSFU` 2 times, go to `Disconnected { since: None }`.

**Login retry wait:** in `Disconnected { since: Some(t) }`, a `YSFP` from YSFGateway starts a new login only when `now - t ≥ 10 s`. YSFGateway polls every few seconds, so the polls drive the retry; no extra timer is needed.

#### Shutdown (`on_shutdown`)

On SIGINT or SIGTERM: if `LoggedIn`, return `YSFU` 2 times to BM. `main` sends them and exits with code 0.

### Main loop (`main.rs`)

1. Read the config path, read and validate the config (error → exit 1). Start the logger.
2. BM socket: bind `0.0.0.0:0`, `connect(server_ip:bm_port)`. YSF socket: bind `0.0.0.0:ysf_port`.
3. Log "Starting YSFBMDirect" and "Default TG <tg> mapped to DG-ID <dg>".
4. `loop { select! { ysf.recv_from, bm.recv, interval.tick (100 ms), sigint, sigterm } }`. Buffer 1024 bytes. Send each `Out`.
5. A receive or send error is logged and the loop continues. (A connected UDP socket can give `ConnectionRefused` after an ICMP error; this must not stop the gateway. Python stops, and systemd restarts it.)

### Changes from the Python gateway

Bugs fixed:
- The TG-change transmission has a correct sync, FICH, counter byte and 155-byte packets, and it ends with a terminator frame.
- Back-to-default sends the TG-change transmission for the TG, not for the DG-ID.
- Tags are read at offset 0, not searched in the packet.
- After a re-login, BM gets the current TG. (Python sends the default TG but keeps the old DG-ID, so the state and BM do not agree.)
- At login, `last_ping` is set. (Python can log out 10 s after the first login, because `last_ping_time` is still 0.)
- `default_tg` not in the map gives a clear error, not a crash.

Robustness (free with the new structure):
- The login does not block. No salt after 10 s, or a `YSFNAK`, sends the gateway back to `Disconnected`. The next poll after 10 s starts a new login.
- Network errors do not stop the process.
- No `ToYsf` datagram before the YSFGateway address is known.
- On SIGTERM the gateway logs out of BM.
- The whole TG-change transmission is dropped (until its `end` frame, or 1 s with no frame), not only a fixed 0.55 s. Python sends the rest of a long transmission to the new TG. The `TG<tg>` transmission comes after the radio stops sending. (Owner decision.)

### Tests

- `config.rs`: both example files parse. The Italy file gives 58 entries and DG-ID `01` → 22201. Errors: duplicate TG, `default_tg` not in the map, missing key, DG-ID 128.
- `brandmeister.rs`: parse and write of every packet. `YSFK` hash checked against a known `sha256` value (for example, computed with `python3 -c "import hashlib; …"` once and put in the test as a constant).
- `gateway.rs` (fake `Instant`s, no sockets):
  - login: poll → `YSFL`; salt → `YSFK` + `YSFO group=<default>`; no salt after 10 s → `Disconnected`, retry only after 10 s; `YSFNAK` → `Disconnected`.
  - TG change: a frame on a mapped DG-ID → `YSFO group=<tg>` to BM, the frame is not forwarded, the tail is dropped until `end`, then 17 `YSFD` packets to YSFGateway. Parse them back with `ysf`: the header decodes to `TG<tg>`, the FICH has the right DG-ID, the last packet has `end = true`.
  - long TG-change transmission: 50 frames after the change frame are all dropped; `TG<tg>` comes only after `end`, or after 1 s with no frame (lost `end`).
  - an unparsable datagram (unknown tag, bad length) is forwarded without change in both directions.
  - silence period: a different DG-ID inside the period is forwarded to the current TG.
  - unmapped DG-ID: forwarded, no TG change.
  - Wires-X data DG-ID 0/127: dropped.
  - back to default after the time; with `back_to_default_time = 0`, never.
  - ping TTL → `YSFU` ×2; 11 unanswered polls → re-login.
  - show DG-ID: a VD2 FN 1 frame from BM has `"<dg>/<call>"` in its source DCH; other frames are not changed.
- Manual test before the first release (owner): a real radio through pi-star. Check the login, the TG change by DG-ID, the `TG<tg>` display on the radio, back-to-default, and that a current config file works.

### Release and install

- **CI** (`.github/workflows/ci.yml`, on push and PR): `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test`.
- **Release** (`.github/workflows/release.yml`, on a `v*` tag): build `arm-unknown-linux-musleabihf` with `cross`, and attach the binary to the GitHub release as `ysfbmdirect-arm`.
- **`ysfbmdirect.service`:** `ExecStart=/opt/YSFBMDirect/ysfbmdirect`. All other lines stay the same.
- **`install.sh`** (the same `curl … | bash` command in the README):
  1. Download `https://github.com/stefanolande/YSFBMDirect/releases/latest/download/ysfbmdirect-arm`, the example config and the service file to a temporary directory.
  2. If `systemctl` knows the service, stop it.
  3. If `/opt/YSFBMDirect/YSFBMDirect.conf` exists, keep it and skip the callsign/password questions. If not, ask them as today and fill in the example.
  4. Replace `/opt/YSFBMDirect` with the binary (mode 755), the config and the service file. This also removes the old Python files.
  5. Install and start the service, and add the YSFHosts entry, as today.
- **README:** remove Python from the manual install. Describe the upgrade (run the same command again; the config is kept).

## Left to the builder

- Exact names, and the split of `gateway.rs` into more functions.
- The FICH fields of the TG-change frames that this document does not fix (CS, FT, MR, BN, BT, VoIP): take them from a capture or from G4KLX code, and write the source in a comment.
- Whether `Out` uses `Vec<u8>` or a fixed array.
- How `install.sh` finds the "latest" release (the GitHub `releases/latest/download` URL is enough).
- The `ysf` `v0.1.0` tag: create it in the `ysf` repo before the gateway depends on it.
