MET may add symbol codes and kinds of warning, and the package new reasons for failing, so an
application's `match` must have a wildcard. Each block below names every variant there is and must still not compile. It runs
with the documentation tests.

```rust,compile_fail,E0004
use laravel_yr::Symbol;

fn every(symbol: Symbol) {
    use Symbol::*;

    match symbol {
        ClearSky(_) | Fair(_) | PartlyCloudy(_) | LightRainShowers(_) | RainShowers(_) | HeavyRainShowers(_) => {}
        LightRainShowersAndThunder(_) | RainShowersAndThunder(_) | HeavyRainShowersAndThunder(_) => {}
        LightSleetShowers(_) | SleetShowers(_) | HeavySleetShowers(_) | LightSleetShowersAndThunder(_) => {}
        SleetShowersAndThunder(_) | HeavySleetShowersAndThunder(_) | LightSnowShowers(_) | SnowShowers(_) => {}
        HeavySnowShowers(_) | LightSnowShowersAndThunder(_) | SnowShowersAndThunder(_) => {}
        HeavySnowShowersAndThunder(_) | Cloudy | Fog | LightRain | Rain | HeavyRain | LightRainAndThunder => {}
        RainAndThunder | HeavyRainAndThunder | LightSleet | Sleet | HeavySleet | LightSleetAndThunder => {}
        SleetAndThunder | HeavySleetAndThunder | LightSnow | Snow | HeavySnow | LightSnowAndThunder => {}
        SnowAndThunder | HeavySnowAndThunder | Unknown(_) => {}
    }
}
```

```rust,compile_fail,E0004
use laravel_yr::Event;

fn every(event: Event) {
    use Event::*;

    match event {
        Wind | Gale | Rain | Snow | Ice | RainFlood | BlowingSnow | StormSurge | PolarLow | ForestFire => {}
        Icing | Lightning | Unknown(_) => {}
    }
}
```

```rust,compile_fail,E0004
use laravel_yr::Error;

fn every(error: Error) {
    match error {
        Error::Disabled | Error::Identification(_) | Error::InvalidPlace | Error::NotNow => {}
        Error::Request(_) | Error::Refused(_) | Error::Unreadable(_) | Error::Cache(_) => {}
    }
}
```
