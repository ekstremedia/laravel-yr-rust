//! Who the application says it is. MET Norway's terms require a `User-Agent` that names it and
//! says how to reach its owner, and count a made-up one as abuse.

use laravel::http::HeaderValue;

use crate::error::IdentificationError;

/// The domains kept for examples (RFC 2606), where nobody can be reached. Addresses at them have
/// been copied into real settings, such as the ones the PHP package `ekstremedia/laravel-yr`
/// shipped.
const EXAMPLES: [&str; 3] = ["example.com", "example.org", "example.net"];

/// A `User-Agent` fit to send to MET.
#[derive(Debug, Clone)]
pub(crate) struct UserAgent(String);

impl UserAgent {
    /// Check the configured value.
    pub(crate) fn parse(value: Option<&str>) -> Result<Self, IdentificationError> {
        let value = value.map(str::trim).filter(|value| !value.is_empty());
        let value = value.ok_or(IdentificationError::Missing)?;
        let lower = value.to_lowercase();

        if domains(&lower).any(is_example) {
            return Err(IdentificationError::Placeholder);
        }
        if HeaderValue::from_str(value).is_err() {
            return Err(IdentificationError::NotAHeader);
        }
        if domains(value).next().is_none() {
            return Err(IdentificationError::NoContact);
        }

        Ok(Self(value.to_owned()))
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

/// The domain of each word of the value that is an email address, a link or a domain name.
fn domains(value: &str) -> impl Iterator<Item = &str> {
    value
        .split(|c: char| c.is_whitespace() || "();,<>".contains(c))
        .filter_map(|word| {
            let word = word.strip_prefix('+').unwrap_or(word);
            let word = word
                .strip_prefix("https://")
                .or_else(|| word.strip_prefix("http://"))
                .unwrap_or(word);
            // A link's host comes before its path, and an address's domain after its `@`.
            let host = word.split('/').next().unwrap_or_default();
            let domain = match host.split_once('@') {
                Some(("", _)) => return None,
                Some((_, domain)) => domain,
                None => host,
            };
            // Without a port, and without brackets, quotes or a full stop after it.
            let domain = domain.split(':').next().unwrap_or_default();
            let domain = domain.trim_end_matches(|c: char| !c.is_ascii_alphanumeric());

            is_domain(domain).then_some(domain)
        })
}

/// Whether a domain, in lower case, is one kept for examples or lies under one.
fn is_example(domain: &str) -> bool {
    EXAMPLES.iter().any(|example| {
        domain
            .strip_suffix(example)
            .is_some_and(|under| under.is_empty() || under.ends_with('.'))
    })
}

/// A dotted name ending in letters, which tells `example.org` from the version in `App/1.0`.
fn is_domain(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(rest, last)| {
        !rest.is_empty() && last.len() >= 2 && last.chars().all(|c| c.is_ascii_alphabetic())
    })
}
