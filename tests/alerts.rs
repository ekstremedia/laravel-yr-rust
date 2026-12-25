//! The warnings: what is asked, what is read, and that nothing unread ever passes for "no
//! warnings". The clock is stopped and moved by hand.

mod common;

use common::{Logs, MET, NOON, USER_AGENT, configure, create, fake, forecast, gzip, http_date, sent, stop_the_clock};
use laravel::http::client::{self, FakeResponse, HttpFake};
use laravel::testing::prelude::*;
use laravel::time::{SignedDuration, Timestamp, ToSpan};
use laravel_yr::{
    Alert, Alerts, AlertsAnswer, Certainty, Domain, Error, Event, Language, Level, MessageType, MetClient, Severity,
    Status,
};
use serde_json::{Value, json};

// MET's own answers of 25 December 2026, cut down to six warnings: ice over land, gale at sea as one
// area and as several, severe icing, a downgraded snow warning, and MET's example of forest fire
// danger.
const NORWEGIAN: &str = include_str!("fixtures/alerts_no.json");
const ENGLISH: &str = include_str!("fixtures/alerts_en.json");

const ICE: usize = 0;
const GALE: usize = 1;
const SEVERAL_AREAS: usize = 2;
const ICING: usize = 3;
const DOWNGRADED: usize = 4;
const FOREST_FIRE: usize = 5;

fn at(time: &str) -> Timestamp {
    time.parse().expect("a timestamp")
}

fn timestamp(minutes_after_noon: i64) -> Timestamp {
    at(NOON) + SignedDuration::from_mins(minutes_after_noon)
}

async fn alerts_in(app: &Application, language: Language) -> Result<AlertsAnswer, Error> {
    let met = app.resolve::<MetClient>().await;

    met.alerts(language).await
}

async fn alerts(app: &Application) -> Result<AlertsAnswer, Error> {
    alerts_in(app, Language::Norwegian).await
}

/// The warnings the package makes of a body from MET.
async fn read(app: &Application, body: impl Into<String>) -> Result<Alerts, Error> {
    let _http = fake().with(MET, client::response().body(body.into()));

    Ok(alerts(app).await?.alerts)
}

fn norwegian() -> FakeResponse {
    client::response().body(NORWEGIAN)
}

/// A list in MET's format.
fn collection(features: Vec<Value>) -> String {
    json!({ "type": "FeatureCollection", "lang": "no", "lastChange": "2026-03-10T11:00:00+00:00", "features": features })
        .to_string()
}

/// One of the fixture's warnings.
fn feature(which: usize) -> Value {
    let mut document: Value = serde_json::from_str(NORWEGIAN).expect("JSON");

    document["features"][which].take()
}

/// The warning the package makes of the ice warning once `change` has had it.
async fn changed(app: &Application, change: impl FnOnce(&mut Value)) -> Alert {
    let mut warning = feature(ICE);
    change(&mut warning);
    let alerts = read(app, collection(vec![warning])).await.expect("a list");

    alerts.list.into_iter().next().expect("the warning is still listed")
}

fn ids(alerts: &Alerts) -> Vec<&str> {
    alerts.list.iter().map(|alert| alert.id.as_str()).collect()
}

fn url(http: &HttpFake, request: usize) -> String {
    http.sent()[request].url().to_owned()
}

#[laravel::test(app = create)]
async fn each_language_is_one_request_for_the_whole_country_and_kept_apart(app: Application) {
    let http = fake().with(
        MET,
        client::sequence()
            .push(norwegian())
            .push(client::response().body(ENGLISH)),
    );

    let norwegian = alerts(&app).await.expect("the warnings");
    let english = alerts_in(&app, Language::English).await.expect("in English");
    alerts(&app).await.expect("the copy");
    alerts_in(&app, Language::English).await.expect("the copy");

    http.assert_sent_count(2);
    assert_eq!(
        url(&http, 0),
        "https://api.met.no/weatherapi/metalerts/2.0/current.json?lang=no"
    );
    assert_eq!(
        url(&http, 1),
        "https://api.met.no/weatherapi/metalerts/2.0/current.json?lang=en"
    );
    assert_eq!(http.sent()[0].header("user-agent"), Some(USER_AGENT));
    assert_eq!(http.sent()[0].header("accept-encoding"), Some("gzip"));
    assert_eq!(norwegian.alerts.list[ICE].name.as_deref(), Some("Is"));
    assert_eq!(english.alerts.list[ICE].name.as_deref(), Some("Ice"));
}

