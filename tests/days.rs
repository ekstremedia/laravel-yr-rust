//! Summing a forecast up by date: which day a step belongs to, and rain counted once.

mod common;

use common::{create, document, read, step};
use laravel::testing::prelude::*;
use laravel::time::civil::{Date, date};
use laravel::time::tz::TimeZone;
use laravel::time::{SignedDuration, Timestamp};
use laravel_yr::{Day, Light, Symbol};
use serde_json::{Value, json};

fn oslo() -> TimeZone {
    TimeZone::get("Europe/Oslo").expect("a time zone")
}

fn at(time: &str) -> Timestamp {
    time.parse().expect("a timestamp")
}

/// The time `hours` after `start`.
fn later(start: &str, hours: i64) -> Timestamp {
    at(start) + SignedDuration::from_hours(hours)
}

/// Give a step an hour with this much rain.
fn hour(mut step: Value, millimetres: f64) -> Value {
    step["data"]["next_1_hours"] = json!({ "details": { "precipitation_amount": millimetres } });
    step
}

/// Give a step six hours with this much rain.
fn six(mut step: Value, millimetres: f64) -> Value {
    step["data"]["next_6_hours"] = json!({ "details": { "precipitation_amount": millimetres } });
    step
}

fn temperature(mut step: Value, degrees: f64) -> Value {
    step["data"]["instant"]["details"]["air_temperature"] = degrees.into();
    step
}

/// Give a step's six hours their lowest and highest temperature.
fn extremes(mut step: Value, min: f64, max: f64) -> Value {
    step["data"]["next_6_hours"]["details"]["air_temperature_min"] = min.into();
    step["data"]["next_6_hours"]["details"]["air_temperature_max"] = max.into();
    step
}

fn symbol(mut step: Value, period: &str, code: &str) -> Value {
    step["data"][period]["summary"] = json!({ "symbol_code": code });
    step
}

async fn days(app: &Application, steps: Vec<Value>, zone: &TimeZone) -> Vec<Day> {
    read(app, document(steps)).await.days(zone)
}

/// The rain of a forecast whose steps all fall on one date in UTC.
async fn rain(app: &Application, steps: Vec<Value>) -> Option<f64> {
    let days = days(app, steps, &TimeZone::UTC).await;
    assert_eq!(days.len(), 1, "{days:?}");

    days[0].precipitation
}

/// Hourly steps from `start`, each with 0.1 mm and the number of the hour as temperature.
fn hourly(start: &str, count: i64) -> Vec<Value> {
    (0..count)
        .map(|index| hour(temperature(step(later(start, index)), index as f64), 0.1))
        .collect()
}

/// A day's date, whether it is partial, its rain and its lowest and highest temperature.
type Line = (Date, bool, Option<f64>, Option<f64>, Option<f64>);

fn summary(days: &[Day]) -> Vec<Line> {
    days.iter()
        .map(|day| {
            (
                day.date,
                day.partial,
                day.precipitation,
                day.temperature_min,
                day.temperature_max,
            )
        })
        .collect()
}

#[laravel::test(app = create)]
async fn the_day_the_clock_is_put_forward_has_23_hours(app: Application) {
    // From midnight 28 March in Oslo, an hour ahead of UTC, over the change on the 29th.
    let days = days(&app, hourly("2026-03-27T23:00:00Z", 24 + 23 + 24), &oslo()).await;

    assert_eq!(
        summary(&days),
        [
            (date(2026, 3, 28), false, Some(2.4), Some(0.0), Some(23.0)),
            (date(2026, 3, 29), false, Some(2.3), Some(24.0), Some(46.0)),
            (date(2026, 3, 30), false, Some(2.4), Some(47.0), Some(70.0)),
        ],
    );
}

#[laravel::test(app = create)]
async fn the_day_the_clock_is_put_back_has_25_hours(app: Application) {
    // From midnight 24 October in Oslo, two hours ahead of UTC, over the change on the 25th.
    let days = days(&app, hourly("2026-10-23T22:00:00Z", 24 + 25 + 24), &oslo()).await;

    assert_eq!(
        summary(&days),
        [
            (date(2026, 10, 24), false, Some(2.4), Some(0.0), Some(23.0)),
            (date(2026, 10, 25), false, Some(2.5), Some(24.0), Some(48.0)),
            (date(2026, 10, 26), false, Some(2.4), Some(49.0), Some(72.0)),
        ],
    );
}

#[laravel::test(app = create)]
async fn a_day_not_covered_from_midnight_to_midnight_is_partial(app: Application) {
    // From 15:00 in Oslo until 12:00 two days later.
    let days = days(&app, hourly("2026-03-10T14:00:00Z", 9 + 24 + 12), &oslo()).await;
    let partial: Vec<bool> = days.iter().map(|day| day.partial).collect();

    assert_eq!(partial, [true, false, true]);
}

