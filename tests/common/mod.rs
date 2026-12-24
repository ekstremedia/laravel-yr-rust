//! A small application with the package installed, and fakes of what MET sends. No test may reach
//! MET: each fakes the client with stray requests refused, and behind the fake every connection
//! goes to a dead local proxy, so that a test that forgets to fake fails instead.

// Each test file is a crate of its own and uses a part of this.
#![allow(dead_code)]

use std::io::Write;
use std::sync::{Arc, Mutex};

use flate2::Compression;
use flate2::write::GzEncoder;
use laravel::foundation::ApplicationBuilder;
use laravel::http::client::{self, Client, FakeResponse, HttpFake, reqwest};
use laravel::testing::prelude::*;
use laravel::time::{SignedDuration, Timestamp};
use laravel_yr::{Answer, Error, Forecast, MetClient, Place, YrServiceProvider};
use serde_json::{Value, json};

/// A synthetic identification: `.invalid` is a name that cannot exist.
pub const USER_AGENT: &str = "laravel-yr-tests/1.0 (tests@laravel-yr.invalid)";

/// A pattern for every request to MET.
pub const MET: &str = "api.met.no/*";

/// The application's time in tests that move it.
pub const NOON: &str = "2026-03-10T12:00:00Z";

/// The application, with every connection sent to `proxy`.
pub fn configure_through(proxy: String) -> ApplicationBuilder {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([("YR_ENABLED", "true"), ("YR_USER_AGENT", USER_AGENT)])
        .with_providers(|providers| {
            providers.add(YrServiceProvider);
        })
        .with_services(move |app| {
            let proxy = proxy.clone();
            app.instance(
                Client::new()
                    // Longer than any request of the package may take, so that its own limit shows.
                    .timeout(SignedDuration::from_secs(60))
                    .connect_timeout(SignedDuration::from_secs(60))
                    .configure_transport(move |transport| {
                        transport.proxy(reqwest::Proxy::all(&proxy).expect("a proxy address"))
                    }),
            );
        })
}

pub fn configure() -> ApplicationBuilder {
    // Port 9 is the discard service, which nothing here runs.
    configure_through("http://127.0.0.1:9".to_owned())
}

pub fn create() -> Application {
    configure().create()
}

/// Fake the client. Keep the handle: dropping it ends the fake.
pub fn fake() -> HttpFake {
    client::fake().prevent_stray_requests()
}

/// Stop the application's clock at [`NOON`].
pub fn stop_the_clock(app: &Application) {
    app.travel_to(NOON.parse::<Timestamp>().expect("a timestamp"));
}

/// A time some minutes after [`NOON`], as HTTP writes it.
pub fn http_date(minutes: i64) -> String {
    let time = NOON.parse::<Timestamp>().expect("a timestamp") + SignedDuration::from_mins(minutes);

    time.strftime("%a, %d %b %Y %H:%M:%S GMT").to_string()
}

pub async fn forecast_at(app: &Application, latitude: f64, longitude: f64) -> Result<Answer, Error> {
    let met = app.resolve::<MetClient>().await;

    met.forecast(Place::new(latitude, longitude, None)?).await
}

/// The forecast for Oslo.
pub async fn forecast(app: &Application) -> Result<Answer, Error> {
    forecast_at(app, 59.9139, 10.7522).await
}

/// A forecast in MET's format with these time steps.
pub fn document(steps: Vec<Value>) -> String {
    json!({
        "type": "Feature",
        "properties": { "meta": { "updated_at": "2026-03-10T11:17:13Z" }, "timeseries": steps },
    })
    .to_string()
}

/// A time step with no values yet.
pub fn step(time: Timestamp) -> Value {
    json!({ "time": time, "data": { "instant": { "details": {} } } })
}

/// The smallest forecast, which says which answer it is in its temperature.
pub fn body(serial: u32) -> String {
    let mut first = step(NOON.parse().expect("a timestamp"));
    first["data"]["instant"]["details"]["air_temperature"] = serial.into();

    document(vec![first])
}

/// Which [`body`] an answer came from.
pub fn serial(answer: &Answer) -> u32 {
    answer.forecast.steps[0].temperature.expect("a serial") as u32
}

/// A `200` whose body says which answer it is.
pub fn sent(serial: u32) -> FakeResponse {
    client::response().body(body(serial))
}

/// The forecast the package makes of a body from MET.
pub async fn read(app: &Application, body: impl Into<String>) -> Forecast {
    let _http = fake().with(MET, client::response().body(body.into()));

    forecast(app).await.expect("a forecast").forecast
}

pub fn gzip(body: &[u8]) -> Vec<u8> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(body).expect("writing to memory");

    encoder.finish().expect("writing to memory")
}

/// What was logged while the guard lived, on this thread.
#[derive(Clone, Default)]
pub struct Logs(Arc<Mutex<Vec<u8>>>);

impl Logs {
    pub fn capture() -> (Self, tracing::subscriber::DefaultGuard) {
        let logs = Self::default();
        let writer = logs.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_max_level(tracing::Level::WARN)
            .with_writer(move || writer.clone())
            .finish();

        (logs, tracing::subscriber::set_default(subscriber))
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().expect("the log")).into_owned()
    }
}

impl Write for Logs {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().expect("the log").extend_from_slice(bytes);

        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
