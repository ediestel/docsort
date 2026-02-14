CREATE TABLE IF NOT EXISTS documents (
    id                    INTEGER PRIMARY KEY AUTOINCREMENT,
    ingest_path           TEXT NOT NULL,
    sha256                TEXT UNIQUE NOT NULL,
    original_ext          TEXT,
    staged_path           TEXT,
    normalized_pdf        TEXT,
    ocr_pdf               TEXT,
    ocr_sidecar           TEXT,
    ocr_clean             TEXT,
    llm_json              TEXT,
    llm_raw_path          TEXT,
    doc_type              TEXT,
    sender                TEXT,
    doc_date              TEXT,
    key_id                TEXT,
    title                 TEXT,
    filename_suggestion   TEXT,
    template_sig          TEXT,
    template_sig_version  TEXT,
    cluster_key           TEXT,
    final_filename        TEXT,
    final_path            TEXT,
    stage                 TEXT NOT NULL,
    error_code            TEXT,
    error_detail_path     TEXT,
    prompt_version        TEXT,
    extract_schema_version TEXT,
    llm_model             TEXT,
    embed_model           TEXT,
    created_at            TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at            TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS embeddings (
    doc_id     INTEGER UNIQUE REFERENCES documents(id) ON DELETE CASCADE,
    model      TEXT NOT NULL,
    dim        INTEGER NOT NULL,
    vector     BLOB NOT NULL,
    faiss_id   INTEGER UNIQUE,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS documents_sha_idx     ON documents(sha256);
CREATE INDEX IF NOT EXISTS documents_stage_idx   ON documents(stage);
CREATE INDEX IF NOT EXISTS documents_cluster_idx ON documents(cluster_key);
CREATE INDEX IF NOT EXISTS documents_sender_date ON documents(sender, doc_date);
