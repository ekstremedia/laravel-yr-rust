//! The one place that talks to MET Norway's Locationforecast, and the cache that keeps it from
//! talking more than it may. It knows no routes: an application decides who may ask for what.
//!
//! The rules are MET's (<https://api.met.no/doc/TermsOfService>): no request before a forecast
//! expires, `If-Modified-Since` after that, gzip, few decimals, and a pause when told to slow
//! down. All state is in the application's cache. The rules therefore hold only with a store that
//! keeps what is put in it and is shared by every process.

use std::io::Read;

use flate2::read::GzDecoder;
use laravel::cache::{self, LockTimeout};
use laravel::http::client::{self, Response};
use laravel::rate_limit::{self, Limit};
use laravel::task;
use laravel::time::fmt::rfc2822::DateTimeParser;
use laravel::time::{SignedDuration, Timestamp, ToSpan};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::config::YrConfig;
use crate::error::Error;
use crate::forecast::Forecast;
use crate::identification::UserAgent;

/// `complete` rather than `compact`, which lacks gusts and the chance of rain.
const URL: &str = "https://api.met.no/weatherapi/locationforecast/2.0/complete";
/// How long one request may take.
const TIMEOUT: SignedDuration = SignedDuration::from_secs(10);
/// A caller with no older copy waits this long for another's request: a little past its timeout.
const WAIT: SignedDuration = SignedDuration::from_secs(12);
/// A place's lock outlives the request it guards, and frees itself if its holder dies.
const LOCK: SignedDuration = SignedDuration::from_secs(30);
/// MET asks for at most one request every 30 minutes for a place in the Nordics. Elsewhere it is
/// every 3 hours, which its `Expires` header says itself.
const MIN_FRESH: SignedDuration = SignedDuration::from_mins(30);
/// An `Expires` further ahead than this is not believed. MET's are hours ahead at most.
const LONGEST_FRESH: SignedDuration = SignedDuration::from_hours(48);
/// The least a copy is kept, to be revalidated with `If-Modified-Since`. One that expires late is
/// kept longer: until it is no longer [usable](USABLE_PAST_EXPIRY).
const KEEP: SignedDuration = SignedDuration::from_hours(24);
/// How long after it expired a copy is still worth showing while MET cannot be asked.
const USABLE_PAST_EXPIRY: SignedDuration = SignedDuration::from_hours(6);
/// The pause after a `403`, and after a `429` that does not say how long.
const PAUSE: SignedDuration = SignedDuration::from_mins(5);
/// The shortest pause after a `429`, whatever it says.
const SHORTEST_PAUSE: SignedDuration = SignedDuration::from_mins(1);
/// A `Retry-After` beyond this is not believed.
const LONGEST_PAUSE: SignedDuration = SignedDuration::from_hours(24);
/// How long a place is left alone after a failed request, so that the callers who waited for it,
/// and every reload after them, do not repeat it one by one.
const HOLD: SignedDuration = SignedDuration::from_mins(1);
/// Requests allowed at once, and again every second. It keeps any second under 10 requests, half
/// of MET's limit for an application.
const PER_SECOND: u32 = 5;
/// Far above a `complete` answer (some hundred kilobytes): only a broken or hostile one is larger.
const LARGEST_BODY: u64 = 4 * 1024 * 1024;
/// Set while no place may be asked for, to when that ends.
const PAUSED: &str = "yr:paused";
/// Held while [`PAUSED`] is changed.
const PAUSING: &str = "yr:paused:lock";

/// A place to forecast for, already rounded as MET wants it: four decimals (about 10 metres) and
/// whole metres of altitude.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    /// Ten-thousandths of a degree, so that equal places are equal numbers.
    latitude: i32,
    longitude: i32,
    altitude: Option<i32>,
}

impl Place {
    /// A place from degrees and, when it is known, metres above sea level. Without an altitude
    /// MET uses a coarse terrain model of its own.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidPlace`] for numbers that are not on Earth.
    pub fn new(latitude: f64, longitude: f64, altitude: Option<f64>) -> Result<Self, Error> {
        let altitude = match altitude {
            // The deepest trench and the highest summit, with room to spare.
            Some(metres) => Some(scaled(metres, -12_000.0..=9_000.0, 1.0)?),
            None => None,
        };

        Ok(Self {
            latitude: scaled(latitude, -90.0..=90.0, 10_000.0)?,
            longitude: scaled(longitude, -180.0..=180.0, 10_000.0)?,
            altitude,
        })
    }

    /// Degrees north.
    #[must_use]
    pub fn latitude(&self) -> f64 {
        f64::from(self.latitude) / 10_000.0
    }

