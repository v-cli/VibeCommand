pub mod history;

use rusqlite::Connection;
use std::fs;
use std::path::PathBuf;

pub fn get_connection() -> anyhow::Result<Connection> {
    let mut path = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
    path.push("vibecommand");
    fs::create_dir_all(&path).ok();
    path.push("vibecommand.db");

    let conn = Connection::open(path)?;
    conn.execute(
        "CREATE TABLE IF NOT EXISTS history (
            id INTEGER PRIMARY KEY,
            input TEXT,
            command TEXT,
            exit_code INTEGER,
            created_at DATETIME DEFAULT CURRENT_TIMESTAMP
        )",
        [],
    )?;
    Ok(conn)
}
