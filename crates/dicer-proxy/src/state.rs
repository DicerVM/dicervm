//! Clients, secrets and allow rules, kept in a sealed state file.

use crate::rules::{self, Rule};
use crate::seal::Sealer;
use crate::secret::{self, BuildError, Persist, SecretKind, SecretType};
use anyhow::Context;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    io::Write,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    sync::{
        Arc, RwLock, Weak,
        atomic::{AtomicU64, Ordering},
    },
};

#[derive(Debug, Default, Serialize, Deserialize)]
struct State {
    #[serde(default)]
    clients: Vec<ClientRec>,
    #[serde(default)]
    secrets: Vec<SecretRec>,
}

#[derive(Debug, Serialize, Deserialize)]
struct ClientRec {
    name: String,
    /// Hex SHA-256 of the token; the token itself is not kept.
    token_sha256: String,
    created_at: DateTime<Utc>,
    #[serde(default)]
    rules: Vec<Rule>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SecretRec {
    name: String,
    host: String,
    #[serde(rename = "type")]
    kind: String,
    value: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source_file: Option<String>,
    created_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    updated_at: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    adopted_at: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    refreshed_at: Option<DateTime<Utc>>,
}

/// A client as listed by the admin API.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ClientInfo {
    pub name: String,
    pub created_at: DateTime<Utc>,
}

/// A secret as listed by the admin API (never the value).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SecretInfo {
    pub name: String,
    pub host: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: Option<DateTime<Utc>>,
    pub adopted_at: Option<DateTime<Utc>>,
    pub refreshed_at: Option<DateTime<Utc>>,
}

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    Conflict(String),
    #[error("{0}")]
    BadRequest(String),
    #[error(transparent)]
    Internal(#[from] anyhow::Error),
}

impl From<BuildError> for StoreError {
    fn from(e: BuildError) -> Self {
        Self::BadRequest(e.to_string())
    }
}

pub struct NewSecret {
    pub name: String,
    pub host: String,
    pub kind: String,
    pub value: String,
    pub source_file: Option<String>,
    pub force: bool,
}

pub struct NewRule {
    pub client: String,
    pub host: String,
    pub secret: Option<String>,
    pub methods: Vec<String>,
    pub paths: Vec<String>,
    pub ports: Vec<i64>,
    pub ttl_seconds: i64,
    pub passthrough: bool,
}

/// The rule a request matched, with the credential to inject if any.
pub struct Matched {
    pub rule: Rule,
    pub secret: Option<(String, Arc<dyn SecretKind>)>,
}

struct Inner {
    state: State,
    /// Built credentials and the generation of their [`Persist`] handle.
    kinds: HashMap<String, (u64, Arc<dyn SecretKind>)>,
}

pub struct Store {
    path: PathBuf,
    sealer: Sealer,
    inner: RwLock<Inner>,
    me: Weak<Store>,
    generation: AtomicU64,
}

