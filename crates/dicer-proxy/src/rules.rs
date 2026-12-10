//! Allow rules and how requests are matched against them.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Ports a rule covers when it lists none.
pub const DEFAULT_PORTS: [u16; 2] = [80, 443];

/// One allow rule of a client. Rules are checked in declaration order and
/// the first match wins.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    /// Exact host, `*.suffix` (any subdomain of suffix) or `*` (any host).
    pub host: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret: Option<String>,
    /// Upper-case methods; empty = any.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub methods: Vec<String>,
    /// Exact paths, `*`, or `<prefix>/*`; empty = any.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    /// Upstream ports; empty = 80 and 443.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ports: Vec<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub passthrough: bool,
}

impl Rule {
    pub fn expired(&self, now: DateTime<Utc>) -> bool {
        self.expires.is_some_and(|e| e <= now)
    }

    pub fn matches_host(&self, host: &str) -> bool {
        host_matches(&self.host, host)
    }

    pub fn matches_port(&self, port: u16) -> bool {
        if self.ports.is_empty() {
            DEFAULT_PORTS.contains(&port)
        } else {
            self.ports.contains(&port)
        }
    }

    pub fn matches_method(&self, method: &str) -> bool {
        self.methods.is_empty() || self.methods.iter().any(|m| m.eq_ignore_ascii_case(method))
    }

    pub fn matches_path(&self, path: &str) -> bool {
        self.paths.is_empty() || self.paths.iter().any(|p| path_matches(p, path))
    }

    /// The identity used by tuple revocation: everything but TTL and secret.
    pub fn same_tuple(&self, o: &Rule) -> bool {
        fn sorted<T: Ord + Clone>(v: &[T]) -> Vec<T> {
            let mut v = v.to_vec();
            v.sort();
            v.dedup();
            v
        }
        self.host == o.host
            && sorted(&self.methods) == sorted(&o.methods)
            && sorted(&self.paths) == sorted(&o.paths)
            && sorted(&self.ports) == sorted(&o.ports)
            && self.passthrough == o.passthrough
    }
}

/// Lower-cases a host and drops a trailing dot and IPv6 brackets.
pub fn normalize_host(h: &str) -> String {
    let h = h.trim().trim_end_matches('.');
    let h = h
        .strip_prefix('[')
        .and_then(|x| x.strip_suffix(']'))
        .unwrap_or(h);
    h.to_ascii_lowercase()
}

/// `pattern` is a normalised rule host; `host` a normalised request host.
pub fn host_matches(pattern: &str, host: &str) -> bool {
    if pattern == "*" {
        return true;
    }
    if let Some(suffix) = pattern.strip_prefix("*.") {
        return host.len() > suffix.len() + 1
            && host.ends_with(suffix)
            && host.as_bytes()[host.len() - suffix.len() - 1] == b'.';
    }
    pattern == host
}

/// Exact, `*` (anything), or `<prefix>/*` (anything under prefix/).
pub fn path_matches(pattern: &str, path: &str) -> bool {
    if pattern == "*" {
        return true;
    }
    if let Some(prefix) = pattern.strip_suffix("/*") {
        return path.len() > prefix.len() && path.starts_with(prefix) && {
            path.as_bytes()[prefix.len()] == b'/'
        };
    }
    pattern == path
}

/// True when a request path has `.` or `..` segments (also percent-encoded),
/// which could make a prefix rule match a path the upstream resolves
/// elsewhere. Such requests are refused.
pub fn has_dot_segments(path: &str) -> bool {
    let lower = path.to_ascii_lowercase().replace("%2e", ".");
    lower
        .split(['/', '\\'])
        .any(|seg| seg == "." || seg == "..")
        || lower.contains("%2f")
        || lower.contains("%5c")
}

