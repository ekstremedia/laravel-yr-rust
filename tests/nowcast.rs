//! The nowcast: what is asked, what is read, and how long it holds. The clock is stopped and moved
//! by hand.

mod common;

use common::{
    MET, NOON, USER_AGENT, configure, create, document, fake, forecast, forecast_at, gzip, http_date, sent,
    stop_the_clock,
};
use laravel::cache;
use laravel::http::client::{self, FakeResponse};
use laravel::testing::prelude::*;
use laravel::time::{SignedDuration, Timestamp, ToSpan};
use laravel_yr::{Error, MetClient, Nowcast, NowcastAnswer, NowcastStep, Place, Radar, Symbol};
use serde_json::{Value, json};

// The shapes are MET's, the numbers made up.
const COVERED: &str = include_str!("fixtures/nowcast.json");
const NO_COVERAGE: &str = include_str!("fixtures/nowcast_no_coverage.json");

fn at(time: &str) -> Timestamp {
    time.parse().expect("a timestamp")
}

fn timestamp(minutes_after_noon: i64) -> Timestamp {
    at(NOON) + SignedDuration::from_mins(minutes_after_noon)
}

async fn nowcast_at(app: &Application, latitude: f64, longitude: f64) -> Result<NowcastAnswer, Error> {
    let met = app.resolve::<MetClient>().await;

    met.nowcast(Place::new(latitude, longitude, None)?).await
}

/// The nowcast for Oslo.
async fn nowcast(app: &Application) -> Result<NowcastAnswer, Error> {
    nowcast_at(app, 59.9139, 10.7522).await
}

/// The nowcast the package makes of a body from MET.
async fn read(app: &Application, body: impl Into<String>) -> Result<Nowcast, Error> {
    let _http = fake().with(MET, client::response().body(body.into()));

    Ok(nowcast(app).await?.nowcast)
}

/// The covered fixture, saying something else about the radar.
fn with_radar(state: &str) -> String {
    let mut document: Value = serde_json::from_str(COVERED).expect("JSON");
    document["properties"]["meta"]["radar_coverage"] = state.into();

    document.to_string()
}

fn covered() -> FakeResponse {
    client::response().body(COVERED)
}

/// How MET refuses a place outside the Nordics.
fn outside() -> FakeResponse {
    client::response()
        .status(422)
        .header("x-errorclass", "Outsidegeographicarea")
        .header("expires", &http_date(0))
        .body("422 Unprocessable Entity")
}

#[laravel::test(app = create)]
async fn the_nowcast_is_asked_for_at_its_own_address_and_kept_apart_from_the_forecast(app: Application) {
    let http = fake().with(MET, client::sequence().push(sent(1)).push(covered()));

    forecast(&app).await.expect("a forecast");
    nowcast(&app).await.expect("a nowcast");
    forecast(&app).await.expect("the forecast's copy");
    nowcast(&app).await.expect("the nowcast's copy");

    http.assert_sent_count(2);
    let request = &http.sent()[1];
    assert_eq!(
        request.url(),
        "https://api.met.no/weatherapi/nowcast/2.0/complete?lat=59.9139&lon=10.7522",
    );
    assert_eq!(request.header("user-agent"), Some(USER_AGENT));
    assert_eq!(request.header("accept-encoding"), Some("gzip"));
    assert_eq!(request.header("if-modified-since"), None);
}

#[laravel::test(app = create)]
async fn with_coverage_the_rates_and_the_next_hours_symbol_are_read(app: Application) {
    let nowcast = read(&app, COVERED).await.expect("a nowcast");

    let step = |time, precipitation_rate| NowcastStep {
        time: at(time),
        precipitation_rate,
    };
    assert_eq!(nowcast.updated_at, Some(at("2026-03-10T11:57:12Z")));
    assert_eq!(nowcast.symbol, Some(Symbol::LightRain));
    // The step at 12:15 has no rate, and is left out rather than called dry.
    assert_eq!(
        nowcast.radar,
        Radar::Covered(vec![
            step("2026-03-10T12:00:00Z", 0.0),
            step("2026-03-10T12:05:00Z", 0.3),
            step("2026-03-10T12:10:00Z", 1.7),
            step("2026-03-10T12:20:00Z", 10.6),
        ]),
    );
}

