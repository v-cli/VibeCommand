use super::get_connection;
use anyhow::Result;

pub struct HistoryItem {
    pub id: i64,
    pub input: String,
    pub command: String,
    pub exit_code: i32,
    pub created_at: String,
}

pub fn add_history(input: &str, command: &str, exit_code: i32) -> Result<()> {
    let conn = get_connection()?;
    conn.execute(
        "INSERT INTO history (input, command, exit_code) VALUES (?1, ?2, ?3)",
        (input, command, exit_code),
    )?;
    Ok(())
}

pub fn get_history(limit: usize) -> Result<Vec<HistoryItem>> {
    let conn = get_connection()?;
    let mut stmt = conn.prepare(
        "SELECT id, input, command, exit_code, created_at
         FROM history
         ORDER BY id DESC
         LIMIT ?1",
    )?;
    let history_iter = stmt.query_map([limit], |row| {
        Ok(HistoryItem {
            id: row.get(0)?,
            input: row.get(1)?,
            command: row.get(2)?,
            exit_code: row.get(3)?,
            created_at: row.get(4)?,
        })
    })?;

    let mut items = Vec::new();
    for item in history_iter {
        items.push(item?);
    }
    Ok(items)
}

pub fn search_history(query: &str, limit: usize) -> Result<Vec<HistoryItem>> {
    let conn = get_connection()?;
    let like_query = format!("%{}%", query);
    let mut stmt = conn.prepare(
        "SELECT id, input, command, exit_code, created_at
         FROM history
         WHERE input LIKE ?1 OR command LIKE ?1
         ORDER BY id DESC
         LIMIT ?2",
    )?;
    let rows = stmt.query_map((&like_query, limit), |row| {
        Ok(HistoryItem {
            id: row.get(0)?,
            input: row.get(1)?,
            command: row.get(2)?,
            exit_code: row.get(3)?,
            created_at: row.get(4)?,
        })
    })?;

    let mut items = Vec::new();
    for row in rows {
        items.push(row?);
    }
    Ok(items)
}

pub fn get_history_item(id: i64) -> Result<Option<HistoryItem>> {
    let conn = get_connection()?;
    let mut stmt = conn.prepare(
        "SELECT id, input, command, exit_code, created_at
         FROM history
         WHERE id = ?1",
    )?;
    let mut rows = stmt.query([id])?;
    if let Some(row) = rows.next()? {
        return Ok(Some(HistoryItem {
            id: row.get(0)?,
            input: row.get(1)?,
            command: row.get(2)?,
            exit_code: row.get(3)?,
            created_at: row.get(4)?,
        }));
    }
    Ok(None)
}

pub fn clear_history() -> Result<usize> {
    let conn = get_connection()?;
    let cleared = conn.execute("DELETE FROM history", [])?;
    Ok(cleared)
}
