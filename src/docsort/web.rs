use crate::domain::{Document, DocumentStage};
use crate::persistence::repository::{DbPool, DocumentRepository};
use axum::extract::{Path, Query, State};
use axum::response::{Html, IntoResponse, Redirect};
use axum::routing::{get, post};
use axum::Router;
use serde::Deserialize;
use std::sync::Arc;
use tracing::info;

pub struct WebState {
    pub repo: DocumentRepository,
}

pub fn build_router(pool: DbPool) -> Router {
    let state = Arc::new(WebState {
        repo: DocumentRepository::new(pool),
    });

    Router::new()
        .route("/", get(dashboard))
        .route("/documents", get(documents_list))
        .route("/documents/{id}", get(document_detail))
        .route("/api/retry/{id}", post(api_retry))
        .route("/api/reocr/{id}", post(api_reocr))
        .route("/api/reextract/{id}", post(api_reextract))
        .route("/api/retry-all", post(api_retry_all))
        .route("/api/status", get(api_status))
        .with_state(state)
}

pub async fn start_web_server(pool: DbPool, port: u16) {
    let app = build_router(pool);
    let addr = format!("127.0.0.1:{port}");
    info!(addr = %addr, "Starting web dashboard");

    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .expect("Failed to bind web server");

    axum::serve(listener, app)
        .await
        .expect("Web server error");
}

// --- Handlers ---

async fn dashboard(State(state): State<Arc<WebState>>) -> impl IntoResponse {
    let counts = state.repo.count_by_stage().unwrap_or_default();
    let recent_errors = state.repo.recent_errors(10).unwrap_or_default();
    let recent_processed = state.repo.list_by_stage(DocumentStage::Processed).unwrap_or_default();

    let total: i64 = counts.iter().map(|(_, c)| c).sum();

    let html = render_dashboard(&counts, total, &recent_errors, &recent_processed);
    Html(html)
}

#[derive(Deserialize)]
struct DocsQuery {
    stage: Option<String>,
}

async fn documents_list(
    State(state): State<Arc<WebState>>,
    Query(query): Query<DocsQuery>,
) -> impl IntoResponse {
    let docs = if let Some(ref stage_str) = query.stage {
        if let Some(stage) = DocumentStage::from_str_val(stage_str) {
            state.repo.list_by_stage(stage).unwrap_or_default()
        } else {
            Vec::new()
        }
    } else {
        // Show all non-processed
        let mut all = Vec::new();
        for stage in &["queued", "staged", "ocr_done", "extract_done", "embed_done", "moved", "failed", "duplicate", "processed"] {
            if let Some(s) = DocumentStage::from_str_val(stage) {
                all.extend(state.repo.list_by_stage(s).unwrap_or_default());
            }
        }
        all
    };

    let stage_filter = query.stage.as_deref().unwrap_or("all");
    Html(render_documents_list(&docs, stage_filter))
}

async fn document_detail(
    State(state): State<Arc<WebState>>,
    Path(id): Path<i64>,
) -> impl IntoResponse {
    match state.repo.get_by_id(id) {
        Ok(Some(doc)) => Html(render_document_detail(&doc)),
        _ => Html("<h1>Document not found</h1>".to_string()),
    }
}

async fn api_retry(
    State(state): State<Arc<WebState>>,
    Path(id): Path<i64>,
) -> impl IntoResponse {
    match state.repo.retry(id) {
        Ok(()) => Redirect::to(&format!("/documents/{}",id)),
        Err(_) => Redirect::to("/"),
    }
}

async fn api_reocr(
    State(state): State<Arc<WebState>>,
    Path(id): Path<i64>,
) -> impl IntoResponse {
    match state.repo.reset_to_staged(id) {
        Ok(()) => Redirect::to(&format!("/documents/{}", id)),
        Err(_) => Redirect::to("/"),
    }
}

async fn api_reextract(
    State(state): State<Arc<WebState>>,
    Path(id): Path<i64>,
) -> impl IntoResponse {
    match state.repo.reset_to_ocr_done(id) {
        Ok(()) => Redirect::to(&format!("/documents/{}", id)),
        Err(_) => Redirect::to("/"),
    }
}

async fn api_retry_all(State(state): State<Arc<WebState>>) -> impl IntoResponse {
    if let Ok(docs) = state.repo.list_by_stage(DocumentStage::Failed) {
        for doc in &docs {
            let _ = state.repo.retry(doc.id);
        }
    }
    Redirect::to("/")
}

