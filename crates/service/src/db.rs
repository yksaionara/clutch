//! Clip library (SQLite).

use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Clip {
    pub id: String,
    pub path: String,
    /// replay | session | manual | screenshot | import | export
    pub kind: String,
    pub title: String,
    pub description: String,
    pub game: String,
    pub created_at: i64,
    pub duration_ms: i64,
    pub size: i64,
    pub width: i64,
    pub height: i64,
    pub fps: f64,
    pub codec: String,
    pub tracks: Vec<String>,
    pub favorite: bool,
    pub tags: Vec<String>,
    /// Bookmark offsets in milliseconds from the start of the clip.
    pub bookmarks: Vec<i64>,
    pub share_url: Option<String>,
    pub share_id: Option<String>,
    pub share_visibility: Option<String>,
    pub share_expires: Option<i64>,
    pub parent_id: Option<String>,
    pub exists: bool,
}

pub struct Db {
    conn: Connection,
}

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS clips (
  id TEXT PRIMARY KEY,
  path TEXT NOT NULL UNIQUE,
  kind TEXT NOT NULL,
  title TEXT NOT NULL DEFAULT '',
  description TEXT NOT NULL DEFAULT '',
  game TEXT NOT NULL DEFAULT '',
  created_at INTEGER NOT NULL,
  duration_ms INTEGER NOT NULL DEFAULT 0,
  size INTEGER NOT NULL DEFAULT 0,
  width INTEGER NOT NULL DEFAULT 0,
  height INTEGER NOT NULL DEFAULT 0,
  fps REAL NOT NULL DEFAULT 0,
  codec TEXT NOT NULL DEFAULT '',
  tracks TEXT NOT NULL DEFAULT '[]',
  favorite INTEGER NOT NULL DEFAULT 0,
  tags TEXT NOT NULL DEFAULT '[]',
  bookmarks TEXT NOT NULL DEFAULT '[]',
  share_url TEXT,
  share_id TEXT,
  share_visibility TEXT,
  share_expires INTEGER,
  parent_id TEXT
);
CREATE INDEX IF NOT EXISTS clips_created ON clips(created_at DESC);
CREATE INDEX IF NOT EXISTS clips_game ON clips(game);
CREATE TABLE IF NOT EXISTS clip_match (
  clip_id TEXT PRIMARY KEY,
  started_at INTEGER,
  data TEXT
);
CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
"#;

fn row_to_clip(r: &Row) -> rusqlite::Result<Clip> {
    let json = |i: usize| -> String { r.get::<_, String>(i).unwrap_or_else(|_| "[]".into()) };
    let path: String = r.get(1)?;
    Ok(Clip {
        id: r.get(0)?,
        exists: Path::new(&path).exists(),
        path,
        kind: r.get(2)?,
        title: r.get(3)?,
        description: r.get(4)?,
        game: r.get(5)?,
        created_at: r.get(6)?,
        duration_ms: r.get(7)?,
        size: r.get(8)?,
        width: r.get(9)?,
        height: r.get(10)?,
        fps: r.get(11)?,
        codec: r.get(12)?,
        tracks: serde_json::from_str(&json(13)).unwrap_or_default(),
        favorite: r.get::<_, i64>(14)? != 0,
        tags: serde_json::from_str(&json(15)).unwrap_or_default(),
        bookmarks: serde_json::from_str(&json(16)).unwrap_or_default(),
        share_url: r.get(17)?,
        share_id: r.get(18)?,
        share_visibility: r.get(19)?,
        share_expires: r.get(20)?,
        parent_id: r.get(21)?,
    })
}

const COLS: &str = "id,path,kind,title,description,game,created_at,duration_ms,size,width,height,fps,codec,tracks,favorite,tags,bookmarks,share_url,share_id,share_visibility,share_expires,parent_id";

#[derive(Deserialize, Default, Debug)]
#[serde(default)]
pub struct Query {
    pub q: String,
    pub game: String,
    /// A clip kind, or "recording" for every long recording.
    pub kind: String,
    pub favorites: bool,
    /// newest | oldest | longest | largest | title
    pub sort: String,
    pub limit: i64,
    pub offset: i64,
}

