mod db;
mod qr;
mod seed;

use axum::{
    extract::{Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{Html, IntoResponse, Response},
    routing::{delete, get, post},
    Json, Router,
};
use db::{capitalize_first, AddTemplateResult, Database, NewBusiness};
use serde::Deserialize;
use serde_json::json;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tower_http::cors::{Any, CorsLayer};
use tower_http::services::ServeDir;
use url::form_urlencoded;

const DEFAULT_REVIEW_TEXT: &str =
    "Great experience! Friendly staff, excellent service, and great attention to detail. Highly recommend!";

#[derive(Clone)]
struct AppState {
    db: Arc<Mutex<Database>>,
    base_url: Option<String>,
    default_port: u16,
    review_html_path: PathBuf,
    qr_gen_dir: PathBuf,
    public_dir: PathBuf,
}

impl AppState {
    fn lock_db(&self) -> std::sync::MutexGuard<'_, Database> {
        self.db.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn resolve_origin(&self, headers: &HeaderMap) -> String {
        if let Some(base) = &self.base_url {
            return base.trim_end_matches('/').to_string();
        }
        let proto = headers
            .get("x-forwarded-proto")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.split(',').next())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("http");
        let default_host = format!("localhost:{}", self.default_port);
        let host = headers
            .get("host")
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&default_host);
        format!("{proto}://{host}")
    }
}

fn redirect_302(url: &str) -> Response {
    (StatusCode::FOUND, [(header::LOCATION, url.to_string())]).into_response()
}

fn json_error(status: StatusCode, msg: impl ToString) -> Response {
    (
        status,
        Json(json!({ "success": false, "error": msg.to_string() })),
    )
        .into_response()
}

fn slugify(name: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = true;
    for ch in name.to_lowercase().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
            prev_dash = false;
        } else if !prev_dash {
            out.push('-');
            prev_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        "biz".to_string()
    } else {
        out
    }
}

/// Case-insensitive extraction of `entry.<digits>` from a URL string.
fn extract_entry_param(input: &str) -> Option<String> {
    let lower = input.to_ascii_lowercase();
    let mut search_from = 0;
    while let Some(rel_idx) = lower[search_from..].find("entry.") {
        let start = search_from + rel_idx + "entry.".len();
        let digits: String = input[start..]
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect();
        if !digits.is_empty() {
            return Some(format!("entry.{digits}"));
        }
        search_from = start;
    }
    None
}

fn build_prefilled_form_url(review_link: &str, form_entry_id: &str, review_text: &str) -> String {
    let entry_param = extract_entry_param(review_link)
        .or_else(|| {
            let trimmed = form_entry_id.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        })
        .unwrap_or_else(|| "entry.1849204123".to_string());

    let base_form_url = review_link.split('?').next().unwrap_or(review_link);
    let encoded: String = form_urlencoded::byte_serialize(review_text.as_bytes()).collect();
    format!("{base_form_url}?usp=pp_url&{entry_param}={encoded}")
}

fn pick_existing_path(env_key: &str, candidates: &[&str]) -> PathBuf {
    if let Ok(val) = std::env::var(env_key) {
        if !val.trim().is_empty() {
            return PathBuf::from(val);
        }
    }
    for cand in candidates {
        let p = PathBuf::from(cand);
        if p.exists() {
            return p;
        }
    }
    PathBuf::from(candidates[0])
}

// ==========================================
// PART 1: QR GENERATOR API
// ==========================================

#[derive(Deserialize)]
struct GenerateQrRequest {
    review_link: Option<String>,
    category: Option<String>,
    name: Option<String>,
}

