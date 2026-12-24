//! What is read from MET's answer, and what is kept of it.

mod common;

use common::{configure, create, document, fake, forecast, forecast_at, read, step};
use laravel::cache;
use laravel::testing::prelude::*;
use laravel::time::tz::TimeZone;
use laravel::time::{SignedDuration, Timestamp, ToSpan};
use laravel_yr::{Error, Forecast, Light, Period, Step, Symbol};
use serde_json::{Value, json};

const COMPLETE: &str = include_str!("fixtures/complete.json");
const SPARSE: &str = include_str!("fixtures/sparse.json");

fn at(time: &str) -> Timestamp {
    time.parse().expect("a timestamp")
}

#[laravel::test(app = create)]
async fn every_value_of_a_step_is_read(app: Application) {
    let forecast = read(&app, COMPLETE).await;

    assert_eq!(forecast.updated_at, at("2026-03-10T11:17:13Z"));
    assert_eq!(forecast.steps.len(), 3);
    let hour = Period {
        hours: 1,
        precipitation: Some(0.3),
        precipitation_probability: Some(61.2),
        temperature_min: None,
        temperature_max: None,
        symbol: Some(Symbol::LightRain),
    };
    let six = Period {
        hours: 6,
        precipitation: Some(1.4),
        precipitation_probability: Some(72.0),
        temperature_min: Some(1.9),
        temperature_max: Some(4.1),
        symbol: Some(Symbol::RainShowers(Light::Day)),
    };
    assert_eq!(
        forecast.steps[0],
        Step {
            time: at("2026-03-10T12:00:00Z"),
            temperature: Some(3.4),
            feels_like: Some(-0.6),
            wind_speed: Some(4.2),
            wind_gust: Some(9.1),
            wind_from: Some(212.5),
            next_hour: Some(hour.clone()),
            next_six_hours: Some(six),
        },
    );
    assert_eq!(forecast.steps[0].period(), Some(&hour));

    // Six hours apart there is no hour, and calm and dry are zeros, not missing.
    let later = &forecast.steps[1];
    assert_eq!(later.next_hour, None);
    assert_eq!(later.period().map(|period| period.hours), Some(6));
    assert_eq!((later.wind_speed, later.wind_from), (Some(0.0), Some(0.0)));
    assert_eq!(later.period().and_then(|period| period.precipitation), Some(0.0));
    assert_eq!((later.feels_like, later.wind_gust), (None, None));
    assert_eq!(forecast.steps[2].period(), None);
}

#[laravel::test(app = create)]
async fn what_met_leaves_out_is_none_and_an_unknown_symbol_is_kept(app: Application) {
    let forecast = read(&app, SPARSE).await;

    // The steps are put in time order.
    let times: Vec<Timestamp> = forecast.steps.iter().map(|step| step.time).collect();
    assert_eq!(
        times,
        [
            at("2026-03-10T12:00:00Z"),
            at("2026-03-10T13:00:00Z"),
            at("2026-03-10T14:00:00Z")
        ],
    );

    let [first, second, last] = &forecast.steps[..] else {
        panic!("three steps");
    };
    assert_eq!(first.temperature, None);
    assert_eq!(
        first.next_hour,
        Some(Period {
            hours: 1,
            precipitation: None,
            precipitation_probability: None,
            temperature_min: None,
            temperature_max: None,
            symbol: Some(Symbol::Unknown("ashcloud_day".to_owned())),
        }),
    );
    assert_eq!(
        first.next_six_hours.as_ref().and_then(|six| six.precipitation),
        Some(2.5)
    );
    assert_eq!(first.next_six_hours.as_ref().and_then(|six| six.symbol.as_ref()), None);
    assert_eq!(second.wind_speed, Some(3.0));
    assert_eq!(second.period().and_then(|period| period.precipitation), None);
    assert_eq!(second.period().and_then(|period| period.symbol.as_ref()), None);
    assert_eq!(
        *last,
        Step {
            time: at("2026-03-10T14:00:00Z"),
            temperature: None,
            feels_like: None,
            wind_speed: None,
            wind_gust: None,
            wind_from: None,
            next_hour: None,
            next_six_hours: None,
        },
    );
}

