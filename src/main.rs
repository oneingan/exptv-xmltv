mod exptv;
mod xmltv;

use std::{net::SocketAddr, sync::Arc, time::Duration};

use anyhow::Context;
use axum::{
    extract::State,
    http::{header, HeaderMap, StatusCode},
    response::IntoResponse,
    routing::get,
    Router,
};
use chrono::{DateTime, Utc};
use clap::Parser;
use reqwest::Client;
use tokio::sync::RwLock;
use tracing::{error, info, warn};

const USER_AGENT: &str = "exptv-xmltv/0.1 (+https://exptv.org/)";

#[derive(Debug, Clone, Parser)]
#[command(name = "exptv-xmltv")]
#[command(about = "Serve EXP TV's weekly guide as rolling XMLTV", long_about = None)]
struct Config {
    #[arg(long, env = "EXPTV_XMLTV_LISTEN", default_value = "127.0.0.1:3000")]
    listen: SocketAddr,

    #[arg(long, env = "EXPTV_XMLTV_BASE_URL", default_value = "https://exptv.org")]
    base_url: String,

    #[arg(long, env = "EXPTV_XMLTV_HORIZON_DAYS", default_value_t = 7)]
    horizon_days: i64,

    #[arg(long, env = "EXPTV_XMLTV_REFRESH_SECS", default_value_t = 3600)]
    refresh_secs: u64,

    #[arg(
        long,
        env = "EXPTV_XMLTV_TIME_OFFSET_SECS",
        default_value_t = 0,
        allow_hyphen_values = true
    )]
    time_offset_secs: i64,
}

#[derive(Debug, Default)]
struct ScheduleStore {
    week: Option<Arc<exptv::WeekSchedule>>,
    updated_at: Option<DateTime<Utc>>,
    last_error: Option<String>,
}

#[derive(Clone)]
struct AppState {
    cfg: Arc<Config>,
    store: Arc<RwLock<ScheduleStore>>,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info".into()),
        )
        .init();

    let cfg = Arc::new(Config::parse());
    let listen = cfg.listen;
    let store: Arc<RwLock<ScheduleStore>> = Arc::new(RwLock::new(ScheduleStore::default()));
    let client = Client::builder()
        .user_agent(USER_AGENT)
        .timeout(Duration::from_secs(20))
        .build()
        .context("build HTTP client")?;

    refresh_once(store.clone(), client.clone(), cfg.base_url.clone()).await;
    tokio::spawn(refresh_loop(
        store.clone(),
        client,
        cfg.base_url.clone(),
        Duration::from_secs(cfg.refresh_secs),
    ));

    let state = AppState { cfg, store };

    let app = Router::new()
        .route("/xmltv.xml", get(xmltv_handler))
        .route("/healthz", get(healthz_handler))
        .route("/", get(root_handler))
        .with_state(state);

    info!(listen = %listen, "starting server");
    let listener = tokio::net::TcpListener::bind(listen)
        .await
        .context("bind listen address")?;
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
        .context("serve HTTP")?;

    Ok(())
}

async fn refresh_loop(
    store: Arc<RwLock<ScheduleStore>>,
    client: Client,
    base_url: String,
    every: Duration,
) {
    let mut ticker = tokio::time::interval(every);
    ticker.tick().await; // consume immediate tick

    loop {
        ticker.tick().await;
        refresh_once(store.clone(), client.clone(), base_url.clone()).await;
    }
}

async fn refresh_once(store: Arc<RwLock<ScheduleStore>>, client: Client, base_url: String) {
    info!(%base_url, "refreshing schedule");
    match exptv::fetch_week_schedule(&client, &base_url).await {
        Ok(week) => {
            let mut guard = store.write().await;
            guard.week = Some(Arc::new(week));
            guard.updated_at = Some(Utc::now());
            guard.last_error = None;
            info!(updated_at = %guard.updated_at.unwrap(), "schedule refreshed");
        }
        Err(err) => {
            error!(error = %err, "failed to refresh schedule");
            let mut guard = store.write().await;
            guard.last_error = Some(err.to_string());
        }
    }
}

async fn root_handler() -> impl IntoResponse {
    (
        StatusCode::OK,
        "exptv-xmltv: GET /xmltv.xml for XMLTV\n",
    )
}

async fn healthz_handler(State(state): State<AppState>) -> impl IntoResponse {
    let guard = state.store.read().await;
    if guard.week.is_some() {
        return (StatusCode::OK, "ok\n".to_string());
    }

    let msg = guard
        .last_error
        .as_deref()
        .unwrap_or("schedule not loaded yet");
    (StatusCode::SERVICE_UNAVAILABLE, format!("{msg}\n"))
}

async fn xmltv_handler(State(state): State<AppState>) -> impl IntoResponse {
    let (week, updated_at, last_error) = {
        let guard = state.store.read().await;
        (
            guard.week.clone(),
            guard.updated_at,
            guard.last_error.clone(),
        )
    };

    let Some(week) = week else {
        let msg = last_error.unwrap_or_else(|| "schedule not loaded yet".to_string());
        warn!(%msg, "cannot serve xmltv");
        return (StatusCode::SERVICE_UNAVAILABLE, msg).into_response();
    };

    let now = Utc::now();
    let xml = xmltv::render_xmltv(
        &week,
        now,
        state.cfg.horizon_days,
        state.cfg.base_url.as_str(),
        state.cfg.time_offset_secs,
    );
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        "application/xml; charset=utf-8".parse().unwrap(),
    );
    headers.insert(
        header::CONTENT_DISPOSITION,
        "inline; filename=\"xmltv.xml\"".parse().unwrap(),
    );
    if let Some(ts) = updated_at {
        headers.insert(
            "X-Exptv-Updated-At",
            ts.to_rfc3339().parse().unwrap(),
        );
    }

    (StatusCode::OK, headers, xml).into_response()
}

async fn shutdown_signal() {
    let ctrl_c = async {
        if let Err(e) = tokio::signal::ctrl_c().await {
            error!(error = %e, "failed to install Ctrl+C handler");
        }
    };

    #[cfg(unix)]
    let terminate = async {
        use tokio::signal::unix::{signal, SignalKind};
        let mut sigterm = match signal(SignalKind::terminate()) {
            Ok(s) => s,
            Err(e) => {
                error!(error = %e, "failed to install SIGTERM handler");
                return;
            }
        };
        sigterm.recv().await;
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }

    info!("shutdown signal received");
}