async fn generate_qr(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<GenerateQrRequest>,
) -> Response {
    let review_link = payload.review_link.unwrap_or_default();
    let category = payload.category.unwrap_or_default();
    if review_link.trim().is_empty() || category.trim().is_empty() {
        return json_error(
            StatusCode::BAD_REQUEST,
            "Google Review Link and Category are required",
        );
    }

    let clean_cat = category.trim().to_lowercase();
    let biz_name = payload
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| format!("{} Business", capitalize_first(&clean_cat)));

    let base_slug = slugify(&biz_name);
    let is_google_form = review_link.contains("docs.google.com/forms");
    let link_type = if is_google_form {
        "google_form"
    } else {
        "google_review"
    };
    let form_entry_id = extract_entry_param(&review_link).unwrap_or_default();

    let (id, qr_id, new_biz) = {
        let db = state.lock_db();
        let id = match db.unique_business_slug(&base_slug) {
            Ok(s) => s,
            Err(e) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, e),
        };
        let qr_id = format!("qr-{id}-main");
        let qr_title = format!("{biz_name} QR");
        let biz = match db.create_business(&NewBusiness {
            id: &id,
            name: &biz_name,
            category: &clean_cat,
            review_link: review_link.trim(),
            link_type,
            form_entry_id: &form_entry_id,
            brand_color: "#1a73e8",
            frame_style: "branded-card",
            call_to_action: "Scan to share your feedback & review on Google!",
            notes: "",
        }) {
            Ok(b) => b,
            Err(e) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, e),
        };
        if let Err(e) = db.save_qr_code(&qr_id, &id, &qr_title, None) {
            return json_error(StatusCode::INTERNAL_SERVER_ERROR, e);
        }
        (id, qr_id, biz)
    };

    let origin = state.resolve_origin(&headers);
    let store_url = format!("{origin}/{id}");
    let scan_url = format!("{origin}/review/{id}?qr={qr_id}");
    let data_url = match qr::generate_qr_data_url(&store_url) {
        Ok(url) => url,
        Err(e) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, e),
    };

    (
        StatusCode::CREATED,
        Json(json!({
            "success": true,
            "qr": {
                "id": qr_id,
                "business_id": id,
                "name": biz_name,
                "category": new_biz.category,
                "review_link": new_biz.review_link,
                "storeUrl": store_url,
                "scanUrl": scan_url,
                "dataUrl": data_url
            }
        })),
    )
        .into_response()
}

