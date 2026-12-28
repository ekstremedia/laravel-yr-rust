# Changelog

The answer structs, and what they hold, have public fields that an application may name in full, so a
new field on one is a minor-version change.

## 0.5.0 - 2026-12-28

- Accept Laravel for Rust `>=0.6, <1` and test the minimum and latest releases in CI.
  The weather API and cache format are unchanged.

## 0.4.0 - 2026-12-26

- Requires Laravel for Rust 0.6. The provider, forecasts, nowcasts, alerts and cache format are unchanged.

## 0.3.0 - 2026-12-25

- `MetClient::alerts`: the weather warnings MET's MetAlerts 2.0 has out now (`current.json`), in
  Norwegian or English, each with its event, level, times, area, shape and texts, on land and at sea.
  A list is current for at least 10 minutes and at most 3 hours, and used for at most 3 hours past
  that. What is not known is kept as `Unknown`, and an answer that cannot be read whole is an error,
  never an empty list.
- The pause after a `403` or `429` and the limit on requests cover the warnings too.
- Nothing changes for forecasts and nowcasts, also not the copies already in the cache.

## 0.2.0 - 2026-12-25

- `MetClient::nowcast`: the rain and snow MET's Nowcast 2.0 expects in the next two hours, with the
  symbol for the next hour, or that the radar is down or does not see the place. It is current for at
  least a minute and used for at most 10 minutes past that. A step without a rate, or with one below
  zero, is left out. A place outside the Nordics, as MET's `422` with
  `X-ErrorClass: Outsidegeographicarea` says, is answered as not covered and not asked for again for
  an hour. Any other `422` is a refusal.
- The pause after a `403` or `429` and the limit on requests are one for forecasts and nowcasts.
- Nothing changes for forecasts, also not the copies already in the cache.

## 0.1.0 - 2026-12-24

The first version.

- Forecasts from MET Norway's Locationforecast (`complete`), fetched by MET's rules: an honest
  `User-Agent`, rounded coordinates, caching until `Expires`, `If-Modified-Since`, gzip, a rate
  limit, and pauses on `429` and `403`. A request already sent is followed through when its caller
  has gone, unless the application stops first.
- Typed steps and daily sums.
- MET's symbol codes, with the 83 icons served at `/vendor/yr/`.
- Sunrise, sunset, midnight sun and polar night.
- The credit to show with the data.
