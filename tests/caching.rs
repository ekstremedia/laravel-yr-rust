//! What is sent to MET, and when. The clock is stopped and moved by hand.

mod common;

use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use common::{
    Logs, MET, USER_AGENT, body, configure, configure_through, create, fake, forecast, forecast_at, gzip, http_date,
    sent, serial, stop_the_clock,
};
use laravel::cache::{MemoryStore, Store};
use laravel::config::cache::StoreConfig;
use laravel::http::client::{self, HttpFake};
use laravel::testing::prelude::*;
use laravel::time::{SignedDuration, Timestamp, ToSpan};
use laravel_yr::{Answer, Error, MetClient, Place};

fn header(http: &HttpFake, request: usize, name: &str) -> Option<String> {
    http.sent()[request].header(name).map(str::to_owned)
}

fn timestamp(minutes_after_noon: i64) -> Timestamp {
    common::NOON.parse::<Timestamp>().expect("a timestamp") + SignedDuration::from_mins(minutes_after_noon)
}

#[laravel::test(app = create)]
async fn places_are_rounded_before_they_are_cached_and_sent(app: Application) {
    let http = fake().with(MET, sent(1));
    let met = app.resolve::<MetClient>().await;

    let place = Place::new(59.913_868_8, 10.752_245_4, Some(22.6)).expect("Oslo");
    let neighbour = Place::new(59.913_91, 10.752_19, Some(23.4)).expect("a few metres away");
    met.forecast(place).await.expect("a forecast");
    met.forecast(neighbour).await.expect("the same forecast");

    http.assert_sent_count(1);
    let url = http.sent()[0].url().to_owned();
    assert_eq!(
        url,
        "https://api.met.no/weatherapi/locationforecast/2.0/complete?lat=59.9139&lon=10.7522&altitude=23",
    );
    assert_eq!(header(&http, 0, "user-agent").as_deref(), Some(USER_AGENT));
    assert_eq!(header(&http, 0, "accept-encoding").as_deref(), Some("gzip"));
    assert_eq!(header(&http, 0, "if-modified-since"), None);
}

#[laravel::test(app = create)]
async fn the_altitude_is_part_of_the_place_and_may_be_unknown(app: Application) {
    let http = fake().with(MET, sent(1));
    let met = app.resolve::<MetClient>().await;

    for altitude in [None, Some(0.0), Some(700.0)] {
        met.forecast(Place::new(-0.000_01, 10.0, altitude).expect("a place"))
            .await
            .expect("a forecast");
    }

    http.assert_sent_count(3);
    assert!(!http.sent()[0].url().contains("altitude"));
    // No minus sign on a zero, which would be a second name for the same place.
    assert!(http.sent()[0].url().contains("lat=0.0000&"), "{}", http.sent()[0].url());
}

#[laravel::test(app = create)]
async fn what_is_not_on_earth_is_refused() {
    let http = fake();

    for (latitude, longitude, altitude) in [
        (90.1, 0.0, None),
        (0.0, -180.1, None),
        (f64::NAN, 0.0, None),
        (0.0, f64::INFINITY, None),
        (0.0, 0.0, Some(f64::NAN)),
        (0.0, 0.0, Some(100_000.0)),
    ] {
        assert!(matches!(
            Place::new(latitude, longitude, altitude),
            Err(Error::InvalidPlace)
        ));
    }
    http.assert_nothing_sent();
}

#[laravel::test(app = create)]
async fn a_forecast_is_not_asked_for_again_before_it_expires(app: Application) {
    stop_the_clock(&app);
    let since = "Tue, 10 Mar 2026 11:47:13 GMT";
    let http = fake().with(
        MET,
        client::sequence()
            .push(
                sent(1)
                    .header("expires", &http_date(120))
                    .header("last-modified", since),
            )
            .push(sent(2)),
    );

    let first = forecast(&app).await.expect("a forecast");
    app.travel(119.minutes());
    let cached = forecast(&app).await.expect("the copy");

    http.assert_sent_count(1);
    assert_eq!(first.fetched_at, timestamp(0));
    assert_eq!(first.expires, timestamp(120));
    assert_eq!(serial(&cached), 1);
    assert!(!cached.stale);

    app.travel(1.minute());
    let new = forecast(&app).await.expect("a new forecast");

    assert_eq!(serial(&new), 2);
    assert_eq!(header(&http, 1, "if-modified-since").as_deref(), Some(since));
}

