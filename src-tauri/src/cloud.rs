//! The shared, encrypted copy of the data in the user's own Postgres
//! database (Neon). One row holds it:
//!
//! - `salt` and `verifier` are fixed when the row is created: every device
//!   derives its key from the passphrase and `salt`, and checks it against
//!   `verifier` before using it;
//! - `data` is the sealed JSON (`None` until the first device writes);
//! - `rev` goes up by one on every write. A write only lands if `rev` is
//!   still what this device read, so two devices can't overwrite each other:
//!   the loser reads again and merges.

use std::sync::Arc;
use std::time::Duration;

use finance_core::vault::{self, Key, NONCE_LEN, SALT_LEN};
use tokio_postgres::config::{Host, SslMode};
use tokio_postgres::{Client, Config};
use tokio_postgres_rustls::MakeRustlsConnect;

const ROW_ID: i16 = 1;

const CREATE_TABLE: &str = "CREATE TABLE IF NOT EXISTS runway_sync (
    id smallint PRIMARY KEY,
    rev bigint NOT NULL DEFAULT 0,
    salt bytea NOT NULL,
    verifier bytea NOT NULL,
    data bytea,
    updated_at timestamptz NOT NULL DEFAULT now()
)";

/// This device's link to the shared copy, saved in the app-data folder.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Link {
    pub url: String,
    #[serde(with = "hex")]
    pub salt: Vec<u8>,
    #[serde(with = "hex")]
    pub key: Vec<u8>,
}

impl Link {
    fn key(&self) -> Result<Key, String> {
        self.key.as_slice().try_into().map_err(|_| "The saved sync key is damaged. Turn sync off and on again.".into())
    }
}

/// The shared copy as read: decrypted JSON and the revision to write over.
pub struct Shared {
    pub data: Option<String>,
    /// `None` when the row doesn't exist (e.g. the table was cleared).
    pub rev: Option<i64>,
}

fn random<const N: usize>() -> Result<[u8; N], String> {
    let mut out = [0u8; N];
    getrandom::fill(&mut out).map_err(|e| format!("No random numbers available: {e}"))?;
    Ok(out)
}

/// Parses a connection string. Everything but a database on this computer
/// must use TLS (certificates are always checked).
fn parse(url: &str) -> Result<Config, String> {
    let url = url.trim();
    if !(url.starts_with("postgres://") || url.starts_with("postgresql://")) {
        return Err("Paste the connection string from Neon. It starts with postgresql://".into());
    }
    let mut config: Config = url
        .parse()
        .map_err(|_| "That connection string isn't valid. Copy it again from Neon's Connect dialog.".to_string())?;
    let local = config.get_hosts().iter().all(|h| match h {
        Host::Tcp(name) => name == "localhost" || name == "127.0.0.1" || name == "::1",
        #[cfg(unix)]
        Host::Unix(_) => true,
    });
    if !local {
        config.ssl_mode(SslMode::Require);
    }
    config.connect_timeout(Duration::from_secs(20));
    Ok(config)
}

/// The database's host name, to show in Settings.
pub fn host(url: &str) -> Option<String> {
    parse(url).ok()?.get_hosts().iter().find_map(|h| match h {
        Host::Tcp(name) => Some(name.clone()),
        #[cfg(unix)]
        Host::Unix(_) => None,
    })
}

fn db_error(e: tokio_postgres::Error) -> String {
    match e.as_db_error() {
        Some(db) if db.code().code() == "28P01" => "The database refused the password in that connection string.".into(),
        Some(db) => format!("The database said: {}", db.message()),
        None => {
            let detail = std::error::Error::source(&e).map(|s| s.to_string()).unwrap_or_else(|| e.to_string());
            format!("Couldn't reach your database. Check your internet connection. ({detail})")
        }
    }
}

async fn connect(url: &str) -> Result<Client, String> {
    let config = parse(url)?;
    let roots = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
    // Deprecated only for lacking post-quantum key exchange; the other
    // provider (aws-lc) needs extra build tools for Android.
    #[allow(deprecated)]
    let provider = rustls::crypto::ring::default_provider();
    let tls = rustls::ClientConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .with_root_certificates(roots)
        .with_no_client_auth();
    let tls = MakeRustlsConnect::new(tls);
    // Try each address ourselves, IPv4 first: many networks have no IPv6, and
    // tokio-postgres would report only the last address's error, hiding the
    // database's real answer (e.g. a wrong password) behind "unreachable".
    let addresses = match config.get_hosts() {
        [Host::Tcp(name)] if config.get_hostaddrs().is_empty() => {
            let port = config.get_ports().first().copied().unwrap_or(5432);
            let mut ips: Vec<_> = tokio::net::lookup_host((name.as_str(), port))
                .await
                .map_err(|e| format!("Couldn't find {name}. Check your internet connection and the connection string. ({e})"))?
                .map(|a| a.ip())
                .collect();
            ips.sort_by_key(|ip| ip.is_ipv6());
            ips.dedup();
            ips.into_iter().map(Some).collect()
        }
        _ => vec![None],
    };
    let mut last_error = None;
    for ip in addresses {
        let mut attempt = config.clone();
        if let Some(ip) = ip {
            attempt.hostaddr(ip);
        }
        match attempt.connect(tls.clone()).await {
            Ok((client, connection)) => {
                tauri::async_runtime::spawn(async move {
                    let _ = connection.await;
                });
                return Ok(client);
            }
            Err(e) if e.as_db_error().is_some() => return Err(db_error(e)),
            Err(e) => last_error = Some(e),
        }
    }
    Err(last_error.map(db_error).unwrap_or_else(|| "Couldn't find the database's address.".into()))
}