#[laravel::test(app = create)]
async fn a_warning_is_read_with_its_times_area_and_texts(app: Application) {
    let alerts = read(&app, NORWEGIAN).await.expect("the warnings");
    let ice = &alerts.list[ICE];

    assert_eq!(alerts.updated_at, Some(at("2026-12-25T00:46:59Z")));
    assert_eq!(ice.id, "2.49.0.1.578.0.20261224104629.033");
    assert_eq!(ice.message, MessageType::Alert);
    assert_eq!(ice.status, Status::Actual);
    assert_eq!(ice.event, Event::Ice);
    assert_eq!(ice.level, Level::Yellow);
    assert_eq!(ice.level.number(), Some(2));
    assert_eq!(ice.severity, Severity::Moderate);
    assert_eq!(ice.certainty, Certainty::Likely);
    assert_eq!(ice.domain, Domain::Land);
    assert_eq!(ice.onset, Some(at("2026-12-25T06:00:00Z")));
    assert_eq!(ice.expires, Some(at("2026-12-25T14:00:00Z")));
    assert_eq!(ice.ending, Some(at("2026-12-25T14:00:00Z")));
    assert_eq!(ice.area.as_deref(), Some("Deler av indre Helgeland"));
    assert_eq!(ice.counties, ["18"]);
    assert_eq!(ice.municipalities[..3], ["1816", "1824", "1825"]);
    assert_eq!((ice.altitude, ice.ceiling), (Some(0.0), Some(2743.0)));
    assert!(
        ice.title
            .as_deref()
            .is_some_and(|title| title.starts_with("Is, gult nivå"))
    );
    assert!(
        ice.description
            .as_deref()
            .is_some_and(|text| text.starts_with("Det er lokal fare for is"))
    );
    assert!(
        ice.instruction
            .as_deref()
            .is_some_and(|text| text.ends_with("trafikk.")),
        "trimmed"
    );
    assert!(ice.consequences.is_some());
    assert_eq!(ice.response.as_deref(), Some("Følg med"));
    assert_eq!(ice.seriousness.as_deref(), Some("Utfordrende situasjon"));
    assert_eq!(ice.trigger_level.as_deref(), Some("0,5mm/3h"));
    assert_eq!(ice.incident, None);
    assert!(ice.web.as_deref().is_some_and(|web| web.ends_with("/is")));
    assert_eq!(ice.contact.as_deref(), Some("https://www.met.no/kontakt-oss"));
    assert!(ice.map.as_deref().is_some_and(|map| map.ends_with(".png")));
    let shape = ice.shape.as_deref().expect("a shape");
    assert_eq!(shape.len(), 1);
    assert_eq!(shape[0][0].first(), shape[0][0].last(), "a closed ring");

    let forest_fire = &alerts.list[FOREST_FIRE];
    assert_eq!(forest_fire.event, Event::ForestFire);
    assert_eq!((forest_fire.ending, forest_fire.trigger_level.as_deref()), (None, None));
}

#[laravel::test(app = create)]
async fn warnings_at_sea_are_kept_and_can_be_told_from_those_on_land(app: Application) {
    let alerts = read(&app, NORWEGIAN).await.expect("the warnings");

    let marine: Vec<bool> = alerts.list.iter().map(|alert| alert.domain == Domain::Marine).collect();

    assert_eq!(marine, [false, true, true, true, false, false]);
    assert_eq!(alerts.list[GALE].event, Event::Gale);
    assert_eq!(alerts.list[GALE].message, MessageType::Update);
    assert_eq!(alerts.list[ICING].level, Level::Orange);
    assert!(
        alerts.list[SEVERAL_AREAS]
            .shape
            .as_ref()
            .is_some_and(|shape| shape.len() > 1)
    );
}

