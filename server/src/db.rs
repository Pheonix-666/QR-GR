use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Serialize)]
pub struct Category {
    pub id: i64,
    pub name: String,
    pub display_name: String,
    pub icon: String,
    pub created_at: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Template {
    pub id: i64,
    pub category: String,
    pub text: String,
    pub sentiment: String,
    pub tags: String,
    pub normalized_hash: String,
    pub usage_count: i64,
    pub last_used_at: Option<String>,
    pub created_at: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TemplatesPage {
    pub rows: Vec<Template>,
    pub total: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Business {
    pub id: String,
    pub name: String,
    pub category: String,
    pub review_link: String,
    pub link_type: String,
    pub form_entry_id: String,
    pub brand_color: String,
    pub frame_style: String,
    pub call_to_action: String,
    pub notes: String,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
    pub total_scans: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub available_templates: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct QrCodeRecord {
    pub id: String,
    pub business_id: String,
    pub title: String,
    pub assigned_template_id: Option<i64>,
    pub scan_count: i64,
    pub created_at: Option<String>,
    pub assigned_template_text: Option<String>,
    pub assigned_template_category: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CategoryCount {
    pub category: String,
    pub count: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    pub total_businesses: i64,
    pub total_templates: i64,
    pub total_scans: i64,
    pub total_categories: i64,
    pub total_qr_codes: i64,
    pub category_breakdown: Vec<CategoryCount>,
}

pub struct NewBusiness<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub category: &'a str,
    pub review_link: &'a str,
    pub link_type: &'a str,
    pub form_entry_id: &'a str,
    pub brand_color: &'a str,
    pub frame_style: &'a str,
    pub call_to_action: &'a str,
    pub notes: &'a str,
}

pub struct SeedTemplate {
    pub category: &'static str,
    pub text: &'static str,
    pub sentiment: &'static str,
    pub tags: &'static str,
}

pub struct ImportSummary {
    pub imported: usize,
    pub duplicates: usize,
    pub skipped: usize,
}

pub enum AddTemplateResult {
    Created(i64),
    Duplicate,
}

pub struct Database {
    pub conn: Connection,
}

/// Normalize text for duplicate detection (matches JS `normalizeText`).
pub fn normalize_text(text: &str) -> String {
    let mut out = String::new();
    let mut prev_space = true;
    for ch in text.to_lowercase().chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            out.push(ch);
            prev_space = false;
        } else if ch.is_whitespace() && !prev_space {
            out.push(' ');
            prev_space = true;
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

pub fn capitalize_first(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        None => String::new(),
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
    }
}

impl Database {
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                let _ = fs::create_dir_all(parent);
            }
        }
        let conn = Connection::open(path)?;
        let db = Self { conn };
        db.init()?;
        Ok(db)
    }

    #[cfg(test)]
    pub fn open_in_memory() -> rusqlite::Result<Self> {
        let conn = Connection::open_in_memory()?;
        let db = Self { conn };
        db.init()?;
        Ok(db)
    }

    fn init(&self) -> rusqlite::Result<()> {
        self.conn.pragma_update(None, "journal_mode", "WAL")?;
        self.conn.pragma_update(None, "foreign_keys", "ON")?;
        self.conn.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS categories (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                name TEXT UNIQUE NOT NULL,
                display_name TEXT NOT NULL,
                icon TEXT DEFAULT 'building',
                created_at DATETIME DEFAULT CURRENT_TIMESTAMP
            );

            CREATE TABLE IF NOT EXISTS templates (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                category TEXT NOT NULL,
                text TEXT NOT NULL,
                sentiment TEXT DEFAULT 'positive',
                tags TEXT DEFAULT 'general',
                normalized_hash TEXT NOT NULL,
                usage_count INTEGER DEFAULT 0,
                last_used_at DATETIME,
                created_at DATETIME DEFAULT CURRENT_TIMESTAMP
            );

            CREATE INDEX IF NOT EXISTS idx_templates_category ON templates(category);
            CREATE INDEX IF NOT EXISTS idx_templates_hash ON templates(normalized_hash);

            CREATE TABLE IF NOT EXISTS businesses (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                category TEXT NOT NULL,
                review_link TEXT NOT NULL,
                link_type TEXT DEFAULT 'google_review',
                form_entry_id TEXT DEFAULT '',
                brand_color TEXT DEFAULT '#1a73e8',
                frame_style TEXT DEFAULT 'branded-card',
                call_to_action TEXT DEFAULT 'Scan to share your feedback & review on Google!',
                notes TEXT DEFAULT '',
                created_at DATETIME DEFAULT CURRENT_TIMESTAMP,
                updated_at DATETIME DEFAULT CURRENT_TIMESTAMP
            );

            CREATE TABLE IF NOT EXISTS scan_history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                business_id TEXT NOT NULL,
                template_id INTEGER NOT NULL,
                scanned_at DATETIME DEFAULT CURRENT_TIMESTAMP,
                ip_hash TEXT,
                user_agent TEXT,
                FOREIGN KEY(business_id) REFERENCES businesses(id) ON DELETE CASCADE,
                FOREIGN KEY(template_id) REFERENCES templates(id) ON DELETE CASCADE
            );

            CREATE INDEX IF NOT EXISTS idx_scan_history_biz ON scan_history(business_id);

            CREATE TABLE IF NOT EXISTS qr_codes (
                id TEXT PRIMARY KEY,
                business_id TEXT NOT NULL,
                title TEXT DEFAULT 'Default Counter QR',
                assigned_template_id INTEGER,
                scan_count INTEGER DEFAULT 0,
                created_at DATETIME DEFAULT CURRENT_TIMESTAMP,
                FOREIGN KEY(business_id) REFERENCES businesses(id) ON DELETE CASCADE
            );

            CREATE INDEX IF NOT EXISTS idx_qr_codes_biz ON qr_codes(business_id);
            ",
        )?;
        Ok(())
    }

    pub fn get_all_categories(&self) -> rusqlite::Result<Vec<Category>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, display_name, COALESCE(icon, 'building'), created_at
             FROM categories
             ORDER BY display_name ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(Category {
                id: row.get(0)?,
                name: row.get(1)?,
                display_name: row.get(2)?,
                icon: row.get(3)?,
                created_at: row.get(4)?,
            })
        })?;
        rows.collect()
    }

    pub fn upsert_category(&self, name: &str, display_name: &str, icon: &str) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT INTO categories (name, display_name, icon)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(name) DO UPDATE SET display_name = excluded.display_name",
            params![name.trim().to_lowercase(), display_name.trim(), icon],
        )?;
        Ok(())
    }

    fn ensure_category(&self, clean_cat: &str) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT OR IGNORE INTO categories (name, display_name) VALUES (?1, ?2)",
            params![clean_cat, capitalize_first(clean_cat)],
        )?;
        Ok(())
    }

    pub fn count_templates_by_category(&self) -> rusqlite::Result<Vec<CategoryCount>> {
        let mut stmt = self.conn.prepare(
            "SELECT category, COUNT(*) as count FROM templates GROUP BY category",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(CategoryCount {
                category: row.get(0)?,
                count: row.get(1)?,
            })
        })?;
        rows.collect()
    }

    pub fn get_templates(
        &self,
        category: Option<&str>,
        search: Option<&str>,
        limit: i64,
        offset: i64,
    ) -> rusqlite::Result<TemplatesPage> {
        let mut where_sql = String::from(" WHERE 1=1");
        let mut filter_values: Vec<String> = Vec::new();

        if let Some(cat) = category {
            let trimmed = cat.trim().to_lowercase();
            if !trimmed.is_empty() && trimmed != "all" {
                where_sql.push_str(" AND category = ?");
                filter_values.push(trimmed);
            }
        }

        if let Some(q) = search {
            let trimmed = q.trim();
            if !trimmed.is_empty() {
                where_sql.push_str(" AND (text LIKE ? OR tags LIKE ?)");
                let pattern = format!("%{trimmed}%");
                filter_values.push(pattern.clone());
                filter_values.push(pattern);
            }
        }

        let count_sql = format!("SELECT COUNT(*) FROM templates{where_sql}");
        let total: i64 = self.conn.query_row(
            &count_sql,
            rusqlite::params_from_iter(filter_values.iter()),
            |row| row.get(0),
        )?;

        let data_sql = format!(
            "SELECT id, category, text, COALESCE(sentiment, 'positive'), COALESCE(tags, 'general'),
                    normalized_hash, COALESCE(usage_count, 0), last_used_at, created_at
             FROM templates{where_sql}
             ORDER BY id DESC LIMIT ? OFFSET ?"
        );
        let mut stmt = self.conn.prepare(&data_sql)?;
        let mut params_vec: Vec<rusqlite::types::Value> = filter_values
            .into_iter()
            .map(rusqlite::types::Value::Text)
            .collect();
        params_vec.push(rusqlite::types::Value::Integer(limit.max(0)));
        params_vec.push(rusqlite::types::Value::Integer(offset.max(0)));

        let rows = stmt
            .query_map(rusqlite::params_from_iter(params_vec.iter()), map_template)?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        Ok(TemplatesPage { rows, total })
    }

    pub fn add_template(
        &self,
        category: &str,
        text: &str,
        sentiment: &str,
        tags: &str,
    ) -> rusqlite::Result<AddTemplateResult> {
        let clean_text = text.trim();
        let clean_cat = category.trim().to_lowercase();
        let hash = normalize_text(clean_text);

        let existing: Option<i64> = self
            .conn
            .query_row(
                "SELECT id FROM templates WHERE normalized_hash = ?1 AND category = ?2",
                params![hash, clean_cat],
                |row| row.get(0),
            )
            .optional()?;

        if existing.is_some() {
            return Ok(AddTemplateResult::Duplicate);
        }

        self.ensure_category(&clean_cat)?;
        self.conn.execute(
            "INSERT INTO templates (category, text, sentiment, tags, normalized_hash)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![clean_cat, clean_text, sentiment, tags, hash],
        )?;
        Ok(AddTemplateResult::Created(self.conn.last_insert_rowid()))
    }

    pub fn delete_template(&self, id: i64) -> rusqlite::Result<()> {
        self.conn
            .execute("DELETE FROM templates WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn bulk_import_templates(&mut self, items: &[SeedTemplate]) -> rusqlite::Result<ImportSummary> {
        let mut summary = ImportSummary {
            imported: 0,
            duplicates: 0,
            skipped: 0,
        };

        let tx = self.conn.transaction()?;
        {
            let mut check_stmt = tx.prepare(
                "SELECT id FROM templates WHERE normalized_hash = ?1 AND category = ?2",
            )?;
            let mut insert_cat_stmt = tx.prepare(
                "INSERT OR IGNORE INTO categories (name, display_name) VALUES (?1, ?2)",
            )?;
            let mut insert_stmt = tx.prepare(
                "INSERT INTO templates (category, text, sentiment, tags, normalized_hash)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
            )?;

            for item in items {
                let text = item.text.trim();
                let category = item.category.trim().to_lowercase();
                if text.is_empty() {
                    summary.skipped += 1;
                    continue;
                }
                let hash = normalize_text(text);
                let exists: Option<i64> = check_stmt
                    .query_row(params![hash, category], |row| row.get(0))
                    .optional()?;
                if exists.is_some() {
                    summary.duplicates += 1;
                    continue;
                }
                insert_cat_stmt.execute(params![category, capitalize_first(&category)])?;
                insert_stmt.execute(params![
                    category,
                    text,
                    item.sentiment.trim(),
                    item.tags.trim(),
                    hash
                ])?;
                summary.imported += 1;
            }
        }
        tx.commit()?;
        Ok(summary)
    }

    pub fn get_random_template_for_business(
        &self,
        business_id: &str,
        category: &str,
    ) -> rusqlite::Result<Option<Template>> {
        let clean_cat = category.trim().to_lowercase();

        // 1. Recent template IDs served to this business (last 15 scans)
        let mut recent_stmt = self.conn.prepare(
            "SELECT template_id FROM scan_history
             WHERE business_id = ?1
             ORDER BY scanned_at DESC, id DESC
             LIMIT 15",
        )?;
        let recent_ids: Vec<i64> = recent_stmt
            .query_map(params![business_id], |row| row.get(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        // 2. Query candidates in this category excluding recent IDs
        let mut candidates = if !recent_ids.is_empty() {
            let placeholders = vec!["?"; recent_ids.len()].join(",");
            let sql = format!(
                "SELECT id, category, text, COALESCE(sentiment, 'positive'), COALESCE(tags, 'general'),
                        normalized_hash, COALESCE(usage_count, 0), last_used_at, created_at
                 FROM templates
                 WHERE category = ? AND id NOT IN ({placeholders})
                 ORDER BY usage_count ASC, last_used_at ASC, RANDOM()
                 LIMIT 20"
            );
            let mut params_vec: Vec<rusqlite::types::Value> =
                vec![rusqlite::types::Value::Text(clean_cat.clone())];
            for id in &recent_ids {
                params_vec.push(rusqlite::types::Value::Integer(*id));
            }
            let mut stmt = self.conn.prepare(&sql)?;
            let rows = stmt
                .query_map(rusqlite::params_from_iter(params_vec.iter()), map_template)?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            rows
        } else {
            let mut stmt = self.conn.prepare(
                "SELECT id, category, text, COALESCE(sentiment, 'positive'), COALESCE(tags, 'general'),
                        normalized_hash, COALESCE(usage_count, 0), last_used_at, created_at
                 FROM templates
                 WHERE category = ?1
                 ORDER BY usage_count ASC, last_used_at ASC, RANDOM()
                 LIMIT 20",
            )?;
            let rows = stmt
                .query_map(params![clean_cat], map_template)?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            rows
        };

        // 3. Fallback: least recently used in this category (small datasets)
        if candidates.is_empty() {
            let mut stmt = self.conn.prepare(
                "SELECT id, category, text, COALESCE(sentiment, 'positive'), COALESCE(tags, 'general'),
                        normalized_hash, COALESCE(usage_count, 0), last_used_at, created_at
                 FROM templates
                 WHERE category = ?1
                 ORDER BY last_used_at ASC, usage_count ASC, RANDOM()
                 LIMIT 10",
            )?;
            candidates = stmt
                .query_map(params![clean_cat], map_template)?
                .collect::<rusqlite::Result<Vec<_>>>()?;
        }

        // 4. Secondary fallback: any template
        if candidates.is_empty() {
            let mut stmt = self.conn.prepare(
                "SELECT id, category, text, COALESCE(sentiment, 'positive'), COALESCE(tags, 'general'),
                        normalized_hash, COALESCE(usage_count, 0), last_used_at, created_at
                 FROM templates
                 ORDER BY RANDOM()
                 LIMIT 5",
            )?;
            candidates = stmt
                .query_map([], map_template)?
                .collect::<rusqlite::Result<Vec<_>>>()?;
        }

        if candidates.is_empty() {
            return Ok(None);
        }

        let idx = rand::Rng::gen_range(&mut rand::thread_rng(), 0..candidates.len());
        let selected = candidates.swap_remove(idx);

        // Update usage stats & record scan history
        if let Err(e) = self.conn.execute(
            "UPDATE templates SET usage_count = usage_count + 1, last_used_at = CURRENT_TIMESTAMP WHERE id = ?1",
            params![selected.id],
        ) {
            eprintln!("Error updating template usage: {e}");
        }
        if let Err(e) = self.conn.execute(
            "INSERT INTO scan_history (business_id, template_id) VALUES (?1, ?2)",
            params![business_id, selected.id],
        ) {
            eprintln!("Error logging scan history: {e}");
        }

        Ok(Some(selected))
    }

    pub fn get_all_businesses(&self) -> rusqlite::Result<Vec<Business>> {
        let mut stmt = self.conn.prepare(
            "SELECT b.id, b.name, b.category, b.review_link,
                    COALESCE(b.link_type, 'google_review'), COALESCE(b.form_entry_id, ''),
                    COALESCE(b.brand_color, '#1a73e8'), COALESCE(b.frame_style, 'branded-card'),
                    COALESCE(b.call_to_action, 'Scan to share your feedback & review on Google!'),
                    COALESCE(b.notes, ''), b.created_at, b.updated_at,
                    (SELECT COUNT(*) FROM scan_history s WHERE s.business_id = b.id) as total_scans,
                    (SELECT COUNT(*) FROM templates t WHERE t.category = b.category) as available_templates
             FROM businesses b
             ORDER BY b.created_at DESC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(Business {
                id: row.get(0)?,
                name: row.get(1)?,
                category: row.get(2)?,
                review_link: row.get(3)?,
                link_type: row.get(4)?,
                form_entry_id: row.get(5)?,
                brand_color: row.get(6)?,
                frame_style: row.get(7)?,
                call_to_action: row.get(8)?,
                notes: row.get(9)?,
                created_at: row.get(10)?,
                updated_at: row.get(11)?,
                total_scans: row.get(12)?,
                available_templates: Some(row.get(13)?),
            })
        })?;
        rows.collect()
    }

    pub fn get_business_by_id(&self, id: &str) -> rusqlite::Result<Option<Business>> {
        self.conn
            .query_row(
                "SELECT b.id, b.name, b.category, b.review_link,
                        COALESCE(b.link_type, 'google_review'), COALESCE(b.form_entry_id, ''),
                        COALESCE(b.brand_color, '#1a73e8'), COALESCE(b.frame_style, 'branded-card'),
                        COALESCE(b.call_to_action, 'Scan to share your feedback & review on Google!'),
                        COALESCE(b.notes, ''), b.created_at, b.updated_at,
                        (SELECT COUNT(*) FROM scan_history s WHERE s.business_id = b.id) as total_scans
                 FROM businesses b
                 WHERE b.id = ?1",
                params![id],
                |row| {
                    Ok(Business {
                        id: row.get(0)?,
                        name: row.get(1)?,
                        category: row.get(2)?,
                        review_link: row.get(3)?,
                        link_type: row.get(4)?,
                        form_entry_id: row.get(5)?,
                        brand_color: row.get(6)?,
                        frame_style: row.get(7)?,
                        call_to_action: row.get(8)?,
                        notes: row.get(9)?,
                        created_at: row.get(10)?,
                        updated_at: row.get(11)?,
                        total_scans: row.get(12)?,
                        available_templates: None,
                    })
                },
            )
            .optional()
    }

    pub fn create_business(&self, biz: &NewBusiness<'_>) -> rusqlite::Result<Business> {
        let clean_cat = biz.category.trim().to_lowercase();
        self.ensure_category(&clean_cat)?;

        self.conn.execute(
            "INSERT INTO businesses (
                id, name, category, review_link, link_type, form_entry_id,
                brand_color, frame_style, call_to_action, notes
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                biz.id,
                biz.name.trim(),
                clean_cat,
                biz.review_link.trim(),
                biz.link_type,
                biz.form_entry_id.trim(),
                biz.brand_color,
                biz.frame_style,
                biz.call_to_action,
                biz.notes.trim(),
            ],
        )?;

        self.get_business_by_id(biz.id)?
            .ok_or(rusqlite::Error::QueryReturnedNoRows)
    }

    pub fn delete_business(&self, id: &str) -> rusqlite::Result<()> {
        self.conn
            .execute("DELETE FROM businesses WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn save_qr_code(
        &self,
        id: &str,
        business_id: &str,
        title: &str,
        assigned_template_id: Option<i64>,
    ) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT INTO qr_codes (id, business_id, title, assigned_template_id)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(id) DO UPDATE SET
               title = excluded.title,
               assigned_template_id = excluded.assigned_template_id",
            params![id, business_id, title, assigned_template_id],
        )?;
        Ok(())
    }

    pub fn get_qr_code_by_id(&self, id: &str) -> rusqlite::Result<Option<QrCodeRecord>> {
        self.conn
            .query_row(
                "SELECT q.id, q.business_id, COALESCE(q.title, 'Default Counter QR'),
                        q.assigned_template_id, COALESCE(q.scan_count, 0), q.created_at,
                        t.text, t.category
                 FROM qr_codes q
                 LEFT JOIN templates t ON q.assigned_template_id = t.id
                 WHERE q.id = ?1",
                params![id],
                |row| {
                    Ok(QrCodeRecord {
                        id: row.get(0)?,
                        business_id: row.get(1)?,
                        title: row.get(2)?,
                        assigned_template_id: row.get(3)?,
                        scan_count: row.get(4)?,
                        created_at: row.get(5)?,
                        assigned_template_text: row.get(6)?,
                        assigned_template_category: row.get(7)?,
                    })
                },
            )
            .optional()
    }

    pub fn increment_qr_scan(&self, id: &str) -> rusqlite::Result<()> {
        self.conn.execute(
            "UPDATE qr_codes SET scan_count = scan_count + 1 WHERE id = ?1",
            params![id],
        )?;
        Ok(())
    }

    pub fn count_businesses(&self) -> rusqlite::Result<i64> {
        self.conn
            .query_row("SELECT COUNT(*) FROM businesses", [], |r| r.get(0))
    }

    /// Generates a clean, unique URL slug (`storename`, then `storename-2`, `storename-3`, ...).
    pub fn unique_business_slug(&self, base: &str) -> rusqlite::Result<String> {
        let mut candidate = base.to_string();
        let mut counter: u32 = 2;
        loop {
            let exists: Option<String> = self
                .conn
                .query_row(
                    "SELECT id FROM businesses WHERE id = ?1",
                    params![candidate],
                    |r| r.get(0),
                )
                .optional()?;
            if exists.is_none() {
                return Ok(candidate);
            }
            candidate = format!("{base}-{counter}");
            counter += 1;
        }
    }

    pub fn get_stats(&self) -> rusqlite::Result<Stats> {
        let total_businesses = self.count_businesses()?;
        let total_templates: i64 =
            self.conn
                .query_row("SELECT COUNT(*) FROM templates", [], |r| r.get(0))?;
        let total_scans: i64 =
            self.conn
                .query_row("SELECT COUNT(*) FROM scan_history", [], |r| r.get(0))?;
        let total_categories: i64 =
            self.conn
                .query_row("SELECT COUNT(*) FROM categories", [], |r| r.get(0))?;
        let total_qr_codes: i64 =
            self.conn
                .query_row("SELECT COUNT(*) FROM qr_codes", [], |r| r.get(0))?;
        let category_breakdown = self.count_templates_by_category()?;

        Ok(Stats {
            total_businesses,
            total_templates,
            total_scans,
            total_categories,
            total_qr_codes,
            category_breakdown,
        })
    }
}