#[laravel::test(app = create)]
async fn no_place_is_asked_for_twice_within_30_minutes(app: Application) {
    stop_the_clock(&app);
    let cases = [
        // An `Expires` that is near, past, missing or unreadable.
        sent(1).header("expires", &http_date(1)),
        sent(1).header("expires", &http_date(-60)),
        sent(1),
        sent(1).header("expires", "soon"),
    ];
    let count = cases.len();
    let http = fake().with(
        MET,
        cases
            .into_iter()
            .fold(client::sequence(), |all, one| all.push(one))
            .when_empty(sent(2)),
    );

    for latitude in 0..count {
        forecast_at(&app, latitude as f64, 0.0).await.expect("a forecast");
    }
    app.travel(29.minutes());
    for latitude in 0..count {
        let answer = forecast_at(&app, latitude as f64, 0.0).await.expect("the copy");

        assert_eq!(answer.expires, timestamp(30), "case {latitude}");
    }
    http.assert_sent_count(count);

    app.travel(1.minute());
    forecast_at(&app, 0.0, 0.0).await.expect("a new forecast");
    http.assert_sent_count(count + 1);
}

#[laravel::test(app = create)]
async fn outside_the_nordics_the_three_hours_of_expires_hold(app: Application) {
    stop_the_clock(&app);
    // MET says when, and for Nairobi that is three hours.
    let http = fake().with(MET, sent(1).header("expires", &http_date(180)));

    forecast_at(&app, -1.2921, 36.8219).await.expect("a forecast");
    app.travel(179.minutes());
    forecast_at(&app, -1.2921, 36.8219).await.expect("the copy");

    http.assert_sent_count(1);
}

#[laravel::test(app = create)]
async fn a_304_renews_the_copy(app: Application) {
    stop_the_clock(&app);
    let since = "Tue, 10 Mar 2026 11:47:13 GMT";
    let later = "Tue, 10 Mar 2026 12:40:00 GMT";
    let unchanged = || client::response().status(304);
    let http = fake().with(
        MET,
        client::sequence()
            .push(sent(1).header("expires", &http_date(30)).header("last-modified", since))
            .push(unchanged().header("expires", &http_date(90)))
            .push(unchanged().header("last-modified", later))
            .push(unchanged()),
    );

    forecast(&app).await.expect("a forecast");
    app.travel(31.minutes());
    let renewed = forecast(&app).await.expect("the same forecast");

    assert_eq!(serial(&renewed), 1);
    assert_eq!(renewed.fetched_at, timestamp(31));
    assert_eq!(renewed.expires, timestamp(90));
    assert!(!renewed.stale);

    app.travel(58.minutes());
    forecast(&app).await.expect("the renewed copy");
    http.assert_sent_count(2);

    // A 304 without a Last-Modified keeps the one we had, and one with it replaces it.
    app.travel(2.minutes());
    forecast(&app).await.expect("renewed again");
    assert_eq!(header(&http, 2, "if-modified-since").as_deref(), Some(since));
    app.travel(31.minutes());
    forecast(&app).await.expect("renewed once more");
    assert_eq!(header(&http, 3, "if-modified-since").as_deref(), Some(later));
}

#[laravel::test(app = create)]
async fn the_copy_is_kept_for_a_day(app: Application) {
    stop_the_clock(&app);
    let since = "Tue, 10 Mar 2026 11:47:13 GMT";
    let http = fake().with(MET, sent(1).header("last-modified", since));

    forecast(&app).await.expect("a forecast");
    app.travel(23.hours());
    forecast(&app).await.expect("a forecast");
    assert_eq!(header(&http, 1, "if-modified-since").as_deref(), Some(since));

    app.travel(24.hours());
    forecast(&app).await.expect("a forecast");
    assert_eq!(header(&http, 2, "if-modified-since"), None);
}

#[laravel::test(app = create)]
async fn a_304_to_a_request_that_asked_for_none_is_no_answer(app: Application) {
    let http = fake().with(MET, 304);

    assert!(matches!(forecast(&app).await, Err(Error::Refused(status)) if status == 304));
    assert!(matches!(forecast(&app).await, Err(Error::NotNow)));
    http.assert_sent_count(1);
}

#[laravel::test(app = create)]
async fn a_gzipped_answer_is_unpacked(app: Application) {
    let _http = fake().with(
        MET,
        client::response()
            .header("content-encoding", "gzip")
            .body(gzip(body(7).as_bytes())),
    );

    assert_eq!(serial(&forecast(&app).await.expect("a forecast")), 7);
}