#[laravel::test(app = create)]
async fn the_copy_gives_back_what_was_read(app: Application) {
    stop_the_clock(&app);
    let http = fake().with(MET, norwegian());

    let first = alerts(&app).await.expect("the warnings");
    let copy = alerts(&app).await.expect("the copy");

    http.assert_sent_count(1);
    assert_eq!(copy.alerts, first.alerts);
}

#[laravel::test(app = create)]
async fn a_downgrade_and_a_cancel_are_listed_but_not_in_force(app: Application) {
    let mut cancelled = feature(ICE);
    cancelled["properties"]["id"] = "cancelled".into();
    cancelled["properties"]["type"] = "Cancel".into();
    let body = collection(vec![feature(ICE), feature(DOWNGRADED), cancelled]);

    let alerts = read(&app, body).await.expect("a list");

    let lifted: Vec<bool> = alerts.list.iter().map(Alert::is_lifted).collect();
    assert_eq!(lifted, [false, true, true]);
    assert_eq!(alerts.list[1].level, Level::Green);
    assert_eq!(alerts.list[1].message, MessageType::Update);
    let in_force: Vec<&str> = alerts.in_force(timestamp(0)).map(|alert| alert.id.as_str()).collect();
    assert_eq!(in_force, [alerts.list[0].id.as_str()]);
}

#[laravel::test(app = create)]
async fn a_warning_is_in_force_until_it_runs_out_and_a_test_never(app: Application) {
    let alerts = read(&app, NORWEGIAN).await.expect("the warnings");
    let (ice, test) = (&alerts.list[ICE], &alerts.list[FOREST_FIRE]);

    // Before it begins, too: that is what a warning is for.
    assert!(ice.is_in_force(at("2026-12-25T00:00:00Z")));
    assert!(ice.is_in_force(at("2026-12-25T13:59:59Z")));
    assert!(!ice.is_in_force(at("2026-12-25T14:00:00Z")));
    assert_eq!(test.status, Status::Test);
    assert!(!test.is_in_force(at("2026-12-25T00:00:00Z")));
}

#[laravel::test(app = create)]
async fn a_newer_list_takes_the_place_of_the_old_one(app: Application) {
    stop_the_clock(&app);
    let mut update = feature(ICE);
    update["properties"]["id"] = "the update".into();
    update["properties"]["type"] = "Update".into();
    let _http = fake().with(
        MET,
        client::sequence()
            .push(client::response().body(collection(vec![feature(ICE), feature(GALE)])))
            .push(client::response().body(collection(vec![update])))
            .push(client::response().body(collection(vec![]))),
    );

    assert_eq!(alerts(&app).await.expect("two warnings").alerts.list.len(), 2);
    app.travel(10.minutes());
    assert_eq!(ids(&alerts(&app).await.expect("the update").alerts), ["the update"]);
    app.travel(10.minutes());
    assert!(alerts(&app).await.expect("none left").alerts.list.is_empty());
}