async fn list_businesses(State(state): State<AppState>) -> Response {
    let db = state.lock_db();
    match db.get_all_businesses() {
        Ok(list) => Json(json!({ "success": true, "data": list })).into_response(),
        Err(e) => json_error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

async fn get_business(State(state): State<AppState>, Path(id): Path<String>) -> Response {
    let db = state.lock_db();
    match db.get_business_by_id(&id) {
        Ok(Some(biz)) => Json(json!({ "success": true, "data": biz })).into_response(),
        Ok(None) => json_error(StatusCode::NOT_FOUND, "Business not found"),
        Err(e) => json_error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

async fn delete_business(State(state): State<AppState>, Path(id): Path<String>) -> Response {
    let db = state.lock_db();
    match db.delete_business(&id) {
        Ok(()) => Json(json!({
            "success": true,
            "message": "Business and QR Code removed"
        }))
        .into_response(),
        Err(e) => json_error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

async fn get_business_qr(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let biz = {
        let db = state.lock_db();
        match db.get_business_by_id(&id) {
            Ok(Some(b)) => b,
            Ok(None) => return json_error(StatusCode::NOT_FOUND, "Business not found"),
            Err(e) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, e),
        }
    };

    let origin = state.resolve_origin(&headers);
    let store_url = format!("{origin}/{}", biz.id);
    let scan_url = format!("{origin}/review/{}", biz.id);
    let data_url = match qr::generate_qr_data_url(&store_url) {
        Ok(url) => url,
        Err(e) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, e),
    };

    Json(json!({
        "success": true,
        "storeUrl": store_url,
        "scanUrl": scan_url,
        "dataUrl": data_url,
        "business": biz
    }))
    .into_response()
}

// ==========================================
// PART 2: CATEGORY REVIEWS API
// ==========================================

async fn list_categories(State(state): State<AppState>) -> Response {
    let db = state.lock_db();
    match db.get_all_categories() {
        Ok(categories) => Json(json!({ "success": true, "data": categories })).into_response(),
        Err(e) => json_error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

#[derive(Deserialize)]
struct TemplateQuery {
    category: Option<String>,
    search: Option<String>,
    limit: Option<i64>,
    offset: Option<i64>,
}

async fn list_templates(
    State(state): State<AppState>,
    Query(query): Query<TemplateQuery>,
) -> Response {
    let db = state.lock_db();
    let limit = query.limit.unwrap_or(100);
    let offset = query.offset.unwrap_or(0);
    match db.get_templates(
        query.category.as_deref(),
        query.search.as_deref(),
        limit,
        offset,
    ) {
        Ok(page) => Json(json!({
            "success": true,
            "rows": page.rows,
            "total": page.total
        }))
        .into_response(),
        Err(e) => json_error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

#[derive(Deserialize)]
struct CreateTemplateRequest {
    category: Option<String>,
    text: Option<String>,
    sentiment: Option<String>,
    tags: Option<String>,
}

async fn create_template(
    State(state): State<AppState>,
    Json(payload): Json<CreateTemplateRequest>,
) -> Response {
    let category = payload.category.unwrap_or_default();
    let text = payload.text.unwrap_or_default();
    if category.trim().is_empty() || text.trim().is_empty() {
        return json_error(StatusCode::BAD_REQUEST, "Category and text are required");
    }

    let sentiment = payload.sentiment.unwrap_or_else(|| "positive".to_string());
    let tags = payload.tags.unwrap_or_else(|| "general".to_string());

    let db = state.lock_db();
    match db.add_template(&category, &text, &sentiment, &tags) {
        Ok(AddTemplateResult::Created(id)) => (
            StatusCode::CREATED,
            Json(json!({ "success": true, "id": id })),
        )
            .into_response(),
        Ok(AddTemplateResult::Duplicate) => json_error(
            StatusCode::CONFLICT,
            "This review template already exists in this category.",
        ),
        Err(e) => json_error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

async fn delete_template(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let db = state.lock_db();
    match db.delete_template(id) {
        Ok(()) => Json(json!({
            "success": true,
            "message": "Review template deleted"
        }))
        .into_response(),
        Err(e) => json_error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

async fn get_stats(State(state): State<AppState>) -> Response {
    let db = state.lock_db();
    match db.get_stats() {
        Ok(stats) => Json(json!({ "success": true, "data": stats })).into_response(),
        Err(e) => json_error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

// ==========================================
// CUSTOMER SCAN FLOW
// ==========================================

#[derive(Deserialize)]
struct ScanQuery {
    qr: Option<String>,
    shuffle: Option<String>,
}

async fn serve_review_html(state: &AppState) -> Response {
    match tokio::fs::read_to_string(&state.review_html_path).await {
        Ok(html) => Html(html).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Failed to load review page: {e}"),
        )
            .into_response(),
    }
}

async fn handle_review_scan(
    State(state): State<AppState>,
    Path(business_id): Path<String>,
    Query(query): Query<ScanQuery>,
) -> Response {
    enum ScanOutcome {
        NotFound,
        Redirect(String),
        Html,
    }

    let outcome = {
        let db = state.lock_db();
        match db.get_business_by_id(&business_id) {
            Ok(Some(biz)) => {
                if let Some(qr_id) = query.qr.as_deref().filter(|s| !s.is_empty()) {
                    let _ = db.increment_qr_scan(qr_id);
                }

                if biz.link_type == "google_form"
                    || biz.review_link.contains("docs.google.com/forms")
                {
                    let review_text = db
                        .get_random_template_for_business(&biz.id, &biz.category)
                        .ok()
                        .flatten()
                        .map(|t| t.text)
                        .unwrap_or_else(|| DEFAULT_REVIEW_TEXT.to_string());
                    ScanOutcome::Redirect(build_prefilled_form_url(
                        &biz.review_link,
                        &biz.form_entry_id,
                        &review_text,
                    ))
                } else {
                    ScanOutcome::Html
                }
            }
            Ok(None) => ScanOutcome::NotFound,
            Err(e) => {
                eprintln!("DB error in /review/{business_id}: {e}");
                ScanOutcome::Html
            }
        }
    };

    match outcome {
        ScanOutcome::NotFound => (StatusCode::NOT_FOUND, "Business not found").into_response(),
        ScanOutcome::Redirect(url) => redirect_302(&url),
        ScanOutcome::Html => serve_review_html(&state).await,
    }
}

async fn handle_short_qr(State(state): State<AppState>, Path(qr_id): Path<String>) -> Response {
    let target = {
        let db = state.lock_db();
        match db.get_qr_code_by_id(&qr_id) {
            Ok(Some(qr)) => {
                let _ = db.increment_qr_scan(&qr.id);
                format!("/review/{}?qr={}", qr.business_id, qr.id)
            }
            _ => "/".to_string(),
        }
    };
    redirect_302(&target)
}

async fn get_random_template(
    State(state): State<AppState>,
    Path(business_id): Path<String>,
    Query(query): Query<ScanQuery>,
) -> Response {
    let db = state.lock_db();
    let biz = match db.get_business_by_id(&business_id) {
        Ok(Some(b)) => b,
        Ok(None) => return json_error(StatusCode::NOT_FOUND, "Business not found"),
        Err(e) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, e),
    };

    let is_shuffle = query.shuffle.as_deref() == Some("true");
    if !is_shuffle {
        if let Some(qr_id) = query.qr.as_deref().filter(|s| !s.is_empty()) {
            let _ = db.increment_qr_scan(qr_id);
        }
    }

    let template_json = match db.get_random_template_for_business(&biz.id, &biz.category) {
        Ok(Some(t)) => serde_json::to_value(t).unwrap_or_else(|_| json!({})),
        Ok(None) => json!({
            "id": 0,
            "category": biz.category,
            "text": DEFAULT_REVIEW_TEXT
        }),
        Err(e) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, e),
    };

    Json(json!({
        "success": true,
        "business": {
            "id": biz.id,
            "name": biz.name,
            "category": biz.category,
            "review_link": biz.review_link
        },
        "template": template_json
    }))
    .into_response()
}

async fn serve_static_single(state: &AppState, segment: &str) -> Option<Response> {
    if segment.is_empty() || segment.contains("..") || segment.contains('/') || segment.contains('\\') {
        return None;
    }
    for dir in [&state.qr_gen_dir, &state.public_dir] {
        let candidate = dir.join(segment);
        if candidate.is_file() {
            if let Ok(bytes) = tokio::fs::read(&candidate).await {
                let content_type = match candidate.extension().and_then(|e| e.to_str()) {
                    Some("html") => "text/html; charset=utf-8",
                    Some("css") => "text/css; charset=utf-8",
                    Some("js") => "application/javascript; charset=utf-8",
                    Some("json") => "application/json; charset=utf-8",
                    Some("png") => "image/png",
                    Some("svg") => "image/svg+xml",
                    Some("ico") => "image/x-icon",
                    _ => "application/octet-stream",
                };
                return Some(
                    (
                        StatusCode::OK,
                        [(header::CONTENT_TYPE, content_type)],
                        bytes,
                    )
                        .into_response(),
                );
            }
        }
    }
    None
}

async fn handle_root_segment(
    State(state): State<AppState>,
    Path(segment): Path<String>,
    Query(query): Query<ScanQuery>,
) -> Response {
    // 1. Check if this single path segment is a registered store (`/<storename>`)
    let store_outcome = {
        let db = state.lock_db();
        match db.get_business_by_id(&segment) {
            Ok(Some(biz)) => {
                if let Some(qr_id) = query.qr.as_deref().filter(|s| !s.is_empty()) {
                    let _ = db.increment_qr_scan(qr_id);
                }
                if biz.link_type == "google_form"
                    || biz.review_link.contains("docs.google.com/forms")
                {
                    let review_text = db
                        .get_random_template_for_business(&biz.id, &biz.category)
                        .ok()
                        .flatten()
                        .map(|t| t.text)
                        .unwrap_or_else(|| DEFAULT_REVIEW_TEXT.to_string());
                    Some(Ok(build_prefilled_form_url(
                        &biz.review_link,
                        &biz.form_entry_id,
                        &review_text,
                    )))
                } else {
                    Some(Err(()))
                }
            }
            Ok(None) => None,
            Err(e) => {
                eprintln!("DB error in /{segment}: {e}");
                None
            }
        }
    };

    match store_outcome {
        Some(Ok(url)) => return redirect_302(&url),
        Some(Err(())) => return serve_review_html(&state).await,
        None => {}
    }

    // 2. Otherwise serve root static assets (style.css, app.js, etc.)
    if let Some(resp) = serve_static_single(&state, &segment).await {
        return resp;
    }

    (StatusCode::NOT_FOUND, "Store not found").into_response()
}

fn build_router(state: AppState, qr_gen_dir: PathBuf, public_dir: PathBuf) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods(Any)
        .allow_headers(Any);

    let static_files = ServeDir::new(qr_gen_dir).fallback(ServeDir::new(public_dir));

    Router::new()
        // Part 1: QR Generator API
        .route("/api/generate-qr", post(generate_qr))
        .route("/api/businesses", get(list_businesses))
        .route("/api/businesses/{id}", get(get_business).delete(delete_business))
        .route("/api/businesses/{id}/qr", get(get_business_qr))
        // Part 2: Category Reviews API
        .route("/api/categories", get(list_categories))
        .route("/api/templates", get(list_templates).post(create_template))
        .route("/api/templates/{id}", delete(delete_template))
        .route("/api/stats", get(get_stats))
        // Customer Scan Flow
        .route("/review/{business_id}", get(handle_review_scan))
        .route("/r/{qr_id}", get(handle_short_qr))
        .route("/api/review/{business_id}/random-template", get(get_random_template))
        // Clean `/<storename>` customer URL + root static files
        .route("/{segment}", get(handle_root_segment))
        .fallback_service(static_files)
        .layer(cors)
        .with_state(state)
}

#[tokio::main]
async fn main() {
    let port: u16 = std::env::var("PORT")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(3000);

    let base_url = std::env::var("BASE_URL")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let db_path = pick_existing_path(
        "DATABASE_PATH",
        &["data/reviews.sqlite", "server/data/reviews.sqlite"],
    );
    let qr_gen_dir = pick_existing_path("QR_GEN_DIR", &["../qr-generator", "qr-generator"]);
    let public_dir = pick_existing_path("PUBLIC_DIR", &["public", "server/public"]);
    let review_html_path = public_dir.join("review.html");

    let mut db = Database::open(&db_path).expect("failed to open SQLite database");
    seed::seed_database(&mut db).expect("failed to seed SQLite database");

    let state = AppState {
        db: Arc::new(Mutex::new(db)),
        base_url: base_url.clone(),
        default_port: port,
        review_html_path,
        qr_gen_dir: qr_gen_dir.clone(),
        public_dir: public_dir.clone(),
    };

    let app = build_router(state, qr_gen_dir.clone(), public_dir.clone());
    let addr = std::net::SocketAddr::from(([0, 0, 0, 0], port));
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .expect("failed to bind TCP listener");

    println!("=======================================================");
    println!("Google Review QR Generator Server Running (Rust / Axum)");
    println!("Web Dashboard:   http://localhost:{port}");
    println!("Database:        {}", db_path.display());
    println!("QR Generator UI: {}", qr_gen_dir.display());
    println!("Public Assets:   {}", public_dir.display());
    if let Some(url) = base_url {
        println!("Public BASE_URL: {url}");
    }
    println!("=======================================================");

    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
        .expect("server error");
}

async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
    println!("Shutting down QR-GR Rust server...");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugifies_business_names() {
        assert_eq!(slugify("Tarphe Design House"), "tarphe-design-house");
        assert_eq!(slugify("  !!!  "), "biz");
        assert_eq!(slugify("Café & Bar #1"), "caf-bar-1");
    }

    #[test]
    fn extracts_google_form_entry_param() {
        assert_eq!(
            extract_entry_param("https://docs.google.com/forms/d/e/ABC/viewform?ENTRY.1849204123=hi"),
            Some("entry.1849204123".to_string())
        );
        assert_eq!(extract_entry_param("https://g.page/r/abc/review"), None);
        assert_eq!(extract_entry_param("https://example.com/?entry.notdigits"), None);
    }

    #[test]
    fn builds_prefilled_form_url() {
        let url = build_prefilled_form_url(
            "https://docs.google.com/forms/d/e/FORM/viewform?entry.99999=old",
            "",
            "Great service & staff!",
        );
        assert_eq!(
            url,
            "https://docs.google.com/forms/d/e/FORM/viewform?usp=pp_url&entry.99999=Great+service+%26+staff%21"
        );
    }
}