#[laravel::test(app = create)]
async fn what_cannot_be_read_is_not_kept(app: Application) {
    // A good forecast, packed small and far too large unpacked: only its size is wrong.
    let huge = body(1) + &" ".repeat(5 * 1024 * 1024);
    let gzipped = |body: Vec<u8>| client::response().header("content-encoding", "gzip").body(body);
    let cases = [
        client::response().body("<html>busy</html>"),
        client::response().body(""),
        client::response().body(huge.clone()),
        gzipped(gzip(huge.as_bytes())),
        gzipped(body(1).into_bytes()),
        gzipped(gzip(body(1).as_bytes())[..12].to_vec()),
    ];
    let count = cases.len();

    for (case, response) in cases.into_iter().enumerate() {
        let http = fake().with(MET, response);
        let answer = forecast_at(&app, case as f64, 0.0).await;

        assert!(matches!(answer, Err(Error::Unreadable(_))), "case {case}: {answer:?}");
        http.assert_sent_count(1);
        // The application's own rate lets five through at once.
        app.travel(1.second());
    }

    app.travel(2.minutes());
    // The same padding within the limit is read.
    let large = body(1) + &" ".repeat(3 * 1024 * 1024);
    let http = fake().with(MET, gzipped(gzip(large.as_bytes())));
    for case in 0..count {
        let answer = forecast_at(&app, case as f64, 0.0).await.expect("nothing bad was kept");

        assert_eq!(serial(&answer), 1, "case {case}");
        http.assert_sent_count(case + 1);
        app.travel(1.second());
    }
}

#[laravel::test(app = create)]
async fn json_that_is_not_a_forecast_is_unreadable_and_not_kept(app: Application) {
    stop_the_clock(&app);
    let cases = [
        "{}",
        "[]",
        "null",
        r#"{"serial":1}"#,
        r#"{"properties":{"meta":{"updated_at":"2026-03-10T11:17:13Z"}}}"#,
        r#"{"properties":{"meta":{"updated_at":"2026-03-10T11:17:13Z"},"timeseries":[]}}"#,
        r#"{"properties":{"meta":{},"timeseries":[{"time":"2026-03-10T12:00:00Z","data":{"instant":{"details":{}}}}]}}"#,
        r#"{"properties":{"meta":{"updated_at":"2026-03-10T11:17:13Z"},"timeseries":[{"time":"2026-03-10T12:00:00Z"}]}}"#,
    ];

    for (case, not_a_forecast) in cases.into_iter().enumerate() {
        let latitude = case as f64;
        let http = fake().with(
            MET,
            client::sequence()
                .push(
                    client::response()
                        .body(not_a_forecast)
                        .header("expires", &http_date(120))
                        .header("last-modified", "Tue, 10 Mar 2026 11:47:13 GMT"),
                )
                .push(sent(1)),
        );
        let answer = forecast_at(&app, latitude, 0.0).await;

        assert!(matches!(answer, Err(Error::Unreadable(_))), "case {case}: {answer:?}");
        // After the hold it is asked for afresh: there is no copy, so nothing to revalidate.
        app.travel(1.minute());
        let answer = forecast_at(&app, latitude, 0.0).await.expect("a forecast");
        assert_eq!(serial(&answer), 1, "case {case}");
        assert_eq!(header(&http, 1, "if-modified-since"), None, "case {case}");
    }
}

#[laravel::test(app = create)]
async fn while_met_is_down_the_last_answer_is_used_for_six_hours_after_it_expired(app: Application) {
    stop_the_clock(&app);
    let http = fake().with(
        MET,
        client::sequence().push(sent(1)).when_empty(client::failed_connection()),
    );
    forecast(&app).await.expect("a forecast");

    // It expired after 30 minutes.
    app.travel(SignedDuration::from_mins(30 + 359).unsigned_abs());
    let old = forecast(&app).await.expect("the old forecast");

    assert!(old.stale);
    assert_eq!(serial(&old), 1);
    assert_eq!(old.fetched_at, timestamp(0));
    assert_eq!(old.expires, timestamp(30));
    http.assert_sent_count(2);

    app.travel(2.minutes());
    assert!(matches!(forecast(&app).await, Err(Error::Request(_))));
}