#[laravel::test]
async fn what_this_version_does_not_know_is_kept_as_it_was_sent() {
    let app = create();
    app.scope(async || {
        let warning = changed(&app, |warning| {
            warning["properties"]["event"] = "meteorShower".into();
            warning["properties"]["awareness_level"] = "5; purple; Cosmic".into();
            warning["properties"]["riskMatrixColor"] = "Purple".into();
            warning["properties"]["severity"] = "Cosmic".into();
            warning["properties"]["certainty"] = "Certain".into();
            warning["properties"]["geographicDomain"] = "space".into();
            warning["properties"]["type"] = "Rumour".into();
            warning["properties"]["status"] = "Draft".into();
        })
        .await;

        assert_eq!(warning.event, Event::Unknown("meteorShower".to_owned()));
        assert_eq!(warning.event.code(), "meteorShower");
        assert_eq!(warning.level, Level::Unknown("purple".to_owned()));
        assert_eq!(warning.level.number(), None);
        assert_eq!(warning.severity, Severity::Unknown("Cosmic".to_owned()));
        assert_eq!(warning.certainty, Certainty::Unknown("Certain".to_owned()));
        assert_eq!(warning.domain, Domain::Unknown("space".to_owned()));
        assert_eq!(warning.message, MessageType::Unknown("Rumour".to_owned()));
        assert_eq!(warning.status, Status::Unknown("Draft".to_owned()));
        // Nothing unknown takes a warning away.
        assert!(!warning.is_lifted() && warning.is_in_force(timestamp(0)));
        // The codes are what is serialised, and what the cache gives back.
        assert_eq!(serde_json::to_value(&warning).expect("JSON")["event"], "meteorShower");
        assert_eq!(alerts(&app).await.expect("the copy").alerts.list, [warning]);
    })
    .await;
}

#[laravel::test]
async fn the_level_is_the_more_serious_of_the_two_that_met_gives() {
    let cases = [
        (json!("2; yellow; Moderate"), Value::Null, Level::Yellow),
        (Value::Null, json!("Red"), Level::Red),
        (json!("1; green; Minor"), json!("Orange"), Level::Orange),
        (json!("3; orange; Severe"), json!("Green"), Level::Orange),
        (json!("garbled"), json!("Yellow"), Level::Yellow),
        (Value::Null, Value::Null, Level::Unknown(String::new())),
    ];

    for (awareness, matrix, expected) in cases {
        let app = create();
        app.scope(async || {
            let warning = changed(&app, |warning| {
                warning["properties"]["awareness_level"] = awareness.clone();
                warning["properties"]["riskMatrixColor"] = matrix.clone();
            })
            .await;

            assert_eq!(warning.level, expected, "{awareness} and {matrix}");
        })
        .await;
    }
}

#[laravel::test]
async fn green_lifts_only_when_every_colour_given_says_green() {
    let green = "1; green; Minor";
    let unknown = |sent: &str| Level::Unknown(sent.to_owned());
    let cases = [
        (json!("5; purple; Cosmic"), json!("Green"), unknown("purple")),
        (json!(green), json!("Purple"), unknown("purple")),
        (json!("garbled"), json!("Green"), unknown("garbled")),
        (json!(green), json!("garbled"), unknown("garbled")),
        (json!("3"), json!("Green"), unknown("3")),
        (json!(green), json!("3"), unknown("3")),
        (json!(3), json!("Green"), unknown("3")),
        (json!(green), json!("Green"), Level::Green),
        (json!(green), Value::Null, Level::Green),
        (Value::Null, json!("Green"), Level::Green),
        // An empty field is no field, as everywhere.
        (json!(green), json!(" "), Level::Green),
        // Green beside another level's number is at odds with itself.
        (json!("3; green; Severe"), Value::Null, unknown("3; green; Severe")),
        (
            json!("2; green; Moderate"),
            json!("Green"),
            unknown("2; green; Moderate"),
        ),
        (json!("3; green; Severe"), json!("Orange"), Level::Orange),
        // A warning colour that can be read holds beside one that cannot.
        (json!("3"), json!("Yellow"), Level::Yellow),
        (json!("2; yellow; Moderate"), json!("3"), Level::Yellow),
    ];

    for (awareness, matrix, expected) in cases {
        let app = create();
        app.scope(async || {
            let warning = changed(&app, |warning| {
                warning["properties"]["awareness_level"] = awareness.clone();
                warning["properties"]["riskMatrixColor"] = matrix.clone();
            })
            .await;
            let case = format!("{awareness} and {matrix}");

            assert_eq!(warning.level, expected, "{case}");
            assert_eq!(warning.is_in_force(timestamp(0)), expected != Level::Green, "{case}");
            // The copy says the same.
            assert_eq!(alerts(&app).await.expect("the copy").alerts.list, [warning], "{case}");
        })
        .await;
    }
}

