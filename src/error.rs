//! Why there is no forecast, nowcast or list of warnings. Each error carries the status a handler answers with.

use laravel::errors::Status;
use laravel::http::StatusCode;
use laravel::http::client;

/// Why [`MetClient::forecast`](crate::MetClient::forecast),
/// [`nowcast`](crate::MetClient::nowcast) or [`alerts`](crate::MetClient::alerts) has no answer.
#[derive(Debug, thiserror::Error, Status)]
#[non_exhaustive]
pub enum Error {
    /// The package is switched off (`YR_ENABLED=false`).
    #[error("weather forecasts are switched off")]
    #[status(404)]
    Disabled,

    /// The application has not said who it is.
    #[error(transparent)]
    Identification(#[from] IdentificationError),

    /// The coordinates or the altitude are not a place on Earth.
    #[error("not a place on Earth")]
    #[status(422)]
    InvalidPlace,

    /// MET is left alone for now: it asked for a pause, a request has just failed, the
    /// application is at its own limit, or another caller is still waiting for the answer.
    #[error("MET cannot be asked just now")]
    #[status(503)]
    NotNow,

    /// No answer arrived: MET could not be reached, or took too long.
    #[error("MET did not answer")]
    #[status(503)]
    Request(#[from] client::Error),

    /// MET answered with a status that carries no answer.
    #[error("MET answered {0}")]
    #[status(503)]
    Refused(StatusCode),

    /// The body could not be unpacked or read.
    #[error("MET's answer could not be read: {0}")]
    #[status(503)]
    Unreadable(String),

    /// The application's cache failed.
    #[error("the cache failed: {0}")]
    Cache(laravel::Error),
}

impl From<laravel::Error> for Error {
    fn from(error: laravel::Error) -> Self {
        Self::Cache(error)
    }
}

/// What is wrong with `YR_USER_AGENT`. The message stops the start of the application, so it
/// says what to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum IdentificationError {
    /// It is unset or blank.
    #[error(
        "set YR_USER_AGENT to your application's name and a way to reach you, such as its website or \
         your email address (MET Norway requires it: https://api.met.no/doc/TermsOfService), or set \
         YR_ENABLED=false"
    )]
    Missing,

    /// It still holds an example address.
    #[error("YR_USER_AGENT holds an example address: put your own contact there, MET bans made-up ones")]
    Placeholder,

    /// Nothing in it tells MET how to reach anyone.
    #[error("YR_USER_AGENT needs a contact: an email address, a website or a domain name")]
    NoContact,

    /// It cannot be sent as a header.
    #[error("YR_USER_AGENT may only hold printable ASCII characters")]
    NotAHeader,
}