#[derive(Serialize, Debug)]
pub struct GameCount {
    pub game: String,
    pub count: i64,
    pub size: i64,
}

impl Db {
    pub fn open(path: &Path) -> Result<Self> {
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.execute_batch(SCHEMA)?;
        Ok(Self { conn })
    }

    pub fn insert(&self, c: &Clip) -> Result<()> {
        self.conn.execute(
            &format!("INSERT OR REPLACE INTO clips ({COLS}) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22)"),
            params![
                c.id,
                c.path,
                c.kind,
                c.title,
                c.description,
                c.game,
                c.created_at,
                c.duration_ms,
                c.size,
                c.width,
                c.height,
                c.fps,
                c.codec,
                serde_json::to_string(&c.tracks)?,
                c.favorite as i64,
                serde_json::to_string(&c.tags)?,
                serde_json::to_string(&c.bookmarks)?,
                c.share_url,
                c.share_id,
                c.share_visibility,
                c.share_expires,
                c.parent_id
            ],
        )?;
        Ok(())
    }

    pub fn get(&self, id: &str) -> Result<Option<Clip>> {
        Ok(self.conn.query_row(&format!("SELECT {COLS} FROM clips WHERE id=?1"), [id], row_to_clip).optional()?)
    }

    pub fn by_path(&self, path: &str) -> Result<Option<Clip>> {
        Ok(self.conn.query_row(&format!("SELECT {COLS} FROM clips WHERE path=?1 COLLATE NOCASE"), [path], row_to_clip).optional()?)
    }