#[laravel::test]
async fn a_warning_with_little_in_it_is_still_listed_and_in_force() {
    let app = create();
    app.scope(async || {
        let body = collection(vec![json!({ "properties": { "id": "bare" } })]);

        let alerts = read(&app, body).await.expect("a list");

        let bare = &alerts.list[0];
        assert_eq!(bare.event, Event::Unknown(String::new()));
        assert_eq!(bare.domain, Domain::Unknown(String::new()));
        assert_eq!((bare.onset, bare.expires, bare.shape.as_ref()), (None, None, None));
        assert_eq!((bare.area.as_ref(), bare.description.as_ref()), (None, None));
        assert!(bare.is_in_force(timestamp(0)));
    })
    .await;
}

#[laravel::test]
async fn a_value_of_the_wrong_kind_costs_that_value_and_no_warning() {
    let app = create();
    app.scope(async || {
        let warning = changed(&app, |warning| {
            warning["properties"]["county"] = json!([18, "", null, "50"]);
            warning["properties"]["municipality"] = "1816".into();
            warning["properties"]["altitude_above_sea_level"] = "600".into();
            warning["properties"]["ceiling_above_sea_level"] = "high".into();
            warning["properties"]["description"] = 7.into();
            warning["properties"]["instruction"] = "  ".into();
            warning["properties"]["eventEndingTime"] = "soon".into();
            warning["properties"]["web"] = "javascript:alert(1)".into();
            warning["properties"]["contact"] = "\n  https://www.met.no/kontakt-oss\n ".into();
            warning["properties"]["resources"] = json!("none");
            warning["when"] = json!({ "interval": ["2026-12-25T06:00:00+00:00", "1970-01-01T00:00:00Z"] });
        })
        .await;

        assert_eq!(warning.counties, ["18", "50"]);
        assert!(warning.municipalities.is_empty());
        assert_eq!((warning.altitude, warning.ceiling), (Some(600.0), None));
        assert_eq!((warning.description, warning.instruction), (None, None));
        assert_eq!((warning.ending, warning.web, warning.map), (None, None, None));
        assert_eq!(warning.contact.as_deref(), Some("https://www.met.no/kontakt-oss"));
        assert_eq!(warning.onset, Some(at("2026-12-25T06:00:00Z")));
        // A time out of all reason is none, so that it does not end the warning.
        assert_eq!(warning.expires, None);
    })
    .await;
}