    /// Degrees east.
    #[must_use]
    pub fn longitude(&self) -> f64 {
        f64::from(self.longitude) / 10_000.0
    }

    /// Metres above sea level, when given.
    #[must_use]
    pub fn altitude(&self) -> Option<i32> {
        self.altitude
    }

    fn cache_key(&self) -> String {
        let altitude = self.altitude.map(|metres| metres.to_string()).unwrap_or_default();

        format!("yr:forecast:{}:{}:{altitude}", self.latitude, self.longitude)
    }

    fn query(&self) -> serde_json::Value {
        let mut query = json!({
            "lat": format!("{:.4}", self.latitude()),
            "lon": format!("{:.4}", self.longitude()),
        });
        if let Some(metres) = self.altitude {
            query["altitude"] = metres.into();
        }

        query
    }
}

/// `value` in units of `1 / scale`, if it is within `range`.
fn scaled(value: f64, range: std::ops::RangeInclusive<f64>, scale: f64) -> Result<i32, Error> {
    // `contains` is false for NaN too.
    if !range.contains(&value) {
        return Err(Error::InvalidPlace);
    }

    Ok((value * scale).round() as i32)
}

/// A forecast and how old it is.
#[derive(Debug, Clone)]
pub struct Answer {
    /// The forecast itself.
    pub forecast: Forecast,
    /// When MET last sent it, or confirmed that it had not changed.
    pub fetched_at: Timestamp,
    /// Until when it is current. In a stale answer this has passed.
    pub expires: Timestamp,
    /// The answer has expired, and is up to 6 hours past that: MET could not be asked, or another
    /// caller is asking right now and this one did not wait. Show it with
    /// [`fetched_at`](Self::fetched_at).
    pub stale: bool,
}

/// The copy in the cache.
#[derive(Debug, Serialize, Deserialize)]
struct Kept {
    forecast: Forecast,
    fetched_at: Timestamp,
    expires: Timestamp,
    /// MET's header as it was sent, to be sent back unchanged.
    last_modified: Option<String>,
}

impl Kept {
    async fn load(key: &str) -> Result<Option<Self>, Error> {
        let stored: Option<serde_json::Value> = cache::get(key).await?;

        // A copy in an older shape, from before a deploy, counts as none.
        Ok(stored.and_then(|value| serde_json::from_value(value).ok()))
    }

    /// The copy a `200` or `203` gives.
    fn from_response(response: &Response, now: Timestamp) -> Result<Self, Error> {
        Ok(Self {
            forecast: Forecast::read(&unpacked(response)?)?,
            fetched_at: now,
            expires: expiry(response, now),
            last_modified: response.header("last-modified").map(str::to_owned),
        })
    }

    /// The copy after a `304`: the same forecast, current again.
    fn renewed(self, response: &Response, now: Timestamp) -> Self {
        let last_modified = response.header("last-modified").map(str::to_owned);

        Self {
            fetched_at: now,
            expires: expiry(response, now),
            last_modified: last_modified.or(self.last_modified),
            ..self
        }
    }

    fn is_fresh(&self, now: Timestamp) -> bool {
        now < self.expires
    }

    fn is_usable(&self, now: Timestamp) -> bool {
        now < self.expires + USABLE_PAST_EXPIRY
    }

    fn answer(self, now: Timestamp) -> Answer {
        Answer {
            stale: !self.is_fresh(now),
            forecast: self.forecast,
            fetched_at: self.fetched_at,
            expires: self.expires,
        }
    }
}

/// Fetches forecasts from MET. The provider registers one: take it in a handler as
/// `Inject<MetClient>`.
#[derive(Debug, Clone)]
pub struct MetClient {
    /// `None` when the package is switched off.
    user_agent: Option<UserAgent>,
}

impl MetClient {
    pub(crate) fn new(config: &YrConfig) -> Result<Self, Error> {
        let user_agent = config
            .enabled
            .then(|| UserAgent::parse(config.user_agent.as_deref()))
            .transpose()?;

        Ok(Self { user_agent })
    }

    /// Whether the package is switched on.
    #[must_use]
    pub fn enabled(&self) -> bool {
        self.user_agent.is_some()
    }