#[laravel::test(app = create)]
async fn without_coverage_there_are_no_steps_but_still_a_symbol(app: Application) {
    let nowcast = read(&app, NO_COVERAGE).await.expect("a nowcast");

    assert_eq!(nowcast.radar, Radar::NoCoverage);
    assert_eq!(nowcast.symbol, Some(Symbol::Sleet));
    assert_eq!(nowcast.updated_at, Some(at("2026-03-10T11:58:40Z")));
}

#[laravel::test(app = create)]
async fn a_radar_that_is_down_or_in_a_state_nobody_knows_says_nothing_about_rain(app: Application) {
    // Also with rates in the body: without the radar they are not to be believed.
    for state in ["temporarily unavailable", "partly", "OK", ""] {
        let nowcast = read(&app, with_radar(state)).await.expect("a nowcast");

        assert_eq!(nowcast.radar, Radar::Unavailable, "{state:?}");
        cache::flush().await.expect("the cache");
        app.travel(1.second());
    }
}

#[laravel::test(app = create)]
async fn coverage_without_a_single_rate_is_not_dry(app: Application) {
    let empty = NO_COVERAGE.replace("no coverage", "ok");

    let nowcast = read(&app, empty).await.expect("a nowcast");

    assert_eq!(nowcast.radar, Radar::Unavailable);
}

#[laravel::test(app = create)]
async fn the_steps_are_put_in_order_and_the_symbol_is_the_first_ones(app: Application) {
    let mut document: Value = serde_json::from_str(COVERED).expect("JSON");
    let steps = document["properties"]["timeseries"].as_array_mut().expect("steps");
    steps.reverse();

    let nowcast = read(&app, document.to_string()).await.expect("a nowcast");

    let Radar::Covered(steps) = nowcast.radar else {
        panic!("coverage: {:?}", nowcast.radar);
    };
    assert!(steps.is_sorted_by_key(|step| step.time), "{steps:?}");
    assert_eq!(nowcast.symbol, Some(Symbol::LightRain));
}

#[laravel::test(app = create)]
async fn json_that_is_not_a_nowcast_is_unreadable(app: Application) {
    stop_the_clock(&app);
    let step = |time: Timestamp| json!({ "time": time, "data": { "instant": { "details": {} } } });
    let with_steps = |steps: Vec<Value>| {
        json!({ "properties": {
            "meta": { "updated_at": "2026-03-10T11:57:00Z", "radar_coverage": "ok" },
            "timeseries": steps,
        } })
        .to_string()
    };
    let cases = [
        "<html>busy</html>".to_owned(),
        "{}".to_owned(),
        // A forecast says nothing about the radar.
        document(vec![step(at(NOON))]),
        with_steps(vec![]),
        with_steps((0..101).map(timestamp).map(step).collect()),
        with_steps(vec![step(at(NOON)), step(timestamp(24 * 60 + 1))]),
        with_steps(vec![step(at("1999-12-31T23:55:00Z"))]),
    ];

    for (case, body) in cases.into_iter().enumerate() {
        let answer = read(&app, body).await;

        assert!(matches!(answer, Err(Error::Unreadable(_))), "case {case}: {answer:?}");
        // Past the hold on the place.
        app.travel(1.minute());
    }
}

#[laravel::test(app = create)]
async fn the_copy_gives_back_what_was_read(app: Application) {
    let states = [COVERED.to_owned(), NO_COVERAGE.to_owned(), with_radar("partly")];

    for (case, body) in states.into_iter().enumerate() {
        let http = fake().with(MET, client::response().body(body));
        let latitude = 60.0 + case as f64;

        let sent = nowcast_at(&app, latitude, 10.0).await.expect("a nowcast");
        let kept = nowcast_at(&app, latitude, 10.0).await.expect("the copy");

        assert_eq!(kept.nowcast, sent.nowcast, "case {case}");
        http.assert_sent_count(1);
    }
}