#[laravel::test]
async fn a_shape_that_cannot_be_read_in_full_is_none_and_never_a_part() {
    let ring = json!([[10.0, 60.0], [11.0, 60.0], [11.0, 61.0], [10.0, 60.0]]);
    let open = json!([[10.0, 60.0], [11.0, 60.0], [10.0, 60.0]]);
    let off_earth = json!([[10.0, 60.0], [11.0, 160.0], [11.0, 61.0], [10.0, 60.0]]);
    let cases = [
        Value::Null,
        json!({ "type": "Point", "coordinates": [10.0, 60.0] }),
        json!({ "type": "Polygon" }),
        json!({ "type": "Polygon", "coordinates": [] }),
        json!({ "type": "Polygon", "coordinates": [open] }),
        json!({ "type": "Polygon", "coordinates": [ring, off_earth] }),
        json!({ "type": "MultiPolygon", "coordinates": [[ring], [["x", "y"]]] }),
        json!({ "type": "MultiPolygon", "coordinates": [] }),
        // Not closed.
        json!({ "type": "Polygon", "coordinates": [[[10.0, 60.0], [11.0, 60.0], [11.0, 61.0], [10.0, 61.0]]] }),
        // Closed, but of one point, or of two.
        json!({ "type": "Polygon", "coordinates": [[[10.0, 60.0], [10.0, 60.0], [10.0, 60.0], [10.0, 60.0]]] }),
        json!({ "type": "Polygon", "coordinates": [[[10.0, 60.0], [11.0, 60.0], [11.0, 60.0], [10.0, 60.0]]] }),
        // A hole that is not closed, and a second area that is not.
        json!({ "type": "Polygon", "coordinates": [ring, [[10.1, 60.1], [10.2, 60.1], [10.2, 60.2], [10.1, 60.2]]] }),
        json!({ "type": "MultiPolygon", "coordinates": [[ring], [[[10.0, 60.0], [11.0, 60.0], [11.0, 61.0], [10.0, 61.0]]]] }),
        // Every point on one line: along a parallel, and aslant in decimals that no float holds.
        json!({ "type": "Polygon", "coordinates": [[[10.0, 60.0], [11.0, 60.0], [12.0, 60.0], [10.0, 60.0]]] }),
        json!({ "type": "Polygon", "coordinates": [[[10.1, 60.1], [10.2, 60.2], [10.3, 60.3], [10.7, 60.7], [10.1, 60.1]]] }),
    ];

    for geometry in cases {
        let app = create();
        app.scope(async || {
            let warning = changed(&app, |warning| warning["geometry"] = geometry.clone()).await;

            assert_eq!(warning.shape, None, "{geometry}");
            assert!(warning.is_in_force(timestamp(0)));
        })
        .await;
    }

    // A sliver is still an area: one step of MET's four decimals off the line.
    let app = create();
    app.scope(async || {
        let sliver = json!([[[10.1, 60.1], [10.2, 60.2], [10.3, 60.3001], [10.1, 60.1]]]);
        let warning = changed(&app, |warning| {
            warning["geometry"] = json!({ "type": "Polygon", "coordinates": sliver });
        })
        .await;

        assert!(warning.shape.is_some());
    })
    .await;

    // A height after longitude and latitude is GeoJSON too.
    let app = create();
    app.scope(async || {
        let high = json!([[
            [10.0, 60.0, 5.0],
            [11.0, 60.0, 5.0],
            [11.0, 61.0, 5.0],
            [10.0, 60.0, 5.0]
        ]]);
        let warning = changed(&app, |warning| {
            warning["geometry"] = json!({ "type": "Polygon", "coordinates": high });
        })
        .await;

        assert_eq!(warning.shape.expect("a shape")[0][0][1], [11.0, 60.0]);
    })
    .await;
}

#[laravel::test]
async fn an_answer_that_is_not_a_whole_list_of_warnings_is_an_error_and_not_an_empty_one() {
    let without_id = {
        let mut warning = feature(ICE);
        warning["properties"].as_object_mut().expect("properties").remove("id");
        warning
    };
    let cases = [
        String::new(),
        "<html>Service unavailable</html>".to_owned(),
        "{}".to_owned(),
        "[]".to_owned(),
        NORWEGIAN[..NORWEGIAN.len() / 2].to_owned(),
        json!({ "type": "FeatureCollection" }).to_string(),
        json!({ "type": "FeatureCollection", "features": null }).to_string(),
        json!({ "type": "Feature", "features": [] }).to_string(),
        collection(vec![feature(GALE), without_id]),
        collection(vec![feature(GALE), json!({ "type": "Feature" })]),
        collection(vec![feature(GALE), json!(null)]),
        collection(vec![json!({ "properties": { "id": "one of too many" } }); 2001]),
    ];

    for body in cases {
        let app = create();
        app.scope(async || {
            stop_the_clock(&app);
            let http = fake().with(MET, client::response().body(body.clone()));
            let case: String = body.chars().take(80).collect();

            assert!(matches!(alerts(&app).await, Err(Error::Unreadable(_))), "{case}");
            // Nothing was kept, and MET is left alone for a minute.
            assert!(matches!(alerts(&app).await, Err(Error::NotNow)), "{case}");
            http.assert_sent_count(1);
        })
        .await;
    }
}