async fn api_status(State(state): State<Arc<WebState>>) -> impl IntoResponse {
    let counts = state.repo.count_by_stage().unwrap_or_default();
    let json: serde_json::Value = counts
        .into_iter()
        .map(|(k, v)| (k, serde_json::Value::Number(v.into())))
        .collect();
    axum::Json(json)
}

// --- HTML Rendering (inline templates, no external files needed) ---

const CSS: &str = r#"
:root {
    --bg: #1a1a2e;
    --surface: #16213e;
    --surface2: #0f3460;
    --accent: #e94560;
    --accent2: #533483;
    --text: #eee;
    --text-dim: #999;
    --success: #0cce6b;
    --warning: #ffa62b;
    --danger: #e94560;
    --info: #00b4d8;
}
* { margin: 0; padding: 0; box-sizing: border-box; }
body {
    font-family: -apple-system, BlinkMacSystemFont, 'SF Pro', 'Segoe UI', system-ui, sans-serif;
    background: var(--bg);
    color: var(--text);
    line-height: 1.6;
}
.container { max-width: 1200px; margin: 0 auto; padding: 20px; }
nav {
    background: var(--surface);
    border-bottom: 1px solid var(--surface2);
    padding: 12px 20px;
    display: flex;
    align-items: center;
    gap: 24px;
}
nav .logo { font-weight: 700; font-size: 18px; letter-spacing: -0.5px; }
nav a { color: var(--text-dim); text-decoration: none; font-size: 14px; }
nav a:hover { color: var(--text); }
.cards { display: grid; grid-template-columns: repeat(auto-fit, minmax(140px, 1fr)); gap: 12px; margin: 20px 0; }
.card {
    background: var(--surface);
    border-radius: 10px;
    padding: 16px;
    text-align: center;
    border: 1px solid var(--surface2);
    cursor: pointer;
    transition: border-color 0.2s;
}
.card:hover { border-color: var(--accent); }
.card .number { font-size: 28px; font-weight: 700; }
.card .label { font-size: 12px; color: var(--text-dim); text-transform: uppercase; letter-spacing: 1px; }
.card.success .number { color: var(--success); }
.card.danger .number { color: var(--danger); }
.card.warning .number { color: var(--warning); }
.card.info .number { color: var(--info); }
table { width: 100%; border-collapse: collapse; margin: 16px 0; }
th { text-align: left; padding: 10px 12px; font-size: 11px; text-transform: uppercase; letter-spacing: 1px; color: var(--text-dim); border-bottom: 1px solid var(--surface2); }
td { padding: 10px 12px; border-bottom: 1px solid #ffffff08; font-size: 14px; }
tr:hover { background: #ffffff06; }
a { color: var(--info); text-decoration: none; }
a:hover { text-decoration: underline; }
.badge {
    display: inline-block;
    padding: 2px 10px;
    border-radius: 12px;
    font-size: 12px;
    font-weight: 600;
}
.badge-processed { background: #0cce6b22; color: var(--success); }
.badge-failed { background: #e9456022; color: var(--danger); }
.badge-queued, .badge-staged { background: #ffa62b22; color: var(--warning); }
.badge-ocr_done, .badge-extract_done { background: #00b4d822; color: var(--info); }
.badge-duplicate { background: #53348322; color: #b388ff; }
.badge-moved, .badge-embed_done { background: #0cce6b15; color: #8bc6a8; }
.btn {
    display: inline-block;
    padding: 6px 16px;
    border-radius: 6px;
    border: none;
    font-size: 13px;
    font-weight: 600;
    cursor: pointer;
    color: white;
    text-decoration: none;
}
.btn-primary { background: var(--accent); }
.btn-primary:hover { background: #d13350; }
.btn-secondary { background: var(--surface2); }
.btn-secondary:hover { background: var(--accent2); }
.detail-grid { display: grid; grid-template-columns: 180px 1fr; gap: 8px; margin: 16px 0; }
.detail-grid dt { color: var(--text-dim); font-size: 13px; }
.detail-grid dd { font-size: 14px; word-break: break-all; }
h1 { font-size: 22px; font-weight: 700; margin: 20px 0 8px; }
h2 { font-size: 17px; font-weight: 600; margin: 20px 0 8px; color: var(--text-dim); }
.section { background: var(--surface); border-radius: 10px; padding: 20px; margin: 16px 0; border: 1px solid var(--surface2); }
.actions { display: flex; gap: 8px; margin: 16px 0; }
.empty { text-align: center; color: var(--text-dim); padding: 40px; }
"#;

fn nav_html() -> String {
    r#"<nav>
        <span class="logo">docsort</span>
        <a href="/">Dashboard</a>
        <a href="/documents">All Documents</a>
        <a href="/documents?stage=failed">Failed</a>
        <a href="/documents?stage=processed">Processed</a>
    </nav>"#.to_string()
}

fn page(title: &str, body: &str) -> String {
    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
    <meta charset="utf-8">
    <meta name="viewport" content="width=device-width, initial-scale=1">
    <title>{title} - docsort</title>
    <style>{CSS}</style>
</head>
<body>
{nav}
<div class="container">
{body}
</div>
<script>
// Auto-refresh dashboard every 5 seconds
if (window.location.pathname === '/') {{
    setTimeout(() => window.location.reload(), 5000);
}}
</script>
</body>
</html>"#,
        nav = nav_html()
    )
}

fn stage_badge(stage: &str) -> String {
    format!(r#"<span class="badge badge-{stage}">{stage}</span>"#)
}

fn render_dashboard(
    counts: &[(String, i64)],
    total: i64,
    errors: &[Document],
    processed: &[Document],
) -> String {
    let mut cards = String::new();

    // Find specific counts
    let get_count = |name: &str| -> i64 {
        counts.iter().find(|(k, _)| k == name).map(|(_, v)| *v).unwrap_or(0)
    };

    let processed_n = get_count("processed");
    let failed_n = get_count("failed");
    let in_progress = total - processed_n - failed_n - get_count("duplicate");

    cards.push_str(&format!(
        r#"<a href="/documents" class="card"><div class="number">{total}</div><div class="label">Total</div></a>"#
    ));
    cards.push_str(&format!(
        r#"<a href="/documents?stage=processed" class="card success"><div class="number">{processed_n}</div><div class="label">Processed</div></a>"#
    ));
    cards.push_str(&format!(
        r#"<a href="/documents?stage=failed" class="card danger"><div class="number">{failed_n}</div><div class="label">Failed</div></a>"#
    ));
    cards.push_str(&format!(
        r#"<a href="/documents" class="card warning"><div class="number">{in_progress}</div><div class="label">In Progress</div></a>"#
    ));

    let mut errors_html = String::new();
    if !errors.is_empty() {
        errors_html.push_str(r#"<h2>Recent Errors</h2><div class="section"><table>
            <tr><th>ID</th><th>File</th><th>Error</th><th>Time</th><th></th></tr>"#);
        for doc in errors.iter().take(10) {
            let fname = std::path::Path::new(&doc.ingest_path)
                .file_name()
                .and_then(|f| f.to_str())
                .unwrap_or("?");
            let code = doc.error_code.as_deref().unwrap_or("?");
            errors_html.push_str(&format!(
                r#"<tr><td><a href="/documents/{id}">{id}</a></td><td>{fname}</td><td><code>{code}</code></td><td>{time}</td>
                <td><form method="post" action="/api/retry/{id}" style="display:inline"><button class="btn btn-primary" type="submit">Retry</button></form></td></tr>"#,
                id = doc.id,
                time = &doc.updated_at,
            ));
        }
        errors_html.push_str("</table></div>");

        errors_html.push_str(&format!(
            r#"<div class="actions"><form method="post" action="/api/retry-all"><button class="btn btn-secondary" type="submit">Retry All Failed</button></form></div>"#
        ));
    }

    let mut processed_html = String::new();
    if !processed.is_empty() {
        processed_html.push_str(r#"<h2>Recently Processed</h2><div class="section"><table>
            <tr><th>ID</th><th>Sender</th><th>Type</th><th>Date</th><th>Filename</th></tr>"#);
        for doc in processed.iter().rev().take(10) {
            processed_html.push_str(&format!(
                r#"<tr><td><a href="/documents/{id}">{id}</a></td><td>{sender}</td><td>{dtype}</td><td>{date}</td><td>{fname}</td></tr>"#,
                id = doc.id,
                sender = doc.sender.as_deref().unwrap_or("-"),
                dtype = doc.doc_type.as_deref().unwrap_or("-"),
                date = doc.doc_date.as_deref().unwrap_or("-"),
                fname = doc.final_filename.as_deref().unwrap_or("-"),
            ));
        }
        processed_html.push_str("</table></div>");
    }

    page("Dashboard", &format!(
        r#"<h1>Pipeline Dashboard</h1>
        <div class="cards">{cards}</div>
        {errors_html}
        {processed_html}"#
    ))
}

fn render_documents_list(docs: &[Document], stage_filter: &str) -> String {
    let filter_label = if stage_filter == "all" {
        "All Documents".to_string()
    } else {
        format!("Documents: {stage_filter}")
    };

    let mut rows = String::new();
    if docs.is_empty() {
        rows = r#"<tr><td colspan="6" class="empty">No documents found</td></tr>"#.to_string();
    } else {
        for doc in docs.iter().rev() {
            let fname = std::path::Path::new(&doc.ingest_path)
                .file_name()
                .and_then(|f| f.to_str())
                .unwrap_or("?");
            rows.push_str(&format!(
                r#"<tr>
                    <td><a href="/documents/{id}">{id}</a></td>
                    <td>{fname}</td>
                    <td>{badge}</td>
                    <td>{sender}</td>
                    <td>{dtype}</td>
                    <td>{time}</td>
                </tr>"#,
                id = doc.id,
                badge = stage_badge(doc.stage.as_str()),
                sender = doc.sender.as_deref().unwrap_or("-"),
                dtype = doc.doc_type.as_deref().unwrap_or("-"),
                time = &doc.updated_at,
            ));
        }
    }

    page(&filter_label, &format!(
        r#"<h1>{filter_label}</h1>
        <div class="section">
        <table>
            <tr><th>ID</th><th>File</th><th>Stage</th><th>Sender</th><th>Type</th><th>Updated</th></tr>
            {rows}
        </table>
        </div>"#
    ))
}

fn render_document_detail(doc: &Document) -> String {
    let fname = std::path::Path::new(&doc.ingest_path)
        .file_name()
        .and_then(|f| f.to_str())
        .unwrap_or("?");

    let mut actions = String::new();
    if doc.stage == DocumentStage::Failed {
        actions.push_str(&format!(
            r#"<form method="post" action="/api/retry/{id}" style="display:inline"><button class="btn btn-primary" type="submit">Retry</button></form> "#,
            id = doc.id
        ));
    }
    if doc.stage == DocumentStage::Failed || doc.stage == DocumentStage::Processed {
        actions.push_str(&format!(
            r#"<form method="post" action="/api/reocr/{id}" style="display:inline"><button class="btn btn-secondary" type="submit">Re-OCR</button></form> "#,
            id = doc.id
        ));
        actions.push_str(&format!(
            r#"<form method="post" action="/api/reextract/{id}" style="display:inline"><button class="btn btn-secondary" type="submit">Re-Extract</button></form>"#,
            id = doc.id
        ));
    }

    let detail_row = |label: &str, value: &str| -> String {
        if value.is_empty() || value == "-" {
            String::new()
        } else {
            format!("<dt>{label}</dt><dd>{value}</dd>")
        }
    };

    page(&format!("Document #{}", doc.id), &format!(
        r#"<h1>Document #{id}: {fname}</h1>
        <div class="actions">{actions}</div>
        <div class="section">
        <dl class="detail-grid">
            <dt>Stage</dt><dd>{badge}</dd>
            <dt>SHA256</dt><dd><code>{sha}</code></dd>
            <dt>Ingested</dt><dd>{ingest}</dd>
            <dt>Updated</dt><dd>{updated}</dd>
            {sender}
            {dtype}
            {date}
            {key_id}
            {title}
            {cluster}
            {final_fname}
            {final_path}
            {error_code}
            {llm_model}
            {prompt_ver}
        </dl>
        </div>"#,
        id = doc.id,
        badge = stage_badge(doc.stage.as_str()),
        sha = &doc.sha256,
        ingest = &doc.created_at,
        updated = &doc.updated_at,
        sender = detail_row("Sender", doc.sender.as_deref().unwrap_or("")),
        dtype = detail_row("Doc Type", doc.doc_type.as_deref().unwrap_or("")),
        date = detail_row("Doc Date", doc.doc_date.as_deref().unwrap_or("")),
        key_id = detail_row("Key ID", doc.key_id.as_deref().unwrap_or("")),
        title = detail_row("Title", doc.title.as_deref().unwrap_or("")),
        cluster = detail_row("Cluster Key", doc.cluster_key.as_deref().unwrap_or("")),
        final_fname = detail_row("Final Filename", doc.final_filename.as_deref().unwrap_or("")),
        final_path = detail_row("Final Path", doc.final_path.as_deref().unwrap_or("")),
        error_code = detail_row("Error Code", doc.error_code.as_deref().unwrap_or("")),
        llm_model = detail_row("LLM Model", doc.llm_model.as_deref().unwrap_or("")),
        prompt_ver = detail_row("Prompt Version", doc.prompt_version.as_deref().unwrap_or("")),
    ))
}