/// Checks a rule host as given to the admin API and returns it normalised.
pub fn validate_host(h: &str) -> Result<String, String> {
    let n = normalize_host(h);
    if n.is_empty() {
        return Err("host is required".into());
    }
    if n == "*" {
        return Ok(n);
    }
    let name = n.strip_prefix("*.").unwrap_or(&n);
    if name.parse::<std::net::IpAddr>().is_ok() && !n.starts_with("*.") {
        return Ok(n);
    }
    let ok = !name.is_empty()
        && name.len() <= 253
        && name.split('.').all(|l| {
            !l.is_empty()
                && l.len() <= 63
                && l.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        });
    if !ok {
        return Err(format!("invalid host {h:?}"));
    }
    Ok(n)
}

pub fn validate_path(p: &str) -> Result<(), String> {
    if p == "*" || p.starts_with('/') {
        Ok(())
    } else {
        Err(format!("invalid path {p:?}: must start with / or be *"))
    }
}

pub fn validate_method(m: &str) -> Result<String, String> {
    if m.is_empty() || !m.bytes().all(|b| b.is_ascii_alphabetic()) {
        return Err(format!("invalid method {m:?}"));
    }
    Ok(m.to_ascii_uppercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(host: &str) -> Rule {
        Rule {
            host: host.into(),
            secret: None,
            methods: vec![],
            paths: vec![],
            ports: vec![],
            expires: None,
            passthrough: false,
        }
    }

    #[test]
    fn hosts() {
        assert!(host_matches("*", "anything.example"));
        assert!(host_matches("example.com", "example.com"));
        assert!(!host_matches("example.com", "www.example.com"));
        assert!(host_matches("*.github.com", "api.github.com"));
        assert!(host_matches("*.github.com", "a.b.github.com"));
        assert!(!host_matches("*.github.com", "github.com"));
        assert!(!host_matches("*.github.com", "evilgithub.com"));
        assert_eq!(normalize_host("Example.COM."), "example.com");
        assert_eq!(normalize_host("[::1]"), "::1");
    }

    #[test]
    fn paths() {
        assert!(path_matches("*", "/x"));
        assert!(path_matches("/v1/models", "/v1/models"));
        assert!(!path_matches("/v1/models", "/v1/models/x"));
        assert!(path_matches("/ubuntu/*", "/ubuntu/dists/x"));
        assert!(path_matches("/ubuntu/*", "/ubuntu/"));
        assert!(!path_matches("/ubuntu/*", "/ubuntu"));
        assert!(!path_matches("/ubuntu/*", "/ubuntufoo/x"));
        assert!(has_dot_segments("/ubuntu/../etc"));
        assert!(has_dot_segments("/ubuntu/%2E%2e/etc"));
        assert!(has_dot_segments("/ubuntu%2fx"));
        assert!(!has_dot_segments("/ubuntu/a.b/c..d"));
    }

    #[test]
    fn ports_methods_expiry() {
        let mut r = rule("x");
        assert!(r.matches_port(443) && r.matches_port(80) && !r.matches_port(22));
        r.ports = vec![22];
        assert!(r.matches_port(22) && !r.matches_port(443));
        assert!(r.matches_method("DELETE"));
        r.methods = vec!["GET".into()];
        assert!(r.matches_method("get") && !r.matches_method("POST"));
        let now = Utc::now();
        assert!(!r.expired(now));
        r.expires = Some(now - chrono::Duration::seconds(1));
        assert!(r.expired(now));
    }

    #[test]
    fn tuples() {
        let mut a = rule("h");
        a.methods = vec!["GET".into(), "POST".into()];
        let mut b = a.clone();
        b.methods = vec!["POST".into(), "GET".into()];
        b.secret = Some("s".into());
        b.expires = Some(Utc::now());
        assert!(a.same_tuple(&b));
        b.passthrough = true;
        assert!(!a.same_tuple(&b));
    }

    #[test]
    fn validation() {
        assert_eq!(validate_host("*.Example.com").unwrap(), "*.example.com");
        assert_eq!(validate_host("*").unwrap(), "*");
        assert_eq!(validate_host("10.0.0.1").unwrap(), "10.0.0.1");
        assert!(validate_host("").is_err());
        assert!(validate_host("a b").is_err());
        assert!(validate_host("a/b").is_err());
        assert!(validate_path("x").is_err());
        assert_eq!(validate_method("get").unwrap(), "GET");
        assert!(validate_method("G T").is_err());
    }
}