#[laravel::test(app = create)]
async fn what_cannot_be_read_leaves_the_old_list_in_place(app: Application) {
    stop_the_clock(&app);
    let _http = fake().with(
        MET,
        client::sequence()
            .push(norwegian())
            .push(client::response().body("{}"))
            .push(500),
    );
    let first = alerts(&app).await.expect("the warnings");

    for case in ["unreadable", "500"] {
        app.travel(11.minutes());
        let old = alerts(&app).await.expect("the old list");

        assert!(old.stale, "{case}");
        assert_eq!(
            (old.fetched_at, &old.alerts),
            (first.fetched_at, &first.alerts),
            "{case}"
        );
    }
}

#[laravel::test(app = create)]
async fn an_old_list_is_used_for_less_than_three_hours_past_its_expiry(app: Application) {
    stop_the_clock(&app);
    let _http = fake().with(MET, client::sequence().push(norwegian()).when_empty(500));
    alerts(&app).await.expect("the warnings");

    // It expired 10 minutes after noon.
    app.travel_to(timestamp(190) - SignedDuration::from_secs(1));
    assert!(alerts(&app).await.expect("the old list").stale);

    // Three hours past that it is no answer, also while the failure just now holds MET off.
    app.travel_to(timestamp(190));
    assert!(matches!(alerts(&app).await, Err(Error::NotNow)));

    app.travel(1.minute());
    assert!(matches!(alerts(&app).await, Err(Error::Refused(status)) if status == 500));
}

#[laravel::test(app = create)]
async fn an_expires_far_ahead_is_believed_for_three_hours_only(app: Application) {
    stop_the_clock(&app);
    // Two days ahead, as a cache between here and MET might say by mistake.
    let far = http_date(2 * 24 * 60);
    let http = fake().with(
        MET,
        client::sequence()
            .push(norwegian().header("expires", &far))
            .push(client::response().status(304).header("expires", &far)),
    );

    assert_eq!(alerts(&app).await.expect("the warnings").expires, timestamp(180));
    app.travel(179.minutes());
    alerts(&app).await.expect("the copy");
    http.assert_sent_count(1);

    app.travel(1.minute());
    assert_eq!(alerts(&app).await.expect("renewed").expires, timestamp(360));
    http.assert_sent_count(2);
}

#[laravel::test(app = create)]
async fn the_two_languages_hold_the_same_warnings_and_shapes(app: Application) {
    let _http = fake().with(
        MET,
        client::sequence()
            .push(norwegian())
            .push(client::response().body(ENGLISH)),
    );

    let norwegian = alerts(&app).await.expect("the warnings").alerts;
    let english = alerts_in(&app, Language::English).await.expect("in English").alerts;

    assert_eq!(ids(&norwegian), ids(&english));
    for (one, other) in norwegian.list.iter().zip(&english.list) {
        assert!(one.shape.is_some(), "{}", one.id);
        assert_eq!(one.shape, other.shape, "{}", one.id);
        assert_eq!(
            (&one.event, &one.level, &one.domain, one.onset, one.expires),
            (&other.event, &other.level, &other.domain, other.onset, other.expires),
            "{}",
            one.id
        );
    }
}

#[laravel::test(app = create)]
async fn the_list_is_not_asked_for_again_before_it_expires(app: Application) {
    stop_the_clock(&app);
    let http = fake().with(
        MET,
        client::sequence()
            .push(norwegian().header("expires", &http_date(45)))
            .push(norwegian()),
    );

    assert_eq!(alerts(&app).await.expect("the warnings").expires, timestamp(45));
    app.travel(44.minutes());
    assert!(!alerts(&app).await.expect("the copy").stale);
    http.assert_sent_count(1);

    app.travel(1.minute());
    alerts(&app).await.expect("a new list");
    http.assert_sent_count(2);
}

