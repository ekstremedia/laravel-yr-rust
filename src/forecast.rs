//! The forecast as this package keeps and hands out: the parts of MET's Locationforecast an
//! application shows, typed. It is also what goes in the cache, which keeps the copy small.
//!
//! The only code that reads the format of MET's Locationforecast is here. What MET leaves out is
//! `None`, never zero: the forecast thins out the further it reaches, and no gusts is not the same
//! as no wind.

use std::ops::Range;

use laravel::time::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};

use crate::error::Error;
use crate::symbol::Symbol;

// Limits far above MET's forecasts, which have about 90 steps over about 10 days. Anything past
// them is broken or forged, and would make the sums slow or overflow at the ends of the calendar.
const MOST_STEPS: usize = 500;
const LONGEST_SPAN: SignedDuration = SignedDuration::from_hours(30 * 24);
/// 1 January 2000 to 1 January 2100.
pub(crate) const YEARS: Range<Timestamp> = Timestamp::constant(946_684_800, 0)..Timestamp::constant(4_102_444_800, 0);

/// MET's forecast for a place. [`days`](Self::days) sums it up by date.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Forecast {
    /// When MET last made this forecast (`meta.updated_at`), which is not when it was fetched.
    pub updated_at: Timestamp,
    /// In time order, never empty: an hour apart for about the first two and a half days, then six
    /// hours apart.
    pub steps: Vec<Step>,
}

/// The weather from one moment on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Step {
    /// The moment.
    pub time: Timestamp,
    /// Air temperature at that moment, °C.
    pub temperature: Option<f64>,
    /// MET's "feels like" temperature (`apparent_air_temperature`), °C.
    pub feels_like: Option<f64>,
    /// Mean wind, m/s.
    pub wind_speed: Option<f64>,
    /// Strongest gust, m/s.
    pub wind_gust: Option<f64>,
    /// The direction the wind comes from, degrees clockwise from north.
    pub wind_from: Option<f64>,
    /// The hour that starts at [`time`](Self::time).
    pub next_hour: Option<Period>,
    /// The six hours that start at [`time`](Self::time). The hourly steps have these too, so the
    /// six hours of neighbouring steps overlap: do not add them up. [`Forecast::days`] does that.
    pub next_six_hours: Option<Period>,
}

impl Step {
    /// The shortest period MET describes from this step on: the hour, else the six hours. This is
    /// the rain and the symbol to show beside the step.
    #[must_use]
    pub fn period(&self) -> Option<&Period> {
        self.next_hour.as_ref().or(self.next_six_hours.as_ref())
    }
}

/// The weather over a stretch of hours.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Period {
    /// How long it is: 1 or 6.
    pub hours: u8,
    /// Rain, or snow and sleet as water, mm in all.
    pub precipitation: Option<f64>,
    /// The chance of any, percent.
    pub precipitation_probability: Option<f64>,
    /// Lowest air temperature, °C. MET gives it for six hours only.
    pub temperature_min: Option<f64>,
    /// Highest air temperature, °C. MET gives it for six hours only.
    pub temperature_max: Option<f64>,
    /// What it looks like.
    pub symbol: Option<Symbol>,
}

impl Forecast {
    /// Read the body of a `complete` answer.
    pub(crate) fn read(body: &[u8]) -> Result<Self, Error> {
        let document: Document = serde_json::from_slice(body).map_err(|error| Error::Unreadable(error.to_string()))?;
        let Properties { meta, timeseries } = document.properties;
        if timeseries.is_empty() || timeseries.len() > MOST_STEPS {
            return Err(Error::Unreadable(format!("it has {} time steps", timeseries.len())));
        }

        let mut steps: Vec<Step> = timeseries.into_iter().map(Entry::step).collect();
        steps.sort_by_key(|step| step.time);
        let (first, last) = (steps[0].time, steps[steps.len() - 1].time);
        if !YEARS.contains(&first) || !YEARS.contains(&last) || last.duration_since(first) > LONGEST_SPAN {
            return Err(Error::Unreadable(format!("its time steps run from {first} to {last}")));
        }

        Ok(Self {
            updated_at: meta.updated_at,
            steps,
        })
    }
}

// MET's format, as far as it is read. What tells a forecast from any other JSON is required;
// every value is optional, and what is not named here is skipped.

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
    next_6_hours: Option<Next>,
}

#[derive(Deserialize)]
struct Instant {
    details: InstantDetails,
}

#[derive(Deserialize)]
struct InstantDetails {
    air_temperature: Option<f64>,
    apparent_air_temperature: Option<f64>,
    wind_speed: Option<f64>,
    wind_speed_of_gust: Option<f64>,
    wind_from_direction: Option<f64>,
}

#[derive(Deserialize)]
struct Next {
    summary: Option<Summary>,
    #[serde(default)]
    details: PeriodDetails,
}

#[derive(Deserialize)]
struct Summary {
    symbol_code: Option<Symbol>,
}

#[derive(Default, Deserialize)]
struct PeriodDetails {
    precipitation_amount: Option<f64>,
    probability_of_precipitation: Option<f64>,
    air_temperature_min: Option<f64>,
    air_temperature_max: Option<f64>,
}

impl Entry {
    fn step(self) -> Step {
        let Data {
            instant: Instant { details },
            next_1_hours,
            next_6_hours,
        } = self.data;

        Step {
            time: self.time,
            temperature: details.air_temperature,
            feels_like: details.apparent_air_temperature,
            wind_speed: details.wind_speed,
            wind_gust: details.wind_speed_of_gust,
            wind_from: details.wind_from_direction,
            next_hour: next_1_hours.map(|next| next.period(1)),
            next_six_hours: next_6_hours.map(|next| next.period(6)),
        }
    }
}

impl Next {
    fn period(self, hours: u8) -> Period {
        Period {
            hours,
            precipitation: self.details.precipitation_amount,
            precipitation_probability: self.details.probability_of_precipitation,
            temperature_min: self.details.air_temperature_min,
            temperature_max: self.details.air_temperature_max,
            symbol: self.summary.and_then(|summary| summary.symbol_code),
        }
    }
}