#[laravel::test(app = create)]
async fn every_kind_of_failure_answers_with_the_old_copy(app: Application) {
    stop_the_clock(&app);
    let failures = [
        client::sequence().push(client::failed_connection()),
        client::sequence().push(500),
        client::sequence().push(503),
        client::sequence().push(404),
        client::sequence().push("not JSON"),
        client::sequence().push("{}"),
        client::sequence().push(429),
        client::sequence().push(403),
    ];

    for (case, failure) in failures.into_iter().enumerate() {
        let latitude = case as f64;
        let good = fake().with(MET, sent(1));
        forecast_at(&app, latitude, 0.0).await.expect("a forecast");
        drop(good);

        app.travel(31.minutes());
        let bad = fake().with(MET, failure);
        let old = forecast_at(&app, latitude, 0.0).await.expect("the old forecast");

        assert!(old.stale, "case {case}");
        assert_eq!(serial(&old), 1, "case {case}");
        bad.assert_sent_count(1);
        // Past the pause and the hold before the next case.
        app.travel(6.minutes());
    }
}

#[laravel::test(app = create)]
async fn a_failed_place_is_left_alone_for_a_minute(app: Application) {
    stop_the_clock(&app);
    let http = fake().with(MET, client::sequence().push(500).when_empty(sent(1)));

    assert!(matches!(forecast(&app).await, Err(Error::Refused(status)) if status == 500));
    assert!(matches!(forecast(&app).await, Err(Error::NotNow)));
    http.assert_sent_count(1);

    // Other places are not held.
    forecast_at(&app, 60.0, 10.0).await.expect("a forecast");

    app.travel(1.minute());
    forecast(&app).await.expect("a forecast");
    http.assert_sent_count(3);
}

#[laravel::test]
async fn a_429_stops_all_requests_for_as_long_as_it_says() {
    for (retry_after, seconds) in [
        (Some("600".to_owned()), 600),
        (Some(http_date(20)), 1200),
        (Some("shortly".to_owned()), 300),
        (None, 300),
        // Never less than a minute, however little or long ago it says.
        (Some("30".to_owned()), 60),
        (Some("0".to_owned()), 60),
        (Some("-5".to_owned()), 60),
        (Some(http_date(-10)), 60),
    ] {
        let app = create();
        app.scope(async || {
            stop_the_clock(&app);
            let limited = client::response().status(429);
            let limited = match &retry_after {
                Some(value) => limited.header("retry-after", value),
                None => limited,
            };
            let http = fake().with(MET, client::sequence().push(limited).when_empty(sent(1)));

            assert!(matches!(forecast(&app).await, Err(Error::Refused(status)) if status == 429));
            app.travel(SignedDuration::from_secs(seconds - 1).unsigned_abs());
            assert!(matches!(forecast(&app).await, Err(Error::NotNow)), "{retry_after:?}");
            assert!(matches!(forecast_at(&app, 60.0, 10.0).await, Err(Error::NotNow)));
            http.assert_sent_count(1);

            app.travel(1.second());
            forecast(&app).await.expect("a forecast after the pause");
            forecast_at(&app, 60.0, 10.0).await.expect("a forecast after the pause");
        })
        .await;
    }
}

#[laravel::test(app = create)]
async fn a_403_is_logged_as_an_error_and_not_repeated_at_once(app: Application) {
    stop_the_clock(&app);
    let (logs, _guard) = Logs::capture();
    let http = fake().with(MET, 403);

    assert!(matches!(forecast(&app).await, Err(Error::Refused(status)) if status == 403));
    app.travel(4.minutes());
    assert!(matches!(forecast(&app).await, Err(Error::NotNow)));
    assert!(matches!(forecast_at(&app, 60.0, 10.0).await, Err(Error::NotNow)));
    http.assert_sent_count(1);

    let logged = logs.text();
    assert!(logged.contains("ERROR") && logged.contains("403"), "{logged}");
}

#[laravel::test(app = create)]
async fn a_203_is_logged_as_a_warning_and_used(app: Application) {
    let (logs, _guard) = Logs::capture();
    let _http = fake().with(MET, sent(1).status(203));

    assert_eq!(serial(&forecast(&app).await.expect("a forecast")), 1);

    let logged = logs.text();
    assert!(logged.contains("WARN") && logged.contains("deprecated"), "{logged}");
}

