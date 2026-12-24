//! A forecast summed up by date, in the time zone of the place.
//!
//! A step belongs to the day it starts in, also when its six hours run over midnight. A day that
//! the forecast does not cover from midnight to midnight says it is [`partial`](Day::partial).
//!
//! # How rain is added up
//!
//! No hour is counted twice:
//!
//! 1. A step with a one-hour amount counts that hour.
//! 2. A step without one counts its six-hour amount only where the steps have thinned out: the next
//!    one is more than an hour off, or there is none.
//! 3. That can leave hours between what is counted and the next step: where the steps thin out, and
//!    where an hour among hourly steps has no amount. They are the end of the six hours that stop at
//!    that next step, so they get that six-hour amount less what is already counted of it, and never
//!    less than zero.
//! 4. A six-hour amount that starts inside hours already counted cannot be split, because MET does
//!    not say when in the six hours it falls. It is left out whole, so such a day can come out too
//!    low, never counted double. MET's steps are not known to do this.
//!
//! An amount belongs to the day its first counted hour is in.

use laravel::time::civil::Date;
use laravel::time::tz::TimeZone;
use laravel::time::{SignedDuration, Timestamp};
use serde::Serialize;

use crate::forecast::{Forecast, Period, Step};
use crate::symbol::Symbol;

/// One date's weather. A value MET gave nothing for is `None`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Day {
    /// The date in the time zone asked for.
    pub date: Date,
    /// The forecast does not cover all of the date: it starts after its midnight, as on the first
    /// day, or ends before the next one, as on the last. Only the two ends are looked at: steps or
    /// values missing in between do not make a date partial.
    pub partial: bool,
    /// Lowest temperature, °C.
    pub temperature_min: Option<f64>,
    /// Highest temperature, °C.
    pub temperature_max: Option<f64>,
    /// Rain, or snow and sleet as water, mm with one decimal.
    pub precipitation: Option<f64>,
    /// The highest chance of rain MET gives for any one period of the date, percent. It is not the
    /// chance of rain at some time of the day, which would be as high or higher.
    ///
    /// Each step that starts on the date counts with its hour. Its six hours count instead where the
    /// hour has no chance and the next step is more than an hour away, or there is none. Where the
    /// last hourly step has a chance of its own, that alone speaks for it, also if hours follow
    /// before the next step.
    pub precipitation_probability_max: Option<f64>,
    /// Strongest mean wind, m/s. Gusts are [`wind_gust_max`](Self::wind_gust_max).
    pub wind_speed_max: Option<f64>,
    /// Strongest gust, m/s. MET gives gusts for the first days only, so on the day they end it is
    /// the strongest of the hours that have one.
    pub wind_gust_max: Option<f64>,
    /// What the middle of the day looks like: the six hours centred nearest 12:00, or the hour
    /// nearest it when the day has no six hours.
    pub symbol: Option<Symbol>,
}

impl Forecast {
    /// The forecast day by day in `zone`, such as `TimeZone::get("Europe/Oslo")`. Every date with
    /// a step is there, in order.
    #[must_use]
    pub fn days(&self, zone: &TimeZone) -> Vec<Day> {
        let date_of = |time: Timestamp| time.to_zoned_datetime(zone.clone()).date();
        let starts = self.steps.first().map(|step| step.time);
        let ends = self.steps.iter().map(end).max();
        let temperatures = temperatures(&self.steps);
        let chances = chances(&self.steps);
        let rain = rain(&self.steps);

        self.steps
            .chunk_by(|a, b| date_of(a.time) == date_of(b.time))
            .map(|steps| {
                let date = date_of(steps[0].time);
                let on_date = |known: &[(Timestamp, f64)]| -> Vec<f64> {
                    known
                        .iter()
                        .filter(|(time, _)| date_of(*time) == date)
                        .map(|(_, value)| *value)
                        .collect()
                };
                let degrees = on_date(&temperatures);
                let fallen = rain
                    .iter()
                    .filter(|rain| date_of(rain.from) == date)
                    .map(|rain| rain.millimetres);

                Day {
                    date,
                    partial: !covers(date, zone, starts, ends),
                    temperature_min: degrees.iter().copied().reduce(f64::min),
                    temperature_max: degrees.iter().copied().reduce(f64::max),
                    precipitation: fallen.reduce(|a, b| a + b).map(|sum| (sum * 10.0).round() / 10.0),
                    precipitation_probability_max: on_date(&chances).into_iter().reduce(f64::max),
                    wind_speed_max: steps.iter().filter_map(|step| step.wind_speed).reduce(f64::max),
                    wind_gust_max: steps.iter().filter_map(|step| step.wind_gust).reduce(f64::max),
                    symbol: midday_symbol(steps, date, zone),
                }
            })
            .collect()
    }
}

/// How far a step's periods reach.
fn end(step: &Step) -> Timestamp {
    let hours = [&step.next_hour, &step.next_six_hours]
        .into_iter()
        .flatten()
        .map(|period| period.hours)
        .max()
        .unwrap_or(0);

    after(step.time, hours)
}

fn after(time: Timestamp, hours: u8) -> Timestamp {
    time + SignedDuration::from_hours(hours.into())
}