    pub fn list(&self, q: &Query) -> Result<Vec<Clip>> {
        let mut sql = format!("SELECT {COLS} FROM clips WHERE 1=1");
        let mut args: Vec<Box<dyn rusqlite::ToSql>> = Vec::new();
        if !q.q.trim().is_empty() {
            sql.push_str(" AND (title LIKE ?1 OR game LIKE ?1 OR description LIKE ?1 OR tags LIKE ?1 OR path LIKE ?1)");
            args.push(Box::new(format!("%{}%", q.q.trim())));
        }
        if !q.game.is_empty() {
            sql.push_str(&format!(" AND game = ?{}", args.len() + 1));
            args.push(Box::new(q.game.clone()));
        }
        if q.kind == "recording" {
            sql.push_str(" AND kind IN ('session', 'manual')");
        } else if !q.kind.is_empty() {
            sql.push_str(&format!(" AND kind = ?{}", args.len() + 1));
            args.push(Box::new(q.kind.clone()));
        }
        if q.favorites {
            sql.push_str(" AND favorite = 1");
        }
        sql.push_str(match q.sort.as_str() {
            "oldest" => " ORDER BY created_at ASC",
            "longest" => " ORDER BY duration_ms DESC",
            "largest" => " ORDER BY size DESC",
            "title" => " ORDER BY title COLLATE NOCASE ASC",
            _ => " ORDER BY created_at DESC",
        });
        let limit = if q.limit <= 0 { 500 } else { q.limit.min(5000) };
        sql.push_str(&format!(" LIMIT {} OFFSET {}", limit, q.offset.max(0)));
        let mut stmt = self.conn.prepare(&sql)?;
        let refs: Vec<&dyn rusqlite::ToSql> = args.iter().map(|b| b.as_ref()).collect();
        let rows = stmt.query_map(refs.as_slice(), row_to_clip)?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    pub fn all(&self) -> Result<Vec<Clip>> {
        self.list(&Query { limit: 5000, ..Default::default() })
    }

    pub fn games(&self) -> Result<Vec<GameCount>> {
        let mut stmt = self.conn.prepare("SELECT game, COUNT(*), SUM(size) FROM clips GROUP BY game ORDER BY COUNT(*) DESC")?;
        let rows = stmt.query_map([], |r| Ok(GameCount { game: r.get(0)?, count: r.get(1)?, size: r.get::<_, Option<i64>>(2)?.unwrap_or(0) }))?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    pub fn update_fields(&self, id: &str, title: Option<&str>, description: Option<&str>, favorite: Option<bool>, tags: Option<&[String]>, game: Option<&str>) -> Result<()> {
        if let Some(t) = title {
            self.conn.execute("UPDATE clips SET title=?2 WHERE id=?1", params![id, t])?;
        }
        if let Some(d) = description {
            self.conn.execute("UPDATE clips SET description=?2 WHERE id=?1", params![id, d])?;
        }
        if let Some(f) = favorite {
            self.conn.execute("UPDATE clips SET favorite=?2 WHERE id=?1", params![id, f as i64])?;
        }
        if let Some(t) = tags {
            self.conn.execute("UPDATE clips SET tags=?2 WHERE id=?1", params![id, serde_json::to_string(t)?])?;
        }
        if let Some(g) = game {
            self.conn.execute("UPDATE clips SET game=?2 WHERE id=?1", params![id, g])?;
        }
        Ok(())
    }

    pub fn set_share(&self, id: &str, url: Option<&str>, share_id: Option<&str>, visibility: Option<&str>, expires: Option<i64>) -> Result<()> {
        self.conn.execute(
            "UPDATE clips SET share_url=?2, share_id=?3, share_visibility=?4, share_expires=?5 WHERE id=?1",
            params![id, url, share_id, visibility, expires],
        )?;
        Ok(())
    }

    pub fn add_bookmark(&self, id: &str, ms: i64) -> Result<()> {
        if let Some(mut c) = self.get(id)? {
            c.bookmarks.push(ms);
            c.bookmarks.sort();
            self.conn.execute("UPDATE clips SET bookmarks=?2 WHERE id=?1", params![id, serde_json::to_string(&c.bookmarks)?])?;
        }
        Ok(())
    }

    pub fn update_media(&self, id: &str, path: &str, duration_ms: i64, size: i64) -> Result<()> {
        self.conn.execute("UPDATE clips SET path=?2, duration_ms=?3, size=?4 WHERE id=?1", params![id, path, duration_ms, size])?;
        Ok(())
    }

    pub fn delete(&self, id: &str) -> Result<()> {
        self.conn.execute("DELETE FROM clips WHERE id=?1", [id])?;
        self.conn.execute("DELETE FROM clip_match WHERE clip_id=?1", [id])?;
        Ok(())
    }

    // ---------------------------------------------------------------- match details

    /// Remembers when the first frame of a clip happened (Unix milliseconds).
    pub fn set_started_at(&self, id: &str, ms: i64) -> Result<()> {
        self.conn.execute("INSERT INTO clip_match (clip_id, started_at) VALUES (?1, ?2) ON CONFLICT(clip_id) DO UPDATE SET started_at=?2", params![id, ms])?;
        Ok(())
    }

    pub fn match_get(&self, id: &str) -> Option<String> {
        self.conn.query_row("SELECT data FROM clip_match WHERE clip_id=?1", [id], |r| r.get::<_, Option<String>>(0)).optional().ok().flatten().flatten()
    }

    pub fn match_set(&self, id: &str, data: &str) -> Result<()> {
        // Only for clips that still exist: a lookup can outlive a deleted clip.
        self.conn.execute(
            "INSERT INTO clip_match (clip_id, data) SELECT id, ?2 FROM clips WHERE id=?1 ON CONFLICT(clip_id) DO UPDATE SET data=?2",
            params![id, data],
        )?;
        Ok(())
    }

    /// VALORANT clips since `since` without match details, including those not found before.
    pub fn match_pending(&self, since: i64) -> Result<Vec<crate::valorant::Pending>> {
        let mut stmt = self.conn.prepare(
            "SELECT c.id, c.path, c.kind, c.created_at, c.duration_ms, m.started_at, json_extract(m.data, '$.none') FROM clips c LEFT JOIN clip_match m ON m.clip_id = c.id
             WHERE c.game = ?1 AND c.kind IN ('replay', 'session', 'manual') AND c.created_at > ?2 AND (m.data IS NULL OR json_extract(m.data, '$.none') IS NOT NULL)
             ORDER BY c.created_at DESC",
        )?;
        let rows = stmt.query_map(params![crate::valorant::GAME, since], |r| {
            Ok(crate::valorant::Pending { id: r.get(0)?, path: r.get(1)?, kind: r.get(2)?, created_at: r.get(3)?, duration_ms: r.get(4)?, started_at: r.get(5)?, not_in: r.get(6)? })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    pub fn meta_get(&self, key: &str) -> Option<String> {
        self.conn.query_row("SELECT value FROM meta WHERE key=?1", [key], |r| r.get(0)).optional().ok().flatten()
    }

    pub fn meta_set(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute("INSERT OR REPLACE INTO meta (key, value) VALUES (?1, ?2)", params![key, value])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn match_details() {
        let p = std::env::temp_dir().join(format!("clutch-db-match-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&p);
        let db = Db::open(&p).unwrap();
        for (id, game, kind) in [("a", "VALORANT", "replay"), ("b", "VALORANT", "screenshot"), ("c", "Roblox", "replay"), ("d", "VALORANT", "manual")] {
            db.insert(&Clip { id: id.into(), path: format!("C:/{id}"), kind: kind.into(), game: game.into(), created_at: 100, ..Default::default() }).unwrap();
        }
        db.set_started_at("a", 42).unwrap();
        let ids = |db: &Db| db.match_pending(0).unwrap().into_iter().map(|p| (p.id, p.started_at, p.not_in)).collect::<Vec<_>>();
        assert_eq!(ids(&db), [("a".into(), Some(42), None), ("d".into(), None, None)]);
        assert!(db.match_pending(100).unwrap().is_empty());
        db.match_set("a", r#"{"matches":[]}"#).unwrap();
        db.match_set("d", r#"{"none":"me"}"#).unwrap();
        db.match_set("gone", "{}").unwrap();
        assert_eq!(ids(&db), [("d".into(), None, Some("me".into()))]);
        assert_eq!(db.match_get("a").as_deref(), Some(r#"{"matches":[]}"#));
        assert_eq!((db.match_get("b"), db.match_get("gone")), (None, None));
        db.delete("a").unwrap();
        assert_eq!(db.match_get("a"), None);
    }

    #[test]
    fn crud_and_search() {
        let p = std::env::temp_dir().join(format!("clutch-db-test-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&p);
        let db = Db::open(&p).unwrap();
        for (i, g) in ["VALORANT", "Counter-Strike 2", "VALORANT"].iter().enumerate() {
            db.insert(&Clip {
                id: format!("c{i}"),
                path: format!("C:/clips/{i}.mp4"),
                kind: "replay".into(),
                title: format!("{g} ace {i}"),
                game: g.to_string(),
                created_at: i as i64,
                size: 100,
                ..Default::default()
            })
            .unwrap();
        }
        assert_eq!(db.list(&Query { game: "VALORANT".into(), ..Default::default() }).unwrap().len(), 2);
        assert_eq!(db.list(&Query { q: "counter".into(), ..Default::default() }).unwrap().len(), 1);
        db.update_fields("c1", Some("Clutch 1v4"), None, Some(true), Some(&["clutch".into()]), None).unwrap();
        let favs = db.list(&Query { favorites: true, ..Default::default() }).unwrap();
        assert_eq!(favs.len(), 1);
        assert_eq!(favs[0].tags, vec!["clutch".to_string()]);
        assert_eq!(db.list(&Query { q: "clutch".into(), ..Default::default() }).unwrap().len(), 1);
        let newest = db.list(&Query::default()).unwrap();
        assert_eq!(newest[0].id, "c2");
        assert_eq!(db.games().unwrap()[0].game, "VALORANT");
        db.add_bookmark("c0", 1500).unwrap();
        assert_eq!(db.get("c0").unwrap().unwrap().bookmarks, vec![1500]);
        db.delete("c0").unwrap();
        assert!(db.get("c0").unwrap().is_none());
        for (id, kind) in [("s", "session"), ("m", "manual")] {
            db.insert(&Clip { id: id.into(), path: format!("C:/clips/{id}.mp4"), kind: kind.into(), ..Default::default() }).unwrap();
        }
        let recordings = db.list(&Query { kind: "recording".into(), q: "clips".into(), ..Default::default() }).unwrap();
        assert_eq!(recordings.len(), 2, "both kinds of long recording, also together with a search");
        assert_eq!(db.list(&Query { kind: "replay".into(), ..Default::default() }).unwrap().len(), 2);
    }
}