pub fn hash_token(token: &str) -> String {
    Sha256::digest(token.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// A new high-entropy client token.
pub fn new_token() -> String {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    let b: [u8; 32] = rand::random();
    format!("spt_{}", URL_SAFE_NO_PAD.encode(b))
}

fn valid_name(kind: &str, n: &str) -> Result<(), StoreError> {
    if n.is_empty()
        || n.len() > 128
        || !n
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    {
        return Err(StoreError::BadRequest(format!(
            "invalid {kind} name {n:?}: use letters, digits, '-', '_' and '.'"
        )));
    }
    Ok(())
}

impl Store {
    /// Opens the sealed state at `path`, or starts empty when it does not
    /// exist. A wrong master key fails here.
    pub fn open(path: &Path, master: &[u8; 32]) -> anyhow::Result<Arc<Self>> {
        let (sealer, state) = match std::fs::read(path) {
            Ok(raw) => {
                let (sealer, plain) = Sealer::open(master, &raw)
                    .with_context(|| format!("Open sealed proxy state {}", path.display()))?;
                let state: State = serde_json::from_slice(&plain)
                    .with_context(|| format!("parse proxy state {}", path.display()))?;
                (sealer, state)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                (Sealer::new(master)?, State::default())
            }
            Err(e) => return Err(e).with_context(|| format!("read {}", path.display())),
        };
        let store = Arc::new_cyclic(|me| Self {
            path: path.to_path_buf(),
            sealer,
            inner: RwLock::new(Inner {
                state,
                kinds: HashMap::new(),
            }),
            me: me.clone(),
            generation: AtomicU64::new(1),
        });
        {
            let mut inner = store.inner.write().unwrap();
            let secrets = inner.state.secrets.clone();
            for s in secrets {
                let persist = store.persist(&s.name);
                let generation = persist.generation;
                match secret::build(&s.kind, &s.value, s.source_file.as_deref(), persist) {
                    Ok(k) => {
                        inner.kinds.insert(s.name.clone(), (generation, k));
                    }
                    Err(e) => {
                        tracing::warn!("secret {}: {e}; rules using it will not match", s.name)
                    }
                }
            }
        }
        if !path.exists() {
            store.save(&store.inner.read().unwrap())?;
        }
        Ok(store)
    }

    /// A persist handle for a new incarnation of secret `name`.
    fn persist(&self, name: &str) -> Persist {
        Persist {
            store: self.me.clone(),
            name: name.to_string(),
            generation: self.generation.fetch_add(1, Ordering::Relaxed),
        }
    }

    fn save(&self, inner: &Inner) -> anyhow::Result<()> {
        let plain = serde_json::to_vec(&inner.state)?;
        let sealed = self.sealer.seal(&plain)?;
        write_atomic(&self.path, &sealed)
    }

    fn mutate<T>(
        &self,
        f: impl FnOnce(&mut Inner) -> Result<T, StoreError>,
    ) -> Result<T, StoreError> {
        let mut inner = self.inner.write().unwrap();
        let out = f(&mut inner)?;
        self.save(&inner)?;
        Ok(out)
    }

    // ---- clients ----

    /// Creates a client. Returns its info and the token (shown once).
    pub fn create_client(
        &self,
        name: &str,
        token: Option<String>,
    ) -> Result<(ClientInfo, String), StoreError> {
        valid_name("client", name)?;
        let token = match token.map(|t| t.trim().to_string()) {
            Some(t) if t.is_empty() => {
                return Err(StoreError::BadRequest("token must not be empty".into()));
            }
            Some(t) => t,
            None => new_token(),
        };
        let hash = hash_token(&token);
        self.mutate(|inner| {
            if inner.state.clients.iter().any(|c| c.name == name) {
                return Err(StoreError::Conflict(format!(
                    "client {name} already exists"
                )));
            }
            if inner.state.clients.iter().any(|c| c.token_sha256 == hash) {
                return Err(StoreError::Conflict(
                    "another client already uses this token".into(),
                ));
            }
            let rec = ClientRec {
                name: name.to_string(),
                token_sha256: hash,
                created_at: Utc::now(),
                rules: vec![],
            };
            let info = ClientInfo {
                name: rec.name.clone(),
                created_at: rec.created_at,
            };
            inner.state.clients.push(rec);
            Ok((info, token))
        })
    }

    pub fn list_clients(&self) -> Vec<ClientInfo> {
        self.inner
            .read()
            .unwrap()
            .state
            .clients
            .iter()
            .map(|c| ClientInfo {
                name: c.name.clone(),
                created_at: c.created_at,
            })
            .collect()
    }

    pub fn delete_client(&self, name: &str) -> Result<(), StoreError> {
        self.mutate(|inner| {
            let before = inner.state.clients.len();
            inner.state.clients.retain(|c| c.name != name);
            if inner.state.clients.len() == before {
                return Err(StoreError::NotFound(format!("client {name} not found")));
            }
            Ok(())
        })
    }

    /// A client's live rules in declaration order.
    pub fn client_rules(&self, name: &str) -> Result<Vec<Rule>, StoreError> {
        let now = Utc::now();
        let inner = self.inner.read().unwrap();
        let c = inner
            .state
            .clients
            .iter()
            .find(|c| c.name == name)
            .ok_or_else(|| StoreError::NotFound(format!("client {name} not found")))?;
        Ok(c.rules
            .iter()
            .filter(|r| !r.expired(now))
            .cloned()
            .collect())
    }

    /// The client a token belongs to.
    pub fn authenticate(&self, token: &str) -> Option<String> {
        let hash = hash_token(token);
        let inner = self.inner.read().unwrap();
        let mut found = None;
        for c in &inner.state.clients {
            if constant_time_eq(c.token_sha256.as_bytes(), hash.as_bytes()) {
                found = Some(c.name.clone());
            }
        }
        found
    }

    // ---- secrets ----

    pub fn create_secret(&self, s: NewSecret) -> Result<SecretInfo, StoreError> {
        valid_name("secret", &s.name)?;
        let host = rules::validate_host(&s.host).map_err(StoreError::BadRequest)?;
        let t =
            SecretType::parse(&s.kind).ok_or_else(|| BuildError::UnknownType(s.kind.clone()))?;
        if s.value.is_empty() {
            return Err(StoreError::BadRequest("value is required".into()));
        }
        let persist = self.persist(&s.name);
        let generation = persist.generation;
        let kind = secret::build(t.as_str(), &s.value, s.source_file.as_deref(), persist)?;
        self.mutate(|inner| {
            let now = Utc::now();
            let existing = inner.state.secrets.iter().position(|x| x.name == s.name);
            if existing.is_some() && !s.force {
                return Err(StoreError::Conflict(format!(
                    "secret {} already exists (use force to replace it)",
                    s.name
                )));
            }
            let rec = SecretRec {
                name: s.name.clone(),
                host,
                kind: t.as_str().to_string(),
                value: s.value,
                source_file: s.source_file.filter(|f| !f.is_empty()),
                created_at: existing
                    .map(|i| inner.state.secrets[i].created_at)
                    .unwrap_or(now),
                updated_at: existing.map(|_| now),
                adopted_at: t.adopted().then_some(now),
                refreshed_at: None,
            };
            let info = info_of(&rec);
            match existing {
                Some(i) => inner.state.secrets[i] = rec,
                None => inner.state.secrets.push(rec),
            }
            inner.kinds.insert(s.name.clone(), (generation, kind));
            Ok(info)
        })
    }

    pub fn list_secrets(&self) -> Vec<SecretInfo> {
        let mut v: Vec<SecretInfo> = self
            .inner
            .read()
            .unwrap()
            .state
            .secrets
            .iter()
            .map(info_of)
            .collect();
        v.sort_by(|a, b| a.name.cmp(&b.name));
        v
    }

    pub fn delete_secret(&self, name: &str) -> Result<(), StoreError> {
        self.mutate(|inner| {
            let before = inner.state.secrets.len();
            inner.state.secrets.retain(|s| s.name != name);
            if inner.state.secrets.len() == before {
                return Err(StoreError::NotFound(format!("secret {name} not found")));
            }
            inner.kinds.remove(name);
            Ok(())
        })
    }

    /// Called through [`Persist::save`] when a secret refreshed itself.
    pub(crate) fn secret_refreshed(
        &self,
        name: &str,
        generation: u64,
        value: String,
    ) -> anyhow::Result<()> {
        let mut inner = self.inner.write().unwrap();
        if inner.kinds.get(name).map(|(g, _)| *g) != Some(generation) {
            return Ok(());
        }
        let Some(s) = inner.state.secrets.iter_mut().find(|s| s.name == name) else {
            return Ok(());
        };
        s.value = value;
        s.refreshed_at = Some(Utc::now());
        self.save(&inner)
    }

    /// The stored value of a secret (tests).
    #[cfg(test)]
    pub(crate) fn secret_value(&self, name: &str) -> Option<String> {
        let inner = self.inner.read().unwrap();
        inner
            .state
            .secrets
            .iter()
            .find(|s| s.name == name)
            .map(|s| s.value.clone())
    }

    /// The built credential of a secret (tests).
    #[cfg(test)]
    pub(crate) fn secret_kind(&self, name: &str) -> Option<Arc<dyn SecretKind>> {
        let inner = self.inner.read().unwrap();
        inner.kinds.get(name).map(|(_, k)| k.clone())
    }

    // ---- rules ----

    /// Adds an allow rule. An existing rule with the same tuple is updated
    /// in place (new secret and expiry) instead of duplicated.
    pub fn add_rule(&self, r: NewRule) -> Result<Rule, StoreError> {
        let host = rules::validate_host(&r.host).map_err(StoreError::BadRequest)?;
        let secret = r.secret.filter(|s| !s.is_empty());
        if r.passthrough && (secret.is_some() || !r.methods.is_empty() || !r.paths.is_empty()) {
            return Err(StoreError::BadRequest(
                "passthrough rules cannot have a secret, methods or paths".into(),
            ));
        }
        let mut methods = vec![];
        for m in &r.methods {
            let m = rules::validate_method(m).map_err(StoreError::BadRequest)?;
            if !methods.contains(&m) {
                methods.push(m);
            }
        }
        for p in &r.paths {
            rules::validate_path(p).map_err(StoreError::BadRequest)?;
        }
        let mut ports = vec![];
        for &p in &r.ports {
            let p = u16::try_from(p)
                .ok()
                .filter(|p| *p != 0)
                .ok_or_else(|| StoreError::BadRequest(format!("invalid port {p}")))?;
            if !ports.contains(&p) {
                ports.push(p);
            }
        }
        if r.ttl_seconds < 0 {
            return Err(StoreError::BadRequest(
                "ttl_seconds must not be negative".into(),
            ));
        }
        let rule = Rule {
            host,
            secret,
            methods,
            paths: r.paths,
            ports,
            expires: (r.ttl_seconds > 0)
                .then(|| Utc::now() + chrono::Duration::seconds(r.ttl_seconds)),
            passthrough: r.passthrough,
        };
        self.mutate(|inner| {
            if let Some(s) = &rule.secret
                && !inner.state.secrets.iter().any(|x| &x.name == s)
            {
                return Err(StoreError::NotFound(format!("secret {s} not found")));
            }
            let c = find_client(&mut inner.state, &r.client)?;
            match c.rules.iter_mut().find(|x| x.same_tuple(&rule)) {
                Some(x) => *x = rule.clone(),
                None => c.rules.push(rule.clone()),
            }
            Ok(rule)
        })
    }

    /// Removes every rule of `client` for `host`.
    pub fn revoke_host(&self, client: &str, host: &str) -> Result<(), StoreError> {
        let host = rules::normalize_host(host);
        self.mutate(|inner| {
            let c = find_client(&mut inner.state, client)?;
            let before = c.rules.len();
            c.rules.retain(|r| r.host != host);
            if c.rules.len() == before {
                return Err(StoreError::NotFound(format!(
                    "client {client} has no rule for {host}"
                )));
            }
            Ok(())
        })
    }

    /// Removes the one rule of `client` with the same tuple as `r`.
    pub fn revoke_tuple(&self, r: NewRule) -> Result<(), StoreError> {
        let mut methods = vec![];
        for m in &r.methods {
            methods.push(rules::validate_method(m).map_err(StoreError::BadRequest)?);
        }
        let probe = Rule {
            host: rules::normalize_host(&r.host),
            secret: None,
            methods,
            paths: r.paths,
            ports: r
                .ports
                .iter()
                .map(|p| u16::try_from(*p).unwrap_or(0))
                .collect(),
            expires: None,
            passthrough: r.passthrough,
        };
        self.mutate(|inner| {
            let c = find_client(&mut inner.state, &r.client)?;
            let i = c
                .rules
                .iter()
                .position(|x| x.same_tuple(&probe))
                .ok_or_else(|| StoreError::NotFound("no matching rule".into()))?;
            c.rules.remove(i);
            Ok(())
        })
    }

    /// Drops expired rules. Returns how many were removed.
    pub fn prune_expired(&self) -> anyhow::Result<usize> {
        let now = Utc::now();
        let mut inner = self.inner.write().unwrap();
        let mut n = 0;
        for c in &mut inner.state.clients {
            let before = c.rules.len();
            c.rules.retain(|r| !r.expired(now));
            n += before - c.rules.len();
        }
        if n > 0 {
            self.save(&inner)?;
        }
        Ok(n)
    }

    /// First live rule of `client` matching `host` and `port`, and, when
    /// `request` is given, the method and path. Rules that name a secret
    /// match only while the secret exists, can be used, and is bound to
    /// the host.
    pub fn find(
        &self,
        client: &str,
        host: &str,
        port: u16,
        request: Option<(&str, &str)>,
    ) -> Option<Matched> {
        let now = Utc::now();
        let inner = self.inner.read().unwrap();
        let c = inner.state.clients.iter().find(|c| c.name == client)?;
        for r in &c.rules {
            if r.expired(now) || !r.matches_host(host) || !r.matches_port(port) {
                continue;
            }
            if let Some((method, path)) = request
                && (!r.matches_method(method) || !r.matches_path(path))
            {
                continue;
            }
            let secret = match &r.secret {
                None => None,
                Some(name) => {
                    let rec = inner.state.secrets.iter().find(|s| &s.name == name);
                    let kind = inner.kinds.get(name);
                    match (rec, kind) {
                        (Some(rec), Some((_, kind))) if rules::host_matches(&rec.host, host) => {
                            Some((name.clone(), kind.clone()))
                        }
                        _ => continue,
                    }
                }
            };
            return Some(Matched {
                rule: r.clone(),
                secret,
            });
        }
        None
    }
}

fn find_client<'a>(state: &'a mut State, name: &str) -> Result<&'a mut ClientRec, StoreError> {
    state
        .clients
        .iter_mut()
        .find(|c| c.name == name)
        .ok_or_else(|| StoreError::NotFound(format!("client {name} not found")))
}