#[laravel::test(app = create)]
async fn all_requests_together_stay_under_ten_a_second(app: Application) {
    stop_the_clock(&app);
    let http = fake().with(MET, sent(1));
    let mut place = 0;
    // How many had been sent before the first caller, and after each 10 ms.
    let mut sent_by = vec![0];

    // Three seconds of callers, each for a place of its own, ten every 10 ms.
    for _ in 0..300 {
        for _ in 0..10 {
            place += 1;
            let answer = forecast_at(&app, f64::from(place) / 1000.0, 0.0).await;
            assert!(matches!(answer, Ok(_) | Err(Error::NotNow)));
        }
        sent_by.push(http.sent().len());
        app.travel(Duration::from_millis(10));
    }

    assert_eq!(sent_by[1], 5);
    // Every second there was, the first with its burst among them.
    let busiest = sent_by.windows(101).map(|second| second[100] - second[0]).max();
    assert!(busiest.is_some_and(|count| count < 10), "{busiest:?}");
    assert!(sent_by[300] >= 15, "the limit lets requests through again");
}

/// What the tests switch on a [`Yielding`] store.
#[derive(Default)]
struct Switches {
    /// Every lock is held by someone else.
    busy: AtomicBool,
    /// Only the lock on the pause is, as when its holder was killed.
    pause_busy: AtomicBool,
    /// Writes wait until this is off again.
    stalled: AtomicBool,
    /// Writes panic.
    broken: AtomicBool,
}

/// A memory store that gives way to other tasks on each read, as a database does, so that two
/// callers really are in flight at once.
#[derive(Default)]
struct Yielding {
    memory: Arc<MemoryStore>,
    switches: Arc<Switches>,
}

impl Store for Yielding {
    async fn get(&self, key: &str) -> laravel::Result<Option<String>> {
        tokio::task::yield_now().await;
        self.memory.get(key).await
    }

    async fn put(&self, key: &str, value: String, ttl: Duration) -> laravel::Result<()> {
        assert!(!self.switches.broken.load(Ordering::Relaxed), "the store broke");
        while self.switches.stalled.load(Ordering::Relaxed) {
            tokio::task::yield_now().await;
        }
        self.memory.put(key, value, ttl).await
    }

    async fn add(&self, key: &str, value: String, ttl: Duration) -> laravel::Result<bool> {
        self.memory.add(key, value, ttl).await
    }

    async fn increment(&self, key: &str, by: i64) -> laravel::Result<Option<i64>> {
        self.memory.increment(key, by).await
    }

    async fn forget(&self, key: &str) -> laravel::Result<bool> {
        self.memory.forget(key).await
    }

    async fn flush(&self) -> laravel::Result<()> {
        self.memory.flush().await
    }

    async fn compare_and_swap(
        &self,
        key: &str,
        current: Option<&str>,
        new: String,
        ttl: Duration,
    ) -> laravel::Result<bool> {
        self.memory.compare_and_swap(key, current, new, ttl).await
    }

    async fn acquire_lock(&self, name: &str, owner: &str, ttl: Duration) -> laravel::Result<bool> {
        let pause = name.ends_with("yr:paused:lock");
        if self.switches.busy.load(Ordering::Relaxed) || (pause && self.switches.pause_busy.load(Ordering::Relaxed)) {
            return Ok(false);
        }
        self.memory.acquire_lock(name, owner, ttl).await
    }

    async fn release_lock(&self, name: &str, owner: &str) -> laravel::Result<bool> {
        self.memory.release_lock(name, owner).await
    }
}

/// An application whose cache is a [`Yielding`] store over `memory`, which other applications may
/// share.
fn sharing(memory: Arc<MemoryStore>, switches: Arc<Switches>) -> Application {
    configure()
        .with_config(|config, _| {
            config.cache.add_store("yielding", StoreConfig::custom("yielding"));
            config.cache.default = "yielding".to_owned();
        })
        .with_services(move |app| {
            let memory = Arc::clone(&memory);
            let switches = Arc::clone(&switches);
            app.cache().extend("yielding", move |_app, _definition| {
                let memory = Arc::clone(&memory);
                let switches = Arc::clone(&switches);
                async move { Ok(Yielding { memory, switches }) }
            });
        })
        .create()
}

fn yielding() -> Application {
    sharing(Arc::default(), Arc::default())
}

/// Let every task that can go on do so.
async fn settle() {
    for _ in 0..100 {
        tokio::task::yield_now().await;
    }
}

