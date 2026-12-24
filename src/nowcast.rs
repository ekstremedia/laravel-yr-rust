//! The nowcast as this package keeps and hands out: whether the radar sees a place, how hard it
//! rains or snows there over the next two hours, and what the next hour looks like.
//!
//! The only code that reads the format of MET's Nowcast is here. Where the radar does not see there
//! are no steps at all, so that "not known" cannot be read as "dry".

use laravel::time::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};

use crate::error::Error;
use crate::forecast::YEARS;
use crate::symbol::Symbol;

// Limits far above MET's nowcasts, which have about 23 steps over two hours. Anything past them is
// broken or forged.
const MOST_STEPS: usize = 100;
const LONGEST_SPAN: SignedDuration = SignedDuration::from_hours(24);

/// MET's nowcast for a place: what the radar expects in the next two hours.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Nowcast {
    /// When MET made it (`meta.updated_at`), which is not when it was fetched. `None` for a place
    /// outside the Nowcast's area, for which MET makes none.
    pub updated_at: Option<Timestamp>,
    /// What the radar says.
    pub radar: Radar,
    /// What the next hour looks like, which tells rain from sleet and snow. It comes from MET's
    /// forecast model, so it can be there where the radar does not see.
    pub symbol: Option<Symbol>,
}

/// Whether the weather radar sees a place (MET's `radar_coverage`), and if so what it expects.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Radar {
    /// `ok`. The steps are in time order, about five minutes apart and never empty. A step for
    /// which MET gives no rate, or one below zero, is left out.
    ///
    /// Coverage does not promise steps ahead of now: there may be a single step, there may be holes,
    /// and in an old answer all of them may have passed. Look at the steps from now on, and call a
    /// place dry only as far ahead as they reach without a hole.
    Covered(Vec<NowcastStep>),
    /// `temporarily unavailable`: the radar is down for now. Also a state this version does not
    /// know, and an `ok` without a single usable rate.
    Unavailable,
    /// `no coverage`: the place is beyond the radar's range or hidden from it by the terrain, or it
    /// is outside the Nowcast's area (the Nordics).
    NoCoverage,
}

/// The precipitation at one moment.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NowcastStep {
    /// The moment.
    pub time: Timestamp,
    /// Rain, or snow and sleet as water, in mm an hour.
    pub precipitation_rate: f64,
}

impl Nowcast {
    /// What MET's refusal of a place outside its area amounts to.
    pub(crate) fn outside_area() -> Self {
        Self {
            updated_at: None,
            radar: Radar::NoCoverage,
            symbol: None,
        }
    }

    /// Read the body of a `complete` answer.
    pub(crate) fn read(body: &[u8]) -> Result<Self, Error> {
        let document: Document = serde_json::from_slice(body).map_err(|error| Error::Unreadable(error.to_string()))?;
        let Properties { meta, mut timeseries } = document.properties;
        if timeseries.is_empty() || timeseries.len() > MOST_STEPS {
            return Err(Error::Unreadable(format!("it has {} time steps", timeseries.len())));
        }

        timeseries.sort_by_key(|entry| entry.time);
        let (first, last) = (timeseries[0].time, timeseries[timeseries.len() - 1].time);
        if !YEARS.contains(&first) || !YEARS.contains(&last) || last.duration_since(first) > LONGEST_SPAN {
            return Err(Error::Unreadable(format!("its time steps run from {first} to {last}")));
        }

        // MET puts the next hour on the first step alone.
        let symbol = timeseries[0]
            .data
            .next_1_hours
            .take()
            .and_then(|next| next.summary)
            .and_then(|summary| summary.symbol_code);
        let radar = match meta.radar_coverage.as_str() {
            "ok" => Radar::covered(timeseries),
            "no coverage" => Radar::NoCoverage,
            // Also what MET may add: a state nobody here understands says nothing about rain.
            _ => Radar::Unavailable,
        };

        Ok(Self {
            updated_at: Some(meta.updated_at),
            radar,
            symbol,
        })
    }
}

impl Radar {
    fn covered(timeseries: Vec<Entry>) -> Self {
        let steps: Vec<NowcastStep> = timeseries.into_iter().filter_map(Entry::step).collect();

        if steps.is_empty() {
            Self::Unavailable
        } else {
            Self::Covered(steps)
        }
    }
}

// MET's format, as far as it is read. What tells a nowcast from any other JSON is required, and
// what is not named here is skipped.

#[derive(Deserialize)]
struct Document {
    properties: Properties,
}

#[derive(Deserialize)]
struct Properties {
    meta: Meta,
    timeseries: Vec<Entry>,
}

#[derive(Deserialize)]
struct Meta {
    updated_at: Timestamp,
    radar_coverage: String,
}

#[derive(Deserialize)]
struct Entry {
    time: Timestamp,
    data: Data,
}

#[derive(Deserialize)]
struct Data {
    instant: Instant,
    next_1_hours: Option<Next>,
}

#[derive(Deserialize)]
struct Instant {
    details: InstantDetails,
}

#[derive(Deserialize)]
struct InstantDetails {
    precipitation_rate: Option<f64>,
}

#[derive(Deserialize)]
struct Next {
    summary: Option<Summary>,
}

#[derive(Deserialize)]
struct Summary {
    symbol_code: Option<Symbol>,
}

impl Entry {
    fn step(self) -> Option<NowcastStep> {
        // A rate below zero is a marker or a fault, not a dry moment.
        let precipitation_rate = self
            .data
            .instant
            .details
            .precipitation_rate
            .filter(|rate| *rate >= 0.0)?;

        Some(NowcastStep {
            time: self.time,
            precipitation_rate,
        })
    }
}
