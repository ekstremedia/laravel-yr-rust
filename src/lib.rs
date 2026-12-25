//! MET Norway's weather forecasts, nowcasts and warnings for Laravel for Rust, fetched by MET's
//! rules: an honest `User-Agent`, at most four decimals, a cached copy until it expires,
//! `If-Modified-Since` after that, and a stop when MET says so.
//!
//! An application adds [`YrServiceProvider`] and takes a [`MetClient`] where it needs a forecast or
//! the warnings. Before it does, a person has to read and accept MET's terms of service:
//! <https://api.met.no/doc/TermsOfService>.
//!
//! A [`Forecast`] is a list of [`Step`]s, summed up into [`Day`]s by [`Forecast::days`]. [`Sun`]
//! gives sunrise and sunset, a [`Symbol`] has an icon, and [`credit`] holds the words MET asks to
//! be shown with its data. A [`Nowcast`] is what the weather radar expects in the next two hours:
//! the rain at every fifth minute, or that the radar does not see the place ([`Radar`]). [`Alerts`]
//! are the weather warnings MET has out, each an [`Alert`] with its area and texts.
//!
//! This is an unofficial package, not made or endorsed by MET Norway, NRK or Yr.

#![warn(missing_docs)]

mod alerts;
mod config;
pub mod credit;
mod days;
mod error;
mod forecast;
mod identification;
mod met;
mod nowcast;
mod sun;
mod symbol;

use laravel::config::{Config, Env};
use laravel::container::{Container, Registrar};
use laravel::foundation::ServiceProvider;

pub use crate::alerts::{
    Alert, Alerts, Certainty, Domain, Event, Language, Level, MessageType, Polygon, Severity, Status,
};
pub use crate::config::YrConfig;
pub use crate::days::Day;
pub use crate::error::{Error, IdentificationError};
pub use crate::forecast::{Forecast, Period, Step};
pub use crate::met::{AlertsAnswer, Answer, MetClient, NowcastAnswer, Place};
pub use crate::nowcast::{Nowcast, NowcastStep, Radar};
pub use crate::sun::Sun;
pub use crate::symbol::{Light, Symbol};

/// Compiles the README's examples with the documentation tests.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct Readme;

/// Checks with the documentation tests what an ordinary test cannot: what must not compile.
#[cfg(doctest)]
#[doc = include_str!("../tests/non_exhaustive.md")]
struct NonExhaustive;

/// Registers the package's settings, the [`MetClient`] and the weather icons, and stops the start
/// of an application that has not said who it is.
#[derive(Debug, Clone, Copy, Default)]
pub struct YrServiceProvider;

impl ServiceProvider for YrServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        app.singleton(async |app| Ok(MetClient::new(app.config().section::<YrConfig>())?));
        app.routing()
            .assets(symbol::ASSETS, laravel::embed!("resources/symbols"));
    }

    async fn boot(&self, app: &Container) -> laravel::Result<()> {
        // Building the client checks the identification, so a bad one fails the deploy rather than
        // the first visitor. A switched-off client needs none.
        app.resolve::<MetClient>().await?;

        Ok(())
    }
}
