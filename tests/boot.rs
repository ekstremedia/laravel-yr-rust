//! The start of an application with the package: who may start, and what a switched-off one does.

mod common;

use common::{MET, USER_AGENT, configure, fake, forecast, sent};
use laravel::foundation::ApplicationBuilder;
use laravel::testing::prelude::*;
use laravel_yr::{Error, MetClient, Place, YrConfig};

/// The message that stopped the start.
async fn refusal(builder: ApplicationBuilder) -> String {
    builder
        .create()
        .boot()
        .await
        .expect_err("booting should fail")
        .to_string()
}

fn identified_as(user_agent: &str) -> ApplicationBuilder {
    configure().with_envs([("YR_USER_AGENT", user_agent)])
}

#[laravel::test]
async fn an_email_a_link_or_a_domain_is_a_contact() {
    for user_agent in [
        USER_AGENT,
        "Weather/1.0 github.com/nobody/weather",
        "Weather/1.0 (+https://weather.invalid/about)",
        "weather.invalid",
        "Weather (ops@weather.invalid; a test)",
    ] {
        identified_as(user_agent)
            .create()
            .boot()
            .await
            .unwrap_or_else(|error| panic!("`{user_agent}` was refused: {error}"));
    }
}

#[laravel::test]
async fn the_start_fails_without_an_identification() {
    for user_agent in ["", "   "] {
        let message = refusal(identified_as(user_agent)).await;

        assert!(message.contains("set YR_USER_AGENT"), "{message}");
    }
}

#[laravel::test]
async fn the_start_fails_with_a_placeholder() {
    for user_agent in [
        "LaravelYr/1.0 (contact@example.com)",
        "YourApp/1.0 (your.email@example.com)",
        "MyApp/1.0 (Contact@Example.com)",
    ] {
        let message = refusal(identified_as(user_agent)).await;

        assert!(message.contains("example address"), "{user_agent}: {message}");
    }
}

#[laravel::test]
async fn the_start_fails_with_an_address_at_a_domain_kept_for_examples() {
    for user_agent in [
        "Weather/1.0 (me@example.com)",
        "Weather/1.0 (post@Example.ORG)",
        "Weather/1.0 https://www.example.net/about",
        "Weather/1.0 (ops@mail.example.org)",
        "Weather/1.0 example.com.",
        "Weather/1.0 http://example.com:8080/",
        "Weather/1.0 [me@example.com] weather.invalid",
        // A real contact beside it does not make the example true.
        "Weather/1.0 (ops@weather.invalid, info@example.net)",
    ] {
        let message = refusal(identified_as(user_agent)).await;

        assert!(message.contains("example address"), "{user_agent}: {message}");
    }
}

#[laravel::test]
async fn a_domain_that_only_looks_like_an_example_is_a_contact() {
    for user_agent in [
        "Weather/1.0 (ops@notexample.com)",
        "Weather/1.0 (ops@example.com.invalid)",
        "Weather/1.0 examples.org",
    ] {
        identified_as(user_agent)
            .create()
            .boot()
            .await
            .unwrap_or_else(|error| panic!("`{user_agent}` was refused: {error}"));
    }
}

#[laravel::test]
async fn the_start_fails_without_a_contact() {
    for user_agent in [
        "Weather",
        "Weather/1.0",
        "Weather/1.0 (a test)",
        "Weather @nobody",
        "v2.5.1",
    ] {
        let message = refusal(identified_as(user_agent)).await;

        assert!(message.contains("needs a contact"), "{user_agent}: {message}");
    }
}

#[laravel::test]
async fn the_start_fails_with_what_cannot_be_a_header() {
    for user_agent in [
        "Vær/1.0 (tests@laravel-yr.invalid)",
        "Weather\n(tests@laravel-yr.invalid)",
    ] {
        let message = refusal(identified_as(user_agent)).await;

        assert!(message.contains("printable ASCII"), "{user_agent:?}: {message}");
    }
}

#[laravel::test]
async fn switched_off_it_starts_without_one_and_sends_nothing() {
    let app = configure()
        .with_envs([("YR_ENABLED", "false"), ("YR_USER_AGENT", "")])
        .create();
    app.boot()
        .await
        .expect("a switched-off package needs no identification");

    app.scope(async || {
        let http = fake().with(MET, sent(1));

        assert!(matches!(forecast(&app).await, Err(Error::Disabled)));
        assert!(!app.resolve::<MetClient>().await.enabled());
        http.assert_nothing_sent();
    })
    .await;
}

/// An application that is off unless the environment says on.
fn off_by_default(env: &str) -> ApplicationBuilder {
    configure()
        .with_envs([("YR_ENABLED", env), ("YR_USER_AGENT", "")])
        .with_config(|config, env| {
            config.section_mut::<YrConfig>().enabled = env.get("YR_ENABLED").unwrap_or(false);
        })
}

#[laravel::test]
async fn an_application_can_turn_the_default_round() {
    off_by_default("")
        .create()
        .boot()
        .await
        .expect("off by the application's default");

    let message = refusal(off_by_default("true")).await;
    assert!(message.contains("set YR_USER_AGENT"), "{message}");
}

#[laravel::test]
async fn it_is_on_when_the_environment_says_nothing() {
    let message = refusal(configure().with_envs([("YR_ENABLED", ""), ("YR_USER_AGENT", "")])).await;

    assert!(message.contains("set YR_USER_AGENT"), "{message}");
}

/// A route as an application would write it.
async fn weather(met: Inject<MetClient>) -> laravel::Result<String> {
    let answer = met.forecast(Place::new(59.9139, 10.7522, Some(23.0))?).await?;

    Ok(serde_json::to_string(&answer.forecast)?)
}

fn with_a_route(builder: ApplicationBuilder) -> Application {
    builder
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/weather", weather);
            });
        })
        .create()
}

#[laravel::test]
async fn a_route_of_the_application_answers_with_the_forecast_or_the_errors_status() {
    let app = with_a_route(configure());
    app.scope(async || {
        let _http = fake().with(MET, sent(1));
        app.get("/weather").await.assert_ok().assert_see("updated_at");
    })
    .await;

    let app = with_a_route(configure());
    app.scope(async || {
        let _http = fake().with(MET, 500);
        app.get("/weather").await.assert_status(503);
    })
    .await;

    let app = with_a_route(configure().with_envs([("YR_ENABLED", "false")]));
    app.scope(async || {
        let _http = fake();
        app.get("/weather").await.assert_not_found();
    })
    .await;
}