/// A call for a forecast that has got as far as it can: polled until the tasks are still.
async fn under_way<F: Future<Output = Result<Answer, Error>>>(call: F) -> Pin<Box<F>> {
    let mut call = Box::pin(call);
    for _ in 0..100 {
        tokio::select! {
            biased;
            answer = &mut call => panic!("answered already: {answer:?}"),
            () = tokio::task::yield_now() => {}
        }
    }

    call
}

#[laravel::test]
async fn an_answer_is_kept_also_when_its_caller_has_stopped_waiting() {
    let switches = Arc::new(Switches::default());
    let app = sharing(Arc::default(), Arc::clone(&switches));

    app.scope(async || {
        stop_the_clock(&app);
        let http = fake().with(MET, client::sequence().push(sent(1)).when_empty(sent(2)));
        switches.stalled.store(true, Ordering::Relaxed);
        let caller = under_way(forecast(&app)).await;
        http.assert_sent_count(1);

        // The client disconnects before the answer is stored.
        drop(caller);
        switches.stalled.store(false, Ordering::Relaxed);
        settle().await;

        assert_eq!(serial(&forecast(&app).await.expect("the copy")), 1);
        http.assert_sent_count(1);
    })
    .await;
}

#[laravel::test]
async fn a_pause_holds_also_when_its_caller_has_stopped_waiting() {
    let switches = Arc::new(Switches::default());
    let app = sharing(Arc::default(), Arc::clone(&switches));

    app.scope(async || {
        stop_the_clock(&app);
        let limited = client::response().status(429);
        let http = fake().with(MET, client::sequence().push(limited).when_empty(sent(1)));
        switches.stalled.store(true, Ordering::Relaxed);
        let caller = under_way(forecast(&app)).await;
        http.assert_sent_count(1);

        drop(caller);
        switches.stalled.store(false, Ordering::Relaxed);
        settle().await;

        assert!(matches!(forecast(&app).await, Err(Error::NotNow)));
        assert!(matches!(forecast_at(&app, 60.0, 10.0).await, Err(Error::NotNow)));
        http.assert_sent_count(1);
    })
    .await;
}

#[laravel::test]
async fn a_waiter_takes_the_answer_of_a_caller_who_stopped_waiting() {
    let switches = Arc::new(Switches::default());
    let app = sharing(Arc::default(), Arc::clone(&switches));

    app.scope(async || {
        stop_the_clock(&app);
        let http = fake().with(MET, client::sequence().push(sent(1)).when_empty(sent(2)));
        switches.stalled.store(true, Ordering::Relaxed);
        let caller = under_way(forecast(&app)).await;
        let waiter = under_way(forecast(&app)).await;

        drop(caller);
        switches.stalled.store(false, Ordering::Relaxed);

        assert_eq!(serial(&waiter.await.expect("the other's answer")), 1);
        http.assert_sent_count(1);
    })
    .await;
}

#[laravel::test]
async fn a_waiter_who_stops_waiting_changes_nothing() {
    let switches = Arc::new(Switches::default());
    let app = sharing(Arc::default(), Arc::clone(&switches));

    app.scope(async || {
        stop_the_clock(&app);
        let http = fake().with(MET, client::sequence().push(sent(1)).when_empty(sent(2)));
        switches.stalled.store(true, Ordering::Relaxed);
        let caller = under_way(forecast(&app)).await;
        let waiter = under_way(forecast(&app)).await;

        drop(waiter);
        switches.stalled.store(false, Ordering::Relaxed);

        assert_eq!(serial(&caller.await.expect("a forecast")), 1);
        settle().await;
        assert_eq!(serial(&forecast(&app).await.expect("the copy")), 1);
        http.assert_sent_count(1);
    })
    .await;
}

#[laravel::test]
async fn a_panic_while_fetching_reaches_the_caller_and_frees_the_place() {
    let switches = Arc::new(Switches::default());
    let app = sharing(Arc::default(), Arc::clone(&switches));

    app.scope(async || {
        stop_the_clock(&app);
        // A place still locked would be waited for, and the wait passes at once.
        tokio::time::pause();
        let http = fake().with(MET, sent(1));
        switches.broken.store(true, Ordering::Relaxed);

        let caller = app.clone();
        let failed = laravel::task::spawn(async move { forecast(&caller).await }).await;

        assert!(failed.is_err_and(|error| error.is_panic()));
        switches.broken.store(false, Ordering::Relaxed);
        settle().await;
        forecast(&app).await.expect("a forecast");
        http.assert_sent_count(2);
    })
    .await;
}

