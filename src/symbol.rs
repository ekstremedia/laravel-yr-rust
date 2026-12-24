//! MET's symbol codes, such as `partlycloudy_night`, and the icon of each.
//!
//! The list is that of MET's icon set, <https://github.com/metno/weathericons>, spelling mistakes
//! included: `lightssleetshowersandthunder` and `lightssnowshowersandthunder` have an `s` too
//! many, and MET keeps them so. A code MET adds later is [`Symbol::Unknown`] and does not fail the
//! forecast.

use laravel::url;
use serde::{Deserialize, Serialize};

/// The namespace the icons are served under: `/vendor/yr/`.
pub(crate) const ASSETS: &str = "yr";

/// The light a symbol is drawn in, for the weather that shows the sky.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Light {
    /// With the sun.
    Day,
    /// With the moon.
    Night,
    /// The dim light of a polar day without sunrise.
    PolarTwilight,
}

/// Declares [`Symbol`] from the codes that come in the three lights and those that do not.
macro_rules! symbols {
    (
        by_light { $($lit:ident = $lit_code:literal,)* }
        alike { $($plain:ident = $plain_code:literal,)* }
    ) => {
        /// What the weather looks like, one variant for each of MET's codes. It is serialised as
        /// the code.
        #[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[serde(from = "String", into = "String")]
        #[non_exhaustive]
        pub enum Symbol {
            $(
                #[doc = concat!("`", $lit_code, "`, by day, night or polar twilight.")]
                $lit(Light),
            )*
            $(
                #[doc = concat!("`", $plain_code, "`.")]
                $plain,
            )*
            /// A code this package does not know, as MET sent it. It has no icon.
            Unknown(String),
        }

        impl Symbol {
            /// Every known symbol, each with its own icon.
            pub const KNOWN: &[Self] = &[
                $(Self::$lit(Light::Day), Self::$lit(Light::Night), Self::$lit(Light::PolarTwilight),)*
                $(Self::$plain,)*
            ];

            /// MET's code.
            #[must_use]
            pub fn code(&self) -> &str {
                match self {
                    $(
                        Self::$lit(Light::Day) => concat!($lit_code, "_day"),
                        Self::$lit(Light::Night) => concat!($lit_code, "_night"),
                        Self::$lit(Light::PolarTwilight) => concat!($lit_code, "_polartwilight"),
                    )*
                    $(Self::$plain => $plain_code,)*
                    Self::Unknown(code) => code,
                }
            }
        }

        impl From<String> for Symbol {
            fn from(code: String) -> Self {
                match code.as_str() {
                    $(
                        concat!($lit_code, "_day") => Self::$lit(Light::Day),
                        concat!($lit_code, "_night") => Self::$lit(Light::Night),
                        concat!($lit_code, "_polartwilight") => Self::$lit(Light::PolarTwilight),
                    )*
                    $($plain_code => Self::$plain,)*
                    _ => Self::Unknown(code),
                }
            }
        }
    };
}

symbols! {
    by_light {
        ClearSky = "clearsky",
        Fair = "fair",
        PartlyCloudy = "partlycloudy",
        LightRainShowers = "lightrainshowers",
        RainShowers = "rainshowers",
        HeavyRainShowers = "heavyrainshowers",
        LightRainShowersAndThunder = "lightrainshowersandthunder",
        RainShowersAndThunder = "rainshowersandthunder",
        HeavyRainShowersAndThunder = "heavyrainshowersandthunder",
        LightSleetShowers = "lightsleetshowers",
        SleetShowers = "sleetshowers",
        HeavySleetShowers = "heavysleetshowers",
        LightSleetShowersAndThunder = "lightssleetshowersandthunder",
        SleetShowersAndThunder = "sleetshowersandthunder",
        HeavySleetShowersAndThunder = "heavysleetshowersandthunder",
        LightSnowShowers = "lightsnowshowers",
        SnowShowers = "snowshowers",
        HeavySnowShowers = "heavysnowshowers",
        LightSnowShowersAndThunder = "lightssnowshowersandthunder",
        SnowShowersAndThunder = "snowshowersandthunder",
        HeavySnowShowersAndThunder = "heavysnowshowersandthunder",
    }
    alike {
        Cloudy = "cloudy",
        Fog = "fog",
        LightRain = "lightrain",
        Rain = "rain",
        HeavyRain = "heavyrain",
        LightRainAndThunder = "lightrainandthunder",
        RainAndThunder = "rainandthunder",
        HeavyRainAndThunder = "heavyrainandthunder",
        LightSleet = "lightsleet",
        Sleet = "sleet",
        HeavySleet = "heavysleet",
        LightSleetAndThunder = "lightsleetandthunder",
        SleetAndThunder = "sleetandthunder",
        HeavySleetAndThunder = "heavysleetandthunder",
        LightSnow = "lightsnow",
        Snow = "snow",
        HeavySnow = "heavysnow",
        LightSnowAndThunder = "lightsnowandthunder",
        SnowAndThunder = "snowandthunder",
        HeavySnowAndThunder = "heavysnowandthunder",
    }
}

impl From<Symbol> for String {
    fn from(symbol: Symbol) -> Self {
        symbol.code().to_owned()
    }
}

impl Symbol {
    /// The address of the icon, an SVG at `/vendor/yr/<code>.svg`, with the host of the request
    /// (or of `APP_URL`) and a hash of the file, so that a browser may keep it for good. `None`
    /// for an unknown code.
    ///
    /// # Panics
    ///
    /// Panics outside an application context, as [`url::vendor_asset`] does.
    #[must_use]
    pub fn icon_url(&self) -> Option<String> {
        match self {
            Self::Unknown(_) => None,
            known => Some(url::vendor_asset(ASSETS, &format!("{}.svg", known.code()))),
        }
    }
}
