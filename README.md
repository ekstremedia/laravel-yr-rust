# laravel-yr-rust

Weather forecasts from MET Norway for [Laravel for Rust](https://github.com/laravel/rust-framework),
fetched by MET's rules and typed: hour by hour, day by day, with icons and sunset, the rain of the
next two hours from the weather radar, and the weather warnings. The Rust sister of
[ekstremedia/laravel-yr](https://github.com/ekstremedia/laravel-yr).

**This is an unofficial package.** It is not made or endorsed by MET Norway, NRK or Yr.

## Before you use it

A person has to read and accept MET's [terms of service](https://api.met.no/doc/TermsOfService). A
package cannot do that for you.

The package keeps these of MET's rules itself:

- Every request says who you are, in a `User-Agent` with a way to reach you. There is no default,
  and without one, or with an address at `example.com`, `.org` or `.net`, your application does not
  start.
- Coordinates are sent with at most four decimals.
- Nothing is asked for again before it expires, and what you have counts as current for at least
  30 minutes for a forecast, 1 minute for a nowcast and 10 minutes for the warnings. Whatever
  `Expires` says, it is at most two days for a forecast or a nowcast and 3 hours for the warnings.
  After that the request carries `If-Modified-Since`.
- Requests ask for gzip, and all of them together stay under half of MET's limit of 20 a second.
- When MET says to slow down (`429`) or refuses you (`403`), every request stops for at least a
  minute, and a longer pause is never cut short.
- A request that has been sent is followed through, and its answer recorded, also when whoever asked
  has disconnected, unless the application stops first.

**Waiting for `Expires`, the limit on all requests together and the pauses hold only with a cache
store that keeps what is put in it and is shared by every process.** The forecasts, nowcasts and
warnings, the pauses, the locks and the count of requests live in the application's cache. With
`CACHE_STORE=discard` nothing is kept at all. With `CACHE_STORE=memory`, which Laravel uses when none is set, each process keeps
its own and forgets it when it restarts. Use `database` or `redis`.

With the `database` store on your application's own connection, call `forecast`, `nowcast` and
`alerts` outside a database transaction: it asks MET from a spawned task, and the framework refuses that task's queries while the
transaction is open.

These are yours to keep:

- Browsers and phones ask your own server, never MET.
- Nothing is fetched while nobody is looking: an app or a page in the background asks for nothing.
- Credit MET where you show the data ([below](#credit)).
- Do not let strangers spend your quota: limit any route of yours that can make a request.

## Install

The provider accepts Laravel for Rust `>=0.6, <1`. It has been tested with 0.6.0 and 0.7.0.
Later 0.x releases can change the provider API, so test your application when you upgrade.
For Laravel 0.5 use v0.3.0.
Add the GitHub tag to `Cargo.toml`.

```toml
[dependencies]
laravel-yr = { git = "https://github.com/ekstremedia/laravel-yr-rust", tag = "v0.5.0" }
```

The application and the provider must use the same version of `laravel-rust`.
[Cargo can select two versions](https://doc.rust-lang.org/cargo/reference/specifying-dependencies.html#multiple-version-requirements)
on a fresh install or update. For example, if the application uses 0.6.0 and Cargo selected
0.7.0 for the provider, align them and check the tree.

```sh
cargo update -p laravel-rust@0.7.0 --precise 0.6.0
cargo tree --locked -i laravel-rust --depth 1
```

Use the versions from your own tree and commit the application's `Cargo.lock`.

Add the provider:

```rust,no_run
use laravel::Application;
use laravel_yr::YrServiceProvider;

let builder = Application::configure().with_providers(|providers| {
    providers.add(YrServiceProvider);
});
```

And say who you are, in `.env`:

```dotenv
# Your application's name and a way to reach you: an email address, a website or a domain name.
YR_USER_AGENT="my-app/1.0 (your website or email address)"
# true unless set. false: nothing is sent, no identification is needed, and every answer is a 404.
YR_ENABLED=true
```

What MET answers is kept in the application's cache, so every process has to share a cache store that
keeps them ([above](#before-you-use-it)).

## A forecast

The package has no ready-made routes: a route that anyone can call with any coordinates lets
strangers spend your quota at MET. Write your own, decide who may call it and how often, and send
only what you show.

```rust,no_run
use laravel::http::middleware::Throttle;
use laravel::prelude::*;
use laravel::time::civil::Date;
use laravel::time::tz::TimeZone;
use laravel_yr::{Day, MetClient, Place, Step, Sun, credit};

#[laravel::query]
struct Spot {
    lat: f64,
    lon: f64,
}

#[derive(serde::Serialize)]
struct Weather {
    steps: Vec<Step>,
    days: Vec<Day>,
    today: Sun,
    credit: &'static str,
}

async fn weather(Query(spot): Query<Spot>, met: Inject<MetClient>) -> laravel::Result<Json<Weather>> {
    // Round as coarsely as your users' privacy asks. Metres above sea level make the
    // temperature right in the hills; `None` leaves it to MET's rough terrain model.
    let place = Place::new(spot.lat, spot.lon, None)?;
    let forecast = met.forecast(place).await?.forecast;
    let zone = TimeZone::get("Europe/Oslo")?;
    let today: Date = laravel::now().timestamp().to_zoned_datetime(zone.clone()).date();

    Ok(Json(Weather {
        days: forecast.days(&zone),
        today: Sun::on(place, today, &zone),
        steps: forecast.steps,
        credit: credit::TEXT,
    }))
}

let builder = Application::configure().with_routing(|routing, _| {
    routing.api(|route| {
        route
            .get("/weather", weather)
            .middleware(Throttle::per_minute(60).bucket("weather"));
    });
});
```

`forecast` answers from the cache until the forecast expires. The answer also says `fetched_at`,
`expires` and `stale`. A stale answer has expired and is up to 6 hours past that: MET could not be
asked, or another caller was asking just then and this one did not wait. Show its time. An error
carries the status to answer with.

### Steps

`forecast.steps` is in time order: an hour apart for about two and a half days, then six hours
apart. `forecast.updated_at` is when MET made the forecast. Temperatures are °C, wind is m/s, its
direction is where it comes from in degrees, and rain is mm (snow and sleet as water). Whatever MET
leaves out is `None`, never zero. Gusts, for one, end after the first days.

`step.period()` has the rain, the chance of it and the symbol for the next hour, or for the next six
where MET gives no hour. The six-hour periods of neighbouring steps overlap, so do not add them up.

### Days

`forecast.days(&zone)` gives, for each date: lowest and highest temperature, rain, the highest
chance of rain, strongest mean wind, strongest gust and the symbol for the middle of the day. A step
belongs to the day it starts in, also when it runs over midnight. `partial` is true when the forecast
starts after the date's midnight or ends before the next, as on the first day and the last. It does
not look for holes in between.

`precipitation_probability_max` is the highest chance of any one period, not the chance for the whole
day. It takes the hourly chances while there are any and the six-hour ones after that.
`wind_gust_max` is `None` on the days MET gives no gusts.

Rain uses the one-hour amounts while there are any and six-hour amounts after that, and no hour is
counted twice. Where the two meet, or an hour among the hourly ones has no amount, a six-hour amount
that covers hours already counted has those taken out of it. If two six-hour amounts overlap with no
hours to tell them apart, the later one is left out whole, so that the day can only come out too
low.

A body from MET with more than 500 time steps, more than 30 days of them, or a year outside 2000 to
2099 is refused as unreadable.

### Icons

The 83 icons of [metno/weathericons](https://github.com/metno/weathericons) are compiled into your
application and served at `/vendor/yr/<code>.svg`. `symbol.icon_url()` gives the address with a hash
of the file, to be cached for good. A code this version does not know is `Symbol::Unknown`, with the
code and no icon.

### Sunrise and sunset

`Sun::on(place, date, &zone)` works them out with no request, to within about two minutes, or says
that it is midnight sun or polar night. It does not know about hills.

## The next two hours

MET's Nowcast is made from the weather radar every 5 minutes, for Norway, Sweden, Finland and
Denmark. `nowcast` fetches it as `forecast` does, with the same pauses and the same limit on all
requests together, and answers with `fetched_at`, `expires` and `stale` too.

```rust,no_run
use laravel::time::SignedDuration;
use laravel_yr::{Error, MetClient, Place, Radar};

/// Whether rain or snow is expected from now on, or `None` when the radar does not tell.
async fn rain_is_coming(met: &MetClient) -> Result<Option<bool>, Error> {
    let answer = met.nowcast(Place::new(59.9139, 10.7522, None)?).await?;
    // Not known, which is not the same as dry.
    let Radar::Covered(steps) = answer.nowcast.radar else {
        return Ok(None);
    };

    let now = laravel::now().timestamp();
    let ahead = || steps.iter().filter(|step| step.time >= now);
    // Rain that is seen ahead is coming, whatever is missing around it.
    if ahead().any(|step| step.precipitation_rate > 0.0) {
        return Ok(Some(true));
    }

    // Dry is another matter: only as far as the steps go without a hole.
    let mut until = now;
    for step in ahead() {
        if step.time.duration_since(until) > SignedDuration::from_mins(5) {
            break;
        }
        until = step.time;
    }

    // MET reaches about 110 minutes from the first step. Much less than that says too little.
    Ok((until.duration_since(now) >= SignedDuration::from_mins(90)).then_some(false))
}
```

`nowcast.radar` is one of three:

- `Covered`, with a step for about every fifth minute: its time and `precipitation_rate`, in mm an
  hour. A step for which MET gives no rate, or one below zero, is left out. Coverage does not promise
  steps ahead of now: there may be a single step or holes, and the first ones, or in an old answer all
  of them, lie in the past. Look at those from now on, and call a place dry only as far as they reach.
- `Unavailable`: the radar is down, or MET says something this version does not know.
- `NoCoverage`: the radar does not reach the place, or a mountain is in the way, or it is outside the
  Nordics.

Only `Covered` has steps, so that the others cannot be mistaken for dry weather. `nowcast.symbol` is
the symbol of the next hour, which tells rain from sleet and snow. It comes from MET's forecast model
and is there without radar coverage too.

A nowcast is current until MET's `Expires`, at least a minute, and a stale one is at most 10 minutes
past that: then there is no answer. A place outside the Nordics, which MET refuses with a `422` and
`X-ErrorClass: Outsidegeographicarea`, is answered as `NoCoverage` with no `updated_at`, and not
asked for again for an hour. Any other `422` is an error like any other refusal.

## Weather warnings

`alerts` fetches MET's [MetAlerts](https://api.met.no/weatherapi/metalerts/2.0/documentation): every
warning MET has out now, for the whole country, at sea as on land. It takes no place, so it says
nothing about where your users are. The texts come in `Language::Norwegian` or `Language::English`,
each a request and a cached copy of its own; the identifiers and shapes are the same in both.

```rust,no_run
use laravel::time::Timestamp;
use laravel_yr::{Alert, Domain, Error, Language, MetClient};

/// What to warn a walker of, and how old that knowledge is.
struct Warnings {
    /// The warnings in force that are not for boats.
    in_force: Vec<Alert>,
    /// When MET last said so.
    fetched_at: Timestamp,
    /// The list has expired. An empty `in_force` then means "not known", not "none".
    stale: bool,
}

async fn warnings(met: &MetClient) -> Result<Warnings, Error> {
    let answer = met.alerts(Language::Norwegian).await?;
    let now = laravel::now().timestamp();

    Ok(Warnings {
        in_force: answer
            .alerts
            .in_force(now)
            .filter(|alert| alert.domain != Domain::Marine)
            .cloned()
            .collect(),
        fetched_at: answer.fetched_at,
        stale: answer.stale,
    })
}
```

**Neither an error nor an old answer is "no warnings".** That is an answer that is not `stale` and
has an empty `alerts.list`. An error means you do not know. So does a `stale` answer about anything
issued since its `fetched_at`, also when nothing in it is in force: show its time, and do not say
that all is well.

Each `Alert` has:

- `id`, and `message`: an `Alert`, an `Update` of an earlier one, or a `Cancel` of one sent by
  mistake. Each answer is the whole list, and MET leaves out what has been replaced: put it in the
  place of the last one rather than merging the two. Do not rely on `id` to drop duplicates: it
  names a message, and an update has a new one. It pairs the two languages.
- `event`: wind, gale, rain, snow, ice, rainFlood, blowingSnow, stormSurge, polarLow, forestFire,
  icing or lightning. `code()` gives MET's word for it.
- `level`: yellow, orange or red, and green on a warning MET has taken down. With `severity` and
  `certainty`.
- `domain`: `Land` or `Marine`. Leave out only what is `Marine`: a domain that is missing or new may
  be about land.
- `onset` (when the weather begins), `expires` (until when the warning holds) and `ending` (when the
  weather is expected to be over, often unsaid).
- `area` in words, `counties`, `municipalities`, `altitude` and `ceiling` in metres, and `shape`: a
  list of polygons, each a list of closed rings of `[longitude, latitude]`, the outer one first.
  `None` means that MET gave no shape this package could read in full, not that the warning holds
  nowhere.
- `counties` and `municipalities` may be empty or incomplete. Do not use them to rule a warning out.
- The texts `title`, `name`, `description`, `instruction`, `consequences`, `response`, `seriousness`,
  `trigger_level` and `incident`, and the addresses `web`, `contact` and `map`. Each may be `None`.

`is_in_force(now)` is false for a warning that has run out, one that is a test, and one MET has
lifted (`is_lifted()`: a `Cancel`, or level green). A lifted one stays in the list for about an hour,
if you want to say that it is over. A value this version does not know is kept as `Unknown`, with
what MET sent, and never takes a warning out of force.

A list is current until MET's `Expires`, at least 10 minutes, which is how often MET's terms let you
look for warnings, and at most 3 hours. A stale one is at most 3 hours past that: then there is no
answer. An answer
that is not a list of warnings, or has one without an identifier, is refused as unreadable and
leaves the old copy in place.

Some things to know:

- MET calls the GeoJSON format of MetAlerts, which this reads, beta, and not for heavy use. Let your
  server ask, never each browser.
- Floods, landslides and avalanches are warned of by NVE, on [Varsom](https://www.varsom.no), not
  here. MET's `rain` and `rainFlood` warnings are about the weather that causes floods, and may
  stand beside NVE's flood warning for the same days.
- The package ships no warning icons. Yr's are at
  [nrkno/yr-warning-icons](https://github.com/nrkno/yr-warning-icons), under a licence of their own.

## Credit

MET's data is free to use under
[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) or
[NLOD 2.0](https://data.norge.no/nlod/en/2.0), when you credit it and say what you changed. Show
"Data from MET Norway", linked to MET, wherever the data is shown: `laravel_yr::credit` holds the
text, the link and the licences. This package rounds coordinates and, in `days`, sums the steps up
by date; say so if you show the sums.

Do not name your service after Yr or use its logo.

## Licence

The code is [MIT](LICENSE.md). The icons in `resources/symbols/` have
[their own MIT licence](resources/symbols/LICENSE).
