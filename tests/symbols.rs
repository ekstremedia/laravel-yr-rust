//! MET's codes, and that each has an icon the application serves.

mod common;

use std::collections::BTreeSet;
use std::path::Path;

use common::{configure, create};
use laravel::testing::prelude::*;
use laravel_yr::{Light, Symbol, credit};

#[laravel::test]
fn a_code_is_read_and_written_as_met_has_it() {
    for symbol in Symbol::KNOWN {
        assert_eq!(&Symbol::from(symbol.code().to_owned()), symbol);
        assert_eq!(
            serde_json::to_string(symbol).expect("JSON"),
            format!("\"{}\"", symbol.code())
        );
    }

    assert_eq!(
        Symbol::PartlyCloudy(Light::PolarTwilight).code(),
        "partlycloudy_polartwilight"
    );
    assert_eq!(Symbol::Fog.code(), "fog");
    // MET's spelling, with an `s` too many.
    assert_eq!(
        Symbol::from("lightssnowshowersandthunder_night".to_owned()),
        Symbol::LightSnowShowersAndThunder(Light::Night),
    );
}

#[laravel::test]
fn a_code_that_is_not_known_is_kept_as_it_is() {
    for code in ["ashcloud", "rain_day", "clearsky", "Fog", "../secret", ""] {
        let symbol: Symbol = serde_json::from_value(code.into()).expect("any string is a code");

        assert_eq!(symbol, Symbol::Unknown(code.to_owned()));
        assert_eq!(symbol.code(), code);
        assert_eq!(symbol.icon_url(), None);
    }
}

#[laravel::test]
fn there_is_an_icon_for_every_code_and_a_code_for_every_icon() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("resources/symbols");
    let icons: BTreeSet<String> = std::fs::read_dir(folder)
        .expect("the icons")
        .map(|entry| entry.expect("a file").file_name().to_string_lossy().into_owned())
        .filter_map(|name| name.strip_suffix(".svg").map(str::to_owned))
        .collect();
    let codes: BTreeSet<String> = Symbol::KNOWN.iter().map(|symbol| symbol.code().to_owned()).collect();

    assert_eq!(codes, icons);
    assert_eq!(Symbol::KNOWN.len(), 83);
}

#[laravel::test(app = create)]
async fn every_icon_is_served_at_an_address_with_its_hash(app: Application) {
    for symbol in Symbol::KNOWN {
        let url = symbol.icon_url().expect("an icon");
        let path = &url[url.find("/vendor/").expect("a package asset")..];
        assert!(
            path.starts_with(&format!("/vendor/yr/{}.svg?id=", symbol.code())),
            "{url}"
        );

        app.get(path)
            .await
            .assert_ok()
            .assert_header("content-type", "image/svg+xml")
            .assert_header("cache-control", "public, max-age=31536000, immutable")
            .assert_see("<svg");
    }
}

#[laravel::test]
async fn the_icons_are_served_when_forecasts_are_switched_off() {
    let app = configure().with_envs([("YR_ENABLED", "false")]).create();

    app.get("/vendor/yr/cloudy.svg").await.assert_ok();
    app.get("/vendor/yr/LICENSE").await.assert_ok().assert_see("MIT");
}

#[laravel::test]
fn the_credit_names_met_and_both_licences() {
    assert_eq!(credit::TEXT, "Data from MET Norway");
    assert!(credit::URL.starts_with("https://www.met.no/"));
    assert_eq!(credit::LICENCES.map(|(name, _)| name), ["CC BY 4.0", "NLOD 2.0"]);
}
