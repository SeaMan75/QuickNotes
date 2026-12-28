use rusqlite::{Connection, Result, params};
use std::collections::HashSet;

#[derive(Clone, Debug)]
pub struct NoteNode {
    pub id: i64,
    pub parent_id: Option<i64>,
    pub title: String,
    pub content: String,
}

#[derive(Clone, Debug)]
pub struct TagNode {
    pub id: i64,
    pub parent_id: Option<i64>,
    pub name: String,
}

#[derive(Clone, Debug)]
pub struct AppSettings {
    pub editor_font_size: f32,
    pub ui_font_size: f32,
    pub hotkey_mods: u32, // 1=Alt, 2=Ctrl, 4=Shift, 8=Win
    pub hotkey_vk: u32,   // Win32 Virtual-Key code
    pub always_on_top: bool,
    pub autostart: bool,
    pub window_x: Option<f32>,
    pub window_y: Option<f32>,
    pub window_width: Option<f32>,
    pub window_height: Option<f32>,
    pub last_note_id: Option<i64>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            editor_font_size: 15.0,
            ui_font_size: 14.0,
            hotkey_mods: 1 | 2, // Ctrl + Alt
            hotkey_vk: 0x51,    // 'Q'
            always_on_top: false,
            autostart: false,
            window_x: None,
            window_y: None,
            window_width: None,
            window_height: None,
            last_note_id: None,
        }
    }
}

pub struct Database {
    conn: Connection,
}

impl Database {
    pub fn open(path: &str) -> Result<Self> {
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "
            PRAGMA journal_mode = DELETE;
            PRAGMA synchronous = NORMAL;
            PRAGMA foreign_keys = ON;

            CREATE TABLE IF NOT EXISTS notes (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                parent_id INTEGER REFERENCES notes(id) ON DELETE CASCADE,
                title TEXT NOT NULL,
                content TEXT NOT NULL DEFAULT '',
                sort_order INTEGER NOT NULL DEFAULT 0
            );

            CREATE TABLE IF NOT EXISTS tags (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                parent_id INTEGER REFERENCES tags(id) ON DELETE CASCADE,
                name TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS note_tags (
                note_id INTEGER NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
                tag_id INTEGER NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
                PRIMARY KEY (note_id, tag_id)
            );

            CREATE TABLE IF NOT EXISTS settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            ",
        )?;

        let db = Self { conn };
        db.seed_if_empty()?;
        Ok(db)
    }

    fn seed_if_empty(&self) -> Result<()> {
        let count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM notes", [], |r| r.get(0))?;
        if count == 0 {
            let demo_content = concat!(
                "Это ваш быстрый аутлайнер-шпаргалка.\n\n",
                "- Вызов/скрытие: Ctrl + Alt + Q (меняется в Настройках)\n",
                "- Быстрая новая тема: Ctrl + N\n",
                "- Скрыть в трей: Esc или крестик окна\n",
                "- Масштаб текста редактора: Ctrl + Колесо мыши\n",
                "- Поиск внизу фильтрует дерево и текст\n\n",
                "Пример строчного кода: `cargo build --release`\n\n",
                "Пример блока кода:\n\n",
                "```py\n",
                "def greet(name: str) -> str:\n",
                "    return f\"Привет, {name}!\"\n",
                "```\n\n",
                "```rust\n",
                "fn main() {\n",
                "    println!(\"Быстрый старт на Rust!\");\n",
                "}\n",
                "```"
            );
            let root_id = self.create_note(None, "Добро пожаловать", demo_content)?;
            let tag_root = self.create_tag(None, "Языки")?;
            let tag_py = self.create_tag(Some(tag_root), "Python")?;
            let tag_rs = self.create_tag(Some(tag_root), "Rust")?;
            self.toggle_note_tag(root_id, tag_py)?;
            self.toggle_note_tag(root_id, tag_rs)?;
        }
        Ok(())
    }