#[laravel::test]
async fn a_pause_is_only_ever_lengthened() {
    // Two requests in flight at once, and the pauses they ask for in either order.
    for (first, second) in [("3600", "60"), ("60", "3600")] {
        let switches = Arc::new(Switches::default());
        let app = sharing(Arc::default(), Arc::clone(&switches));
        app.scope(async || {
            stop_the_clock(&app);
            let limited = |seconds: &str| client::response().status(429).header("retry-after", seconds);
            let http = fake().with(
                MET,
                client::sequence()
                    .push(limited(first))
                    .push(limited(second))
                    .when_empty(sent(1)),
            );

            // Both are refused before either has recorded its pause.
            switches.stalled.store(true, Ordering::Relaxed);
            let one = under_way(forecast_at(&app, 0.0, 0.0)).await;
            let other = under_way(forecast_at(&app, 1.0, 0.0)).await;
            http.assert_sent_count(2);
            switches.stalled.store(false, Ordering::Relaxed);

            let (one, other) = tokio::join!(one, other);
            assert!(one.is_err() && other.is_err(), "{one:?} {other:?}");

            app.travel(59.minutes());
            let answer = forecast_at(&app, 2.0, 0.0).await;

            assert!(
                matches!(answer, Err(Error::NotNow)),
                "{first} then {second}: {answer:?}"
            );
            http.assert_sent_count(2);
        })
        .await;
    }
}

#[laravel::test]
async fn a_429_is_recorded_also_when_the_pause_lock_is_never_let_go() {
    let switches = Arc::new(Switches::default());
    let app = sharing(Arc::default(), Arc::clone(&switches));

    app.scope(async || {
        stop_the_clock(&app);
        // The wait for the lock passes at once.
        tokio::time::pause();
        let limited = client::response().status(429).header("retry-after", "600");
        let http = fake().with(MET, client::sequence().push(limited).when_empty(sent(1)));
        switches.pause_busy.store(true, Ordering::Relaxed);

        let answer = forecast(&app).await;
        assert!(matches!(answer, Err(Error::Refused(_))), "{answer:?}");

        app.travel(9.minutes());
        assert!(matches!(forecast_at(&app, 60.0, 10.0).await, Err(Error::NotNow)));
        http.assert_sent_count(1);
    })
    .await;
}

#[laravel::test(app = create)]
async fn a_copy_is_kept_until_after_it_expires_also_days_ahead(app: Application) {
    stop_the_clock(&app);
    let since = "Tue, 10 Mar 2026 11:47:13 GMT";
    let http = fake().with(
        MET,
        client::sequence()
            .push(
                sent(1)
                    .header("expires", &http_date(40 * 60))
                    .header("last-modified", since),
            )
            .when_empty(client::failed_connection()),
    );
    forecast(&app).await.expect("a forecast");

    app.travel(39.hours());
    let answer = forecast(&app).await.expect("the copy");
    assert!(!answer.stale);
    http.assert_sent_count(1);

    // Expired, and MET is down: the copy is there to revalidate and to fall back on.
    app.travel(6.hours());
    let answer = forecast(&app).await.expect("the old forecast");
    assert!(answer.stale);
    assert_eq!(header(&http, 1, "if-modified-since").as_deref(), Some(since));
}

#[laravel::test(app = create)]
async fn an_expires_far_ahead_is_not_believed(app: Application) {
    stop_the_clock(&app);
    let ten_years = http_date(10 * 365 * 24 * 60);
    let http = fake().with(MET, sent(1).header("expires", &ten_years));

    let answer = forecast(&app).await.expect("a forecast");

    assert_eq!(answer.expires, timestamp(2 * 24 * 60));
    app.travel(48.hours());
    forecast(&app).await.expect("a forecast");
    http.assert_sent_count(2);
}

/// Two instances of an application, as two processes are, with one cache store between them.
#[laravel::test]
async fn the_rate_and_the_pause_hold_for_every_process_that_shares_the_store() {
    let memory = Arc::new(MemoryStore::default());
    let one = sharing(Arc::clone(&memory), Arc::default());
    let other = sharing(Arc::clone(&memory), Arc::default());

    one.scope(async || {
        stop_the_clock(&one);
        let _http = fake().with(MET, sent(1));
        for place in 0..5 {
            forecast_at(&one, f64::from(place), 0.0).await.expect("a forecast");
        }
    })
    .await;
    other
        .scope(async || {
            stop_the_clock(&other);
            let limited = client::response().status(429);
            let http = fake().with(MET, client::sequence().push(limited).when_empty(sent(1)));

            // The five at once are used up.
            assert!(matches!(forecast_at(&other, 60.0, 0.0).await, Err(Error::NotNow)));
            http.assert_nothing_sent();

            other.travel(2.seconds());
            assert!(matches!(forecast_at(&other, 60.0, 0.0).await, Err(Error::Refused(_))));
        })
        .await;
    one.scope(async || {
        one.travel(1.minute());
        let http = fake().with(MET, sent(1));

        assert!(matches!(forecast_at(&one, 61.0, 0.0).await, Err(Error::NotNow)));
        http.assert_nothing_sent();
    })
    .await;
}