/// Argon2 is slow on purpose: keep it off the async threads.
async fn derive(passphrase: String, salt: Vec<u8>) -> Result<Key, String> {
    tauri::async_runtime::spawn_blocking(move || vault::derive_key(&passphrase, &salt))
        .await
        .map_err(|e| e.to_string())?
}

const WRONG_PASSPHRASE: &str = "That passphrase doesn't match the one your other device used.";

/// Connects with `passphrase`, creating the shared row on first use, and
/// returns this device's link and whether another device already stored data.
pub async fn link(url: &str, passphrase: &str) -> Result<(Link, bool), String> {
    vault::check_passphrase(passphrase)?;
    let client = connect(url).await?;
    client.batch_execute(CREATE_TABLE).await.map_err(db_error)?;
    // A few tries: another device may create or reset the row in between.
    for _ in 0..3 {
        let row = client
            .query_opt("SELECT salt, verifier, data IS NOT NULL FROM runway_sync WHERE id = $1", &[&ROW_ID])
            .await
            .map_err(db_error)?;
        let link = |salt: Vec<u8>, key: Key| Link { url: url.trim().to_string(), salt, key: key.to_vec() };
        if let Some(row) = &row {
            let (salt, verifier, has_data): (Vec<u8>, Vec<u8>, bool) = (row.get(0), row.get(1), row.get(2));
            let key = derive(passphrase.to_string(), salt.clone()).await?;
            if vault::key_matches(&key, &verifier) {
                return Ok((link(salt, key), has_data));
            }
            if has_data {
                return Err(WRONG_PASSPHRASE.into());
            }
        }
        // No data to protect yet: (re)start the row with this passphrase.
        let salt = random::<SALT_LEN>()?.to_vec();
        let key = derive(passphrase.to_string(), salt.clone()).await?;
        let verifier = vault::seal(&key, &random::<NONCE_LEN>()?, vault::VERIFIER);
        let written = if row.is_some() {
            client
                .execute(
                    "UPDATE runway_sync SET salt = $2, verifier = $3, updated_at = now() WHERE id = $1 AND data IS NULL",
                    &[&ROW_ID, &salt, &verifier],
                )
                .await
        } else {
            client
                .execute(
                    "INSERT INTO runway_sync (id, rev, salt, verifier) VALUES ($1, 0, $2, $3) ON CONFLICT (id) DO NOTHING",
                    &[&ROW_ID, &salt, &verifier],
                )
                .await
        }
        .map_err(db_error)?;
        if written == 1 {
            return Ok((link(salt, key), false));
        }
    }
    Err("Another device is setting up sync right now. Try again in a moment.".into())
}

const REJOIN: &str = "Sync was set up again with a different passphrase on another device. Turn sync off and on again here.";

pub async fn read(link: &Link) -> Result<Shared, String> {
    let key = link.key()?;
    let client = connect(&link.url).await?;
    let row = client
        .query_opt("SELECT rev, salt, data FROM runway_sync WHERE id = $1", &[&ROW_ID])
        .await
        .map_err(|e| if e.as_db_error().is_some_and(|d| d.code().code() == "42P01") { REJOIN.into() } else { db_error(e) })?;
    let Some(row) = row else {
        return Ok(Shared { data: None, rev: None });
    };
    let (rev, salt, sealed): (i64, Vec<u8>, Option<Vec<u8>>) = (row.get(0), row.get(1), row.get(2));
    if salt != link.salt {
        return Err(REJOIN.into());
    }
    let data = match sealed {
        None => None,
        Some(sealed) => {
            let plain = vault::open(&key, &sealed).ok_or(REJOIN)?;
            Some(String::from_utf8(plain).map_err(|e| e.to_string())?)
        }
    };
    Ok(Shared { data, rev: Some(rev) })
}