#[laravel::test(app = create)]
async fn a_nowcast_is_not_asked_for_again_before_it_expires(app: Application) {
    stop_the_clock(&app);
    let since = "Tue, 10 Mar 2026 11:57:12 GMT";
    let http = fake().with(
        MET,
        client::sequence()
            .push(
                covered()
                    .header("expires", &http_date(3))
                    .header("last-modified", since),
            )
            .push(covered()),
    );

    let first = nowcast(&app).await.expect("a nowcast");
    app.travel(SignedDuration::from_secs(179).unsigned_abs());
    let cached = nowcast(&app).await.expect("the copy");

    http.assert_sent_count(1);
    assert_eq!(first.fetched_at, timestamp(0));
    assert_eq!(first.expires, timestamp(3));
    assert!(!cached.stale);

    app.travel(1.second());
    nowcast(&app).await.expect("a new nowcast");

    http.assert_sent_count(2);
    assert_eq!(http.sent()[1].header("if-modified-since"), Some(since));
}

#[laravel::test(app = create)]
async fn no_nowcast_is_asked_for_twice_within_a_minute(app: Application) {
    stop_the_clock(&app);
    let cases = [
        // MET's own cache hands out answers that have just expired.
        covered().header("expires", &http_date(0)),
        covered().header("expires", &http_date(-60)),
        covered(),
        covered().header("expires", "soon"),
    ];
    let count = cases.len();
    let http = fake().with(
        MET,
        cases
            .into_iter()
            .fold(client::sequence(), |all, one| all.push(one))
            .when_empty(covered()),
    );

    for latitude in 0..count {
        nowcast_at(&app, latitude as f64, 0.0).await.expect("a nowcast");
    }
    app.travel(59.seconds());
    for latitude in 0..count {
        let answer = nowcast_at(&app, latitude as f64, 0.0).await.expect("the copy");

        assert_eq!(answer.expires, timestamp(1), "case {latitude}");
    }
    http.assert_sent_count(count);

    app.travel(1.second());
    nowcast_at(&app, 0.0, 0.0).await.expect("a new nowcast");
    http.assert_sent_count(count + 1);
}

#[laravel::test(app = create)]
async fn a_304_renews_the_nowcast(app: Application) {
    stop_the_clock(&app);
    let since = "Tue, 10 Mar 2026 11:57:12 GMT";
    let http = fake().with(
        MET,
        client::sequence()
            .push(
                client::response()
                    .header("content-encoding", "gzip")
                    .header("expires", &http_date(3))
                    .header("last-modified", since)
                    .body(gzip(COVERED.as_bytes())),
            )
            .push(client::response().status(304).header("expires", &http_date(9))),
    );

    let first = nowcast(&app).await.expect("a nowcast");
    app.travel(4.minutes());
    let renewed = nowcast(&app).await.expect("the same nowcast");

    http.assert_sent_count(2);
    assert_eq!(http.sent()[1].header("if-modified-since"), Some(since));
    assert_eq!(renewed.nowcast, first.nowcast);
    assert_eq!(renewed.fetched_at, timestamp(4));
    assert_eq!(renewed.expires, timestamp(9));
    assert!(!renewed.stale);
}

#[laravel::test(app = create)]
async fn a_nowcast_is_used_for_less_than_ten_minutes_past_its_expiry(app: Application) {
    stop_the_clock(&app);
    let http = fake().with(
        MET,
        client::sequence()
            .push(covered())
            .when_empty(client::failed_connection()),
    );
    nowcast(&app).await.expect("a nowcast");

    // It expired after a minute.
    app.travel(SignedDuration::from_secs(11 * 60 - 1).unsigned_abs());
    let old = nowcast(&app).await.expect("the old nowcast");

    assert!(old.stale);
    assert_eq!(old.expires, timestamp(1));
    http.assert_sent_count(2);

    // Ten minutes past expiry, and then eleven: during the hold and after it.
    app.travel(1.second());
    assert!(matches!(nowcast(&app).await, Err(Error::NotNow)));
    app.travel(1.minute());
    assert!(matches!(nowcast(&app).await, Err(Error::Request(_))));
}

