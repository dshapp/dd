use argon2::password_hash::{rand_core::OsRng, SaltString};
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier};
use jsonwebtoken::{decode, encode, DecodingKey, EncodingKey, Header, Validation};
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use sqlx::SqlitePool;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Claims {
    pub sub: String,
    pub role: String,
    /// "session" (full API) or "feed" (read-only RSS / file links)
    pub scope: String,
    pub exp: u64,
}

pub struct Auth {
    key: Vec<u8>,
    cache: Mutex<HashMap<String, (String, Instant)>>,
}

impl Auth {
    pub fn load(data_dir: &Path) -> anyhow::Result<Self> {
        let p = data_dir.join("secret.key");
        let key = if p.exists() {
            std::fs::read(&p)?
        } else {
            let k = crate::util::random_hex(32).into_bytes();
            std::fs::write(&p, &k)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600));
            }
            k
        };
        Ok(Self {
            key,
            cache: Mutex::new(HashMap::new()),
        })
    }

    pub fn with_key(key: &[u8]) -> Self {
        Self {
            key: key.to_vec(),
            cache: Mutex::new(HashMap::new()),
        }
    }

    pub fn hash_password(pw: &str) -> String {
        let salt = SaltString::generate(&mut OsRng);
        Argon2::default().hash_password(pw.as_bytes(), &salt).expect("hash").to_string()
    }

    pub fn verify_password(hash: &str, pw: &str) -> bool {
        PasswordHash::new(hash)
            .map(|h| Argon2::default().verify_password(pw.as_bytes(), &h).is_ok())
            .unwrap_or(false)
    }

    pub fn issue(&self, sub: &str, role: &str, scope: &str, ttl: Duration) -> String {
        let exp = (chrono::Utc::now().timestamp() as u64) + ttl.as_secs();
        let c = Claims {
            sub: sub.into(),
            role: role.into(),
            scope: scope.into(),
            exp,
        };
        encode(&Header::default(), &c, &EncodingKey::from_secret(&self.key)).expect("jwt")
    }

    pub fn decode(&self, token: &str) -> Option<Claims> {
        decode::<Claims>(token, &DecodingKey::from_secret(&self.key), &Validation::default())
            .ok()
            .map(|d| d.claims)
    }

    /// Check username/password; returns the role. Successful checks are cached for 10 minutes so that
    /// protocols sending credentials on every request (WebDAV, HTTP Basic) stay fast.
    pub async fn login(&self, db: &SqlitePool, user: &str, pw: &str) -> Option<String> {
        let key = format!("{user}\0{}", hex::encode(Sha1::digest(format!("{user}:{pw}").as_bytes())));
        if let Some((role, t)) = self.cache.lock().unwrap().get(&key) {
            if t.elapsed() < Duration::from_secs(600) {
                return Some(role.clone());
            }
        }
        let row: Option<(String, String)> = sqlx::query_as("SELECT pw_hash, role FROM users WHERE name = ?")
            .bind(user)
            .fetch_optional(db)
            .await
            .ok()?;
        let (hash, role) = row?;
        let pw2 = pw.to_string();
        let ok = tokio::task::spawn_blocking(move || Self::verify_password(&hash, &pw2)).await.ok()?;
        if !ok {
            return None;
        }
        let mut c = self.cache.lock().unwrap();
        if c.len() > 1000 {
            c.clear();
        }
        c.insert(key, (role.clone(), Instant::now()));
        Some(role)
    }

    pub fn invalidate(&self) {
        self.cache.lock().unwrap().clear();
    }
}

/// Create an admin account with a random password on first start.
pub async fn ensure_admin(db: &SqlitePool, data_dir: &Path) -> anyhow::Result<()> {
    let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM users").fetch_one(db).await?;
    if n > 0 {
        return Ok(());
    }
    let pw = crate::util::random_hex(6);
    sqlx::query("INSERT INTO users(name, pw_hash, role) VALUES ('admin', ?, 'admin')")
        .bind(Auth::hash_password(&pw))
        .execute(db)
        .await?;
    let f = data_dir.join("initial_admin_password.txt");
    std::fs::write(&f, format!("user: admin\npassword: {pw}\n"))?;
    tracing::warn!("created user 'admin' with password '{pw}' (also saved to {})", f.display());
    Ok(())
}

pub async fn set_password(db: &SqlitePool, user: &str, pw: &str, role: &str) -> anyhow::Result<()> {
    sqlx::query("INSERT INTO users(name, pw_hash, role) VALUES (?, ?, ?) ON CONFLICT(name) DO UPDATE SET pw_hash = excluded.pw_hash, role = excluded.role")
        .bind(user)
        .bind(Auth::hash_password(pw))
        .bind(role)
        .execute(db)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn login_and_tokens() {
        let db = crate::db::memory().await.unwrap();
        set_password(&db, "bob", "pw1", "viewer").await.unwrap();
        let a = Auth::with_key(b"k");
        assert_eq!(a.login(&db, "bob", "pw1").await.as_deref(), Some("viewer"));
        assert_eq!(a.login(&db, "bob", "bad").await, None);
        assert_eq!(a.login(&db, "nobody", "pw1").await, None);
        let t = a.issue("bob", "viewer", "feed", Duration::from_secs(60));
        let c = a.decode(&t).unwrap();
        assert_eq!(c.scope, "feed");
        assert!(Auth::with_key(b"other").decode(&t).is_none());
    }
}
