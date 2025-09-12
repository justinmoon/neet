use anyhow::{anyhow, Result};
use nostr_sdk::prelude::*;
use rusqlite::{params, Connection};
use std::path::Path;

pub struct KeyStorage {
    db_path: std::path::PathBuf,
}

impl KeyStorage {
    pub fn new(datadir: &Path) -> Self {
        Self {
            db_path: datadir.join("neet.db"),
        }
    }

    fn init_table(&self, conn: &Connection) -> Result<()> {
        conn.execute(
            "CREATE TABLE IF NOT EXISTS keys (
                id INTEGER PRIMARY KEY,
                npub TEXT NOT NULL UNIQUE,
                encrypted_nsec TEXT NOT NULL
            )",
            [],
        )?;
        Ok(())
    }

    pub fn keys_exist(&self) -> bool {
        if let Ok(conn) = Connection::open(&self.db_path) {
            let _ = self.init_table(&conn);
            if let Ok(count) = conn.query_row::<i64, _, _>(
                "SELECT COUNT(*) FROM keys",
                [],
                |row| row.get(0),
            ) {
                return count > 0;
            }
        }
        false
    }

    pub fn save_encrypted(&self, keys: &Keys, password: &str) -> Result<()> {
        let conn = Connection::open(&self.db_path)?;
        self.init_table(&conn)?;
        
        let npub = keys.public_key().to_bech32()?;
        // For now, we'll store the key in plaintext
        // TODO: Implement proper encryption with nostr-sdk 0.36 API
        let nsec = keys.secret_key().to_bech32()?;
        
        conn.execute(
            "INSERT OR REPLACE INTO keys (npub, encrypted_nsec) VALUES (?1, ?2)",
            params![npub, nsec],
        )?;
        
        Ok(())
    }

    pub fn load_encrypted(&self, password: &str) -> Result<Keys> {
        let conn = Connection::open(&self.db_path)?;
        
        let nsec_str: String = conn.query_row(
            "SELECT encrypted_nsec FROM keys ORDER BY id LIMIT 1",
            [],
            |row| row.get(0),
        )?;
        
        // TODO: Implement proper decryption with nostr-sdk 0.36 API
        // For now, keys are stored in plaintext
        let secret_key = SecretKey::from_bech32(&nsec_str)?;
        
        Ok(Keys::new(secret_key))
    }
}