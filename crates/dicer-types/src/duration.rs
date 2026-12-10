use std::time::Duration;

#[derive(Debug, thiserror::Error)]
#[error("invalid duration {0:?}")]
pub struct InvalidDuration(pub String);

/// Parse a duration in Go `time.ParseDuration` syntax (`2m0s`, `1.5s`, `500ms`).
/// A bare integer is accepted as seconds, which some clients send.
pub fn parse_go_duration(s: &str) -> Result<Duration, InvalidDuration> {
    let s = s.trim();
    if let Ok(secs) = s.parse::<u64>() {
        return Ok(Duration::from_secs(secs));
    }
    let ns = go_parse_duration::parse_duration(s).map_err(|_| InvalidDuration(s.to_string()))?;
    if ns < 0 {
        return Err(InvalidDuration(s.to_string()));
    }
    Ok(Duration::from_nanos(ns as u64))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn go_formats() {
        assert_eq!(parse_go_duration("2m0s").unwrap(), Duration::from_secs(120));
        assert_eq!(
            parse_go_duration("1.5s").unwrap(),
            Duration::from_millis(1500)
        );
        assert_eq!(
            parse_go_duration("500ms").unwrap(),
            Duration::from_millis(500)
        );
        assert_eq!(parse_go_duration("30").unwrap(), Duration::from_secs(30));
        assert!(parse_go_duration("bogus").is_err());
    }
}