#[laravel::test(app = create)]
async fn a_six_hour_step_over_midnight_belongs_to_the_day_it_starts_in(app: Application) {
    // 19:00, 01:00 and 07:00 in Oslo.
    let steps = vec![
        extremes(six(temperature(step(at("2026-03-10T18:00:00Z")), 0.0), 3.0), -5.0, 1.0),
        extremes(six(temperature(step(at("2026-03-11T00:00:00Z")), 2.0), 1.0), 1.0, 4.0),
        step(at("2026-03-11T06:00:00Z")),
    ];

    let days = days(&app, steps, &oslo()).await;

    assert_eq!(
        summary(&days),
        [
            (date(2026, 3, 10), true, Some(3.0), Some(-5.0), Some(1.0)),
            (date(2026, 3, 11), true, Some(1.0), Some(1.0), Some(4.0)),
        ],
    );
}

#[laravel::test(app = create)]
async fn six_hour_extremes_count_only_where_the_steps_are_far_apart(app: Application) {
    let steps = vec![
        // The six hours of an hourly step reach into the steps after it, which speak for them.
        extremes(
            hour(temperature(step(at("2026-03-10T00:00:00Z")), 1.0), 0.0),
            -99.0,
            99.0,
        ),
        extremes(hour(temperature(step(at("2026-03-10T01:00:00Z")), 2.0), 0.0), -3.0, 8.0),
        temperature(step(at("2026-03-10T07:00:00Z")), 4.0),
    ];

    let days = days(&app, steps, &TimeZone::UTC).await;

    // The last hourly step stands for the time up to the next one, so its six hours count.
    assert_eq!(
        (days[0].temperature_min, days[0].temperature_max),
        (Some(-3.0), Some(8.0))
    );
}

#[laravel::test(app = create)]
async fn hours_are_used_while_there_are_hours_and_then_six_hours(app: Application) {
    // Every hourly step also has six hours, which overlap and must not be added.
    let mut steps: Vec<Value> = hourly("2026-03-10T00:00:00Z", 6)
        .into_iter()
        .map(|step| six(step, 9.0))
        .collect();
    steps.push(six(step(at("2026-03-10T06:00:00Z")), 1.0));
    steps.push(six(step(at("2026-03-10T12:00:00Z")), 2.0));

    assert_eq!(rain(&app, steps).await, Some(3.6));
}

#[laravel::test(app = create)]
async fn the_rest_of_the_last_hours_six_hours_is_counted(app: Application) {
    // Hours up to 06:00, then nothing until 12:00: 07:00 to 12:00 is only in the six hours from
    // 06:00, of which the first is counted already.
    let mut steps = hourly("2026-03-10T00:00:00Z", 6);
    steps.push(six(hour(step(at("2026-03-10T06:00:00Z")), 0.5), 2.0));
    steps.push(six(step(at("2026-03-10T12:00:00Z")), 1.0));

    // 0.6 up to 06:00, 0.5 in the hour, 1.5 in the rest of the six, 1.0 after noon.
    assert_eq!(rain(&app, steps).await, Some(3.6));
}

#[laravel::test(app = create)]
async fn hours_and_six_hours_that_overlap_at_the_change_are_not_counted_twice(app: Application) {
    // Hours up to 07:00 and six hours from 12:00: the six from 06:00 hold the hours in between,
    // with 06:00 and 07:00, which are taken out.
    let mut steps: Vec<Value> = hourly("2026-03-10T00:00:00Z", 8)
        .into_iter()
        .map(|step| six(step, 9.0))
        .collect();
    steps[6] = six(hour(step(at("2026-03-10T06:00:00Z")), 0.1), 2.0);
    steps.push(six(step(at("2026-03-10T12:00:00Z")), 1.0));

    // 0.8 in the eight hours, 1.8 up to noon, 1.0 after.
    assert_eq!(rain(&app, steps).await, Some(3.6));
}

#[laravel::test(app = create)]
async fn the_rest_is_never_less_than_nothing(app: Application) {
    let mut steps = hourly("2026-03-10T00:00:00Z", 6);
    steps.push(six(hour(step(at("2026-03-10T06:00:00Z")), 0.5), 0.4));
    steps.push(six(step(at("2026-03-10T12:00:00Z")), 1.0));

    assert_eq!(rain(&app, steps).await, Some(2.1));
}