    /// The forecast for a place: from the cache until it expires, then from MET. One caller at a
    /// time asks for a place; the others take the old copy, or wait when there is none. When MET
    /// cannot be asked, the old copy is answered as [`stale`](Answer::stale).
    ///
    /// What has to be asked of MET is asked in a task of its own, which goes on if the caller is
    /// dropped, as a handler is when its client disconnects: a request already sent has its
    /// answer, or MET's demand for a pause, recorded all the same, unless the application stops
    /// first.
    ///
    /// With the `database` cache store on the application's own connection, call this outside a
    /// database transaction: the framework refuses queries from a spawned task while its caller
    /// has one open.
    ///
    /// # Errors
    ///
    /// [`Error::Disabled`] when switched off. Otherwise an error only when there is no copy
    /// recent enough to answer with, or the cache fails.
    ///
    /// # Panics
    ///
    /// Panics outside an application context, as the cache and the HTTP client do.
    pub async fn forecast(&self, place: Place) -> Result<Answer, Error> {
        let user_agent = self.user_agent.clone().ok_or(Error::Disabled)?;
        let key = place.cache_key();
        let now = now();
        let kept = match Kept::load(&key).await? {
            Some(kept) if kept.is_fresh(now) => return Ok(kept.answer(now)),
            kept => kept,
        };

        let old = kept.filter(|kept| kept.is_usable(now));
        let update = task::spawn(async move { update(&user_agent, place, &key, old).await });

        match update.await {
            Ok(answer) => answer,
            Err(failed) if failed.is_panic() => std::panic::resume_unwind(failed.into_panic()),
            // Nothing cancels the task but the end of the runtime.
            Err(_) => Err(Error::NotNow),
        }
    }
}

/// Bring a place's copy up to date, one caller at a time. `old` is the copy that will do while
/// another is at it.
async fn update(user_agent: &UserAgent, place: Place, key: &str, old: Option<Kept>) -> Result<Answer, Error> {
    let lock = cache::lock(&format!("{key}:lock"), LOCK)?;
    let refresh = || async { Ok(refresh(user_agent, place, key).await) };

    match old {
        // Someone else is asking: the old copy now is better than the new one later.
        Some(old) => lock.get(refresh).await?.unwrap_or_else(|| Ok(old.answer(now()))),
        None => match lock.block(WAIT).get(refresh).await {
            Err(error) if error.is::<LockTimeout>() => Err(Error::NotNow),
            waited => waited?,
        },
    }
}

/// Ask MET for a place and record what it says. The caller holds the place's lock.
async fn refresh(user_agent: &UserAgent, place: Place, key: &str) -> Result<Answer, Error> {
    // Whoever held the lock before may have just stored a fresh copy.
    let started = now();
    let kept = match Kept::load(key).await? {
        Some(kept) if kept.is_fresh(started) => return Ok(kept.answer(started)),
        kept => kept,
    };

    match ask(user_agent, place, key, kept.as_ref()).await {
        Ok(Asked::Sent(new)) => store(key, new).await,
        Ok(Asked::Unchanged(response)) => {
            let old = kept.ok_or(Error::Refused(response.status()))?;

            store(key, old.renewed(&response, now())).await
        }
        Err(error) => {
            let now = now();

            kept.filter(|kept| kept.is_usable(now))
                .map(|kept| kept.answer(now))
                .ok_or(error)
        }
    }
}

async fn store(key: &str, kept: Kept) -> Result<Answer, Error> {
    // Not dropped while MET forbids asking again, nor while it is still worth showing.
    let usable = (kept.expires + USABLE_PAST_EXPIRY).duration_since(now());
    cache::put(key, &kept, KEEP.max(usable)).await?;

    Ok(kept.answer(now()))
}

/// What MET had to say.
enum Asked {
    /// A forecast.
    Sent(Kept),
    /// `304`: the copy we have is still the latest.
    Unchanged(Response),
}

/// Send one request, if one may be sent, and hold the place for a while if it fails.
async fn ask(user_agent: &UserAgent, place: Place, key: &str, kept: Option<&Kept>) -> Result<Asked, Error> {
    let hold = format!("{key}:hold");
    may_ask(&hold).await?;

    let asked = exchange(user_agent, place, kept).await;

    // A pause covers every place already, and may be shorter than the hold.
    if let Err(error) = &asked
        && !cache::has(PAUSED).await?
    {
        tracing::warn!(%error, "No forecast from MET");
        cache::put(&hold, true, HOLD).await?;
    }

    asked
}

/// Refuse to send during a pause, during a place's hold, or past the application's own rate.
async fn may_ask(hold: &str) -> Result<(), Error> {
    if cache::has(PAUSED).await? || cache::has(hold).await? {
        return Err(Error::NotNow);
    }
    // Counted last, so that only requests that are sent use up the rate.
    if rate_limit::attempt("yr:met", Limit::per(PER_SECOND, 1.second()))
        .await?
        .is_err()
    {
        return Err(Error::NotNow);
    }

    Ok(())
}

