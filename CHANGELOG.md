# Changelog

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
