//! YSFBMDirect: a bridge between YSFGateway and Brandmeister "YSF Direct".

mod brandmeister;
mod config;
mod gateway;

use gateway::{Gateway, Out};
use log::{debug, info, warn};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;
use tokio::net::UdpSocket;
use tokio::signal::unix::{SignalKind, signal};
use tokio::time::{Instant, MissedTickBehavior, interval};

const TICK: Duration = Duration::from_millis(100);

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let path: PathBuf = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "YSFBMDirect.conf".into())
        .into();
    let cfg = match config::load(&path) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("configuration error: {e}");
            std::process::exit(1);
        }
    };
    env_logger::Builder::new()
        .filter_level(cfg.log_level)
        .init();
    if let Err(e) = run(cfg).await {
        log::error!("{e}");
        std::process::exit(1);
    }
}

async fn run(cfg: config::Config) -> std::io::Result<()> {
    let bm = UdpSocket::bind("0.0.0.0:0").await?;
    // The name is resolved once, at start (as the Python gateway did).
    let (host, port) = &cfg.server;
    bm.connect((host.as_str(), *port))
        .await
        .map_err(|e| std::io::Error::new(e.kind(), format!("BM server {host}:{port}: {e}")))?;
    let ysf = UdpSocket::bind(("0.0.0.0", cfg.ysf_port)).await?;
    let mut sigint = signal(SignalKind::interrupt())?;
    let mut sigterm = signal(SignalKind::terminate())?;
    let mut tick = interval(TICK);
    tick.set_missed_tick_behavior(MissedTickBehavior::Skip);

    info!("Starting YSFBMDirect");
    info!(
        "Default TG {} mapped to DG-ID {}",
        cfg.default_tg, cfg.default_dg_id
    );
    let mut gw = Gateway::new(cfg, Instant::now().into_std());
    // The address of the last datagram from YSFGateway.
    let mut ysf_addr: Option<SocketAddr> = None;
    let mut ysf_buf = [0u8; 1024];
    let mut bm_buf = [0u8; 1024];

    loop {
        let now = || Instant::now().into_std();
        let out = tokio::select! {
            r = ysf.recv_from(&mut ysf_buf) => match r {
                Ok((n, addr)) => {
                    ysf_addr = Some(addr);
                    gw.on_ysf(&ysf_buf[..n], now())
                }
                Err(e) => { warn!("YSF socket receive error: {e}"); vec![] }
            },
            r = bm.recv(&mut bm_buf) => match r {
                Ok(n) => gw.on_bm(&bm_buf[..n], now()),
                Err(e) => { warn!("BM socket receive error: {e}"); vec![] }
            },
            _ = tick.tick() => gw.on_tick(now()),
            _ = sigint.recv() => break,
            _ = sigterm.recv() => break,
        };
        send(&bm, &ysf, ysf_addr, out).await;
    }
    info!("Exiting");
    send(&bm, &ysf, ysf_addr, gw.on_shutdown()).await;
    Ok(())
}

async fn send(bm: &UdpSocket, ysf: &UdpSocket, ysf_addr: Option<SocketAddr>, out: Vec<Out>) {
    for o in out {
        let r = match (&o, ysf_addr) {
            (Out::ToBm(d), _) => {
                debug!("to BM: {}", d.escape_ascii());
                bm.send(d).await
            }
            (Out::ToYsf(d), Some(addr)) => {
                debug!("to YSFGateway: {}", d.escape_ascii());
                ysf.send_to(d, addr).await
            }
            (Out::ToYsf(_), None) => continue,
        };
        if let Err(e) = r {
            warn!("send error: {e}");
        }
    }
}