/// Whether the forecast reaches over the whole date.
fn covers(date: Date, zone: &TimeZone, starts: Option<Timestamp>, ends: Option<Timestamp>) -> bool {
    let midnight = |date: Date| date.to_zoned_datetime(zone.clone()).map(|start| start.timestamp());

    midnight(date).is_ok_and(|midnight| starts.is_some_and(|starts| starts <= midnight))
        && date
            .tomorrow()
            .and_then(midnight)
            .is_ok_and(|next| ends.is_some_and(|ends| ends >= next))
}

/// Each step, and whether the steps have thinned out there: the next one is more than an hour off,
/// or there is none, so that this one stands for the time in between.
fn spaced(steps: &[Step]) -> impl Iterator<Item = (&Step, bool)> {
    steps.iter().enumerate().map(|(index, step)| {
        let thinned = steps.get(index + 1).is_none_or(|next| next.time > after(step.time, 1));

        (step, thinned)
    })
}

/// Every temperature known, each with the time of the step that tells it: the one at that moment,
/// and, where the steps have thinned out, the six hours' lowest and highest, which say what happens
/// in between.
fn temperatures(steps: &[Step]) -> Vec<(Timestamp, f64)> {
    let mut known = Vec::new();

    for (step, thinned) in spaced(steps) {
        let six = step.next_six_hours.as_ref().filter(|_| thinned);
        let extremes = six.map(|six| [six.temperature_min, six.temperature_max]);
        let degrees = [step.temperature]
            .into_iter()
            .chain(extremes.into_iter().flatten())
            .flatten();

        known.extend(degrees.map(|degrees| (step.time, degrees)));
    }

    known
}

/// What a step tells of a value of its periods, and for how many hours: its hour's, or else, where
/// the steps have thinned out, its six hours'. Where hourly steps follow, their hours speak for the
/// time an hour without a value leaves open.
fn told(step: &Step, thinned: bool, value: fn(&Period) -> Option<f64>) -> Option<(u8, f64)> {
    let of = |period: &Option<Period>| period.as_ref().and_then(|period| Some((period.hours, value(period)?)));

    of(&step.next_hour).or_else(|| of(&step.next_six_hours).filter(|_| thinned))
}

/// Every chance of rain that counts, each with the time of its step.
fn chances(steps: &[Step]) -> Vec<(Timestamp, f64)> {
    spaced(steps)
        .filter_map(|(step, thinned)| {
            let (_, chance) = told(step, thinned, |period| period.precipitation_probability)?;

            Some((step.time, chance))
        })
        .collect()
}

/// Rain over hours that no other amount counts.
struct Rain {
    from: Timestamp,
    until: Timestamp,
    millimetres: f64,
}

/// The rain of the whole forecast, without overlaps and in time order. The module says how.
fn rain(steps: &[Step]) -> Vec<Rain> {
    let mut counted: Vec<Rain> = Vec::new();

    for (step, thinned) in spaced(steps) {
        if let Some(covered) = counted.last().map(|last| last.until)
            && covered < step.time
        {
            counted.extend(left_over(steps, &counted, covered, step.time));
        }

        let Some((hours, millimetres)) = told(step, thinned, |period| period.precipitation) else {
            continue;
        };
        if counted.last().is_none_or(|last| step.time >= last.until) {
            counted.push(Rain {
                from: step.time,
                until: after(step.time, hours),
                millimetres,
            });
        }
    }

    counted
}

/// The rain from `covered` to `next`, taken from the six hours that end at `next`: their amount
/// less what is already counted of them.
fn left_over(steps: &[Step], counted: &[Rain], covered: Timestamp, next: Timestamp) -> Option<Rain> {
    let start = next - SignedDuration::from_hours(6);
    // An amount that began before the six hours and reaches into them cannot be taken out.
    if counted.iter().any(|rain| rain.from < start && start < rain.until) {
        return None;
    }

    let six = steps.iter().find(|step| step.time == start)?.next_six_hours.as_ref()?;
    let already: f64 = counted
        .iter()
        .filter(|rain| rain.from >= start)
        .map(|rain| rain.millimetres)
        .sum();

    Some(Rain {
        from: covered.max(start),
        until: next,
        millimetres: (six.precipitation? - already).max(0.0),
    })
}

/// The symbol of the period centred nearest noon, preferring six hours, which tell more of a day.
fn midday_symbol(steps: &[Step], date: Date, zone: &TimeZone) -> Option<Symbol> {
    let noon = date.at(12, 0, 0, 0).to_zoned_datetime(zone.clone()).ok()?.timestamp();
    let nearest = |period_of: fn(&Step) -> Option<&Period>| {
        steps
            .iter()
            .filter_map(|step| {
                let period = period_of(step)?;
                let middle = step.time + SignedDuration::from_mins(i64::from(period.hours) * 30);

                Some((middle.duration_since(noon).abs(), period.symbol.as_ref()?))
            })
            .min_by_key(|(distance, _)| *distance)
            .map(|(_, symbol)| symbol.clone())
    };

    nearest(|step| step.next_six_hours.as_ref()).or_else(|| nearest(|step| step.next_hour.as_ref()))
}
