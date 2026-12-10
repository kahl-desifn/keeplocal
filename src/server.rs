//! Embedded web UI and JSON API served by axum.

use std::net::SocketAddr;
use std::path::PathBuf;

use axum::body::Body;
use axum::extract::{Query, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use rust_embed::RustEmbed;
use serde::Deserialize;
use serde_json::json;

use crate::db::Store;
use crate::error::AppError;
use crate::ics;
use crate::ingest::{all_ok, ingest_paths};

#[derive(RustEmbed)]
#[folder = "src/assets/"]
struct Assets;

/// Everything the handlers need.
#[derive(Clone)]
pub struct AppState {
    pub store: Store,
    pub ollama: Option<(String, String)>,
}

/// Build the router. Split out so tests can drive it without binding a port.
pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/", get(index))
        .route("/api/docs", get(list_docs))
        .route("/api/search", get(search))
        .route("/api/import", post(import))
        .route("/api/warranties.ics", get(warranties_ics))
        .route("/healthz", get(|| async { "ok" }))
        .with_state(state)
}

/// Serve the UI until Ctrl-C.
pub async fn serve(state: AppState, addr: SocketAddr) -> Result<(), AppError> {
    let app = router(state);
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .map_err(|e| AppError::Server(format!("cannot bind {addr}: {e}")))?;
    tracing::info!("keeplocal listening on http://{addr}");
    axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await
        .map_err(|e| AppError::Server(e.to_string()))
}

fn error_response(err: AppError) -> Response {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(json!({ "error": err.to_string() })),
    )
        .into_response()
}

fn asset(name: &str) -> Response {
    let Some(file) = Assets::get(name) else {
        return (StatusCode::NOT_FOUND, "not found").into_response();
    };
    let mime = match name.rsplit('.').next().unwrap_or_default() {
        "html" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" => "application/javascript; charset=utf-8",
        "svg" => "image/svg+xml",
        _ => "application/octet-stream",
    };
    let mut response = Response::new(Body::from(file.data.into_owned()));
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    response
}

async fn index() -> Response {
    asset("index.html")
}

async fn list_docs(State(state): State<AppState>) -> Response {
    match state.store.list(500) {
        Ok(documents) => {
            Json(json!({ "count": documents.len(), "documents": documents })).into_response()
        }
        Err(err) => error_response(err),
    }
}

#[derive(Debug, Deserialize)]
struct SearchParams {
    q: Option<String>,
    limit: Option<usize>,
}

async fn search(State(state): State<AppState>, Query(params): Query<SearchParams>) -> Response {
    let query = params.q.unwrap_or_default();
    let limit = params.limit.unwrap_or(50).clamp(1, 500);
    match state.store.search(&query, limit) {
        Ok(hits) => Json(json!({ "count": hits.len(), "hits": hits })).into_response(),
        Err(err) => error_response(err),
    }
}

#[derive(Debug, Deserialize)]
struct ImportBody {
    paths: Vec<String>,
}

async fn import(State(state): State<AppState>, Json(body): Json<ImportBody>) -> Response {
    let paths: Vec<PathBuf> = body.paths.iter().map(PathBuf::from).collect();
    let ollama = state
        .ollama
        .as_ref()
        .map(|(url, model)| (url.as_str(), model.as_str()));
    match ingest_paths(&state.store, &paths, ollama) {
        Ok(reports) => {
            let ok = all_ok(&reports);
            let status = if ok {
                StatusCode::OK
            } else {
                StatusCode::MULTI_STATUS
            };
            (status, Json(json!({ "ok": ok, "reports": reports }))).into_response()
        }
        Err(err) => error_response(err),
    }
}

async fn warranties_ics(State(state): State<AppState>) -> Response {
    match state.store.warranties_until(None) {
        Ok(documents) => {
            let body = ics::calendar(&documents, chrono::Utc::now());
            let mut response = Response::new(Body::from(body));
            response.headers_mut().insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/calendar; charset=utf-8"),
            );
            response
        }
        Err(err) => error_response(err),
    }
}