#[laravel::test(app = create)]
async fn outside_the_area_is_no_coverage_and_is_not_asked_again_for_an_hour(app: Application) {
    stop_the_clock(&app);
    let http = fake().with(MET, client::sequence().push(outside()).when_empty(outside()));
    let svalbard = async || nowcast_at(&app, 78.2232, 15.6267).await;

    let answer = svalbard().await.expect("an answer");

    assert_eq!(answer.nowcast.radar, Radar::NoCoverage);
    assert_eq!(answer.nowcast.updated_at, None);
    assert_eq!(answer.nowcast.symbol, None);
    assert_eq!(answer.expires, timestamp(60));
    assert!(!answer.stale);

    app.travel(59.minutes());
    assert_eq!(svalbard().await.expect("the copy").nowcast, answer.nowcast);
    http.assert_sent_count(1);

    app.travel(1.minute());
    svalbard().await.expect("asked again");
    http.assert_sent_count(2);
    assert_eq!(http.sent()[1].header("if-modified-since"), None);
}

#[laravel::test(app = create)]
async fn outside_the_area_is_not_a_refusal(app: Application) {
    let http = fake().with(MET, client::sequence().push(outside()).when_empty(covered()));

    nowcast_at(&app, 78.2232, 15.6267).await.expect("an answer");
    // No pause: the next place is asked for at once.
    nowcast(&app).await.expect("a nowcast");

    http.assert_sent_count(2);
}

#[laravel::test(app = create)]
async fn a_422_for_a_forecast_is_still_a_refusal(app: Application) {
    let _http = fake().with(MET, 422);

    assert!(matches!(forecast(&app).await, Err(Error::Refused(status)) if status == 422));
}

#[laravel::test]
async fn a_pause_asked_of_one_product_stops_the_other() {
    for (status, nowcast_first) in [(403, true), (403, false), (429, true), (429, false)] {
        let app = create();
        app.scope(async || {
            stop_the_clock(&app);
            let refused = client::response().status(status);
            let http = fake().with(MET, client::sequence().push(refused).when_empty(covered()));
            let case = format!("{status}, nowcast first: {nowcast_first}");

            if nowcast_first {
                assert!(matches!(nowcast(&app).await, Err(Error::Refused(_))), "{case}");
                assert!(matches!(forecast(&app).await, Err(Error::NotNow)), "{case}");
            } else {
                assert!(matches!(forecast(&app).await, Err(Error::Refused(_))), "{case}");
                assert!(matches!(nowcast(&app).await, Err(Error::NotNow)), "{case}");
            }
            http.assert_sent_count(1);
        })
        .await;
    }
}

#[laravel::test(app = create)]
async fn a_failed_nowcast_holds_neither_the_forecast_nor_another_place(app: Application) {
    stop_the_clock(&app);
    let http = fake().with(MET, client::sequence().push(500).push(sent(1)).when_empty(covered()));

    assert!(matches!(nowcast(&app).await, Err(Error::Refused(status)) if status == 500));
    assert!(matches!(nowcast(&app).await, Err(Error::NotNow)));
    forecast(&app).await.expect("the forecast for the same place");
    nowcast_at(&app, 60.0, 10.0).await.expect("a nowcast for another");

    http.assert_sent_count(3);
}

#[laravel::test(app = create)]
async fn both_products_share_one_limit_on_requests(app: Application) {
    stop_the_clock(&app);
    let http = fake().with(MET, sent(1));
    for place in 0..5 {
        forecast_at(&app, f64::from(place), 0.0).await.expect("a forecast");
    }

    assert!(matches!(nowcast(&app).await, Err(Error::NotNow)));
    http.assert_sent_count(5);
}

#[laravel::test]
async fn switched_off_no_nowcast_is_asked_for() {
    let app = configure().with_envs([("YR_ENABLED", "false")]).create();

    app.scope(async || {
        let http = fake();

        assert!(matches!(nowcast(&app).await, Err(Error::Disabled)));
        http.assert_nothing_sent();
    })
    .await;
}