#[laravel::test(app = create)]
async fn a_missing_hour_is_taken_from_the_six_hours_around_it(app: Application) {
    let mut steps = hourly("2026-03-10T00:00:00Z", 14);
    steps[4] = six(hour(step(at("2026-03-10T04:00:00Z")), 0.1), 1.1);
    steps[9] = step(at("2026-03-10T09:00:00Z"));

    // Thirteen hours of 0.1, and 1.1 less the five counted from 04:00 for the one missing.
    assert_eq!(rain(&app, steps).await, Some(1.9));
}

#[laravel::test(app = create)]
async fn a_missing_hour_among_hourly_steps_does_not_displace_the_hours_after_it(app: Application) {
    // Hourly from noon to the next noon, each with six hours too, and no amount for 22:00.
    let mut steps: Vec<Value> = hourly("2026-03-10T12:00:00Z", 24)
        .into_iter()
        .map(|step| six(step, 9.0))
        .collect();
    // The six hours from 17:00 end with the missing hour: 1.1, of which 0.5 is counted.
    steps[5] = six(steps[5].clone(), 1.1);
    steps[10] = six(step(at("2026-03-10T22:00:00Z")), 9.0);

    let days = days(&app, steps, &TimeZone::UTC).await;
    let rain: Vec<Option<f64>> = days.iter().map(|day| day.precipitation).collect();

    // Eleven hours of 0.1 and 0.6 for the missing one, then twelve hours of 0.1.
    assert_eq!(rain, [Some(1.7), Some(1.2)]);
}

#[laravel::test(app = create)]
async fn an_hour_without_an_amount_leaves_it_to_the_six_hours_where_no_hour_follows(app: Application) {
    let mut one = six(step(at("2026-03-10T00:00:00Z")), 2.0);
    one["data"]["next_1_hours"] = json!({ "details": {} });

    assert_eq!(rain(&app, vec![one]).await, Some(2.0));
}

#[laravel::test(app = create)]
async fn an_overlap_that_cannot_be_split_is_left_out(app: Application) {
    let steps = vec![
        six(step(at("2026-03-10T00:00:00Z")), 6.0),
        // Half of these six hours are counted, and nothing says which part of the 9 mm that is.
        six(step(at("2026-03-10T03:00:00Z")), 9.0),
        six(step(at("2026-03-10T09:00:00Z")), 1.0),
    ];

    assert_eq!(rain(&app, steps).await, Some(7.0));
}

#[laravel::test(app = create)]
async fn hours_nothing_tells_of_add_nothing(app: Application) {
    let steps = vec![
        hour(step(at("2026-03-10T00:00:00Z")), 0.2),
        six(step(at("2026-03-10T12:00:00Z")), 1.0),
    ];

    assert_eq!(rain(&app, steps).await, Some(1.2));
}

#[laravel::test(app = create)]
async fn without_any_values_a_day_has_none_and_not_zero(app: Application) {
    let days = days(&app, vec![step(at("2026-03-10T12:00:00Z"))], &oslo()).await;

    assert_eq!(
        days,
        [Day {
            date: date(2026, 3, 10),
            partial: true,
            temperature_min: None,
            temperature_max: None,
            precipitation: None,
            precipitation_probability_max: None,
            wind_speed_max: None,
            wind_gust_max: None,
            symbol: None,
        }],
    );
}

#[laravel::test(app = create)]
async fn the_wind_is_the_strongest_of_the_day(app: Application) {
    let steps = [(0, 3.0), (1, 11.5), (2, 4.0)].map(|(index, speed)| {
        let mut one = step(later("2026-03-10T10:00:00Z", index));
        one["data"]["instant"]["details"] = json!({ "wind_speed": speed, "wind_speed_of_gust": 30.0 });
        one
    });

    let days = days(&app, steps.to_vec(), &oslo()).await;

    assert_eq!(days[0].wind_speed_max, Some(11.5));
}

fn gust(mut step: Value, speed: f64) -> Value {
    step["data"]["instant"]["details"]["wind_speed_of_gust"] = speed.into();
    step
}

/// Give a step's hour or six hours a chance of rain.
fn chance(mut step: Value, period: &str, percent: f64) -> Value {
    step["data"][period]["details"]["probability_of_precipitation"] = percent.into();
    step
}

#[laravel::test(app = create)]
async fn the_gust_is_the_strongest_of_the_day_and_none_where_met_gives_none(app: Application) {
    let steps = vec![
        gust(step(at("2026-03-10T10:00:00Z")), 9.0),
        gust(step(at("2026-03-10T11:00:00Z")), 14.5),
        // The day the gusts end: the steps after them have none.
        step(at("2026-03-10T12:00:00Z")),
        step(at("2026-03-10T18:00:00Z")),
        step(at("2026-03-11T00:00:00Z")),
        step(at("2026-03-11T06:00:00Z")),
        // A calm MET does give is a value.
        gust(step(at("2026-03-12T00:00:00Z")), 0.0),
    ];

    let days = days(&app, steps, &TimeZone::UTC).await;
    let gusts: Vec<Option<f64>> = days.iter().map(|day| day.wind_gust_max).collect();

    assert_eq!(gusts, [Some(14.5), None, Some(0.0)]);
}