fn map_template(row: &rusqlite::Row<'_>) -> rusqlite::Result<Template> {
    Ok(Template {
        id: row.get(0)?,
        category: row.get(1)?,
        text: row.get(2)?,
        sentiment: row.get(3)?,
        tags: row.get(4)?,
        normalized_hash: row.get(5)?,
        usage_count: row.get(6)?,
        last_used_at: row.get(7)?,
        created_at: row.get(8)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_text_consistently_with_js() {
        assert_eq!(
            normalize_text("  Great food, fair prices!  10/10\nHighly recommended. "),
            "great food fair prices 1010 highly recommended"
        );
        assert_eq!(normalize_text("foo_bar — baz!"), "foo_bar baz");
    }

    #[test]
    fn template_deduplication_is_category_scoped() {
        let db = Database::open_in_memory().unwrap();
        match db
            .add_template("hotels", "Great stay, super clean!", "positive", "clean")
            .unwrap()
        {
            AddTemplateResult::Created(_) => {}
            AddTemplateResult::Duplicate => panic!("expected insert"),
        }
        match db
            .add_template("hotels", "  great stay super clean  ", "positive", "clean")
            .unwrap()
        {
            AddTemplateResult::Duplicate => {}
            AddTemplateResult::Created(_) => panic!("expected duplicate"),
        }
        match db
            .add_template("lodges", "Great stay, super clean!", "positive", "clean")
            .unwrap()
        {
            AddTemplateResult::Created(_) => {}
            AddTemplateResult::Duplicate => panic!("different category should succeed"),
        }
    }

    #[test]
    fn recency_avoidance_cycles_through_templates_before_repeating() {
        let db = Database::open_in_memory().unwrap();
        db.create_business(&NewBusiness {
            id: "biz-1",
            name: "Test Hotel",
            category: "hotels",
            review_link: "https://example.com",
            link_type: "google_review",
            form_entry_id: "",
            brand_color: "#1a73e8",
            frame_style: "branded-card",
            call_to_action: "Review us",
            notes: "",
        })
        .unwrap();

        for i in 0..5 {
            db.add_template("hotels", &format!("Unique hotel review {i}"), "positive", "test")
                .unwrap();
        }

        let mut seen = std::collections::HashSet::new();
        for _ in 0..5 {
            let t = db
                .get_random_template_for_business("biz-1", "hotels")
                .unwrap()
                .expect("should return template");
            assert!(seen.insert(t.id), "repeated template {} before exhausting pool", t.id);
        }
        assert_eq!(seen.len(), 5);
    }

    #[test]
    fn deleting_business_cascades_qr_codes_and_scan_history() {
        let db = Database::open_in_memory().unwrap();
        db.create_business(&NewBusiness {
            id: "biz-del",
            name: "Delete Me",
            category: "cafes",
            review_link: "https://example.com",
            link_type: "google_review",
            form_entry_id: "",
            brand_color: "#1a73e8",
            frame_style: "branded-card",
            call_to_action: "Review us",
            notes: "",
        })
        .unwrap();
        db.add_template("cafes", "Best espresso!", "positive", "coffee")
            .unwrap();
        db.save_qr_code("qr-del", "biz-del", "Counter", None).unwrap();
        let _ = db
            .get_random_template_for_business("biz-del", "cafes")
            .unwrap();

        db.delete_business("biz-del").unwrap();

        let stats = db.get_stats().unwrap();
        assert_eq!(stats.total_businesses, 0);
        assert_eq!(stats.total_qr_codes, 0);
        assert_eq!(stats.total_scans, 0);
    }
}
