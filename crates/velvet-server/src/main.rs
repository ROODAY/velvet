//! The velvet-server binary. Configuration is read from the environment; see the
//! crate docs and `deploy/server/README.md`.
//!
//! `velvet-server healthcheck` checks a running instance's `/healthz` on the
//! `LISTEN` port and exits 0 or 1, for container health checks (the image has
//! no shell or curl).
//!
//! `velvet-server admin <command>` runs an operator command on the databases
//! in `DATA_DIR` (`velvet_server::admin`) and exits 0, or 1 with the error on
//! stderr.

use std::net::SocketAddr;
use std::process::ExitCode;
use std::time::Duration;

use tracing::{error, info};
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use velvet_server::{Config, DEFAULT_LISTEN, VelvetServer};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("healthcheck") => healthcheck(),
        Some("admin") => admin(&args[2..]),
        _ => serve(),
    }
}

/// `velvet-server admin <args>`. Its own runtime (`admin::run`); logs go to
/// stderr, so stdout is the command's output alone.
fn admin(args: &[String]) -> ExitCode {
    init_logging(true);
    let result = Config::from_env()
        .and_then(|cfg| velvet_server::admin::run(args, &cfg, &mut std::io::stdout().lock()));
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

#[tokio::main]
async fn serve() -> ExitCode {
    init_logging(false);
    let cfg = match Config::from_env() {
        Ok(cfg) => cfg,
        Err(e) => {
            error!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let listen = cfg.listen.clone();
    let prefix = cfg.prefix.clone();
    let service = match VelvetServer::new(cfg) {
        Ok(s) => s,
        Err(e) => {
            error!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let listener = match tokio::net::TcpListener::bind(&listen).await {
        Ok(l) => l,
        Err(e) => {
            error!("listening on {listen} failed: {e}");
            return ExitCode::FAILURE;
        }
    };
    service.spawn_sweeper();
    info!(%listen, prefix = %if prefix.is_empty() { "/" } else { &prefix }, "velvet-server listening");
    // The peer address is the client IP for rate limits (`TRUST_FORWARDED` off).
    let streams = service.clone();
    let app = service
        .router()
        .into_make_service_with_connect_info::<SocketAddr>();
    match axum::serve(listener, app)
        .with_graceful_shutdown(async move {
            shutdown().await;
            // Open event streams would hold the shutdown up.
            streams.close_streams();
        })
        .await
    {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            error!("server failed: {e}");
            ExitCode::FAILURE
        }
    }
}

/// `LOG_LEVEL`: error, warn, info (default), debug or trace. To stdout, or
/// to stderr when `stderr`.
fn init_logging(stderr: bool) {
    let level = std::env::var("LOG_LEVEL")
        .ok()
        .and_then(|l| l.parse::<tracing::Level>().ok())
        .unwrap_or(tracing::Level::INFO);
    tracing_subscriber::registry()
        .with(velvet_server::log_filter(level))
        .with(
            tracing_subscriber::fmt::layer()
                .with_target(false)
                .with_writer(move || -> Box<dyn std::io::Write> {
                    if stderr {
                        Box::new(std::io::stderr())
                    } else {
                        Box::new(std::io::stdout())
                    }
                }),
        )
        .init();
}

async fn shutdown() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut term = match signal(SignalKind::terminate()) {
            Ok(s) => s,
            Err(_) => return std::future::pending().await,
        };
        tokio::select! {
            _ = term.recv() => {}
            _ = tokio::signal::ctrl_c() => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

#[tokio::main]
async fn healthcheck() -> ExitCode {
    let listen = std::env::var("LISTEN")
        .ok()
        .filter(|l| !l.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_LISTEN.to_string());
    let port = listen
        .trim()
        .parse::<SocketAddr>()
        .map(|a| a.port())
        .ok()
        .or_else(|| listen.rsplit(':').next()?.parse().ok())
        .unwrap_or(8080);
    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(5))
        .build()
    {
        Ok(c) => c,
        Err(_) => return ExitCode::FAILURE,
    };
    match client
        .get(format!("http://127.0.0.1:{port}/healthz"))
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => ExitCode::SUCCESS,
        _ => ExitCode::FAILURE,
    }
}