/// Writes `json` over revision `rev`. `false` if another device wrote first.
pub async fn write(link: &Link, json: &str, rev: Option<i64>) -> Result<bool, String> {
    let key = link.key()?;
    let sealed = vault::seal(&key, &random::<NONCE_LEN>()?, json.as_bytes());
    let client = connect(&link.url).await?;
    let written = match rev {
        Some(rev) => client
            .execute(
                "UPDATE runway_sync SET rev = rev + 1, data = $2, updated_at = now()
                 WHERE id = $1 AND rev = $3 AND salt = $4",
                &[&ROW_ID, &sealed, &rev, &link.salt],
            )
            .await
            .map_err(db_error)?,
        None => {
            client.batch_execute(CREATE_TABLE).await.map_err(db_error)?;
            let verifier = vault::seal(&key, &random::<NONCE_LEN>()?, vault::VERIFIER);
            client
                .execute(
                    "INSERT INTO runway_sync (id, rev, salt, verifier, data) VALUES ($1, 1, $2, $3, $4)
                     ON CONFLICT (id) DO NOTHING",
                    &[&ROW_ID, &link.salt, &verifier, &sealed],
                )
                .await
                .map_err(db_error)?
        }
    };
    Ok(written == 1)
}

/// Bytes as lowercase hex in the saved link.
mod hex {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(bytes: &[u8], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&bytes.iter().map(|b| format!("{b:02x}")).collect::<String>())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        let text = String::deserialize(d)?;
        (0..text.len())
            .step_by(2)
            .map(|i| text.get(i..i + 2).and_then(|h| u8::from_str_radix(h, 16).ok()))
            .collect::<Option<Vec<u8>>>()
            .ok_or_else(|| serde::de::Error::custom("bad hex"))
    }
}

/// Runs against a real database, and only when `RUNWAY_TEST_DATABASE_URL`
/// is set (the table there is dropped first), e.g. a local server:
/// `RUNWAY_TEST_DATABASE_URL=postgresql://user:pw@127.0.0.1:5432/postgres cargo test -p runway`
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_devices_share_one_encrypted_copy() {
        let Ok(url) = std::env::var("RUNWAY_TEST_DATABASE_URL") else {
            eprintln!("skipped: RUNWAY_TEST_DATABASE_URL not set");
            return;
        };
        tauri::async_runtime::block_on(async {
            let client = connect(&url).await.unwrap();
            client.batch_execute("DROP TABLE IF EXISTS runway_sync").await.unwrap();

            // First device: creates the row; nothing stored yet.
            let (laptop, has_data) = link(&url, "correct horse battery").await.unwrap();
            assert!(!has_data);
            let shared = read(&laptop).await.unwrap();
            assert_eq!((shared.data, shared.rev), (None, Some(0)));
            assert!(write(&laptop, r#"{"from":"laptop"}"#, Some(0)).await.unwrap());

            // Only ciphertext is in the database.
            let row = client.query_one("SELECT data FROM runway_sync", &[]).await.unwrap();
            let stored: Vec<u8> = row.get(0);
            assert!(!stored.windows(6).any(|w| w == b"laptop"));

            // Second device: a wrong passphrase is refused, the right one reads the data.
            let err = link(&url, "wrong passphrase").await.err().unwrap();
            assert_eq!(err, WRONG_PASSPHRASE);
            let (phone, has_data) = link(&url, "correct horse battery").await.unwrap();
            assert!(has_data);
            let shared = read(&phone).await.unwrap();
            assert_eq!(shared.data.as_deref(), Some(r#"{"from":"laptop"}"#));
            assert_eq!(shared.rev, Some(1));

            // Both write over revision 1: only the first lands.
            assert!(write(&phone, r#"{"from":"phone"}"#, Some(1)).await.unwrap());
            assert!(!write(&laptop, r#"{"from":"laptop again"}"#, Some(1)).await.unwrap());
            assert_eq!(read(&laptop).await.unwrap().data.as_deref(), Some(r#"{"from":"phone"}"#));

            // Too-short passphrases and other strings are refused before connecting.
            assert!(link(&url, "short").await.is_err());
            assert!(link("https://example.com", "correct horse battery").await.is_err());

            // With no data stored yet, a new passphrase restarts the row.
            client.batch_execute("UPDATE runway_sync SET data = NULL").await.unwrap();
            let (fresh, _) = link(&url, "another passphrase").await.unwrap();
            assert_ne!(fresh.salt, laptop.salt);
            assert_eq!(read(&laptop).await.err().unwrap(), REJOIN, "the old link must re-join");

            client.batch_execute("DROP TABLE runway_sync").await.unwrap();
        });
    }

    /// Needs the internet: Neon's proxy answers a made-up endpoint with a
    /// Postgres error, which it can only send once TLS (with SNI and a
    /// checked certificate) is up. `cargo test -p runway -- --ignored`
    #[test]
    #[ignore]
    fn reaches_neon_over_tls() {
        let url = "postgresql://nobody:nothing@ep-runway-tls-check-000000.us-east-2.aws.neon.tech/neondb?sslmode=require&channel_binding=require";
        let err = tauri::async_runtime::block_on(connect(url)).err().unwrap();
        assert!(err.starts_with("The database"), "no answer from Neon: {err}");
    }
}