/// One request and what its status means.
async fn exchange(user_agent: &UserAgent, place: Place, kept: Option<&Kept>) -> Result<Asked, Error> {
    let mut request = client::get(URL)
        .query(place.query())
        .user_agent(user_agent.as_str())
        // The framework's client does not unpack, so asking and unpacking are both ours.
        .header("accept-encoding", "gzip")
        .timeout(TIMEOUT);
    if let Some(since) = kept.and_then(|kept| kept.last_modified.as_deref()) {
        request = request.header("if-modified-since", since);
    }

    let response = request.await?;
    let status = response.status();

    match status.as_u16() {
        200 => {}
        203 => tracing::warn!("MET answered 203: this version of Locationforecast is deprecated"),
        // Without a copy to renew, a 304 is a refusal like any other.
        304 if kept.is_some() => return Ok(Asked::Unchanged(response)),
        429 => {
            tracing::warn!("MET answered 429: too many requests");
            pause(retry_after(&response, now())).await?;

            return Err(Error::Refused(status));
        }
        403 => {
            tracing::error!("MET answered 403: check YR_USER_AGENT and MET's terms of service");
            pause(PAUSE).await?;

            return Err(Error::Refused(status));
        }
        _ => return Err(Error::Refused(status)),
    }

    Ok(Asked::Sent(Kept::from_response(&response, now())?))
}

/// Stop all requests, for every place and process, for `length`. A pause already on that ends later
/// stands.
async fn pause(length: SignedDuration) -> Result<(), Error> {
    let until = now() + length;
    // Requests in flight together can be refused together: the lock lets the longest demand win.
    let locked = cache::lock(PAUSING, LOCK)?
        .block(WAIT)
        .get(|| lengthen(until, length))
        .await;

    match locked {
        // A holder that was killed keeps the lock until it expires. No demand may go unrecorded.
        Err(error) if error.is::<LockTimeout>() => lengthen(until, length).await?,
        locked => locked?,
    }

    Ok(())
}

/// Record a pause that ends at `until`, `length` from when it was asked for, unless the one already
/// on ends later.
async fn lengthen(until: Timestamp, length: SignedDuration) -> laravel::Result<()> {
    if cache::get::<Timestamp>(PAUSED)
        .await?
        .is_none_or(|current| current < until)
    {
        cache::put(PAUSED, until, length).await?;
    }

    Ok(())
}

/// The body as sent, or unpacked if it was gzipped.
fn unpacked(response: &Response) -> Result<Vec<u8>, Error> {
    let body = &response.bytes()[..];
    let gzipped = response
        .header("content-encoding")
        .is_some_and(|encoding| encoding.eq_ignore_ascii_case("gzip"));
    let reader: Box<dyn Read + '_> = if gzipped {
        Box::new(GzDecoder::new(body))
    } else {
        Box::new(body)
    };

    let mut plain = Vec::new();
    // One byte past the limit tells a body at the limit from one over it.
    reader
        .take(LARGEST_BODY + 1)
        .read_to_end(&mut plain)
        .map_err(|error| Error::Unreadable(error.to_string()))?;
    if plain.len() as u64 > LARGEST_BODY {
        return Err(Error::Unreadable(format!("it is over {LARGEST_BODY} bytes")));
    }

    Ok(plain)
}

/// When an answer stops being current: MET's `Expires`, but never sooner than [`MIN_FRESH`] nor
/// later than [`LONGEST_FRESH`].
fn expiry(response: &Response, now: Timestamp) -> Timestamp {
    let soonest = now + MIN_FRESH;

    response
        .header("expires")
        .and_then(http_date)
        .map_or(soonest, |expires| expires.clamp(soonest, now + LONGEST_FRESH))
}

/// How long a `429` asks for: seconds or a date, else [`PAUSE`], and at least [`SHORTEST_PAUSE`].
fn retry_after(response: &Response, now: Timestamp) -> SignedDuration {
    let asked = response.header("retry-after").and_then(|value| {
        let value = value.trim();

        value
            .parse()
            .ok()
            .map(SignedDuration::from_secs)
            .or_else(|| http_date(value).map(|until| until.duration_since(now)))
    });

    asked.unwrap_or(PAUSE).clamp(SHORTEST_PAUSE, LONGEST_PAUSE)
}

fn http_date(value: &str) -> Option<Timestamp> {
    DateTimeParser::new().parse_timestamp(value).ok()
}

/// The application's clock, which tests can move.
fn now() -> Timestamp {
    laravel::now().timestamp()
}