#[laravel::test(app = create)]
async fn the_cache_holds_the_typed_steps_and_gives_them_back(app: Application) {
    let http = fake().with(common::MET, COMPLETE);

    let sent = forecast(&app).await.expect("a forecast").forecast;
    let kept = forecast(&app).await.expect("the copy").forecast;

    http.assert_sent_count(1);
    assert_eq!(kept, sent);
    let stored: Value = cache::get("yr:forecast:599139:107522:")
        .await
        .expect("the cache")
        .expect("a copy");
    assert_eq!(stored["forecast"]["steps"][0]["next_hour"]["symbol"], "lightrain");
    // Not MET's answer as it came.
    assert!(!stored.to_string().contains("air_pressure_at_sea_level"), "{stored}");
    assert!(!stored.to_string().contains("properties"), "{stored}");
}

#[laravel::test]
async fn a_copy_of_the_whole_answer_from_an_earlier_version_is_not_used() {
    let app = configure().create();
    app.scope(async || {
        let earlier = json!({
            "forecast": serde_json::from_str::<Value>(COMPLETE).expect("JSON"),
            "fetched_at": "2999-01-01T00:00:00Z",
            "expires": "2999-01-01T00:00:00Z",
            "last_modified": "Tue, 10 Mar 2026 11:47:13 GMT",
        });
        cache::put(
            "yr:forecast:599139:107522:",
            &earlier,
            laravel::time::SignedDuration::from_hours(1),
        )
        .await
        .expect("the cache");
        let http = fake().with(common::MET, COMPLETE);

        forecast(&app).await.expect("a forecast");

        http.assert_sent_count(1);
        assert_eq!(http.sent()[0].header("if-modified-since"), None);
    })
    .await;
}

/// Steps `apart` hours from one another, from `start`.
fn every(start: &str, apart: i64, count: i64) -> Vec<Value> {
    (0..count)
        .map(|index| step(at(start) + SignedDuration::from_hours(index * apart)))
        .collect()
}

#[laravel::test(app = create)]
async fn a_body_with_impossibly_many_or_far_reaching_steps_is_refused(app: Application) {
    let cases = [
        // More steps than any forecast has.
        every("2026-03-10T12:00:00Z", 1, 501),
        // Over 30 days from the first to the last.
        every("2026-03-10T12:00:00Z", 30 * 24 + 1, 2),
        // Years that cannot be, at the ends of which the sums of the days would not work.
        every("9999-12-30T20:00:00Z", 1, 1),
        every("1999-12-31T12:00:00Z", 1, 1),
        every("2100-01-01T12:00:00Z", 1, 1),
    ];

    for (case, steps) in cases.into_iter().enumerate() {
        let _http = fake().with(common::MET, document(steps));

        let answer = forecast_at(&app, case as f64, 0.0).await;

        assert!(matches!(answer, Err(Error::Unreadable(_))), "case {case}: {answer:?}");
        app.travel(1.second());
    }
}

#[laravel::test(app = create)]
async fn a_forecast_as_large_as_the_limits_is_read_and_summed(app: Application) {
    let cases = [
        every("2026-03-10T12:00:00Z", 1, 500),
        every("2026-03-10T12:00:00Z", 30 * 24, 2),
    ];

    for (case, steps) in cases.into_iter().enumerate() {
        let count = steps.len();
        let _http = fake().with(common::MET, document(steps));

        let answer = forecast_at(&app, case as f64, 0.0).await.expect("a forecast");

        assert_eq!(answer.forecast.steps.len(), count);
        assert!(!answer.forecast.days(&TimeZone::UTC).is_empty());
        app.travel(1.second());
    }
}

#[laravel::test(app = create)]
async fn what_is_not_named_is_skipped(app: Application) {
    let mut one = step(at("2026-03-10T12:00:00Z"));
    one["data"]["instant"]["details"] = json!({ "air_temperature": 1.5, "something_new": "yes" });
    one["data"]["next_24_hours"] = json!({ "summary": {} });

    let forecast: Forecast = read(&app, document(vec![one])).await;

    assert_eq!(forecast.steps[0].temperature, Some(1.5));
}