#[laravel::test(app = create)]
async fn the_list_is_asked_for_at_most_every_ten_minutes(app: Application) {
    stop_the_clock(&app);
    // As MET answers: an `Expires` a minute or so ahead.
    let http = fake().with(MET, norwegian().header("expires", &http_date(1)));

    assert_eq!(alerts(&app).await.expect("the warnings").expires, timestamp(10));
    app.travel(9.minutes());
    alerts(&app).await.expect("the copy");
    http.assert_sent_count(1);

    app.travel(1.minute());
    alerts(&app).await.expect("a new list");
    http.assert_sent_count(2);
}

#[laravel::test(app = create)]
async fn a_304_renews_the_list(app: Application) {
    stop_the_clock(&app);
    let since = "Tue, 10 Mar 2026 11:47:13 GMT";
    let http = fake().with(
        MET,
        client::sequence()
            .push(norwegian().header("last-modified", since))
            .push(client::response().status(304)),
    );
    let first = alerts(&app).await.expect("the warnings");

    app.travel(11.minutes());
    let renewed = alerts(&app).await.expect("the same list");

    assert_eq!(http.sent()[0].header("if-modified-since"), None);
    assert_eq!(http.sent()[1].header("if-modified-since"), Some(since));
    assert_eq!(renewed.alerts, first.alerts);
    assert_eq!((renewed.fetched_at, renewed.expires), (timestamp(11), timestamp(21)));
    assert!(!renewed.stale);
}

#[laravel::test(app = create)]
async fn two_callers_at_once_send_one_request(app: Application) {
    let http = fake().with(MET, norwegian());

    let (first, second) = tokio::join!(alerts(&app), alerts(&app));

    assert_eq!(first.expect("the warnings").alerts, second.expect("the other's").alerts);
    http.assert_sent_count(1);
}

#[laravel::test(app = create)]
async fn a_gzipped_list_is_unpacked_and_one_beyond_reason_is_refused(app: Application) {
    stop_the_clock(&app);
    let huge = format!("{}{}", " ".repeat(4 * 1024 * 1024), collection(vec![]));
    let packed = |body: &str| {
        client::response()
            .body(gzip(body.as_bytes()))
            .header("content-encoding", "gzip")
    };
    let _http = fake().with(MET, client::sequence().push(packed(NORWEGIAN)).push(packed(&huge)));

    assert_eq!(alerts(&app).await.expect("the warnings").alerts.list.len(), 6);
    assert!(matches!(
        alerts_in(&app, Language::English).await,
        Err(Error::Unreadable(why)) if why.contains("over")
    ));
}

#[laravel::test]
async fn a_403_or_429_stops_the_warnings_and_the_forecasts_alike() {
    for (status, warnings_first) in [(403, true), (403, false), (429, true), (429, false)] {
        let app = create();
        app.scope(async || {
            stop_the_clock(&app);
            let (_logs, _guard) = Logs::capture();
            let refused = client::response().status(status);
            let http = fake().with(MET, client::sequence().push(refused).when_empty(sent(1)));
            let case = format!("{status}, warnings first: {warnings_first}");

            if warnings_first {
                assert!(matches!(alerts(&app).await, Err(Error::Refused(_))), "{case}");
                assert!(matches!(forecast(&app).await, Err(Error::NotNow)), "{case}");
            } else {
                assert!(matches!(forecast(&app).await, Err(Error::Refused(_))), "{case}");
                assert!(matches!(alerts(&app).await, Err(Error::NotNow)), "{case}");
            }
            assert!(
                matches!(alerts_in(&app, Language::English).await, Err(Error::NotNow)),
                "{case}"
            );
            http.assert_sent_count(1);
        })
        .await;
    }
}

#[laravel::test]
async fn switched_off_no_warning_is_asked_for() {
    let app = configure().with_envs([("YR_ENABLED", "false")]).create();

    app.scope(async || {
        let http = fake();

        assert!(matches!(alerts(&app).await, Err(Error::Disabled)));
        http.assert_nothing_sent();
    })
    .await;
}