#[laravel::test]
async fn a_place_someone_else_holds_is_not_asked_for() {
    let switches = Arc::new(Switches::default());
    let app = sharing(Arc::default(), Arc::clone(&switches));

    app.scope(async || {
        stop_the_clock(&app);
        // The wait for the lock passes at once.
        tokio::time::pause();
        let http = fake().with(MET, sent(1));
        forecast(&app).await.expect("a forecast");
        app.travel(31.minutes());
        switches.busy.store(true, Ordering::Relaxed);

        // With an old copy there is an answer now; with none, only the wait.
        assert!(forecast(&app).await.expect("the old forecast").stale);
        let waiting = tokio::time::Instant::now();
        assert!(matches!(forecast_at(&app, 60.0, 10.0).await, Err(Error::NotNow)));
        assert!(waiting.elapsed() > Duration::from_secs(11));
        http.assert_sent_count(1);
    })
    .await;
}

#[laravel::test(app = yielding)]
async fn two_callers_at_once_send_one_request(app: Application) {
    let http = fake().with(MET, sent(1));

    let (first, second) = tokio::join!(forecast(&app), forecast(&app));

    assert_eq!(serial(&first.expect("a forecast")), 1);
    assert_eq!(serial(&second.expect("the other's answer")), 1);
    http.assert_sent_count(1);
}

#[laravel::test(app = yielding)]
async fn with_an_old_copy_the_second_caller_does_not_wait(app: Application) {
    stop_the_clock(&app);
    let http = fake().with(MET, client::sequence().push(sent(1)).push(sent(2)));
    forecast(&app).await.expect("a forecast");
    app.travel(31.minutes());

    let (first, second) = tokio::join!(forecast(&app), forecast(&app));
    let answers = [first.expect("an answer"), second.expect("an answer")];

    let mut got: Vec<(u32, bool)> = answers.iter().map(|answer| (serial(answer), answer.stale)).collect();
    got.sort_unstable();
    assert_eq!(got, [(1, true), (2, false)]);
    http.assert_sent_count(2);
}

#[laravel::test(app = yielding)]
async fn a_failure_is_not_repeated_by_the_caller_who_waited_for_it(app: Application) {
    let http = fake().with(MET, client::failed_connection());

    let (first, second) = tokio::join!(forecast(&app), forecast(&app));

    assert!(first.is_err() && second.is_err(), "{first:?} {second:?}");
    http.assert_sent_count(1);
}

/// The one test with no fake: its connections end at a local listener that never answers.
#[laravel::test]
async fn a_request_that_takes_too_long_is_given_up() {
    let silent = std::net::TcpListener::bind("127.0.0.1:0").expect("a local port");
    let proxy = format!("http://{}", silent.local_addr().expect("its address"));
    let app = configure_through(proxy).create();

    app.scope(async || {
        let started = Instant::now();
        let answer = forecast(&app).await;

        assert!(
            matches!(&answer, Err(Error::Request(client::Error::Connection(error))) if error.is_timeout()),
            "{answer:?}",
        );
        assert!(started.elapsed() < Duration::from_secs(20));
    })
    .await;
}

/// The proxy behind every fake really does stop a request from leaving.
#[laravel::test(app = create)]
async fn without_a_fake_nothing_leaves_the_machine(app: Application) {
    let answer = forecast(&app).await;

    assert!(
        matches!(&answer, Err(Error::Request(client::Error::Connection(error))) if !error.is_timeout()),
        "{answer:?}",
    );
}

#[laravel::test(app = create)]
async fn a_stray_request_is_refused() {
    let _http = fake();

    let answer = client::get("https://elsewhere.invalid/").await;

    assert!(matches!(answer, Err(client::Error::Invalid(_))), "{answer:?}");
}