#[laravel::test(app = create)]
async fn the_chance_of_rain_is_the_highest_of_the_day_from_hours_and_then_six_hours(app: Application) {
    let hourly = |time: &str, hour_chance: f64, six_chance: f64| {
        let one = six(hour(step(at(time)), 0.0), 0.0);
        chance(chance(one, "next_1_hours", hour_chance), "next_6_hours", six_chance)
    };
    let coarse = |time: &str, percent: f64| chance(six(step(at(time)), 0.0), "next_6_hours", percent);
    let steps = vec![
        // The six hours of the hourly steps are higher, and are not asked, also not those of the
        // last one, which has an hour of its own.
        hourly("2026-03-10T00:00:00Z", 10.0, 99.0),
        hourly("2026-03-10T01:00:00Z", 35.0, 99.0),
        hourly("2026-03-10T02:00:00Z", 20.0, 99.0),
        coarse("2026-03-10T08:00:00Z", 30.0),
        // A day of six-hour steps only.
        coarse("2026-03-11T00:00:00Z", 40.0),
        coarse("2026-03-11T06:00:00Z", 70.0),
        coarse("2026-03-11T12:00:00Z", 0.0),
        // A day MET gives no chance for.
        six(step(at("2026-03-12T00:00:00Z")), 1.0),
    ];

    let days = days(&app, steps, &TimeZone::UTC).await;
    let chances: Vec<Option<f64>> = days.iter().map(|day| day.precipitation_probability_max).collect();

    assert_eq!(chances, [Some(35.0), Some(70.0), None]);
}

#[laravel::test(app = create)]
async fn an_hour_without_a_chance_takes_the_six_hours_only_where_no_hourly_step_follows(app: Application) {
    let without = |time: &str, percent: f64| chance(six(hour(step(at(time)), 0.0), 0.0), "next_6_hours", percent);
    let steps = vec![
        // An hourly step follows: it speaks for the time, and the 80 is not used.
        without("2026-03-10T00:00:00Z", 80.0),
        chance(hour(step(at("2026-03-10T01:00:00Z")), 0.0), "next_1_hours", 5.0),
        // The next step is hours away.
        without("2026-03-10T02:00:00Z", 60.0),
        step(at("2026-03-10T08:00:00Z")),
    ];

    let days = days(&app, steps, &TimeZone::UTC).await;

    assert_eq!(days[0].precipitation_probability_max, Some(60.0));
}

/// Six hours from `time`, shown as `code`.
fn looking(time: &str, code: &str) -> Value {
    symbol(six(step(at(time)), 0.0), "next_6_hours", code)
}

#[laravel::test(app = create)]
async fn the_symbol_is_that_of_the_six_hours_around_the_middle_of_the_day(app: Application) {
    // In Oslo, an hour ahead of UTC.
    let cases = [
        // Hourly steps: the six hours from 09:00 are centred on noon.
        (
            vec![
                looking("2026-03-10T07:00:00Z", "fog"),
                looking("2026-03-10T08:00:00Z", "rain"),
                looking("2026-03-10T09:00:00Z", "snow"),
            ],
            Symbol::Rain,
        ),
        // Six hours apart, from 01:00, 07:00, 13:00 and 19:00.
        (
            vec![
                looking("2026-03-10T00:00:00Z", "fog"),
                looking("2026-03-10T06:00:00Z", "fair_day"),
                looking("2026-03-10T12:00:00Z", "rain"),
                looking("2026-03-10T18:00:00Z", "snow"),
            ],
            Symbol::Fair(Light::Day),
        ),
        // Without six hours, the hour nearest noon.
        (
            vec![
                symbol(hour(step(at("2026-03-10T08:00:00Z")), 0.0), "next_1_hours", "cloudy"),
                symbol(hour(step(at("2026-03-10T11:00:00Z")), 0.0), "next_1_hours", "sleet"),
            ],
            Symbol::Sleet,
        ),
    ];

    for (case, (steps, expected)) in cases.into_iter().enumerate() {
        app.scope(async || {
            laravel::cache::flush().await.expect("an empty cache");
            let days = days(&app, steps, &oslo()).await;

            assert_eq!(days[0].symbol, Some(expected), "case {case}");
        })
        .await;
    }
}
