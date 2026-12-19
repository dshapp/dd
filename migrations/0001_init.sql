CREATE TABLE IF NOT EXISTS users (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL UNIQUE,
    pw_hash TEXT NOT NULL,
    role TEXT NOT NULL DEFAULT 'admin'
);

CREATE TABLE IF NOT EXISTS tasks (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    gid TEXT,
    source TEXT NOT NULL,
    kind TEXT NOT NULL,
    name TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL DEFAULT 'queued',
    total INTEGER NOT NULL DEFAULT 0,
    completed INTEGER NOT NULL DEFAULT 0,
    error TEXT,
    options TEXT NOT NULL DEFAULT '{}',
    auto_organize INTEGER NOT NULL DEFAULT 1,
    content_path TEXT,
    organized_path TEXT,
    resubmits INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    finished_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_tasks_status ON tasks(status);

CREATE TABLE IF NOT EXISTS library_items (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    rel_path TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL,
    category TEXT NOT NULL DEFAULT '',
    kind TEXT NOT NULL DEFAULT 'other',
    ext TEXT NOT NULL DEFAULT '',
    size INTEGER NOT NULL DEFAULT 0,
    mtime INTEGER NOT NULL DEFAULT 0,
    added_at TEXT NOT NULL,
    duration REAL,
    width INTEGER,
    height INTEGER,
    vcodec TEXT,
    acodec TEXT,
    probed INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS idx_lib_category ON library_items(category);
CREATE INDEX IF NOT EXISTS idx_lib_kind ON library_items(kind);
CREATE INDEX IF NOT EXISTS idx_lib_added ON library_items(added_at);

CREATE VIRTUAL TABLE IF NOT EXISTS library_fts USING fts5(
    rel_path, content='library_items', content_rowid='id', tokenize='trigram'
);
CREATE TRIGGER IF NOT EXISTS lib_ai AFTER INSERT ON library_items BEGIN
    INSERT INTO library_fts(rowid, rel_path) VALUES (new.id, new.rel_path);
END;
CREATE TRIGGER IF NOT EXISTS lib_ad AFTER DELETE ON library_items BEGIN
    INSERT INTO library_fts(library_fts, rowid, rel_path) VALUES ('delete', old.id, old.rel_path);
END;
CREATE TRIGGER IF NOT EXISTS lib_au AFTER UPDATE OF rel_path ON library_items BEGIN
    INSERT INTO library_fts(library_fts, rowid, rel_path) VALUES ('delete', old.id, old.rel_path);
    INSERT INTO library_fts(rowid, rel_path) VALUES (new.id, new.rel_path);
END;

CREATE TABLE IF NOT EXISTS organize_log (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    batch TEXT NOT NULL,
    task_id INTEGER,
    from_path TEXT NOT NULL,
    to_path TEXT NOT NULL,
    mode TEXT NOT NULL DEFAULT 'move',
    category TEXT NOT NULL,
    title TEXT NOT NULL,
    method TEXT NOT NULL,
    state TEXT NOT NULL DEFAULT 'pending',
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_org_batch ON organize_log(batch);

CREATE TABLE IF NOT EXISTS rss_subscriptions (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL,
    url TEXT NOT NULL,
    filter TEXT NOT NULL DEFAULT '',
    enabled INTEGER NOT NULL DEFAULT 1,
    initialized INTEGER NOT NULL DEFAULT 0,
    last_checked TEXT,
    last_error TEXT
);
CREATE TABLE IF NOT EXISTS rss_seen (
    sub_id INTEGER NOT NULL,
    guid TEXT NOT NULL,
    PRIMARY KEY (sub_id, guid)
);

CREATE TABLE IF NOT EXISTS kv_cache (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL,
    created_at TEXT NOT NULL
);