fn info_of(s: &SecretRec) -> SecretInfo {
    SecretInfo {
        name: s.name.clone(),
        host: s.host.clone(),
        kind: s.kind.clone(),
        created_at: s.created_at,
        updated_at: s.updated_at,
        adopted_at: s.adopted_at,
        refreshed_at: s.refreshed_at,
    }
}

/// Creates a directory (and parents) with mode 0700.
pub fn create_private_dir(dir: &Path) -> anyhow::Result<()> {
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .with_context(|| format!("create {}", dir.display()))
}

/// Writes a file atomically (temp file + rename) with mode 0600.
pub fn write_atomic(path: &Path, data: &[u8]) -> anyhow::Result<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(".tmp{}", std::process::id()));
    let tmp = PathBuf::from(tmp);
    let _ = std::fs::remove_file(&tmp);
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)
        .with_context(|| format!("create {}", tmp.display()))?;
    f.write_all(data)?;
    f.sync_all()?;
    drop(f);
    std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
    std::fs::rename(&tmp, path).with_context(|| format!("write {}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(client: &str, host: &str) -> NewRule {
        NewRule {
            client: client.into(),
            host: host.into(),
            secret: None,
            methods: vec![],
            paths: vec![],
            ports: vec![],
            ttl_seconds: 0,
            passthrough: false,
        }
    }

    #[test]
    fn persist_and_reopen() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("state.json");
        let mk: [u8; 32] = rand::random();
        let s = Store::open(&p, &mk).unwrap();
        let (_, token) = s.create_client("web-1", None).unwrap();
        assert!(token.starts_with("spt_"));
        assert!(matches!(
            s.create_client("web-1", None),
            Err(StoreError::Conflict(_))
        ));
        s.create_secret(NewSecret {
            name: "k".into(),
            host: "api.example.com".into(),
            kind: "".into(),
            value: "sk-123".into(),
            source_file: None,
            force: false,
        })
        .unwrap();
        let mut r = rule("web-1", "API.example.com");
        r.secret = Some("k".into());
        r.methods = vec!["get".into()];
        s.add_rule(r).unwrap();
        drop(s);

        let raw = std::fs::read_to_string(&p).unwrap();
        assert!(!raw.contains("sk-123") && !raw.contains("web-1") && !raw.contains(&token));
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&p).unwrap().permissions().mode() & 0o777,
            0o600
        );

        let s = Store::open(&p, &mk).unwrap();
        assert_eq!(s.authenticate(&token).as_deref(), Some("web-1"));
        assert_eq!(s.authenticate("nope"), None);
        let m = s
            .find("web-1", "api.example.com", 443, Some(("GET", "/x")))
            .unwrap();
        assert_eq!(m.secret.unwrap().0, "k");
        assert!(
            s.find("web-1", "api.example.com", 443, Some(("POST", "/x")))
                .is_none()
        );
        assert_eq!(s.list_secrets()[0].kind, "bearer");

        let err = Store::open(&p, &rand::random()).err().unwrap();
        assert!(
            format!("{err:#}").starts_with(&format!(
                "Open sealed proxy state {}: unwrap data key: cipher: message authentication failed",
                p.display()
            )),
            "{err:#}"
        );
    }

    #[test]
    fn rules_and_revoke() {
        let d = tempfile::tempdir().unwrap();
        let s = Store::open(&d.path().join("s.json"), &rand::random()).unwrap();
        s.create_client("c", Some("tok".into())).unwrap();
        assert!(matches!(
            s.add_rule(rule("nobody", "x.com")),
            Err(StoreError::NotFound(_))
        ));
        let mut pt = rule("c", "db.example.com");
        pt.passthrough = true;
        pt.ports = vec![5432];
        s.add_rule(pt).unwrap();
        let mut bad = rule("c", "x.com");
        bad.passthrough = true;
        bad.paths = vec!["/x".into()];
        assert!(matches!(s.add_rule(bad), Err(StoreError::BadRequest(_))));
        let mut a = rule("c", "x.com");
        a.paths = vec!["/a/*".into()];
        s.add_rule(a).unwrap();
        let mut b = rule("c", "x.com");
        b.paths = vec!["/b".into()];
        s.add_rule(b).unwrap();
        assert_eq!(s.client_rules("c").unwrap().len(), 3);
        // Same tuple again updates in place.
        let mut b2 = rule("c", "x.com");
        b2.paths = vec!["/b".into()];
        b2.ttl_seconds = 60;
        s.add_rule(b2).unwrap();
        let rules = s.client_rules("c").unwrap();
        assert_eq!(rules.len(), 3);
        assert!(rules[2].expires.is_some());

        assert!(
            s.find("c", "db.example.com", 5432, None)
                .unwrap()
                .rule
                .passthrough
        );
        assert!(s.find("c", "db.example.com", 443, None).is_none());

        let mut t = rule("c", "x.com");
        t.paths = vec!["/a/*".into()];
        s.revoke_tuple(t).unwrap();
        let mut t = rule("c", "x.com");
        t.paths = vec!["/nope".into()];
        assert!(matches!(s.revoke_tuple(t), Err(StoreError::NotFound(_))));
        assert_eq!(s.client_rules("c").unwrap().len(), 2);
        s.revoke_host("c", "X.com").unwrap();
        assert!(matches!(
            s.revoke_host("c", "x.com"),
            Err(StoreError::NotFound(_))
        ));
        assert_eq!(s.client_rules("c").unwrap().len(), 1);
    }

    #[test]
    fn refreshes_only_reach_the_current_secret() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("s.json");
        let mk: [u8; 32] = rand::random();
        let s = Store::open(&p, &mk).unwrap();
        let new = |value: &str, kind: &str| NewSecret {
            name: "k".into(),
            host: "h".into(),
            kind: kind.into(),
            value: value.into(),
            source_file: None,
            force: true,
        };
        let info = s.create_secret(new("v1", "bearer")).unwrap();
        assert!(info.adopted_at.is_none());
        let old = s.persist("k");
        // `persist` handed out a fresh generation that no secret owns.
        old.save("stale".into()).unwrap();
        assert_eq!(s.secret_value("k").unwrap(), "v1");

        let v = r#"{"access_token":"ghu_a"}"#;
        let info = s.create_secret(new(v, "github-app-user")).unwrap();
        assert!(info.adopted_at.is_some() && info.refreshed_at.is_none());
        let generation = s.inner.read().unwrap().kinds["k"].0;
        let cur = Persist {
            store: s.me.clone(),
            name: "k".into(),
            generation,
        };
        cur.save(r#"{"access_token":"ghu_b"}"#.into()).unwrap();
        assert!(s.secret_value("k").unwrap().contains("ghu_b"));
        assert!(s.list_secrets()[0].refreshed_at.is_some());
        drop(s);
        // Survives a restart, and the reopened store builds it.
        let s = Store::open(&p, &mk).unwrap();
        assert!(s.secret_value("k").unwrap().contains("ghu_b"));
        assert!(s.secret_kind("k").is_some());
        let generation = s.inner.read().unwrap().kinds["k"].0;
        s.delete_secret("k").unwrap();
        let after = Persist {
            store: s.me.clone(),
            name: "k".into(),
            generation,
        };
        after.save("x".into()).unwrap();
        assert!(s.secret_value("k").is_none());
    }

    #[test]
    fn secret_binding_and_expiry() {
        let d = tempfile::tempdir().unwrap();
        let s = Store::open(&d.path().join("s.json"), &rand::random()).unwrap();
        s.create_client("c", None).unwrap();
        s.create_secret(NewSecret {
            name: "k".into(),
            host: "api.example.com".into(),
            kind: "bearer".into(),
            value: "v".into(),
            source_file: None,
            force: false,
        })
        .unwrap();
        let mut r = rule("c", "*");
        r.secret = Some("k".into());
        s.add_rule(r).unwrap();
        // The secret is bound to its host.
        assert!(s.find("c", "api.example.com", 443, None).is_some());
        assert!(s.find("c", "other.example.com", 443, None).is_none());
        // A deleted secret stops the rule from matching.
        s.delete_secret("k").unwrap();
        assert!(s.find("c", "api.example.com", 443, None).is_none());
        assert!(matches!(
            s.create_secret(NewSecret {
                name: "o".into(),
                host: "h".into(),
                kind: "oauth-codex".into(),
                value: "{}".into(),
                source_file: None,
                force: false,
            }),
            Err(StoreError::BadRequest(m)) if m.contains("refresh_token")
        ));

        let mut e = rule("c", "e.com");
        e.ttl_seconds = 1;
        s.add_rule(e).unwrap();
        s.inner.write().unwrap().state.clients[0].rules[1].expires =
            Some(Utc::now() - chrono::Duration::seconds(1));
        assert!(s.find("c", "e.com", 443, None).is_none());
        assert_eq!(s.prune_expired().unwrap(), 1);
        assert_eq!(s.client_rules("c").unwrap().len(), 1);
    }
}