    fn get_setting(&self, key: &str) -> Option<String> {
        self.conn
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                params![key],
                |r| r.get::<_, String>(0),
            )
            .ok()
    }

    fn set_setting(&self, key: &str, value: &str) {
        let _ = self.conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        );
    }

    pub fn load_settings(&self) -> AppSettings {
        let def = AppSettings::default();
        AppSettings {
            editor_font_size: self
                .get_setting("font_size")
                .and_then(|v| v.parse().ok())
                .unwrap_or(def.editor_font_size),
            ui_font_size: self
                .get_setting("ui_font_size")
                .and_then(|v| v.parse().ok())
                .unwrap_or(def.ui_font_size),
            hotkey_mods: self
                .get_setting("hotkey_mods")
                .and_then(|v| v.parse().ok())
                .unwrap_or(def.hotkey_mods),
            hotkey_vk: self
                .get_setting("hotkey_vk")
                .and_then(|v| v.parse().ok())
                .unwrap_or(def.hotkey_vk),
            always_on_top: self
                .get_setting("always_on_top")
                .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
                .unwrap_or(def.always_on_top),
            autostart: self
                .get_setting("autostart")
                .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
                .unwrap_or(def.autostart),
            window_x: self.get_setting("window_x").and_then(|v| v.parse().ok()),
            window_y: self.get_setting("window_y").and_then(|v| v.parse().ok()),
            window_width: self
                .get_setting("window_width")
                .and_then(|v| v.parse().ok()),
            window_height: self
                .get_setting("window_height")
                .and_then(|v| v.parse().ok()),
            last_note_id: self
                .get_setting("last_note_id")
                .and_then(|v| v.parse().ok()),
        }
    }

    pub fn save_settings(&self, s: &AppSettings) {
        self.set_setting("font_size", &s.editor_font_size.to_string());
        self.set_setting("ui_font_size", &s.ui_font_size.to_string());
        self.set_setting("hotkey_mods", &s.hotkey_mods.to_string());
        self.set_setting("hotkey_vk", &s.hotkey_vk.to_string());
        self.set_setting("always_on_top", if s.always_on_top { "1" } else { "0" });
        self.set_setting("autostart", if s.autostart { "1" } else { "0" });
        if let Some(x) = s.window_x {
            self.set_setting("window_x", &x.to_string());
        }
        if let Some(y) = s.window_y {
            self.set_setting("window_y", &y.to_string());
        }
        if let Some(w) = s.window_width {
            self.set_setting("window_width", &w.to_string());
        }
        if let Some(h) = s.window_height {
            self.set_setting("window_height", &h.to_string());
        }
        match s.last_note_id {
            Some(nid) => self.set_setting("last_note_id", &nid.to_string()),
            None => {
                let _ = self
                    .conn
                    .execute("DELETE FROM settings WHERE key = 'last_note_id'", []);
            }
        }
    }

    pub fn get_all_notes(&self) -> Result<Vec<NoteNode>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, parent_id, title, content FROM notes ORDER BY sort_order, id")?;
        let rows = stmt.query_map([], |row| {
            Ok(NoteNode {
                id: row.get(0)?,
                parent_id: row.get(1)?,
                title: row.get(2)?,
                content: row.get(3)?,
            })
        })?;
        rows.collect()
    }

    pub fn create_note(&self, parent_id: Option<i64>, title: &str, content: &str) -> Result<i64> {
        let next_order: i64 = self.conn.query_row(
            "SELECT COALESCE(MAX(sort_order), -1) + 1 FROM notes WHERE parent_id IS ?1",
            params![parent_id],
            |r| r.get(0),
        )?;
        self.conn.execute(
            "INSERT INTO notes (parent_id, title, content, sort_order) VALUES (?1, ?2, ?3, ?4)",
            params![parent_id, title, content, next_order],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn update_note(&self, id: i64, title: &str, content: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE notes SET title = ?1, content = ?2 WHERE id = ?3",
            params![title, content, id],
        )?;
        Ok(())
    }

    pub fn move_note(&self, id: i64, new_parent_id: Option<i64>) -> Result<()> {
        let next_order: i64 = self.conn.query_row(
            "SELECT COALESCE(MAX(sort_order), -1) + 1 FROM notes WHERE parent_id IS ?1",
            params![new_parent_id],
            |r| r.get(0),
        )?;
        self.conn.execute(
            "UPDATE notes SET parent_id = ?1, sort_order = ?2 WHERE id = ?3",
            params![new_parent_id, next_order, id],
        )?;
        Ok(())
    }

    pub fn reorder_note_relative(&self, drag_id: i64, target_id: i64, before: bool) -> Result<()> {
        let target_parent_id: Option<i64> = self.conn.query_row(
            "SELECT parent_id FROM notes WHERE id = ?1",
            params![target_id],
            |r| r.get(0),
        )?;

        let mut stmt = self
            .conn
            .prepare("SELECT id FROM notes WHERE parent_id IS ?1 ORDER BY sort_order, id")?;
        let rows = stmt.query_map(params![target_parent_id], |r| r.get::<_, i64>(0))?;
        let mut siblings: Vec<i64> = rows.filter_map(Result::ok).collect();

        siblings.retain(|&id| id != drag_id);
        if let Some(pos) = siblings.iter().position(|&id| id == target_id) {
            let insert_idx = if before { pos } else { pos + 1 };
            siblings.insert(insert_idx, drag_id);
        } else {
            siblings.push(drag_id);
        }

        for (idx, note_id) in siblings.iter().enumerate() {
            self.conn.execute(
                "UPDATE notes SET parent_id = ?1, sort_order = ?2 WHERE id = ?3",
                params![target_parent_id, idx as i64, note_id],
            )?;
        }
        Ok(())
    }

    pub fn delete_note(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM notes WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn get_all_tags(&self) -> Result<Vec<TagNode>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, parent_id, name FROM tags ORDER BY name, id")?;
        let rows = stmt.query_map([], |row| {
            Ok(TagNode {
                id: row.get(0)?,
                parent_id: row.get(1)?,
                name: row.get(2)?,
            })
        })?;
        rows.collect()
    }

    pub fn create_tag(&self, parent_id: Option<i64>, name: &str) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO tags (parent_id, name) VALUES (?1, ?2)",
            params![parent_id, name],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn get_or_create_tag_path(&self, raw_path: &str) -> Result<Option<i64>> {
        let parts: Vec<&str> = raw_path
            .split(['/', '\\'])
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect();

        if parts.is_empty() {
            return Ok(None);
        }

        let mut current_parent: Option<i64> = None;
        for part in parts {
            let existing: Option<i64> = self
                .conn
                .query_row(
                    "SELECT id FROM tags WHERE parent_id IS ?1 AND LOWER(name) = LOWER(?2) LIMIT 1",
                    params![current_parent, part],
                    |r| r.get(0),
                )
                .ok();

            let tag_id = match existing {
                Some(id) => id,
                None => self.create_tag(current_parent, part)?,
            };
            current_parent = Some(tag_id);
        }

        Ok(current_parent)
    }

    pub fn move_tag(&self, id: i64, new_parent_id: Option<i64>) -> Result<()> {
        self.conn.execute(
            "UPDATE tags SET parent_id = ?1 WHERE id = ?2",
            params![new_parent_id, id],
        )?;
        Ok(())
    }

    pub fn delete_tag(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM tags WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn get_note_tags(&self, note_id: i64) -> Result<HashSet<i64>> {
        let mut stmt = self
            .conn
            .prepare("SELECT tag_id FROM note_tags WHERE note_id = ?1")?;
        let rows = stmt.query_map(params![note_id], |row| row.get(0))?;
        let mut set = HashSet::new();
        for r in rows {
            set.insert(r?);
        }
        Ok(set)
    }

    pub fn toggle_note_tag(&self, note_id: i64, tag_id: i64) -> Result<()> {
        let exists: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM note_tags WHERE note_id = ?1 AND tag_id = ?2",
            params![note_id, tag_id],
            |r| r.get(0),
        )?;
        if exists > 0 {
            self.conn.execute(
                "DELETE FROM note_tags WHERE note_id = ?1 AND tag_id = ?2",
                params![note_id, tag_id],
            )?;
        } else {
            self.conn.execute(
                "INSERT INTO note_tags (note_id, tag_id) VALUES (?1, ?2)",
                params![note_id, tag_id],
            )?;
        }
        Ok(())
    }

    pub fn get_notes_for_tag_subtree(&self, root_tag_id: i64) -> Result<HashSet<i64>> {
        let mut stmt = self.conn.prepare(
            "
            WITH RECURSIVE subtags(id) AS (
                SELECT ?1
                UNION ALL
                SELECT t.id FROM tags t JOIN subtags s ON t.parent_id = s.id
            )
            SELECT DISTINCT nt.note_id
            FROM note_tags nt
            JOIN subtags s ON nt.tag_id = s.id
            ",
        )?;
        let rows = stmt.query_map(params![root_tag_id], |row| row.get(0))?;
        let mut set = HashSet::new();
        for r in rows {
            set.insert(r?);
        }
        Ok(set)
    }
}
